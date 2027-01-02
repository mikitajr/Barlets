//! Taskbar links mirror the strip. Only the labelled gallery uses samples.
//! Measuring a strip does not format numbers or sort quota windows.
use super::indicators::Gauge;
use super::*;
use crate::charge::Look;

#[derive(Clone, Copy, Default)]
pub(super) struct ProfileTag {
    rank: Option<usize>,
    active: bool,
}
impl ProfileTag {
    pub(super) fn width(self) -> i32 {
        match self.rank {
            None => 0,
            Some(n) if n >= 10 => 21,
            Some(_) => 15,
        }
    }
    pub(super) fn paint(self, p: &mut Paint, r: R) -> R {
        let Some(n) = self.rank else { return r };
        let labels = [
            "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
            "17",
        ];
        let span = self.width();
        let badge = R(r.0 + 1, r.1 + 13, span - 2, 14);
        let (bg, ink) = if self.active {
            (p.t.ink, p.t.bg)
        } else {
            (blend(p.t.bg, p.t.ink, 0.18), p.t.ink)
        };
        p.s.indicator_box(badge, 7, bg);
        p.s.center(
            badge,
            labels.get(n - 1).copied().unwrap_or("+"),
            10,
            700,
            ink,
        );
        R(r.0 + span, r.1, r.2 - span, r.3)
    }
}

struct Slot<'a> {
    tag: ProfileTag,
    provider: usize,
    snapshot: &'a Snapshot,
    gauge: Gauge,
    width: i32,
}
impl<'a> Slot<'a> {
    fn new(provider: usize, snapshot: &'a Snapshot, look: Look) -> Self {
        // A provider can publish both counts and percentages. Reserve room
        // for either so a reset or a different priority cannot move its neighbours.
        let percentage = Gauge::limit(look);
        let max_len = snapshot
            .rows
            .iter()
            .filter_map(|row| row.amount.as_ref().map(String::len))
            .max();
        let (gauge, width) = if let Some(len) = max_len {
            let number = Gauge::amount(look, len);
            if snapshot.rows.iter().any(|q| q.percent.is_some()) {
                (percentage, percentage.width().max(number.width()))
            } else {
                (number, number.width())
            }
        } else {
            (percentage, percentage.width())
        };
        Self {
            tag: ProfileTag::default(),
            provider,
            snapshot,
            gauge,
            width,
        }
    }

    fn display(&self, now: i64, priority: Priority) -> (Gauge, Value<'a>) {
        let row = self.reading(now, priority);
        let gauge = match row.and_then(|q| q.amount.as_deref()) {
            Some(amount) => Gauge::amount(self.gauge.look, amount.len()),
            None => self.gauge,
        };
        (gauge, row.map_or(Value::Unavailable, Value::Live))
    }

    fn reading(&self, now: i64, priority: Priority) -> Option<&'a Quota> {
        if self.snapshot.fresh(now) {
            quota_pick::badge(self.snapshot, priority, now)
        } else {
            None
        }
    }
}

struct Strip<'a> {
    slots: [Option<Slot<'a>>; MAX_BADGES],
    extra: usize,
    width: i32,
}

impl Ui {
    fn limit_strip(&self, preview_scale: Option<Density>) -> Strip<'_> {
        // Reserve one place for each service before taking more accounts. A
        // user with four Codex profiles should still see the Antigravity icon.
        let mut slots: [Option<Slot<'_>>; MAX_BADGES] = std::array::from_fn(|_| None);
        let (mut services, mut total) = (0, 0usize);
        let mut last = None;
        for (i, s) in self.visible_snapshots() {
            let first = last != Some(i);
            last = Some(i);
            let index = if first && services < MAX_BADGES {
                slots[services..].rotate_right(1);
                services += 1;
                services - 1
            } else {
                total
            };
            if index < MAX_BADGES {
                let mut look = self.cfg.limit_look(Some(i));
                // Both percentage and balance gauges cache their text width
                // when constructed. Apply the hover scale before measuring.
                if let Some(size) = preview_scale {
                    look.size = size;
                }
                slots[index] = Some(Slot::new(i, s, look));
            }
            total += 1;
        }
        let mut width = 0;
        slots.sort_by_key(|s| s.as_ref().map_or(usize::MAX, |s| s.provider));
        for slot in slots.iter_mut().flatten() {
            slot.tag = ProfileTag {
                rank: self.profile_number(slot.snapshot),
                active: slot.snapshot.profile.as_ref().is_some_and(|p| p.active),
            };
            slot.width += slot.tag.width();
            width += slot.width;
        }
        let extra = total.saturating_sub(MAX_BADGES);
        if extra != 0 {
            width += OVERFLOW;
        }
        Strip {
            slots,
            extra,
            width,
        }
    }

