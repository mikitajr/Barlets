//! Finite, per-user install tree. No names from the network or command line
//! are used as filesystem components. No recursive deletion, even on rollback.
pub use crate::content::{CONTENT, FEED, MAIN, UPDATER};
use barlets::{updates::Version, usage};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
pub const LAUNCHER: &str = "Barlets.exe";
const VERSIONS: &str = "versions";
const CURRENT: &str = "current.json";
const TRIAL: &str = "trial.json";
const MARKER: &str = ".barlets";
use barlets::updates::{INSTALLED_OWNER as OWNER, PORTABLE_OWNER};
const STATE_LIMIT: u64 = 8192;
const LEGACY_SPOTIFY: &str = "barlets-spotify.exe";

fn supports_journal(slot: Slot) -> bool {
    slot.version >= Version::parse("0.1.4").unwrap()
}

// Old slots keep their full payload for rollback. Recognize their retired
// helper only for cleanup, never as a required part of a new bundle.
fn owned_names(slot: Slot, portable: bool) -> impl Iterator<Item = &'static str> {
    CONTENT
        .into_iter()
        .chain((slot.version <= Version::parse("0.1.3").unwrap()).then_some(LEGACY_SPOTIFY))
        .chain((!portable && supports_journal(slot)).then_some(usage::JOURNAL))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Io,
    Busy,
    Foreign,
    Invalid,
    Conflict,
    Blocked,
    Launch,
    Shell,
    RolledBack,
    Cancelled,
    Recovery,
    Older,
}
pub type Result<T> = std::result::Result<T, Error>;
impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Io
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub startup: bool,
    pub desktop: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub version: Version,
    pub id: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub schema: u8,
    pub active: Slot,
    pub previous: Option<Slot>,
    pub options: Options,
    pub blocked: Option<Version>,
}
impl State {
    fn valid(self) -> bool {
        self.schema == 1 && Some(self.active) != self.previous
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trial {
    pub before: Option<State>,
    pub after: State,
}
pub struct Bundle<'a> {
    pub version: Version,
    pub parts: [&'a [u8]; CONTENT.len()],
    pub extract: fn(usize, &[u8], &mut File) -> Result<()>,
}
pub struct Tree {
    pub base: PathBuf,
}
pub struct Guard {
    file: Option<File>,
    base: PathBuf,
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.file.take();
        // Empty only after a full uninstall or the undo of a fresh install.
        let _ = fs::remove_dir(&self.base);
    }
}
pub fn nonce() -> Result<u64> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| Error::Io)?;
    Ok(u64::from_ne_bytes(bytes))
}
/// Return true only for the expected kind of plain file or directory.
/// Missing is distinct from an access error or unexpected reparse point.
fn plain(path: &Path, directory: bool) -> Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(Error::Io),
    };
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || meta.is_dir() != directory
        || (!directory && !meta.is_file())
    {
        return Err(Error::Foreign);
    }
    Ok(true)
}
fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    if !plain(path, false)? {
        return Err(Error::Invalid);
    }
    let mut data = Vec::new();
    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?
        .take(limit + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(Error::Invalid);
    }
    Ok(data)
}
fn optional<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !plain(path, false)? {
        return Ok(None);
    }
    serde_json::from_slice(&read_file(path, STATE_LIMIT)?)
        .map(Some)
        .map_err(|_| Error::Invalid)
}
pub(crate) fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    create_with(path, |f| Ok(f.write_all(bytes)?))
}
fn create_with(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path)?;
    if let Err(e) = write(&mut file).and_then(|_| Ok(file.sync_all()?)) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}
