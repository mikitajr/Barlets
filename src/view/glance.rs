//! Small, read-only summaries addressed by item identity, never by row number.
use super::*;
#[cfg(test)]
mod tests;
use crate::{devices::DeviceState, download::Stage};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Glance {
    Limit(usize, Option<Box<str>>),
    Device(Peripheral),
    ExtraDevice(u64),
    Bluetooth(u64),
    Download,
    System,
}

impl Glance {
    pub fn action(&self) -> Action {
        match *self {
            Self::Limit(..) => Action::Open(Page::Limits),
            Self::Device(_) | Self::ExtraDevice(_) | Self::Bluetooth(_) => {
                Action::Open(Page::Battery)
            }
            Self::Download => Action::Open(Page::Downloads),
            Self::System => Action::Open(Page::System),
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
    pub fn first_glance_for(&self, page: Page) -> Option<&Glance> {
        self.3
            .iter()
            .find_map(|(_, g)| (g.action() == Action::Open(page)).then_some(g))
    }
}
enum Content<'a> {
    Limit(usize, &'a Snapshot),
    Device(equipment::ItemKind, DeviceState, &'a str),
    Download,
    System,
}
const CARD: i32 = 288;
const PAD: i32 = 14;
const FULL: i32 = CARD - 2 * PAD;
const MAX_ROWS: usize = 4;
impl Ui {
    pub fn expand_glance(
        &self,
        small: Surface,
        frame: crate::notice::motion::Frame,
        large: &Surface,
        end: (i32, i32),
    ) -> Option<crate::canvas::Expansion> {
        let theme = window_theme(self.cfg.light);
        crate::canvas::Expansion::new(small, frame, large, end, theme.bg, theme.edge)
    }

    pub fn collapse_glance(
        &self,
        large: Surface,
        start: (i32, i32),
        small: &Surface,
        end: (i32, i32),
    ) -> Option<crate::canvas::Expansion> {
        let theme = window_theme(self.cfg.light);
        crate::canvas::Expansion::collapse(large, start, small, end, theme.bg, theme.edge)
    }

    fn glance_content<'a>(&'a self, key: &Glance) -> Option<Content<'a>> {
        if self.cfg.private_view() {
            return None;
        }
        match key {
            Glance::System if self.cfg.system =>Some(Content::System),
            Glance::Limit(idx, profile) if self.cfg.ai => self
                .visible_snapshots()
                .find(|(i, s)| i == idx && s.profile_id() == profile.as_deref())
                .map(|(i, s)| Content::Limit(i, s)),
            Glance::Device(d) => self
                .devices_visible()
                .find(|(item, _, _)| item.primary() == Some(*d))
                .map(|(item, state, title)| Content::Device(item, state, title)),
            Glance::ExtraDevice(id) => self
                .devices_visible()
                .find(|(item, _, _)| matches!(item, equipment::ItemKind::Extra(k, _) if *k == *id))
                .map(|(item, state, title)| Content::Device(item, state, title)),
            Glance::Bluetooth(id) => self
                .devices_visible()
                .find(|(item, _, _)| matches!(item, equipment::ItemKind::Bluetooth(k, _) if *k == *id))
                .map(|(item, state, title)| Content::Device(item, state, title)),
            Glance::Download if self.cfg.downloads => Some(Content::Download),
            _ => None,
        }
    }

    pub fn glance_size(&self, key: &Glance) -> Option<(i32, i32)> {
        let h = match self.glance_content(key)? {
            Content::Limit(_, s) => 46 + 34 * s.rows.len().clamp(1, MAX_ROWS) as i32,
            Content::Device(_, _, _) => 78,
            Content::System => self.system_glance_height(),
            Content::Download if self.download.stage.active() => {
                100 + 22 * i32::from(!self.download_panel.queue.pending().is_empty())
            }
            Content::Download => 68,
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
        let edge = if hover == Some(key.action()) {
            blend(t.edge, t.ink, 0.12)
        } else {
            t.edge
        };
        s.fill(bounds, 15, edge);
        s.fill(bounds.inset(1), 14, t.bg);
        let mut p = Paint {
            s,
            t,
            hits: Hits::default(),
            slide: None,
            hover,
            cfg: &self.cfg,
            weight_sample: DeviceFamily::Mouse,
            now,
        };
        match content {
            Content::Limit(id, data) => self.glance_limits(&mut p, id, data),
            Content::Device(dev, state, title) => self.glance_device(&mut p, dev, state, title),
            Content::Download => self.glance_download(&mut p),
            Content::System => self.system_glance(&mut p),
        }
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
        item: equipment::ItemKind,
        state: DeviceState,
        title: &str,
    ) {
        let t = p.t;
        let (value, pct, fresh) = equipment::level(state);
        let color = equipment::charge_color(t, state, self.item_threshold(item), self.cfg.light);
        let ink = if fresh { color } else { t.dim };
        p.s.fill(R(PAD, 12, 36, 36), 12, blend(t.bg, ink, 0.1));
        p.s.mark(R(PAD + 6, 18, 24, 24), item.family().mark(&self.cfg), ink);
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
            let count = self.download_panel.queue.pending().len();
            if count != 0 {
                p.s.left(
                    R(PAD, 92, FULL, 19),
                    &crate::tr!(queue_count, count = count),
                    12,
                    580,
                    t.muted,
                );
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
