//! Windows shell integration belongs exclusively to the current user. All
//! inputs are derived from known folders and the typed installation record.
use crate::files::{Error, Options, Result, State, Tree, UPDATER};
use barlets::storage::wide;
use std::{
    ffi::OsString,
    fs,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
        },
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, IShellLinkW,
            KF_FLAG_DEFAULT, SHGetKnownFolderPath, SLGP_RAWPATH, ShellLink,
        },
    },
    core::{GUID, HSTRING, Interface},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::*,
};

struct Apartment;
impl Apartment {
    fn open() -> Result<Self> {
        // Install and repair run on their own STA worker, never on a media thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }.map_err(|_| Error::Shell)?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
fn known(id: &GUID) -> Result<PathBuf> {
    // SHGetKnownFolderPath allocates a terminated PWSTR with the COM allocator.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(|_| Error::Shell)?;
        let value = PathBuf::from(OsString::from_wide(p.as_wide()));
        CoTaskMemFree(Some(p.as_ptr().cast()));
        if !value.is_absolute() {
            return Err(Error::Shell);
        }
        Ok(value)
    }
}
pub fn tree() -> Result<Tree> {
    Ok(Tree {
        base: known(&FOLDERID_LocalAppData)?
            .join("Programs")
            .join("Barlets"),
    })
}
fn existing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_symlink() || !m.is_file() => Err(Error::Foreign),
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(Error::Shell),
    }
}
fn shortcut_target(path: &Path) -> Result<PathBuf> {
    // The local path is read without Resolve: no search or network fallback.
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|_| Error::Shell)?;
        let persistence: IPersistFile = link.cast().map_err(|_| Error::Shell)?;
        persistence
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .map_err(|_| Error::Shell)?;
        let mut raw = [0u16; 2048];
        link.GetPath(&mut raw, null_mut(), SLGP_RAWPATH.0 as u32)
            .map_err(|_| Error::Shell)?;
        let n = raw.iter().position(|v| *v == 0).ok_or(Error::Invalid)?;
        Ok(PathBuf::from(OsString::from_wide(&raw[..n])))
    }
}
fn create_shortcut(path: &Path, target: &Path) -> Result<()> {
    if existing(path)? {
        return if shortcut_target(path).as_deref() == Ok(target) {
            Ok(())
        } else {
            Err(Error::Foreign)
        };
    }
    let dir = target.parent().ok_or(Error::Invalid)?;
    // The target and working directory are absolute paths and have no arguments.
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|_| Error::Shell)?;
        let exe = HSTRING::from(target.as_os_str());
        link.SetPath(&exe).map_err(|_| Error::Shell)?;
        link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
            .map_err(|_| Error::Shell)?;
        link.SetIconLocation(&exe, 0).map_err(|_| Error::Shell)?;
        link.SetDescription(&HSTRING::from("Barlets"))
            .map_err(|_| Error::Shell)?;
        let persist: IPersistFile = link.cast().map_err(|_| Error::Shell)?;
        persist
            .Save(&HSTRING::from(path.as_os_str()), true)
            .map_err(|_| Error::Shell)?;
    }
    Ok(())
}
fn remove_shortcut(path: &Path, target: &Path) -> Result<()> {
    if existing(path).unwrap_or(false) && shortcut_target(path).as_deref() == Ok(target) {
        fs::remove_file(path)?;
    }
    Ok(())
}
fn success(code: u32) -> Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::Shell)
    }
}
fn optional(code: u32) -> Result<()> {
    if matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        Ok(())
    } else {
        success(code)
    }
}
fn value(path: &str, name: &str) -> Result<Option<String>> {
    let mut buffer = [0u16; 4096];
    let mut bytes = size_of_val(&buffer) as u32;
    // The registry supplies bounded REG_SZ bytes including the terminator.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(None);
    }
    success(code)?;
    let len = buffer.iter().position(|&w| w == 0).ok_or(Error::Shell)?;
    String::from_utf16(&buffer[..len])
        .map(Some)
        .map_err(|_| Error::Shell)
}
fn delete_key(path: &str) -> Result<()> {
    // Deletes only this installation's leaf key. No recursive registry removal.
    optional(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(path).as_ptr()) })
}
struct Key(HKEY);
impl Key {
    fn create(path: &str) -> Result<Self> {
        let mut key = null_mut();
        success(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                null(),
                &mut key,
                null_mut(),
            )
        })?;
        Ok(Self(key))
    }
    fn string(&self, name: &str, data: &str) -> Result<()> {
        let text = wide(data);
        success(unsafe {
            RegSetValueExW(
                self.0,
                wide(name).as_ptr(),
                0,
                REG_SZ,
                text.as_ptr().cast(),
                (text.len() * 2) as u32,
            )
        })
    }
    fn number(&self, name: &str, value: u32) -> Result<()> {
        success(unsafe {
            RegSetValueExW(
                self.0,
                wide(name).as_ptr(),
                0,
                REG_DWORD,
                (&raw const value).cast(),
                4,
            )
        })
    }
    fn delete(&self, name: &str) -> Result<()> {
        optional(unsafe { RegDeleteValueW(self.0, wide(name).as_ptr()) })
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
struct Registration {
    start: PathBuf,
    desktop: Option<PathBuf>,
    run: String,
    uninstall: String,
}
impl Registration {
    fn user(desktop: bool) -> Result<Self> {
        Ok(Self {
            start: known(&FOLDERID_Programs)?.join("Barlets.lnk"),
            desktop: if desktop {
                Some(known(&FOLDERID_Desktop)?.join("Barlets.lnk"))
            } else {
                None
            },
            run: r"Software\Microsoft\Windows\CurrentVersion\Run".into(),
            uninstall: r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Barlets".into(),
        })
    }
    fn ready(&self, t: &Tree, before: Option<State>, opts: Option<Options>) -> Result<()> {
        if value(&self.uninstall, "InstallLocation")?.is_some_and(|s| Path::new(&s) != t.base) {
            return Err(Error::Foreign);
        }
        let Some(opts) = opts else { return Ok(()) };
        let exe = t.launcher();
        let same = before.is_some_and(|s| s.options == opts);
        if opts.startup
            && !same
            && value(&self.run, "Barlets")?.is_some_and(|v| v != format!("\"{}\"", exe.display()))
        {
            return Err(Error::Foreign);
        }
        for path in [
            Some(&self.start),
            self.desktop.as_ref().filter(|_| opts.desktop && !same),
        ]
        .into_iter()
        .flatten()
        {
            if existing(path)? && shortcut_target(path).as_deref() != Ok(exe.as_path()) {
                return Err(Error::Foreign);
            }
        }
        Ok(())
    }
    fn apply(&self, t: &Tree, before: Option<State>, after: Option<State>) -> Result<()> {
        let exe = t.launcher();
        let old = before.map(|s| s.options).unwrap_or_default();
        let new = after.map(|s| s.options).unwrap_or_default();
        let command = format!("\"{}\"", exe.display());
        let installed = value(&self.uninstall, "InstallLocation")?;
        if installed.as_deref().is_some_and(|s| Path::new(s) != t.base) {
            return Err(Error::Foreign);
        }
        if let Some(state) = after {
            let key = Key::create(&self.uninstall)?;
            key.string("InstallLocation", &t.base.to_string_lossy())?;
            key.string("DisplayName", "Barlets")?;
            key.string("DisplayVersion", &state.active.version.to_string())?;
            key.string("DisplayIcon", &format!("{command},0"))?;
            key.string(
                "UninstallString",
                &format!(
                    "\"{}\" --uninstall",
                    t.dir(state.active).join(UPDATER).display()
                ),
            )?;
            key.string("Publisher", "Barlets")?;
            key.string("URLInfoAbout", "https://github.com/mikitajr/Barlets")?;
            key.number("NoModify", 1)?;
            key.number("NoRepair", 1)?;
            create_shortcut(&self.start, &exe)?;
        } else {
            remove_shortcut(&self.start, &exe)?;
        }
        if old.desktop != new.desktop
            && let Some(path) = &self.desktop
        {
            if new.desktop {
                create_shortcut(path, &exe)?;
            } else {
                remove_shortcut(path, &exe)?;
            }
        }
        // Keep a user's external change to the startup entry across an upgrade.
        if old.startup != new.startup {
            let current = value(&self.run, "Barlets")?;
            if new.startup {
                if current.is_some_and(|s| s != command) {
                    return Err(Error::Foreign);
                }
                Key::create(&self.run)?.string("Barlets", &command)?;
            } else if current.as_deref() == Some(&command) {
                Key::create(&self.run)?.delete("Barlets")?;
            }
        }
        if after.is_none() && installed.is_some() {
            delete_key(&self.uninstall)?;
        }
        Ok(())
    }
}
pub fn preflight(t: &Tree, before: Option<State>, opts: Option<Options>) -> Result<()> {
    let _com = Apartment::open()?;
    Registration::user(
        opts.is_some_and(|o| o.desktop) || before.is_some_and(|s| s.options.desktop),
    )?
    .ready(t, before, opts)
}
pub fn configure(t: &Tree, before: Option<State>, after: Option<State>) -> Result<()> {
    let _com = Apartment::open()?;
    Registration::user(
        after.is_some_and(|s| s.options.desktop) || before.is_some_and(|s| s.options.desktop),
    )?
    .apply(t, before, after)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{Slot, nonce, tests::Temp};
    use barlets::updates::Version;
    #[test]
    fn native_shortcuts_and_registration_use_only_an_isolated_test_location() {
        let t = Temp::new();
        let tree = &t.0;
        fs::create_dir(&tree.base).unwrap();
        fs::write(tree.launcher(), b"test only").unwrap();
        let id = nonce().unwrap();
        let reg = Registration {
            start: tree.base.join("Start.lnk"),
            desktop: Some(tree.base.join("Desktop.lnk")),
            run: format!("Software\\BarletsTestRun-{id:016x}"),
            uninstall: format!("Software\\BarletsTestRemove-{id:016x}"),
        };
        let state = State {
            schema: 1,
            active: Slot {
                version: Version::current(),
                id,
            },
            previous: None,
            options: Options::default(),
            blocked: None,
        };
        let on = State {
            options: Options {
                startup: true,
                desktop: true,
            },
            ..state
        };
        let _com = Apartment::open().unwrap();
        reg.ready(tree, None, Some(state.options)).unwrap();
        reg.apply(tree, None, Some(state)).unwrap();
        assert_eq!(shortcut_target(&reg.start).unwrap(), tree.launcher());
        assert_eq!(
            value(&reg.uninstall, "DisplayVersion").unwrap(),
            Some(Version::current().to_string())
        );
        assert!(value(&reg.run, "Barlets").unwrap().is_none());
        assert!(!reg.desktop.as_ref().unwrap().exists());
        reg.apply(tree, Some(state), Some(on)).unwrap();
        assert_eq!(
            value(&reg.run, "Barlets").unwrap(),
            Some(format!("\"{}\"", tree.launcher().display()))
        );
        assert_eq!(
            shortcut_target(reg.desktop.as_ref().unwrap()).unwrap(),
            tree.launcher()
        );
        // User replaced both objects. Do not overwrite or delete their replacements.
        let other = tree.base.join("Else.exe");
        fs::write(&other, b"test").unwrap();
        fs::remove_file(reg.desktop.as_ref().unwrap()).unwrap();
        create_shortcut(reg.desktop.as_ref().unwrap(), &other).unwrap();
        Key::create(&reg.run)
            .unwrap()
            .string("Barlets", "Other.exe")
            .unwrap();
        reg.apply(tree, Some(on), None).unwrap();
        assert_eq!(
            value(&reg.run, "Barlets").unwrap(),
            Some("Other.exe".into())
        );
        assert!(!reg.start.exists());
        assert_eq!(
            shortcut_target(reg.desktop.as_ref().unwrap()).unwrap(),
            other
        );
        assert!(value(&reg.uninstall, "InstallLocation").unwrap().is_none());
        assert!(reg.ready(tree, None, Some(on.options)).is_err());
        delete_key(&reg.run).unwrap();
        fs::remove_file(reg.desktop.as_ref().unwrap()).unwrap();
        fs::remove_file(other).unwrap();
        fs::remove_file(tree.launcher()).unwrap();
    }
}

// Exercises the production decompressor, registration, launcher copy, verified
// process stop, health check, rollback and uninstall without a real install root.
#[cfg(all(test, feature = "bundle"))]
mod lifecycle {
    use super::*;
    use crate::{
        desktop, embedded,
        files::{Bundle, Slot, nonce, tests::Temp},
        transaction::{self, Request, System},
    };
    use barlets::updates::Version;
    use std::time::Duration;
    const CLASS: &str = "Barlets.Smoke.v1";
    struct Isolated {
        reg: Registration,
        fail: Version,
        running: Option<PathBuf>,
    }
    impl Drop for Isolated {
        fn drop(&mut self) {
            if let Some(path) = &self.running {
                let _ = desktop::stop_named(CLASS, Some(path), None);
            }
            let _ = delete_key(&self.reg.run);
            let _ = delete_key(&self.reg.uninstall);
        }
    }
    impl System for Isolated {
        fn preflight(&self, t: &Tree, before: Option<State>, opts: Option<Options>) -> Result<()> {
            self.reg.ready(t, before, opts)
        }
        fn stop(&mut self, t: &Tree, expected: Option<Slot>) -> Result<bool> {
            let path = expected.map(|slot| t.program(slot));
            let closed = desktop::stop_named(CLASS, path.as_deref(), None)?;
            self.running = None;
            Ok(closed)
        }
        fn start(&mut self, t: &Tree, slot: Slot) -> Result<()> {
            let mut child = desktop::process(t, slot)?;
            child.arg("--smoke");
            let fail = self.fail == slot.version;
            let name = if fail {
                "Barlets.NoReadyResponse.Test"
            } else {
                CLASS
            };
            desktop::start_checked(child, name, Duration::from_secs(if fail { 1 } else { 8 }))?;
            self.running = Some(t.program(slot));
            Ok(())
        }
        fn configure(
            &mut self,
            t: &Tree,
            before: Option<State>,
            after: Option<State>,
        ) -> Result<()> {
            self.reg.apply(t, before, after)
        }
    }
    #[test]
    #[ignore = "Uses a staged release and the isolated Barlets.Smoke class. Run serially."]
    fn bundled_windows_lifecycle() {
        let _com = Apartment::open().unwrap();
        let package = embedded::payload().unwrap();
        let root = Temp::new();
        let tree = &root.0;
        let links = Temp::new();
        fs::create_dir(&links.0.base).unwrap();
        let id = nonce().unwrap();
        let data = links.0.base.join("settings.json");
        fs::write(&data, b"preserve").unwrap();
        let mut desktop = Isolated {
            reg: Registration {
                start: links.0.base.join("Start.lnk"),
                desktop: Some(links.0.base.join("Desktop.lnk")),
                run: format!("Software\\BarletsTestRun-{id:016x}"),
                uninstall: format!("Software\\BarletsTestRemove-{id:016x}"),
            },
            fail: Version::parse("0.0.2").unwrap(),
            running: None,
        };
        let build = |version| Bundle {
            version,
            parts: package.parts,
            extract: package.extract,
        };
        let initial = build(Version::parse("0.0.1").unwrap());
        let bad = build(desktop.fail);
        let options = Options {
            startup: true,
            desktop: true,
        };
        let first = transaction::install(
            tree,
            &mut desktop,
            &initial,
            Request::Interactive {
                options,
                shown: None,
                reports: false,
            },
        )
        .unwrap();
        assert_eq!(
            shortcut_target(&desktop.reg.start).unwrap(),
            tree.launcher()
        );
        assert_eq!(
            value(&desktop.reg.run, "Barlets").unwrap(),
            Some(format!("\"{}\"", tree.launcher().display()))
        );
        let request = Request::Update(first.active.version);
        assert_eq!(
            transaction::install(tree, &mut desktop, &bad, request),
            Err(Error::RolledBack)
        );
        assert_eq!(desktop.running, Some(tree.program(first.active)));
        assert_eq!(tree.read().unwrap().unwrap().blocked, Some(bad.version));
        let next = transaction::install(tree, &mut desktop, package, request).unwrap();
        assert_eq!(next.previous, Some(first.active));
        assert_eq!(desktop.running, Some(tree.program(next.active)));
        assert_eq!(
            value(&desktop.reg.uninstall, "DisplayVersion").unwrap(),
            Some(Version::current().to_string())
        );
        let fixed = transaction::install(
            tree,
            &mut desktop,
            package,
            Request::Interactive {
                options: Options::default(),
                shown: Some(next.active),
                reports: false,
            },
        )
        .unwrap();
        assert_eq!(value(&desktop.reg.run, "Barlets").unwrap(), None);
        assert!(!desktop.reg.desktop.as_ref().unwrap().exists());
        assert_eq!(tree.read().unwrap(), Some(fixed));
        transaction::uninstall(tree, &mut desktop, fixed.active).unwrap();
        assert_eq!(
            value(&desktop.reg.uninstall, "DisplayVersion").unwrap(),
            None
        );
        assert!(!desktop.reg.start.exists() && !tree.base.exists());
        assert_eq!(fs::read(&data).unwrap(), b"preserve");
        fs::remove_file(data).unwrap();
    }
}
