//! Only the installer whose verified version the user approved is eligible.
//! The URL and installation directory are never accepted as arguments.
use crate::{
    files::{self, State, UPDATER},
    manifest::{self, Release},
    network, shell,
};
use barlets::updates::{Check, Reply, Version};
use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    process::{Command, Stdio},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};
type Result<T> = std::result::Result<T, Check>;

struct Cache {
    path: PathBuf,
    guard: Option<File>,
}
impl Cache {
    fn new() -> Result<Self> {
        let directory = std::env::temp_dir().join(format!(
            "Barlets-{:016x}",
            files::nonce().map_err(|_| Check::Failed)?
        ));
        if !directory.is_absolute() {
            return Err(Check::Failed);
        }
        fs::create_dir(&directory).map_err(|_| Check::Failed)?;
        let mut this = Self {
            path: directory.join(manifest::INSTALLER_NAME),
            guard: None,
        };
        let guard = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&directory)
            .map_err(|_| Check::Failed)?;
        if guard
            .metadata()
            .map_err(|_| Check::Failed)?
            .file_attributes()
            & FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err(Check::Invalid);
        }
        this.guard = Some(guard);
        Ok(this)
    }
    fn write(&mut self, download: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&self.path)
            .map_err(|_| Check::Failed)?;
        download(&mut file)
    }
    fn verified(&self, item: &Release) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.path)
            .map_err(|_| Check::Failed)?;
        let meta = file.metadata().map_err(|_| Check::Failed)?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || meta.len() != item.size as u64
            || !item.matches_reader(&file)
        {
            return Err(Check::Invalid);
        }
        Ok(file)
    }
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.path);
        cmd.current_dir(self.path.parent().unwrap())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    }
}
impl Drop for Cache {
    fn drop(&mut self) {
        if self.guard.is_some() {
            let _ = fs::remove_file(&self.path);
        }
        self.guard.take();
        if let Some(dir) = self.path.parent() {
            let _ = fs::remove_dir(dir);
        }
    }
}

