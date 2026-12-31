//! One wheel lane per displayed audio session. Neither the active card nor
//! the system output follows a gesture made over a different player.
use super::*;
use barlets::{canvas::dip, mixer::App, view::PlayerLevel};
use master::{Feedback, Meter, Wake};
use std::time::Instant;
use worker::master::{Wheel, preview};

pub(super) const T_PLAYER_VOLUME: usize = 28;
pub(super) const T_SITE_VOLUME: usize = 29;
const ACK_MS: u32 = 700;

struct Lane {
    session: u64,
    app: Option<App>,
    wheel: Wheel,
    requests: Feedback,
    site: Option<(u8, Instant)>,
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
                    site: None,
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
            site: None,
            example: 50,
        });
        self.lanes.last_mut().unwrap()
    }

    #[cfg(test)]
    pub(super) fn age_site(&mut self, session: u64, ms: u64) {
        if let Some(lane) = self.lanes.iter_mut().find(|l| l.session == session)
            && let Some((_, sent)) = &mut lane.site
        {
            *sent = Instant::now() - std::time::Duration::from_millis(ms);
        }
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
        // A wheel may reach a focused window on a different screen. Resolve
        // all coordinates in signed desktop pixels, then use the painted DIPs.
        if self.fly.contains(pt) {
            if self.page != Some(Page::Media) || self.fly.expanding() || self.ui.max_scroll() > 0 {
                return false;
            }
            if let Some(session) = self.fly.hits.wheel_player(0) {
                self.turn_player(self.origin, session, delta);
                return true;
            }
            return false;
        }
        for (screen, row) in self.slots.iter().enumerate() {
            let win = &row[Widget::Player as usize];
            if win.contains(pt) {
                if let Some(session) = win.hits.wheel_player(dip(pt.x - win.rect().left, win.dpi)) {
                    self.turn_player(screen, session, delta);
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
        let site_volume = track.site_volume;
        let revision = track.revision;
        let step = self.ui.cfg.audio_step;
        let lane = self.player_audio.lane(session, app);
        let Some(amount) = lane.wheel.points(delta, step) else {
            return;
        };
        let mut level = None;
        if self.mode.isolated() || self.mode.smoke {
            lane.example = preview(lane.example, amount);
            level = Some(lane.example);
        } else if let Some(app) = app {
            lane.site = None;
            if let Some(serial) = lane.wheel.change_player(&self.tx, amount, session, app) {
                lane.requests.request(screen, serial, amount);
                self.player_audio.active = Some(session);
                return;
            }
        } else if let Some(current) = site_volume
            && barlets::music::web::is_web(revision)
        {
            // A WebNowPlaying site has its own gain and tab identity. Never
            // redirect a rejected site action to the browser or desktop app.
            let prior = lane
                .site
                .filter(|(_, sent)| sent.elapsed().as_millis() < u128::from(ACK_MS));
            let base = prior.map_or(current, |(v, _)| v);
            let next = preview(base, amount);
            if next == base {
                level = Some(next);
            } else if let Some(sent) = self
                .media
                .as_ref()
                .and_then(|m| m.control(revision, barlets::media::Transport::Volume(next)))
            {
                lane.site = Some((next, sent));
                level = Some(next);
                unsafe {
                    SetTimer(self.control.raw, T_SITE_VOLUME, ACK_MS, None);
                }
            } else {
                lane.site = None;
            }
        } else {
            lane.site = None;
        }
        self.player_audio.active = Some(session);
        self.show_player_level(screen, session, level);
    }

    /// Correct an unsupported or quantized web request from the actual
    /// value reported by the site. Late intermediate values never reverse a burst.
    pub(super) fn reconcile_site_level(&mut self) {
        unsafe {
            KillTimer(self.control.raw, T_SITE_VOLUME);
        }
        let Some(v) = self.player_audio.visible else {
            return;
        };
        let Some(lane) = self
            .player_audio
            .lanes
            .iter_mut()
            .find(|l| l.session == v.session)
        else {
            return;
        };
        let Some((target, sent)) = lane.site.take() else {
            return;
        };
        let age = sent.elapsed().as_millis();
        if age < u128::from(ACK_MS) {
            lane.site = Some((target, sent));
            unsafe {
                SetTimer(self.control.raw, T_SITE_VOLUME, ACK_MS - age as u32, None);
            }
            return;
        }
        let Some((track, _)) = self.ui.player_by_id(v.session) else {
            self.tick_player_level();
            return;
        };
        let current = track
            .site_volume
            .filter(|_| barlets::music::web::is_web(track.revision));
        let shown = (!v.unavailable).then_some(v.meter.level);
        if current != shown {
            self.show_player_level(v.meter.screen, v.session, current);
        }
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
