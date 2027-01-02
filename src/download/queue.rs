//! Bounded, memory-only download scheduling. IDs belong to jobs, never rows.
use super::{Album, Error, Quality};
use std::{collections::VecDeque, path::PathBuf};

pub const LIMIT: usize = 24;

#[derive(Clone, Default)]
pub struct Request {
    pub url: String,
    pub folder: Option<PathBuf>,
    pub collection: bool,
    pub quality: Quality,
    pub remember: bool,
    pub proxy: String,
    pub album: Option<Album>,
    pub saved: usize,
}
#[derive(Clone)]
pub struct Job {
    pub id: u64,
    pub request: Request,
    pub title: String,
    pub has_quality: bool,
}

/// Use the visible media name or a public source identifier. Signed query
/// strings, fragments and enclosing folders stay in the in-memory request.
fn short_title(normalized: &str) -> String {
    let raw = normalized
        .split_once("://")
        .map_or(normalized, |(_, url)| url);
    let (path, query) = raw.split_once('?').unwrap_or((raw, ""));
    let (domain, tail) = path.split_once('/').unwrap_or((path, ""));
    let domain = domain.strip_prefix("www.").unwrap_or(domain);
    let public_id = match domain {
        "youtu.be" => tail.split('/').next(),
        "youtube.com" | "music.youtube.com" | "m.youtube.com" => {
            if tail == "watch" {
                query.split('&').find_map(|s| s.strip_prefix("v="))
            } else {
                tail.strip_prefix("shorts/")
                    .or_else(|| tail.strip_prefix("live/"))
                    .and_then(|v| v.split('/').next())
            }
        }
        _ => None,
    };
    if let Some(id) = public_id.filter(|v| {
        v.len() == 11
            && v.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    }) {
        return format!("YouTube  /  {id}");
    }
    super::file::queue_leaf(tail).unwrap_or_else(|| domain.to_owned())
}
pub struct Failure {
    pub job: Job,
    pub error: Error,
}
#[derive(Default)]
pub struct Queue {
    serial: u64,
    pending: VecDeque<Job>,
    active: Option<Job>,
    failures: VecDeque<Failure>,
}
impl Queue {
    pub fn pending(&self) -> &VecDeque<Job> {
        &self.pending
    }
    pub fn active(&self) -> Option<&Job> {
        self.active.as_ref()
    }
    pub fn failure(&self) -> Option<&Failure> {
        self.failures.front()
    }
    pub fn failure_count(&self) -> usize {
        self.failures.len()
    }
    pub fn next_failure(&mut self, showing: u64) {
        if self.failure().is_some_and(|f| f.job.id == showing) && self.failures.len() > 1 {
            self.failures.rotate_left(1);
        }
    }
    pub fn busy(&self) -> bool {
        self.active.is_some() || !self.pending.is_empty()
    }
    pub fn full(&self) -> bool {
        self.pending.len() >= LIMIT
    }
    pub fn enqueue(&mut self, mut request: Request) -> Result<u64, Error> {
        if request.url.len() > super::edit::LIMIT {
            return Err(Error::Invalid);
        }
        request.url = super::validate(&request.url)?;
        if self.full() {
            return Err(Error::Busy);
        }
        // Never reuse an ID, including at the integer boundary.
        let id = self.serial.checked_add(1).ok_or(Error::Busy)?;
        self.serial = id;
        let title = short_title(&request.url);
        let has_quality = Quality::for_normalized(&request.url);
        self.pending.push_back(Job {
            id,
            request,
            title,
            has_quality,
        });
        Ok(id)
    }
    pub fn begin(&mut self) -> Option<Job> {
        if self.active.is_some() {
            return None;
        }
        let job = self.pending.pop_front()?;
        self.active = Some(job.clone());
        Some(job)
    }
    pub fn current(&self, id: u64) -> bool {
        self.active.as_ref().is_some_and(|job| job.id == id)
    }
    pub fn finish(&mut self, id: u64, error: Option<Error>, album: Option<Album>) -> bool {
        if !self.current(id) {
            return false;
        }
        let mut job = self.active.take().unwrap();
        if let Some(error) = error.filter(|e| *e != Error::Cancelled) {
            job.request.saved = album.as_ref().map_or(0, |a| a.saved);
            job.request.album = album;
            // A failed batch still has a retry for each member. Bound the
            // separate, memory-only retry list to one full batch incl. active.
            if self.failures.len() > LIMIT {
                self.failures.pop_front();
            }
            self.failures.push_back(Failure { job, error });
        }
        true
    }
    pub fn cancel(&mut self, id: u64) -> bool {
        let Some(index) = self.pending.iter().position(|job| job.id == id) else {
            return false;
        };
        self.pending.remove(index);
        true
    }
    /// A one-position move has a stable target even after rows shift.
    pub fn move_job(&mut self, id: u64, earlier: bool) -> bool {
        let Some(index) = self.pending.iter().position(|job| job.id == id) else {
            return false;
        };
        let next = if earlier {
            index.checked_sub(1)
        } else {
            index.checked_add(1).filter(|n| *n < self.pending.len())
        };
        let Some(next) = next else {
            return false;
        };
        self.pending.swap(index, next);
        true
    }
    pub fn retry(&mut self, id: u64) -> Result<u64, Error> {
        let request = self
            .failure()
            .filter(|f| f.job.id == id)
            .ok_or(Error::Missing)?
            .job
            .request
            .clone();
        let next = self.enqueue(request)?;
        self.failures.pop_front();
        Ok(next)
    }
    pub fn dismiss(&mut self, id: u64) -> bool {
        if self.failure().is_some_and(|f| f.job.id == id) {
            self.failures.pop_front();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(n: usize) -> Request {
        Request {
            url: format!("https://example.org/{n}"),
            folder: Some(format!("folder-{n}").into()),
            collection: n % 2 == 0,
            quality: Quality::FullHd,
            remember: true,
            proxy: String::new(),
            album: None,
            saved: 0,
        }
    }
    #[test]
    fn queued_rows_never_expose_query_or_folders_and_decode_legible_names() {
        for (url, expected) in [
            (
                "https://example.org/account/Hello%20world.mp4?token=private",
                "Hello world.mp4",
            ),
            ("https://example.org/%E2%80%AEfile.mp4", "example.org"),
            (
                "https://example.org/hidden/no-name?user=private",
                "example.org",
            ),
            (
                "https://youtu.be/SampleLink1?abc=private",
                "YouTube  /  SampleLink1",
            ),
            (
                "https://www.youtube.com/watch?x=private&v=SampleLink1&y=private",
                "YouTube  /  SampleLink1",
            ),
            (
                "https://www.youtube.com/watch?v=not-a-valid-id",
                "youtube.com",
            ),
            ("https://example.org/%D0%9C%D0%B0%D0%B9.mp4", "Май.mp4"),
        ] {
            assert_eq!(short_title(url), expected);
        }
    }
    #[test]
    fn sequential_jobs_capture_choices_and_survive_a_closed_view() {
        let mut q = Queue::default();
        let a = q.enqueue(request(1)).unwrap();
        let b = q.enqueue(request(2)).unwrap();
        let job = q.begin().unwrap();
        assert_eq!(job.id, a);
        assert_eq!(job.request.folder, Some("folder-1".into()));
        assert!(!job.request.collection);
        assert!(q.begin().is_none());
        assert!(!q.finish(b, None, None));
        assert!(q.finish(a, None, None));
        assert_eq!(q.begin().unwrap().id, b);
        assert!(q.finish(b, None, None));
        assert!(!q.busy());
        assert!(q.failure().is_none());
    }
    #[test]
    fn stale_controls_cannot_cancel_or_reorder_the_next_job() {
        let mut q = Queue::default();
        let a = q.enqueue(request(1)).unwrap();
        let b = q.enqueue(request(2)).unwrap();
        let c = q.enqueue(request(3)).unwrap();
        assert!(!q.move_job(a, true));
        assert!(!q.move_job(c, false));
        assert!(q.move_job(c, true));
        assert_eq!(
            q.pending().iter().map(|j| j.id).collect::<Vec<_>>(),
            [a, c, b]
        );
        assert_eq!(q.begin().unwrap().id, a);
        assert!(!q.cancel(a));
        assert!(q.finish(a, Some(Error::Cancelled), None));
        assert_eq!(q.begin().unwrap().id, c);
        assert!(!q.current(a));
        assert!(!q.finish(a, Some(Error::Network), None));
        assert!(q.cancel(b));
        assert!(!q.cancel(b));
        assert!(!q.move_job(b, true));
    }
    #[test]
    fn blocked_transfer_advances_and_later_errors_do_not_replace_earlier_retries() {
        let mut q = Queue::default();
        let ids: Vec<_> = (0..4).map(|i| q.enqueue(request(i)).unwrap()).collect();
        for (id, result) in ids.iter().zip([
            Some(Error::Blocked),
            Some(Error::Network),
            Some(Error::Cancelled),
            None,
        ]) {
            assert_eq!(q.begin().unwrap().id, *id);
            assert!(q.finish(*id, result, None));
        }
        assert!(!q.busy());
        assert_eq!(q.failure_count(), 2);
        assert_eq!(q.failure().unwrap().job.id, ids[0]);
        q.next_failure(ids[0]);
        q.next_failure(ids[0]);
        assert_eq!(q.failure().unwrap().job.id, ids[1]);
        assert!(!q.dismiss(ids[0]));
        q.retry(ids[1]).unwrap();
        assert_eq!(q.failure().unwrap().job.id, ids[0]);
        assert!(q.dismiss(ids[0]));
        assert!(q.failure().is_none());
        assert_eq!(q.begin().unwrap().request.url, "https://example.org/1");
    }
    #[test]
    fn retries_get_new_ids_and_keep_failure_when_queue_is_full() {
        let mut q = Queue::default();
        let a = q.enqueue(request(7)).unwrap();
        q.begin();
        q.finish(a, Some(Error::Network), None);
        for n in 0..LIMIT {
            q.enqueue(request(n)).unwrap();
        }
        assert_eq!(q.retry(a), Err(Error::Busy));
        assert_eq!(q.failure().unwrap().job.id, a);
        let first = q.pending()[0].id;
        q.cancel(first);
        let retry = q.retry(a).unwrap();
        assert_ne!(retry, a);
        assert_eq!(
            q.pending().back().unwrap().request.url,
            "https://example.org/7"
        );
        assert!(q.failure().is_none());
        assert_eq!(q.retry(a), Err(Error::Missing));
        assert!(!q.dismiss(a));
    }
    #[test]
    fn bounds_never_wrap_ids_or_discard_waiting_jobs() {
        let mut q = Queue::default();
        for n in 0..LIMIT {
            q.enqueue(request(n)).unwrap();
        }
        assert_eq!(q.enqueue(request(999)), Err(Error::Busy));
        assert_eq!(q.pending().len(), LIMIT);
        q.serial = u64::MAX;
        let id = q.pending()[0].id;
        q.cancel(id);
        assert_eq!(q.enqueue(request(1000)), Err(Error::Busy));
    }
    #[test]
    fn retry_keeps_the_confirmed_collection_cursor_and_captured_options() {
        let mut q = Queue::default();
        let mut spec = request(42);
        spec.quality = Quality::Uhd;
        let id = q.enqueue(spec).unwrap();
        q.begin();
        let album = Album {
            page: std::sync::Arc::new(crate::download::Page {
                items: vec!["a".into(), "b".into(), "c".into()],
                ..Default::default()
            }),
            saved: 2,
            bytes: 640,
        };
        q.finish(id, Some(Error::Incomplete), Some(album));
        let retry = q.retry(id).unwrap();
        let job = q.begin().unwrap();
        assert_eq!(job.id, retry);
        assert_eq!(job.request.saved, 2);
        let cursor = job.request.album.unwrap();
        assert_eq!(cursor.saved, 2);
        assert_eq!(cursor.bytes, 640);
        assert_eq!(job.request.folder, Some("folder-42".into()));
        assert_eq!(job.request.quality, Quality::Uhd);
        assert!(job.request.collection && job.request.remember);
        assert!(q.finish(retry, Some(Error::Network), None));
        assert_eq!(q.failure().unwrap().job.id, retry);
        assert!(q.retry(id).is_err());
    }
    #[test]
    fn invalid_or_unbounded_links_never_occupy_a_queue_slot() {
        let mut q = Queue::default();
        for url in [
            String::new(),
            "file:///private".into(),
            "https://example.org/".to_owned() + &"x".repeat(super::super::edit::LIMIT),
        ] {
            assert_eq!(
                q.enqueue(Request {
                    url,
                    ..Default::default()
                }),
                Err(Error::Invalid)
            );
        }
        assert!(!q.busy());
        assert_eq!(q.enqueue(request(1)), Ok(1));
    }
}
