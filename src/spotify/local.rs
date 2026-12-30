//! Client-side Spotify actions use only the verified desktop player's public
//! accessibility tree. No shortcut injection in direct mode and no polling
//! outside the short, user-initiated confirmation window.
mod playlist;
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
    BeforeKey,
    Set(bool),
    AfterKey { before: Option<bool>, window: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Observed(bool),
    Changed(bool),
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
    fn opens_menu(self) -> bool {
        matches!(self, Self::Set(_) | Self::Inspect)
    }
}
impl Outcome {
    pub fn after(self, task: Task, before: Favorite) -> Favorite {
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
            Self::Unconfirmed => barlets::tr!(spotify_unconfirmed),
            Self::Unavailable => barlets::tr!(spotify_open_player),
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
    // A keyboard fallback may tolerate an ambiguous button, never a mismatch.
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
    // Some releases replace the explicit button with an ambiguous playlist
    // menu after saving. Only a *new*, exact accessibility status on the same
    // track is admissible in that case, never the menu icon itself.
    fn notice(&self) -> Result<Option<bool>, Outcome> {
        unsafe {
            let role = |name: &str| {
                self.ui
                    .CreatePropertyCondition(UIA_AriaRolePropertyId, &VARIANT::from(name))
            };
            let either = self
                .ui
                .CreateOrCondition(&role("alert")?, &role("status")?)?;
            let regions = self.root.FindAll(TreeScope_Descendants, &either)?;
            let mut found = Vec::new();
            let total = regions.Length()?;
            if total > 12 {
                return Err(Outcome::Ambiguous);
            }
            for i in 0..total {
                let area = regions.GetElement(i)?;
                let text =
                    area.FindAll(TreeScope_Descendants, &self.typed(UIA_TextControlTypeId)?)?;
                let count = text.Length()?;
                if count > 6 {
                    return Err(Outcome::Ambiguous);
                }
                let mut words = String::new();
                for n in 0..count {
                    if n != 0 {
                        words.push(' ');
                    }
                    words.push_str(&text.GetElement(n)?.CurrentName()?.to_string());
                }
                if let Some(v) = notice_state(&words) {
                    found.push(v);
                }
            }
            // Ambiguous or incomplete evidence must never be treated as an
            // empty baseline. An old alert could otherwise appear new.
            unique(found)
        }
    }
}
fn notice_state(text: &str) -> Option<bool> {
    let text = text.trim();
    match text
        .strip_suffix('.')
        .unwrap_or(text)
        .to_lowercase()
        .as_str()
    {
        "added to liked songs"
        | "saved to liked songs"
        | "добавлено в любимые треки"
        | "добавлено в «любимые треки»"
        | "трек добавлен в «любимые треки»" => Some(true),
        "removed from liked songs"
        | "удалено из любимых треков"
        | "удалено из «любимых треков»"
        | "трек удалён из «любимых треков»" => Some(false),
        _ => None,
    }
}

fn probe_change(
    r: &Reader,
    request: &Request,
    before: Option<bool>,
    check_notice: bool,
) -> Outcome {
    let mut latest = None;
    for ms in [90, 165, 310, 530, 740] {
        std::thread::sleep(Duration::from_millis(ms));
        if !request.gate.current(request.id) {
            return Outcome::Cancelled;
        }
        match r.button(&request.selection) {
            Ok(control) => {
                latest = control.map(|v| v.saved);
                let mut observed = latest;
                if check_notice && observed.is_none() {
                    observed = r.notice().ok().flatten();
                }
                if let Some(changed) = settle(before, observed) {
                    return Outcome::Changed(changed);
                }
            }
            Err(_) => return Outcome::Unconfirmed,
        }
    }
    // With no baseline, describe only the observed current state. Do not
    // attribute it to the shortcut or change the library a second time.
    if before.is_none()
        && let Some(v) = latest
    {
        return Outcome::Observed(v);
    }
    Outcome::Unconfirmed
}

pub(super) fn discover(hwnd: usize) -> Option<super::Chord> {
    let _apt = apartment().ok()?;
    let reader = Reader::open(hwnd).ok()?;
    let key = reader.accelerator().ok().flatten()?;
    reader.valid().then_some(key)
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
        return probe_change(&r, request, before, false);
    }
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
    let no_notice = matches!(r.notice(), Ok(None));
    // Reacquire the current element after resolving metadata. The only possible
    // write is a single Invoke on a specific, still-matching Spotify command.
    let Ok(Some(fresh)) = r.button(&request.selection) else {
        return Outcome::Mismatch;
    };
    if fresh.saved != button.saved {
        return Outcome::Observed(fresh.saved);
    }
    let invoked = unsafe {
        if !r
            .ui
            .CompareElements(&button.element, &fresh.element)
            .is_ok_and(|v| v.as_bool())
            || current_action(&fresh.element).ok().flatten() != Some(button.saved)
        {
            return Outcome::Mismatch;
        }
        let Ok(invoke) = Press::get(&fresh.element) else {
            return Outcome::Unavailable;
        };
        if !r.valid()
            || start.elapsed() > Duration::from_millis(1500)
            || !request.gate.current(request.id)
        {
            return Outcome::Cancelled;
        }
        // Even a timeout can follow a successful call. Never retry or fall
        // through to keyboard input. Read the resulting state instead.
        invoke.send().is_ok()
    };
    probe_change(&r, request, Some(button.saved), invoked && no_notice)
}
pub fn run(request: Request) -> Reply {
    let mut outcome = perform(&request);
    if matches!(request.task, Task::AfterKey { .. })
        && matches!(
            outcome,
            Outcome::Mismatch | Outcome::Unavailable | Outcome::Ambiguous
        )
    {
        outcome = Outcome::Unconfirmed;
    }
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
        assert!(!Task::Read.opens_menu());
        assert!(!Task::BeforeKey.opens_menu());
        assert!(Task::Inspect.opens_menu());
        assert!(Task::Set(false).opens_menu());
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
    fn stale_results_are_invalidated_and_generic_notifications_are_not_confirmation() {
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
        assert_eq!(notice_state("Added to Liked Songs."), Some(true));
        assert_eq!(notice_state("Added to Liked Songs..."), None);
        assert_eq!(notice_state("Removed from Liked Songs"), Some(false));
        assert_eq!(notice_state("Added to playlist"), None);
        assert_eq!(notice_state("Added to Liked Songs by someone else"), None);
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
    fn multiple_old_notices_are_never_a_clean_baseline() {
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
