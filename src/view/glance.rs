//! Small, read-only summaries addressed by item identity, never by row number.
use super::*;
#[cfg(test)]
mod tests;
use crate::{devices::DeviceState, download::Stage, media::Timeline};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Glance {
    Limit(usize, Option<Box<str>>),
    Device(Peripheral),
    Bluetooth(u64),
    Download,
    Player(u64),
    IdlePlayer,
}

impl Glance {
    pub fn action(&self) -> Action {
        match *self {
            Self::Limit(..) => Action::Open(Page::Limits),
            Self::Device(_) | Self::Bluetooth(_) => Action::Open(Page::Battery),
            Self::Download => Action::Open(Page::Downloads),
            Self::Player(id) => Action::OpenPlayer(id),
            Self::IdlePlayer => Action::Open(Page::Media),
        }
    }
}

impl Hits {
    pub fn glance(&self, x: i32, y: i32) -> Option<&(R, Glance)> {
        self.3.iter().find(|(area, _)| area.hit(x, y))
    }
    pub fn glance_bounds(&self, item: &Glance) -> Option<R> {
        self.3.iter().find(|(_, id)| id == item).map(|p| p.0)
    }
}
enum Content<'a> {
    Limit(usize, &'a Snapshot),
    Device(Option<Peripheral>, DeviceState, &'a str),
    Download,
    Player(&'a Track, Option<Timeline>),
}
const CARD: i32 = 288;
const PAD: i32 = 14;
const FULL: i32 = CARD - 2 * PAD;
const MAX_ROWS: usize = 4;
impl Ui {
    fn glance_content<'a>(&'a self, key: &Glance) -> Option<Content<'a>> {
        match key {
            Glance::Limit(idx, profile) if self.cfg.ai => self
                .visible_snapshots()
                .find(|(i, s)| i == idx && s.profile_id() == profile.as_deref())
                .map(|(i, s)| Content::Limit(i, s)),
            Glance::Device(d) => self
                .devices_visible()
                .find(|(i, _, _)| i.as_ref() == Some(d))
                .map(|(dev, state, title)| Content::Device(dev, state, title)),
            Glance::Bluetooth(id) => self
                .visible_bluetooth()
                .position(|a| a.key == *id)
                .and_then(|pos| {
                    self.devices_visible()
                        .filter(|(i, _, _)| i.is_none())
                        .nth(pos)
                })
                .map(|(dev, state, title)| Content::Device(dev, state, title)),
            Glance::Download if self.cfg.downloads => Some(Content::Download),
            Glance::Player(id) if self.cfg.media => self
                .player_by_id(*id)
                .map(|(t, line)| Content::Player(t, line)),
            Glance::IdlePlayer if self.cfg.media && self.track.source.is_none() => {
                Some(Content::Player(&self.track, None))
            }
            _ => None,
        }
    }

    pub fn glance_size(&self, key: &Glance) -> Option<(i32, i32)> {
        let h = match self.glance_content(key)? {
            Content::Limit(_, s) => 46 + 34 * s.rows.len().clamp(1, MAX_ROWS) as i32,
            Content::Device(_, _, _) => 78,
            Content::Download if self.download.stage.active() => 100,
            Content::Download => 68,
            Content::Player(_, Some(_)) => 96,
            Content::Player(_, None) => 68,
        };
        Some((CARD, h))
    }
}

