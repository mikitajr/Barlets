//! Quota strips and their settings samples share a renderer, never their data.
//! Measuring a strip does not format numbers or sort quota windows.
use super::indicators::Gauge;
use super::*;
use crate::charge::Look;

struct Slot<'a> {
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
            provider,
            snapshot,
            gauge,
            width,
        }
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
    fn limit_strip(&self) -> Strip<'_> {
        let mut providers = self.visible_snapshots();
        let mut width = 0;
        let slots = std::array::from_fn(|_| {
            let (i, snapshot) = providers.next()?;
            let slot = Slot::new(i, snapshot, self.cfg.limit_look(Some(i)));
            width += slot.width;
            Some(slot)
        });
        let extra = providers.count();
        if extra != 0 {
            width += OVERFLOW;
        }
        Strip {
            slots,
            extra,
            width,
        }
    }

    pub(super) fn ai_width(&self) -> i32 {
        if self.cfg.ai {
            self.limit_strip().width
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
        } = self.limit_strip();
        if width == 0 {
            return 0;
        }
        p.bare(R(0, 0, width, 40), Action::Open(Page::Limits));
        let animate = strip && !self.reduced && self.moving.is_none();
        let mut x = 0;
        for slot in slots.into_iter().flatten() {
            let i = slot.provider;
            let row = slot.reading(p.now, self.cfg.priority);
            let gauge = match row.and_then(|q| q.amount.as_deref()) {
                Some(amount) => Gauge::amount(slot.gauge.look, amount.len()),
                None => slot.gauge,
            };
            let r = R(x, 0, slot.width, 40);
            let value = row.map_or(Value::Unavailable, Value::Live);
            let (tile, color) = p.limit_tile(r, gauge, Some(i), value, self.light_bar);
            // Capture the already painted logo / stroke here. Text is submitted
            // separately at finish() and never becomes part of the animation.
            if animate && gauge.look.shine && row.is_some() {
                let offset = (i * 14) as u8;
                if !tile.track_sheen(
                    p.s,
                    gauge.look,
                    color,
                    self.light_bar,
                    offset,
                    value.level() != Some(0),
                ) {
                    p.s.sheen(tile.icon, None, p.t.accent, 0.27, offset);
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
            _ if pct.is_some_and(|v| v <= 10) => self.t.warning,
            _ => self.t.accent,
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
            self.s.fill(plate, plate.2 / 3, self.t.bg);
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
                look.weight.icon_stroke(),
                None,
            );
        }
        if tile.value.is_some() {
            let caption;
            let text = match value {
                Value::Live(q) => {
                    caption = q.display_value(self.now);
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
        (tile, color)
    }
}
