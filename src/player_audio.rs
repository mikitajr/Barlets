//! One wheel lane per displayed audio session. Neither the active card nor
//! the system output follows a gesture made over a different player.
use super::*;
use barlets::{canvas::dip, mixer::App, view::PlayerLevel};
use master::{Feedback, Meter, Wake};
use std::time::Instant;
use worker::master::{Wheel, preview};

pub(super) const T_PLAYER_VOLUME: usize = 28;

struct Lane {
    session: u64,
    app: Option<App>,
    wheel: Wheel,
    requests: Feedback,
    example: u8,
}

#[derive(Clone, Copy)]
struct Visible {
    session: u64,
    meter: Meter,
    unavailable: bool,
}

#[derive(Default)]
pub(super) struct PlayerAudio {
    pub(super) seeks: scrub::WheelSeeks,
    lanes: Vec<Lane>,
    active: Option<u64>,
    visible: Option<Visible>,
}

impl PlayerAudio {
    pub(super) fn retain(&mut self, ui: &Ui) {
        self.lanes.retain(|l| {
            ui.cfg.media
                && ui
                    .player_by_id(l.session)
                    .is_some_and(|(t, _)| t.audio_app == l.app)
        });
        if self
            .active
            .is_some_and(|id| !self.lanes.iter().any(|l| l.session == id))
        {
            self.active = None;
        }
    }

    pub(super) fn feedback(&self, screen: usize) -> Option<PlayerLevel> {
        let v = self.visible.filter(|v| v.meter.screen == screen)?;
        Some(PlayerLevel {
            session: v.session,
            level: (!v.unavailable).then_some(v.meter.level),
            phase: v.meter.alpha,
        })
    }

    fn lane(&mut self, session: u64, app: Option<App>) -> &mut Lane {
        if let Some(i) = self.lanes.iter().position(|l| l.session == session) {
            if self.lanes[i].app != app {
                self.lanes[i] = Lane {
                    session,
                    app,
                    wheel: Default::default(),
                    requests: Default::default(),
                    example: 50,
                };
            }
            return &mut self.lanes[i];
        }
        self.lanes.push(Lane {
            session,
            app,
            wheel: Default::default(),
            requests: Default::default(),
            example: 50,
        });
        self.lanes.last_mut().unwrap()
    }

    #[cfg(test)]
    pub(super) fn stage_request(
        &mut self,
        screen: usize,
        session: u64,
        app: Option<App>,
        serial: u64,
        amount: i32,
    ) {
        self.lane(session, app)
            .requests
            .request(screen, serial, amount);
        self.active = Some(session);
    }
}

impl Host {
    pub(super) fn wheel_over_player(&mut self, w: WPARAM, l: LPARAM) -> bool {
        if !self.ui.cfg.media || self.drag.is_some() || self.down.is_some() || self.scrub.is_some()
        {
            return false;
        }
        let pt = POINT {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        let delta = (w >> 16) as i16;
        let seek = w & 0x0004 != 0; // MK_SHIFT belongs to this wheel message.
        // A wheel may reach a focused window on a different screen. Resolve
        // all coordinates in signed desktop pixels, then use the painted DIPs.
        if self.fly.contains(pt) {
            if self.page != Some(Page::Media) || self.fly.expanding() {
                return false;
            }
            if let Some(session) = self.fly.hits.wheel_player(0) {
                if seek {
                    self.wheel_seek_player(session, delta);
                } else {
                    self.turn_player(self.origin, session, delta);
                }
                return true;
            }
            return false;
        }
        for (screen, row) in self.slots.iter().enumerate() {
            let win = &row[Widget::Player as usize];
            if win.contains(pt) {
                if let Some(session) = win.hits.wheel_player(dip(pt.x - win.rect().left, win.dpi)) {
                    if seek {
                        self.wheel_seek_player(session, delta);
                    } else {
                        self.turn_player(screen, session, delta);
                    }
                }
                return true;
            }
        }
        false
    }

    pub(super) fn turn_player(&mut self, screen: usize, session: u64, delta: i16) {
        if !self.ui.cfg.media {
            return;
        }
        let Some((track, _)) = self.ui.player_by_id(session) else {
            return;
        };
        let app = track.audio_app;
        let step = self.ui.cfg.audio_step;
        let lane = self.player_audio.lane(session, app);
        let Some(amount) = lane.wheel.points(delta, step) else {
            return;
        };
        let mut level = None;
        if self.mode.isolated() || self.mode.smoke {
            lane.example = preview(lane.example, amount);
            level = Some(lane.example);
        } else if let Some(app) = app
            && let Some(serial) = lane.wheel.change_player(&self.tx, amount, session, app)
        {
            lane.requests.request(screen, serial, amount);
            self.player_audio.active = Some(session);
            return;
        }
        self.player_audio.active = Some(session);
        self.show_player_level(screen, session, level);
    }

    pub(super) fn player_result(
        &mut self,
        session: u64,
        serial: u64,
        level: Option<u8>,
        settled: bool,
    ) {
        let Some(screen) = self
            .player_audio
            .lanes
            .iter_mut()
            .find(|l| l.session == session)
            .and_then(|l| l.requests.reply(serial, settled))
        else {
            return;
        };
        if self.player_audio.active != Some(session) || self.ui.player_by_id(session).is_none() {
            return;
        }
        if settled
            && self
                .player_audio
                .feedback(screen)
                .is_some_and(|v| v.session == session && v.level == level)
        {
            return;
        }
        self.show_player_level(screen, session, level);
    }

    fn show_player_level(&mut self, screen: usize, session: u64, level: Option<u8>) {
        let old = self.player_audio.visible;
        if let Some(v) = old
            && v.meter.screen != screen
        {
            self.repaint_player_level(v.meter.screen);
        }
        let prev = old.filter(|v| v.session == session).map(|v| v.meter);
        self.player_audio.visible = Some(Visible {
            meter: Meter::show(prev, screen, level.unwrap_or_default(), Instant::now()),
            session,
            unavailable: level.is_none(),
        });
        self.tick_player_level();
    }

    fn repaint_player_level(&self, screen: usize) {
        if let Some(row) = self.slots.get(screen) {
            row[Widget::Player as usize].repaint();
        }
        if self.page == Some(Page::Media) {
            self.fly.repaint();
        }
    }

    pub(super) fn tick_player_level(&mut self) {
        let Some(v) = self.player_audio.visible.as_mut() else {
            return;
        };
        let screen = v.meter.screen;
        let wake = v.meter.tick(Instant::now(), self.system_motion);
        // The shared window timer removes one-shot timers before dispatch.
        if !self.ui.cfg.media
            || self.ui.player_by_id(v.session).is_none()
            || !matches!(wake,Wake::After(ms) if unsafe{SetTimer(self.control.raw,T_PLAYER_VOLUME,ms,None)}!=0)
        {
            self.player_audio.visible = None;
            unsafe {
                KillTimer(self.control.raw, T_PLAYER_VOLUME);
            }
        }
        self.ui.player_level = self.player_audio.feedback(screen);
        self.repaint_player_level(screen);
    }
}