impl Ui {
    pub fn draw_glance(
        &self,
        s: &mut Surface,
        key: &Glance,
        now: i64,
        hover: Option<Action>,
    ) -> Hits {
        s.clear(0);
        let Some((w, h)) = self.glance_size(key) else {
            return Hits::default();
        };
        let Some(content) = self.glance_content(key) else {
            return Hits::default();
        };
        let mut t = window_theme(self.cfg.light);
        if self.cfg.level_colors {
            t.levels = Some(levels::Palette::new(self.cfg.light));
        }
        s.set_thin_icons(self.cfg.thin_icons);
        let bounds = R(0, 0, w, h);
        s.fill(bounds, 15, t.edge);
        s.fill(
            bounds.inset(1),
            14,
            if hover == Some(key.action()) {
                blend(t.bg, t.ink, 0.035)
            } else {
                t.bg
            },
        );
        let mut p = Paint {
            s,
            t,
            hits: Hits::default(),
            slide: None,
            hover,
            device: None,
            now,
        };
        match content {
            Content::Limit(id, data) => self.glance_limits(&mut p, id, data),
            Content::Device(dev, state, title) => self.glance_device(&mut p, dev, state, title),
            Content::Player(track, line) => self.glance_player(&mut p, track, line),
            Content::Download => self.glance_download(&mut p),
        }
        // Transport targets come first. The card itself opens the corresponding detail page.
        p.target(bounds, key.action());
        p.s.finish();
        p.hits
    }
    fn glance_limits(&self, p: &mut Paint, id: usize, data: &Snapshot) {
        let t = p.t;
        let fresh = data.fresh(p.now);
        let (icon, name) = CLIENTS[id];
        p.s.brand(R(PAD, 11, 20, 20), icon, self.cfg.light);
        let extra = data.rows.len().saturating_sub(MAX_ROWS);
        let age = if !fresh {
            crate::tr!(quota_stale).to_owned()
        } else if extra > 0 {
            format!("+{extra}")
        } else {
            Self::reading_age(data, p.now)
        };
        let end = p.s.text_width(&age, 11, 550).clamp(22, 99) + 3;
        self.profile_heading(p, R(PAD + 27, 6, FULL - 35 - end, 31), name, Some(data));
        p.s.right(
            R(CARD - PAD - end, 9, end, 24),
            &age,
            11,
            550,
            if fresh { t.dim } else { t.warning },
        );
        if data.rows.is_empty() {
            p.s.left(
                R(PAD, 39, FULL, 26),
                crate::tr!(quota_no_data),
                13,
                500,
                t.dim,
            );
        }
        for (i, q) in Self::ordered(data).into_iter().take(MAX_ROWS).enumerate() {
            let y = 39 + i as i32 * 34;
            let live = fresh && q.reset.is_none_or(|stamp| stamp > p.now);
            let ink = if live {
                t.quota_ink(q.percent, t.ink)
            } else {
                t.dim
            };
            let value = if fresh {
                t.quota_text(q, p.now)
            } else {
                "—".to_owned()
            };
            let time = match q.reset {
                Some(ts) if ts <= p.now => crate::tr!(quota_reset_passed).to_owned(),
                Some(ts) if self.cfg.clock => limits::local(ts),
                Some(ts) => crate::quota::countdown(ts - p.now),
                _ => String::new(),
            };
            let value_w = (p.s.text_width(&value, 13, 650) + 3).clamp(40, 100);
            let time_w = (p.s.text_width(&time, 11, 500) + 4).min(96);
            let r = R(CARD - PAD - value_w, y, value_w, 20);
            let clock_r = R(r.0 - time_w - 6, y, time_w, 20);
            let label = limits::short_label(&q.label);
            let label_w = clock_r.0 - PAD - 5;
            let size = indicators::caption_size(p.s, &label, label_w, 12, 580);
            p.s.left(R(PAD, y, label_w, 20), &label, size, 580, t.ink);
            p.s.right(
                clock_r,
                &time,
                11,
                500,
                if live && q.reset_soon(p.now) {
                    ink
                } else {
                    t.dim
                },
            );
            p.s.right(r, &value, 13, 650, ink);
            if let Some(level) = q.percent {
                meter(
                    p,
                    R(PAD, y + 23, FULL, 4),
                    if live { level as f32 / 100. } else { 0. },
                    ink,
                );
            } else {
                p.rule(PAD, y + 25, FULL);
            }
        }
    }

