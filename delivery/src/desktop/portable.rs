//! A first-time install can take over a healthy, byte-identical portable
//! instance after a visible confirmation. Never accept a process ID or path as
//! command-line input. Updates, repairs and removals do not enter this path.
use super::{Error, Path, PathBuf, Result, anchor, inspect, probe, stop_checked};
use barlets::updates::PORTABLE;
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Component, Prefix},
    process::{Command, Stdio},
};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

pub(super) struct Portable {
    path: PathBuf,
    _image: File,
}
impl Portable {
    pub(super) fn verify(image: &Path, candidate: &Path) -> Result<Self> {
        let path = fs::canonicalize(image).map_err(|_| Error::Conflict)?;
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(Error::Conflict);
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            || !path
                .file_name()
                .is_some_and(|p| p.eq_ignore_ascii_case("barlets.exe"))
        {
            return Err(Error::Conflict);
        }
        let open = |p: &Path| {
            OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(p)
                .map_err(|_| Error::Conflict)
        };
        // Keep the validated portable executable read-only until commit or
        // recovery. A new process with a similar name is never a substitute.
        let mut original = open(&path)?;
        let mut staged = open(candidate)?;
        let mut left = original.metadata()?.len();
        if left == 0
            || left > crate::manifest::MAX_BINARY as u64
            || left != staged.metadata()?.len()
        {
            return Err(Error::Conflict);
        }
        let mut a = [0; 16384];
        let mut b = [0; 16384];
        while left > 0 {
            let count = (left as usize).min(a.len());
            original.read_exact(&mut a[..count])?;
            staged.read_exact(&mut b[..count])?;
            if a[..count] != b[..count] {
                return Err(Error::Conflict);
            }
            left -= count as u64;
        }
        Ok(Self {
            path,
            _image: original,
        })
    }
    pub(super) fn resume(&self) -> Command {
        let mut cmd = Command::new(&self.path);
        cmd.current_dir(self.path.parent().unwrap())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    }
}

pub(crate) fn portable_offer(class: &str) -> Option<u32> {
    let (hwnd, id) = anchor(class)?;
    (probe(hwnd, PORTABLE) == PORTABLE).then_some(id)
}
pub(super) fn handoff(class: &str, observed: u32, candidate: &Path) -> Result<Option<Portable>> {
    let Some((window, id)) = anchor(class) else {
        return Ok(None);
    };
    if id != observed {
        return Err(Error::Conflict);
    }
    let (process, path) = inspect(id)?;
    let held = Portable::verify(&path, candidate)?;
    if probe(window, PORTABLE) != PORTABLE {
        return Err(Error::Conflict);
    }
    stop_checked(class, window, id, process)?;
    Ok(Some(held))
}
