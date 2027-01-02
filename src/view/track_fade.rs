//! Only a real item change blends content. Transport revisions, late covers and
//! group reordering keep the current mix; snapshots retire after a short burst.
use super::{Paint, Track, Ui};
use crate::canvas::R;
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(180);

fn same_item(a: &Track, b: &Track) -> bool {
    a.session_id == b.session_id
        && a.item_id == b.item_id
        && a.source == b.source
        && a.name == b.name
        && a.title == b.title
        && a.artist == b.artist
}

struct Snapshot {
    current: Track,
    previous: Option<Track>,
    started: Instant,
    mix: f32,
}

#[derive(Default)]
pub(super) struct TrackFades(Vec<Snapshot>);

impl TrackFades {
    pub(super) fn sync<'a>(
        &mut self,
        tracks: impl Iterator<Item = &'a Track>,
        now: Instant,
        enabled: bool,
    ) {
        if !enabled {
            self.0.clear();
            return;
        }
        let mut iter = tracks.fuse();
        let tracks: [_; crate::music::MAX_SESSIONS] = std::array::from_fn(|_| iter.next());
        self.0.retain(|s| {
            tracks
                .iter()
                .flatten()
                .any(|t| t.session_id == s.current.session_id)
        });
        for track in tracks.into_iter().flatten() {
            if let Some(s) = self
                .0
                .iter_mut()
                .find(|s| s.current.session_id == track.session_id)
            {
                if !same_item(&s.current, track) {
                    // A second skip within a fade switches its outgoing layer
                    // to the latest item. Never resurrect an older title.
                    s.previous = Some(std::mem::replace(&mut s.current, track.clone()));
                    s.started = now;
                    s.mix = 0.;
                } else {
                    // A late thumbnail belongs to the same song. No reason to
                    // copy both strings on each transport or seek response.
                    s.current.cover.clone_from(&track.cover);
                    s.current.playing = track.playing;
                }
                if now.saturating_duration_since(s.started) >= DURATION {
                    s.previous = None;
                    s.mix = 1.;
                }
            } else {
                self.0.push(Snapshot {
                    current: track.clone(),
                    previous: None,
                    started: now,
                    mix: 1.,
                });
            }
        }
    }

    fn advance(&mut self, now: Instant) {
        for s in &mut self.0 {
            if s.previous.is_none() {
                continue;
            }
            let x = now.saturating_duration_since(s.started).as_secs_f32() / DURATION.as_secs_f32();
            s.mix = x.clamp(0., 1.);
            s.mix = s.mix * s.mix * (3. - 2. * s.mix);
            if x >= 1. {
                s.previous = None;
            }
        }
    }

    fn previous(&self, track: &Track) -> Option<(&Track, f32)> {
        let s = self.0.iter().find(|s| same_item(&s.current, track))?;
        Some((s.previous.as_ref()?, s.mix))
    }
}

impl Ui {
    pub fn track_fading(&self) -> bool {
        self.cfg.media
            && self.cfg.motion
            && !self.reduced
            && !self.cfg.private_view()
            && self
                .player_motion
                .content
                .0
                .iter()
                .any(|s| s.previous.is_some())
    }

    pub fn advance_track_fades(&mut self, now: Instant) {
        self.player_motion.content.advance(now);
    }

    pub fn finish_track_fades(&mut self) {
        for s in &mut self.player_motion.content.0 {
            s.previous = None;
            s.mix = 1.;
        }
    }

