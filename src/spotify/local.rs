//! Client-side Spotify actions use only the verified desktop player's public
//! accessibility tree. No shortcut injection in direct mode and no polling
//! outside the short, user-initiated confirmation window.
mod playlist;
mod window;
use super::{SongCommand, command, desktop, verify_client};
use barlets::{media::Selection, shortcut::Favorite};
use playlist::{Press, is_playlist};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::HWND as Handle,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Variant::VARIANT,
        },
        UI::Accessibility::*,
    },
    core::Result as WinResult,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Read,
    Inspect,
    Set(bool),
    AfterKey { before: Option<bool>, window: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyAction {
    pub chord: super::Chord,
    pub window: usize,
    pub before: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Observed(bool),
    Changed(bool),
    NeedsKey(KeyAction),
    Unconfirmed,
    Unavailable,
    Mismatch,
    Ambiguous,
    Cancelled,
}
impl From<windows::core::Error> for Outcome {
    fn from(_: windows::core::Error) -> Self {
        Self::Unavailable
    }
}
impl Task {
    // A keyboard command has already been sent, even if the worker could
    // not start or Spotify was closed before its reply.
    pub fn result(self, outcome: Outcome) -> Outcome {
        if matches!(self, Self::AfterKey { .. })
            && !matches!(outcome, Outcome::Observed(_) | Outcome::Changed(_))
        {
            Outcome::Unconfirmed
        } else {
            outcome
        }
    }
    fn proof(self) -> Option<Self> {
        match self {
            Self::Set(_) => Some(Self::Inspect),
            Self::AfterKey { .. } => Some(self),
            Self::Read | Self::Inspect => None,
        }
    }
    fn permits_menu(self, active: usize) -> bool {
        match self {
            Self::Set(_) | Self::Inspect => true,
            Self::AfterKey { window, .. } => window != 0 && window == active,
            Self::Read => false,
        }
    }
    fn can_open_menu(self) -> bool {
        self.permits_menu(unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow()
        } as usize)
    }
}
impl Outcome {
    pub fn after(self, task: Task, before: Favorite) -> Favorite {
        // A failed inspection never clears the read-only guard. Only an
        // actual state observation can make a later command safe again.
        if before == Favorite::Unconfirmed
            && matches!(task, Task::Read | Task::Inspect)
            && !matches!(self, Self::Observed(_))
        {
            return before;
        }
        // A passive refresh of the same revision cannot contradict a
        // confirmed save just because Spotify now labels the control generically.
        if self == Self::Ambiguous && task == Task::Read && before == Favorite::Saved {
            before
        } else {
            self.state()
        }
    }

    pub fn state(self) -> Favorite {
        match self {
            Self::Observed(v) | Self::Changed(v) => Favorite::from_observation(v),
            Self::Unconfirmed => Favorite::Unconfirmed,
            _ => Favorite::Unknown,
        }
    }
    pub fn note(self) -> &'static str {
        match self {
            Self::Observed(true) => barlets::tr!(spotify_saved),
            Self::Observed(false) => barlets::tr!(spotify_absent),
            Self::Changed(true) => barlets::tr!(spotify_added),
            Self::Changed(false) => barlets::tr!(spotify_removed),
            Self::Unconfirmed => Favorite::Unconfirmed.label(),
            Self::NeedsKey(_) | Self::Unavailable => barlets::tr!(spotify_open_player),
            Self::Mismatch => barlets::tr!(spotify_track_mismatch),
            Self::Ambiguous => barlets::tr!(spotify_button_unavailable),
            Self::Cancelled => barlets::tr!(spotify_canceled),
        }
    }
}

/// Each request is bound to the displayed media revision and a monotonically
/// changing ticket. A stale background read cannot replace a later action.
#[derive(Clone, Default)]
pub struct Gate(Arc<AtomicU64>);
impl Gate {
    pub fn advance(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }
    pub fn current(&self, id: u64) -> bool {
        self.0.load(Ordering::Acquire) == id
    }
    pub fn applies(&self, result: &Reply, revision: u64) -> bool {
        valid_ticket(
            result.id,
            self.0.load(Ordering::Acquire),
            result.revision,
            revision,
        )
    }
}
fn valid_ticket(id: u64, active: u64, was: u64, now: u64) -> bool {
    id == active && was == now
}
#[derive(Clone)]
pub struct Request {
    pub id: u64,
    pub revision: u64,
    pub gate: Gate,
    pub task: Task,
    pub selection: Selection,
}
pub struct Reply {
    pub id: u64,
    pub revision: u64,
    pub task: Task,
    pub outcome: Outcome,
}

