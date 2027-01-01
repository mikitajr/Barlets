//! Bound the whole HID pass as well as each transfer. Device enumeration and
//! driver cancellation are synchronous even with overlapped ReadFile.
use super::*;
use barlets::devices::{Connection, ScanReport, discover_all};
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
    receiver: Option<Rx<ScanReport>>,
}
impl Pending {
    pub(super) fn start(query: [bool; 3]) -> Self {
        Self::discover(query, [false; 3], false, Vec::new())
    }
    pub(super) fn discover(
        query: [bool; 3],
        identify_only: [bool; 3],
        read_extras: bool,
        skip_extras: Vec<u64>,
    ) -> Self {
        let mask = std::array::from_fn(|i| query[i] || identify_only[i]);
        Self::begin(
            mask,
            read_extras,
            &READING,
            Duration::from_millis(4500),
            move |_| discover_all(query, identify_only, read_extras, &skip_extras),
        )
    }
    fn begin(
        mask: [bool; 3],
        read_extras: bool,
        permit: &'static AtomicBool,
        limit: Duration,
        read: impl FnOnce([bool; 3]) -> ScanReport + Send + 'static,
    ) -> Self {
        let mut job = Self {
            mask,
            deadline: Instant::now() + limit,
            receiver: None,
        };
        if (!mask.contains(&true) && !read_extras) || permit.swap(true, Ordering::Acquire) {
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
    pub(super) fn finish(self) -> ScanReport {
        self.receiver
            .and_then(|r| {
                r.recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
                    .ok()
            })
            .unwrap_or_else(|| ScanReport {
                primary: self.mask.map(|on| {
                    if on {
                        Sample::status(Connection::Unavailable)
                    } else {
                        Sample::default()
                    }
                }),
                extras: Vec::new(),
                bt_container_keys: Vec::new(),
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
            false,
            &BUSY,
            Duration::from_millis(10),
            move |_| {
                let _ = gate.recv_timeout(Duration::from_secs(3));
                ScanReport::default()
            },
        );
        let result = pending.finish();
        assert_eq!(result.primary[0].connection, Connection::Unavailable);
        assert_eq!(result.primary[1], Sample::default());
        let mut book = DeviceBook::default();
        book.observe_report(result, 1);
        assert!(book.0.iter().all(|d| !d.present()));
        let next = Pending::begin([true; 3], false, &BUSY, Duration::from_millis(5), |_| {
            panic!("duplicate probe")
        });
        assert!(next.receiver.is_none());
        release.send(()).unwrap();
        let start = Instant::now();
        while BUSY.load(Ordering::Acquire) {
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::yield_now()
        }
        let fresh = Pending::begin([true; 3], false, &BUSY, Duration::from_secs(2), |_| {
            ScanReport {
                primary: [Sample::status(Connection::NoLink); 3],
                ..ScanReport::default()
            }
        });
        assert_eq!(fresh.finish().primary[1].connection, Connection::NoLink);
    }
}