    /// Blend only the small art/text rectangles over their exact background.
    /// Controls, hit targets, timeline and volume feedback never enter a layer.
    /// Buffers exist only during an active 180ms transition.
    pub(super) fn paint_track_content(
        &self,
        p: &mut Paint,
        track: &Track,
        [art, labels]: [R; 2],
        light: bool,
        draw_text: impl FnOnce(&mut Paint, &Track),
    ) {
        let previous = self
            .track_fading()
            .then(|| self.player_motion.content.previous(track))
            .flatten();
        let Some((old, mix)) = previous else {
            self.player_symbol(track, p, art, light, self.cfg.icons.widgets.player);
            draw_text(p, track);
            return;
        };
        if mix <= 0. {
            self.player_symbol(old, p, art, light, self.cfg.icons.widgets.player);
            draw_text(p, old);
            return;
        }
        let mut outgoing = p.s.save_region(art);
        self.player_symbol(old, p, art, light, self.cfg.icons.widgets.player);
        p.s.exchange_region(art, &mut outgoing);
        self.player_symbol(track, p, art, light, self.cfg.icons.widgets.player);
        p.s.mix_region(art, &outgoing, mix);
        if labels.2 <= 0 {
            return;
        }
        // Never stack two strings on top of each other. Fade through the
        // real taskbar background and shape only one set of glyphs per frame.
        if old.title == track.title && old.artist == track.artist && old.name == track.name {
            draw_text(p, track);
        } else {
            let opacity = (2. * mix - 1.).abs();
            if opacity > 0. {
                let background = p.s.save_region(labels);
                draw_text(p, if mix < 0.5 { old } else { track });
                p.s.mix_region(labels, &background, opacity);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        canvas::Surface,
        layout::Widget,
        view::{Action, Page},
    };

    #[test]
    fn content_blends_in_both_themes_without_changing_transport_pixels_or_hits() {
        for light in [false, true] {
            for dpi in [96, 144, 192] {
                for controls_left in [true, false] {
                    for page in [Some(Page::Media), Some(Page::Strip(Widget::Player))] {
                        let mut ui = Ui::demo(1000);
                        ui.cfg.light = light;
                        ui.light_bar = light;
                        ui.cfg.controls_left = controls_left;
                        ui.cfg.media_progress = false;
                        ui.track.playing = false;
                        let start = Instant::now();
                        ui.sync_player_effects(start);
                        let (w, h) = ui.size(page);
                        let mut old = Surface::new(w, h, dpi).unwrap();
                        ui.draw(&mut old, page, 1000, None);
                        ui.track.title = "An entirely different title".into();
                        ui.track.artist = "Another artist".into();
                        ui.track.cover = Some(super::super::sample::cover(1));
                        ui.track.item_id += 1;
                        ui.track.revision += 1;
                        ui.sync_player_effects(start);
                        let mut onset = Surface::new(w, h, dpi).unwrap();
                        let hits = ui.draw(&mut onset, page, 1000, None);
                        ui.advance_track_fades(start + DURATION / 2);
                        let mut middle = Surface::new(w, h, dpi).unwrap();
                        let middle_hits = ui.draw(&mut middle, page, 1000, None);
                        ui.advance_track_fades(start + DURATION);
                        let mut end = Surface::new(w, h, dpi).unwrap();
                        let end_hits = ui.draw(&mut end, page, 1000, None);
                        assert_ne!(onset.pixels(), middle.pixels());
                        assert_ne!(middle.pixels(), end.pixels());
                        // Opaque artwork must not blink out on a layered taskbar.
                        let art = if page == Some(Page::Media) {
                            R(38, 72, 25, 25)
                        } else {
                            let R(x, y, ..) = ui.player_geometry().art;
                            R(x + 8, y + 8, 12, 12)
                        };
                        if page == Some(Page::Media) {
                            // At the handover, two different titles must not be
                            // superimposed. The card background is a solid fill.
                            let r = R(120, 66, 100, 19);
                            let uniform = |v: &[u32]| v.iter().all(|x| *x == v[0]);
                            assert!(!uniform(&onset.save_region(r)));
                            assert!(
                                uniform(&middle.save_region(r)),
                                "double exposure of track labels"
                            );
                            assert!(!uniform(&end.save_region(r)));
                        }
                        let first = onset.save_region(art);
                        let last = end.save_region(art);
                        let half = middle.save_region(art);
                        assert!(!first.is_empty());
                        assert_eq!(first, old.save_region(art));
                        assert!(first.iter().all(|v| v >> 24 > 245));
                        assert!(half.iter().all(|v| v >> 24 > 245));
                        for ((a, b), m) in first.iter().zip(&last).zip(&half) {
                            for (i, c) in m.to_le_bytes().iter().enumerate() {
                                assert_eq!(
                                    u16::from(*c),
                                    (u16::from(a.to_le_bytes()[i]) + u16::from(b.to_le_bytes()[i]))
                                        / 2
                                );
                            }
                        }
                        assert_eq!(hits.0, middle_hits.0);
                        assert_eq!(hits.0, end_hits.0);
                        for (rect, action) in &hits.0 {
                            if matches!(action, Action::Control(_) | Action::PlayerControl(..)) {
                                assert_eq!(onset.save_region(*rect), middle.save_region(*rect));
                                assert_eq!(middle.save_region(*rect), end.save_region(*rect));
                            }
                        }
                        assert!(!ui.track_fading());
                    }
                }
            }
        }
    }

    #[test]
    fn only_a_real_track_change_starts_a_short_session_scoped_fade() {
        let mut ui = Ui::demo(1000);
        let start = Instant::now();
        ui.sync_player_effects(start);
        assert!(!ui.track_fading());
        ui.track.revision += 1;
        ui.track.playing = !ui.track.playing;
        ui.track.cover = None;
        ui.sync_player_effects(start);
        assert!(!ui.track_fading());
        let old = ui.track.title.clone();
        ui.track.title = "A different item".into();
        ui.track.item_id += 1;
        ui.sync_player_effects(start);
        assert!(ui.track_fading());
        assert_eq!(
            ui.player_motion
                .content
                .previous(&ui.track)
                .unwrap()
                .0
                .title,
            old
        );
        ui.advance_track_fades(start + DURATION / 2);
        let mix = ui.player_motion.content.previous(&ui.track).unwrap().1;
        assert!((mix - 0.5).abs() < 0.001);
        ui.track.revision += 1;
        ui.sync_player_effects(start + DURATION / 2);
        assert_eq!(ui.player_motion.content.previous(&ui.track).unwrap().1, mix);
        ui.advance_track_fades(start + DURATION);
        assert!(!ui.track_fading());
        assert!(ui.player_motion.content.previous(&ui.track).is_none());
    }

    #[test]
    fn reduced_motion_new_sessions_and_reordering_never_replay_old_content() {
        let mut ui = Ui::demo(1000);
        super::super::sample::players(&mut ui, 3);
        let start = Instant::now();
        ui.sync_player_effects(start);
        ui.players.swap(0, 2);
        ui.sync_player_effects(start);
        assert!(!ui.track_fading());
        ui.players[0].0.title = "Next".into();
        ui.sync_player_effects(start);
        assert!(ui.track_fading());
        ui.reduced = true;
        ui.sync_player_effects(start);
        ui.reduced = false;
        assert!(!ui.track_fading());
        ui.players[0].0.session_id += 100;
        ui.sync_player_effects(start);
        assert!(!ui.track_fading());
    }
}