fn action(name: &str) -> Option<bool> {
    match command(name)?.0 {
        SongCommand::Add => Some(false),
        SongCommand::Remove => Some(true),
        SongCommand::Toggle => None,
    }
}
fn settle(before: Option<bool>, after: Option<bool>) -> Option<bool> {
    (before? != after?).then_some(after?)
}

fn visible_action(name: &str, enabled: bool, offscreen: bool) -> Option<bool> {
    (enabled && !offscreen).then(|| action(name)).flatten()
}
fn current_action(item: &IUIAutomationElement) -> WinResult<Option<bool>> {
    // Both the first lookup and the final pre-Invoke check require a visible,
    // enabled button. A cached accessible name alone is insufficient.
    unsafe {
        Ok(visible_action(
            &item.CurrentName()?.to_string(),
            item.CurrentIsEnabled()?.as_bool(),
            item.CurrentIsOffscreen()?.as_bool(),
        ))
    }
}

/// Some Spotify builds submit the primary artist only to SMTC. Allow that
/// exact pair only when every other link is a real credit in the same region.
/// Never trim a multi-artist SMTC string to its first component.
fn credit_names<'a>(track: &Selection, names: &'a [String], verified: bool) -> &'a [String] {
    if verified
        && names.len() > 2
        && names.iter().all(|s| !s.trim().is_empty())
        && track.matches_links(&names[..2])
    {
        &names[..2]
    } else {
        names
    }
}
fn is_artist_link(value: &str) -> bool {
    let path = value.split(['?', '#']).next().unwrap_or("");
    [
        "https://xpui.app.spotify.com/artist/",
        "https://open.spotify.com/artist/",
        "spotify:artist:",
    ]
    .into_iter()
    .any(|prefix| {
        path.strip_prefix(prefix)
            .is_some_and(|id| id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
    })
}
fn artist_credit(item: &IUIAutomationElement) -> bool {
    // Read the public link target transiently. Nothing from it is kept.
    unsafe {
        item.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|v| v.CurrentValue())
            .is_ok_and(|v| is_artist_link(&v.to_string()))
    }
}

fn selected_button<T>(
    track: &Selection,
    links: &[String],
    buttons: Vec<T>,
) -> Result<Option<T>, Outcome> {
    // Even an exact button name is insufficient without matching credits.
    if links.iter().any(|name| name.trim().is_empty()) || !track.matches_links(links) {
        return Err(Outcome::Mismatch);
    }
    unique(buttons)
}

fn unique<T>(mut values: Vec<T>) -> Result<Option<T>, Outcome> {
    if values.len() > 1 {
        return Err(Outcome::Ambiguous);
    }
    Ok(values.pop())
}

