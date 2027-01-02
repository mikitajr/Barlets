//! Explicit, bounded clipboard requests. Only the download hotkey creates one.
use super::*;
use native::clipboard;

// A delayed renderer can outlive a popup. Keep at most one read and one
// replacement request. User input always wins over a late clipboard result.
#[derive(Default)]
pub(super) struct Prefill {
    reading: bool,
    wanted: Option<(usize, u32)>,
}
impl Prefill {
    pub(super) fn cancel(&mut self) {
        self.wanted = None;
    }
    pub(super) fn pending(&self) -> bool {
        self.wanted.is_some()
    }
    fn request(&mut self, epoch: usize, sequence: u32) {
        self.wanted = Some((epoch, sequence));
    }
    fn start(&mut self) -> Option<(usize, u32)> {
        let request = self.wanted?;
        if self.reading {
            return None;
        }
        self.reading = true;
        Some(request)
    }
    fn complete(&mut self, epoch: usize) -> bool {
        self.reading = false;
        self.wanted.take_if(|request| request.0 == epoch).is_some()
    }
}

impl Host {
    pub(crate) fn prefill_download(&mut self) {
        if self.mode.isolated() || self.ui.download.folder_busy {
            return;
        }
        let sequence = clipboard::sequence();
        self.transfer.prefill.request(self.popup_epoch, sequence);
        self.start_paste();
    }

    fn start_paste(&mut self) {
        let Some((epoch, sequence)) = self.transfer.prefill.start() else {
            return;
        };
        let tx = self.tx.clone();
        let launch = thread::Builder::new()
            .name("download-link".into())
            .spawn(move || {
                let text = clipboard::hotkey_text(sequence, edit::LIMIT + 1).filter(|s| {
                    let s = s.trim_start();
                    s.get(..7)
                        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
                        || s.get(..8)
                            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
                });
                tx.post(Update::DownloadPaste(epoch, text));
            });
        if launch.is_err() {
            self.transfer.prefill.complete(epoch);
        }
    }

    pub(crate) fn paste_ready(&mut self, epoch: usize, text: Option<String>) {
        if !self.transfer.prefill.complete(epoch) {
            self.start_paste();
            return;
        }
        if self.page != Some(Page::Downloads) || self.popup_epoch != epoch {
            return;
        }
        let Some(text) = text else { return };
        let before = self.ui.size(self.page).1;
        let text = text.trim();
        if text.len() <= edit::LIMIT
            && !text.chars().any(char::is_whitespace)
            && download::validate(text).is_ok()
        {
            let mut line = edit::Line::default();
            if line.replace(text) {
                self.ui.download_panel.composer = line;
                self.edited_link();
                self.fly.focus = Some(Action::Download(D::Field));
                self.show_download_change(before);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_paste_coalesces_repeats_and_never_replaces_a_newer_edit() {
        let mut gate = Prefill::default();
        assert_eq!(gate.start(), None);
        gate.request(1, 200);
        assert_eq!(gate.start(), Some((1, 200)));
        for i in 2..=1000 {
            gate.request(i, i as u32);
            assert_eq!(gate.start(), None);
        }
        assert!(!gate.complete(1));
        assert_eq!(gate.start(), Some((1000, 1000)));
        gate.cancel();
        assert!(!gate.complete(1000));
        assert!(!gate.pending());
        gate.request(1001, 9000);
        assert_eq!(gate.start(), Some((1001, 9000)));
        assert!(gate.complete(1001));
        assert!(!gate.pending());
        assert_eq!(gate.start(), None);
    }
}
