//! Client-side Spotify actions use only the verified desktop player's public
//! accessibility tree. No shortcut injection in direct mode and no polling
//! outside the short, user-initiated confirmation window.
use super::{desktop, verify_client};
use barlets::{media::Selection, shortcut::Favorite};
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
impl Outcome {
    pub fn state(self) -> Favorite {
        match self {
            Self::Observed(v) | Self::Changed(v) => Favorite::from_observation(v),
            Self::Unconfirmed => Favorite::Unconfirmed,
            _ => Favorite::Unknown,
        }
    }
    pub fn note(self) -> &'static str {
        match self {
            Self::Observed(true) => "В избранном Spotify",
            Self::Observed(false) => "Нет в избранном Spotify",
            Self::Changed(true) => "Добавлено в избранное Spotify",
            Self::Changed(false) => "Убрано из избранного Spotify",
            Self::Unconfirmed => "Spotify не подтвердил изменение",
            Self::Unavailable => "Откройте плеер Spotify на этом ПК",
            Self::Mismatch => "Не удалось сверить трек со Spotify",
            Self::Ambiguous => "Кнопка недоступна. Попробуйте клавиши",
            Self::Cancelled => "Команда отменена",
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
    // A generic playlist or library check does not prove Liked Songs membership.
    match name.trim().to_lowercase().as_str() {
        "add to liked songs"
        | "save to liked songs"
        | "добавить в любимые треки"
        | "сохранить в любимые треки"
        | "добавить в «любимые треки»"
        | "сохранить в «любимые треки»"
        | "добавить в плейлист «любимые треки»" => Some(false),
        "remove from liked songs"
        | "удалить из любимых треков"
        | "убрать из любимых треков"
        | "удалить из «любимых треков»"
        | "убрать из «любимых треков»"
        | "удалить из плейлиста «любимые треки»" => Some(true),
        _ => None,
    }
}
fn settle(before: Option<bool>, after: Option<bool>) -> Option<bool> {
    (before? != after?).then_some(after?)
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
    /// Walk only the named playback bar and its direct track region. Buttons in
    /// search results, album lists, the library or side panels never qualify.
    fn button(&self, track: &Selection) -> Result<Option<Button>, Outcome> {
        if !self.valid() {
            return Err(Outcome::Unavailable);
        }
        self.inspect(track).unwrap_or(Err(Outcome::Unavailable))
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
            let names = self.named(super::COMMANDS)?;
            let buttons = self.typed(UIA_ButtonControlTypeId)?;
            let query = self.ui.CreateAndCondition(&names, &buttons)?;
            let candidates = bar.FindAll(TreeScope_Descendants, &query)?;
            if candidates.Length()? != 1 {
                return Ok(None);
            }
            let item = candidates.GetElement(0)?;
            let fields = [item.CurrentAcceleratorKey(), item.CurrentHelpText()];
            Ok(super::consistent_binding(
                fields
                    .into_iter()
                    .flatten()
                    .filter_map(|s| super::binding(&s.to_string())),
            ))
        }
    }
    fn inspect(&self, track: &Selection) -> WinResult<Result<Option<Button>, Outcome>> {
        let Some(bar) = self.playback_bar()? else {
            return Ok(Err(Outcome::Unavailable));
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
                return Ok(Err(Outcome::Ambiguous));
            }
            let area = regions.GetElement(0)?;
            let kids = area.FindAll(TreeScope_Children, &self.ui.CreateTrueCondition()?)?;
            if !(3..=32).contains(&kids.Length()?) {
                return Ok(Err(Outcome::Mismatch));
            }
            let mut links = Vec::new();
            let mut current = None;
            for n in 0..kids.Length()? {
                let item = kids.GetElement(n)?;
                let ty = item.CurrentControlType()?;
                if ty == UIA_HyperlinkControlTypeId {
                    links.push(item.CurrentName()?.to_string());
                } else if ty == UIA_ButtonControlTypeId
                    && item.CurrentIsEnabled()?.as_bool()
                    && let Some(saved) = action(&item.CurrentName()?.to_string())
                {
                    if current.is_some() {
                        return Ok(Err(Outcome::Ambiguous));
                    }
                    current = Some(Button {
                        saved,
                        element: item,
                    });
                }
            }
            if !track.matches_links(&links) {
                return Ok(Err(Outcome::Mismatch));
            }
            Ok(Ok(current))
        }
    }
    // Some releases replace the explicit button with an ambiguous playlist
    // menu after saving. Only a *new*, exact accessibility status on the same
    // track is admissible in that case, never the menu icon itself.
    fn notice(&self) -> WinResult<Option<bool>> {
        unsafe {
            let role = |name: &str| {
                self.ui
                    .CreatePropertyCondition(UIA_AriaRolePropertyId, &VARIANT::from(name))
            };
            let either = self
                .ui
                .CreateOrCondition(&role("alert")?, &role("status")?)?;
            let regions = self.root.FindAll(TreeScope_Descendants, &either)?;
            let mut found = None;
            if regions.Length()? > 12 {
                return Ok(None);
            }
            for i in 0..regions.Length()? {
                let area = regions.GetElement(i)?;
                let text =
                    area.FindAll(TreeScope_Descendants, &self.typed(UIA_TextControlTypeId)?)?;
                let count = text.Length()?;
                if count > 6 {
                    continue;
                }
                let mut words = String::new();
                for n in 0..count {
                    if n != 0 {
                        words.push(' ');
                    }
                    words.push_str(&text.GetElement(n)?.CurrentName()?.to_string());
                }
                if let Some(v) = notice_state(&words) {
                    if found.is_some() {
                        return Ok(None);
                    }
                    found = Some(v);
                }
            }
            Ok(found)
        }
    }
}
fn notice_state(text: &str) -> Option<bool> {
    match text.trim().trim_end_matches('.').to_lowercase().as_str() {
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
        if !request.gate.current(request.id) || !r.valid() {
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
            Err(Outcome::Mismatch | Outcome::Ambiguous) => return Outcome::Unconfirmed,
            Err(_) => break,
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
    let button = match r.button(&request.selection) {
        Ok(Some(b)) => b,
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
    unsafe {
        if !r
            .ui
            .CompareElements(&button.element, &fresh.element)
            .is_ok_and(|v| v.as_bool())
            || !fresh.element.CurrentIsEnabled().is_ok_and(|v| v.as_bool())
            || !fresh
                .element
                .CurrentName()
                .is_ok_and(|name| action(&name.to_string()) == Some(button.saved))
        {
            return Outcome::Mismatch;
        }
        let Ok(invoke) = fresh
            .element
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        else {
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
        let _ = invoke.Invoke();
    }
    probe_change(&r, request, Some(button.saved), no_notice)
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