pub(crate) fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    plain(path, false)?;
    let temp = path.with_extension(format!("{:016x}.tmp", nonce()?));
    create(&temp, bytes)?;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    // The temp file is flushed and closed and on the same volume.
    if unsafe {
        MoveFileExW(
            wide(&temp).as_ptr(),
            wide(path).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        let _ = fs::remove_file(temp);
        return Err(Error::Io);
    }
    Ok(())
}
fn remove(path: &Path) -> Result<()> {
    if plain(path, false)? {
        fs::remove_file(path)?;
    }
    Ok(())
}
fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Invalid)?;
    atomic(path, &bytes)
}
impl Tree {
    pub fn dir(&self, slot: Slot) -> PathBuf {
        self.base
            .join(VERSIONS)
            .join(format!("{}-{:016x}", slot.version, slot.id))
    }
    fn report_state(&self, slot: Slot) -> Option<Vec<u8>> {
        if !supports_journal(slot) || self.portable() {
            return None;
        }
        let dir = self.dir(slot);
        if !plain(&dir, true).ok()? {
            return None;
        }
        read_file(&dir.join(usage::JOURNAL), usage::JOURNAL_LIMIT).ok()
    }
    pub(crate) fn reports_enabled(&self, slot: Slot) -> bool {
        let state = self.report_state(slot);
        usage::provision(state.as_deref(), None, crate::manifest::now() as i64).is_some()
    }
    /// Run only after the previous instance has stopped. Its final checkpoint
    /// stays intact until the new instance passes the launch test.
    pub(crate) fn stage_reports(&self, next: State, choice: Option<bool>) -> Result<()> {
        if choice == Some(false) || self.portable() || !supports_journal(next.active) {
            return Ok(());
        }
        let state = next.previous.and_then(|slot| self.report_state(slot));
        if let Some(bytes) =
            usage::provision(state.as_deref(), choice, crate::manifest::now() as i64)
        {
            create(&self.dir(next.active).join(usage::JOURNAL), &bytes)?;
        }
        Ok(())
    }
    pub(crate) fn retire_reports(&self, slot: Slot) -> Result<()> {
        let dir = self.dir(slot);
        if supports_journal(slot) && !self.portable() && plain(&dir, true)? {
            remove(&dir.join(usage::JOURNAL))?;
        }
        Ok(())
    }
    pub fn program(&self, slot: Slot) -> PathBuf {
        self.dir(slot).join(MAIN)
    }
    pub fn launcher(&self) -> PathBuf {
        self.base.join(LAUNCHER)
    }
    pub fn portable(&self) -> bool {
        read_file(&self.base.join(MARKER), 128).is_ok_and(|v| v == PORTABLE_OWNER)
    }
    fn owned(&self) -> Result<bool> {
        if !plain(&self.base, true)? {
            return Ok(false);
        }
        let marker = self.base.join(MARKER);
        if !plain(&marker, false)? {
            if fs::read_dir(&self.base)?.next().is_none() {
                return Ok(false);
            }
            return Err(Error::Foreign);
        }
        let owner = read_file(&marker, 128)?;
        if owner != OWNER && owner != PORTABLE_OWNER {
            return Err(Error::Foreign);
        }
        plain(&self.base.join(VERSIONS), true)?;
        Ok(true)
    }
    pub fn lock(&self, first_install: bool) -> Result<Guard> {
        let owned = self.owned()?;
        if !owned {
            if !first_install {
                return Err(Error::Invalid);
            }
            let parent = self.base.parent().ok_or(Error::Io)?;
            fs::create_dir_all(parent)?;
            if !plain(parent, true)? {
                return Err(Error::Foreign);
            }
            if !plain(&self.base, true)? {
                fs::create_dir(&self.base)?;
            }
        }
        // Exclusive, delete-on-close on an exclusively created name. A crash
        // releases the lock, including across simultaneous Windows sessions.
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.base.join(".busy"))
            .map_err(|e| {
                if matches!(e.raw_os_error(), Some(32 | 80 | 183 | 5)) {
                    Error::Busy
                } else {
                    Error::Io
                }
            })?;
        let guard = Guard {
            file: Some(file),
            base: self.base.clone(),
        };
        if !owned {
            create(&self.base.join(MARKER), OWNER)?;
        }
        let dir = self.base.join(VERSIONS);
        if !plain(&dir, true)? {
            fs::create_dir(dir)?;
        }
        Ok(guard)
    }
    pub fn read(&self) -> Result<Option<State>> {
        if !self.owned()? {
            return Ok(None);
        }
        let s = optional::<State>(&self.base.join(CURRENT))?;
        if s.is_some_and(|s| !s.valid()) {
            return Err(Error::Invalid);
        }
        Ok(s)
    }
    pub fn trial(&self) -> Result<Option<Trial>> {
        let data = optional::<Trial>(&self.base.join(TRIAL))?;
        if let Some(t) = data
            && (!t.after.valid()
                || t.before.is_some_and(|s| !s.valid())
                || t.after.previous != t.before.map(|s| s.active))
        {
            return Err(Error::Invalid);
        }
        Ok(data)
    }
    pub fn record(&self, state: &State) -> Result<()> {
        save(&self.base.join(CURRENT), state)
    }
    pub fn begin(&self, trial: &Trial) -> Result<()> {
        save(&self.base.join(TRIAL), trial)
    }
    pub fn finish(&self) -> Result<()> {
        remove(&self.base.join(TRIAL))
    }
    pub fn stage(&self, payload: &Bundle<'_>) -> Result<Slot> {
        if payload
            .parts
            .iter()
            .any(|b| b.is_empty() || b.len() > crate::manifest::MAX_BINARY)
        {
            return Err(Error::Invalid);
        }
        let slot = Slot {
            version: payload.version,
            id: nonce()?,
        };
        let path = self.dir(slot);
        fs::create_dir(&path)?;
        for (i, (name, data)) in CONTENT.into_iter().zip(payload.parts).enumerate() {
            if let Err(e) = create_with(&path.join(name), |f| (payload.extract)(i, data, f)) {
                let _ = self.delete(slot);
                return Err(e);
            }
        }
        Ok(slot)
    }
    pub fn check(&self, slot: Slot) -> Result<()> {
        if !self.owned()? || !plain(&self.dir(slot), true)? || !plain(&self.program(slot), false)? {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub fn replace_entry_points(&self, slot: Slot) -> Result<()> {
        self.check(slot)?;
        // Both client status lines and user-facing shortcuts must continue to
        // work after the old version directory is pruned.
        for (src, dst) in [(CONTENT[0], LAUNCHER), (FEED, FEED)] {
            let target = self.base.join(dst);
            let bytes = read_file(
                &self.dir(slot).join(src),
                crate::manifest::MAX_BINARY as u64,
            )?;
            if bytes.is_empty() {
                return Err(Error::Invalid);
            }
            if read_file(&target, bytes.len() as u64).is_ok_and(|existing| existing == bytes) {
                continue;
            }
            if dst == LAUNCHER && std::env::current_exe().is_ok_and(|exe| exe == target) {
                // During crash recovery the schema-1 forwarder is itself mapped
                // as an image. Keep the compatible copy until the next install.
                continue;
            }
            atomic(&target, &bytes)?;
        }
        Ok(())
    }
    pub fn delete(&self, slot: Slot) -> Result<()> {
        let dir = self.dir(slot);
        if !plain(&self.base.join(VERSIONS), true)? || !plain(&dir, true)? {
            return Ok(());
        }
        // Never iterate unknown files or recursively delete at any depth.
        for name in owned_names(slot, self.portable()) {
            remove(&dir.join(name))?;
        }
        let _ = fs::remove_dir(&dir);
        Ok(())
    }
    pub fn can_uninstall(&self, state: State) -> Result<()> {
        fn available(path: &Path) -> Result<()> {
            use windows_sys::Win32::Storage::FileSystem::{
                DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            };
            if plain(path, false)? {
                OpenOptions::new()
                    .access_mode(DELETE)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(path)
                    .map_err(|_| Error::Busy)?;
            }
            Ok(())
        }
        for slot in [Some(state.active), state.previous].into_iter().flatten() {
            let dir = self.dir(slot);
            if plain(&dir, true)? {
                for name in owned_names(slot, self.portable()) {
                    available(&dir.join(name))?;
                }
            }
        }
        for name in [CURRENT, LAUNCHER, FEED, MARKER] {
            available(&self.base.join(name))?;
        }
        Ok(())
    }
    pub fn reset(&self) -> Result<()> {
        remove(&self.launcher())?;
        remove(&self.base.join(FEED))?;
        self.finish()?;
        remove(&self.base.join(CURRENT))
    }
    pub fn clear(&self) -> Result<()> {
        self.reset()?;
        let _ = fs::remove_dir(self.base.join(VERSIONS));
        remove(&self.base.join(MARKER))
    }
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) struct Temp(pub Tree);
    impl Temp {
        pub(crate) fn new() -> Self {
            let path = std::env::temp_dir().join(format!("Barlets Тест {:016x}", nonce().unwrap()));
            Self(Tree { base: path })
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            // Only empty directories are removed. A failed test leaves files for diagnosis.
            let _ = fs::remove_dir(&self.0.base);
        }
    }
    pub(crate) fn bundle(v: &str) -> Bundle<'static> {
        Bundle {
            version: Version::parse(v).unwrap(),
            extract: |_, bytes, output| Ok(output.write_all(bytes)?),
            parts: [b"launch", b"main", b"feed", b"speed", b"update", b"notices"],
        }
    }
    #[test]
    fn legacy_cleanup_preserves_unknown_files_and_newer_slots() {
        let temp = Temp::new();
        let tree = &temp.0;
        let _guard = tree.lock(true).unwrap();
        for version in ["0.1.3", "0.1.4"] {
            let slot = tree.stage(&bundle(version)).unwrap();
            let legacy = tree.dir(slot).join(LEGACY_SPOTIFY);
            let unknown = tree.dir(slot).join("personal.txt");
            fs::write(&legacy, b"old helper or user file").unwrap();
            fs::write(&unknown, b"personal").unwrap();
            tree.delete(slot).unwrap();
            assert_eq!(fs::read(&unknown).unwrap(), b"personal");
            assert_eq!(legacy.exists(), version == "0.1.4");
            if legacy.exists() {
                fs::remove_file(legacy).unwrap();
            }
            fs::remove_file(unknown).unwrap();
            tree.delete(slot).unwrap();
            assert!(!tree.dir(slot).exists());
        }
        tree.clear().unwrap();
    }
    #[test]
    fn portable_archive_owner_is_recognized_but_unrelated_markers_are_rejected() {
        let temp = Temp::new();
        let tree = &temp.0;
        fs::create_dir(&tree.base).unwrap();
        fs::write(tree.base.join(MARKER), b"Barlets / portable / schema 1\r\n").unwrap();
        fs::create_dir(tree.base.join(VERSIONS)).unwrap();
        assert!(tree.owned().unwrap());
        fs::write(tree.base.join(MARKER), b"Other").unwrap();
        assert_eq!(tree.owned(), Err(Error::Foreign));
        fs::remove_file(tree.base.join(MARKER)).unwrap();
        fs::remove_dir(tree.base.join(VERSIONS)).unwrap();
    }
    #[test]
    fn exclusive_install_root_and_no_unrelated_file_removal() {
        let temp = Temp::new();
        let tree = &temp.0;
        fs::create_dir(&tree.base).unwrap();
        let other = tree.base.join("personal.txt");
        fs::write(&other, b"personal").unwrap();
        assert!(matches!(tree.lock(true), Err(Error::Foreign)));
        fs::remove_file(&other).unwrap();
        let guard = tree.lock(true).unwrap();
        assert!(matches!(tree.lock(true), Err(Error::Busy)));
        let slot = tree.stage(&bundle("1.2.3")).unwrap();
        assert_eq!(fs::read(tree.program(slot)).unwrap(), b"main");
        let nested = tree.dir(slot).join("personal.txt");
        fs::write(&nested, b"saved").unwrap();
        tree.delete(slot).unwrap();
        assert_eq!(fs::read(&nested).unwrap(), b"saved");
        fs::remove_file(&nested).unwrap();
        tree.delete(slot).unwrap();
        tree.clear().unwrap();
        drop(guard);
        assert!(!tree.base.exists());
    }
    #[test]
    fn reject_empty_parts_and_partial_or_noncanonical_state() {
        let tmp = Temp::new();
        let tree = &tmp.0;
        let _lock = tree.lock(true).unwrap();
        let mut b = bundle("1.2.3");
        b.parts[1] = b"";
        assert!(tree.stage(&b).is_err());
        let path = tree.base.join(CURRENT);
        for bytes in [b"{}".as_slice(), b"{\"schema\":2}", b"unfinished"] {
            fs::write(&path, bytes).unwrap();
            assert!(tree.read().is_err());
        }
        let malicious = br#"{"version":"1.0.0","id":".."}"#;
        assert!(serde_json::from_slice::<Slot>(malicious).is_err());
        fs::remove_file(path).unwrap();
        tree.clear().unwrap();
    }
    #[test]
    fn refuse_removing_reparse_target() {
        let tmp = Temp::new();
        let tree = &tmp.0;
        let _lock = tree.lock(true).unwrap();
        let ext = Temp::new();
        fs::create_dir(&ext.0.base).unwrap();
        let target = ext.0.base.join(MAIN);
        fs::write(&target, b"unrelated").unwrap();
        let slot = Slot {
            version: Version::current(),
            id: 9,
        };
        let link = tree.dir(slot);
        // Creating directory symlinks requires Developer Mode on some systems.
        if std::os::windows::fs::symlink_dir(&ext.0.base, &link).is_ok() {
            assert!(tree.delete(slot).is_err());
            assert_eq!(fs::read(&target).unwrap(), b"unrelated");
            fs::remove_dir(link).unwrap();
        }
        fs::remove_file(target).unwrap();
        tree.clear().unwrap();
    }
}
