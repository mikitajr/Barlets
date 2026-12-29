use crate::{
    canvas::{R, Surface},
    devices::Display,
    media::{Track, Transport},
    model::{BatteryStyle, Filter, Kind},
    quota::{Quota, Snapshot},
    storage::Settings,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Limits,
    Media,
    Battery,
    Settings,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Close,
    Quit,
    Provider(usize),
    More,
    Refresh,
    Control(Transport),
    Star,
    Drag,
    SetFilter(Filter),
    Style(BatteryStyle),
    Light(bool),
    Battery,
    Media,
    Ai,
    Motion,
    Tray,
    ResetPosition,
}
#[derive(Clone, Debug, Default)]
pub struct Hits(pub Vec<(R, Action)>);
impl Hits {
    pub fn hit(&self, x: i32, y: i32) -> Option<Action> {
        self.0.iter().find(|(r, _)| r.hit(x, y)).map(|(_, a)| *a)
    }
}
#[derive(Default)]
pub struct Ui {
    pub cfg: Settings,
    pub track: Track,
    pub battery: Display,
    pub data: Vec<Snapshot>,
    pub clients: Vec<&'static str>,
    pub group: usize,
    pub frame: u32,
    pub status: String,
    pub refreshing: bool,
    pub saved: bool,
    pub saving: bool,
    pub demo: bool,
    pub battery_at: Option<i64>,
}
mod cards;
mod limits;
use crate::canvas::{Color, blend};
use crate::devices::Battery;
use crate::quota::{CLIENTS, title};

