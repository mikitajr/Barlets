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

const WARM_LEVEL: u8 = 66;

// Use absolute cell indices. A paused or fading neighbor must not move
// another player's level to the wrong visualizer.
fn mapping(ui: &Ui) -> (Targets, Levels) {
    let mut apps = [None; MAX_SESSIONS];
    let mut defaults = [None; MAX_SESSIONS];
    for (i, t) in ui.player_tracks().take(MAX_SESSIONS).enumerate() {
        if t.audio_app.is_some() && ui.player_opacity(i, t) > 0 {
            defaults[i] = ui.player_peaks[i].or(Some(WARM_LEVEL));
            if t.playing {
                apps[i] = t.audio_app;
            }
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
        let last = previous.unwrap_or(WARM_LEVEL);
        return Some(WARM_LEVEL.clamp(last.saturating_sub(9), last.saturating_add(9)));
    }
    let tail = previous.unwrap_or(WARM_LEVEL);
    Some(next.max((u16::from(tail) * 3 / 4) as u8))
}

type Shared = Arc<[AtomicU8; MAX_SESSIONS]>;
struct Reader {
    app: App,
    meter: PlayerVolume,
    slot: usize,
    retry: Instant,
    misses: u8,
    warming: bool,
}

fn sample(targets: Targets, values: Shared, rx: mpsc::Receiver<()>) {
    let now = Instant::now();
    let settle = now + Duration::from_millis(180);
    let mut apps: Vec<_> = targets
        .into_iter()
        .enumerate()
        .filter_map(|(slot, app)| {
            Some(Reader {
                app: app?,
                slot,
                meter: PlayerVolume::default(),
                retry: now,
                misses: 0,
                warming: true,
            })
        })
        .collect();
    while rx.recv().is_ok() {
        let now = Instant::now();
        for reader in &mut apps {
            if reader.retry > now {
                continue;
            }
            let value = match reader.meter.peak(reader.app).map(normalize) {
                // A just-created audio session can publish zero before its
                // first sample. Never blink off in the middle of an attack.
                Some(0) if reader.warming && now < settle => UNKNOWN,
                Some(level) => {
                    reader.warming = false;
                    reader.misses = 0;
                    level
                }
                None => {
                    let ms = match reader.misses {
                        0 => 160,
                        1 => 480,
                        _ => 3000,
                    };
                    reader.misses = reader.misses.saturating_add(1);
                    reader.retry = now + Duration::from_millis(ms);
                    UNKNOWN
                }
            };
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
        if !visible || !real {
            self.0 = None;
            ui.player_peaks.fill(None);
            return;
        }
        let (targets, defaults) = mapping(ui);
        ui.player_peaks = defaults;
        if targets.iter().all(Option::is_none) {
            self.0 = None;
        } else if self.0.as_ref().is_none_or(|f| f.targets != targets) {
            self.0 = Feed::open(targets);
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
    fn paused_cells_do_not_consume_a_level_and_unbound_tracks_stay_neutral() {
        let mut ui = Ui::demo(1000);
        barlets::view::sample::players(&mut ui, 3);
        ui.players[0].0.playing = false;
        ui.players[1].0.audio_app = None;
        let (targets, levels) = mapping(&ui);
        assert_eq!(targets[0], None);
        assert_eq!(levels[0], None);
        assert_eq!(targets[1], None);
        assert_eq!(targets[2], Some(App::Browser("Brave")));
        assert_eq!(levels[2], Some(WARM_LEVEL));
        assert!(targets[3..].iter().all(Option::is_none));
        ui.players[2].0.playing = false;
        assert!(mapping(&ui).0.iter().all(Option::is_none));
    }
    #[test]
    fn transients_rise_immediately_and_decay_to_complete_silence() {
        assert_eq!(envelope(Some(90), UNKNOWN), Some(81));
        assert_eq!(envelope(None, UNKNOWN), Some(WARM_LEVEL));
        assert_eq!(envelope(None, 0), Some(49));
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
