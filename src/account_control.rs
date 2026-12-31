//! Manage only the appearance of profiles already detected by the quota bridge.
use super::*;
use barlets::view::{AccountAction as A, AccountEdit};

impl Host {
    pub(super) fn account_action(&mut self, action: A) {
        if self.page != Some(Page::Settings) || self.ui.detail != Detail::Accounts {
            return;
        }
        self.ui.status.clear();
        let mut changed = false;
        if !matches!(action, A::Save) {
            self.ui.accounts.edit = None;
        }
        match action {
            A::Edit(i) => {
                self.ui.accounts.edit = AccountEdit::new(&self.ui, i);
                self.fly.focus = None;
            }
            A::Save => {
                let Some(draft) = self.ui.accounts.edit.as_ref() else {
                    return;
                };
                if let Some(snapshot) = self.ui.data.iter().find(|s| draft.matches(s))
                    && let Some(name) = draft.changed_name()
                {
                    if !self.ui.cfg.accounts.rename(snapshot, &name) {
                        self.message(barlets::tr!(quota_name_invalid));
                        return;
                    }
                    changed = true;
                }
                self.ui.accounts.edit = None;
            }
            A::Cancel => {}
            A::Toggle(i) => {
                if let Some(s) = self.ui.data.get(i) {
                    self.ui.cfg.accounts.toggle(s);
                    changed = true;
                }
            }
            A::Next => {
                self.ui.accounts.page = (self.ui.accounts.page + 1) % self.ui.account_pages()
            }
        }
        if changed {
            self.save();
            self.arrange();
        } else {
            self.fly.repaint();
        }
    }

    pub(super) fn account_key(&mut self, key: u16) -> bool {
        let Some(draft) = &mut self.ui.accounts.edit else {
            return false;
        };
        let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
        match key {
            VK_ESCAPE => self.account_action(A::Cancel),
            VK_RETURN => self.account_action(A::Save),
            VK_BACK => {
                draft.name.backspace();
            }
            VK_DELETE if draft.name.selected() => {
                draft.name.backspace();
            }
            0x41 if ctrl => draft.name.select_all(),
            0x56 if ctrl => {
                if let Some(text) = native::clipboard::paste(self.fly.raw, 1024) {
                    draft.name.replace(&text);
                }
            }
            VK_TAB => {
                self.account_action(A::Save);
                return self.ui.accounts.edit.is_some();
            }
            VK_PRIOR | VK_NEXT => return false,
            0x31..=0x39 if ctrl => return false,
            _ => return true,
        }
        self.fly.repaint();
        true
    }
}
