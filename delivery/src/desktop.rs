//! Close a verified installed process, or an explicitly confirmed portable
//! copy that matches the exact staged application. Other processes stay open.
mod portable;
use crate::{
    files::{Error, Options, Result, Slot, State, Tree},
    shell,
    transaction::{self, System},
};
use barlets::{
    storage::{CLASS, wide},
    updates::HEALTH,
};
pub(crate) use portable::portable_offer;
use portable::{Portable, handoff};
use std::{
    ffi::OsString,
    fs,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr::null,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        QueryFullProcessImageNameW, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::*,
};
struct Process(HANDLE);
impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn anchor(class: &str) -> Option<(HWND, u32)> {
    // Windows owns the window. No process access until we know the specific class.
    unsafe {
        let window = FindWindowW(wide(class).as_ptr(), null());
        if window.is_null() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        (pid != 0).then_some((window, pid))
    }
}
fn query(window: HWND, idle: bool) -> bool {
    probe(window, usize::from(idle)) == 1
}
fn probe(window: HWND, kind: usize) -> usize {
    let mut mapped = 0;
    // A health reply is dispatched only after Host::start and its first layout.
    unsafe {
        if SendMessageTimeoutW(
            window,
            HEALTH,
            kind,
            0,
            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            500,
            &mut mapped,
        ) == 0
        {
            0
        } else {
            mapped
        }
    }
}
fn same_path(real: &Path, expected: &Path) -> bool {
    match (fs::canonicalize(real), fs::canonicalize(expected)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
pub(crate) fn stop_named(class: &str, expected: Option<&Path>, idle: bool) -> Result<bool> {
    let Some((window, pid)) = anchor(class) else {
        return Ok(false);
    };
    let path = expected.ok_or(Error::Conflict)?;
    let (process, image) = inspect(pid)?;
    if !same_path(&image, path) {
        return Err(Error::Conflict);
    }
    if idle && !query(window, true) {
        return Err(Error::Cancelled);
    }
    stop_checked(class, window, pid, process)?;
    Ok(true)
}
fn inspect(pid: u32) -> Result<(Process, PathBuf)> {
    // Limited query + synchronization only. WM_CLOSE always uses the same
    // window and process after checking its absolute executable path.
    unsafe {
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if raw.is_null() {
            return Err(Error::Conflict);
        }
        let process = Process(raw);
        let mut text = [0u16; 2048];
        let mut len = text.len() as u32;
        if QueryFullProcessImageNameW(process.0, 0, text.as_mut_ptr(), &mut len) == 0 {
            return Err(Error::Conflict);
        }
        Ok((
            process,
            PathBuf::from(OsString::from_wide(&text[..len as usize])),
        ))
    }
}
fn stop_checked(class: &str, window: HWND, pid: u32, process: Process) -> Result<()> {
    // The verified PID stays allocated while this synchronization handle is held.
    unsafe {
        if anchor(class) != Some((window, pid)) || PostMessageW(window, WM_CLOSE, 0, 0) == 0 {
            return Err(Error::Conflict);
        }
        if WaitForSingleObject(process.0, 8000) != WAIT_OBJECT_0 {
            return Err(Error::Busy);
        }
    }
    Ok(())
}
fn ready(child: &mut Child, class: &str, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return false;
        }
        if let Some((window, id)) = anchor(class)
            && id == child.id()
            && query(window, false)
        {
            thread::sleep(Duration::from_millis(300));
            return matches!(child.try_wait(), Ok(None))
                && anchor(class) == Some((window, id))
                && query(window, false);
        }
        thread::sleep(Duration::from_millis(60));
    }
    false
}
pub(crate) fn process(tree: &Tree, slot: Slot) -> Result<Command> {
    tree.check(slot)?;
    let mut command = Command::new(tree.program(slot));
    command
        .current_dir(tree.dir(slot))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}
