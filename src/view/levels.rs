//! Shared by the strip, cards and settings. The theme of a strip can differ from
//! the window, and a selected gallery tile inverts its own background.
use super::{Color, Quota, Theme};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    light: bool,
}

// Every ten percentage points, from empty to full. Full (100%) starts crisp white
// on dark surfaces (and neutral ink on light surfaces) before shifting through sky
// and amber down into brighter danger reds so small captions keep their contrast.
const DARK: [Color; 11] = [
    0xff3950, 0xff4c49, 0xff685b, 0xff903f, 0xffb354, 0xe2c5bd, 0x88cafd, 0x78d5fc, 0xa5e2fd,
    0xd3effe, 0xfcfdff,
];
const LIGHT: [Color; 11] = [
    0x7a001b, 0xa00b1c, 0xcd2323, 0xbd3c00, 0xa44f00, 0x6a5e60, 0x1363a6, 0x165c96, 0x1b4e7c,
    0x1e3954, 0x1e2229,
];

pub(super) const TICKS: [(u8, &str); 6] = [
    (0, "0%"),
    (20, "20%"),
    (40, "40%"),
    (60, "60%"),
    (80, "80%"),
    (100, "100%"),
];

/// Generate 808 bytes of read-only colour data at build time. The taskbar
/// needs just one table lookup per reading, with no animation clock.
const fn ramp(stops: [Color; 11]) -> [Color; 101] {
    let mut colors = [0; 101];
    let mut n = 0;
    while n < 100 {
        let i = n / 10;
        colors[n] = super::blend(stops[i], stops[i + 1], (n % 10) as f32 / 10.);
        n += 1;
    }
    colors[100] = stops[10];
    colors
}
static DARK_SCALE: [Color; 101] = ramp(DARK);
static LIGHT_SCALE: [Color; 101] = ramp(LIGHT);

impl Palette {
    pub(super) fn new(light: bool) -> Self {
        Self { light }
    }

    pub(super) fn stops(self) -> &'static [Color; 11] {
        if self.light { &LIGHT } else { &DARK }
    }

    pub(super) fn ink(self, percent: u8) -> Color {
        let table = if self.light {
            &LIGHT_SCALE
        } else {
            &DARK_SCALE
        };
        table[usize::from(percent.min(100))]
    }
}

impl Theme {
    /// Keep a small or empty level recognisable without lengthening the fill.
    /// The empty portion uses the background of this surface, even on an
    /// inverted gallery tile. Stale values always retain the neutral track.
    pub(super) fn track_ink(self, base: Color, ink: Color) -> Color {
        if let Some(scale) = self.levels
            && ink != self.dim
        {
            super::blend(self.bg, ink, if scale.light { 0.26 } else { 0.34 })
        } else {
            base
        }
    }

    /// Compare the actual remaining quota before rounding its label.
    pub(super) fn quota_ink(self, percent: Option<f64>, fallback: Color) -> Color {
        match (self.levels, percent) {
            (Some(scale), Some(v)) => scale.ink(v as u8),
            (Some(_), None) => self.ink,
            (None, Some(v)) if v <= 10. => self.warning,
            _ => fallback,
        }
    }

