//! Load only the five visible rows. One short-lived worker at most, even
//! if Windows is slow and the user turns several pages in quick succession.
use super::*;
use history::Listing;

#[derive(Default)]
pub(super) struct Previews {
    stop: Option<Arc<AtomicBool>>,
}

impl Previews {
    pub fn cancel(&self) {
        if let Some(flag) = &self.stop {
            flag.store(true, Ordering::Release);
        }
    }

    pub fn start(&mut self, list: &Listing, tx: &worker::Relay) {
        if self.stop.is_some() {
            return;
        }
        let items: Vec<_> = list
            .records
            .iter()
            .filter(|item| item.preview.is_none() && item.video_path().is_some())
            .cloned()
            .collect();
        if items.is_empty() {
            return;
        }
        let tx = tx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let work = thread::Builder::new()
            .name("download-frames".into())
            .spawn(move || {
                for item in items {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let frame = item.video_frame();
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if !matches!(frame, Ok(None)) {
                        tx.post(Update::DownloadService(Message::Frame(item.id, frame)));
                    }
                }
                tx.post(Update::DownloadService(Message::FramesDone));
            });
        if work.is_ok() {
            self.stop = Some(cancel);
        }
    }

    pub fn apply(
        &self,
        list: &mut Listing,
        id: u64,
        frame: Result<Option<Vec<u8>>, folder::Presence>,
    ) -> bool {
        if self.stop.as_ref().is_none_or(|s| s.load(Ordering::Acquire)) {
            return false;
        }
        let Some(row) = list
            .records
            .iter_mut()
            .find(|r| r.id == id && r.video_path().is_some())
        else {
            return false;
        };
        match frame {
            Ok(Some(pixels)) if pixels.len() == 80 * 80 * 4 => row.preview = Some(pixels),
            Err(status @ (folder::Presence::Missing | folder::Presence::Changed)) => {
                row.presence = Some(status);
                row.preview = None;
            }
            _ => return false,
        }
        true
    }

    // Frame and completion messages share the same sender. Once the marker
    // arrives no older results can be delivered to a newly visible page.
    pub fn finished(&mut self) -> bool {
        self.stop.take().is_some_and(|s| s.load(Ordering::Acquire))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_pages_cannot_attach_images_to_reused_ids() {
        let mut loader = Previews {
            stop: Some(Arc::new(AtomicBool::new(false))),
        };
        let mut list = Listing::sample(1_798_538_400);
        let frame = || Ok(Some(vec![9; 80 * 80 * 4]));
        assert!(!loader.apply(&mut list, 4, frame()));
        assert!(!loader.apply(&mut list, 5, Ok(Some(vec![5; 2]))));
        loader.cancel();
        assert!(!loader.apply(&mut list, 5, frame()));
        assert!(loader.finished());
        assert!(list.records.iter().all(|r| r.preview.is_none()));
        loader.stop = Some(Arc::new(AtomicBool::new(false)));
        assert!(loader.apply(&mut list, 5, frame()));
        assert!(list.records[0].preview.is_some());
        assert!(loader.apply(&mut list, 5, Err(folder::Presence::Missing)));
        assert!(list.records[0].preview.is_none());
        assert!(list.records[0].available().is_none());
        assert!(!loader.finished());
    }
}