    fn glance_device(
        &self,
        p: &mut Paint,
        dev: Option<Peripheral>,
        state: DeviceState,
        title: &str,
    ) {
        let t = p.t;
        let (value, pct, fresh) = equipment::level(state);
        let color = equipment::charge_color(
            t,
            state,
            self.cfg.profiles.threshold(dev, self.cfg.low_level),
            self.cfg.light,
        );
        let ink = if fresh { color } else { t.dim };
        let look = self.cfg.look(crate::charge::Scope::from_device(dev));
        p.s.fill(R(PAD, 12, 36, 36), 12, blend(t.bg, ink, 0.1));
        p.s.mark(
            R(PAD + 6, 18, 24, 24),
            equipment::icon_mark(dev, look.icon),
            ink,
        );
        let val_w = (p.s.text_width(&value, 17, 670) + 4).max(40);
        let x = PAD + 47;
        let width = CARD - PAD - x;
        let short = width - val_w - 5;
        let long = p.s.text_width(title, 13, 630) >= short;
        let title_width = if long { width } else { short };
        let size = indicators::caption_size(p.s, title, title_width, 14, 630).max(12);
        p.s.left(R(x, 10, title_width, 21), title, size, 630, t.ink);
        let status_width = if long { short } else { width };
        let mut summary = state;
        if long {
            summary.sample.mv = None;
        }
        let status = equipment::state_label(summary, p.now);
        let size = indicators::caption_size(p.s, &status, status_width, 12, 500).max(11);
        p.s.left(R(x, 31, status_width, 19), &status, size, 500, t.dim);
        let value_y = if long { 28 } else { 8 };
        p.s.right(
            R(CARD - PAD - val_w, value_y, val_w, 24),
            &value,
            17,
            670,
            ink,
        );
        meter(
            p,
            R(PAD, 59, FULL, 5),
            pct.unwrap_or_default() as f32 / 100.,
            ink,
        );
    }
}

fn meter(p: &mut Paint, area: R, fraction: f32, ink: Color) {
    p.s.fill(area, area.3, p.t.track_ink(p.t.raised, ink));
    if fraction > 0. {
        let filled = (fraction * area.2 as f32).round() as i32;
        p.s.fill(
            R(area.0, area.1, filled.clamp(1, area.2), area.3),
            area.3,
            ink,
        );
    }
}

impl Ui {
    fn glance_player(&self, p: &mut Paint, track: &Track, line: Option<Timeline>) {
        let t = p.t;
        let art = R(PAD, 12, 44, 44);
        Self::art_for(track, p, art, self.cfg.light);
        if track.cover.is_some()
            && let Some(brand) = crate::music::Player::from_label(track.name)
        {
            let badge = R(42, 40, 19, 19);
            p.s.fill(badge, 10, t.bg);
            p.s.player_brand(badge.inset(2), brand, self.cfg.light);
        }
        let title = if track.source.is_none() {
            crate::tr!(music_play)
        } else if track.title.trim().is_empty() {
            crate::tr!(music_untitled)
        } else {
            &track.title
        };
        let artist = if !track.artist.trim().is_empty() {
            track.artist.as_str()
        } else if let Some(brand) = crate::music::Player::from_label(track.name) {
            brand.caption()
        } else {
            crate::tr!(system_media)
        };
        let width = if track.toggle { 166 } else { 205 };
        let title_size = indicators::caption_size(p.s, title, width, 14, 650).max(12);
        p.s.left(R(69, 12, width, 23), title, title_size, 650, t.ink);
        p.s.left(R(69, 34, width, 19), artist, 12, 500, t.muted);
        if track.allows(track.revision, Transport::Toggle) {
            let btn = R(CARD - PAD - 32, 18, 32, 32);
            let action = Action::PlayerControl(track.revision, Transport::Toggle);
            p.button(btn, action, t.surface, 16);
            p.transport_glyph(btn, Transport::Toggle, track.playing, t.ink);
        }
        if let Some(line) = line.filter(|v| v.total_ms > 0) {
            let position = line.elapsed(self.clock_ms, track.playing);
            let a = cards::clock(position);
            let b = cards::clock(line.total_ms);
            let span =
                (p.s.text_width(&b, 11, 550).max(p.s.text_width(&a, 11, 550)) + 2).clamp(28, 66);
            p.s.left(R(PAD, 62, span, 20), &a, 11, 550, t.muted);
            p.s.right(R(CARD - PAD - span, 62, span, 20), &b, 11, 550, t.muted);
            let r = R(PAD + span + 8, 70, FULL - 2 * span - 16, 4);
            meter(p, r, line.fraction(self.clock_ms, track.playing), t.ink);
        }
    }

