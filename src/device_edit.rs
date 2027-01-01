//! A device profile stays in memory as a draft until the user applies it.
//! WM_CHAR is handled only in this specific field. No hooks or clipboard monitoring.
use super::*;

impl Host {
    pub(super) fn profile_control(&mut self, a: Action) {
        if self.page != Some(Page::Settings) || self.ui.section != Section::Devices {
            return;
        }
        let target_slot = match a {
            Action::EditDevice(d) => Some(barlets::devices::DeviceSlot::Primary(d)),
            Action::EditExtraDevice(k) => Some(barlets::devices::DeviceSlot::Extra(k)),
            _ => None,
        };
        if let Some(slot) = target_slot {
            let present = self
                .ui
                .devices
                .slot_state(slot)
                .is_some_and(|(_, st)| st.present());
            if !present {
                return;
            }
            self.ui.status.clear();
            if self
                .ui
                .device_draft
                .as_ref()
                .is_some_and(|p| p.slot == slot)
            {
                self.ui.device_draft = None;
                self.fly.focus = Some(a);
            } else {
                self.ui.device_draft = Some(self.ui.cfg.profiles.edit_slot(slot));
                self.fly.focus = Some(Action::Rename);
                let h = self.ui.size(self.page).1;
                self.scroll_by((498 - h - self.ui.scroll).max(0), false);
            }
        } else if let Some(item) = &mut self.ui.device_draft {
            item.typing = false;
            match a {
                Action::Rename => {
                    item.typing = true;
                    self.fly.focus = Some(a);
                }
                Action::DefaultName => {
                    item.name = barlets::devices::NameEdit::new("");
                    item.typing = true;
                    self.fly.focus = Some(Action::Rename);
                }
                Action::Rank(rank) => item.rank = rank,
                Action::DeviceLow(level) => item.low = level,
                Action::CancelDevice => {
                    self.fly.focus = Some(match item.slot {
                        barlets::devices::DeviceSlot::Primary(d) => Action::EditDevice(d),
                        barlets::devices::DeviceSlot::Extra(k) => Action::EditExtraDevice(k),
                    });
                    self.ui.device_draft = None;
                }
                _ => return,
            }
        }
        self.fly.repaint();
    }
    pub(super) fn profile_key(&mut self, key: u16) -> bool {
        let Some(draft) = &mut self.ui.device_draft else {
            return false;
        };
        if key == VK_ESCAPE {
            self.profile_control(Action::CancelDevice);
            return true;
        }
        if !draft.typing {
            return false;
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
        match key {
            VK_RETURN => self.action(Action::ApplyDevice),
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
                draft.typing = false;
                self.fly.focus = Some(Action::Rename);
                return false;
            }
            VK_PRIOR | VK_NEXT => return false,
            0x31..=0x39 if ctrl => return false,
            _ => return true,
        }
        self.fly.repaint();
        true
    }
    pub(super) fn profile_char(&mut self, unit: u16) {
        if let Some(draft) = &mut self.ui.device_draft
            && draft.typing
            && draft.name.input(unit)
        {
            self.fly.repaint();
        }
    }
}