    pub(super) fn quota_text(self, quota: &Quota, now: i64) -> String {
        if self.levels.is_some()
            && let Some(value) = quota.percent
            && quota.reset.is_none_or(|t| t > now)
            && let Some(edge) = [20u8, 40]
                .into_iter()
                .find(|&n| value < f64::from(n) && value.round() == f64::from(n))
        {
            return format!("<{edge}%");
        }
        quota.display_value(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::theme;

    #[test]
    fn level_colors_leave_a_tinted_track_without_overstating_a_tiny_level() {
        for light in [true, false] {
            let mut t = theme(light);
            let scale = Palette::new(light);
            let red = scale.ink(1);
            let neutral = t.raised;
            assert_eq!(t.track_ink(neutral, red), neutral);
            t.levels = Some(scale);
            assert_eq!(t.track_ink(neutral, t.dim), neutral);
            let track = t.track_ink(neutral, red);
            assert_ne!(track, neutral);
            assert_ne!(track, red);
            assert_ne!(track, t.track_ink(neutral, scale.ink(20)));
        }
    }

    #[test]
    fn level_colors_match_on_the_strip_and_in_cards_with_independent_light_modes() {
        use crate::charge::Change;
        use crate::view::{Battery, BatteryStyle, Page, Ui, Widget, tests::render};
        const NOW: i64 = 1798538400;
        let mut ui = Ui::demo(NOW);
        ui.cfg.level_colors = true;
        ui.cfg.style = BatteryStyle::Under;
        ui.cfg
            .adjust_limit(None, Change::Style(BatteryStyle::Under));
        ui.reduced = true;
        ui.cfg.enabled_devices = [true, false, false];
        ui.cfg.bluetooth = false;
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        for light in [true, false] {
            ui.light_bar = light;
            ui.cfg.light = !light;
            for n in [19, 20, 39, 40, 69, 70, 100] {
                ui.devices.0[0].sample.battery = Some(Battery {
                    percent: n,
                    charging: true,
                });
                ui.data[0].rows[0].percent = Some(f64::from(n));
                for (page, day) in [
                    (Page::Strip(Widget::Battery), light),
                    (Page::Strip(Widget::Limits), light),
                    (Page::Limits, !light),
                    (Page::Battery, !light),
                ] {
                    let s = render(&ui, Some(page), 144).0;
                    let ink = Palette::new(day).ink(n);
                    assert!(
                        s.pixels().iter().any(|pixel| pixel & 0xffffff == ink),
                        "{page:?} day={day} level={n}"
                    );
                }
            }
        }
    }

    #[test]
    fn level_colors_leave_untimed_balances_and_old_readings_neutral() {
        use crate::view::{Page, Ui, Widget, tests::render};
        const NOW: i64 = 1798538400;
        let mut ui = Ui::demo(NOW);
        ui.reduced = true;
        ui.cfg.level_colors = true;
        ui.cfg.light = false;
        ui.light_bar = false;
        ui.cfg.enabled_devices = [true, false, false];
        ui.cfg.bluetooth = false;
        ui.devices.0[0].sample.battery = None;
        ui.devices.0[0].last.as_mut().unwrap().seen = NOW - 3601;
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        for (captured, percent, reset, amount) in [
            (NOW, Some(12.), Some(NOW), None),
            (NOW - 86400, Some(12.), None, None),
            (NOW, None, None, Some("2.50 USD".to_owned())),
        ] {
            ui.data[0].captured = captured;
            let quota = &mut ui.data[0].rows[0];
            quota.percent = percent;
            quota.reset = reset;
            quota.amount = amount;
            for page in [Page::Strip(Widget::Limits), Page::Limits, Page::Battery] {
                let s = render(&ui, Some(page), 144).0;
                for level in [0, 12, 20, 40, 70, 100] {
                    assert!(
                        !s.pixels()
                            .iter()
                            .any(|pixel| pixel & 0xffffff == Palette::new(false).ink(level)),
                        "{page:?} {percent:?} {captured} {reset:?}"
                    );
                }
            }
        }
    }

    fn luminance(c: Color) -> f64 {
        let channel = |shift: u32| {
            let v = f64::from((c >> shift) & 255) / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    #[test]
    fn level_colors_deepen_each_percent_below_red_and_never_repeat() {
        for light in [false, true] {
            let scale = Palette::new(light);
            let mut seen = std::collections::BTreeSet::new();
            for level in 0..=100 {
                let ink = scale.ink(level);
                assert!(seen.insert(ink), "same color at {level}% (light={light})");
                if level == 0 {
                    continue;
                }
                let previous = scale.ink(level - 1);
                for shift in [0, 8, 16] {
                    assert!(
                        ((ink >> shift) & 255u32).abs_diff((previous >> shift) & 255u32) <= 12,
                        "abrupt change at {level}%"
                    );
                }
                if level <= 20 {
                    assert!(
                        luminance(ink) > luminance(previous),
                        "level {level}% (light={light})"
                    );
                    assert!(((ink >> 8) & 255) < (ink >> 16) / 2);
                }
            }
            assert!(luminance(scale.ink(0)) < luminance(scale.ink(20)) * 0.8);
            assert_eq!(scale.ink(255), scale.ink(100));
        }
    }

    #[test]
    fn level_colors_use_the_same_ramp_for_charge_and_remaining_quota() {
        let full_dark = Palette::new(false).ink(100);
        assert!(
            ((full_dark >> 16) & 255) >= 250
                && ((full_dark >> 8) & 255) >= 250
                && (full_dark & 255) >= 250,
            "100% on dark surfaces must start crisp white, got {full_dark:#08x}"
        );
        for light in [false, true] {
            let mut t = theme(light);
            let scale = Palette::new(light);
            t.levels = Some(scale);
            for n in 0..=100 {
                let ink = scale.ink(n);
                assert_eq!(t.quota_ink(Some(f64::from(n)), t.accent), ink);
                if n % 10 == 0 {
                    assert_eq!(ink, scale.stops()[usize::from(n / 10)]);
                }
                for bg in [t.bg, crate::view::window_theme(light).surface] {
                    let a = luminance(ink) + 0.05;
                    let b = luminance(bg) + 0.05;
                    assert!(
                        a.max(b) / a.min(b) >= 4.5,
                        "low contrast at {n}% (light={light})"
                    );
                }
            }
            assert_eq!(t.quota_ink(None, scale.ink(20)), t.ink);
            for (p, label) in [
                (0.01, "<1%"),
                (19.9, "<20%"),
                (39.5, "<40%"),
                (99.9, ">99%"),
            ] {
                let quota = Quota {
                    label: String::new(),
                    percent: Some(p),
                    amount: None,
                    reset: Some(10),
                };
                assert_eq!(t.quota_ink(quota.percent, t.accent), scale.ink(p as u8));
                assert_eq!(t.quota_text(&quota, 9), label);
                assert_eq!(t.quota_text(&quota, 10), "—");
            }
        }
    }
}
