//! Bound the whole HID pass as well as each transfer. Device enumeration and
//! driver cancellation are synchronous even with overlapped ReadFile.
use super::*;
use barlets::devices::{Connection, discover_devices};
use std::time::Instant;

static READING: AtomicBool = AtomicBool::new(false);
struct Permit(&'static AtomicBool);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release)
    }
}

pub(super) struct Pending {
    mask: [bool; 3],
    deadline: Instant,
    receiver: Option<Rx<[Sample; 3]>>,
}
impl Pending {
    pub(super) fn start(query: [bool; 3]) -> Self {
        Self::discover(query, [false; 3])
    }
    pub(super) fn discover(query: [bool; 3], identify_only: [bool; 3]) -> Self {
        let mask = std::array::from_fn(|i| query[i] || identify_only[i]);
        Self::begin(mask, &READING, Duration::from_millis(1500), move |_| {
            discover_devices(query, identify_only)
        })
    }
    fn begin(
        mask: [bool; 3],
        permit: &'static AtomicBool,
        limit: Duration,
        read: impl FnOnce([bool; 3]) -> [Sample; 3] + Send + 'static,
    ) -> Self {
        let mut job = Self {
            mask,
            deadline: Instant::now() + limit,
            receiver: None,
        };
        if !mask.contains(&true) || permit.swap(true, Ordering::Acquire) {
            return job;
        }
        let guard = Permit(permit);
        let (send, receive) = mpsc::sync_channel(1);
        if thread::Builder::new()
            .name("hid".into())
            .spawn(move || {
                let result = read(mask);
                drop(guard);
                let _ = send.send(result);
            })
            .is_ok()
        {
            job.receiver = Some(receive)
        }
        job
    }
    pub(super) fn finish(self) -> [Sample; 3] {
        self.receiver
            .and_then(|r| {
                r.recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
                    .ok()
            })
            .unwrap_or_else(|| {
                self.mask.map(|on| {
                    if on {
                        Sample::status(Connection::Unavailable)
                    } else {
                        Sample::default()
                    }
                })
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_driver_call_cannot_wait_forever_or_outlive_its_ticket() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        let (release, gate) = mpsc::channel::<()>();
        let pending = Pending::begin(
            [true, false, false],
            &BUSY,
            Duration::from_millis(10),
            move |_| {
                let _ = gate.recv_timeout(Duration::from_secs(3));
                [Sample::default(); 3]
            },
        );
        let result = pending.finish();
        assert_eq!(result[0].connection, Connection::Unavailable);
        assert_eq!(result[1], Sample::default());
        let mut book = DeviceBook::default();
        book.observe(result, 1);
        assert!(book.0.iter().all(|d| !d.present()));
        let next = Pending::begin([true; 3], &BUSY, Duration::from_millis(5), |_| {
            panic!("duplicate probe")
        });
        assert!(next.receiver.is_none());
        release.send(()).unwrap();
        let start = Instant::now();
        while BUSY.load(Ordering::Acquire) {
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::yield_now()
        }
        let fresh = Pending::begin([true; 3], &BUSY, Duration::from_secs(2), |_| {
            [Sample::status(Connection::NoLink); 3]
        });
        assert_eq!(fresh.finish()[1].connection, Connection::NoLink);
    }
}
