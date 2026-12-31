//! Single stable-channel timer. Launch WinHTTP, hashing and installation only
//! in a short-lived child. An isolated render must never read or write state.
use super::{
    Action, Detail, Host, Page, Section, now,
    worker::{Relay, Update},
};
use barlets::{
    notice::Notice,
    storage::{self, wide},
    updates::{
        Activity, Check, Dashboard, MAX_DOWNLOAD, REPOSITORY, Record, Reply, Scheduler, Trigger,
        Version,
    },
};
use std::{
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    ptr::null,
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
    UI::{
        Shell::ShellExecuteW,
        WindowsAndMessaging::{KillTimer, SW_SHOWNORMAL, SetTimer},
    },
};
pub(super) const T_UPDATE: usize = 21;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    Check(Trigger),
    Apply { automatic: bool },
}
impl Task {
    fn timeout(self) -> Duration {
        let check = Duration::from_secs(45);
        match self {
            Self::Check(_) => check,
            // Apply rechecks the manifest, then verifies, runs and cleans up
            // the installer. Give those steps their own time after download.
            Self::Apply { .. } => check + MAX_DOWNLOAD + Duration::from_secs(120),
        }
    }
}
pub(super) struct Controller {
    clock: Scheduler,
    boot: i64,
    retry_at: i64,
    armed: Option<i64>,
}
fn helper() -> Option<PathBuf> {
    if storage::PREVIEW {
        return None;
    }
    let file = std::env::current_exe()
        .ok()?
        .with_file_name("barlets-update.exe");
    file.is_file().then_some(file)
}
fn deployment(path: &std::path::Path) -> (bool, bool) {
    use barlets::updates::{INSTALLED_OWNER, PORTABLE_OWNER};
    let Some(versions) = path.parent().and_then(|p| p.parent()) else {
        return (false, false);
    };
    let Some(root) = versions.parent() else {
        return (false, false);
    };
    if versions.file_name().and_then(|s| s.to_str()) != Some("versions")
        || !root.join("Barlets.exe").is_file()
        || !(root.join("current.json").is_file() || root.join("trial.json").is_file())
    {
        return (false, false);
    }
    let mut tag = Vec::new();
    if std::fs::File::open(root.join(".barlets"))
        .and_then(|f| f.take(129).read_to_end(&mut tag))
        .is_err()
    {
        return (false, false);
    }
    (tag == INSTALLED_OWNER, tag == PORTABLE_OWNER)
}
fn blocked_version(helper: &std::path::Path) -> Option<Version> {
    // This local marker can only suppress a failed candidate. The helper
    // revalidates the signed manifest and active directory independently.
    #[derive(serde::Deserialize)]
    struct Status {
        blocked: Option<Version>,
    }
    let path = helper.parent()?.parent()?.parent()?.join("current.json");
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(8193)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 8192 {
        return None;
    }
    serde_json::from_slice::<Status>(&bytes).ok()?.blocked
}
impl Controller {
    pub(super) fn new(view: &mut Dashboard, isolated: bool) -> Self {
        if !isolated && let Some(path) = helper() {
            view.helper = true;
            (view.installed, view.portable) = deployment(&path);
            view.record = storage::updates();
            if view.managed() {
                view.record.reconcile(blocked_version(&path));
            }
            if matches!(view.record.status, Check::Release(v)|Check::RolledBack(v) if v<Version::current())
            {
                view.record = Record {
                    highest: view.record.highest,
                    ..Record::default()
                };
            }
        }
        let boot = now() + 12;
        Self {
            clock: Scheduler::new(view.record.last),
            boot,
            retry_at: boot,
            armed: None,
        }
    }
}
fn run(task: Task, version: Version) -> Option<Reply> {
    run_file(helper()?, task, version)
}
fn run_file(file: PathBuf, task: Task, version: Version) -> Option<Reply> {
    let verb = match task {
        Task::Check(_) => "--check",
        Task::Apply { automatic: true } => "--apply-auto",
        Task::Apply { automatic: false } => "--apply",
    };
    let mut child = Command::new(&file)
        .current_dir(file.parent()?)
        .args([verb, &version.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let limit = task.timeout().as_millis() as u32;
    // The helper emits one bounded JSON reply and never inherits an
    // interactive console. Only this worker waits, with no polling.
    if unsafe { WaitForSingleObject(child.as_raw_handle(), limit) } != WAIT_OBJECT_0 {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if !child.wait().ok()?.success() {
        return None;
    }
    let mut bytes = Vec::new();
    child
        .stdout
        .take()?
        .take(257)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(Reply::read(&bytes))
}
fn submit(tx: &Relay, task: Task, target: Version) -> bool {
    let out = tx.clone();
    thread::Builder::new()
        .name("release".into())
        .spawn(move || {
            let response = run(task, target).unwrap_or(Reply::State(Check::Failed));
            out.post(Update::Release(task, response));
        })
        .is_ok()
}
impl Host {
    pub(super) fn release_timer(&mut self, reset: bool) {
        if storage::PREVIEW || self.mode.isolated() {
            return;
        }
        let t = now();
        let cfg = &self.ui.cfg;
        let c = &mut self.updater;
        if reset {
            c.boot = t;
            c.retry_at = t;
        }
        let next = self.ui.program.next(
            &c.clock,
            cfg.check_updates,
            cfg.auto_install,
            t,
            c.boot,
            c.retry_at,
        );
        if !reset && next == c.armed {
            return;
        }
        c.armed = None;
        // SetTimer is cancelled by Host::timer before the callback runs.
        unsafe {
            KillTimer(self.control.raw, T_UPDATE);
            if let Some(at) = next {
                let delay = at.saturating_sub(t).clamp(0, 1800) as u32 * 1000;
                if SetTimer(self.control.raw, T_UPDATE, delay.max(100), None) != 0 {
                    c.armed = Some(at);
                }
            }
        }
    }
    pub(super) fn release_tick(&mut self) {
        self.updater.armed = None;
        let t = now();
        let cfg = &self.ui.cfg;
        if !self.mode.isolated()
            && self.ui.program.helper
            && cfg.check_updates
            && self.ui.program.activity == Activity::Idle
        {
            if self.updater.clock.deadline(true, t) == Some(t) {
                self.check_release(Trigger::Automatic);
            } else if t >= self.updater.retry_at {
                self.auto_release(t);
            }
        }
        self.release_timer(false);
    }
    fn auto_release(&mut self, t: i64) -> bool {
        let cfg = &self.ui.cfg;
        if self.mode.isolated()
            || !self
                .ui
                .program
                .automatic_ready(cfg.check_updates, cfg.auto_install, t)
        {
            return false;
        }
        // Only unfinished Barlets actions can defer a restart. Playback, user
        // input and an open settings window do not delay an accepted update.
        if self.ready_to_restart() {
            self.install_release(true);
        } else {
            self.updater.retry_at = t + 5;
        }
        true
    }
    pub(super) fn enable_automatic(&mut self) {
        let t = now();
        self.updater.retry_at = t;
        if !self.auto_release(t)
            && self
                .updater
                .clock
                .last()
                .is_none_or(|last| last > t || t - last >= 30)
        {
            self.check_release(Trigger::Manual);
        }
        self.release_timer(false);
    }
    fn check_release(&mut self, trigger: Trigger) {
        if self.mode.isolated()
            || !self.ui.program.helper
            || self.ui.program.activity != Activity::Idle
        {
            return;
        }
        let clock = &mut self.updater.clock;
        if !clock.begin(trigger, self.ui.cfg.check_updates, now()) {
            if trigger == Trigger::Manual {
                self.message(barlets::tr!(app_cooldown));
            }
            return;
        }
        if trigger == Trigger::Manual {
            self.ui.refreshes.start(Action::CheckNow);
        }
        let view = &mut self.ui.program;
        view.activity = Activity::Checking;
        view.record.last = clock.last();
        view.record.status = Check::Waiting;
        let _ = storage::save("updates", &view.record);
        let task = Task::Check(trigger);
        if !submit(&self.tx, task, view.record.floor()) {
            self.release_result(task, Reply::State(Check::Failed));
        }
        self.release_timer(false);
        if self.page == Some(Page::Settings) {
            self.fly.repaint();
        }
    }
    fn install_release(&mut self, automatic: bool) {
        if !self.ready_to_restart() {
            if !automatic {
                self.message(barlets::tr!(app_finish_action));
            }
            return;
        }
        let view = &mut self.ui.program;
        if self.mode.isolated()
            || !view.helper
            || !view.managed()
            || view.activity != Activity::Idle
        {
            return;
        }
        let Some(version) = view.record.offer() else {
            return;
        };
        view.record.attempted = Some(version);
        if storage::save("updates", &view.record).is_err() {
            view.record.attempted = None;
            view.record.complete(Check::Failed);
            if !automatic {
                self.message(barlets::tr!(app_update_state));
            }
            return;
        }
        view.activity = Activity::Downloading;
        let task = Task::Apply { automatic };
        if !submit(&self.tx, task, version) {
            self.release_result(task, Reply::State(Check::Failed));
        }
        self.release_timer(false);
        if self.page == Some(Page::Settings) {
            self.fly.repaint();
        }
    }
    pub(super) fn release_result(&mut self, task: Task, response: Reply) {
        self.updater.clock.finish();
        if matches!(task, Task::Check(Trigger::Manual)) {
            let ok = matches!(
                response,
                Reply::State(Check::Release(_) | Check::Ahead(_) | Check::Unpublished)
            );
            self.ui.refreshes.finish(Action::CheckNow, ok);
        }
        let view = &mut self.ui.program;
        view.activity = Activity::Idle;
        let mut notify = None;
        match (task, response) {
            (Task::Check(trigger), Reply::State(result)) => {
                view.record.complete(result);
                self.updater.retry_at = now();
                if trigger == Trigger::Automatic
                    && self.ui.cfg.notify_release(*view)
                    && view.record.should_notify()
                    && self.ui.notice.is_none()
                    && self.page.is_none()
                    && super::native::notifications_allowed()
                {
                    notify = view.record.offer();
                    view.record.notified = notify;
                }
            }
            (Task::Apply { .. }, reply) => view.finish_apply(reply),
            _ => view.record.complete(Check::Failed),
        }
        let _ = storage::save("updates", &view.record);
        if matches!(task, Task::Check(_)) {
            self.auto_release(now());
        }
        if let Some(v) = notify {
            self.show_notice(Notice::Update {
                version: v.to_string(),
            });
        }
        self.release_timer(false);
        if self.page == Some(Page::Settings) {
            self.fly.repaint();
        }
    }
    pub(super) fn release_action(&mut self, action: Action) {
        if self.page != Some(Page::Settings) || self.ui.section != Section::App {
            return;
        }
        if self.mode.isolated() {
            self.message(barlets::tr!(app_demo_install));
            return;
        }
        match action {
            Action::CheckNow => self.check_release(Trigger::Manual),
            Action::InstallUpdate => self.install_release(false),
            Action::OpenRelease | Action::Releases => {
                let url = if let Detail::Release(release) = self.ui.detail {
                    let Some(link) = release.url() else {
                        return;
                    };
                    link
                } else if action == Action::OpenRelease {
                    let Some(v) = self.ui.program.record.offer() else {
                        return;
                    };
                    format!("https://github.com/{REPOSITORY}/releases/tag/v{v}")
                } else {
                    format!("https://github.com/{REPOSITORY}/releases")
                };
                // Only an explicit link click can open this fixed repository.
                if unsafe {
                    ShellExecuteW(
                        self.fly.raw,
                        null(),
                        wide(&url).as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    )
                } as isize
                    <= 32
                {
                    self.message(barlets::tr!(app_github_failed));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helper_wait_covers_recheck_download_install_and_cleanup() {
        let check = Task::Check(Trigger::Automatic).timeout();
        assert_eq!(check, Duration::from_secs(45));
        for automatic in [false, true] {
            let apply = Task::Apply { automatic }.timeout();
            assert!(apply >= check + barlets::updates::MAX_DOWNLOAD + Duration::from_secs(120));
            assert!(apply.as_secs() < barlets::updates::INTERVAL as u64);
        }
    }
    #[test]
    fn an_unmarked_developer_folder_never_enables_silent_updates() {
        let path = std::env::current_exe().unwrap();
        assert_eq!(deployment(&path), (false, false));
        let mut view = Dashboard::default();
        let _ = Controller::new(&mut view, true);
        assert!(!view.helper);
    }
    #[test]
    #[ignore = "Uses the real release helper and makes one anonymous GitHub check"]
    fn check_private_release_endpoint() {
        let file = std::env::current_dir()
            .unwrap()
            .join("delivery/target/release/barlets-update.exe");
        let outcome = run_file(file, Task::Check(Trigger::Manual), Version::current());
        assert!(
            matches!(
                outcome,
                Some(Reply::State(
                    Check::Unpublished | Check::Release(_) | Check::Ahead(_)
                ))
            ),
            "{outcome:?}"
        );
    }
}