#[derive(Default)]
pub struct Windows {
    idle: bool,
    portable_pid: Option<u32>,
    paused: Option<Portable>,
}
impl Windows {
    pub fn updater(idle: bool) -> Self {
        Self {
            idle,
            ..Self::default()
        }
    }
    pub(crate) fn interactive(portable_pid: Option<u32>) -> Self {
        Self {
            portable_pid,
            ..Self::default()
        }
    }
    pub(crate) fn restore_portable(&mut self) -> Result<()> {
        if let Some(portable) = self.paused.take()
            && anchor(CLASS).is_none()
        {
            start_checked(portable.resume(), CLASS, Duration::from_secs(8))
                .map_err(|_| Error::Recovery)?;
        }
        Ok(())
    }
}
impl System for Windows {
    fn preflight(&self, tree: &Tree, before: Option<State>, opts: Option<Options>) -> Result<()> {
        shell::preflight(tree, before, opts)
    }
    fn configure(
        &mut self,
        tree: &Tree,
        before: Option<State>,
        after: Option<State>,
    ) -> Result<()> {
        shell::configure(tree, before, after)
    }
    fn stop(&mut self, tree: &Tree, expected: Option<Slot>) -> Result<bool> {
        if expected.is_none()
            && let Some(pid) = self.portable_pid.take()
        {
            let trial = tree
                .trial()?
                .filter(|trial| trial.before.is_none())
                .ok_or(Error::Conflict)?;
            self.paused = handoff(CLASS, pid, &tree.program(trial.after.active))?;
            return Ok(self.paused.is_some());
        }
        let answer = stop_named(
            CLASS,
            expected.map(|s| tree.program(s)).as_deref(),
            self.idle,
        );
        if self.idle && answer == Ok(false) {
            return Err(Error::Cancelled);
        }
        self.idle = false;
        answer
    }
    fn start(&mut self, tree: &Tree, slot: Slot) -> Result<()> {
        start_checked(process(tree, slot)?, CLASS, Duration::from_secs(12))
    }
}
pub(crate) fn start_checked(mut command: Command, class: &str, timeout: Duration) -> Result<()> {
    let mut child = command.spawn().map_err(|_| Error::Launch)?;
    if ready(&mut child, class, timeout) {
        return Ok(());
    }
    // This is exclusively the still-unready child of our own install transaction.
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
        let _ = child.wait();
    }
    Err(Error::Launch)
}
fn forwarded(value: &str) -> bool {
    matches!(
        value,
        "--settings"
            | "--battery"
            | "--limits"
            | "--media"
            | "--speed"
            | "--mixer"
            | "--updates"
            | "--quit"
    )
}
pub fn launch() -> Result<()> {
    let tree = shell::tree()?;
    if !same_path(&std::env::current_exe()?, &tree.launcher()) {
        return Err(Error::Invalid);
    }
    let _guard = tree.lock(false)?;
    transaction::recover(&tree, &mut Windows::default())?;
    let state = tree.read()?.ok_or(Error::Invalid)?;
    let mut cmd = process(&tree, state.active)?;
    if let Some(value) = std::env::args().nth(1).filter(|v| forwarded(v)) {
        cmd.arg(value);
    }
    cmd.spawn()?;
    Ok(())
}
pub fn report(message: &str) {
    // Last-resort error path for a broken installation with no usable UI.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(message).as_ptr(),
            wide("Barlets").as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_does_not_forward_setup_or_unknown_arguments() {
        for flag in ["--battery", "--updates", "--settings", "--quit"] {
            assert!(forwarded(flag));
        }
        for v in [
            "--uninstall",
            "--install",
            "--update",
            "--smoke",
            "--display bad",
            "--demo",
            "",
        ] {
            assert!(!forwarded(v));
        }
    }
    #[test]
    fn only_a_matching_local_barlets_executable_is_eligible_for_handoff() {
        let root = crate::files::tests::Temp::new();
        let base = &root.0.base;
        fs::create_dir(base).unwrap();
        let fixture = base.join("barlets.exe");
        let candidate = base.join("candidate.exe");
        let wrong_name = base.join("other.exe");
        fs::write(&candidate, b"verified payload").unwrap();
        fs::write(&fixture, b"payload is wrong").unwrap();
        fs::write(&wrong_name, b"verified payload").unwrap();
        assert!(Portable::verify(&wrong_name, &candidate).is_err());
        assert!(Portable::verify(&fixture, &candidate).is_err());
        fs::write(&fixture, b"verified payload").unwrap();
        let portable = Portable::verify(&fixture, &candidate).unwrap();
        assert!(fs::write(&fixture, b"change").is_err());
        drop(portable);
        for f in [fixture, candidate, wrong_name] {
            fs::remove_file(f).unwrap();
        }
    }

    #[test]
    #[ignore = "Checks a portable handoff on the isolated smoke class only"]
    fn switching_requires_the_observed_pid_and_an_exact_binary() {
        let exe = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target/release/barlets.exe");
        let class = "Barlets.Smoke.v1";
        assert!(anchor(class).is_none());
        let mut h = Command::new(&exe).arg("--smoke").spawn().unwrap();
        assert!(ready(&mut h, class, Duration::from_secs(8)));
        let id = h.id();
        assert_eq!(portable_offer(class), Some(id));
        let wrong = exe.with_file_name("barlets-feed.exe");
        assert!(handoff(class, id.wrapping_add(1), &exe).is_err());
        assert!(handoff(class, id, &wrong).is_err());
        assert!(h.try_wait().unwrap().is_none());
        let stopped = handoff(class, id, &exe).unwrap().unwrap();
        assert!(h.wait().unwrap().success());
        let mut restored = stopped.resume().arg("--smoke").spawn().unwrap();
        assert!(ready(&mut restored, class, Duration::from_secs(8)));
        assert_eq!(stop_named(class, Some(&exe), false), Ok(true));
        assert!(restored.wait().unwrap().success());
        assert!(handoff(class, id, &exe).unwrap().is_none());
    }

    #[test]
    fn foreign_class_never_receives_close() {
        let missing = "Barlets.Fixture.Missing.2048997";
        assert_eq!(stop_named(missing, None, false), Ok(false));
    }
    #[test]
    #[ignore = "Uses a local Rust release build in isolated smoke mode"]
    fn own_ready_check_validates_pid_path_and_responsiveness() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target/release/barlets.exe");
        let class = "Barlets.Smoke.v1";
        assert!(anchor(class).is_none());
        let mut handle = Command::new(&file).arg("--smoke").spawn().unwrap();
        let healthy = ready(&mut handle, class, Duration::from_secs(8));
        if !healthy {
            let _ = handle.kill();
            let _ = handle.wait();
        }
        assert!(healthy);
        let wrong = file.with_file_name("other.exe");
        assert_eq!(stop_named(class, Some(&wrong), false), Err(Error::Conflict));
        assert_eq!(stop_named(class, None, false), Err(Error::Conflict));
        assert!(handle.try_wait().unwrap().is_none());
        assert_eq!(stop_named(class, Some(&file), false), Ok(true));
        let _ = handle.wait();
    }
}
