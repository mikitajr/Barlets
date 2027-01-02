//! The taskbar, the settings preview and each selector use the same paths.
use super::*;
use crate::storage::{DownloadIcon, MixerIcon, SpeedIcon};

impl DeviceFamily {
    // Generic Windows battery accessories have no HID kind. Recognise only
    // explicit device terms, and leave opaque model names under Bluetooth.
    pub(super) fn accessory(name: &str) -> Self {
        for word in name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|v| !v.is_empty())
        {
            let one_of = |words: &[&str]| words.iter().any(|w| word.eq_ignore_ascii_case(w));
            if one_of(&[
                "gamepad",
                "controller",
                "dualsense",
                "dualshock",
                "геймпад",
                "Геймпад",
            ]) {
                return Self::Controller;
            }
            if one_of(&["mouse", "мышь", "Мышь"]) {
                return Self::Mouse;
            }
            if one_of(&["keyboard", "клавиатура", "Клавиатура"]) {
                return Self::Keyboard;
            }
            if one_of(&[
                "headset",
                "headphones",
                "earbuds",
                "airpods",
                "наушники",
                "Наушники",
            ]) {
                return Self::Headset;
            }
            if one_of(&["microphone", "quadcast", "микрофон", "Микрофон"]) {
                return Self::Microphone;
            }
            if one_of(&["speaker", "soundbar", "колонка", "Колонка"]) {
                return Self::Speaker;
            }
        }
        Self::Bluetooth
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Mouse => crate::tr!(charge_mouse),
            Self::Keyboard => crate::tr!(charge_keyboard),
            Self::Headset => crate::tr!(charge_headset),
            Self::Controller => crate::tr!(device_controller),
            Self::Bluetooth => crate::tr!(charge_bluetooth),
            Self::Microphone => crate::tr!(cfg_mic),
            Self::Speaker => crate::tr!(cfg_speaker),
        }
    }

    pub(super) fn mark(self, cfg: &crate::storage::Settings) -> Mark {
        Mark::Device(self, cfg.device_glyph(self))
    }
}

impl DownloadIcon {
    pub(super) const CHOICES: [Self; 4] = [
        Self::Download,
        Self::DownLine,
        Self::DownCircle,
        Self::CloudDown,
    ];
    pub(super) fn mark(self) -> Mark {
        match self {
            Self::Download => Mark::Download,
            Self::DownLine => Mark::DownLine,
            Self::DownCircle => Mark::DownCircle,
            Self::CloudDown => Mark::CloudDown,
        }
    }
}

impl MixerIcon {
    pub(super) const CHOICES: [Self; 4] = [Self::Mix, Self::Faders, Self::Wave, Self::Headphones];
    pub(super) fn mark(self) -> Mark {
        match self {
            Self::Mix => Mark::Mix,
            Self::Faders => Mark::Faders,
            Self::Wave => Mark::Wave,
            Self::Headphones => Mark::Headphones,
        }
    }
}

impl SpeedIcon {
    pub(super) const CHOICES: [Self; 4] = [Self::Dial, Self::Transfer, Self::Signal, Self::Globe];
    pub(super) fn mark(self) -> Mark {
        match self {
            Self::Dial => Mark::Dial,
            Self::Transfer => Mark::Transfer,
            Self::Signal => Mark::Signal,
            Self::Globe => Mark::Globe,
        }
    }
}

impl Paint<'_> {
    pub(super) fn speed_mark(&mut self, r: R, style: SpeedIcon, ink: Color) {
        if style == SpeedIcon::Dial {
            speed::meter(self, r, ink);
        } else {
            self.s.mark(r, style.mark(), ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_device_glyph_keeps_its_shape_and_changes_weight_at_taskbar_sizes() {
        let mut errors = Vec::new();
        let mut ratios = Vec::new();
        for dpi in [96, 120, 144, 192] {
            let mut s = Surface::new(36, 36, dpi).unwrap();
            for side in [12, 16, 20, 28] {
                let area = R(4, 4, side, side);
                for family in DeviceFamily::ALL {
                    let mut pixels = Vec::new();
                    for glyph in DeviceGlyph::ALL {
                        let mark = Mark::Device(family, glyph);
                        let mut coverage = [0; 2];
                        for (i, thin) in [true, false].into_iter().enumerate() {
                            s.set_thin_icons(thin);
                            s.clear(0);
                            s.mark(area, mark, 0xffffff);
                            coverage[i] = s.pixels().iter().map(|px| px >> 24).sum::<u32>();
                            assert!(
                                !pixels.iter().any(|old: &Vec<u32>| old == s.pixels()),
                                "{mark:?} {dpi} {side}"
                            );
                            pixels.push(s.pixels().to_vec());
                            s.clear_region(area, 0);
                            if let Some((i, px)) =
                                s.pixels().iter().enumerate().find(|&(_, &p)| p != 0)
                            {
                                errors.push(format!(
                                    "out of bounds {mark:?} {dpi} {side} {thin} {} {} {px:#x}",
                                    i % s.size().0,
                                    i / s.size().0
                                ));
                            }
                        }
                        assert!(coverage[0] > 0);
                        let ratio = coverage[1] * 100 / coverage[0];
                        ratios.push(ratio);
                        if ratio < 120 {
                            errors.push(format!("too close {mark:?} {dpi} {side} {coverage:?}"));
                        }
                    }
                }
            }
        }
        ratios.sort_unstable();
        println!(
            "weight ratios in percent (min, median, max): {} {} {}",
            ratios[0],
            ratios[ratios.len() / 2],
            ratios.last().unwrap()
        );
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    #[test]
    #[ignore = "writes the native device glyph contact sheets"]
    fn export_device_sheets() {
        let out = std::path::Path::new("target/previews");
        std::fs::create_dir_all(out).unwrap();
        for light in [false, true] {
            let t = theme(light);
            let mut s = Surface::new(1056, 884, 96).unwrap();
            s.clear(0);
            s.fill(R(0, 0, 1056, 884), 0, t.bg);
            for (row, family) in DeviceFamily::ALL.into_iter().enumerate() {
                let y = 12 + row as i32 * 124;
                for (col, glyph) in DeviceGlyph::ALL.into_iter().enumerate() {
                    let x = 12 + col as i32 * 86;
                    let mark = Mark::Device(family, glyph);
                    s.fill(R(x, y, 80, 116), 12, t.surface);
                    s.set_thin_icons(false);
                    s.mark(R(x + 21, y + 9, 38, 38), mark, t.ink);
                    s.center(
                        R(x, y + 47, 80, 22),
                        glyph.design_name(family),
                        12,
                        590,
                        t.muted,
                    );
                    for (n, thin) in [false, true].into_iter().enumerate() {
                        s.set_thin_icons(thin);
                        let ty = y + 71 + n as i32 * 22;
                        s.mark(R(x + 8, ty, 20, 20), mark, t.ink);
                        s.mark(R(x + 35, ty + 2, 16, 16), mark, t.ink);
                        s.mark(R(x + 60, ty + 4, 12, 12), mark, t.ink);
                    }
                }
            }
            s.finish();
            crate::view::viewport_tests::save_preview(
                &s,
                light,
                &out.join(if light {
                    "devices-light.png"
                } else {
                    "devices-dark.png"
                }),
            );
        }
    }
}
