//! Desktop integration test. The test binary never registers an install.
//! The sole substituted boundary is the predecessor's network transport
//! (tools/rehearse-update.ps1). The downloaded setup is the signed release.
use super::*;
use crate::files::{self, tests::Temp};
use barlets::{
    canvas::px,
    storage::Settings,
    updates::{Check, PORTABLE_OWNER, Record, Version},
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Confirm,
    Enable,
    Silent,
    Scheduled,
}

fn wait_for<T>(why: &str, mut attempt: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = attempt() {
            return value;
        }
        assert!(Instant::now() < end, "Timeout: {why}");
        thread::sleep(Duration::from_millis(40));
    }
}

fn click(window: HWND, pid: u32, x: i32, y: i32) {
    click_in("Flyout", window, pid, x, y);
}
fn click_in(class: &str, window: HWND, pid: u32, x: i32, y: i32) {
    thread::sleep(Duration::from_millis(160));
    assert_eq!(anchor(&format!("{CLASS}.{class}")), Some((window, pid)));
    // DPI-scaled window messages target only the test child's verified HWND.
    unsafe {
        let dpi = GetDpiForWindow(window);
        let point = (px(x, dpi) | (px(y, dpi) << 16)) as isize;
        assert_ne!(PostMessageW(window, WM_LBUTTONDOWN, 1, point), 0);
        assert_ne!(PostMessageW(window, WM_LBUTTONUP, 0, point), 0);
    }
}

fn local_profile(t: &Tree, mode: Mode) -> PathBuf {
    let profile = t.base.join("App Data");
    let prefs = profile.join("Barlets");
    fs::create_dir_all(&prefs).unwrap();
    let cfg = Settings {
        battery: false,
        bluetooth: false,
        ai: false,
        media: false,
        mixer: false,
        microphone: false,
        speed: false,
        light: true,
        follow_windows: false,
        control_gap: 7,
        check_updates: mode == Mode::Scheduled,
        auto_install: mode == Mode::Scheduled,
        release_notice: mode != Mode::Silent,
        notice_secs: 5,
        ..Settings::default()
    };
    fs::write(
        prefs.join("settings.json"),
        serde_json::to_vec(&cfg).unwrap(),
    )
    .unwrap();
    profile
}

fn visible(class: &str, pid: u32) -> Option<HWND> {
    anchor(&format!("{CLASS}.{class}"))
        .filter(|(w, id)| *id == pid && unsafe { IsWindowVisible(*w) != 0 })
        .map(|pair| pair.0)
}

fn verify_update_notice(mode: Mode, control: HWND, pid: u32) {
    use windows_sys::Win32::UI::{Input::KeyboardAndMouse::VK_ESCAPE, Shell::*};
    let toast = || visible("Notification", pid);
    if matches!(mode, Mode::Confirm | Mode::Silent) {
        thread::sleep(Duration::from_millis(400));
        assert!(toast().is_none(), "{mode:?} unexpectedly showed a toast");
        return;
    }
    let mut state = 0;
    // A locked, full-screen or non-interactive desktop may suppress all alerts.
    if unsafe { SHQueryUserNotificationState(&mut state) } < 0
        || !matches!(state, QUNS_ACCEPTS_NOTIFICATIONS | QUNS_APP)
    {
        thread::sleep(Duration::from_millis(400));
        assert!(toast().is_none());
        eprintln!("{mode:?}: notification held while the shell is unavailable");
        return;
    }
    let window = wait_for("automatic update confirmation", toast);
    assert_ne!(unsafe { GetForegroundWindow() }, window);
    assert!(visible("Flyout", pid).is_none());
    if mode == Mode::Enable {
        click_in("Notification", window, pid, 230, 48);
        let fly = wait_for("release notes", || visible("Flyout", pid));
        assert!(toast().is_none());
        // Escape from the release returns to Updates, then General, then closes.
        for open in [true, true, false] {
            thread::sleep(Duration::from_millis(350));
            assert_eq!(visible("Flyout", pid), Some(fly));
            // Only dispatch to the verified temporary app's window.
            unsafe {
                PostMessageW(fly, WM_KEYDOWN, VK_ESCAPE as usize, 0);
            }
            thread::sleep(Duration::from_millis(150));
            assert_eq!(visible("Flyout", pid).is_some(), open);
        }
    } else {
        let shown = Instant::now();
        wait_for("notification timeout", || toast().is_none().then_some(()));
        assert!((4..8).contains(&shown.elapsed().as_secs()));
    }
    assert_eq!(anchor(CLASS), Some((control, pid)));
    // Replaying the same completion must not bring the notification back.
    unsafe {
        PostMessageW(control, AUTO_UPDATED, pid as usize, 0);
    }
    thread::sleep(Duration::from_millis(350));
    assert!(toast().is_none());
    eprintln!("{mode:?}: one non-activating completion toast verified");
}

