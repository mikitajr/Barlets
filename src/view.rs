use crate::{
    canvas::{R, Surface},
    devices::Display,
    media::{Track, Transport},
    model::{BatteryStyle, Filter, Kind, Priority},
    quota::{Quota, Snapshot},
    storage::Settings,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    PlayerStrip,
    Limits,
    Media,
    Battery,
    Settings,
    Providers,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Close,
    Quit,
    Clock,
    More,
    Refresh(usize),
    ShowProvider(usize),
    SelectPriority(Priority),
    Control(Transport),
    Star,
    SetFilter(Filter),
    Style(BatteryStyle),
    Light(bool),
    Battery,
    Media,
    Ai,
    Motion,
    Tray,
    Rescan,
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
    pub light_bar: bool,
    pub track: Track,
    pub battery: Display,
    pub data: Vec<Snapshot>,
    pub clients: Vec<&'static str>,
    pub group: usize,
    pub max_height: i32,
    pub frame: u32,
    pub status: String,
    pub refreshing: bool,
    pub has_spotify: bool,
    pub saved: bool,
    pub saving: bool,
    pub demo: bool,
    pub battery_at: Option<i64>,
}
mod cards;
mod limits;
use crate::canvas::{Color, blend};
use crate::devices::Battery;
use crate::quota::CLIENTS;

