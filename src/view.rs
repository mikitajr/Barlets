use crate::{
    canvas::{R, Surface},
    devices::{Connection, DeviceBook, Display, Peripheral, Sample},
    layout::{Widget, Widths},
    media::{Track, Transport},
    model::{Backdrop, BatteryStyle, Density, Effect, Filter, Kind, Priority},
    quota::{Quota, Snapshot},
    storage::Settings,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Strip(Widget),
    Limits,
    Media,
    Battery,
    Settings,
    Notice,
    Speed,
    Mixer,
    Spotify,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tab(Section),
    Microphone,
    Open(Page),
    Close,
    Quit,
    Clock,
    More,
    Refresh(usize),
    ShowProvider(usize),
    NextProviders,
    SelectPriority(Priority),
    QuotaLayout(crate::model::QuotaStyle),
    Control(Transport),
    Seek(u64),
    Star,
    Spotify,
    LikeHere,
    UseLibrary(bool),
    RecordShortcut,
    PasteShortcut,
    DetectShortcut,
    ResetShortcut,
    SpotifyDashboard,
    SpotifyCallback,
    SpotifyLogin,
    Mixer,
    AudioStep(u8),
    ActiveOnly,
    Level(crate::mixer::Id),
    Mute(crate::mixer::Id),
    AudioPage(usize),
    Speed,
    ShowRates,
    Extended(bool),
    RunSpeed,
    StopSpeed,
    SpeedSite,
    SpotifyDisconnect,
    SetFilter(Filter),
    Style(BatteryStyle),
    Light(bool),
    Battery,
    Device(Peripheral),
    EditDevice(Peripheral),
    Rename,
    DefaultName,
    Rank(usize),
    DeviceLow(Option<u8>),
    ApplyDevice,
    CancelDevice,
    Offline,
    Low(u8),
    LowNotice,
    ReleaseNotice,
    NoticeCorner(crate::notice::Corner),
    NoticeDuration(u8),
    TestNotice,
    HideNotice,
    ReadNotice,
    CheckNow,
    Automatic(bool),
    UpdateChecks,
    InstallUpdate,
    OpenRelease,
    Releases,
    GoTo(Section),
    ReadDevices,
    Bluetooth,
    NextDevices,
    Media,
    Ai,
    Motion(Option<Effect>),
    FitTitle,
    Gap(u8),
    ControlGap(u8),
    TitleLimit(u16),
    Simple,
    Artwork,
    Accent(crate::model::Accent),
    Backdrop(Backdrop),
    Density(Widget, Density),
    Preset(crate::layout::Preset),
    Lock,
    Eco,
    RefreshInterval(u16),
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
    pub notice: Option<crate::notice::Notice>,
    pub program: crate::updates::Dashboard,
    pub section: Section,
    pub cfg: Settings,
    pub audio: crate::mixer::Snapshot,
    pub audio_page: usize,
    pub loading_audio: bool,
    pub mic_pending: bool,
    pub speed: crate::speed::State,
    pub light_bar: bool,
    pub track: Track,
    pub timeline: Option<crate::media::Timeline>,
    pub clock_ms: i64,
    pub preview_time: Option<i64>,
    pub reduced: bool,
    pub devices: DeviceBook,
    pub device_draft: Option<crate::devices::DeviceDraft>,
    pub accessories: Vec<crate::devices::bluetooth::Accessory>,
    pub device_page: usize,
    pub probing: bool,
    pub data: Vec<Snapshot>,
    pub clients: Vec<&'static str>,
    pub commands: [bool; 2],
    pub group: usize,
    pub provider_page: usize,
    pub max_height: i32,
    pub max_width: i32,
    pub scroll: i32,
    pub moving: Option<Widget>,
    pub frame: u32,
    pub ambient_frame: u32,
    pub status: String,
    pub refreshing: bool,
    pub has_spotify: bool,
    pub connected: bool,
    pub authorizing: bool,
    pub can_bind: bool,
    pub spotify_notice: String,
    pub recording_shortcut: bool,
    pub detecting_shortcut: bool,
    pub saved: bool,
    pub saving: bool,
    pub demo: bool,
}
mod ambient;
mod cards;
mod chrome;
use chrome::{header_button, window_theme};
mod equipment;
mod limits;
mod mixer;
mod notice;
pub mod sample;
mod settings;
pub use settings::Section;
mod speed;
mod strip;
use crate::canvas::{Color, Mark, blend};
use crate::devices::Battery;
use crate::quota::CLIENTS;
const MAX_BADGES: usize = 4;
const OVERFLOW: i32 = 36;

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
    fn transport(&mut self, track: &Track, rect: R, a: Transport) {
        let enabled = track.allows(track.revision, a);
        let primary = enabled && a == Transport::Toggle && rect.3 >= 40;
        if primary {
            let action = Action::Control(a);
            self.target(rect, action);
            let fill = if self.hover == Some(action) {
                blend(self.t.accent, self.t.ink, 0.22)
            } else {
                self.t.accent
            };
            self.s.fill(rect.inset(-2), 22, fill);
        } else if enabled {
            self.bare(rect, Action::Control(a));
        }
        let color = if primary {
            self.t.contrast
        } else if enabled {
            self.t.ink
        } else {
            self.t.dim
        };
        let cx = (rect.0 + rect.2 / 2) as f32;
        let cy = (rect.1 + rect.3 / 2) as f32;
        let factor = if rect.2 >= 34 { 1.25 } else { 1. };
        let width = 1.35 * factor;
        let mut line = |pts: &[(f32, f32)], w| {
            let mut v = [(0., 0.); 4];
            for (dst, (x, y)) in v.iter_mut().zip(pts) {
                *dst = (cx + x * factor, cy + y * factor);
            }
            self.s.line(&v[..pts.len()], w, color);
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
            program: crate::updates::Dashboard {
                helper: true,
                installed: true,
                record: crate::updates::Record {
                    last: Some(now - 240),
                    status: crate::updates::Check::Release(crate::updates::Version::current()),
                    ..Default::default()
                },
                ..Default::default()
            },
            audio: crate::mixer::Snapshot::example(),
            speed: crate::speed::State::from_history(
                (0..4)
                    .map(|i| crate::speed::Reading {
                        report: crate::speed::Report {
                            down_mbps: 482.25 - i as f64 * 12.6,
                            up_mbps: 256.4 + i as f64 * 6.6,
                            latency_ms: 13.6,
                            jitter_ms: 1.9,
                            bytes: 11700000,
                        },
                        finished: now - 600 - i * 7200,
                    })
                    .collect(),
                now,
            ),
            cfg: Settings {
                fit_title: false,
                control_gap: 4,
                ..Settings::default()
            },
            has_spotify: true,
            timeline: Some(crate::media::Timeline {
                total_ms: 200000,
                at_ms: 106000,
                updated_ms: now * 1000,
                rate_milli: 1000,
                seek: crate::media::SeekRange::new(0, 200000, 0, 200000),
            }),
            clock_ms: now * 1000,
            track: Track {
                source: Some(Kind::Spotify),
                title: "Peach Skies".into(),
                name: "Spotify",
                cover: Some(sample::cover(0)),
                artist: "Luna Arcade".into(),
                playing: true,
                previous: true,
                toggle: true,
                seekable: true,
                next: true,
                revision: 1,
            },
            devices: {
                let mut book = DeviceBook::default();
                book.observe(
                    [
                        Sample {
                            battery: Some(Battery {
                                percent: 84,
                                charging: false,
                            }),
                            ..Sample::status(Connection::Wireless)
                        },
                        Sample::status(Connection::Usb),
                        Sample {
                            battery: Some(Battery {
                                percent: 58,
                                charging: false,
                            }),
                            mv: Some(3829),
                            ..Sample::status(Connection::Wireless)
                        },
                    ],
                    now - 12,
                );
                book
            },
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
            commands: [true; 2],
            ..Self::default()
        }
    }
    /// Only connectors with explicit quota-only commands are eligible for automatic import.
    /// A failed command starts its own cooldown even though the previous snapshot survives.
    pub fn refresh_delays(&self, now: i64, attempts: [i64; 2]) -> [Option<u32>; 2] {
        let every = i64::from(self.cfg.refresh_mins.clamp(10, 1440)) * 60;
        std::array::from_fn(|i| {
            let (id, client) = CLIENTS[i];
            if self.refreshing
                || !self.cfg.ai
                || self.cfg.refresh_mins == 0
                || !self.cfg.provider_visible(id)
                || !self.commands[i]
                || !self.clients.contains(&client)
            {
                return None;
            }
            let capture = self.snapshot(i).map_or(0, |s| s.captured);
            let last = [capture, attempts[i]]
                .into_iter()
                .filter(|v| *v <= now && *v > 0)
                .max();
            Some(last.map_or(0, |v| {
                v.saturating_add(every).saturating_sub(now).max(0) as u32
            }))
        })
    }
    pub fn providers(&self) -> Vec<usize> {
        let mut ids = Vec::new();
        for (i, &(id, name)) in CLIENTS.iter().enumerate() {
            if (i < 6 && self.clients.contains(&name))
                || (id == "kimi" && self.clients.contains(&"Kimi Code"))
                || (id == "grok" && self.clients.contains(&"Grok Build"))
                || self.data.iter().any(|s| s.provider == id)
            {
                ids.push(i);
            }
        }
        ids
    }
    pub fn provider_pages(&self) -> usize {
        self.providers().len().div_ceil(3).max(1)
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
        self.ai_width()
            + if self.cfg.battery {
                self.battery_width()
            } else {
                0
            }
    }
    fn ai_width(&self) -> i32 {
        if !self.cfg.ai {
            return 0;
        }
        let mut providers = self.visible_providers();
        let width: i32 = providers
            .by_ref()
            .take(MAX_BADGES)
            .map(|i| self.badge_width(i))
            .sum();
        width
            + if providers.next().is_some() {
                OVERFLOW
            } else {
                0
            }
    }
    pub fn spotify_track(&self) -> bool {
        self.track.can_select()
    }
    pub fn widths(&self, dpi: u32) -> Widths {
        crate::layout::ALL.map(|part| {
            let enabled = match part {
                Widget::Player => self.cfg.media,
                Widget::Limits => self.ai_width() > 0,
                Widget::Battery => self.battery_width() > 0,
                Widget::Mixer => self.cfg.mixer,
                Widget::Microphone => self.cfg.microphone,
                Widget::Speed => self.cfg.speed,
            };
            if enabled {
                crate::canvas::px(self.size(Some(Page::Strip(part))).0, dpi)
            } else {
                0
            }
        })
    }
    pub fn size(&self, page: Option<Page>) -> (i32, i32) {
        match page {
            None => (self.metrics_width().max(1), 40),
            Some(Page::Strip(Widget::Limits)) => (self.ai_width().max(1), 40),
            Some(Page::Strip(Widget::Battery)) => (self.battery_width().max(1), 40),
            Some(Page::Strip(Widget::Player)) => (self.player_geometry().width, 40),
            Some(Page::Strip(Widget::Mixer)) => (36, 40),
            Some(Page::Strip(Widget::Microphone)) => (34, 40),
            Some(Page::Mixer) => (W, self.mixer_height()),
            Some(Page::Strip(Widget::Speed)) => (self.speed_width(), 40),
            Some(Page::Speed) => (
                W,
                if self.speed.history.len() > 1 {
                    379 + 24 * (self.speed.history.len().min(5) as i32 - 1)
                } else {
                    344
                },
            ),
            Some(Page::Limits) => (self.cfg.quota_style.width(), self.limit_height()),
            Some(Page::Media) => (W, if self.timeline.is_some() { 308 } else { 264 }),
            Some(Page::Spotify) => (
                W,
                if !self.has_spotify {
                    326
                } else if self.connected {
                    406
                } else {
                    492
                },
            ),
            Some(Page::Battery) => (
                W,
                if self.cfg.bluetooth && self.cfg.battery {
                    374
                } else {
                    344
                },
            ),
            Some(Page::Settings) => self.settings_size(),
            Some(Page::Notice) => self
                .notice
                .as_ref()
                .map_or((326, 103), crate::notice::Notice::size),
        }
    }
    pub fn draw(
        &self,
        s: &mut Surface,
        page: Option<Page>,
        now: i64,
        hover: Option<Action>,
    ) -> Hits {
        let strip = matches!(page, None | Some(Page::Strip(_)));
        let t = if strip {
            let mut t = theme(self.light_bar);
            t.accent = self.cfg.accent.rgb(self.light_bar);
            t
        } else {
            window_theme(self.cfg.light)
        };
        // Alpha 1 keeps the transparent area clickable without covering the taskbar material.
        s.clear(if strip { 0x01000000 } else { 0 });
        if strip && self.cfg.backdrop != Backdrop::Plain {
            let (w, h) = self.size(page);
            let ink = if self.cfg.backdrop == Backdrop::Soft {
                t.surface
            } else {
                blend(t.bg, t.accent, 0.17)
            };
            s.fill(R(0, 2, w, h - 4), 9, ink);
        }
        if let Some(Page::Strip(part)) = page
            && self.moving == Some(part)
        {
            let (w, h) = self.size(page);
            s.fill(R(0, 0, w, h), 7, t.raised);
            s.fill(R(w / 2 - 9, 1, 18, 2), 1, t.accent);
        }
        if !strip {
            let (w, h) = self.size(page);
            s.fill(R(0, 0, w, h), 16, t.edge);
            s.fill(R(1, 1, w - 2, h - 2), 15, t.bg);
        }
        let mut p = Paint {
            s,
            t,
            hits: Hits::default(),
            hover,
            now,
        };
        match page {
            None => {
                self.badges(&mut p);
                self.charge(&mut p, self.ai_width());
            }
            Some(Page::Strip(Widget::Limits)) => self.badges(&mut p),
            Some(Page::Strip(Widget::Battery)) => self.charge(&mut p, 0),
            Some(Page::Strip(Widget::Player)) => self.now_playing(&mut p),
            Some(Page::Strip(Widget::Mixer)) => self.mixer_strip(&mut p),
            Some(Page::Strip(Widget::Microphone)) => self.microphone_strip(&mut p),
            Some(Page::Mixer) => self.mixer_card(&mut p),
            Some(Page::Strip(Widget::Speed)) => self.speed_strip(&mut p),
            Some(Page::Speed) => self.speed_card(&mut p),
            Some(Page::Limits) => self.limits(&mut p),
            Some(Page::Battery) => self.device_card(&mut p),
            Some(Page::Settings) => self.options(&mut p),
            Some(Page::Notice) => self.notification(&mut p),
            Some(Page::Media) => self.player(&mut p),
            Some(Page::Spotify) => self.spotify_options(&mut p),
        }
        p.s.finish();
        if page == Some(Page::Strip(Widget::Player)) {
            self.player_effect(p.s, t);
        }
        if let Some(Page::Strip(part @ (Widget::Battery | Widget::Limits))) = page {
            self.decorate(p.s, part, t, now);
        }
        p.hits
    }
    fn art(&self, p: &mut Paint, r: R) {
        if let Some(cover) = &self.track.cover {
            p.s.art(r, cover)
        } else {
            p.s.fill(r, 5, p.t.raised);
            p.s.icon(r, '\u{e8d6}', r.3 / 2, p.t.muted);
        }
    }
    fn star(&self, p: &mut Paint, r: R) {
        if !self.saving && !self.saved {
            p.bare(r, Action::Star);
        }
        if !self.saved {
            let size = if r.3 >= 40 { 22 } else { 17 };
            p.s.mark(
                R(r.0 + (r.2 - size) / 2, r.1 + (r.3 - size) / 2, size, size),
                if self.saving { Mark::Clock } else { Mark::Star },
                p.t.ink,
            );
            return;
        }
        p.s.icon(r, '\u{e735}', if r.3 >= 40 { 18 } else { 15 }, p.t.accent);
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
    fn auto_width_follows_title_alone_clamps_long_titles_and_keeps_actions_clickable() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.fit_title = true;
        ui.cfg.control_gap = 0;
        ui.track.title = "Sky".into();
        let geometry = ui.player_geometry();
        assert!(geometry.width < 200);
        let x = geometry.controls;
        assert!(
            (1..=4).contains(&(x - geometry.text_x - crate::canvas::label_width("Sky", 14, 600)))
        );
        ui.track.artist = "Very long artist ".repeat(10);
        assert_eq!(ui.player_geometry().controls, x);
        ui.cfg.control_gap = 12;
        assert_eq!(ui.player_geometry().controls, x + 12);
        ui.track.title = "Песня одной длинной строкой ".repeat(9);
        let g = ui.player_geometry();
        assert_eq!(g.text_w, 144);
        for dpi in [96, 120, 144, 192] {
            let (_, hits) = render(&ui, Some(Page::Strip(Widget::Player)), dpi);
            assert_eq!(
                hits.hit(g.controls + 10, 20),
                Some(Action::Control(Transport::Previous))
            );
            assert_eq!(
                hits.hit(g.controls - 1, 20),
                Some(Action::Open(Page::Media))
            );
        }
        ui.cfg.fit_title = false;
        ui.track.title = "Sky".into();
        assert_eq!(ui.player_geometry().text_w, 144);
    }
    #[test]
    fn every_density_shrinks_each_widget_but_keeps_details_and_controls() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.fit_title = false;
        let mut prev = [i32::MAX; crate::layout::N];
        for size in [Density::Full, Density::Compact, Density::Mini] {
            ui.cfg.density = [size; 3];
            let widths = ui.widths(96);
            for (i, w) in crate::layout::ALL.into_iter().take(3).enumerate() {
                assert!(widths[i] < prev[i]);
                let (_, hits) = render(&ui, Some(Page::Strip(w)), 96);
                assert_eq!(
                    hits.hit(14, 18),
                    Some(Action::Open([Page::Media, Page::Limits, Page::Battery][i]))
                );
                assert!(
                    hits.0
                        .iter()
                        .all(|(r, _)| r.0 >= 0 && r.0 + r.2 <= widths[i])
                );
                if i == 0 {
                    assert!(
                        hits.0
                            .iter()
                            .any(|(_, a)| *a == Action::Control(Transport::Toggle))
                    )
                }
            }
            prev = widths;
        }
    }
    #[test]
    fn horizontal_light_never_animates_album_edges_or_touches_text() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.effect = Effect::Line;
        let (mut s, _) = render(&ui, Some(Page::Strip(Widget::Player)), 96);
        let before = s.pixels().to_vec();
        let w = s.size().0;
        ui.frame += 25;
        ui.draw_motion(&mut s, None);
        let mut halo = 0;
        let mut wave = 0;
        for (i, (a, b)) in before.iter().zip(s.pixels()).enumerate() {
            if a != b {
                let (x, y) = (i % w, i / w);
                if x < 41 {
                    halo += 1;
                } else {
                    assert!(y >= 33 && x < 192);
                    wave += 1;
                }
            }
        }
        assert!(wave > 50 && halo == 0, "line={wave} border={halo}");
        ui.frame = 120;
        ui.draw_motion(&mut s, None);
        assert!(s.pixels() == before);
    }
    #[test]
    fn device_states_never_invent_levels_and_honour_user_switches() {
        let mut ui = Ui::demo(NOW);
        assert_eq!(
            equipment::level(ui.devices.0[1]),
            ("USB".into(), None, false)
        );
        assert_eq!(equipment::level(ui.devices.0[2]).0, "≈58%");
        assert_eq!(ui.widths(96)[2], 84);
        ui.devices.0[1].sample.battery = Some(Battery {
            percent: 70,
            charging: true,
        });
        assert_eq!(ui.widths(96)[2], 84); // USB is listed only in menus, even if it supplies a level.
        ui.devices.0[2].sample = Sample::status(Connection::NoLink);
        assert_eq!(
            equipment::level(ui.devices.0[2]),
            ("~58%".into(), Some(58), false)
        );
        ui.cfg.show_offline = false;
        assert_eq!(ui.widths(96)[2], 42);
        ui.devices.0[1].sample.connection = Connection::Wireless;
        assert_eq!(ui.widths(96)[2], 84);
        ui.cfg.enabled_devices[1] = false;
        assert_eq!(ui.widths(96)[2], 42);
        ui.cfg.battery = false;
        assert_eq!(ui.widths(96)[2], 0);
    }
    #[test]
    fn charge_modes_have_distinct_pixels_and_valid_sizes() {
        let mut ui = Ui::demo(NOW);
        for dpi in [96, 120, 144, 192] {
            for density in [Density::Full, Density::Compact, Density::Mini] {
                ui.cfg.density[2] = density;
                let mut images = Vec::new();
                for (style, _) in equipment::STYLES {
                    ui.cfg.style = style;
                    let (s, h) = render(&ui, Some(Page::Strip(Widget::Battery)), dpi);
                    assert_eq!(h.hit(10, 12), Some(Action::Open(Page::Battery)));
                    assert!(
                        !images
                            .iter()
                            .any(|img: &Vec<u32>| img.as_slice() == s.pixels()),
                        "{style:?} {dpi} {density:?}"
                    );
                    images.push(s.pixels().to_vec());
                }
            }
        }
    }
    #[test]
    fn bluetooth_requires_an_opt_in_and_never_promotes_wired_devices() {
        let mut ui = Ui::demo(NOW);
        let width = ui.battery_width();
        let card = Some(Page::Battery);
        ui.accessories = (0..5)
            .map(|i| crate::devices::bluetooth::Accessory {
                name: format!("Устройство {i}"),
                percent: i * 20,
            })
            .collect();
        assert_eq!(width, ui.battery_width());
        assert_eq!(ui.device_pages(), 1);
        ui.section = Section::Devices;
        assert!(
            render(&ui, Some(Page::Settings), 96)
                .1
                .0
                .iter()
                .any(|e| e.1 == Action::Bluetooth)
        );
        ui.cfg.bluetooth = true;
        assert_eq!(ui.device_pages(), 3);
        assert_eq!(ui.battery_width(), width + 5 * 42);
        for i in 0..3 {
            ui.device_page = i;
            let (_, hits) = render(&ui, card, 144);
            assert!(hits.0.iter().any(|e| e.1 == Action::NextDevices));
            assert!(
                hits.0
                    .iter()
                    .any(|e| e.1 == Action::Style(BatteryStyle::Under))
            );
        }
        let (strip, _) = render(&ui, Some(Page::Strip(Widget::Battery)), 120);
        assert!(strip.has_sheen());
        ui.cfg.battery = false;
        assert_eq!(ui.battery_width(), 0);
    }
    #[test]
    fn hardware_card_has_three_sources_and_disconnected_devices_can_hide() {
        let mut ui = Ui::demo(NOW);
        assert!(ui.size(Some(Page::Battery)).1 >= 300);
        assert_eq!(Ui::default().widths(96)[2], 0);
        ui.cfg.battery = false;
        assert_eq!(ui.widths(96)[2], 0);
    }
    #[test]
    fn each_strip_has_its_own_frame_and_hit_region() {
        let ui = Ui::demo(NOW);
        let widths = ui.widths(96);
        assert_eq!(widths, [308, 210, 84, 0, 0, 0]);
        for (i, w) in crate::layout::ALL.into_iter().take(3).enumerate() {
            let (s, h) = render(&ui, Some(Page::Strip(w)), 96);
            assert_eq!(s.size(), (widths[i] as usize, 40));
            assert_eq!(
                h.hit(14, 18),
                Some(Action::Open([Page::Media, Page::Limits, Page::Battery][i]))
            );
        }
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
        ui.section = Section::Limits;
        let (_, targets) = render(&ui, Some(Page::Settings), 96);
        assert!(targets.0.iter().any(|(_, a)| *a == Action::ShowProvider(2)));
        ui.cfg.toggle_provider("claude");
        assert_eq!(ui.size(None).0, all);
    }

    #[test]
    fn editor_presence_alone_is_not_a_meter_and_all_imported_clients_fit() {
        let mut ui = Ui {
            clients: vec!["Zed", "Cursor", "GitHub Copilot"],
            ..Default::default()
        };
        assert!(ui.providers().is_empty());
        for &(name, _) in &CLIENTS {
            ui.data.push(Snapshot {
                provider: name.to_owned(),
                captured: NOW,
                rows: vec![Quota {
                    label: "Неделя".into(),
                    percent: Some(67.),
                    reset: Some(NOW + 3500),
                    amount: None,
                }],
            });
        }
        assert!(ui.providers().len() >= 15);
        assert!(ui.ai_width() <= 380);
        let mut seen = Vec::new();
        ui.section = Section::Limits;
        for n in 0..ui.provider_pages() {
            ui.provider_page = n;
            let (_, hits) = render(&ui, Some(Page::Settings), 120);
            assert!(hits.0.iter().any(|e| e.1 == Action::NextProviders));
            for &(r, a) in &hits.0 {
                if let Action::ShowProvider(i) = a {
                    seen.push(i);
                    assert!(r.1 + r.3 < 667);
                }
            }
        }
        assert_eq!(seen, (0..CLIENTS.len()).collect::<Vec<_>>());
        let (_, targets) = render(&ui, Some(Page::Limits), 120);
        assert!(targets.0.iter().any(|e| e.1 == Action::More));
    }
    #[test]
    fn no_fake_clients_and_all_installed_aliases_have_matching_badges() {
        let mut ui = Ui::default();
        assert_eq!(ui.providers(), Vec::<usize>::new());
        assert_eq!(ui.size(None).0, 1);
        ui.clients = vec!["Kimi Code", "Grok Build"];
        assert_eq!(ui.providers(), vec![3, 4]);
        // Discovery is only a hint for the settings screen. No phantom dash in the taskbar.
        assert_eq!(ui.size(None).0, 1);
        assert!(
            render(&ui, None, 96)
                .1
                .0
                .iter()
                .all(|(_, a)| *a != Action::Open(Page::Limits))
        );
    }
    #[test]
    fn ink_is_the_default_and_all_windows_share_one_unbroken_background() {
        let mut ui = Ui::demo(NOW);
        assert_eq!(ui.cfg.quota_style, crate::model::QuotaStyle::Ink);
        for light in [false, true] {
            ui.cfg.light = light;
            let expected = if light { 0xfff9f8f5 } else { 0xff101013 };
            for page in [
                Page::Limits,
                Page::Settings,
                Page::Media,
                Page::Battery,
                Page::Mixer,
                Page::Speed,
                Page::Spotify,
            ] {
                let (s, _) = render(&ui, Some(page), 96);
                let (w, h) = s.size();
                for y in [16, h / 2, h - 24] {
                    let sample_x = if page == Page::Settings { 199 } else { 5 };
                    assert_eq!(s.pixels()[y * w + sample_x], expected, "{page:?} {y}");
                }
                assert_eq!(s.pixels()[0], 0);
            }
        }
    }
    #[test]
    fn one_card_shows_all_providers_and_windows_at_once() {
        let ui = Ui::demo(NOW);
        let empty = Ui::default();
        let card = Some(Page::Limits);
        let (w, h) = ui.size(card);
        assert!(w <= 390 && h <= 490);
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
        let (_, player) = render(&ui, Some(Page::Strip(Widget::Player)), 96);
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
    fn shortcut_is_default_and_web_login_is_optional() {
        let mut ui = Ui::demo(NOW);
        let choices = |ui: &Ui| {
            render(ui, Some(Page::Spotify), 96)
                .1
                .0
                .iter()
                .map(|(_, a)| *a)
                .collect::<Vec<_>>()
        };
        assert!(!ui.cfg.spotify_library);
        assert!(choices(&ui).contains(&Action::RecordShortcut));
        assert!(choices(&ui).contains(&Action::PasteShortcut));
        assert!(choices(&ui).contains(&Action::LikeHere));
        assert!(choices(&ui).contains(&Action::SpotifyLogin));
        ui.track.source = Some(Kind::Browser);
        assert!(!choices(&ui).contains(&Action::LikeHere));
        ui.connected = true;
        assert!(choices(&ui).contains(&Action::SpotifyDisconnect));
        assert!(choices(&ui).contains(&Action::UseLibrary(true)));
        ui.authorizing = true;
        assert!(!choices(&ui).contains(&Action::SpotifyDisconnect));
    }
    #[test]
    fn microphone_only_routes_clicks_to_the_current_capture_endpoint() {
        let mut ui = Ui::demo(NOW);
        let widget = Widget::Microphone;
        assert_eq!(ui.widths(96)[widget as usize], 0);
        ui.cfg.microphone = true;
        let mic = ui.audio.mic.as_ref().unwrap().id;
        assert_eq!(ui.widths(144)[widget as usize], 51);
        let page = Some(Page::Strip(widget));
        let (a, hits) = render(&ui, page, 96);
        assert_eq!(hits.hit(16, 18), Some(Action::Mute(mic)));
        ui.audio.mic.as_mut().unwrap().muted = false;
        let (b, _) = render(&ui, page, 96);
        assert_ne!(a.pixels(), b.pixels());
        ui.audio.mic = None;
        let (_, hits) = render(&ui, page, 96);
        assert!(!hits.0.iter().any(|e| matches!(e.1, Action::Mute(_))));
    }
    #[test]
    fn mixer_is_lazy_and_limits_app_rows_on_short_monitors() {
        let mut ui = Ui::demo(NOW);
        assert_eq!(ui.widths(96)[Widget::Mixer as usize], 0);
        ui.cfg.mixer = true;
        assert!(ui.widths(96)[Widget::Mixer as usize] > 0);
        let (_, strip) = render(&ui, Some(Page::Strip(Widget::Mixer)), 96);
        assert_eq!(strip.hit(14, 15), Some(Action::Open(Page::Mixer)));
        ui.section = Section::Sound;
        let (_, settings) = render(&ui, Some(Page::Settings), 96);
        for a in [
            Action::Mixer,
            Action::ActiveOnly,
            Action::AudioStep(2),
            Action::Open(Page::Mixer),
        ] {
            assert!(settings.0.iter().any(|e| e.1 == a));
        }
        let output = ui.audio.output.as_ref().unwrap().id;
        let mic = ui.audio.mic.as_ref().unwrap().id;
        ui.max_height = 340;
        let page = Some(Page::Mixer);
        let (_, hits) = render(&ui, page, 144);
        assert!(ui.size(page).1 <= 340);
        for action in [
            Action::Level(output),
            Action::Mute(output),
            Action::Mute(mic),
            Action::AudioPage(1),
        ] {
            assert!(hits.0.iter().any(|e| e.1 == action));
        }
        assert!(!hits.0.iter().any(|e| e.1 == Action::Level(mic)));
        assert!(
            hits.0
                .iter()
                .any(|e| e.1 == Action::Level(ui.audio.sessions[0].id))
        );
        ui.audio_page = 1;
        let (_, other) = render(&ui, page, 144);
        assert!(
            !other
                .0
                .iter()
                .any(|e| e.1 == Action::Level(ui.audio.sessions[0].id))
        );
        ui.max_height = 0;
        ui.cfg.active_only = true;
        let (_, active) = render(&ui, page, 96);
        assert!(
            !active
                .0
                .iter()
                .any(|e| e.1 == Action::Level(ui.audio.sessions[3].id))
        );
    }
    #[test]
    fn speed_panel_never_starts_measurements_from_a_draw_or_settings_change() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.speed = true;
        ui.section = Section::Network;
        for dpi in [96, 120, 144] {
            let (_, strip) = render(&ui, Some(Page::Strip(Widget::Speed)), dpi);
            assert_eq!(strip.hit(14, 15), Some(Action::Open(Page::Speed)));
            let (_, panel) = render(&ui, Some(Page::Speed), dpi);
            assert_eq!(panel.hit(170, 267), Some(Action::RunSpeed));
            let (_, prefs) = render(&ui, Some(Page::Settings), dpi);
            assert!(prefs.0.iter().all(|(_, a)| *a != Action::RunSpeed));
            assert!(ui.speed.running.is_none());
            assert!(ui.speed.begin());
            let (_, panel) = render(&ui, Some(Page::Speed), dpi);
            assert_eq!(panel.hit(170, 267), Some(Action::StopSpeed));
            ui.speed.running = None;
        }
    }
    #[test]
    fn settings_can_manage_spotify_without_invoking_a_terminal() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Player;
        let (_, targets) = render(&ui, Some(Page::Settings), 96);
        assert!(targets.0.iter().any(|&(_, a)| a == Action::Spotify));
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
    fn quota_timer_cools_failed_attempts_and_skips_disabled_clients() {
        let mut ui = Ui::demo(NOW);
        assert_eq!(ui.refresh_delays(NOW, [0; 2]), [Some(480), Some(480)]);
        assert_eq!(ui.refresh_delays(NOW + 480, [0; 2]), [Some(0), Some(0)]);
        assert_eq!(
            ui.refresh_delays(NOW + 481, [NOW + 480, 0]),
            [Some(599), Some(0)]
        );
        ui.data.clear();
        ui.cfg.toggle_provider("codex");
        assert_eq!(ui.refresh_delays(NOW, [0; 2]), [None, Some(0)]);
        ui.refreshing = true;
        assert_eq!(ui.refresh_delays(NOW, [0; 2]), [None, None]);
        ui.refreshing = false;
        ui.cfg.refresh_mins = 0;
        assert_eq!(ui.refresh_delays(NOW, [0; 2]), [None, None]);
        ui.cfg.refresh_mins = 10;
        ui.commands = [false; 2];
        assert_eq!(ui.refresh_delays(NOW, [0; 2]), [None, None]);
        ui.commands = [true; 2];
        ui.clients.clear();
        assert_eq!(ui.refresh_delays(NOW, [0; 2]), [None, None]);
    }
    #[test]
    fn settings_can_be_scrolled_at_high_dpi_without_losing_any_target() {
        let mut ui = Ui::demo(NOW);
        ui.max_height = 390;
        for width in [612, 1280] {
            ui.max_width = width;
            let (w, h) = ui.size(Some(Page::Settings));
            assert!(w <= width && h <= ui.max_height);
            let mut required = Vec::new();
            for scroll in (0..=ui.max_scroll()).step_by(300).chain([ui.max_scroll()]) {
                ui.scroll = scroll;
                let (_, hit) = render(&ui, Some(Page::Settings), 120);
                if scroll == 0 {
                    required = hit.0.iter().map(|(_r, a)| *a).collect();
                }
                for &(r, a) in &hit.0 {
                    if r.1 >= 0
                        && r.1 + r.3 <= h
                        && hit.hit(r.0 + r.2 / 2, r.1 + r.3 / 2) == Some(a)
                    {
                        required.retain(|v| *v != a)
                    }
                }
            }
            assert!(required.is_empty(), "{required:?}");
        }
    }
    #[test]
    fn ten_minute_refresh_is_default_and_selectable() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Limits;
        assert_eq!(ui.cfg.refresh_mins, 10);
        let (_, targets) = render(&ui, Some(Page::Settings), 96);
        assert!(
            targets
                .0
                .iter()
                .any(|&(_, a)| a == Action::RefreshInterval(10))
        );
    }
    #[test]
    fn changing_device_order_keeps_wired_devices_off_the_taskbar() {
        let mut ui = Ui::demo(NOW);
        let mut draft = ui.cfg.profiles.edit(Peripheral::Headset);
        draft.rank = 0;
        draft.name.replace("Гарнитура");
        draft.low = Some(30);
        ui.cfg.profiles.apply(draft);
        let visible = ui
            .devices_visible()
            .map(|(d, _, label)| (d.unwrap(), label))
            .collect::<Vec<_>>();
        assert_eq!(
            visible,
            vec![
                (Peripheral::Headset, "Гарнитура"),
                (Peripheral::Mouse, Peripheral::Mouse.label())
            ]
        );
        ui.cfg.enabled_devices[Peripheral::Mouse as usize] = false;
        assert_eq!(ui.devices_visible().count(), 1);
    }

    #[test]
    fn release_state_glyph_stays_inside_the_status_card() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        for (limit, x0) in [(706, 220), (404, 78)] {
            ui.max_width = limit;
            let (s, _) = render(&ui, Some(Page::Settings), 96);
            let pixels = s.pixels();
            let stride = s.size().0;
            let has_light =
                (105..172).any(|y| (x0 + 15..x0 + 51).any(|x| pixels[y * stride + x] & 255 > 135));
            assert!(has_light, "missing card icon at {limit}");
        }
    }
    #[test]
    fn updates_have_one_install_button_only_for_an_installed_available_release() {
        use crate::updates::{Activity, Check, Version};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        ui.program.helper = true;
        ui.program
            .record
            .complete(Check::Release(Version::parse("999.9.9").unwrap()));
        for installed in [true, false] {
            ui.program.installed = installed;
            for activity in [Activity::Idle, Activity::Checking, Activity::Downloading] {
                ui.program.activity = activity;
                for width in [404, 706] {
                    ui.max_width = width;
                    let (_, targets) = render(&ui, Some(Page::Settings), 96);
                    let has = |a| targets.0.iter().any(|e| e.1 == a);
                    assert_eq!(has(Action::CheckNow), activity == Activity::Idle);
                    assert_eq!(
                        has(Action::Automatic(true)),
                        installed && activity != Activity::Downloading
                    );
                    assert_eq!(
                        has(Action::InstallUpdate),
                        installed && activity == Activity::Idle
                    );
                    assert_eq!(
                        has(Action::OpenRelease),
                        !installed && activity == Activity::Idle
                    );
                    assert_eq!(has(Action::UpdateChecks), activity != Activity::Downloading);
                }
            }
        }
        ui.program.helper = false;
        ui.program.activity = Activity::Idle;
        let (_, targets) = render(&ui, Some(Page::Settings), 96);
        assert!(targets.0.iter().all(|e| !matches!(
            e.1,
            Action::InstallUpdate | Action::CheckNow | Action::UpdateChecks
        )));
    }
    #[test]
    fn corner_selectors_and_popup_do_not_share_click_targets() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Alerts;
        ui.notice = Some(crate::notice::Notice::sample());
        for width in [404, 706] {
            ui.max_width = width;
            for dpi in [96, 120, 144, 192] {
                let (_, targets) = render(&ui, Some(Page::Settings), dpi);
                for corner in crate::notice::Corner::ALL {
                    assert!(
                        targets
                            .0
                            .iter()
                            .any(|e| e.1 == Action::NoticeCorner(corner))
                    );
                }
                assert!(targets.0.iter().any(|e| e.1 == Action::TestNotice));
                for control in [Action::LowNotice, Action::ReleaseNotice] {
                    assert_eq!(targets.0.iter().filter(|e| e.1 == control).count(), 1);
                }
                let (_, hits) = render(&ui, Some(Page::Notice), dpi);
                assert_eq!(hits.hit(16, 54), Some(Action::ReadNotice));
                let (w, h) = ui.size(Some(Page::Notice));
                assert!(w <= 356 && h < 155);
                assert_eq!(hits.hit(w - 24, 22), Some(Action::HideNotice));
            }
        }
    }
    #[test]
    fn editor_actions_are_disjoint_at_all_supported_widths() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Devices;
        ui.device_draft = Some(ui.cfg.profiles.edit(Peripheral::Headset));
        for w in [404, 450, 620, 624, 706] {
            ui.max_width = w;
            let (_, targets) = render(&ui, Some(Page::Settings), 144);
            for a in [
                Action::Rename,
                Action::Rank(2),
                Action::DeviceLow(None),
                Action::DeviceLow(Some(30)),
                Action::ApplyDevice,
                Action::CancelDevice,
            ] {
                assert!(targets.0.iter().any(|e| e.1 == a), "missing {a:?}");
            }
            for (i, &(r, a)) in targets.0.iter().enumerate() {
                assert!(r.0 >= 0 && r.0 + r.2 <= w, "{r:?} {w}");
                assert_eq!(targets.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(a));
                for &(s, b) in &targets.0[..i] {
                    assert!(
                        r.0 + r.2 <= s.0
                            || s.0 + s.2 <= r.0
                            || r.1 + r.3 <= s.1
                            || s.1 + s.3 <= r.1,
                        "{r:?} {a:?} overlaps {s:?} {b:?}"
                    );
                }
            }
        }
    }
    #[test]
    fn sidebar_shows_one_section_at_a_time_and_keeps_each_control_reachable() {
        let mut ui = Ui::demo(NOW);
        ui.clients.extend(["Grok Build", "Kimi Code", "DeepSeek"]);
        let page = Some(Page::Settings);
        let mut reachable = Vec::new();
        for width in [1920, 620, 450] {
            ui.max_width = width;
            for section in Section::ALL {
                ui.section = section;
                let (w, h) = ui.size(page);
                assert!(w <= width && w <= 728 && h <= 560, "oversized {w} {h}");
                for dpi in [96, 144] {
                    let (_, targets) = render(&ui, page, dpi);
                    for tab in Section::ALL {
                        assert!(
                            targets.0.iter().any(|entry| entry.1 == Action::Tab(tab)),
                            "{tab:?}"
                        );
                    }
                    assert_eq!(
                        targets.0.iter().any(|e| e.1 == Action::Mixer),
                        section == Section::Sound
                    );
                    assert_eq!(
                        targets.0.iter().any(|e| e.1 == Action::FitTitle),
                        section == Section::Player
                    );
                    for (i, &(r, a)) in targets.0.iter().enumerate() {
                        assert!(
                            r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h,
                            "{section:?} {a:?}: {r:?}"
                        );
                        assert_eq!(targets.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(a));
                        for &(other, b) in &targets.0[..i] {
                            assert!(
                                r.0 + r.2 <= other.0
                                    || other.0 + other.2 <= r.0
                                    || r.1 + r.3 <= other.1
                                    || other.1 + other.3 <= r.1,
                                "{section:?} overlap {r:?} {a:?} {other:?} {b:?}"
                            );
                        }
                        reachable.push(a);
                    }
                }
            }
        }
        let mic = ui.audio.mic.as_ref().unwrap().id;
        for a in [
            Action::SelectPriority(Priority::Weekly),
            Action::ShowProvider(2),
            Action::NextProviders,
            Action::Device(Peripheral::Keyboard),
            Action::EditDevice(Peripheral::Keyboard),
            Action::LowNotice,
            Action::ReleaseNotice,
            Action::Style(BatteryStyle::Under),
            Action::Style(BatteryStyle::Cells),
            Action::SetFilter(Filter::Spotify),
            Action::Quit,
            Action::Mixer,
            Action::Microphone,
            Action::Mute(mic),
            Action::AudioStep(2),
            Action::Speed,
            Action::Extended(false),
            Action::Open(Page::Speed),
            Action::Open(Page::Limits),
            Action::Open(Page::Battery),
            Action::Open(Page::Media),
            Action::Open(Page::Mixer),
            Action::ReadDevices,
            Action::Rescan,
            Action::Tray,
            Action::Eco,
            Action::Light(true),
            Action::Light(false),
        ] {
            assert!(reachable.contains(&a), "{a:?}");
        }
        for layout in crate::model::QuotaStyle::ALL {
            assert!(reachable.contains(&Action::QuotaLayout(layout)));
        }
    }
    #[test]
    fn interactive_targets_are_disjoint_and_keyboard_reachable() {
        for ui in [Ui::demo(NOW), Ui::default()] {
            for page in [
                Some(Page::Limits),
                Some(Page::Media),
                Some(Page::Battery),
                Some(Page::Spotify),
                Some(Page::Speed),
                Some(Page::Mixer),
                Some(Page::Settings),
                None,
            ] {
                let (w, h) = ui.size(page);
                let (_, hits) = render(&ui, page, 144);
                if page.is_none() && ui.metrics_width() == 0 {
                    assert!(hits.0.is_empty());
                    continue;
                }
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
    fn neutral_accent_still_has_visible_movement_on_a_single_battery() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.accent = crate::model::Accent::White;
        ui.cfg.enabled_devices = [true, false, false];
        let page = Some(Page::Strip(Widget::Battery));
        for light in [false, true] {
            ui.light_bar = light;
            for (style, _) in equipment::STYLES {
                ui.cfg.style = style;
                let (mut original, _) = render(&ui, page, 96);
                let before = original.pixels().to_vec();
                original.shimmer(32);
                let peak = before
                    .iter()
                    .zip(original.pixels())
                    .map(|(&a, &b)| {
                        assert_eq!(a >> 24, b >> 24);
                        ((a >> 8) & 255).abs_diff((b >> 8) & 255)
                    })
                    .max()
                    .unwrap_or_default();
                assert!(
                    (14..=92).contains(&peak),
                    "{style:?} light={light}, contrast={peak}"
                );
            }
        }
    }

    #[test]
    fn gentle_effects_reuse_the_mask_and_stop_in_energy_saving_mode() {
        let mut ui = Ui::demo(NOW);
        for dpi in [96, 120, 144, 192] {
            for &(style, _) in &equipment::STYLES {
                ui.cfg.style = style;
                for part in [Widget::Battery, Widget::Limits] {
                    let page = Some(Page::Strip(part));
                    ui.ambient_frame = 0;
                    let (mut original, _) = render(&ui, page, dpi);
                    assert!(original.has_sheen(), "{style:?} {dpi} {part:?}");
                    let before = original.pixels().to_vec();
                    ui.ambient_frame = 23;
                    assert!(original.shimmer(ui.ambient_frame));
                    assert_ne!(before, original.pixels(), "{style:?} {dpi}");
                    assert!(
                        before
                            .iter()
                            .zip(original.pixels())
                            .all(|(&a, &b)| a >> 24 == b >> 24)
                    );
                    let (full, _) = render(&ui, page, dpi);
                    assert!(
                        full.pixels() == original.pixels(),
                        "mismatch {part:?} {style:?} {dpi}"
                    );
                    assert!(!original.shimmer(ui.ambient_frame));
                    assert!(original.shimmer(0));
                    assert!(original.pixels() == before);
                }
            }
        }
        let page = Some(Page::Strip(Widget::Battery));
        ui.cfg.eco = true;
        assert!(!render(&ui, page, 96).0.has_sheen());
        ui.cfg.eco = false;
        ui.reduced = true;
        assert!(!render(&ui, page, 96).0.has_sheen());
        ui.reduced = false;
        ui.devices.0[0].sample = Sample::status(Connection::NoLink);
        ui.devices.0[2].sample = Sample::status(Connection::NoLink);
        assert!(!render(&ui, page, 96).0.has_sheen());
        for s in &mut ui.data {
            s.captured -= 7200;
        }
        assert!(
            !render(&ui, Some(Page::Strip(Widget::Limits)), 96)
                .0
                .has_sheen()
        );
    }
    #[test]
    fn animation_matches_complete_redraw_at_fractional_and_high_dpi() {
        let mut ui = Ui::demo(NOW);
        let page = Some(Page::Strip(Widget::Player));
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
    fn shortcut_star_works_without_a_helper_and_requires_spotify_metadata() {
        let mut ui = Ui::demo(NOW);
        let star = |ui: &Ui| {
            render(ui, Some(Page::Strip(Widget::Player)), 96)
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
        assert!(star(&ui));
        let (_, targets) = render(&ui, Some(Page::Spotify), 96);
        assert!(!targets.0.iter().any(|e| e.1 == Action::SpotifyLogin));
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
    fn progress_bar_is_interactive_only_for_seekable_sessions() {
        let mut ui = Ui::demo(NOW);
        let action = Action::Seek(ui.track.revision);
        let seek = |ui: &Ui| {
            render(ui, Some(Page::Media), 120)
                .1
                .0
                .iter()
                .any(|e| e.1 == action)
        };
        assert!(seek(&ui));
        ui.track.seekable = false;
        assert!(!seek(&ui));
        ui.track.seekable = true;
        ui.timeline.as_mut().unwrap().seek = None;
        assert!(!seek(&ui));
        ui.timeline = None;
        assert!(!seek(&ui));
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
            let (first, _) = render(&ui, Some(Page::Strip(Widget::Player)), 96);
            ui.frame += 7;
            let (next, _) = render(&ui, Some(Page::Strip(Widget::Player)), 96);
            assert_eq!(first.pixels() != next.pixels(), change);
        }
    }

    #[test]
    fn native_limit_variants_keep_all_actions_aligned() {
        let mut ui = Ui::demo(NOW);
        ui.max_height = 494;
        for look in crate::model::QuotaStyle::ALL {
            ui.cfg.quota_style = look;
            for dpi in [96, 144] {
                let (s, hits) = render(&ui, Some(Page::Limits), dpi);
                let (width, height) = ui.size(Some(Page::Limits));
                assert!(height <= ui.max_height);
                assert_eq!(
                    s.size(),
                    (
                        crate::canvas::px(width, dpi) as usize,
                        crate::canvas::px(height, dpi) as usize
                    )
                );
                for a in [
                    Action::Clock,
                    Action::Close,
                    Action::Refresh(usize::MAX),
                    Action::Open(Page::Settings),
                    Action::Refresh(0),
                ] {
                    let &(r, _) = hits.0.iter().find(|item| item.1 == a).unwrap();
                    assert_eq!(hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(a));
                }
                for &(r, _) in &hits.0 {
                    assert!(r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= width && r.1 + r.3 <= height);
                }
                let old = s.pixels().to_vec();
                ui.cfg.clock = !ui.cfg.clock;
                let (clock, _) = render(&ui, Some(Page::Limits), dpi);
                assert_ne!(old, clock.pixels());
            }
        }
    }

    #[test]
    #[ignore = "generate real Rust panel previews, no desktop data"]
    fn export_flyouts() {
        let out = std::path::Path::new("target/previews");
        std::fs::create_dir_all(out).unwrap();
        let mut ui = Ui::demo(NOW);
        // Recreate a two-client install with deterministic test data.
        ui.clients.truncate(2);
        ui.data.truncate(2);
        ui.demo = false;
        for look in crate::model::QuotaStyle::ALL {
            ui.cfg.quota_style = look;
            ui.cfg.light = look == crate::model::QuotaStyle::Paper;
            for dpi in [96, 144] {
                let (s, _) = render(&ui, Some(Page::Limits), dpi);
                let (w, h) = s.size();
                let file =
                    std::fs::File::create(out.join(format!("live-{}-{dpi}.png", look.slug())))
                        .unwrap();
                let mut png = png::Encoder::new(file, w as u32, h as u32);
                png.set_color(png::ColorType::Rgb);
                png.set_depth(png::BitDepth::Eight);
                let bg = if ui.cfg.light { 0xe0e0e0 } else { 0x252629 };
                let bytes: Vec<u8> = s
                    .pixels()
                    .iter()
                    .map(|&v| {
                        let inv = 255 - (v >> 24);
                        (v & 0xffffff) + blend(0, bg, inv as f32 / 255.)
                    })
                    .flat_map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8])
                    .collect();
                png.write_header()
                    .unwrap()
                    .write_image_data(&bytes)
                    .unwrap();
            }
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
                    ("playing", Some(Page::Strip(Widget::Player))),
                    ("limits", Some(Page::Limits)),
                    ("media", Some(Page::Media)),
                    ("spotify", Some(Page::Spotify)),
                    ("speed", Some(Page::Speed)),
                    ("mixer", Some(Page::Mixer)),
                    ("battery", Some(Page::Battery)),
                    ("settings", Some(Page::Settings)),
                    ("settings-player", Some(Page::Settings)),
                    ("settings-devices", Some(Page::Settings)),
                    ("settings-edit", Some(Page::Settings)),
                    ("settings-edit-narrow", Some(Page::Settings)),
                    ("settings-limits", Some(Page::Settings)),
                    ("settings-sound", Some(Page::Settings)),
                    ("settings-network", Some(Page::Settings)),
                    ("settings-alerts", Some(Page::Settings)),
                    ("settings-updates", Some(Page::Settings)),
                    ("settings-update-narrow", Some(Page::Settings)),
                    ("settings-update-portable", Some(Page::Settings)),
                    ("toast-update", Some(Page::Notice)),
                    ("toast", Some(Page::Notice)),
                    ("settings-narrow", Some(Page::Settings)),
                    ("mic", Some(Page::Strip(Widget::Microphone))),
                    ("clock", Some(Page::Limits)),
                    ("empty", Some(Page::Limits)),
                ] {
                    let mut ui = if name == "empty" {
                        Ui::default()
                    } else {
                        Ui::demo(NOW)
                    };
                    ui.cfg.light = light;
                    ui.section = match name {
                        "settings-player" => Section::Player,
                        "settings-devices" => Section::Devices,
                        "settings-edit" | "settings-edit-narrow" => {
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            let mut draft = ui.cfg.profiles.edit(Peripheral::Headset);
                            draft.name.replace("Наушники");
                            draft.rank = 0;
                            draft.low = Some(30);
                            ui.device_draft = Some(draft);
                            Section::Devices
                        }
                        "settings-limits" => Section::Limits,
                        "settings-sound" => Section::Sound,
                        "settings-network" => Section::Network,
                        "settings-alerts" => Section::Alerts,
                        "settings-updates" | "settings-update-narrow" | "toast-update" => {
                            let ver = crate::updates::Version::parse("0.2.0").unwrap();
                            ui.program
                                .record
                                .complete(crate::updates::Check::Release(ver));
                            if name == "settings-update-narrow" {
                                ui.max_width = 404;
                            }
                            if name == "toast-update" {
                                ui.notice = Some(crate::notice::Notice::Update {
                                    version: ver.to_string(),
                                });
                            }
                            Section::App
                        }
                        "settings-update-portable" => {
                            ui.program.installed = false;
                            ui.program.record.status = crate::updates::Check::Unpublished;
                            Section::App
                        }
                        "toast" => {
                            ui.notice = Some(crate::notice::Notice::sample());
                            Section::Alerts
                        }
                        "settings-narrow" => {
                            ui.max_width = 450;
                            Section::Devices
                        }
                        _ => Section::General,
                    };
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