    pub(super) fn limit_previews(
        &self,
        now: i64,
        scale: Option<Density>,
    ) -> impl Iterator<Item = (usize, Gauge, Value<'_>, ProfileTag)> {
        self.limit_strip(scale)
            .slots
            .into_iter()
            .flatten()
            .map(move |slot| {
                let (gauge, value) = slot.display(now, self.cfg.priority);
                (slot.provider, gauge, value, slot.tag)
            })
    }

    pub(super) fn ai_width(&self) -> i32 {
        if self.cfg.ai {
            self.limit_strip(None).width
        } else {
            0
        }
    }

    pub(super) fn badges(&self, p: &mut Paint, strip: bool) -> i32 {
        if !self.cfg.ai {
            return 0;
        }
        let Strip {
            slots,
            extra,
            width,
        } = self.limit_strip(None);
        if width == 0 {
            return 0;
        }
        p.target(R(0, 0, width, 40), Action::Open(Page::Limits));
        let animate = strip && !self.reduced && self.moving.is_none();
        let mut x = 0;
        for slot in slots.into_iter().flatten() {
            let i = slot.provider;
            let (gauge, value) = slot.display(p.now, self.cfg.priority);
            let area = R(x, 0, slot.width, 40);
            if strip {
                p.hits.3.push((
                    area,
                    Glance::Limit(i, slot.snapshot.profile_id().map(Box::from)),
                ));
            }
            let r = slot.tag.paint(p, area);
            let (tile, color) = p.limit_tile(r, gauge, Some(i), value, self.light_bar);
            // Capture the already painted logo / stroke here. Text is submitted
            // separately at finish() and never becomes part of the animation.
            if animate && gauge.look.shine && matches!(value, Value::Live(_)) {
                let offset = (i * 14 + slot.tag.rank.unwrap_or(0) * 7) as u8;
                let soon = matches!(value,Value::Live(q) if q.reset_soon(p.now));
                if soon {
                    // A distinct sweep across the agent logo uses the existing
                    // ambient mask. No extra clock is polled on the render path.
                    let flash = if self.light_bar { 0x076582 } else { 0x8be4ff };
                    p.s.sheen(tile.icon, None, flash, 0.72, offset);
                } else if !tile.track_sheen(
                    p.s,
                    gauge.look,
                    color,
                    self.light_bar,
                    offset,
                    value.level() != Some(0),
                ) {
                    let shine = if p.t.levels.is_some() {
                        color
                    } else {
                        p.t.accent
                    };
                    p.s.sheen(tile.icon, None, shine, 0.27, offset);
                }
            }
            x += slot.width;
        }
        if extra > 0 {
            let r = R(x + 1, 9, OVERFLOW - 2, 22);
            p.s.fill(r, 7, blend(p.t.bg, p.t.ink, 0.12));
            p.s.center(r, &format!("+{extra}"), 12, 600, p.t.ink);
        }
        width
    }
}

#[derive(Clone, Copy)]
pub(super) enum Value<'a> {
    Live(&'a Quota),
    Example(u8),
    ExampleAmount(&'static str),
    Unavailable,
}
impl Value<'_> {
    fn level(self) -> Option<u8> {
        match self {
            Self::Example(value) => Some(value),
            Self::Live(q) => q.percent.map(|v| {
                // Both <1% and >99% are real values distinct from 0% and 100%.
                if v > 0. && v < 100. {
                    v.round().clamp(1., 99.) as u8
                } else {
                    v as u8
                }
            }),
            Self::ExampleAmount(_) | Self::Unavailable => None,
        }
    }
}