fn caption(input: &str) -> &str {
    match input {
        "gemini-5h" => "Gemini · 5 ч",
        "gemini-weekly" => "Gemini · Неделя",
        "3p-weekly" => "Claude/GPT · Неделя",
        "5 часов" => "5 часов",
        _ => input,
    }
}
const W: i32 = 356;
#[derive(Clone, Copy)]
struct Theme {
    bg: Color,
    surface: Color,
    raised: Color,
    edge: Color,
    ink: Color,
    muted: Color,
    dim: Color,
    accent: Color,
    warning: Color,
    contrast: Color,
}
fn theme(light: bool) -> Theme {
    if light {
        Theme {
            bg: 0xf6f6f6,
            surface: 0xffffff,
            raised: 0xe9e9e9,
            edge: 0xd9d9d9,
            ink: 0x1b1b1b,
            muted: 0x555555,
            dim: 0x696969,
            accent: 0x0067ad,
            warning: 0xb65220,
            contrast: 0xffffff,
        }
    } else {
        Theme {
            bg: 0x222222,
            surface: 0x2d2d2d,
            raised: 0x393939,
            edge: 0x424242,
            ink: 0xf5f5f5,
            muted: 0xc2c2c2,
            dim: 0xa7a7a7,
            accent: 0x80caf8,
            warning: 0xffae78,
            contrast: 0x101010,
        }
    }
}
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
            blend(color, self.t.ink, 0.12)
        } else {
            color
        };
        self.s.fill(r, rad, shade);
    }
    fn bare(&mut self, r: R, a: Action) {
        self.target(r, a);
        if self.hover == Some(a) {
            self.s.fill(r.inset(1), 5, self.t.raised);
        }
    }
    fn glyph(&mut self, r: R, a: Action, glyph: char, size: i32) {
        self.bare(r, a);
        self.s.icon(r, glyph, size, self.t.ink);
    }
    fn segment(&mut self, r: R, choices: &[(&str, Action)], active: Action) {
        self.s.fill(r, 7, self.t.surface);
        let n = choices.len() as i32;
        for (i, &(caption, a)) in choices.iter().enumerate() {
            let l = 3 + (r.2 - 6) * i as i32 / n;
            let right = 3 + (r.2 - 6) * (i as i32 + 1) / n;
            let rect = R(r.0 + l, r.1 + 3, right - l, r.3 - 6);
            let on = a == active;
            self.button(rect, a, if on { self.t.raised } else { self.t.surface }, 5);
            self.s.center(
                rect,
                caption,
                if n == 4 { 12 } else { 13 },
                if on { 600 } else { 400 },
                if on { self.t.ink } else { self.t.muted },
            );
            if on {
                self.s.fill(
                    R(rect.0 + rect.2 / 2 - 9, rect.1 + rect.3 - 2, 18, 2),
                    1,
                    self.t.accent,
                );
            }
        }
    }
    fn header(&mut self, page: Page, label: &str) {
        self.s.left(R(19, 12, 220, 30), label, 18, 600, self.t.ink);
        if page != Page::Settings {
            self.glyph(
                R(W - 80, 11, 32, 32),
                Action::Open(Page::Settings),
                '\u{e713}',
                15,
            );
        }
        self.glyph(R(W - 43, 11, 32, 32), Action::Close, '\u{e8bb}', 12);
    }
    fn transport(&mut self, track: &Track, rect: R, a: Transport) {
        let enabled = track.allows(track.revision, a);
        if enabled {
            self.bare(rect, Action::Control(a));
        }
        let color = if enabled { self.t.ink } else { self.t.dim };
        let cx = (rect.0 + rect.2 / 2) as f32;
        let cy = (rect.1 + rect.3 / 2) as f32;
        let factor = if rect.2 >= 34 { 1.25 } else { 1. };
        let width = 1.35 * factor;
        let mut line = |pts: &[(f32, f32)], w| {
            let v = pts
                .iter()
                .map(|(x, y)| (cx + x * factor, cy + y * factor))
                .collect::<Vec<_>>();
            self.s.line(&v, w, color);
        };
        if a == Transport::Toggle && track.playing {
            for x in [-2.7, 2.7] {
                line(&[(x, -5.), (x, 5.)], 2.65 * factor)
            }
        } else {
            let d = if a == Transport::Previous { -1. } else { 1. };
            let offset = if a == Transport::Toggle { 0.5 } else { -1. };
            line(
                &[
                    ((offset - 4.) * d, -5.),
                    ((offset + 4.) * d, 0.),
                    ((offset - 4.) * d, 5.),
                    ((offset - 4.) * d, -5.),
                ],
                width,
            );
            if a != Transport::Toggle {
                line(&[(5. * d, -5.), (5. * d, 5.)], width);
            }
        }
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
            has_spotify: true,
            track: Track {
                source: Some(Kind::Spotify),
                title: "Peach Skies".into(),
                name: "Spotify",
                cover: None,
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
                        bucket("gemini-5h", 64., 6300),
                        bucket("gemini-weekly", 35., 230900),
                        bucket("3p-weekly", 12., 86580),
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
        let mut ids = Vec::new();
        for (i, &(id, name)) in CLIENTS.iter().enumerate() {
            if self.clients.contains(&name)
                || (id == "kimi" && self.clients.contains(&"Kimi Code"))
                || (id == "grok" && self.clients.contains(&"Grok Build"))
                || self.data.iter().any(|s| s.provider == id)
            {
                ids.push(i);
            }
        }
        ids
    }
    fn snapshot(&self, i: usize) -> Option<&Snapshot> {
        self.data.iter().find(|s| s.provider == CLIENTS[i].0)
    }
    fn ordered(&self, i: usize) -> Vec<&Quota> {
        let mut rows: Vec<_> = self
            .snapshot(i)
            .map(|s| s.rows.iter().collect())
            .unwrap_or_default();
        rows.sort_by_key(|r| match r.label.as_str() {
            "5 часов" | "gemini-5h" => 0,
            "Неделя" | "gemini-weekly" => 1,
            _ => 2,
        });
        rows
    }
    fn badge(&self, provider: usize, now: i64) -> Option<&Quota> {
        let rows = self.ordered(provider);
        let available = rows.into_iter().filter(|q| q.reset.is_none_or(|t| t > now));
        let first = available.clone().next();
        match self.cfg.priority {
            Priority::Short => first,
            Priority::Weekly => available
                .clone()
                .find(|q| q.label.contains("Неделя") || q.label.ends_with("-weekly"))
                .or(first),
            Priority::Lowest => available
                .filter(|q| q.percent.is_some())
                .min_by(|a, b| {
                    a.percent
                        .unwrap_or_default()
                        .total_cmp(&b.percent.unwrap_or_default())
                })
                .or(first),
        }
    }
    fn visible_providers(&self) -> impl Iterator<Item = usize> + '_ {
        self.providers()
            .into_iter()
            .filter(|&i| self.cfg.provider_visible(CLIENTS[i].0) && self.snapshot(i).is_some())
    }
    pub fn metrics_width(&self) -> i32 {
        self.ai_width() + if self.cfg.battery { 70 } else { 0 }
    }
    fn ai_width(&self) -> i32 {
        if !self.cfg.ai {
            return 0;
        }
        self.visible_providers()
            .map(|i| if CLIENTS[i].0 == "deepseek" { 116 } else { 70 })
            .sum()
    }
    pub fn spotify_track(&self) -> bool {
        self.has_spotify && self.track.can_select()
    }
    pub fn size(&self, page: Option<Page>) -> (i32, i32) {
        match page {
            None => (self.metrics_width().max(1), 40),
            Some(Page::PlayerStrip) => (if self.spotify_track() { 307 } else { 279 }, 40),
            Some(Page::Limits) => (W, self.limit_height()),
            Some(Page::Media) => (W, 264),
            Some(Page::Battery) => (W, 229),
            Some(Page::Settings) => (W, 455),
            Some(Page::Providers) => (W, 248 + self.providers().len().max(1) as i32 * 38),
        }
    }
    pub fn draw(
        &self,
        s: &mut Surface,
        page: Option<Page>,
        now: i64,
        hover: Option<Action>,
    ) -> Hits {
        let strip = matches!(page, None | Some(Page::PlayerStrip));
        let t = theme(if strip {
            self.light_bar
        } else {
            self.cfg.light
        });
        // Alpha 1 keeps the transparent area clickable without covering the taskbar material.
        s.clear(if strip { 0x01000000 } else { 0 });
        if !strip {
            let (w, h) = self.size(page);
            s.fill(R(0, 0, w, h), 12, t.edge);
            s.fill(R(1, 1, w - 2, h - 2), 11, t.bg);
        }
        let mut p = Paint {
            s,
            t,
            hits: Hits::default(),
            hover,
            now,
        };
        match page {
            None => self.metrics(&mut p),
            Some(Page::PlayerStrip) => self.now_playing(&mut p),
            Some(Page::Limits) => self.limits(&mut p),
            Some(Page::Battery) => self.device_card(&mut p),
            Some(Page::Settings) => self.options(&mut p),
            Some(Page::Providers) => self.provider_settings(&mut p),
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
    fn art(&self, p: &mut Paint, r: R) {
        if let Some(cover) = &self.track.cover {
            p.s.art(r, cover)
        } else {
            p.s.fill(r, 5, p.t.raised);
            p.s.icon(r, '\u{e8d6}', r.3 / 2, p.t.muted);
        }
    }
    // The title ends at y=20 and the subtitle begins at x=63. This small area has a
    // uniform background even when the track action is highlighted.
    pub fn draw_motion(&self, s: &mut Surface, hover: Option<Action>) {
        if !self.track.playing || !self.cfg.motion {
            return;
        }
        let t = theme(self.light_bar);
        let back = if hover == Some(Action::Open(Page::Media)) {
            0xff000000 | t.raised
        } else {
            0x01000000
        };
        s.clear_region(R(44, 21, 15, 15), back);
        for i in 0..4 {
            let h = [4, 8, 11, 6, 9, 3, 6, 10, 5, 7, 3][(self.frame as usize + i * 2) % 11];
            s.fill(R(46 + 3 * i as i32, 28 - h / 2, 2, h), 1, t.muted);
        }
    }
    fn now_playing(&self, p: &mut Paint) {
        let t = p.t;
        let track = &self.track;
        p.bare(R(0, 0, 193, 40), Action::Open(Page::Media));
        self.art(p, R(3, 3, 34, 34));
        p.s.left(
            R(46, 1, 144, 19),
            if track.title.is_empty() {
                "Медиа"
            } else {
                &track.title
            },
            14,
            600,
            t.ink,
        );
        let subtitle = if track.source.is_none() {
            "Нет воспроизведения"
        } else if track.artist.is_empty() {
            track.name
        } else {
            &track.artist
        };
        let mut text_x = 46;
        if track.playing && self.cfg.motion {
            self.draw_motion(p.s, p.hover);
            text_x += 17;
        }
        p.s.left(R(text_x, 19, 188 - text_x, 17), subtitle, 12, 500, t.muted);
        for (i, a) in [Transport::Previous, Transport::Toggle, Transport::Next]
            .iter()
            .enumerate()
        {
            p.transport(track, R(193 + 28 * i as i32, 4, 28, 32), *a);
        }
        if self.spotify_track() {
            self.star(p, R(277, 4, 28, 32));
        }
    }
    fn star(&self, p: &mut Paint, r: R) {
        if !self.saving && !self.saved {
            p.bare(r, Action::Star);
        }
        p.s.icon(
            r,
            if self.saving {
                '\u{e823}'
            } else if self.saved {
                '\u{e735}'
            } else {
                '\u{e734}'
            },
            15,
            if self.saved { p.t.accent } else { p.t.ink },
        );
    }
    fn metrics(&self, p: &mut Paint) {
        let t = p.t;
        let x = self.ai_width();
        if x > 0 {
            p.bare(R(0, 0, x, 40), Action::Open(Page::Limits));
            let mut left = 0;
            for i in self.visible_providers() {
                let id = CLIENTS[i].0;
                let width = if id == "deepseek" { 116 } else { 70 };
                let row = self.badge(i, p.now);
                let fresh = self.snapshot(i).is_some_and(|s| s.fresh(p.now));
                let value = row
                    .filter(|_| fresh)
                    .map(|v| v.value(p.now))
                    .unwrap_or_else(|| "—".into());
                let color = if !fresh {
                    t.dim
                } else if row.is_some_and(|q| q.percent.is_some_and(|v| v <= 10.)) {
                    t.warning
                } else {
                    t.ink
                };
                p.s.brand(R(left + 5, 12, 16, 16), id, self.light_bar);
                p.s.left(R(left + 27, 8, width - 27, 24), &value, 13, 600, color);
                left += width;
            }
        }
        if self.cfg.battery {
            let (s, v, fresh) = self.level();
            let c = if !fresh {
                t.dim
            } else if v.is_some_and(|v| v <= 20) {
                t.warning
            } else {
                t.ink
            };
            p.bare(R(x, 0, 70, 40), Action::Open(Page::Battery));
            let pct = v.unwrap_or_default() as f32 / 100.;
            p.s.icon(
                R(x + 4, 7, 25, 26),
                '\u{e962}',
                if self.cfg.style == BatteryStyle::Ring {
                    13
                } else {
                    17
                },
                c,
            );
            if self.cfg.style == BatteryStyle::Ring {
                p.s.ring(R(x + 5, 9, 23, 23), 2, pct, t.raised, c);
            }
            let bar = self.cfg.style == BatteryStyle::Bar;
            p.s.center(R(x + 25, if bar { 6 } else { 10 }, 43, 20), &s, 12, 550, c);
            if bar {
                p.s.fill(R(x + 32, 28, 30, 2), 1, t.raised);
                p.s.fill(R(x + 32, 28, (30. * pct).round() as i32, 2), 1, c);
            }
        }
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
    fn visibility_only_affects_the_taskbar_and_priority_changes_its_value() {
        use crate::model::Priority;
        let mut ui = Ui::demo(NOW);
        let all = ui.size(None).0;
        let card = ui.size(Some(Page::Limits));
        assert_eq!(ui.badge(0, NOW).unwrap().percent, Some(72.));
        ui.cfg.priority = Priority::Weekly;
        assert_eq!(ui.badge(0, NOW).unwrap().percent, Some(41.));
        assert_eq!(ui.badge(1, NOW).unwrap().percent, Some(35.));
        ui.cfg.priority = Priority::Lowest;
        assert_eq!(ui.badge(1, NOW).unwrap().percent, Some(12.));
        ui.data[1].rows[2].reset = Some(NOW - 1);
        assert_eq!(ui.badge(1, NOW).unwrap().percent, Some(35.));
        ui.cfg.toggle_provider("claude");
        assert_eq!(ui.size(None).0, all - 70);
        assert_eq!(ui.size(Some(Page::Limits)), card);
        let (_, targets) = render(&ui, Some(Page::Providers), 96);
        assert!(targets.0.iter().any(|(_, a)| *a == Action::ShowProvider(2)));
        ui.cfg.toggle_provider("claude");
        assert_eq!(ui.size(None).0, all);
    }
    #[test]
    fn no_fake_clients_and_all_installed_aliases_have_matching_badges() {
        let mut ui = Ui::default();
        assert_eq!(ui.providers(), Vec::<usize>::new());
        assert_eq!(ui.size(None).0, 70);
        ui.clients = vec!["Kimi Code", "Grok Build"];
        assert_eq!(ui.providers(), vec![3, 4]);
        // Discovery is only a hint for the settings screen. No phantom dash in the taskbar.
        assert_eq!(ui.size(None).0, 70);
        assert!(
            render(&ui, None, 96)
                .1
                .0
                .iter()
                .all(|(_, a)| *a != Action::Open(Page::Limits))
        );
    }
    #[test]
    fn one_card_shows_all_providers_and_windows_at_once() {
        let ui = Ui::demo(NOW);
        let empty = Ui::default();
        let card = Some(Page::Limits);
        let (w, h) = ui.size(card);
        assert!(w <= 356 && h <= 490);
        assert!(ui.size(None).0 > empty.size(None).0);
        let (s, _) = render(&ui, card, 96);
        // Changing a different provider's last row must affect the same open card.
        let mut other = Ui::demo(NOW);
        for id in ["codex", "antigravity", "claude"] {
            let last = other
                .data
                .iter_mut()
                .find(|q| q.provider == id)
                .unwrap()
                .rows
                .last_mut()
                .unwrap();
            let original = last.percent;
            last.percent = Some(96.);
            assert!(s.pixels() != render(&other, card, 96).0.pixels(), "{id}");
            other
                .data
                .iter_mut()
                .find(|q| q.provider == id)
                .unwrap()
                .rows
                .last_mut()
                .unwrap()
                .percent = original;
        }
        other.cfg.clock = true;
        assert!(s.pixels() != render(&other, card, 96).0.pixels());
    }
    #[test]
    fn limits_show_compact_descriptive_technical_buckets() {
        let mut ui = Ui::demo(NOW);
        ui.data[1].rows[0].label = "gemini-weekly".into();
        ui.data[1].rows[1].label = "gemini-5h".into();
        ui.data[1].rows[2].label = "3p-weekly".into();
        let rows = ui.ordered(1);
        assert_eq!(rows[0].label, "gemini-5h");
        assert_eq!(caption(&rows[2].label), "Claude/GPT · Неделя");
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
            !targets
                .0
                .iter()
                .any(|(_, a)| *a == Action::Open(Page::Media))
        );
        let (_, player) = render(&ui, Some(Page::PlayerStrip), 96);
        assert!(
            player
                .0
                .iter()
                .any(|(_, a)| *a == Action::Open(Page::Media))
        );
        assert!(
            player
                .0
                .iter()
                .any(|(_, a)| *a == Action::Control(Transport::Next))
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
                Some(Page::Providers),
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
    fn animation_matches_complete_redraw_at_fractional_and_high_dpi() {
        let mut ui = Ui::demo(NOW);
        let page = Some(Page::PlayerStrip);
        let (w, h) = ui.size(page);
        for dpi in [96, 120, 144, 192] {
            for hover in [None, Some(Action::Open(Page::Media))] {
                let mut inc = Surface::new(w, h, dpi).unwrap();
                let mut full = Surface::new(w, h, dpi).unwrap();
                ui.draw(&mut inc, page, NOW, hover);
                for i in 0..11 {
                    ui.frame = i;
                    ui.draw_motion(&mut inc, hover);
                    ui.draw(&mut full, page, NOW, hover);
                    let difference = inc
                        .pixels()
                        .iter()
                        .zip(full.pixels())
                        .position(|(a, b)| a != b);
                    assert_eq!(
                        difference,
                        None,
                        "dpi={dpi}, hover={hover:?}, frame={i}, width={}",
                        inc.size().0
                    );
                }
            }
        }
    }

    #[test]
    fn favorite_requires_helper_spotify_and_unambiguous_metadata() {
        let mut ui = Ui::demo(NOW);
        let star = |ui: &Ui| {
            render(ui, Some(Page::PlayerStrip), 96)
                .1
                .0
                .iter()
                .any(|(_, a)| *a == Action::Star)
        };
        assert!(star(&ui));
        let song = ui.track.selection().unwrap();
        assert_eq!(
            serde_json::to_value(&song).unwrap(),
            serde_json::json!({"title":"Peach Skies","artist":"Luna Arcade"})
        );
        ui.has_spotify = false;
        assert!(!star(&ui));
        ui.has_spotify = true;
        ui.saving = true;
        assert!(!star(&ui));
        ui.saving = false;
        ui.saved = true;
        assert!(!star(&ui));
        ui.saved = false;
        ui.track.source = Some(Kind::Browser);
        assert!(ui.track.selection().is_none() && !star(&ui));
        ui.track.source = Some(Kind::Spotify);
        ui.track.artist.clear();
        assert!(ui.track.selection().is_none() && !star(&ui));
        assert!(!song.matches(&ui.track));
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
            let (first, _) = render(&ui, Some(Page::PlayerStrip), 96);
            ui.frame += 7;
            let (next, _) = render(&ui, Some(Page::PlayerStrip), 96);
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
                    ("playing", Some(Page::PlayerStrip)),
                    ("limits", Some(Page::Limits)),
                    ("media", Some(Page::Media)),
                    ("battery", Some(Page::Battery)),
                    ("settings", Some(Page::Settings)),
                    ("providers", Some(Page::Providers)),
                    ("clock", Some(Page::Limits)),
                    ("empty", Some(Page::Limits)),
                ] {
                    let mut ui = if name == "empty" {
                        Ui::default()
                    } else {
                        Ui::demo(NOW)
                    };
                    ui.cfg.light = light;
                    ui.cfg.clock = name == "clock";
                    ui.light_bar = light;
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
                    let background = if light { 0xf6f6f6 } else { 0x202020 };
                    let bytes: Vec<u8> = s
                        .pixels()
                        .iter()
                        .map(|&p| {
                            let alpha = p >> 24;
                            let inv = 255 - alpha;
                            (p & 0xffffff) + blend(0, background, inv as f32 / 255.)
                        })
                        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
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