const BARS: &[&str] = &[
    "Now playing bar",
    "Now Playing Bar",
    "Панель воспроизведения",
    "Панель проигрывателя",
    "Панель «Сейчас играет»",
];
struct Reader {
    ui: IUIAutomation2,
    root: IUIAutomationElement,
    hwnd: usize,
    pid: u32,
}
enum Control {
    Explicit(Button),
    Playlist(IUIAutomationElement),
}
struct Button {
    saved: bool,
    element: IUIAutomationElement,
}
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        // A successful CoInitializeEx on the worker is balanced after UIA drops.
        unsafe { CoUninitialize() }
    }
}
fn apartment() -> WinResult<Com> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? }
    Ok(Com)
}
impl Reader {
    fn open(hwnd: usize) -> WinResult<Self> {
        // No interface escapes the short-lived MTA thread. The window is a
        // previously verified Spotify top-level HWND, never the desktop root.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd as _, &mut pid);
            let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            ui.SetConnectionTimeout(450)?;
            ui.SetTransactionTimeout(600)?;
            let root = ui.ElementFromHandle(Handle(hwnd as _))?;
            Ok(Self {
                ui,
                root,
                hwnd,
                pid,
            })
        }
    }
    fn valid(&self) -> bool {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(self.hwnd as _, &mut pid);
        }
        pid != 0 && pid == self.pid && verify_client(self.hwnd as _)
    }
    fn named(&self, names: &[&str]) -> WinResult<IUIAutomationCondition> {
        unsafe {
            let names = names
                .iter()
                .map(|name| {
                    self.ui
                        .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(*name))
                        .map(Some)
                })
                .collect::<WinResult<Vec<_>>>()?;
            self.ui.CreateOrConditionFromNativeArray(&names)
        }
    }
    fn typed(&self, id: UIA_CONTROLTYPE_ID) -> WinResult<IUIAutomationCondition> {
        unsafe {
            self.ui
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(id.0))
        }
    }
    fn playback_bar(&self) -> WinResult<Option<IUIAutomationElement>> {
        unsafe {
            let group = self.typed(UIA_GroupControlTypeId)?;
            let query = self.ui.CreateAndCondition(&self.named(BARS)?, &group)?;
            let bars = self.root.FindAll(TreeScope_Descendants, &query)?;
            if bars.Length()? != 1 {
                return Ok(None);
            }
            let bar = bars.GetElement(0)?;
            Ok((bar.CurrentAriaRole()? == "complementary").then_some(bar))
        }
    }
    #[cfg(test)]
    fn accelerator(&self) -> WinResult<Option<super::Chord>> {
        let Some(bar) = self.playback_bar()? else {
            return Ok(None);
        };
        // Only consult the explicit favorite control, never a playlist row.
        unsafe {
            let buttons = self.typed(UIA_ButtonControlTypeId)?;
            let candidates = bar.FindAll(TreeScope_Descendants, &buttons)?;
            let count = candidates.Length()?;
            if !(1..=64).contains(&count) {
                return Ok(None);
            }
            let mut found = None;
            for i in 0..count {
                let item = candidates.GetElement(i)?;
                if let Some((_, inline)) = command(&item.CurrentName()?.to_string())
                    && item.CurrentIsEnabled()?.as_bool()
                    && !item.CurrentIsOffscreen()?.as_bool()
                {
                    if found.is_some() {
                        return Ok(None);
                    }
                    found = Some((item, inline));
                }
            }
            let Some((item, inline)) = found else {
                return Ok(None);
            };
            Ok(super::shortcut_hint(
                inline,
                &item.CurrentAcceleratorKey()?.to_string(),
                &item.CurrentHelpText()?.to_string(),
            ))
        }
    }
    /// Walk only the named playback bar and its direct track region. Buttons in
    /// search results, album lists, the library or side panels never qualify.
    fn button(&self, track: &Selection) -> Result<Option<Button>, Outcome> {
        Ok(match self.control(track)? {
            Some(Control::Explicit(b)) => Some(b),
            _ => None,
        })
    }
    fn control(&self, track: &Selection) -> Result<Option<Control>, Outcome> {
        if !self.valid() {
            return Err(Outcome::Unavailable);
        }
        let Some(bar) = self.playback_bar()? else {
            return Err(Outcome::Unavailable);
        };
        unsafe {
            let group = self.typed(UIA_GroupControlTypeId)?;
            let role = self
                .ui
                .CreatePropertyCondition(UIA_AriaRolePropertyId, &VARIANT::from("region"))?;
            let regions = bar.FindAll(
                TreeScope_Children,
                &self.ui.CreateAndCondition(&role, &group)?,
            )?;
            if regions.Length()? != 1 {
                return Err(Outcome::Ambiguous);
            }
            let area = regions.GetElement(0)?;
            let kids = area.FindAll(TreeScope_Children, &self.ui.CreateTrueCondition()?)?;
            let count = kids.Length()?;
            if !(3..=32).contains(&count) {
                return Err(Outcome::Mismatch);
            }
            let mut links = Vec::new();
            let mut credits = Vec::new();
            let mut buttons = Vec::new();
            for n in 0..count {
                let item = kids.GetElement(n)?;
                let ty = item.CurrentControlType()?;
                if ty == UIA_HyperlinkControlTypeId {
                    links.push(item.CurrentName()?.to_string());
                    if links.len() > 1 {
                        credits.push(item);
                    }
                } else if ty == UIA_ButtonControlTypeId && playlist::usable(&item, self.pid)? {
                    let name = item.CurrentName()?.to_string();
                    if let Some(saved) = action(&name) {
                        buttons.push(Control::Explicit(Button {
                            saved,
                            element: item,
                        }));
                    } else if is_playlist(&name) && item.CurrentAriaRole()? == "button" {
                        buttons.push(Control::Playlist(item));
                    }
                }
            }
            let verified = links.len() > 2
                && track.matches_links(&links[..2])
                && credits.iter().all(artist_credit);
            selected_button(track, credit_names(track, &links, verified), buttons)
        }
    }
}

