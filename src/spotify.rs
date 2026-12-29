//! Explicit desktop commands. No background clipboard watch, input hooks or private API.
//! The client ID is public. Refresh and access credentials stay inside the OAuth helper.
pub(crate) mod local;
use super::*;
use barlets::shortcut::Chord;
use native::clipboard::paste;
use std::path::Path;
use windows_sys::Win32::{
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::Shell::ShellExecuteW,
};
const CALLBACK: &str = "http://127.0.0.1:8000/callback";
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";
pub fn public_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|v| v.is_ascii_hexdigit())
}
pub fn built_in() -> Option<&'static str> {
    option_env!("BARLETS_SPOTIFY_CLIENT_ID").filter(|val| public_id(val))
}
pub fn connected() -> bool {
    storage::folder().is_ok_and(|base| base.join("spotify.dpapi").is_file())
}
pub fn dashboard(hwnd: HWND) -> bool {
    // Only the fixed Spotify developer dashboard is opened.
    unsafe {
        ShellExecuteW(
            hwnd,
            null(),
            wide(DASHBOARD).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
            > 32
    }
}
pub fn client_id(hwnd: HWND) -> Option<String> {
    if let Some(id) = built_in() {
        return Some(id.to_owned());
    }
    let id = paste(hwnd, 40)?;
    public_id(id.trim()).then(|| id.trim().to_owned())
}
pub fn copy_callback(hwnd: HWND) -> bool {
    native::clipboard::copy(hwnd, CALLBACK)
}
fn spotify_path(path: &Path) -> bool {
    let Some(local) = std::env::var_os("APPDATA") else {
        return false;
    };
    let classic = Path::new(&local).join("Spotify/Spotify.exe");
    if path == classic {
        return true;
    }
    let Some(base) = std::env::var_os("ProgramFiles") else {
        return false;
    };
    let Some(dir) = path.parent() else {
        return false;
    };
    if path
        .file_name()
        .is_none_or(|n| !n.eq_ignore_ascii_case("Spotify.exe"))
    {
        return false;
    }
    dir.parent() == Some(Path::new(&base).join("WindowsApps").as_path())
        && dir.file_name().and_then(|v| v.to_str()).is_some_and(|s| {
            s.starts_with("SpotifyAB.SpotifyMusic_") && s.ends_with("__zpdnekdrzrea0")
        })
}
fn verify_client(window: HWND) -> bool {
    // Query only the image path. No access to the process address space, titles or playlists.
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 || pid == 0 {
            return false;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut count = path.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut count) != 0;
        CloseHandle(h);
        ok && String::from_utf16(&path[..count as usize]).is_ok_and(|v| spotify_path(Path::new(&v)))
    }
}
fn desktop() -> Option<HWND> {
    // Fail closed on ambiguous windows. Never take the first browser with a matching title.
    let mut found = None;
    for class in ["Chrome_WidgetWin_1", "Chrome_WidgetWin_0"] {
        let name = wide(class);
        let mut w = null_mut();
        loop {
            w = unsafe { FindWindowExW(null_mut(), w, name.as_ptr(), null()) };
            if w.is_null() {
                break;
            }
            if unsafe { IsWindowVisible(w) } == 0 || !verify_client(w) {
                continue;
            }
            if found.replace(w).is_some() {
                return None;
            }
        }
    }
    found
}
pub fn paste_chord(hwnd: HWND) -> Option<Chord> {
    binding(&paste(hwnd, 128)?)
}
const COMMANDS: &[&str] = &[
    "Like/Dislike Song",
    "Like song",
    "Save to Liked Songs",
    "Add to Liked Songs",
    "Remove from Liked Songs",
    "Save to Your Library",
    "Нравится / Не нравится",
    "Сохранить в любимые треки",
    "Добавить в любимые треки",
    "Удалить из любимых треков",
];
fn binding(s: &str) -> Option<Chord> {
    if s.len() > 192 || s.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let s = s.trim();
    Chord::parse(s).or_else(|| {
        COMMANDS.iter().find_map(|name| {
            let rest = s
                .strip_prefix(name)?
                .trim_start_matches([' ', ':', '\t', '\u{b7}']);
            let key = rest
                .strip_prefix('(')
                .and_then(|v| v.strip_suffix(')'))
                .unwrap_or(rest);
            Chord::parse(key)
        })
    })
}
/// Only compare explicit bindings reported by the verified playback bar.
/// A disagreement between accelerator and tooltip needs user input.
fn consistent_binding(mut keys: impl Iterator<Item = Chord>) -> Option<Chord> {
    let first = keys.next()?;
    keys.all(|other| other == first).then_some(first)
}
pub fn discover() -> Option<Chord> {
    local::discover(desktop()? as usize)
}