impl Paint<'_> {
    pub(super) fn limit_tile(
        &mut self,
        r: R,
        gauge: Gauge,
        provider: Option<usize>,
        value: Value<'_>,
        light: bool,
    ) -> (indicators::Tile, Color) {
        let look = gauge.look;
        let pct = value.level();
        let tile = gauge.tile(r);
        let color = match value {
            Value::Unavailable => self.t.dim,
            Value::Live(q) if self.t.levels.is_some() => self.t.quota_ink(q.percent, self.t.accent),
            _ => self.t.quota_ink(pct.map(f64::from), self.t.accent),
        };
        self.indicator_track(r, &tile, look, pct, color);
        if look.style == BatteryStyle::Fill && pct.is_some() {
            // The multi-colour artwork needs contrast on either side of the fill.
            // The exposed band of colour carries the weight.
            // Keep the logo at its native atlas resolution.
            let padding = match look.weight {
                crate::charge::Weight::Fine => 3,
                crate::charge::Weight::Regular => 2,
                crate::charge::Weight::Bold => 1,
            };
            let plate = tile.icon.inset(-padding);
            self.s.indicator_box(plate, plate.2 / 3, self.t.bg);
        }
        if let Some(i) = provider {
            self.s
                .weighted_brand(tile.icon, CLIENTS[i].0, light, look.weight);
        } else {
            // No installed percentage provider. The settings example must not
            // suggest a specific account or client has been discovered.
            self.s.styled_mark(
                tile.icon,
                Mark::Limits,
                self.t.ink,
                look.weight.icon_stroke() * self.s.icon_weight(),
                None,
            );
        }
        if tile.value.is_some() {
            let caption;
            let text = match value {
                Value::Live(q) => {
                    caption = self.t.quota_text(q, self.now);
                    &caption
                }
                Value::Example(n) => {
                    caption = format!("{n}%");
                    &caption
                }
                Value::ExampleAmount(amount) => {
                    caption = crate::i18n::decimal(amount);
                    &caption
                }
                Value::Unavailable => "—",
            };
            self.indicator_caption(&tile, look, text, color);
        }
        if matches!(value, Value::Live(q) if q.reset_soon(self.now)) {
            // Fixed on the upper corner of the glyph even on a narrow stacked
            // preset. Adding the clock never changes the taskbar hit rectangle.
            let R(x, y, w, _) = tile.icon;
            let x = (x + w - 8).min(r.0 + r.2 - 12);
            let y = (y - 6).max(r.1 + 1);
            self.s.reset_clock(R(x, y, 11, 11), self.t.ink, self.t.bg);
        }
        (tile, color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{quota::Profile, view::tests::render};
    const NOW: i64 = 1_798_538_400;
    const STRIP: Option<Page> = Some(Page::Strip(Widget::Limits));

    #[test]
    fn preview_measures_percentages_counts_and_balances_at_the_target_scale() {
        let mut ui = Ui::demo(NOW);
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        for amount in [None, Some("128"), Some("12.50 USD")] {
            let row = &mut ui.data[0].rows[0];
            row.percent = amount.is_none().then_some(66.);
            row.amount = amount.map(str::to_owned);
            for style in indicators::STYLES {
                ui.cfg
                    .adjust_limit(None, crate::charge::Change::Style(style));
                for (from, to) in [
                    (Density::Full, Density::Mini),
                    (Density::Mini, Density::Full),
                ] {
                    ui.cfg.set_panel_scale(from);
                    let preview = ui.limit_previews(NOW, Some(to)).next().unwrap().1;
                    ui.cfg.set_panel_scale(to);
                    let applied = ui.limit_strip(None).slots[0].as_ref().unwrap().width;
                    assert_eq!(preview.width(), applied, "{style:?} {to:?} {amount:?}");
                }
            }
        }
    }

    #[test]
    fn imminent_reset_is_visible_even_without_motion_and_never_changes_geometry() {
        let mut ui = Ui::demo(NOW);
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        ui.data[0].rows[0].label = "Неделя".into();
        ui.data[0].rows[0].percent = Some(66.);
        for style in indicators::STYLES {
            ui.cfg
                .adjust_limit(None, crate::charge::Change::Style(style));
            for (dpi, light) in [(96, false), (144, true)] {
                ui.light_bar = light;
                ui.reduced = true;
                ui.data[0].captured = NOW;
                ui.data[0].rows[0].reset = Some(NOW + 86_400);
                let before = render(&ui, STRIP, dpi).0;
                ui.data[0].rows[0].reset = Some(NOW + 86_399);
                let after = render(&ui, STRIP, dpi).0;
                assert_eq!(before.size(), after.size());
                assert!(before.pixels() != after.pixels(), "{style:?} {dpi}");
                assert!(!after.has_sheen());
                ui.reduced = false;
                let mut animated = render(&ui, STRIP, dpi).0;
                assert!(animated.has_sheen());
                assert!((1..64).any(|frame| {
                    animated.shimmer(frame);
                    animated.pixels() != after.pixels()
                }));
                ui.data[0].captured = NOW - 3601;
                let old = render(&ui, STRIP, dpi).0;
                ui.data[0].rows[0].reset = Some(NOW + 86_400);
                assert!(old.pixels() == render(&ui, STRIP, dpi).0.pixels());
                assert!(!old.has_sheen());
            }
        }
    }

    #[test]
    fn several_profiles_never_crowd_out_the_other_available_services() {
        let mut ui = Ui::demo(NOW);
        ui.data.truncate(2);
        let mut profile = ui.data[0].clone();
        for n in 0..16 {
            profile.profile = Profile::new(&format!("p{n:02}"), "Team");
            ui.data.push(profile.clone());
        }
        let strip = ui.limit_strip(None);
        assert_eq!(strip.extra, 18 - MAX_BADGES);
        assert!(strip.slots.iter().flatten().any(|slot| slot.provider == 1));
        assert!(
            strip
                .slots
                .iter()
                .flatten()
                .filter(|slot| slot.provider == 0)
                .count()
                >= 2
        );
        assert_eq!(ui.profile_number(ui.data.last().unwrap()), Some(17));
        let (_, hits) = render(&ui, STRIP, 120);
        assert_eq!(
            hits.hit(strip.width - 2, 20),
            Some(Action::Open(Page::Limits))
        );
    }
}