fn inspected_result(before: Option<bool>, latest: Option<bool>) -> Outcome {
    match (before, latest) {
        (None, Some(saved)) => Outcome::Observed(saved),
        (Some(old), Some(saved)) if old != saved => Outcome::Changed(saved),
        _ => Outcome::Unconfirmed,
    }
}

// The only positive evidence comes from controls tied to the current
// playback bar. A Spotify notification can describe a different track.
enum Finding<M> {
    Pending,
    Button(bool),
    Menu(M),
}

fn verify_change<M>(
    request: &Request,
    before: Option<bool>,
    mut read: impl FnMut(&Selection) -> Result<Finding<M>, Outcome>,
    inspect: impl FnOnce(&Request, M) -> Result<Outcome, Outcome>,
    mut wait: impl FnMut(u64),
) -> Outcome {
    let mut latest = None;
    for (index, ms) in [90, 165, 310, 530, 740].into_iter().enumerate() {
        wait(ms);
        if !request.gate.current(request.id) {
            return Outcome::Cancelled;
        }
        let finding = read(&request.selection);
        if !request.gate.current(request.id) {
            return Outcome::Cancelled;
        }
        latest = match finding {
            Ok(Finding::Button(saved)) => Some(saved),
            // Allow time for Spotify to replace a stale control. A single
            // read-only inspection is sufficient even on a failed response.
            Ok(Finding::Menu(menu)) if index >= 2 => {
                let Some(task) = request.task.proof() else {
                    return Outcome::Unconfirmed;
                };
                let proof = Request {
                    task,
                    ..request.clone()
                };
                let result = inspect(&proof, menu);
                if !request.gate.current(request.id) {
                    return Outcome::Cancelled;
                }
                return match result {
                    Ok(Outcome::Observed(saved)) => inspected_result(before, Some(saved)),
                    _ => Outcome::Unconfirmed,
                };
            }
            Ok(Finding::Pending | Finding::Menu(_)) | Err(Outcome::Unavailable) => None,
            Err(_) => return Outcome::Unconfirmed,
        };
        if let Some(changed) = settle(before, latest) {
            return Outcome::Changed(changed);
        }
    }
    inspected_result(before, latest)
}

fn probe_change(r: &Reader, request: &Request, before: Option<bool>) -> Outcome {
    let start = Instant::now();
    verify_change(
        request,
        before,
        |selection| {
            Ok(match r.control(selection)? {
                Some(Control::Explicit(b)) => Finding::Button(b.saved),
                Some(Control::Playlist(button)) => Finding::Menu(button),
                None => Finding::Pending,
            })
        },
        |proof, button| r.playlist(proof, &button, start),
        |ms| std::thread::sleep(Duration::from_millis(ms)),
    )
}

#[cfg(test)]
pub(super) fn discover(hwnd: usize) -> Option<super::Chord> {
    let _apt = apartment().ok()?;
    let reader = Reader::open(hwnd).ok()?;
    let key = reader.accelerator().ok().flatten()?;
    reader.valid().then_some(key)
}

fn button_shortcut(button: &Button) -> WinResult<Option<super::Chord>> {
    // The fallback belongs to the exact revalidated control. Other buttons
    // in the playback bar may expose shortcuts for completely different work.
    unsafe {
        let item = &button.element;
        let name = item.CurrentName()?.to_string();
        let Some((_, inline)) = command(&name) else {
            return Ok(None);
        };
        if action(&name) != Some(button.saved) {
            return Ok(None);
        }
        Ok(super::shortcut_hint(
            inline,
            &item.CurrentAcceleratorKey()?.to_string(),
            &item.CurrentHelpText()?.to_string(),
        ))
    }
}

