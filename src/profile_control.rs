//! Native settings transfer. Files and Shell dialogs stay off the UI thread.
//! Import is staged until an explicit confirmation, then persisted in one write.
use super::*;
use barlets::workspaces::{Backup, FileState, RestorePoint, Transfer};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Files {
    pending: Option<Box<Backup>>,
    undo: Option<Box<RestorePoint>>,
}

impl Files {
    pub(super) fn leave(&mut self, state: &mut FileState) {
        if *state != FileState::Busy {
            self.pending = None;
            *state = FileState::Idle;
        }
    }
}

pub(crate) enum Reply {
    Cancelled,
    Failed,
    Exported,
    Loaded(Box<Backup>),
}

fn pick(owner: usize, save: bool) -> windows::core::Result<Option<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::{
        Win32::{
            Foundation::{E_FAIL, ERROR_CANCELLED, HWND},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST,
                FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
                FOS_STRICTFILETYPES, FileOpenDialog, FileSaveDialog, IFileDialog,
                SIGDN_FILESYSPATH,
            },
        },
        core::{HRESULT, w},
    };
    struct Sta;
    impl Drop for Sta {
        fn drop(&mut self) {
            // The token is constructed only after successful initialization.
            unsafe { CoUninitialize() };
        }
    }
    // A fresh worker owns all COM objects. The borrowed owner is disabled
    // during Show. Its HWND and the filter strings outlive the modal call.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Sta;
        let class = if save { FileSaveDialog } else { FileOpenDialog };
        let dialog: IFileDialog = CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER)?;
        let flags = if save {
            FOS_OVERWRITEPROMPT | FOS_STRICTFILETYPES
        } else {
            FOS_FILEMUSTEXIST
        };
        dialog.SetOptions(
            dialog.GetOptions()?
                | flags
                | FOS_NOCHANGEDIR
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST
                | FOS_DONTADDTORECENT,
        )?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("Barlets (*.json)"),
            pszSpec: w!("*.json"),
        }])?;
        dialog.SetDefaultExtension(w!("json"))?;
        if save {
            dialog.SetFileName(w!("Barlets-settings.json"))?;
        }
        if let Err(e) = dialog.Show(Some(HWND(owner as *mut _))) {
            return if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                Ok(None)
            } else {
                Err(e)
            };
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        if name.is_null() {
            return Err(E_FAIL.into());
        }
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(path.into()))
    }
}

// Prevent overwriting Barlets' own settings or caches with an export.
fn outside_storage(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let Ok(data) = storage::folder() else {
        return false;
    };
    if !data.exists() {
        return true;
    }
    match (parent.canonicalize(), data.canonicalize()) {
        (Ok(here), Ok(root)) => !here
            .ancestors()
            .any(|dir| dir.as_os_str().eq_ignore_ascii_case(root.as_os_str())),
        _ => false,
    }
}

fn choose(owner: usize, outgoing: Option<Box<Backup>>) -> Reply {
    let path = match pick(owner, outgoing.is_some()) {
        Ok(Some(path)) => path,
        Ok(None) => return Reply::Cancelled,
        Err(_) => return Reply::Failed,
    };
    if let Some(file) = outgoing {
        if outside_storage(&path) && file.write(&path).is_ok() {
            Reply::Exported
        } else {
            Reply::Failed
        }
    } else {
        Backup::read(&path).map_or(Reply::Failed, |b| Reply::Loaded(Box::new(b)))
    }
}

