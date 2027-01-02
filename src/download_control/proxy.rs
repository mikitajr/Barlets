//! The draft is transient. Only a validated, credential-free endpoint can be saved.
use super::*;
use download::proxy::Proxy;
const PROXY_LIMIT: usize = 1024;

impl Host {
    pub(crate) fn apply_proxy(&mut self) -> bool {
        let Some(line) = &self.ui.download_panel.proxy else {
            return false;
        };
        let raw = line.value().trim();
        let value = if raw.is_empty() {
            String::new()
        } else {
            let Ok(proxy) = Proxy::parse(raw) else {
                self.message(barlets::tr!(dl_proxy_error));
                return false;
            };
            proxy.as_str().to_owned()
        };
        self.ui.download_panel.proxy = None;
        self.ui.status.clear();
        self.ui.download.error = None;
        for tool in download::external::Tool::ALL {
            if self.ui.download_panel.jobs.error(tool) == Some(Error::Proxy) {
                self.ui.download_panel.jobs.clear_error(tool);
            }
        }
        if self.ui.cfg.download_proxy != value {
            self.ui.cfg.download_proxy = value;
            self.save();
        }
        true
    }
    pub(super) fn proxy_action(&mut self, action: D) {
        self.fly.focus = Some(Action::Download(D::EditProxy));
        self.ui.status.clear();
        match action {
            D::EditProxy => {
                let mut line = edit::Line::default();
                if self.ui.cfg.download_proxy == "!" {
                    self.message(barlets::tr!(dl_proxy_error));
                } else {
                    line.replace(&self.ui.cfg.download_proxy);
                }
                line.all();
                self.ui.download_panel.proxy = Some(line);
            }
            D::ClearProxy => self.ui.download_panel.proxy = Some(edit::Line::default()),
            D::ApplyProxy => {
                self.apply_proxy();
            }
            D::PasteProxy => {
                if self.mode.isolated() {
                    self.message(barlets::tr!(app_no_paste));
                    return;
                }
                let Some(line) = self.ui.download_panel.proxy.as_mut() else {
                    return;
                };
                let valid =
                    native::clipboard::paste(self.fly.raw, PROXY_LIMIT + 1).is_some_and(|text| {
                        let text = text.trim();
                        !text.is_empty()
                            && !text.contains('@')
                            && line.value().len() - line.selected().len() + text.len()
                                <= PROXY_LIMIT
                            && line.replace(text)
                    });
                if !valid {
                    self.message(barlets::tr!(dl_proxy_error));
                }
            }
            _ => {}
        }
    }
    pub(crate) fn proxy_event(&mut self, msg: u32, w: usize, l: isize) -> bool {
        let key = w as u16;
        let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
        let Some(line) = self.ui.download_panel.proxy.as_mut() else {
            return false;
        };
        if msg == WM_LBUTTONDOWN {
            if self.fly.hit(l) != Some(Action::Download(D::EditProxy)) {
                return false;
            }
            self.down = None;
            self.fly.focus = Some(Action::Download(D::EditProxy));
            self.fly.point_proxy(&mut self.ui, l, shift);
        } else if msg == WM_PASTE
            || msg == WM_KEYDOWN && (ctrl && key == u16::from(b'V') || shift && key == VK_INSERT)
        {
            self.proxy_action(D::PasteProxy);
        } else if msg == WM_CHAR {
            if key < 32 || key == 127 || ctrl {
                return true;
            }
            self.ui.status.clear();
            if key == u16::from(b'@')
                || line.value().len() - line.selected().len() >= PROXY_LIMIT
                || !line.character(key) && !(0xd800..=0xdbff).contains(&key)
            {
                self.message(barlets::tr!(dl_proxy_error));
            }
        } else if msg == WM_KEYDOWN {
            if let Some(k) = edit_key(key) {
                line.key(k, shift, ctrl);
                self.ui.status.clear();
            } else if key == VK_ESCAPE {
                self.ui.download_panel.proxy = None;
                self.ui.status.clear();
                self.fly.focus = Some(Action::Download(D::EditProxy));
            } else if key == VK_RETURN || key == VK_TAB {
                if l & (1 << 30) == 0 && self.apply_proxy() {
                    self.fly.focus = Some(Action::Download(D::EditProxy));
                    if key == VK_TAB {
                        self.fly.repaint();
                        return false;
                    }
                }
            } else if ctrl && key == u16::from(b'A') {
                line.all();
            } else if ctrl && (key == u16::from(b'C') || key == u16::from(b'X')) {
                if !self.mode.isolated()
                    && !line.selected().is_empty()
                    && native::clipboard::copy(self.fly.raw, line.selected())
                    && key == u16::from(b'X')
                {
                    line.replace("");
                    self.ui.status.clear();
                }
            } else {
                return key == VK_SPACE;
            }
        } else {
            return false;
        }
        self.fly.repaint();
        true
    }
}
