//! Optional WebNowPlaying v3 adapter. One local origin, one connected client.
//! The socket and command event block in the same Windows wait. This thread
//! exists only while the user has enabled music sites and the player.
use barlets::{
    media::{Timeline, Track, Transport},
    music::{
        Policy, Sources,
        web::{Link, Session},
    },
};
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    os::windows::io::AsRawSocket,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tungstenite::{
    Message, WebSocket, accept_hdr_with_config,
    handshake::server::{Request, Response},
    protocol::WebSocketConfig,
};
use windows_sys::Win32::{
    Networking::WinSock::*,
    System::Threading::{INFINITE, WaitForMultipleObjects},
};
const ORIGIN: &str = "chrome-extension://jfakgfcdgpghbbefmdfjkbdlibjgnbli";
type Notify = Arc<dyn Fn() + Send + Sync>;
struct Event(WSAEVENT);
impl Event {
    fn new() -> Option<Self> {
        // Created only after TcpListener initialized Winsock for this process.
        let e = unsafe { WSACreateEvent() };
        (e != 0).then_some(Self(e))
    }
    fn observe(&self, stream: &impl AsRawSocket, flags: u32) -> bool {
        unsafe { WSAEventSelect(stream.as_raw_socket() as usize, self.0, flags as i32) == 0 }
    }
    fn flags(&self, stream: &impl AsRawSocket) -> Option<u32> {
        let mut events = WSANETWORKEVENTS::default();
        (unsafe { WSAEnumNetworkEvents(stream.as_raw_socket() as usize, self.0, &mut events) } == 0)
            .then_some(events.lNetworkEvents as u32)
    }
    fn wake(&self) -> bool {
        unsafe { WSASetEvent(self.0) != 0 }
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            WSACloseEvent(self.0);
        }
    }
}
#[derive(Default)]
struct State {
    link: Link,
    session: Session,
    pending: Option<(u32, u64)>,
    failed: Option<u64>,
}
impl State {
    fn message(&mut self, text: &str, now: i64) -> bool {
        if let Some(result) = text.strip_prefix("3 ") {
            let Some((id, status)) = result.split_once(' ') else {
                return false;
            };
            let Some((event, revision)) = self.pending else {
                return false;
            };
            if id.parse() != Ok(event) || !matches!(status, "1" | "2") {
                return false;
            }
            self.pending = None;
            // Only the latest command can supply feedback. A newer success
            // supersedes any unread failure before the worker takes its view.
            self.failed = (status == "2").then_some(revision);
            return self.failed.is_some();
        }
        self.session.ingest(text, now)
    }
    fn snapshot(&mut self, policy: Policy) -> Snapshot {
        let songs = self.session.selections(policy);
        let failed = self
            .failed
            .take()
            .filter(|rev| songs.iter().any(|(track, _)| track.revision == *rev));
        Snapshot {
            link: self.link,
            sources: self.session.sources(),
            songs,
            failed,
        }
    }
}
#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub link: Link,
    pub sources: Sources,
    pub failed: Option<u64>,
    pub songs: Vec<(Track, Option<Timeline>)>,
}
type Job = (Policy, u64, Transport);
const MAX_VOLUMES: usize = 16;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VolumeJob {
    policy: Policy,
    revision: u64,
    level: u8,
}
struct Volumes {
    items: [Option<VolumeJob>; MAX_VOLUMES],
    len: usize,
    closed: bool,
}
impl Volumes {
    const fn new() -> Self {
        Self {
            items: [None; MAX_VOLUMES],
            len: 0,
            closed: false,
        }
    }
    fn push(&mut self, policy: Policy, revision: u64, level: u8) -> bool {
        if self.closed {
            return false;
        }
        let next = VolumeJob {
            policy,
            revision,
            level,
        };
        if let Some(index) = self.items[..self.len]
            .iter()
            .position(|slot| slot.is_some_and(|job| job.revision == revision))
        {
            self.items.copy_within(index + 1..self.len, index);
            self.items[self.len - 1] = Some(next);
            return true;
        }
        if self.len == MAX_VOLUMES {
            self.items.copy_within(1..MAX_VOLUMES, 0);
            self.len -= 1;
        }
        self.items[self.len] = Some(next);
        self.len += 1;
        true
    }
    fn take(&mut self) -> ([Option<VolumeJob>; MAX_VOLUMES], usize) {
        let len = self.len;
        self.len = 0;
        (std::mem::replace(&mut self.items, [None; MAX_VOLUMES]), len)
    }
    fn clear(&mut self) {
        self.items[..self.len].fill(None);
        self.len = 0;
    }
    fn close(&mut self) {
        self.closed = true;
        self.clear();
    }
}
fn next_sequence(current: u32, pending: Option<(u32, u64)>) -> u32 {
    let next = current.wrapping_add(1);
    if pending.is_some_and(|(id, _)| id == next) {
        next.wrapping_add(1)
    } else {
        next
    }
}
pub(super) struct Bridge {
    #[cfg(test)]
    address: SocketAddr,
    state: Arc<Mutex<State>>,
    volumes: Arc<Mutex<Volumes>>,
    tx: Option<SyncSender<Job>>,
    wake: Arc<Event>,
    thread: Option<JoinHandle<()>>,
}
impl Bridge {
    pub fn create(port: u16, notify: Notify) -> Option<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok()?;
        #[cfg(test)]
        let address = listener.local_addr().ok()?;
        let (tx, rx) = mpsc::sync_channel(8);
        let state = Arc::new(Mutex::new(State {
            link: Link::Listening,
            ..Default::default()
        }));
        let volumes = Arc::new(Mutex::new(Volumes::new()));
        let wake = Arc::new(Event::new()?);
        let signal = wake.clone();
        let data = state.clone();
        let queued = volumes.clone();
        let thread = thread::Builder::new()
            .name("music-web".into())
            .spawn(move || {
                serve(listener, &signal, rx, &queued, &data, &notify);
                if let Ok(mut v) = queued.lock() {
                    v.close();
                }
                if let Ok(mut state) = data.lock() {
                    state.link = Link::Busy;
                    state.session = Session::default();
                }
                notify();
            })
            .ok()?;
        Some(Self {
            #[cfg(test)]
            address,
            state,
            volumes,
            tx: Some(tx),
            wake,
            thread: Some(thread),
        })
    }
    pub fn view(&self, policy: Policy) -> Snapshot {
        let Ok(mut state) = self.state.lock() else {
            return Snapshot {
                link: Link::Busy,
                ..Snapshot::default()
            };
        };
        state.snapshot(policy)
    }
    pub fn control(&self, policy: Policy, revision: u64, action: Transport) -> bool {
        let queued = match action {
            Transport::Volume(level) => self
                .volumes
                .lock()
                .is_ok_and(|mut v| v.push(policy, revision, level)),
            _ => self
                .tx
                .as_ref()
                .is_some_and(|tx| tx.try_send((policy, revision, action)).is_ok()),
        };
        queued && self.wake.wake()
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        if let Ok(mut v) = self.volumes.lock() {
            v.close();
        }
        self.tx.take();
        self.wake.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn accept(stream: TcpStream, address: SocketAddr, event: &Event) -> Option<WebSocket<TcpStream>> {
    // An accepted socket inherits WSAEventSelect. Detach it for the bounded
    // opening handshake before attaching the read/close event below.
    if unsafe { WSAEventSelect(stream.as_raw_socket() as usize, 0, 0) } != 0 {
        return None;
    }
    stream.set_nonblocking(false).ok()?;
    let limit = Some(Duration::from_millis(1200));
    stream.set_read_timeout(limit).ok()?;
    stream.set_write_timeout(limit).ok()?;
    stream.set_nodelay(true).ok()?;
    let config = WebSocketConfig::default()
        .read_buffer_size(8192)
        .write_buffer_size(0)
        .max_write_buffer_size(32768)
        .max_message_size(Some(5 * 1024 * 1024))
        .max_frame_size(Some(5 * 1024 * 1024));
    let host = address.to_string();
    let mut ws = accept_hdr_with_config(
        stream,
        |req: &Request, res: Response| {
            let valid = req.uri().path() == "/"
                && req.uri().query().is_none()
                && req
                    .headers()
                    .get("Host")
                    .is_some_and(|s| s.as_bytes() == host.as_bytes())
                && req
                    .headers()
                    .get("Origin")
                    .is_some_and(|s| s.as_bytes() == ORIGIN.as_bytes());
            if valid {
                Ok(res)
            } else {
                Err(tungstenite::http::Response::builder()
                    .status(403)
                    .body(None)
                    .unwrap())
            }
        },
        Some(config),
    )
    .ok()?;
    ws.send(Message::text(concat!(
        "ADAPTER_VERSION ",
        env!("CARGO_PKG_VERSION"),
        ";WNPLIB_REVISION 3"
    )))
    .ok()?;
    if !event.observe(ws.get_ref(), FD_READ | FD_CLOSE) {
        return None;
    }
    Some(ws)
}

fn receive(ws: &mut WebSocket<TcpStream>, state: &Mutex<State>, notify: &Notify) -> bool {
    for _ in 0..64 {
        match ws.read() {
            Ok(Message::Text(text)) => {
                if text.len() > 65536 {
                    return false;
                }
                let changed = state
                    .lock()
                    .is_ok_and(|mut s| s.message(&text, chrono::Utc::now().timestamp_millis()));
                if changed {
                    notify();
                }
            }
            Ok(Message::Binary(data)) => {
                if let Ok(mut s) = state.lock() {
                    s.session.picture(&data);
                }
            }
            Ok(Message::Close(_)) => return false,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => return true,
            Err(_) => return false,
        }
    }
    // A continuous flood should not starve shutdown requests or the player.
    false
}
fn serve(
    listener: TcpListener,
    wake: &Event,
    rx: Receiver<Job>,
    volumes: &Mutex<Volumes>,
    state: &Mutex<State>,
    notify: &Notify,
) -> Option<()> {
    let address = listener.local_addr().ok()?;
    let opened = Event::new()?;
    let readable = Event::new()?;
    if !opened.observe(&listener, FD_ACCEPT) {
        return None;
    }
    let mut socket: Option<WebSocket<TcpStream>> = None;
    let mut sequence = 0u32;
    let handles = [wake.0 as _, opened.0 as _, readable.0 as _];
    loop {
        let count = if socket.is_some() { 3 } else { 2 };
        // Handles outlive this loop. Order gives the command queue priority.
        let mut close = false;
        match unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, INFINITE) } {
            0 => {
                unsafe {
                    WSAResetEvent(wake.0);
                }
                let mut disconnected = false;
                loop {
                    let (policy, revision, action) = match rx.try_recv() {
                        Ok(task) => task,
                        Err(TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                    };
                    let command = {
                        let data = state.lock().ok()?;
                        sequence = next_sequence(sequence, data.pending);
                        data.session.command(policy, revision, action, sequence)
                    };
                    if let Some(ws) = &mut socket
                        && let Some(data) = command
                    {
                        if ws.send(Message::text(data)).is_err() {
                            close = true;
                            break;
                        }
                        let mut data = state.lock().ok()?;
                        data.pending = Some((sequence, revision));
                        data.failed = None;
                    } else {
                        let mut data = state.lock().ok()?;
                        data.pending = None;
                        data.failed = Some(revision);
                        drop(data);
                        notify();
                    }
                }
                if !close {
                    let (batch, len, closed) = {
                        let mut v = volumes.lock().ok()?;
                        let (batch, len) = v.take();
                        (batch, len, v.closed)
                    };
                    disconnected |= closed;
                    for job in batch.into_iter().take(len).flatten() {
                        let command = {
                            let data = state.lock().ok()?;
                            sequence = next_sequence(sequence, data.pending);
                            data.session.command(
                                job.policy,
                                job.revision,
                                Transport::Volume(job.level),
                                sequence,
                            )
                        };
                        if let Some(ws) = &mut socket
                            && let Some(data) = command
                            && ws.send(Message::text(data)).is_err()
                        {
                            close = true;
                            break;
                        }
                    }
                }
                if disconnected || volumes.lock().ok()?.closed {
                    return Some(());
                }
            }
            1 => {
                opened.flags(&listener)?;
                if let Ok((stream, peer)) = listener.accept()
                    && peer.ip().is_loopback()
                    && socket.is_none()
                {
                    unsafe {
                        WSAResetEvent(readable.0);
                    }
                    if let Some(mut ws) = accept(stream, address, &readable) {
                        state.lock().ok()?.link = Link::Connected;
                        notify();
                        close = !receive(&mut ws, state, notify);
                        socket = Some(ws);
                    }
                }
            }
            2 => {
                let ws = socket.as_mut()?;
                let flags = readable.flags(ws.get_ref()).unwrap_or(FD_CLOSE);
                close = flags & FD_CLOSE != 0 || !receive(ws, state, notify);
            }
            _ => return None,
        }
        if close {
            socket = None;
            volumes.lock().ok()?.clear();
            *state.lock().ok()? = State {
                link: Link::Listening,
                ..Default::default()
            };
            notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use barlets::{
        model::Filter,
        music::{MAX_SESSIONS, Player, Source},
    };
    use std::sync::mpsc;
    use tungstenite::{client, client::IntoClientRequest};
    fn player(id: u32, name: &str) -> String {
        format!(
            "0 {id} {id}|{name}|Session|Artist|Album||0|1|95|60|0|1|0|1|3|1|1|1|1|0|0|0|0|4|8|9|"
        )
    }
    #[test]
    fn a_newer_success_supersedes_an_unread_failure() {
        let mut state = State {
            pending: Some((11, 99)),
            ..Default::default()
        };
        assert!(state.message("3 11 2", 0));
        state.pending = Some((12, 99));
        assert!(!state.message("3 12 1", 1));
        assert!(!state.message("3 11 2", 2));
        assert!(state.failed.is_none());
    }
    #[test]
    fn a_displaced_tab_cannot_report_a_late_failure() {
        let mut state = State::default();
        let mut policy = Policy::from(Filter::All);
        policy.multiple = true;
        policy.browser = true;
        assert!(state.message(&player(1, "Spotify"), 0));
        let spotify = state.snapshot(policy).songs[0].0.revision;
        state.pending = Some((11, spotify));
        assert!(state.message(&player(2, "Apple Music"), 1));
        assert!(state.message("3 11 2", 2));
        assert!(state.message(&player(3, "Spotify"), 3));
        assert!(state.snapshot(policy).failed.is_none());
    }
    #[test]
    fn late_failure_cannot_follow_a_song_change_or_a_filter_switch() {
        let mut state = State::default();
        let mut policy = Policy::from(Filter::All);
        policy.browser = true;
        let row = "0 1 1|Spotify|A|Artist|Album||0|1|95|60|0|1|0|1|3|1|1|1|1|0|0|0|0|4|8|9|";
        assert!(state.message(row, 0));
        let first = state.snapshot(policy).songs[0].0.revision;
        state.pending = Some((5, first));
        assert!(state.message(&row.replace("|A|", "|B|"), 1));
        assert!(state.message("3 5 2", 2));
        let next = state.snapshot(policy);
        assert!(next.failed.is_none());
        let second = next.songs[0].0.revision;
        assert_ne!(first, second);
        state.pending = Some((6, second));
        assert!(state.message("3 6 2", 3));
        assert!(state.snapshot(Filter::Spotify.into()).failed.is_none());
        assert!(state.snapshot(policy).failed.is_none());
    }
    #[test]
    fn loopback_only_and_the_selected_song_owns_every_control() {
        let (tx, rx) = mpsc::channel();
        let server = Bridge::create(
            0,
            Arc::new(move || {
                let _ = tx.send(());
            }),
        )
        .unwrap();
        let addr = server.address;
        assert_eq!(addr.ip(), std::net::Ipv4Addr::LOCALHOST);
        let connect = |origin: &'static str| {
            let socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut req = format!("ws://{addr}/").into_client_request().unwrap();
            req.headers_mut().insert("Origin", origin.parse().unwrap());
            client(req, socket)
        };
        assert!(connect("https://music.youtube.com").is_err());
        assert!(connect("chrome-extension://other").is_err());
        let (mut client, _) = connect(ORIGIN).unwrap();
        assert!(
            client
                .read()
                .unwrap()
                .to_text()
                .unwrap()
                .ends_with(";WNPLIB_REVISION 3")
        );
        let mut policy = Policy::from(Filter::All);
        policy.browser = true;
        let receive = |filter, ready: fn(&Snapshot) -> bool| {
            let limit = std::time::Instant::now() + Duration::from_secs(3);
            loop {
                let view = server.view(filter);
                if ready(&view) {
                    return view;
                }
                rx.recv_timeout(limit.saturating_duration_since(std::time::Instant::now()))
                    .unwrap();
            }
        };
        let row = |id, name| Message::text(player(id, name));
        assert!(
            receive(policy, |v| v.link == Link::Connected)
                .sources
                .is_empty()
        );
        client.send(row(1, "YouTube")).unwrap();
        client.send(row(22, "YouTube Music")).unwrap();
        let seen = receive(policy, |v| !v.songs.is_empty());
        assert!(seen.sources.has(Source::site(Player::Youtube)));
        assert_eq!(seen.sources.count(), 1);
        let rev = seen.songs[0].0.revision;
        assert!(server.control(policy, rev, Transport::Toggle));
        let next = client.read().unwrap();
        let command = next.to_text().unwrap();
        assert!(
            command.starts_with("22 ") && command.ends_with(" 0 1"),
            "{command}"
        );
        let event = command.split_whitespace().nth(1).unwrap();
        // A second site takes the lead before the first command finishes.
        // Feedback and the retry must still belong to the original tab.
        let mut multiple = policy;
        multiple.multiple = true;
        client.send(row(23, "Apple Music")).unwrap();
        let both = receive(multiple, |v| v.sources.count() == 2);
        assert_eq!(both.songs.len(), 2);
        assert_eq!(both.songs[0].0.name, "Apple Music");
        assert_eq!(both.songs[1].0.revision, rev);
        assert_ne!(both.songs[0].0.session_id, both.songs[1].0.session_id);
        assert_eq!(server.view(policy).songs, both.songs[..1]);
        client.send(Message::text("3 999999 2")).unwrap();
        client.send(Message::text(format!("3 {event} 2"))).unwrap();
        let failure = receive(multiple, |v| v.failed.is_some());
        assert_eq!(failure.failed, Some(rev));
        assert!(server.view(multiple).failed.is_none());
        assert!(server.control(multiple, rev, Transport::Next));
        let next = client.read().unwrap();
        let command = next.to_text().unwrap();
        assert!(
            command.starts_with("22 ") && command.ends_with(" 2"),
            "{command}"
        );
        let token = command.split_whitespace().nth(1).unwrap();
        client.send(Message::text(format!("3 {token} 1"))).unwrap();
        client.send(Message::text(format!("3 {token} 2"))).unwrap();
        client.send(Message::text("2 23")).unwrap();
        let remaining = receive(multiple, |v| {
            assert!(v.failed.is_none());
            v.sources.count() == 1
        });
        assert_eq!(remaining.songs, seen.songs);
        let change = |idx, value| {
            let mut fields = [""; 26];
            fields[idx] = value;
            Message::text(format!("1 22 {}|", fields.join("|")))
        };
        client.send(change(9, "68")).unwrap();
        client.send(change(19, "1")).unwrap();
        let music = receive(policy, |v| v.songs[0].0.site_volume == Some(68));
        assert!(server.control(policy, music.songs[0].0.revision, Transport::Volume(64)));
        let vol = client.read().unwrap();
        let fields = vol
            .to_text()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>();
        assert_eq!((fields[0], fields[2], fields[3]), ("22", "4", "64"));
        client.send(change(9, "64")).unwrap();
        let updated = receive(policy, |v| v.songs[0].0.site_volume == Some(64));
        assert_eq!(updated.songs[0].0.session_id, music.songs[0].0.session_id);
        client.close(None).unwrap();
        drop(client);
        let disconnected = receive(multiple, |v| v.link == Link::Listening);
        assert!(disconnected.sources.is_empty() && disconnected.songs.is_empty());
        let before = std::time::Instant::now();
        drop(server);
        assert!(before.elapsed() < Duration::from_secs(1));
        assert!(TcpListener::bind(addr).is_ok());
    }
    #[derive(Default)]
    struct Gate(Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>);
    impl Gate {
        fn arm(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
            let (entered_tx, entered_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            *self.0.lock().unwrap() = Some((entered_tx, release_rx));
            (entered_rx, release_tx)
        }
        fn hit(&self) {
            let slot = self.0.lock().unwrap().take();
            if let Some((entered, release)) = slot {
                let _ = entered.send(());
                let _ = release.recv_timeout(Duration::from_secs(3));
            }
        }
    }
    #[test]
    fn wheel_bursts_coalesce_per_tab_within_bounded_storage() {
        let mut policy = Policy::from(Filter::All);
        policy.browser = true;
        policy.multiple = true;
        let mut volumes = Volumes::new();
        for step in (10..=72).rev().step_by(2) {
            assert!(volumes.push(policy, 100, step));
        }
        assert_eq!(volumes.len, 1);
        let (batch, len) = volumes.take();
        assert_eq!(len, 1);
        assert_eq!(
            batch[0],
            Some(VolumeJob {
                policy,
                revision: 100,
                level: 10,
            })
        );
        for round in 0..20u8 {
            for tab in 0..MAX_SESSIONS {
                let rev = 200 + tab as u64;
                let level = (tab as u8) * 10 + round;
                assert!(volumes.push(policy, rev, level));
            }
        }
        assert_eq!(volumes.len, MAX_SESSIONS);
        for stale in 0..12u64 {
            assert!(volumes.push(policy, 900 + stale, 50));
        }
        assert_eq!(volumes.len, MAX_VOLUMES);
        for tab in 0..MAX_SESSIONS {
            let rev = 200 + tab as u64;
            assert!(volumes.push(policy, rev, 15 + tab as u8));
        }
        assert_eq!(volumes.len, MAX_VOLUMES);
        let (batch, len) = volumes.take();
        let active: Vec<_> = batch
            .into_iter()
            .take(len)
            .flatten()
            .filter(|job| (200..200 + MAX_SESSIONS as u64).contains(&job.revision))
            .map(|job| (job.revision, job.level))
            .collect();
        let expected: Vec<_> = (0..MAX_SESSIONS)
            .map(|tab| (200 + tab as u64, 15 + tab as u8))
            .collect();
        assert_eq!(active, expected);
        assert_eq!(next_sequence(u32::MAX, Some((0, 200))), 1);
        assert_eq!(next_sequence(10, Some((11, 200))), 12);
        volumes.close();
        assert!(!volumes.push(policy, 200, 30));
    }
    #[test]
    fn wheel_bursts_deliver_final_tab_volumes_without_evicting_transport_or_masking_failures() {
        let (tx, rx) = mpsc::channel();
        let gate = Arc::new(Gate::default());
        let pause = gate.clone();
        let server = Bridge::create(
            0,
            Arc::new(move || {
                let _ = tx.send(());
                pause.hit();
            }),
        )
        .unwrap();
        let addr = server.address;
        let socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut req = format!("ws://{addr}/").into_client_request().unwrap();
        req.headers_mut().insert("Origin", ORIGIN.parse().unwrap());
        let (mut client, _) = client(req, socket).unwrap();
        assert!(
            client
                .read()
                .unwrap()
                .to_text()
                .unwrap()
                .ends_with(";WNPLIB_REVISION 3")
        );
        let mut multiple = Policy::from(Filter::All);
        multiple.browser = true;
        multiple.multiple = true;
        let receive = |ready: &dyn Fn(&Snapshot) -> bool| {
            let limit = std::time::Instant::now() + Duration::from_secs(3);
            loop {
                let view = server.view(multiple);
                if ready(&view) {
                    return view;
                }
                rx.recv_timeout(limit.saturating_duration_since(std::time::Instant::now()))
                    .unwrap();
            }
        };
        let change = |id: u32, idx: usize, value: &str| {
            let mut fields = [""; 26];
            fields[idx] = value;
            Message::text(format!("1 {id} {}|", fields.join("|")))
        };
        client.send(Message::text(player(1, "Spotify"))).unwrap();
        client.send(change(1, 19, "1")).unwrap();
        client
            .send(Message::text(player(2, "Apple Music")))
            .unwrap();
        client.send(change(2, 19, "1")).unwrap();
        let ready = receive(&|v| {
            v.songs.len() == 2 && v.songs.iter().all(|(t, _)| t.site_volume == Some(60))
        });
        let spotify = ready
            .songs
            .iter()
            .find(|(t, _)| t.name == "Spotify")
            .unwrap()
            .0
            .revision;
        let apple = ready
            .songs
            .iter()
            .find(|(t, _)| t.name == "Apple Music")
            .unwrap()
            .0
            .revision;
        let read_command = |ws: &mut WebSocket<TcpStream>| {
            let frame = ws.read().unwrap();
            frame
                .to_text()
                .unwrap()
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert!(server.control(multiple, apple, Transport::Volume(60)));
        let sync = read_command(&mut client);
        assert_eq!(
            (sync[0].as_str(), sync[2].as_str(), sync[3].as_str()),
            ("2", "4", "60")
        );
        let (entered, release) = gate.arm();
        client.send(change(1, 9, "58")).unwrap();
        entered.recv_timeout(Duration::from_secs(3)).unwrap();
        for step in (52..=90).rev().step_by(2) {
            assert!(server.control(multiple, spotify, Transport::Volume(step)));
        }
        assert!(server.control(multiple, spotify, Transport::Toggle));
        for step in (54..=92).rev().step_by(2) {
            assert!(server.control(multiple, apple, Transport::Volume(step)));
        }
        assert!(server.control(multiple, apple, Transport::Next));
        for step in (40..=50).rev().step_by(2) {
            assert!(server.control(multiple, spotify, Transport::Volume(step)));
        }
        release.send(()).unwrap();
        let toggle = read_command(&mut client);
        assert_eq!(
            (toggle[0].as_str(), toggle[2].as_str(), toggle[3].as_str()),
            ("1", "0", "1")
        );
        let next = read_command(&mut client);
        assert_eq!((next[0].as_str(), next[2].as_str()), ("2", "2"));
        let next_event = next[1].clone();
        let first_vol = read_command(&mut client);
        assert_eq!(
            (
                first_vol[0].as_str(),
                first_vol[2].as_str(),
                first_vol[3].as_str()
            ),
            ("2", "4", "54")
        );
        let second_vol = read_command(&mut client);
        assert_eq!(
            (
                second_vol[0].as_str(),
                second_vol[2].as_str(),
                second_vol[3].as_str()
            ),
            ("1", "4", "40")
        );
        // A sentinel volume frame proves no intermediate steps remained queued.
        // Rejected or failed volume steps must never clobber pending/failed state.
        assert!(server.control(multiple, spotify ^ 0xffff, Transport::Volume(30)));
        assert!(server.control(multiple, apple, Transport::Volume(76)));
        let sentinel = read_command(&mut client);
        assert_eq!(
            (
                sentinel[0].as_str(),
                sentinel[2].as_str(),
                sentinel[3].as_str()
            ),
            ("2", "4", "76")
        );
        let vol_event = &sentinel[1];
        assert!(server.view(multiple).failed.is_none());
        client
            .send(Message::text(format!("3 {vol_event} 2")))
            .unwrap();
        client.send(change(1, 9, "40")).unwrap();
        let after_vol_fail = receive(&|v| {
            v.songs
                .iter()
                .any(|(t, _)| t.name == "Spotify" && t.site_volume == Some(40))
        });
        assert!(after_vol_fail.failed.is_none());
        assert!(server.control(multiple, apple, Transport::Volume(74)));
        let sync = read_command(&mut client);
        assert_eq!(
            (sync[0].as_str(), sync[2].as_str(), sync[3].as_str()),
            ("2", "4", "74")
        );
        let (entered, release) = gate.arm();
        client
            .send(Message::text(format!("3 {next_event} 2")))
            .unwrap();
        entered.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(server.control(multiple, apple, Transport::Volume(68)));
        assert!(server.control(multiple, spotify ^ 0xffff, Transport::Volume(12)));
        release.send(()).unwrap();
        let post_fail = read_command(&mut client);
        assert_eq!(
            (
                post_fail[0].as_str(),
                post_fail[2].as_str(),
                post_fail[3].as_str()
            ),
            ("2", "4", "68")
        );
        assert_eq!(server.view(multiple).failed, Some(apple));
        assert!(server.view(multiple).failed.is_none());
    }
}