/// A late desktop response can update the icon. Only a click directly in
/// the strip may present a problem, while the same window still has focus.
#[derive(Clone, Copy, Default)]
pub(super) struct Feedback(Option<(usize, usize)>);
impl Feedback {
    fn capture(strip: bool, epoch: usize, foreground: usize) -> Self {
        Self((strip && foreground != 0).then_some((epoch, foreground)))
    }
    fn may_open(self, epoch: usize, foreground: usize) -> bool {
        self.0 == Some((epoch, foreground))
    }
}
/// Read held modifiers only for the focused shortcut editor or at the instant
/// the user asks for an action. No global interception or registration.
pub fn record(key: u16) -> Option<Chord> {
    let held = |v: u16| unsafe { GetKeyState(i32::from(v)) < 0 };
    if held(VK_LWIN) || held(VK_RWIN) {
        return None;
    }
    Chord::from_parts(held(VK_CONTROL), held(VK_MENU), held(VK_SHIFT), key)
}
fn idle_modifiers(shortcut: Chord) -> bool {
    [VK_SHIFT, VK_MENU, VK_CONTROL, VK_LWIN, VK_RWIN]
        .into_iter()
        .chain(shortcut.keys())
        .all(|key| unsafe { GetAsyncKeyState(key as i32) >= 0 })
}
fn chord(shortcut: Chord) -> Vec<INPUT> {
    let press = shortcut.keys().map(|key| (key, 0));
    let release = shortcut.keys().rev().map(|key| (key, KEYEVENTF_KEYUP));
    press
        .chain(release)
        .map(|(key, action)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    dwFlags: action,
                    ..Default::default()
                },
            },
        })
        .collect()
}
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Send,
    Cancel,
}
fn next_step(elapsed: u128, iconic: bool, focused: bool, prior: bool) -> Step {
    if elapsed > 500 || (!focused && !prior) {
        Step::Cancel
    } else if iconic || !focused {
        Step::Wait
    } else {
        Step::Send
    }
}
pub(super) const T_SHORTCUT: usize = 11;
pub(super) struct Dispatch {
    target: HWND,
    previous: HWND,
    revision: u64,
    shortcut: Chord,
    started: std::time::Instant,
}
impl Dispatch {
    fn start(revision: u64, shortcut: Chord, previous: HWND) -> Result<Self, &'static str> {
        let target = desktop().ok_or("Откройте приложение Spotify на этом ПК")?;
        if !idle_modifiers(shortcut) {
            return Err("Отпустите клавиши и повторите");
        }
        // Restoration and foreground activation are asynchronous when Spotify
        // belongs to another thread. Never wait for it in the window callback.
        unsafe {
            if GetForegroundWindow() != previous {
                return Err("Активное окно сменилось");
            }
            if IsIconic(target) != 0 {
                if ShowWindowAsync(target, SW_RESTORE) == 0 {
                    return Err("Разверните окно Spotify");
                }
            } else if previous != target && SetForegroundWindow(target) == 0 {
                return Err("Откройте Spotify и повторите");
            }
        }
        Ok(Self {
            target,
            previous,
            revision,
            shortcut,
            started: std::time::Instant::now(),
        })
    }
    fn advance(&self) -> Result<Step, &'static str> {
        let keys = chord(self.shortcut);
        // No input hooks. Only one explicit action, only while the intended
        // official client owns the foreground. Never retry a partial send.
        unsafe {
            let foreground = GetForegroundWindow();
            let step = next_step(
                self.started.elapsed().as_millis(),
                IsIconic(self.target) != 0,
                foreground == self.target,
                foreground == self.previous,
            );
            if step != Step::Send {
                return Ok(step);
            }
            if !verify_client(self.target)
                || !idle_modifiers(self.shortcut)
                || GetForegroundWindow() != self.target
            {
                return Ok(Step::Cancel);
            }
            if SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32)
                != keys.len() as u32
            {
                return Err("Spotify не принял сочетание клавиш");
            }
        }
        Ok(Step::Send)
    }
}
impl Host {
    pub(super) fn invalidate_favorite(&mut self) {
        self.liked.advance();
        self.ui.checking_liked = false;
        self.ui.favorite = Favorite::Unknown;
        self.ui.spotify_notice.clear();
        if !self.ui.cfg.spotify_library {
            self.ui.saving = false;
            self.shortcut = None;
            self.delivery = None;
            unsafe {
                KillTimer(self.control.raw, T_SHORTCUT);
            }
        }
    }
    pub(super) fn read_liked(&mut self) {
        if self.ui.saving
            || self.ui.authorizing
            || self.ui.checking_liked
            || self.ui.cfg.spotify_library
            || !self.ui.spotify_track()
            || self.mode.isolated()
        {
            return;
        }
        self.local_favorite(local::Task::Read);
    }
    pub(super) fn local_favorite(&mut self, task: local::Task) {
        let Some(selection) = self.ui.track.selection() else {
            return;
        };
        if self.mode.isolated() || self.ui.cfg.spotify_library {
            return;
        }
        self.favorite_feedback = Feedback::capture(
            self.page.is_none() && matches!(task, local::Task::Set(_)),
            self.popup_epoch,
            unsafe { GetForegroundWindow() } as usize,
        );
        self.ui.checking_liked = task == local::Task::Read;
        self.ui.saving = !self.ui.checking_liked;
        self.tx.desktop_favorite(local::Request {
            id: self.liked.advance(),
            revision: self.ui.track.revision,
            gate: self.liked.clone(),
            selection,
            task,
        });
        self.repaint_widget(Widget::Player);
        if matches!(self.page, Some(Page::Media | Page::Spotify)) {
            self.fly.repaint();
        }
    }
    pub(super) fn apply_liked(&mut self, reply: local::Reply) {
        use local::{Outcome, Task};
        if !self.liked.applies(&reply, self.ui.track.revision)
            || self.ui.cfg.spotify_library
            || !self.ui.spotify_track()
        {
            return;
        }
        self.liked.advance();
        self.ui.checking_liked = false;
        self.ui.saving = false;
        self.ui.favorite = reply.outcome.state();
        if reply.task == Task::BeforeKey {
            if let Some((id, _, _, _)) = self.shortcut {
                if !matches!(reply.outcome, Outcome::Mismatch | Outcome::Cancelled)
                    && self.media.as_ref().is_some_and(|m| m.check_spotify(id))
                {
                    self.ui.saving = true;
                    return;
                }
                self.shortcut = None;
                self.key_error("Не удалось сверить трек со Spotify");
            }
            return;
        }
        if reply.task != Task::Read {
            self.last_shortcut = Some(std::time::Instant::now());
        }
        let note = reply.outcome.note();
        if !self.ui.detecting_shortcut && !self.ui.recording_shortcut {
            self.ui.spotify_notice = note.into();
        }
        if self.page == Some(Page::Media) && reply.task != Task::Read {
            self.message(note);
        }
        if matches!(reply.task, Task::Set(_))
            && matches!(
                reply.outcome,
                Outcome::Unavailable
                    | Outcome::Mismatch
                    | Outcome::Ambiguous
                    | Outcome::Unconfirmed
            )
            && self.page.is_none()
            && self
                .favorite_feedback
                .may_open(self.popup_epoch, unsafe { GetForegroundWindow() } as usize)
        {
            self.open(Page::Media);
            self.message(note);
        }
        self.repaint_widget(Widget::Player);
        if matches!(self.page, Some(Page::Media | Page::Spotify)) {
            self.fly.repaint();
        }
    }
    fn key_error(&mut self, issue: &str) {
        self.ui.saving = false;
        if self.page != Some(Page::Spotify) {
            self.open(Page::Spotify);
        }
        self.message(issue);
        self.repaint();
    }
    pub(super) fn begin_shortcut(&mut self, revision: u64, shortcut: Chord, previous: HWND) {
        match Dispatch::start(revision, shortcut, previous) {
            Ok(delivery) => {
                self.delivery = Some(delivery);
                self.ui.saving = true;
                self.advance_shortcut()
            }
            Err(problem) => self.key_error(problem),
        }
    }
    pub(super) fn advance_shortcut(&mut self) {
        let Some(delivery) = self.delivery.take() else {
            return;
        };
        if self.mode.isolated()
            || !self.ui.cfg.media
            || !self.ui.spotify_track()
            || self.ui.track.revision != delivery.revision
            || self.ui.cfg.chord() != delivery.shortcut
        {
            self.ui.saving = false;
            self.repaint();
            return;
        }
        match delivery.advance() {
            Ok(Step::Wait) => {
                // A short-lived timer exists only while restoring a minimized player.
                if unsafe { SetTimer(self.control.raw, T_SHORTCUT, 25, None) } != 0 {
                    self.delivery = Some(delivery);
                } else {
                    self.key_error("Не удалось дождаться окна Spotify")
                }
            }
            Ok(Step::Send) => {
                self.last_shortcut = Some(std::time::Instant::now());
                let before = match self.ui.favorite {
                    Favorite::Saved => Some(true),
                    Favorite::Absent => Some(false),
                    _ => None,
                };
                self.close();
                self.local_favorite(local::Task::AfterKey {
                    before,
                    window: delivery.target as usize,
                });
            }
            Ok(Step::Cancel) => {
                self.ui.saving = false;
                self.repaint();
                if self.page == Some(Page::Spotify) {
                    self.message("Сменилось окно. Сочетание отменено")
                }
            }
            Err(problem) => self.key_error(problem),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accept_only_a_public_id_shape() {
        assert!(public_id("1234567890abcdef1234567890abcdef"));
        for text in [
            "",
            "xyz",
            "abc def",
            "https://example.com",
            "1234567890abcdef1234567890abcdef!",
        ] {
            assert!(!public_id(text))
        }
    }

    #[test]
    fn custom_combination_has_matching_key_ups_in_reverse_order() {
        let shortcut = Chord::parse("Ctrl+Alt+Shift+7").unwrap();
        let keys = chord(shortcut);
        assert_eq!(keys.len(), 8);
        for (i, key) in [VK_CONTROL, VK_MENU, VK_SHIFT, VK_7]
            .into_iter()
            .enumerate()
        {
            // The input builder initializes only the keyboard arm of this union.
            unsafe {
                assert_eq!(keys[i].Anonymous.ki.wVk, key);
                assert_eq!(keys[7 - i].Anonymous.ki.wVk, key);
                assert_eq!(keys[7 - i].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
            }
        }
    }
    #[test]
    fn shortcut_discovery_requires_a_single_consistent_binding() {
        let one = Chord::parse("Ctrl+Shift+L");
        assert_eq!(
            consistent_binding(["", "Like song"].into_iter().filter_map(binding)),
            None
        );
        assert_eq!(
            consistent_binding(
                ["Ctrl+Shift+L", "Like song (Ctrl+Shift+L)"]
                    .into_iter()
                    .filter_map(binding)
            ),
            one
        );
        assert_eq!(
            consistent_binding(
                ["Alt+Shift+B", "Ctrl+Shift+L"]
                    .into_iter()
                    .filter_map(binding)
            ),
            None
        );
    }
    #[test]
    fn late_favorite_errors_never_reopen_dismissed_or_replaced_windows() {
        let strip = Feedback::capture(true, 3, 101);
        assert!(strip.may_open(3, 101));
        assert!(!strip.may_open(4, 101));
        assert!(!strip.may_open(3, 102));
        assert!(!Feedback::capture(false, 3, 101).may_open(3, 101));
        assert!(!Feedback::capture(true, 3, 0).may_open(3, 0));
    }
    #[test]
    fn parse_only_the_verified_windows_action_or_plain_shortcut() {
        let key = Chord::parse("Ctrl+Shift+L");
        assert_eq!(binding("Like/Dislike Song  Ctrl+Shift+L"), key);
        assert_eq!(binding("Ctrl + Shift + L"), key);
        assert_eq!(binding("Сохранить в любимые треки (Ctrl+Shift+L)"), key);
        assert_eq!(binding("Go to Liked Songs Alt+Shift+S"), None);
        assert_eq!(binding("Like/Dislike Song Ctrl+Shift+L\nAlt+B"), None);
    }
    #[test]
    #[ignore = "read the current Spotify accelerator only; never activate or send keys"]
    fn inspect_spotify_binding_read_only() {
        let start = std::time::Instant::now();
        let value = discover();
        eprintln!(
            "Spotify exposes a compatible accelerator = {} in {:?}",
            value.is_some(),
            start.elapsed()
        );
    }
    #[test]
    fn activation_is_bounded_and_never_targets_a_different_foreground_window() {
        assert_eq!(next_step(10, true, false, true), Step::Wait);
        assert_eq!(next_step(600, true, true, true), Step::Cancel);
        assert_eq!(next_step(51, false, true, true), Step::Send);
        assert_eq!(next_step(78, false, false, false), Step::Cancel);
        assert_eq!(next_step(90, false, false, true), Step::Wait);
        assert_eq!(next_step(540, false, true, true), Step::Cancel);
    }
    #[test]
    fn matching_does_not_trust_a_window_name() {
        assert!(!spotify_path(Path::new("C:/tmp/Spotify.exe")));
        assert!(!spotify_path(Path::new("Spotify.exe")));
    }
    #[test]
    fn chord_has_exactly_three_balanced_keys_and_no_extra_steps() {
        let keys = chord(Chord::DEFAULT);
        for (i, key) in [VK_MENU, VK_SHIFT, VK_B].into_iter().enumerate() {
            // All INPUTs were initialized as KEYBDINPUT by chord().
            unsafe {
                assert_eq!(keys[i].Anonymous.ki.wVk, key);
                assert_eq!(keys[i].Anonymous.ki.dwFlags, 0);
                assert_eq!(keys[5 - i].Anonymous.ki.wVk, key);
                assert_eq!(keys[5 - i].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
            }
        }
    }
    #[test]
    #[ignore = "requires one open Spotify desktop client; does not activate or control it"]
    fn check_desktop_target() {
        let w = desktop().expect("unambiguous official Spotify window");
        assert!(verify_client(w));
    }
}