fn predecessor(tree: &Tree) -> Slot {
    let _guard = tree.lock(true).unwrap();
    fs::write(tree.base.join(".barlets"), PORTABLE_OWNER).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/rehearsal/target/debug");
    let old = tree.stage(&files::tests::bundle("0.0.0")).unwrap();
    for file in [files::MAIN, files::UPDATER, files::CONTENT[0]] {
        fs::copy(fixture.join(file), tree.dir(old).join(file))
            .expect("prepare the predecessor with tools/rehearse-update.ps1 -BuildOnly");
    }
    let initial = State {
        schema: 1,
        active: old,
        previous: None,
        options: Options::default(),
        blocked: None,
    };
    tree.record(&initial).unwrap();
    tree.replace_entry_points(old).unwrap();
    old
}

struct Clean<'a>(&'a Tree);
impl Drop for Clean<'_> {
    fn drop(&mut self) {
        let t = self.0;
        if let Ok(Some(state)) = t.read() {
            let _ = stop_named(CLASS, Some(&t.program(state.active)), None);
        }
    }
}

// Mount the same isolated profile on restoration, even if a candidate fails.
struct Isolated<'a>(&'a Path);
impl System for Isolated<'_> {
    fn preflight(&self, t: &Tree, before: Option<State>, opts: Option<Options>) -> Result<()> {
        Windows::portable_host().preflight(t, before, opts)
    }
    fn configure(&mut self, t: &Tree, before: Option<State>, after: Option<State>) -> Result<()> {
        Windows::portable_host().configure(t, before, after)
    }
    fn stop(&mut self, t: &Tree, old: Option<Slot>) -> Result<bool> {
        Windows::portable_host().stop(t, old)
    }
    fn start(&mut self, t: &Tree, slot: Slot) -> Result<()> {
        let mut cmd = process(t, slot)?;
        cmd.env("LOCALAPPDATA", self.0);
        start_checked(cmd, CLASS, Duration::from_secs(8))
    }
}