fn approved(target: Version, signed: Version, blocked: Option<Version>) -> Result<()> {
    if target <= Version::current() || target != signed {
        return Err(Check::Invalid);
    }
    if blocked == Some(target) {
        return Err(Check::RolledBack(target));
    }
    Ok(())
}
pub fn installed() -> Option<State> {
    let tree = shell::tree().ok()?;
    let state = tree.read().ok()??;
    tree.check(state.active).ok()?;
    let path = std::env::current_exe().ok()?.canonicalize().ok()?;
    (state.active.version == Version::current()
        && path == tree.dir(state.active).join(UPDATER).canonicalize().ok()?)
    .then_some(state)
}
fn managed() -> Option<(State, bool)> {
    if let Some(state) = installed() {
        return Some((state, false));
    }
    let path = std::env::current_exe().ok()?;
    let (_, state) = crate::desktop::portable_from(&path, UPDATER).ok()?;
    (state.active.version == Version::current()).then_some((state, true))
}
pub fn check(floor: Version) -> Check {
    match network::check(floor) {
        Err(status) => status,
        Ok(item) if managed().and_then(|(s, _)| s.blocked) == Some(item.version) => {
            Check::RolledBack(item.version)
        }
        Ok(item) => Check::Release(item.version),
    }
}
pub fn apply(target: Version, automatic: bool) -> Result<Reply> {
    let (state, portable) = managed().ok_or(Check::Failed)?;
    let item = network::check(target)?;
    approved(target, item.version, state.blocked)?;
    let mut files = Cache::new()?;
    files.write(|f| network::download(&item, f))?;
    let locked = files.verified(&item)?;
    if managed() != Some((state, portable)) {
        return Ok(Reply::Cancelled);
    }
    let mut child = files
        .command()
        .args([
            match (portable, automatic) {
                (true, true) => "--portable-auto",
                (true, false) => "--portable-update",
                (false, true) => "--update-auto",
                (false, false) => "--update",
            },
            &state.active.version.to_string(),
        ])
        .spawn()
        .map_err(|_| Check::Failed)?;
    drop(locked);
    let status = child.wait().map_err(|_| Check::Failed)?;
    match status.code() {
        Some(0) => Ok(Reply::Applied),
        Some(2) => Ok(Reply::Cancelled),
        Some(3) => Err(Check::RolledBack(target)),
        _ => Err(Check::Failed),
    }
}
/// Run the uninstall confirmation from a fresh temporary directory so the
/// installed updater can itself be removed. This never accepts a path to delete.
pub fn removal_copy() -> Result<()> {
    use std::io::Write;
    let state = installed().ok_or(Check::Failed)?;
    let source = std::env::current_exe().map_err(|_| Check::Failed)?;
    let bytes = fs::read(source).map_err(|_| Check::Failed)?;
    let item =
        Release::new(Version::current(), manifest::now(), &bytes).map_err(|_| Check::Invalid)?;
    let mut files = Cache::new()?;
    files.path.set_file_name("BarletsRemove.exe");
    files.write(|f| {
        f.write_all(&bytes)
            .and_then(|_| f.sync_all())
            .map_err(|_| Check::Failed)
    })?;
    let locked = files.verified(&item)?;
    let _child = files
        .command()
        .args(["--remove", &state.active.id.to_string()])
        .spawn()
        .map_err(|_| Check::Failed)?;
    drop(locked);
    // Windows keeps this temporary copy mapped until its confirmation window
    // exits. No elevated service, scheduled cleanup command or shell script.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    const SOURCE: &[u8] = b"simulated download";
    // The local packaging command runs this explicitly after signing. Keep
    // the offline bundle tests usable in a clean clone without a private key.
    #[cfg(not(feature = "bundle"))]
    #[test]
    #[ignore = "Requires the signed local dist pair. Starts the authenticated setup in verify-only mode."]
    fn signed_package_runs_with_the_update_file_lock() {
        use std::{io::Read, path::Path};
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist");
        let mut document = Vec::new();
        File::open(dist.join(manifest::MANIFEST_NAME))
            .unwrap()
            .take(manifest::MAX_MANIFEST as u64 + 1)
            .read_to_end(&mut document)
            .unwrap();
        let item = manifest::verify(
            &document,
            &manifest::pinned().unwrap(),
            manifest::now(),
            Version::current(),
        )
        .unwrap();
        assert_eq!(item.version, Version::current());
        let mut files = Cache::new().unwrap();
        let path = files.path.clone();
        let file = File::open(dist.join(manifest::INSTALLER_NAME)).unwrap();
        files
            .write(|out| {
                std::io::copy(&mut file.take(item.size as u64 + 1), out)
                    .and_then(|_| out.sync_all())
                    .map_err(|_| Check::Failed)
            })
            .unwrap();
        let guard = files.verified(&item).unwrap();
        let mut child = files.command().arg("--verify-payload").spawn().unwrap();
        drop(guard);
        let status = child.wait().unwrap();
        drop(files);
        assert!(status.success(), "setup self-check failed: {status}");
        assert!(!path.exists() && !path.parent().unwrap().exists());
        println!(
            "verified signed installer bytes={} version={}",
            item.size, item.version
        );
    }
    #[test]
    fn exact_installer_is_required_and_locked_until_launch() {
        let mut files = Cache::new().unwrap();
        let item = Release::new(Version::current(), manifest::now(), SOURCE).unwrap();
        files
            .write(|f| f.write_all(SOURCE).map_err(|_| Check::Failed))
            .unwrap();
        let body = files.verified(&item).unwrap();
        assert!(OpenOptions::new().write(true).open(&files.path).is_err());
        assert!(fs::remove_file(&files.path).is_err());
        let path = files.path.clone();
        drop(body);
        drop(files);
        assert!(!path.exists() && !path.parent().unwrap().exists());
    }
    #[test]
    fn never_use_incomplete_files_after_a_failed_request() {
        let mut files = Cache::new().unwrap();
        let item = Release::new(Version::current(), manifest::now(), SOURCE).unwrap();
        let fail = files.write(|f| {
            f.write_all(&SOURCE[1..]).unwrap();
            Err(Check::Offline)
        });
        assert_eq!(fail.unwrap_err(), Check::Offline);
        assert_eq!(files.verified(&item).unwrap_err(), Check::Invalid);
        let path = files.path.clone();
        drop(files);
        assert!(!path.exists());
    }
    #[test]
    fn a_new_tag_does_not_change_what_the_user_agreed_to_install() {
        let target = Version::parse("999.9.9").unwrap();
        let other = Version::parse("999.9.10").unwrap();
        assert_eq!(
            approved(Version::current(), Version::current(), None),
            Err(Check::Invalid)
        );
        assert_eq!(approved(target, other, None), Err(Check::Invalid));
        assert_eq!(
            approved(target, target, Some(target)),
            Err(Check::RolledBack(target))
        );
        assert_eq!(approved(target, target, None), Ok(()));
    }
}