fn perform(request: &Request) -> Outcome {
    let start = Instant::now();
    if !request.gate.current(request.id) {
        return Outcome::Cancelled;
    }
    let Some(hwnd) = desktop() else {
        return Outcome::Unavailable;
    };
    if let Task::AfterKey { window, .. } = request.task
        && window != hwnd as usize
    {
        return Outcome::Unconfirmed;
    }
    let Ok(_apt) = apartment() else {
        return Outcome::Unavailable;
    };
    let Ok(r) = Reader::open(hwnd as usize) else {
        return Outcome::Unavailable;
    };
    if let Task::AfterKey { before, .. } = request.task {
        return probe_change(&r, request, before);
    }
    let _window = match window::prepare(&r, request) {
        Ok(window) => window,
        Err(outcome) => return outcome,
    };
    let button = match r.control(&request.selection) {
        Ok(Some(Control::Explicit(b))) => b,
        Ok(Some(Control::Playlist(menu))) => {
            return r.playlist(request, &menu, start).unwrap_or_else(|v| v);
        }
        Ok(None) => return Outcome::Ambiguous,
        Err(outcome) => return outcome,
    };
    let Task::Set(desired) = request.task else {
        return Outcome::Observed(button.saved);
    };
    if desired == button.saved {
        return Outcome::Observed(desired);
    }
    // Reacquire the current element after resolving metadata. The only possible
    // write is one activation of a specific, still-matching Spotify command.
    let Ok(Some(fresh)) = r.button(&request.selection) else {
        return Outcome::Mismatch;
    };
    if fresh.saved != button.saved {
        return Outcome::Observed(fresh.saved);
    }
    unsafe {
        if !r
            .ui
            .CompareElements(&button.element, &fresh.element)
            .is_ok_and(|v| v.as_bool())
            || current_action(&fresh.element).ok().flatten() != Some(button.saved)
        {
            return Outcome::Mismatch;
        }
        let press = match Press::song(&fresh.element) {
            Ok(press) => press,
            Err(outcome) => return outcome,
        };
        let Some(press) = press else {
            if !request.gate.current(request.id)
                || !r.valid()
                || start.elapsed() > Duration::from_millis(1500)
            {
                return Outcome::Cancelled;
            }
            // A missing pattern is the only preflight failure that can allow
            // a key. Never guess a shortcut when the client reports a different one.
            let Ok(Some(chord)) = button_shortcut(&fresh) else {
                return Outcome::Unavailable;
            };
            if start.elapsed() > Duration::from_millis(1500)
                || !request.gate.current(request.id)
                || !r.valid()
            {
                return Outcome::Cancelled;
            }
            return Outcome::NeedsKey(KeyAction {
                chord,
                window: r.hwnd,
                before: fresh.saved,
            });
        };
        if !r.valid()
            || start.elapsed() > Duration::from_millis(1500)
            || !request.gate.current(request.id)
        {
            return Outcome::Cancelled;
        }
        // Even a timeout can follow a successful call. Never retry or fall
        // through to keyboard input. Read the resulting state instead.
        let _ = press.send();
    }
    probe_change(&r, request, Some(button.saved))
}
pub fn run(request: Request) -> Reply {
    let outcome = request.task.result(perform(&request));
    Reply {
        id: request.id,
        revision: request.revision,
        task: request.task,
        outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_lost_worker_reply_after_keyboard_input_is_uncertain() {
        let task = Task::AfterKey {
            before: Some(false),
            window: 14,
        };
        for outcome in [
            Outcome::Unavailable,
            Outcome::Mismatch,
            Outcome::Ambiguous,
            Outcome::Cancelled,
        ] {
            assert_eq!(task.result(outcome), Outcome::Unconfirmed);
            assert_eq!(Task::Read.result(outcome), outcome);
        }
        assert_eq!(task.result(Outcome::Changed(true)), Outcome::Changed(true));
    }

    #[test]
    fn rechecking_an_uncertain_action_requires_real_evidence_before_a_second_click_can_write() {
        for failure in [
            Outcome::Unavailable,
            Outcome::Mismatch,
            Outcome::Ambiguous,
            Outcome::Cancelled,
            Outcome::Unconfirmed,
        ] {
            for task in [Task::Inspect, Task::Read] {
                assert_eq!(
                    failure.after(task, Favorite::Unconfirmed),
                    Favorite::Unconfirmed
                );
            }
        }
        for state in [false, true] {
            assert_eq!(
                Outcome::Observed(state).after(Task::Inspect, Favorite::Unconfirmed),
                Favorite::from_observation(state)
            );
        }
    }

    fn sample_request(task: Task) -> Request {
        let gate = Gate::default();
        let selection = barlets::media::Track {
            source: Some(barlets::model::Kind::Spotify),
            title: "Song".into(),
            artist: "Artist".into(),
            ..Default::default()
        }
        .selection()
        .unwrap();
        Request {
            id: gate.advance(),
            revision: 1,
            gate,
            selection,
            task,
        }
    }

    #[test]
    fn a_replaced_player_button_allows_one_read_only_check_on_the_same_track() {
        for old in [false, true] {
            let req = sample_request(Task::Set(!old));
            let mut reads = 0;
            let mut checks = 0;
            let mut waited = 0;
            let outcome = verify_change(
                &req,
                Some(old),
                |selection| {
                    assert!(selection.matches_links(&["Song".into(), "Artist".into()]));
                    reads += 1;
                    if reads == 1 {
                        Err(Outcome::Unavailable)
                    } else {
                        Ok(Finding::Menu(23))
                    }
                },
                |proof, button| {
                    assert_eq!(button, 23);
                    assert_eq!(proof.task, Task::Inspect);
                    assert_eq!(proof.id, req.id);
                    assert_eq!(proof.revision, req.revision);
                    checks += 1;
                    Ok(Outcome::Observed(!old))
                },
                |ms| waited += ms,
            );
            assert_eq!(outcome, Outcome::Changed(!old));
            assert_eq!((reads, checks, waited), (3, 1, 565));
        }
    }

    #[test]
    fn confirmation_never_guesses_from_a_menu_a_failure_or_the_old_state() {
        let req = sample_request(Task::Set(true));
        for evidence in [
            Err(Outcome::Unavailable),
            Ok(Outcome::Observed(false)),
            Ok(Outcome::Ambiguous),
            Ok(Outcome::Changed(true)),
        ] {
            let mut checks = 0;
            let outcome = verify_change(
                &req,
                Some(false),
                |_| Ok(Finding::Menu(())),
                |_, _| {
                    checks += 1;
                    evidence
                },
                |_| {},
            );
            assert_eq!(outcome, Outcome::Unconfirmed);
            assert_eq!(checks, 1);
        }
        let mut reads = 0;
        let outcome = verify_change(
            &req,
            Some(false),
            |_| {
                reads += 1;
                Ok(Finding::<()>::Button(false))
            },
            |_, _| panic!(),
            |_| {},
        );
        assert_eq!(reads, 5);
        assert_eq!(outcome, Outcome::Unconfirmed);
    }

    #[test]
    fn a_changed_or_cancelled_track_never_uses_an_obsolete_checkbox() {
        for failure in [Outcome::Mismatch, Outcome::Ambiguous] {
            let req = sample_request(Task::Set(true));
            let mut reads = 0;
            let outcome = verify_change(
                &req,
                Some(false),
                |_| {
                    reads += 1;
                    Err::<Finding<()>, _>(failure)
                },
                |_, _| panic!(),
                |_| {},
            );
            assert_eq!((reads, outcome), (1, Outcome::Unconfirmed));
        }
        let req = sample_request(Task::Set(true));
        let outcome = verify_change(
            &req,
            Some(false),
            |_| Ok(Finding::Menu(())),
            |_, _| {
                req.gate.advance();
                Ok(Outcome::Observed(true))
            },
            |_| {},
        );
        assert_eq!(outcome, Outcome::Cancelled);
        let req = sample_request(Task::Set(false));
        let outcome = verify_change(
            &req,
            Some(true),
            |_| {
                req.gate.advance();
                Ok(Finding::<()>::Button(false))
            },
            |_, _| panic!(),
            |_| {},
        );
        assert_eq!(outcome, Outcome::Cancelled);
    }
    #[test]
    fn delayed_explicit_button_confirms_without_ever_opening_the_menu() {
        let req = sample_request(Task::Set(false));
        let mut observations =
            [Finding::Menu(()), Finding::Pending, Finding::Button(false)].into_iter();
        let outcome = verify_change(
            &req,
            Some(true),
            |_| Ok(observations.next().unwrap()),
            |_, _| panic!(),
            |_| {},
        );
        assert_eq!(outcome, Outcome::Changed(false));
    }
    #[test]
    fn verifying_direct_save_is_read_only_even_when_spotify_replaces_the_button() {
        for desired in [false, true] {
            assert_eq!(Task::Set(desired).proof(), Some(Task::Inspect));
        }
        let key = Task::AfterKey {
            window: 8,
            before: Some(false),
        };
        assert_eq!(key.proof(), Some(key));
        assert_eq!(Task::Read.proof(), None);
        assert_eq!(Task::Inspect.proof(), None);
    }
    #[test]
    fn after_a_spotify_key_only_the_same_foreground_player_can_be_inspected() {
        let task = Task::AfterKey {
            before: Some(false),
            window: 37,
        };
        assert!(!task.permits_menu(0));
        assert!(!task.permits_menu(99));
        assert!(
            !Task::AfterKey {
                before: None,
                window: 0
            }
            .permits_menu(0)
        );
        assert!(task.permits_menu(37));
        assert!(!Task::Read.permits_menu(37));
    }

    #[test]
    fn inspected_checkbox_proves_a_change_only_with_the_previous_state() {
        for saved in [true, false] {
            assert_eq!(
                inspected_result(None, Some(saved)),
                Outcome::Observed(saved)
            );
            assert_eq!(
                inspected_result(Some(!saved), Some(saved)),
                Outcome::Changed(saved)
            );
            assert_eq!(
                inspected_result(Some(saved), Some(saved)),
                Outcome::Unconfirmed
            );
            assert_eq!(inspected_result(Some(saved), None), Outcome::Unconfirmed);
        }
        assert_eq!(inspected_result(None, None), Outcome::Unconfirmed);
    }

    #[test]
    fn playlist_menu_is_never_passively_opened_or_used_as_proof() {
        for label in ["Add to playlist", "Добавить в плейлист", "Edit playlists"] {
            assert!(is_playlist(label));
            assert_eq!(action(label), None);
        }
        for label in [
            "Add to playlist X",
            "Playlist",
            "Add to Liked Songs",
            "Remove from playlist",
            "Add to playlist\n",
        ] {
            assert!(!is_playlist(label));
        }
        assert!(!Task::Read.permits_menu(37));
        assert!(Task::Inspect.permits_menu(37));
        assert!(Task::Set(false).permits_menu(37));
    }

    #[test]
    fn passive_unknown_preserves_only_the_current_confirmed_like() {
        assert_eq!(
            Outcome::Ambiguous.after(Task::Read, Favorite::Saved),
            Favorite::Saved
        );
        assert_eq!(
            Outcome::Ambiguous.after(Task::Read, Favorite::Absent),
            Favorite::Unknown
        );
        assert_eq!(
            Outcome::Ambiguous.after(Task::Set(false), Favorite::Saved),
            Favorite::Unknown
        );
        assert_eq!(
            Outcome::Mismatch.after(Task::Read, Favorite::Saved),
            Favorite::Unknown
        );
        assert_eq!(
            Outcome::Observed(false).after(Task::Read, Favorite::Saved),
            Favorite::Absent
        );
    }

    #[test]
    fn stale_results_are_invalidated_before_they_can_change_the_icon() {
        let gate = Gate::default();
        let reply = Reply {
            id: gate.advance(),
            revision: 44,
            task: Task::Read,
            outcome: Outcome::Observed(true),
        };
        assert!(gate.applies(&reply, 44));
        gate.advance();
        assert!(!gate.applies(&reply, 44));
    }
    #[test]
    #[ignore = "read-only check of the verified desktop player's current track and supported button"]
    fn inspect_liked_status_without_activating_spotify() {
        use barlets::{media::Watch, model::Filter};
        let track = {
            let mut session = Watch::new(Arc::new(|| {})).unwrap();
            session.refresh(Filter::Spotify).unwrap()
        };
        let selection = track.selection().expect("active Spotify song required");
        let gate = Gate::default();
        let id = gate.advance();
        let start = Instant::now();
        let reply = run(Request {
            id,
            revision: track.revision,
            gate,
            selection,
            task: Task::Read,
        });
        eprintln!(
            "Verified an explicit Liked Songs status: {} in {:?}",
            matches!(reply.outcome, Outcome::Observed(_)),
            start.elapsed()
        );
        assert!(
            matches!(reply.outcome, Outcome::Observed(_)),
            "no explicit status: {:?}",
            reply.outcome
        );
    }
    #[test]
    fn only_a_specific_liked_songs_action_is_evidence() {
        for name in [
            "Add to Liked Songs",
            "Добавить в любимые треки",
            "Сохранить в «Любимые треки»",
        ] {
            assert_eq!(action(name), Some(false), "{name}");
        }
        for name in ["Remove from Liked Songs", "Удалить из любимых треков"] {
            assert_eq!(action(name), Some(true), "{name}");
        }
        for name in [
            "",
            "Save to Your Library",
            "Add to playlist",
            "Убрать из медиатеки",
            "Go to Liked Songs",
            "Добавить в любимые треки группы",
            "Edit playlists",
            "Add to Liked Songs (fake)",
        ] {
            assert_eq!(action(name), None, "{name}");
        }
    }
    #[test]
    fn disabled_and_offscreen_controls_cannot_be_invoked() {
        let name = "Add to Liked Songs";
        assert_eq!(visible_action(name, true, false), Some(false));
        assert_eq!(visible_action(name, false, false), None);
        assert_eq!(visible_action(name, true, true), None);
    }
    #[test]
    fn duplicate_controls_never_mask_a_mismatch_before_a_shortcut() {
        let selection = barlets::media::Track {
            title: "Song".into(),
            artist: "Artist".into(),
            source: Some(barlets::model::Kind::Spotify),
            ..Default::default()
        }
        .selection()
        .unwrap();
        let wrong = ["Another song".into(), "Artist".into()];
        let right = ["Song".into(), "Artist".into()];
        assert_eq!(
            selected_button(&selection, &right, vec![true]),
            Ok(Some(true))
        );
        assert_eq!(
            selected_button(&selection, &wrong, vec![true, false]),
            Err(Outcome::Mismatch)
        );
        assert_eq!(
            selected_button(&selection, &right, vec![true, false]),
            Err(Outcome::Ambiguous)
        );
    }
    #[test]
    fn spotify_can_report_only_the_first_artist_on_windows() {
        let selection = barlets::media::Track {
            title: "Day".into(),
            artist: "North".into(),
            source: Some(barlets::model::Kind::Spotify),
            ..Default::default()
        }
        .selection()
        .unwrap();
        let links = ["Day".to_owned(), "North".to_owned(), "South".to_owned()];
        assert!(!selection.matches_links(&links));
        assert_eq!(credit_names(&selection, &links, true), &links[..2]);
        assert_eq!(credit_names(&selection, &links, false), &links[..]);
        for wrong in [
            ["Day", "North", " "],
            ["Other", "North", "South"],
            ["Day", "North Star", "South"],
            ["Day", "South", "North"],
        ] {
            let names = wrong.map(str::to_owned);
            assert_eq!(
                selected_button(
                    &selection,
                    credit_names(&selection, &names, true),
                    vec![true]
                ),
                Err(Outcome::Mismatch)
            );
        }
        let id = "1234567890ABCDefghIJKL";
        for root in ["https://xpui.app.spotify.com", "https://open.spotify.com"] {
            assert!(is_artist_link(&format!("{root}/artist/{id}")));
            assert!(!is_artist_link(&format!("{root}/track/{id}")));
            assert!(!is_artist_link(&format!("{root}/artist/")));
            assert!(!is_artist_link(&format!("{root}.unknown/artist/{id}")));
        }
    }

    #[test]
    fn an_empty_artist_link_cannot_be_hidden_by_whitespace_cleanup() {
        let selection = barlets::media::Track {
            title: "Song".into(),
            artist: "Artist,".into(),
            source: Some(barlets::model::Kind::Spotify),
            ..Default::default()
        }
        .selection()
        .unwrap();
        let links = ["Song".into(), "Artist".into(), String::new()];
        assert_eq!(
            selected_button(&selection, &links, vec![true]),
            Err(Outcome::Mismatch)
        );
    }
    #[test]
    fn repeated_matching_controls_are_ambiguous_even_if_their_states_agree() {
        assert_eq!(unique::<bool>(vec![]), Ok(None));
        assert_eq!(unique(vec![true]), Ok(Some(true)));
        assert_eq!(unique(vec![true, true]), Err(Outcome::Ambiguous));
        assert_eq!(unique(vec![false, true]), Err(Outcome::Ambiguous));
    }
    #[test]
    fn player_metadata_must_match_both_fields_in_order() {
        let links = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut track = barlets::media::Track {
            title: "Song".into(),
            artist: "A, B".into(),
            source: Some(barlets::model::Kind::Spotify),
            ..Default::default()
        };
        let request = track.selection().unwrap();
        assert!(request.matches_links(&links(&["Song", "A", "B"])));
        assert!(request.matches_links(&links(&["Song", "A, B"])));
        for wrong in [
            &["Song", "A"][..],
            &["Song", "B", "A"],
            &["Song", "A", "B", "C"],
            &["Song (live)", "A", "B"],
            &["Song"],
            &[],
        ] {
            assert!(!request.matches_links(&links(wrong)));
        }
        track.title = "x".repeat(160);
        assert!(
            !track
                .selection()
                .unwrap()
                .matches_links(&["x".repeat(161), "A, B".into()])
        );
    }
    #[test]
    fn delayed_or_ambiguous_evidence_never_confirms_or_retries_a_command() {
        assert_eq!(settle(Some(false), Some(true)), Some(true));
        assert_eq!(settle(Some(true), Some(false)), Some(false));
        for (old, new) in [
            (None, None),
            (None, Some(true)),
            (Some(false), None),
            (Some(true), Some(true)),
        ] {
            assert_eq!(settle(old, new), None);
        }
        assert!(!valid_ticket(12, 13, 80, 80));
        assert!(!valid_ticket(12, 12, 80, 81));
        assert!(valid_ticket(12, 12, 80, 80));
    }
}