fn run(mode: Mode) {
    assert!(
        anchor(CLASS).is_none(),
        "Close Barlets before running this test."
    );
    let dir = Temp::new();
    let t = &dir.0;
    let old = predecessor(t);
    let profile = local_profile(t, mode);
    let _cleanup = Clean(t);
    let prefs = profile.join("Barlets");
    let status = || {
        fs::read(prefs.join("updates.json"))
            .ok()
            .and_then(|v| serde_json::from_slice::<Record>(&v).ok())
    };
    let mut launch = process(t, old).unwrap();
    launch.env("LOCALAPPDATA", &profile);
    if mode != Mode::Scheduled {
        launch.arg("--updates");
    }
    let mut child = launch.spawn().unwrap();
    assert!(ready(&mut child, CLASS, Duration::from_secs(8)));
    let pid = child.id();
    let started = Instant::now();
    if mode != Mode::Scheduled {
        let w = wait_for("settings", || {
            anchor(&format!("{CLASS}.Flyout"))
                .filter(|(h, id)| *id == pid && unsafe { IsWindowVisible(*h) != 0 })
        })
        .0;
        match mode {
            Mode::Confirm => {
                click(w, pid, 561, 36);
                let found = wait_for("manual release check", || {
                    status().filter(|s| !matches!(s.status, Check::Waiting))
                });
                assert_eq!(found.status, Check::Release(Version::current()));
                thread::sleep(Duration::from_millis(450));
                assert_eq!(t.read().unwrap().unwrap().active, old);
                assert!(child.try_wait().unwrap().is_none());
                assert_eq!(status().unwrap().attempted, None);
                click(w, pid, 601, 138);
            }
            Mode::Enable | Mode::Silent => {
                // A manual-only profile has no auto-install control until
                // periodic checks are explicitly enabled.
                click(w, pid, 662, 221);
                wait_for("periodic checks enabled without auto-install", || {
                    let bytes = fs::read(prefs.join("settings.json")).ok()?;
                    let cfg: Settings = serde_json::from_slice(&bytes).ok()?;
                    (cfg.check_updates && !cfg.auto_install).then_some(())
                });
                click(w, pid, 662, 269);
            }
            Mode::Scheduled => unreachable!(),
        }
    }
    let finished = wait_for("replacement of the running child", || {
        if let Some(record) = status() {
            assert!(
                matches!(record.status, Check::Waiting | Check::Release(_)),
                "{mode:?} {:?}",
                record.status
            );
        }
        child.try_wait().unwrap()
    });
    assert!(finished.success());
    let state = wait_for("commit", || {
        let current = t.read().ok()??;
        (current.active.version == Version::current() && t.trial().ok()?.is_none())
            .then_some(current)
    });
    let (window, restarted) = anchor(CLASS).unwrap();
    assert_ne!(pid, restarted);
    assert!(query(window, false));
    assert!(same_path(
        &inspect(restarted).unwrap().1,
        &t.program(state.active)
    ));
    assert_eq!(state.options, Options::default());
    assert_eq!(state.previous, Some(old));
    let reloaded: Settings =
        serde_json::from_slice(&fs::read(prefs.join("settings.json")).unwrap()).unwrap();
    assert_eq!(reloaded.auto_install, mode != Mode::Confirm);
    assert_eq!(reloaded.check_updates, mode != Mode::Confirm);
    assert_eq!(reloaded.release_notice, mode != Mode::Silent);
    assert!(!reloaded.battery && reloaded.light && !reloaded.media);
    assert_eq!(reloaded.control_gap, 7);
    eprintln!(
        "{mode:?}: signed update, PID change and settings verified in {:?}",
        started.elapsed()
    );
    verify_update_notice(mode, window, restarted);
    if mode == Mode::Confirm {
        let mut host = Isolated(&profile);
        let invalid = files::tests::bundle("65535.65535.65535");
        let req = transaction::Request::Update(state.active.version);
        // An explicitly invalid executable fixture must recover the real app.
        assert_eq!(
            transaction::install(t, &mut host, &invalid, req),
            Err(Error::RolledBack)
        );
        let recovered = t.read().unwrap().unwrap();
        assert_eq!(recovered.active, state.active);
        assert_eq!(recovered.blocked, Some(invalid.version));
        let (healthy, id) = anchor(CLASS).unwrap();
        assert_ne!(id, restarted);
        assert!(
            query(healthy, false) && same_path(&inspect(id).unwrap().1, &t.program(state.active))
        );
        assert_eq!(
            transaction::install(t, &mut host, &invalid, req),
            Err(Error::Blocked)
        );
        assert_eq!(anchor(CLASS), Some((healthy, id)));
        assert!(visible("Notification", id).is_none());
        assert!(t.trial().unwrap().is_none());
        eprintln!("Restored the running signed version and blocked the failed candidate.");
    }
    assert_eq!(
        stop_named(CLASS, Some(&t.program(state.active)), None),
        Ok(true)
    );
    let _guard = wait_for("transaction exit", || t.lock(false).ok());
    // The launcher can confirm the new app before the old update helper
    // returns from waiting on setup. Only the test retires the rollback
    // directory this early. Keep the final cleanup and all other errors strict.
    wait_for("previous updater exit", || match t.delete(old) {
        Ok(()) => Some(()),
        Err(Error::Io) if t.dir(old).join(files::UPDATER).is_file() => None,
        Err(error) => panic!("failed to remove test predecessor: {error:?}"),
    });
    assert!(!t.dir(old).exists());
    t.delete(state.active).unwrap();
    t.clear().unwrap();
    for file in [
        "updates.json",
        "settings.json",
        "notice.json",
        "notifications.json",
    ] {
        let _ = fs::remove_file(prefs.join(file));
    }
    fs::remove_dir(&prefs).unwrap();
    fs::remove_dir(profile).unwrap();
}

#[test]
#[ignore = "tools/rehearse-update.ps1, a signed build and an idle desktop without another Barlets process"]
fn manual_auto_and_scheduled_updates_restart_the_signed_build() {
    if std::env::var("BARLETS_UPDATE_LIVE").as_deref() != Ok("1")
        || !Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/rehearsal/target/debug/barlets.exe")
            .exists()
    {
        eprintln!("Use tools/rehearse-update.ps1 to prepare the offline predecessor");
        return;
    }
    for mode in [Mode::Confirm, Mode::Enable, Mode::Silent, Mode::Scheduled] {
        run(mode);
    }
}