impl Host {
    pub(super) fn profile_dialog_open(&self) -> bool {
        self.ui.profile_file == FileState::Busy
    }
    pub(super) fn next_profile(&mut self) {
        if self.profile_dialog_open()
            || self.profile_file.pending.is_some() && self.ui.detail == Detail::Profiles
        {
            return;
        }
        let profile = self.ui.cfg.workspaces.active.next();
        if self.page.is_some() && self.page != Some(Page::Settings) {
            self.close();
        }
        self.action(Action::Profile(profile));
        if !self.mode.isolated() {
            self.show_notice(barlets::notice::Notice::Profile { profile });
        }
    }
    pub(super) fn transfer_settings(&mut self, op: Transfer) {
        if self.page != Some(Page::Settings)
            || self.ui.detail != Detail::Profiles
            || self.profile_dialog_open()
        {
            return;
        }
        match op {
            Transfer::Cancel => {
                self.profile_file.leave(&mut self.ui.profile_file);
            }
            Transfer::Apply | Transfer::Undo => {
                let mut next = self.ui.cfg.clone();
                let undoing = op == Transfer::Undo;
                if undoing {
                    let Some(undo) = self.profile_file.undo.as_ref() else {
                        return;
                    };
                    undo.restore(&mut next);
                } else {
                    let Some(backup) = self.profile_file.pending.take() else {
                        return;
                    };
                    backup.apply_to_computer(&mut next, &self.ui.displays);
                }
                next.resolve_windows(native::light_apps());
                next.bind_displays(&self.ui.displays);
                if self.mode.isolated()
                    || self.mode.smoke
                    || storage::save("settings", &next).is_err()
                {
                    self.ui.profile_file = FileState::Failed;
                    self.fly.repaint();
                    return;
                }
                let old = std::mem::replace(&mut self.ui.cfg, next);
                self.profile_file.undo = (!undoing).then(|| Box::new(RestorePoint::capture(&old)));
                self.ui.can_undo_import = self.profile_file.undo.is_some();
                self.ui.profile_file = if undoing {
                    FileState::Restored
                } else {
                    FileState::Imported
                };
                self.ui.status.clear();
                self.fly.focus = None;
                barlets::i18n::set_language(self.ui.cfg.language);
                if old.hotkeys != self.ui.cfg.hotkeys || old.mic_key != self.ui.cfg.mic_key {
                    // Tear down the full previous set first to allow two keys to swap.
                    self.hotkeys = Default::default();
                    self.restore_hotkeys();
                }
                self.settings_changed(old, true);
                return;
            }
            Transfer::Export | Transfer::Import => {
                if self.profile_file.pending.is_some() || self.mode.isolated() || self.mode.smoke {
                    return;
                }
                let owner = self.fly.raw as usize;
                let tx = self.tx.clone();
                let file = (op == Transfer::Export)
                    .then(|| Box::new(Backup::from_computer(&self.ui.cfg, &self.ui.displays)));
                self.ui.profile_file = FileState::Busy;
                if std::thread::Builder::new()
                    .name("settings-file".into())
                    .spawn(move || {
                        tx.post(Update::ProfileFile(choose(owner, file)));
                    })
                    .is_err()
                {
                    self.profile_reply(Reply::Failed);
                }
            }
        }
        self.fly.focus = None;
        self.fly.repaint();
    }
    pub(super) fn profile_reply(&mut self, reply: Reply) {
        if !self.profile_dialog_open() {
            return;
        }
        self.ui.profile_file = match reply {
            Reply::Cancelled => FileState::Idle,
            Reply::Failed => FileState::Failed,
            Reply::Exported => FileState::Exported,
            Reply::Loaded(data) => {
                let info = data.summary();
                self.profile_file.pending = Some(data);
                info
            }
        };
        self.fly.focus = None;
        self.fly.repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leaving_profiles_discards_a_candidate_but_preserves_the_undo_point() {
        let cfg = storage::Settings::first_run();
        let data = Box::new(Backup::from_settings(&cfg));
        let mut state = data.summary();
        let mut files = Files {
            pending: Some(data),
            undo: Some(Box::new(RestorePoint::capture(&cfg))),
        };
        files.leave(&mut state);
        assert!(files.pending.is_none());
        assert_eq!(state, FileState::Idle);
        assert!(files.undo.is_some());
        let mut waiting = FileState::Busy;
        files.leave(&mut waiting);
        assert_eq!(waiting, FileState::Busy);
    }
}