    fn glance_download(&self, p: &mut Paint) {
        use downloads::{bytes, eta, transfer_status};
        let t = p.t;
        let d = &self.download;
        let pr = d.progress;
        let art = R(PAD, 14, 40, 40);
        let failed = matches!(d.stage, Stage::Failed(_));
        let ink = if failed {
            t.warning
        } else if matches!(d.stage, Stage::Receiving | Stage::Done) {
            if self.cfg.light { 0x007b64 } else { 0x63dfbd }
        } else {
            t.muted
        };
        if let Some(cover) = &d.cover {
            p.s.art(art, cover);
        } else {
            p.s.fill(art, 12, blend(t.bg, ink, 0.10));
            p.s.mark(
                art.inset(9),
                if d.stage == Stage::Done {
                    Mark::Done
                } else {
                    Mark::Download
                },
                ink,
            );
        }
        let status = match d.stage {
            Stage::Idle => crate::tr!(dl_url).into(),
            Stage::Failed(e) => e.message().to_owned(),
            _ => transfer_status(d),
        };
        let title = if !d.name.is_empty() && d.stage != Stage::Idle {
            &d.name
        } else {
            crate::tr!(dl_title)
        };
        let percentage = d.stage.active().then_some(pr.fraction).flatten();
        let x = art.0 + art.2 + 10;
        let w = CARD - x - PAD;
        let title_width = w - i32::from(percentage.is_some()) * 51;
        let size = indicators::caption_size(p.s, title, title_width, 14, 640).max(12);
        p.s.left(R(x, 13, title_width, 21), title, size, 640, t.ink);
        p.s.left(R(x, 34, w, 19), &status, 12, 520, ink);
        if d.stage.active() {
            if let Some(f) = percentage {
                let value = format!("{}%", (f.clamp(0., 1.) * 100.).floor() as u8);
                p.s.right(R(CARD - PAD - 49, 13, 49, 21), &value, 14, 680, ink);
                meter(p, R(PAD, 62, FULL, 4), f, ink);
            } else {
                p.rule(PAD, 63, FULL);
            }
            let size = match pr.total {
                Some(n) => format!("{} / {}", bytes(pr.bytes), bytes(n)),
                None if pr.bytes > 0 => bytes(pr.bytes),
                None => String::new(),
            };
            let mut rate = String::new();
            if pr.rate > 0 && d.stage == Stage::Receiving {
                rate = crate::tr!(dl_speed, rate = bytes(pr.rate));
                if let Some(left) = eta(pr) {
                    let full = format!("{rate}   {left}");
                    if p.s.text_width(&size, 11, 520) + p.s.text_width(&full, 11, 520) <= FULL - 12
                    {
                        rate = full;
                    }
                }
            }
            let span = (p.s.text_width(&rate, 11, 520) + 3).min(157);
            p.s.left(R(PAD, 71, FULL - span - 5, 19), &size, 11, 520, t.dim);
            p.s.right(R(CARD - PAD - span, 71, span, 19), &rate, 11, 520, t.muted);
        }
    }
}