const W: i32 = 392;
#[derive(Clone, Copy)]
struct Theme {
    bg: Color,
    surface: Color,
    raised: Color,
    edge: Color,
    ink: Color,
    muted: Color,
    dim: Color,
    lime: Color,
    lilac: Color,
    peach: Color,
    sky: Color,
    contrast: Color,
}
fn theme(light: bool) -> Theme {
    if light {
        Theme {
            bg: 0xf6f5fb,
            surface: 0xffffff,
            raised: 0xe9e6f4,
            edge: 0xd9d5e7,
            ink: 0x211d35,
            muted: 0x5d5971,
            dim: 0x6a677d,
            lime: 0x4b740a,
            lilac: 0x7142bf,
            peach: 0xc24227,
            sky: 0x006e72,
            contrast: 0xffffff,
        }
    } else {
        Theme {
            bg: 0x191720,
            surface: 0x25232f,
            raised: 0x353142,
            edge: 0x403b4f,
            ink: 0xf9f8ff,
            muted: 0xc0bbd0,
            dim: 0xaaa5bc,
            lime: 0xc0f76a,
            lilac: 0xc2a8ff,
            peach: 0xff987c,
            sky: 0x73e2d4,
            contrast: 0x191626,
        }
    }
}
const TEXT: Color = 0x241938;
const LIME: Color = 0xc0f76a;
const LILAC: Color = 0xc5acff;
const MINT: Color = 0x84e7d2;
const PEACH: Color = 0xffa287;
struct Paint<'a> {
    s: &'a mut Surface,
    t: Theme,
    hits: Hits,
    hover: Option<Action>,
    now: i64,
}
impl Paint<'_> {
    fn target(&mut self, r: R, a: Action) {
        self.hits.0.push((r, a));
    }
    fn button(&mut self, r: R, a: Action, color: Color, rad: i32) {
        self.target(r, a);
        let shade = if self.hover == Some(a) {
            blend(color, self.t.ink, 0.13)
        } else {
            color
        };
        self.s.fill(r, rad, shade);
    }
    fn glyph(&mut self, r: R, a: Action, glyph: char, size: i32) {
        self.button(r, a, self.t.surface, r.3 / 2);
        self.s.icon(r, glyph, size, self.t.ink);
    }
    fn segment(&mut self, r: R, choices: &[(&str, Action)], active: Action) {
        self.s.fill(r, 12, self.t.surface);
        let n = choices.len() as i32;
        for (i, &(caption, a)) in choices.iter().enumerate() {
            let l = 4 + (r.2 - 8) * i as i32 / n;
            let right = 4 + (r.2 - 8) * (i as i32 + 1) / n;
            let rect = R(r.0 + l, r.1 + 4, right - l, r.3 - 8);
            let on = a == active;
            self.button(rect, a, if on { self.t.lilac } else { self.t.surface }, 9);
            self.s.center(
                rect,
                caption,
                13,
                if on { 650 } else { 500 },
                if on { self.t.contrast } else { self.t.muted },
            );
        }
    }
    fn brand(&mut self, x: i32, y: i32) {
        for (i, (height, c)) in [(12, self.t.lilac), (21, self.t.lime), (16, self.t.peach)]
            .into_iter()
            .enumerate()
        {
            self.s
                .fill(R(x + 7 * i as i32, y + (22 - height) / 2, 5, height), 2, c);
        }
    }
    fn header(&mut self, page: Page, label: &str) {
        self.brand(22, 21);
        self.s.left(R(53, 12, 225, 38), label, 22, 700, self.t.ink);
        if page != Page::Settings {
            self.glyph(
                R(298, 15, 34, 34),
                Action::Open(Page::Settings),
                '\u{e713}',
                16,
            );
        }
        self.glyph(R(340, 15, 34, 34), Action::Close, '\u{e8bb}', 13);
    }
}
impl Ui {
    pub fn demo(now: i64) -> Self {
        let bucket = |s: &str, pct: f64, offset| Quota {
            label: s.into(),
            percent: Some(pct),
            amount: None,
            reset: Some(now + offset),
        };
        let snapshot = |id: &str, rows| Snapshot {
            provider: id.into(),
            captured: now - 120,
            rows,
        };
        Self {
            demo: true,
            track: Track {
                source: Some(Kind::Spotify),
                title: "Peach Skies".into(),
                artist: "Luna Arcade".into(),
                playing: true,
                previous: true,
                toggle: true,
                next: true,
                revision: 1,
            },
            battery: Display::Live(Battery {
                percent: 84,
                charging: false,
            }),
            battery_at: Some(now - 12),
            data: vec![
                snapshot(
                    "codex",
                    vec![bucket("5 часов", 72., 8040), bucket("Неделя", 41., 286200)],
                ),
                snapshot(
                    "antigravity",
                    vec![
                        bucket("Gemini", 61., 6300),
                        bucket("Pro", 35., 43140),
                        bucket("Flash", 12., 86580),
                    ],
                ),
                snapshot(
                    "claude",
                    vec![bucket("5 часов", 18., 1350), bucket("Неделя", 68., 324500)],
                ),
            ],
            clients: vec!["Codex", "Antigravity", "Claude Code"],
            ..Self::default()
        }
    }
    pub fn providers(&self) -> Vec<usize> {
        CLIENTS
            .iter()
            .enumerate()
            .filter(|(_, pair)| {
                self.cfg.preferred == pair.0
                    || self.clients.contains(&pair.1)
                    || self.data.iter().any(|s| s.provider == pair.0)
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub fn selected(&self) -> Option<&Snapshot> {
        self.data.iter().find(|s| s.provider == self.cfg.preferred)
    }
    pub fn size(&self, page: Option<Page>) -> (i32, i32) {
        match page {
            None => (
                64 + if self.cfg.battery { 82 } else { 0 }
                    + if self.cfg.ai { 91 } else { 0 }
                    + if self.cfg.media { 178 } else { 0 },
                40,
            ),
            Some(Page::Limits) => (W, 424),
            Some(Page::Media) => (W, 354),
            Some(Page::Battery) => (W, 330),
            Some(Page::Settings) => (W, 510),
        }
    }
    pub fn draw(
        &self,
        s: &mut Surface,
        page: Option<Page>,
        now: i64,
        hover: Option<Action>,
    ) -> Hits {
        let t = theme(self.cfg.light);
        s.clear(t.bg);
        let mut p = Paint {
            s,
            t,
            hits: Hits::default(),
            hover,
            now,
        };
        match page {
            None => self.strip(&mut p),
            Some(Page::Limits) => self.limits(&mut p),
            Some(Page::Battery) => self.device_card(&mut p),
            Some(Page::Settings) => self.options(&mut p),
            Some(Page::Media) => self.player(&mut p),
        }
        p.s.finish();
        p.hits
    }
    fn level(&self) -> (String, Option<u8>, bool) {
        match self.battery {
            Display::Live(b) => (format!("{}%", b.percent), Some(b.percent), true),
            Display::LastKnown(v) => (format!("~{v}%"), Some(v), false),
            Display::Unknown => ("—".into(), None, false),
        }
    }
    fn wave(&self, p: &mut Paint, x: i32, y: i32) {
        for (i, c) in [p.t.lilac, p.t.lime, p.t.peach, p.t.lime, p.t.lilac]
            .into_iter()
            .enumerate()
        {
            let a = if self.cfg.motion && self.track.playing {
                self.frame as usize
            } else {
                0
            };
            let h = if self.track.playing {
                [6, 12, 18, 14, 9, 16, 8, 4, 10][(a + i * 2) % 9]
            } else {
                4
            };
            p.s.fill(
                R(x + i as i32 * 4, y - h / 2, 3, h),
                1,
                if self.track.playing { c } else { p.t.muted },
            );
        }
    }
    fn strip(&self, p: &mut Paint) {
        let t = p.t;
        let w = self.size(None).0;
        p.s.fill(R(0, 0, w, 40), 12, t.edge);
        p.s.fill(R(1, 1, w - 2, 38), 11, t.bg);
        p.button(R(3, 4, 27, 32), Action::Drag, t.bg, 8);
        for col in 0..2 {
            for row in 0..3 {
                p.s.fill(R(12 + col * 5, 13 + row * 6, 3, 3), 1, t.dim)
            }
        }
        let mut x = 30;
        if self.cfg.battery {
            let (s, v, fresh) = self.level();
            let c = if !fresh {
                t.dim
            } else if v.is_some_and(|v| v <= 20) {
                t.peach
            } else {
                t.lime
            };
            p.button(R(x, 4, 80, 32), Action::Open(Page::Battery), t.bg, 8);
            let pct = v.unwrap_or_default() as f32 / 100.;
            if self.cfg.style == BatteryStyle::Ring {
                p.s.ring(R(x + 4, 8, 24, 24), 2, pct, t.raised, c);
                p.s.icon(R(x + 4, 8, 24, 24), '\u{e962}', 13, t.ink);
            } else {
                p.s.icon(R(x + 4, 7, 24, 24), '\u{e962}', 17, c);
            }
            p.s.center(
                R(
                    x + 26,
                    6,
                    54,
                    if self.cfg.style == BatteryStyle::Bar {
                        23
                    } else {
                        28
                    },
                ),
                &s,
                14,
                650,
                c,
            );
            if self.cfg.style == BatteryStyle::Bar {
                p.s.fill(R(x + 34, 30, 38, 3), 1, t.raised);
                p.s.fill(R(x + 34, 30, (38. * pct).round() as i32, 3), 1, c);
            }
            x += 82;
        }
        if self.cfg.ai {
            let q = self.selected().and_then(|s| s.latest(p.now));
            let amount = q.map(|q| q.value(p.now)).unwrap_or_else(|| "—".into());
            let c = if q.is_some_and(|v| v.percent.is_some_and(|v| v <= 15.)) {
                t.peach
            } else {
                t.lilac
            };
            p.button(
                R(x, 5, 87, 30),
                Action::Open(Page::Limits),
                blend(t.bg, c, 0.13),
                9,
            );
            p.s.sparkle(x + 15, 20, 10, c);
            p.s.sparkle(x + 21, 13, 4, c);
            p.s.left(
                R(x + 28, 5, 55, 30),
                if amount.len() > 6 { "AI" } else { &amount },
                15,
                700,
                c,
            );
            x += 91;
        }
        if self.cfg.media {
            p.button(R(x, 4, 143, 32), Action::Open(Page::Media), t.bg, 8);
            self.wave(p, x + 7, 20);
            let label = if self.track.title.is_empty() {
                if self.cfg.filter == Filter::Spotify {
                    "Spotify"
                } else {
                    "Плеер"
                }
            } else {
                &self.track.title
            };
            p.s.left(R(x + 35, 5, 104, 30), label, 14, 600, t.ink);
            if self.track.toggle {
                p.button(
                    R(x + 143, 6, 28, 28),
                    Action::Control(Transport::Toggle),
                    t.raised,
                    14,
                );
                p.s.icon(
                    R(x + 143, 6, 28, 28),
                    if self.track.playing {
                        '\u{e769}'
                    } else {
                        '\u{e768}'
                    },
                    12,
                    t.ink,
                );
            }
        }
        p.button(R(w - 33, 5, 29, 30), Action::Open(Page::Settings), t.bg, 9);
        p.s.icon(R(w - 33, 5, 29, 30), '\u{e713}', 15, t.muted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1798538400;
    fn render(ui: &Ui, page: Option<Page>, dpi: u32) -> (Surface, Hits) {
        let (w, h) = ui.size(page);
        let mut s = Surface::new(w, h, dpi).unwrap();
        let hits = ui.draw(&mut s, page, NOW, None);
        (s, hits)
    }
    #[test]
    fn strip_opens_each_card_and_removes_hidden_targets() {
        let mut ui = Ui::demo(NOW);
        let (_, targets) = render(&ui, None, 96);
        assert!(
            targets
                .0
                .iter()
                .any(|(_, a)| *a == Action::Open(Page::Limits))
        );
        assert!(
            targets
                .0
                .iter()
                .any(|(_, a)| *a == Action::Open(Page::Battery))
        );
        assert!(
            targets
                .0
                .iter()
                .any(|(_, a)| *a == Action::Open(Page::Media))
        );
        let full = ui.size(None).0;
        ui.cfg.ai = false;
        let (_, targets) = render(&ui, None, 96);
        assert!(
            !targets
                .0
                .iter()
                .any(|(_, a)| *a == Action::Open(Page::Limits))
        );
        assert!(ui.size(None).0 < full);
    }
    #[test]
    fn only_spotify_track_can_offer_a_star() {
        let mut ui = Ui::demo(NOW);
        let has_star = |ui: &Ui| {
            render(ui, Some(Page::Media), 96)
                .1
                .0
                .iter()
                .any(|(_, a)| *a == Action::Star)
        };
        assert!(has_star(&ui));
        ui.track.source = Some(Kind::Browser);
        assert!(!has_star(&ui));
        ui.track.source = Some(Kind::Spotify);
        ui.track.title.clear();
        assert!(!has_star(&ui));
    }
    #[test]
    fn interactive_targets_are_disjoint_and_keyboard_reachable() {
        for ui in [Ui::demo(NOW), Ui::default()] {
            for page in [
                Some(Page::Limits),
                Some(Page::Media),
                Some(Page::Battery),
                Some(Page::Settings),
                None,
            ] {
                let (w, h) = ui.size(page);
                let (_, hits) = render(&ui, page, 144);
                assert!(!hits.0.is_empty());
                for (i, &(r, action)) in hits.0.iter().enumerate() {
                    assert!(
                        r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h,
                        "{r:?}"
                    );
                    assert_eq!(hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(action));
                    for (other, _) in &hits.0[..i] {
                        assert!(
                            r.0 + r.2 <= other.0
                                || other.0 + other.2 <= r.0
                                || r.1 + r.3 <= other.1
                                || other.1 + other.3 <= r.1,
                            "{page:?} {r:?} {other:?}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn media_bars_change_only_when_playing_and_animation_is_enabled() {
        let mut ui = Ui::demo(NOW);
        for (play, motion, change) in [
            (true, true, true),
            (false, true, false),
            (true, false, false),
        ] {
            ui.track.playing = play;
            ui.cfg.motion = motion;
            let (first, _) = render(&ui, None, 96);
            ui.frame += 7;
            let (next, _) = render(&ui, None, 96);
            assert_eq!(first.pixels() != next.pixels(), change);
        }
    }

    #[test]
    #[ignore = "writes synthetic previews under target/previews"]
    fn export_gallery() {
        let dir = std::path::Path::new("target/previews");
        std::fs::create_dir_all(dir).unwrap();
        for light in [true, false] {
            for dpi in [96, 144] {
                for (name, page) in [
                    ("strip", None),
                    ("limits", Some(Page::Limits)),
                    ("media", Some(Page::Media)),
                    ("battery", Some(Page::Battery)),
                    ("settings", Some(Page::Settings)),
                    ("empty", Some(Page::Limits)),
                ] {
                    let mut ui = if name == "empty" {
                        Ui::default()
                    } else {
                        Ui::demo(NOW)
                    };
                    ui.cfg.light = light;
                    let (s, _) = render(&ui, page, dpi);
                    let (w, h) = s.size();
                    let f = std::fs::File::create(dir.join(format!(
                        "{name}-{}-{dpi}.png",
                        if light { "light" } else { "dark" }
                    )))
                    .unwrap();
                    let mut png = png::Encoder::new(f, w as u32, h as u32);
                    png.set_color(png::ColorType::Rgb);
                    png.set_depth(png::BitDepth::Eight);
                    let bytes: Vec<u8> = s
                        .pixels()
                        .iter()
                        .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
                        .collect();
                    png.write_header()
                        .unwrap()
                        .write_image_data(&bytes)
                        .unwrap();
                }
            }
        }
    }
}
