//! Only scalar peak levels from Core Audio, on request from the visible strip.
//! No audio buffers, timestamps, history or PCM stream.
use barlets::{
    mixer::{App, PlayerVolume},
    music::MAX_SESSIONS,
    view::Ui,
};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
    mpsc::{self, SyncSender},
};
use std::time::{Duration, Instant};
type Targets = [Option<App>; MAX_SESSIONS];
type Levels = [Option<u8>; MAX_SESSIONS];
const UNKNOWN: u8 = 255;

// The array follows prepared layers, so a paused neighbor never consumes a peak.
fn mapping(ui: &Ui) -> (Targets, Levels) {
    let mut apps = [None; MAX_SESSIONS];
    let mut defaults = [None; MAX_SESSIONS];
    for (i, t) in ui
        .player_tracks()
        .filter(|t| t.playing)
        .take(MAX_SESSIONS)
        .enumerate()
    {
        apps[i] = t.audio_app;
        if t.site_volume == Some(0) {
            defaults[i] = Some(0);
        }
    }
    (apps, defaults)
}

fn normalize(peak: f32) -> u8 {
    // Gentle compression keeps quieter tracks visible. A sub-audible floor
    // also lets the artwork settle fully during gaps in a track.
    ((peak - 0.001).clamp(0., 1.).sqrt() * 100.).round() as u8
}

fn envelope(previous: Option<u8>, next: u8) -> Option<u8> {
    if next == UNKNOWN {
        return None;
    }
    let tail = previous.unwrap_or(0);
    Some(next.max((u16::from(tail) * 3 / 4) as u8))
}

type Shared = Arc<[AtomicU8; MAX_SESSIONS]>;
struct Reader {
    app: App,
    meter: PlayerVolume,
    slot: usize,
    retry: Instant,
}

fn sample(targets: Targets, values: Shared, rx: mpsc::Receiver<()>) {
    let now = Instant::now();
    let mut apps: Vec<_> = targets
        .into_iter()
        .enumerate()
        .filter_map(|(slot, app)| {
            Some(Reader {
                app: app?,
                slot,
                meter: PlayerVolume::default(),
                retry: now,
            })
        })
        .collect();
    while rx.recv().is_ok() {
        let now = Instant::now();
        for reader in &mut apps {
            if reader.retry > now {
                continue;
            }
            let value = reader
                .meter
                .peak(reader.app)
                .map(normalize)
                .unwrap_or_else(|| {
                    // No session or several active matches. Don't enumerate
                    // processes again on the next animation frame.
                    reader.retry = now + Duration::from_secs(3);
                    UNKNOWN
                });
            values[reader.slot].store(value, Ordering::Relaxed);
        }
    }
}

struct Feed {
    targets: Targets,
    values: Shared,
    request: SyncSender<()>,
}
impl Feed {
    fn open(targets: Targets) -> Option<Self> {
        let values = Arc::new(std::array::from_fn(|_| AtomicU8::new(UNKNOWN)));
        let copy = values.clone();
        let (request, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("music-level".into())
            .spawn(move || sample(targets, copy, rx))
            .ok()?;
        let _ = request.try_send(());
        Some(Self {
            targets,
            values,
            request,
        })
    }
}

#[derive(Default)]
pub(crate) struct Peaks(Option<Feed>);
impl Peaks {
    pub(crate) fn sync(&mut self, ui: &mut Ui, visible: bool, real: bool) {
        let (targets, defaults) = mapping(ui);
        if !visible || !real || targets.iter().all(Option::is_none) {
            self.0 = None;
            ui.player_peaks = defaults;
            return;
        }
        if self.0.as_ref().is_none_or(|f| f.targets != targets) {
            self.0 = Feed::open(targets);
            ui.player_peaks = defaults;
        } else {
            for (i, app) in targets.into_iter().enumerate() {
                if app.is_none() {
                    ui.player_peaks[i] = defaults[i];
                }
            }
        }
    }

    pub(crate) fn frame(&self, ui: &mut Ui) {
        let Some(feed) = &self.0 else {
            return;
        };
        // Piggyback on exposed animation frames, with at most one request
        // outstanding. A stalled UI, fullscreen app or pause stops sampling.
        if ui.frame % 2 == 0 {
            let _ = feed.request.try_send(());
        }
        for (i, app) in feed.targets.iter().enumerate() {
            if app.is_some() {
                ui.player_peaks[i] =
                    envelope(ui.player_peaks[i], feed.values[i].load(Ordering::Relaxed));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paused_cells_do_not_consume_a_level_and_sites_do_not_borrow_a_browser() {
        let mut ui = Ui::demo(1000);
        barlets::view::sample::players(&mut ui, 3);
        ui.players[0].0.playing = false;
        ui.players[1].0.audio_app = None;
        ui.players[1].0.site_volume = Some(0);
        let (targets, levels) = mapping(&ui);
        assert_eq!(targets[0], None);
        assert_eq!(levels[0], Some(0));
        assert_eq!(targets[1], Some(App::Browser("Brave")));
        assert!(targets[2..].iter().all(Option::is_none));
        ui.players[2].0.playing = false;
        assert!(mapping(&ui).0.iter().all(Option::is_none));
    }
    #[test]
    fn transients_rise_immediately_and_decay_to_complete_silence() {
        assert_eq!(envelope(Some(90), UNKNOWN), None);
        assert_eq!(envelope(None, 0), Some(0));
        assert_eq!(envelope(Some(0), 100), Some(100));
        assert_eq!(normalize(0.), 0);
        assert_eq!(normalize(1.), 100);
        assert!(normalize(0.1) > 20);
        let mut level = Some(100);
        for _ in 0..15 {
            let next = envelope(level, 0);
            assert!(next <= level);
            level = next;
        }
        assert_eq!(level, Some(0));
    }
}
