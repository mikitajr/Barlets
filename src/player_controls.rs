//! A button acknowledges the click in the next paint without changing the
//! observed track, its timeline or the session used to validate the command.
use super::*;
use barlets::{
    media::{Timeline, Track, Transport},
    view::TransportFeedback,
};
use std::time::{Duration, Instant};

pub(super) const T_TRANSPORT: usize = 31;
pub(super) const T_TRACK_FADE: usize = 45;
const TOGGLE_WAIT: Duration = Duration::from_millis(1500);
const SKIP_PRESS: Duration = Duration::from_millis(145);

fn deadline(input: &TransportFeedback) -> Instant {
    input.issued
        + if input.command == Transport::Toggle {
            TOGGLE_WAIT
        } else {
            SKIP_PRESS
        }
}

impl Host {
    /// A finite content transition has its own one-shot wake, including while
    /// paused. It never keeps the ambient playback/metering clock running.
    pub(super) fn track_fade_clock(&mut self) {
        unsafe {
            KillTimer(self.control.raw, T_TRACK_FADE);
        }
        let strip = self.exposure.as_ref().is_some_and(|e| {
            self.slots
                .iter()
                .zip(&e.exposed)
                .any(|(row, shown)| *shown && row[Widget::Player as usize].visible())
        });
        let card = self.page == Some(Page::Media) && self.fly.visible();
        if self.system_motion && (strip || card) && self.ui.track_fading() {
            if unsafe { SetTimer(self.control.raw, T_TRACK_FADE, 16, None) } == 0 {
                self.ui.finish_track_fades();
            }
        } else {
            self.ui.finish_track_fades();
        }
    }

    pub(super) fn tick_track_fade(&mut self) {
        let repaint = self.ui.track_fading();
        self.ui.advance_track_fades(Instant::now());
        if repaint {
            self.repaint_widget(Widget::Player);
            if self.page == Some(Page::Media) {
                self.fly.repaint();
            }
        }
        self.track_fade_clock();
    }

    fn paint_transport(&mut self) {
        self.motion();
        self.repaint_widget(Widget::Player);
        if self.page == Some(Page::Media) {
            self.fly.repaint();
        }
    }

    /// One wake-up at the earliest deadline. No tick while idle.
    fn arm_transport(&mut self) {
        let until = self.ui.transport_feedback.iter().map(deadline).min();
        // The control window and its timer belong to this UI thread.
        unsafe {
            KillTimer(self.control.raw, T_TRANSPORT);
            if let Some(at) = until {
                let ms = at.saturating_duration_since(Instant::now()).as_millis() as u32;
                if SetTimer(self.control.raw, T_TRANSPORT, ms.max(10), None) == 0 {
                    self.ui.transport_feedback.clear();
                }
            }
        }
    }

    pub(super) fn clear_transport(&mut self) {
        self.ui.transport_feedback.clear();
        self.arm_transport();
    }

    pub(super) fn issue_transport(&mut self, revision: u64, command: Transport) {
        let Some(playing) = self
            .ui
            .player_tracks()
            .find(|t| t.allows(revision, command))
            .map(|t| t.playing)
        else {
            return;
        };
        if self.mode.demo {
            if command == Transport::Toggle {
                for (track, _) in &mut self.ui.players {
                    if track.revision == revision {
                        track.playing = !playing;
                    }
                }
                if self.ui.track.revision == revision {
                    self.ui.track.playing = !playing;
                }
                self.playback_clock();
                self.paint_transport();
                return;
            }
        } else if self.mode.sample.is_some() {
            return;
        }
        // Repeated clicks while Windows is applying a toggle change only the
        // latest intent. A second command needs the newly confirmed revision.
        if command == Transport::Toggle
            && let Some(previous) = self
                .ui
                .transport_feedback
                .iter_mut()
                .find(|p| p.revision == revision && p.command == command)
        {
            previous.playing = !previous.playing;
            self.paint_transport();
            return;
        }
        let issued = if self.mode.demo {
            Instant::now()
        } else if let Some(t) = self
            .media
            .as_ref()
            .and_then(|m| m.control(revision, command))
        {
            t
        } else {
            return;
        };
        // A skip press must not undo the outstanding play/pause icon.
        self.ui.transport_feedback.retain(|p| {
            p.revision != revision
                || (p.command == Transport::Toggle) != (command == Transport::Toggle)
        });
        self.ui.transport_feedback.push(TransportFeedback {
            revision,
            sent_revision: revision,
            command,
            issued,
            playing: !playing,
        });
        self.arm_transport();
        self.paint_transport();
    }

    pub(super) fn reject_transport(&mut self, revision: u64, issued: Instant) {
        let Some(index) = self
            .ui
            .transport_feedback
            .iter()
            .position(|p| p.sent_revision == revision && p.issued == issued)
        else {
            return;
        };
        let rejected = self.ui.transport_feedback.remove(index);
        self.arm_transport();
        self.paint_transport();
        if self.page == Some(Page::Media) && self.ui.track.revision == rejected.revision {
            self.message(barlets::tr!(app_media_unavailable));
        }
    }

    pub(super) fn expire_transport(&mut self, now: Instant) {
        self.ui.transport_feedback.retain(|p| deadline(p) > now);
        self.arm_transport();
        self.paint_transport();
    }

    /// Playback state changes produce a fresh revision. A stale snapshot
    /// of the old revision must not undo the immediate button update.
    pub(super) fn confirm_transport(&mut self, songs: &[(Track, Option<Timeline>)]) {
        if self.ui.transport_feedback.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.ui.transport_feedback);
        pending.retain_mut(|p| {
            if deadline(p) <= Instant::now() {
                return false;
            }
            if songs.iter().any(|(t, _)| t.revision == p.revision) {
                return true;
            }
            if p.command != Transport::Toggle {
                return false;
            }
            let Some(old) = self.ui.player_tracks().find(|t| t.revision == p.revision) else {
                return false;
            };
            let Some((track, _)) = songs.iter().find(|(t, _)| t.session_id == old.session_id)
            else {
                return false;
            };
            if track.item_id != old.item_id
                || track.name != old.name
                || track.source != old.source
                || track.audio_app != old.audio_app
                || track.title != old.title
                || track.artist != old.artist
            {
                return false;
            }
            // The session may publish seek/previous/next availability before
            // changing playback. Rebind the feedback without sending a command
            // twice or dropping a second click that is waiting for its turn.
            if track.playing == old.playing {
                p.revision = track.revision;
                return true;
            }
            if track.playing == p.playing || !track.toggle {
                return false;
            }
            // Only a second click on this very song can need a follow-up.
            let Some(issued) = self
                .media
                .as_ref()
                .and_then(|m| m.control(track.revision, Transport::Toggle))
            else {
                return false;
            };
            p.revision = track.revision;
            p.sent_revision = track.revision;
            p.issued = issued;
            true
        });
        self.ui.transport_feedback = pending;
        self.arm_transport();
    }
}
