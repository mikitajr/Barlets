//! Visual playback follows the button immediately. Session state and the
//! playback clock remain authoritative for commands, position and metering.
use super::{Track, Transport, Ui};
use crate::music::MAX_SESSIONS;
use std::time::{Duration, Instant};

const FADE: Duration = Duration::from_millis(168);
// Enter on the visible part of the ease curve even before the first timer tick.
const ATTACK: Duration = Duration::from_millis(42);

#[derive(Clone, Copy)]
struct Fade {
    session: u64,
    playing: bool,
    position: Duration,
    updated: Instant,
}

impl Fade {
    fn moving(&self) -> bool {
        self.position != if self.playing { FADE } else { Duration::ZERO }
    }

    fn set(&mut self, playing: bool, now: Instant) {
        if self.playing == playing {
            return;
        }
        // Reverse from the last presented mix, including on a second click
        // during a pending OS command. A confirmation never restarts the fade.
        if playing && self.position.is_zero() {
            self.position = ATTACK;
        }
        self.playing = playing;
        self.updated = now;
    }

    fn advance(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.updated);
        self.updated = now;
        self.position = if self.playing {
            (self.position + elapsed).min(FADE)
        } else {
            self.position.saturating_sub(elapsed)
        };
    }

    fn opacity(&self) -> u8 {
        if !self.moving() {
            return if self.playing { 255 } else { 0 };
        }
        let x = self.position.as_secs_f32() / FADE.as_secs_f32();
        (255. * x * x * (3. - 2. * x)).round().clamp(1., 254.) as u8
    }
}

#[derive(Default)]
pub struct PlayerMotion {
    fades: [Option<Fade>; MAX_SESSIONS],
    pub(super) content: super::track_fade::TrackFades,
    pub(super) seek_previews: Vec<(u64, u64, crate::media::Timeline)>,
}

impl Ui {
    pub fn visual_playing(&self, t: &Track) -> bool {
        self.transport_feedback
            .iter()
            .find(|f| f.command == Transport::Toggle && f.revision == t.revision)
            .map_or(t.playing, |f| f.playing)
    }

    /// Keep a mix attached to its own session through a skip, an artwork
    /// update or a reorder of the player group. No per-frame allocations.
    pub fn sync_player_effects(&mut self, now: Instant) -> bool {
        let mut content = std::mem::take(&mut self.player_motion.content);
        content.sync(
            self.player_tracks(),
            now,
            self.cfg.media && self.cfg.motion && !self.reduced && !self.cfg.private_view(),
        );
        self.player_motion.content = content;
        let mut next = [None; MAX_SESSIONS];
        let mut levels = [None; MAX_SESSIONS];
        for (i, (slot, track)) in next.iter_mut().zip(self.player_tracks()).enumerate() {
            let previous = self
                .player_motion
                .fades
                .iter()
                .position(|f| f.is_some_and(|f| f.session == track.session_id));
            let mut fade = previous
                .and_then(|k| self.player_motion.fades[k])
                .unwrap_or(Fade {
                    session: track.session_id,
                    playing: false,
                    position: Duration::ZERO,
                    updated: now,
                });
            if let Some(k) = previous
                && !fade.position.is_zero()
            {
                levels[i] = self.player_peaks[k];
            }
            fade.set(self.visual_playing(track), now);
            *slot = Some(fade);
        }
        self.player_peaks = levels;
        self.player_motion.fades = next;
        self.player_motion
            .fades
            .iter()
            .flatten()
            .any(|f| !f.position.is_zero())
    }

    pub fn player_fading(&self) -> bool {
        self.player_motion.fades.iter().flatten().any(Fade::moving)
    }

    /// Return true when a paused layer can release its cached foreground.
    pub fn advance_player_effects(&mut self, now: Instant) -> bool {
        let mut retired = false;
        for fade in self
            .player_motion
            .fades
            .iter_mut()
            .flatten()
            .filter(|f| f.moving())
        {
            fade.advance(now);
            retired |= fade.position.is_zero();
        }
        retired
    }

    pub fn player_opacity(&self, index: usize, t: &Track) -> u8 {
        if let Some(f) = self.player_motion.fades.get(index).copied().flatten()
            && f.session == t.session_id
        {
            return f.opacity();
        }
        if self.visual_playing(t) { 255 } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::TransportFeedback;

    #[test]
    fn fast_reversals_and_acknowledgements_keep_the_same_level() {
        let mut ui = Ui::demo(1000);
        ui.track.playing = false;
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let alpha = |u: &Ui| u.player_opacity(0, &u.track);
        assert!(!ui.sync_player_effects(start));
        assert_eq!(alpha(&ui), 0);
        ui.transport_feedback.push(TransportFeedback {
            revision: ui.track.revision,
            sent_revision: ui.track.revision,
            command: Transport::Toggle,
            issued: start,
            playing: true,
        });
        assert!(ui.sync_player_effects(start));
        let onset = alpha(&ui);
        assert!(onset > 25 && onset < 70);
        ui.advance_player_effects(at(52));
        let middle = alpha(&ui);
        assert!(middle > onset && middle < 255);
        ui.transport_feedback[0].playing = false;
        ui.sync_player_effects(at(53));
        assert_eq!(alpha(&ui), middle);
        ui.advance_player_effects(at(80));
        let falling = alpha(&ui);
        assert!(falling < middle);
        ui.transport_feedback[0].playing = true;
        ui.sync_player_effects(at(80));
        assert_eq!(alpha(&ui), falling);
        ui.transport_feedback.clear();
        ui.track.playing = true;
        ui.track.revision += 1;
        ui.sync_player_effects(at(108));
        assert_eq!(alpha(&ui), falling);
        ui.advance_player_effects(at(200));
        assert_eq!(alpha(&ui), 255);
        assert!(!ui.player_fading());
        ui.track.playing = false;
        assert!(ui.sync_player_effects(at(300)));
        assert!(!ui.advance_player_effects(at(351)));
        assert!(alpha(&ui) < 255 && alpha(&ui) > 0);
        assert!(ui.advance_player_effects(at(500)));
        assert!(!ui.sync_player_effects(at(500)));
        assert!(!ui.player_fading());
        assert_eq!(alpha(&ui), 0);
    }

    #[test]
    fn a_fade_belongs_to_a_session_even_when_neighbor_cells_move() {
        let mut ui = Ui::demo(1000);
        crate::view::sample::players(&mut ui, 3);
        let start = Instant::now();
        ui.sync_player_effects(start);
        ui.advance_player_effects(start + FADE);
        ui.players[0].0.playing = false;
        ui.sync_player_effects(start + FADE);
        ui.advance_player_effects(start + FADE + FADE / 2);
        ui.player_peaks[0] = Some(12);
        ui.player_peaks[2] = Some(92);
        ui.players.swap(0, 2);
        ui.sync_player_effects(start + FADE * 2);
        assert_eq!(ui.player_peaks[0], Some(92));
        assert_eq!(ui.player_peaks[2], Some(12));
        assert_eq!(ui.player_opacity(0, &ui.players[0].0), 255);
        assert!((125..=130).contains(&ui.player_opacity(2, &ui.players[2].0)));
        assert!(ui.advance_player_effects(start + FADE * 4));
        assert_eq!(ui.player_opacity(2, &ui.players[2].0), 0);
        assert!(!ui.player_fading());
    }
}
