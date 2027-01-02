use crate::{
    canvas::{R, Surface},
    devices::{Connection, DeviceBook, Peripheral, Sample},
    layout::{Widget, Widths},
    media::{Track, Transport},
    model::{BatteryStyle, Density, Effect, Kind, Priority},
    quota::{Quota, Snapshot},
    shortcut::{HotkeyAction, Recording},
    storage::{DeviceFamily, DeviceGlyph, Settings},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Strip(Widget),
    Limits,
    Media,
    Battery,
    Settings,
    Notice,
    Downloads,
    Speed,
    Mixer,
    Brightness,
    Timers,
    System,
}
impl Page {
    pub fn tool(self) -> Option<Widget> {
        match self {
            Self::Brightness => Some(Widget::Brightness),
            Self::Timers => Some(Widget::Timers),
            Self::System => Some(Widget::System),
            Self::Strip(w @ (Widget::Brightness | Widget::Timers | Widget::System)) => Some(w),
            _ => None,
        }
    }

    pub fn can_pin(self) -> bool {
        !matches!(self, Self::Strip(_) | Self::Notice | Self::Settings)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tab(Section),
    Pin,
    ShowTools,
    Tool(Widget),
    Smart(Widget, crate::visibility::Mode),
    Threshold(crate::visibility::Threshold),
    Profile(crate::workspaces::Profile),
    TransferSettings(crate::workspaces::Transfer),
    ControlsLeft(bool),
    Brightness(crate::brightness::Command),
    Daylight(crate::brightness::schedule::Edit),
    System(crate::system_monitor::Command),
    Time(crate::timers::Command),
    EditClock(Option<crate::timers::Field>),
    LapPage(i8),
    SubmitClock(bool),
    Insight(crate::insights::Command),
    Detail(Detail),
    Route(Widget, crate::screens::Route),
    ToggleScreen(Widget, usize),
    ScreenPage(usize),
    NoticeDisplay(usize),
    AllPrimary,
    IdentifyScreens,
    NoticeScreen(crate::screens::NoticeScreen),
    Tune(crate::charge::Change),
    Microphone,
    RecordHotkey(HotkeyAction),
    ClearHotkey(HotkeyAction),
    ToggleHotkey(HotkeyAction),
    Open(Page),
    Back,
    Close,
    Clock,
    More,
    Refresh(usize),
    ShowProvider(usize),
    Account(AccountAction),
    NextProviders,
    SelectPriority(Priority),
    QuotaLayout(crate::model::QuotaStyle),
    OpenPlayer(u64),
    PlayerControl(u64, Transport),
    Control(Transport),
    Seek(u64),
    CopyTrack(u64),
    Mixer,
    Speaker,
    AudioStep(u8),
    ActiveOnly,
    Level(crate::mixer::Id),
    Mute(crate::mixer::Id),
    AudioPage(usize),
    Outputs(bool),
    OutputPage(usize),
    UseOutput(crate::mixer::Id),
    SoundSettings,
    Download(DownloadAction),
    Downloads,
    Speed,
    SpeedView(crate::storage::SpeedView),
    Extended(bool),
    RunSpeed,
    StopSpeed,
    SpeedSite,
    SpeedPage(usize),
    AllSources,
    LanguageMenu,
    Language(crate::i18n::Language),
    Source(crate::music::Source),
    RefreshMusic,
    MusicPage(usize),
    MultiplePlayers,
    MediaProgress,
    Theme(crate::model::Appearance),
    Battery,
    Device(Peripheral),
    ExtraDevice(u64),
    EditDevice(Peripheral),
    EditExtraDevice(u64),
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
    Automatic,
    UpdateChecks,
    InstallUpdate,
    DeferUpdate,
    OpenRelease,
    Releases,
    GoTo(Section),
    WidgetSettings(Widget),
    ReadDevices,
    Bluetooth,
    BluetoothDevice(u64),
    NextDevices,
    Media,
    Ai,
    Motion(Option<Effect>),
    FitTitle,
    PlayerArtist,
    PlayerTitle,
    ControlGap(u8),
    HoverDelay(u16),
    TitleLimit(u16),
    MediaButton(crate::storage::MediaButton),
    Artwork,
    Accent(crate::model::Accent),
    LevelColors(bool),
    PanelScale(Density),
    ThinIcons(bool),
    DeviceGlyph(DeviceFamily, DeviceGlyph),
    ResetDeviceGlyph(DeviceFamily),
    StyleFor(Widget),
    WidgetStyle(crate::storage::WidgetChange),
    DownloadIcon(crate::storage::DownloadIcon),
    MixerIcon(crate::storage::MixerIcon),
    SpeedIcon(crate::storage::SpeedIcon),
    Lock,
    RefreshInterval(u16),
    Rescan,
}
#[derive(Clone, Debug, Default)]
pub struct Hits(
    pub Vec<(R, Action)>,
    Vec<selector::Rail>,
    Option<u32>,
    Vec<(R, Glance)>,
    // The full-size player has anonymous transport actions. Remember which
    // session actually produced those pixels, even between two repaints.
    Option<u64>,
    // The toolbar is drawn first. Preserve scrolled controls for keyboard
    // navigation, but never let a pointer event pass through the toolbar.
    Option<(usize, i32)>,
);
impl Hits {
    pub fn first_visible_y(&self, index: usize) -> i32 {
        self.5
            .map_or(0, |(count, height)| if index < count { 0 } else { height })
    }
    /// A cell emits its open region first and then its own transport buttons.
    /// Their physical order can be reversed. Route using the painted regions,
    /// even if the session list has changed since that frame.
    pub fn wheel_player(&self, x: i32) -> Option<u64> {
        self.4.or_else(|| {
            let mut session = None;
            for &(r, action) in &self.0 {
                match action {
                    Action::OpenPlayer(id) => session = Some(id),
                    Action::PlayerControl(..) => {}
                    _ => continue,
                }
                if (r.0..r.0 + r.2).contains(&x) {
                    return session;
                }
            }
            None
        })
    }
    pub fn contains(&self, action: Action) -> bool {
        self.0.iter().any(|(_, a)| *a == action)
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<Action> {
        let visible = match self.5 {
            Some((count, height)) if y < height => &self.0[..count],
            _ => self.0.as_slice(),
        };
        visible.iter().find(|(r, _)| r.hit(x, y)).map(|(_, a)| *a)
    }
}
/// Temporary output of a wheel gesture. None means no unique audio target.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlayerLevel {
    pub session: u64,
    pub level: Option<u8>,
    pub phase: u8,
}

/// Short-lived feedback for a specific published track. Playback clocks,
/// audio levels and command validation still use the real session state.
#[derive(Clone, Copy, Debug)]
pub struct TransportFeedback {
    /// Revision currently painted, even if Windows only changed capabilities.
    pub revision: u64,
    /// Revision on the wire, used together with the issue time on rejection.
    pub sent_revision: u64,
    pub command: Transport,
    pub issued: std::time::Instant,
    pub playing: bool,
}

#[derive(Default)]
pub struct Ui {
    pub slide: Option<Slide>,
    pub pinned: bool,
    pub mic_recent: bool,
    pub brightness: crate::brightness::State,
    pub brightness_display: usize,
    pub daylight: Option<Box<crate::brightness::schedule::Editor>>,
    pub timers: crate::timers::State,
    pub time_entry: Option<crate::timers::Entry>,
    pub lap_page: usize,
    pub system: crate::system_monitor::State,
    pub insights: crate::insights::State,
    pub profile_file: crate::workspaces::FileState,
    pub can_undo_import: bool,
    pub displays: Vec<crate::screens::Display>,
    pub screen_page: usize,
    /// Runtime-only diagnostics for taskbars that could not honour a route.
    pub screen_fallback: [bool; crate::layout::N],
    pub screen_no_room: [bool; crate::layout::N],
    pub language_menu: bool,
    pub download: crate::download::State,
    pub download_editing: bool,
    pub download_panel: downloads::DownloadPanel,
    pub gap_preview: Option<u8>,
    pub slider_focused: bool,
    pub hover_preview: Option<u8>,
    pub notice: Option<crate::notice::Notice>,
    pub program: crate::updates::Dashboard,
    pub defer_install: bool,
    pub section: Section,
    pub detail: Detail,
    pub can_back: bool,
    pub cfg: Settings,
    pub audio: crate::mixer::Snapshot,
    pub master_level: Option<u8>,
    /// A short transition local to the mixer on the display in use.
    pub master_phase: Option<u8>,
    pub player_level: Option<PlayerLevel>,
    pub player_peaks: [Option<u8>; crate::music::MAX_SESSIONS],
    pub player_motion: PlayerMotion,
    pub audio_page: usize,
    pub outputs: Option<OutputMenu>,
    pub loading_audio: bool,
    pub mic_pending: MicPending,
    pub speaker_pending: MicPending,
    pub key_unavailable: [bool; HotkeyAction::ALL.len()],
    pub recording: Option<Recording>,
    pub key_press: Option<(HotkeyAction, std::time::Instant)>,
    pub key_conflict: Option<HotkeyAction>,
    pub speed: crate::speed::State,
    pub traffic: Option<crate::traffic::Rates>,
    pub speed_page: usize,
    pub light_bar: bool,
    pub track: Track,
    pub transport_feedback: Vec<TransportFeedback>,
    /// Ordered group for a multi-session strip. A single player uses track alone.
    pub players: Vec<(Track, Option<crate::media::Timeline>)>,
    pub inventory: crate::music::Inventory,
    pub sessions: crate::music::Sources,
    pub music_page: usize,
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
    pub accounts: AccountPanel,
    pub max_height: i32,
    pub max_width: i32,
    pub scroll: i32,
    pub moving: Option<Widget>,
    pub frame: u32,
    pub ambient_frame: u32,
    pub status: String,
    pub refreshing: bool,
    pub refreshes: refresh::Refreshes,
    pub demo: bool,
}
mod ambient;
mod brightness;
mod cards;
mod chrome;
#[cfg(test)]
mod conditional_tests;
mod refresh;
mod system_monitor;
mod timers;
#[cfg(test)]
mod tools_tests;
mod track_fade;
#[cfg(test)]
mod viewport_tests;
use chrome::{header_button, window_theme};
mod downloads;
pub use downloads::DownloadAction;
mod badges;
mod equipment;
mod glance;
pub use glance::Glance;
mod icons;
mod indicators;
mod levels;
mod limits;
mod mixer;
mod widget_style;
pub use mixer::{MicPending, OutputMenu};
mod notice;
mod player_motion;
mod players;
pub use player_motion::PlayerMotion;
mod quota_pick;
pub mod sample;
mod selector;
pub use selector::Slide;
mod settings;
pub use settings::{ACCOUNT_ROWS, AccountAction, AccountEdit, AccountPanel, Detail, Section};
mod speed;
mod strip;
use crate::canvas::{Color, Mark, blend};
use crate::devices::Battery;
use crate::quota::{CLIENTS, caption};
const MAX_BADGES: usize = 4;
const PROVIDERS_PER_PAGE: usize = 5;
const OVERFLOW: i32 = 36;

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
    levels: Option<levels::Palette>,
    warning: Color,
    contrast: Color,
}
fn theme(light: bool) -> Theme {
    if light {
        Theme {
            levels: None,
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
            levels: None,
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
    slide: Option<Slide>,
    hover: Option<Action>,
    cfg: &'a Settings,
    weight_sample: DeviceFamily,
    now: i64,
}
impl Paint<'_> {
    fn wake_after(&mut self, area: R, ms: u32) {
        // Header actions are painted before the scroll clip is installed.
        // A body control covered by that header should not animate beneath it.
        let top = self.hits.first_visible_y(self.hits.0.len());
        if area.1 + area.3 > top && crate::canvas::px(area.1, self.s.dpi) < self.s.size().1 as i32 {
            self.hits.2 = Some(self.hits.2.map_or(ms, |prev| prev.min(ms)));
        }
    }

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
    fn transport_hover(&mut self, rect: R) {
        let cx = rect.0 + rect.2 / 2;
        let cy = rect.1 + rect.3 / 2;
        let half = (rect.2 / 2 - 1).clamp(9, 12);
        self.s.fill(
            R(cx - half, cy - half, half * 2, half * 2),
            half / 2 + 1,
            self.t.raised,
        );
    }
    fn transport(&mut self, ui: &Ui, track: &Track, rect: R, a: Transport) {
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
            let action = Action::Control(a);
            if rect.3 >= 40 {
                self.bare(rect, action);
            } else {
                self.target(rect, action);
                if self.hover == Some(action) {
                    self.transport_hover(rect);
                }
            }
        }
        let color = if primary {
            self.t.contrast
        } else if enabled {
            self.t.ink
        } else {
            self.t.dim
        };
        self.control_icon(ui, track, rect, a, color);
    }

    fn control_icon(&mut self, ui: &Ui, track: &Track, rect: R, action: Transport, color: Color) {
        let feedback = ui
            .transport_feedback
            .iter()
            .find(|f| f.revision == track.revision && f.command == action);
        let mut ink = color;
        if feedback.is_some() && matches!(action, Transport::Previous | Transport::Next) {
            let r = ((rect.2.min(rect.3) - 2) / 2).clamp(8, 14);
            self.s.fill(
                R(
                    rect.0 + rect.2 / 2 - r,
                    rect.1 + rect.3 / 2 - r,
                    r * 2,
                    r * 2,
                ),
                r * 2 / 3,
                self.t.accent,
            );
            ink = self.t.contrast;
        }
        self.transport_glyph(rect, action, ui.visual_playing(track), ink);
    }

    fn transport_glyph(
        &mut self,
        rect: R,
        a: Transport,
        playing: bool,
        color: crate::canvas::Color,
    ) {
        let cx = (rect.0 + rect.2 / 2) as f32;
        let cy = (rect.1 + rect.3 / 2) as f32;
        let factor = match rect.2 {
            34.. => 1.25,
            ..=20 => 0.88,
            _ => 1.,
        };
        let weight = self.s.icon_weight();
        let width = 1.35 * factor * weight;
        let mut line = |pts: &[(f32, f32)], w| {
            let mut v = [(0., 0.); 4];
            for (dst, (x, y)) in v.iter_mut().zip(pts) {
                *dst = (cx + x * factor, cy + y * factor);
            }
            self.s.line(&v[..pts.len()], w, color);
        };
        if a == Transport::Toggle && playing {
            for x in [-2.7, 2.7] {
                line(&[(x, -5.), (x, 5.)], 2.65 * factor * weight.sqrt())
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
            profile: None,
            provider: id.into(),
            captured: now - 120,
            rows,
        };
        Self {
            demo: true,
            mic_recent: true,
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
                        trace: crate::speed::Trace::from_samples([
                            &[
                                42.,
                                67.,
                                165. + i as f64 * 27.,
                                333.,
                                298. - i as f64 * 34.,
                                459.,
                                482.,
                            ],
                            &[29., 48., 143., 119. + i as f64 * 12., 193., 256.],
                        ]),
                        report: crate::speed::Report {
                            down_mbps: 482.25 - i as f64 * 12.6,
                            up_mbps: 256.4 + i as f64 * 6.6,
                            latency_ms: 13.6,
                            jitter_ms: 1.9 + i as f64 * 0.7,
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
            inventory: crate::music::Inventory {
                installed: crate::music::Sources::example().apps(),
                ..Default::default()
            },
            sessions: crate::music::Sources::default(),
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
                audio_app: Some(crate::mixer::App::Native(crate::music::Player::Spotify)),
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
                session_id: 1,
                item_id: 1,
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
                        Sample {
                            product: Some(crate::devices::Product::Rainy75),
                            ..Sample::status(Connection::Usb)
                        },
                        Sample {
                            product: Some(crate::devices::Product::CloudCoreWireless),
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
            // A manual import for another account cannot delay the active CLI.
            let capture = self
                .provider_snapshots(i)
                .find(|s| self.profile_can_refresh(i, Some(s)))
                .map_or(0, |s| s.captured);
            let last = [capture, attempts[i]]
                .into_iter()
                .filter(|v| *v <= now && *v > 0)
                .max();
            Some(last.map_or(0, |v| {
                v.saturating_add(every).saturating_sub(now).max(0) as u32
            }))
        })
    }
    fn provider_ids(&self) -> impl Iterator<Item = usize> + '_ {
        (0..CLIENTS.len()).filter(|&i| {
            let (id, name) = CLIENTS[i];
            (i < 6 && self.clients.contains(&name))
                || (id == "kimi" && self.clients.contains(&"Kimi Code"))
                || (id == "grok" && self.clients.contains(&"Grok Build"))
                || self.snapshot(i).is_some()
        })
    }
    pub fn providers(&self) -> Vec<usize> {
        self.provider_ids().collect()
    }
    pub fn provider_pages(&self) -> usize {
        self.provider_ids()
            .count()
            .div_ceil(PROVIDERS_PER_PAGE)
            .max(1)
    }
    fn snapshot(&self, i: usize) -> Option<&Snapshot> {
        self.data.iter().find(|s| s.provider == CLIENTS[i].0)
    }
    fn provider_snapshots(&self, i: usize) -> impl Iterator<Item = &Snapshot> {
        self.data.iter().enumerate().filter_map(move |(n, s)| {
            if s.provider != CLIENTS[i].0 {
                return None;
            }
            // Existing data can contain duplicate anonymous snapshots.
            let key = s.profile.as_ref().map(|p| p.id.as_str());
            (!self.data[..n].iter().any(|other| {
                s.provider == other.provider && other.profile.as_ref().map(|p| p.id.as_str()) == key
            }))
            .then_some(s)
        })
    }

    fn profile_number(&self, snapshot: &Snapshot) -> Option<usize> {
        let i = CLIENTS
            .iter()
            .position(|&(id, _)| id == snapshot.provider)?;
        let key = snapshot.profile.as_ref().map(|p| p.id.as_str());
        let mut rank = 1;
        let mut total = 0;
        let mut assigned = 0;
        let fixed = snapshot.profile.as_ref().and_then(|p| p.local_number());
        for other in self.provider_snapshots(i) {
            total += 1;
            if let Some(n) = other.profile.as_ref().and_then(|p| p.local_number()) {
                assigned = assigned.max(n);
            } else if other.profile_id() < key {
                rank += 1;
            }
        }
        (total > 1).then_some(fixed.unwrap_or(assigned + rank))
    }

    fn reading_age(s: &Snapshot, now: i64) -> String {
        match now.saturating_sub(s.captured).max(0) / 60 {
            0 => crate::tr!(quota_now).into(),
            minutes @ 1..=59 => crate::tr!(quota_age, minutes = minutes),
            minutes @ 60..=1439 => crate::tr!(quota_age_hours, n = minutes / 60),
            minutes => crate::tr!(quota_age_days, n = minutes / 1440),
        }
    }

    fn profile_label<'a>(&'a self, s: &'a Snapshot) -> Option<&'a str> {
        let name = self.cfg.accounts.label(s)?;
        let profile = s.profile.as_ref()?;
        (profile.local_number().is_none() || name != profile.label).then_some(name)
    }

    fn profile_can_refresh(&self, i: usize, snapshot: Option<&Snapshot>) -> bool {
        if self.commands.get(i) != Some(&true) {
            return false;
        }
        match snapshot.and_then(|s| s.profile.as_ref()) {
            Some(p) => p.active,
            None => !self.data.iter().any(|s| {
                s.provider == CLIENTS[i].0 && s.profile.as_ref().is_some_and(|p| p.active)
            }),
        }
    }

    fn ordered(snapshot: &Snapshot) -> Vec<&Quota> {
        let mut rows: Vec<_> = snapshot.rows.iter().collect();
        rows.sort_by_key(|row| quota_pick::period_rank(row));
        rows
    }
    #[cfg(test)]
    fn badge(&self, provider: usize, now: i64) -> Option<&Quota> {
        quota_pick::badge(self.snapshot(provider)?, self.cfg.priority, now)
    }
    fn visible_snapshots(&self) -> impl Iterator<Item = (usize, &Snapshot)> + '_ {
        (0..CLIENTS.len())
            .filter(|&i| self.cfg.provider_visible(CLIENTS[i].0))
            .flat_map(|i| self.provider_snapshots(i).map(move |s| (i, s)))
            .filter(|(_, s)| self.cfg.accounts.visible(s))
    }
    #[cfg(test)]
    fn visible_providers(&self) -> impl Iterator<Item = usize> + '_ {
        self.visible_snapshots().map(|(i, _)| i)
    }
    pub fn metrics_width(&self) -> i32 {
        self.ai_width()
            + if self.cfg.battery {
                self.battery_width()
            } else {
                0
            }
    }
    /// Measure enabled strips once in DIPs, then project the same advances to
    /// either display. An empty strip occupies no slot on either taskbar.
    pub fn strip_widths(&self) -> Widths {
        crate::layout::ALL.map(|part| match part {
            Widget::Limits => self.ai_width(),
            Widget::Battery => self.battery_width(),
            w if !self.should_show(w) => 0,
            _ => self.size(Some(Page::Strip(part))).0,
        })
    }
    pub fn widths(&self, dpi: u32) -> Widths {
        self.strip_widths().map(|w| crate::canvas::px(w, dpi))
    }
    /// Keep a generous pointer target even when the visible glyph is small.
    fn icon_rect(area: R, density: Density, regular: i32) -> R {
        let side = regular - if density == Density::Mini { 4 } else { 0 };
        R(
            area.0 + (area.2 - side) / 2,
            area.1 + (area.3 - side) / 2,
            side,
            side,
        )
    }
    fn icon_strip_width(&self, widget: Widget) -> i32 {
        if self.cfg.widget_size(widget) == Density::Mini {
            28
        } else if matches!(widget, Widget::Microphone | Widget::Speaker) {
            34
        } else {
            36
        }
    }
    pub fn size(&self, page: Option<Page>) -> (i32, i32) {
        match page {
            None => (self.metrics_width().max(1), 40),
            Some(Page::Strip(Widget::Limits)) => (self.ai_width().max(1), 40),
            Some(Page::Strip(Widget::Battery)) => (self.battery_width().max(1), 40),
            Some(Page::Strip(Widget::Player)) if self.players.len() > 1 => {
                (self.group_widths()[0], 40)
            }
            Some(Page::Strip(Widget::Player)) => (self.player_geometry().width, 40),
            Some(Page::Strip(
                w @ (Widget::Mixer | Widget::Speaker | Widget::Microphone | Widget::Brightness),
            )) => (self.level_width(w, self.cfg.icons.widgets.reading(w)), 40),
            Some(Page::Strip(Widget::Downloads)) => (self.icon_strip_width(Widget::Downloads), 40),
            Some(Page::Brightness) => (W, self.brightness_height()),
            Some(Page::Strip(Widget::Timers)) => (self.timers_width(), 40),
            Some(Page::Timers) => (W, self.timers_height()),
            Some(Page::Strip(Widget::System)) => (self.system_width(), 40),
            Some(Page::System) => (W, self.system_height()),
            Some(Page::Mixer) => (W, self.mixer_height()),
            Some(Page::Downloads) => (W, self.download_height()),
            Some(Page::Strip(Widget::Speed)) => (self.speed_width(), 40),
            Some(Page::Speed) => (W, self.speed_height()),
            Some(Page::Limits) => (self.cfg.quota_style.width(), self.limit_height()),
            Some(Page::Media) => (W, if self.timeline.is_some() { 308 } else { 264 }),
            Some(Page::Battery) => (W, self.device_card_height()),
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
        s.set_thin_icons(self.cfg.thin_icons);
        let strip = matches!(page, None | Some(Page::Strip(_)));
        let mut t = if strip {
            let mut t = theme(self.light_bar);
            t.accent = self.cfg.accent.rgb(self.light_bar);
            t
        } else {
            window_theme(self.cfg.light)
        };
        if self.cfg.level_colors {
            t.levels = Some(levels::Palette::new(if strip {
                self.light_bar
            } else {
                self.cfg.light
            }));
        }
        if strip {
            // Alpha 1 keeps the transparent area clickable without covering the taskbar material.
            s.begin_strip();
            if let Some(Page::Strip(part)) = page
                && self.moving == Some(part)
            {
                let (w, _) = self.size(page);
                s.fill(R(w / 2 - 9, 1, 18, 2), 1, t.accent);
            }
        } else {
            let (w, h) = self.size(page);
            let rail = (page == Some(Page::Settings))
                .then(|| (settings::sidebar_width(w), blend(t.bg, t.surface, 0.64)));
            s.begin_panel(w, h, t.edge, t.bg, rail);
        }
        let mut p = Paint {
            s,
            t,
            hits: Hits::default(),
            slide: self
                .slide
                .filter(|v| !strip && !self.reduced && v.running()),
            hover,
            cfg: &self.cfg,
            weight_sample: match self.detail {
                Detail::DeviceIcons(family, _) => family,
                _ => DeviceFamily::Mouse,
            },
            now,
        };
        match page {
            None => {
                let x = self.badges(&mut p, false);
                self.charge(&mut p, x);
            }
            Some(Page::Strip(Widget::Limits)) => {
                self.badges(&mut p, true);
            }
            Some(Page::Strip(Widget::Battery)) => self.charge(&mut p, 0),
            Some(Page::Strip(Widget::Player)) => self.now_playing(&mut p),
            Some(Page::Strip(Widget::Mixer)) => self.mixer_strip(&mut p),
            Some(Page::Strip(Widget::Speaker)) => self.speaker_strip(&mut p),
            Some(Page::Strip(Widget::Microphone)) => self.microphone_strip(&mut p),
            Some(Page::Strip(Widget::Brightness)) => self.brightness_strip(&mut p),
            Some(Page::Brightness) => self.brightness_card(&mut p),
            Some(Page::Strip(Widget::Timers)) => self.timers_strip(&mut p),
            Some(Page::Timers) => self.timers_card(&mut p),
            Some(Page::Strip(Widget::System)) => self.system_strip(&mut p),
            Some(Page::System) => self.system_card(&mut p),
            Some(Page::Mixer) => self.mixer_card(&mut p),
            Some(Page::Strip(Widget::Downloads)) => self.download_strip(&mut p),
            Some(Page::Downloads) => self.download_card(&mut p),
            Some(Page::Strip(Widget::Speed)) => self.speed_strip(&mut p),
            Some(Page::Speed) => self.speed_card(&mut p),
            Some(Page::Limits) => self.limits(&mut p),
            Some(Page::Battery) => self.device_card(&mut p),
            Some(Page::Settings) => self.options(&mut p),
            Some(Page::Notice) => self.notification(&mut p),
            Some(Page::Media) => self.player(&mut p),
        }
        if let Some(card) = page.filter(|v| v.can_pin()) {
            let width = if card == Page::Limits {
                self.cfg.quota_style.width()
            } else {
                W
            };
            let outputs = card == Page::Mixer && self.outputs.is_some();
            let x = width - if outputs { 40 } else { 74 };
            let y =
                if card == Page::Limits && self.cfg.quota_style == crate::model::QuotaStyle::Grid {
                    7
                } else {
                    9
                };
            let target = R(x, y, 32, 32);
            p.target(target, Action::Pin);
            let ink = if self.pinned {
                p.s.fill(target.inset(2), 10, t.ink);
                t.contrast
            } else {
                if hover == Some(Action::Pin) {
                    p.s.fill(target.inset(2), 10, t.raised);
                }
                t.muted
            };
            p.s.mark(
                target.inset(7),
                if self.pinned { Mark::Pinned } else { Mark::Pin },
                ink,
            );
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

    fn paint_player_level(&self, p: &mut Paint, track: &Track, r: R) {
        if let Some(level) = self.player_level
            && level.session == track.session_id
            && level.phase > 0
        {
            p.s.cover_meter(r, level.level, level.phase);
        }
    }
    pub(super) fn brand_for(track: &Track) -> Option<crate::music::Player> {
        match track.source? {
            Kind::Browser => Some(crate::music::Player::Browser),
            _ => crate::music::Player::from_label(track.name),
        }
    }
    pub(super) fn paint_player_brand(
        &self,
        s: &mut Surface,
        r: R,
        player: crate::music::Player,
        browser_name: Option<&str>,
        light: bool,
    ) {
        if player == crate::music::Player::Browser
            && let Some(icon) = self.inventory.browser_icon_for(browser_name)
        {
            s.premultiplied(r, icon.side, &icon.pixels);
        } else {
            s.player_brand(r, player, light);
        }
    }
    // One policy covers the card, grouped strips, settings sample and all
    // effect layers. A user's cover can include private photos or filenames.
    fn track_art<'a>(&self, track: &'a Track) -> Option<&'a std::sync::Arc<Vec<u8>>> {
        track.cover.as_ref().filter(|_| !self.cfg.private_view())
    }
    fn art_for(&self, track: &Track, p: &mut Paint, r: R, light: bool) {
        if let Some(cover) = self.track_art(track) {
            p.s.art(r, cover)
        } else {
            p.s.fill(r, (r.3 / 5).clamp(4, 14), p.t.raised);
            let glyph = r.inset((r.3 / 6).max(2));
            if let Some(player) = Self::brand_for(track) {
                self.paint_player_brand(p.s, glyph, player, Some(track.name), light);
            } else {
                p.s.mark(glyph, Mark::Music, p.t.muted);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1798538400;
    pub(super) fn render(ui: &Ui, page: Option<Page>, dpi: u32) -> (Surface, Hits) {
        let (w, h) = ui.size(page);
        let mut s = Surface::new(w, h, dpi).unwrap();
        let hits = ui.draw(&mut s, page, NOW, None);
        (s, hits)
    }
    #[test]
    fn copy_track_belongs_to_the_visible_revision_and_needs_a_real_title() {
        let mut ui = Ui::demo(NOW);
        let hit = |ui: &Ui, y| render(ui, Some(Page::Media), 120).1.hit(40, y);
        assert_eq!(hit(&ui, 195), Some(Action::CopyTrack(1)));
        assert_eq!(
            ui.track_credit(1).as_deref(),
            Some("Luna Arcade — Peach Skies")
        );
        ui.track.revision = 2;
        assert_eq!(ui.track_credit(1), None);
        ui.timeline = None;
        ui.track.artist = " \n ".into();
        ui.track.title = "  A \r\nB\tC \0".into();
        assert_eq!(hit(&ui, 151), Some(Action::CopyTrack(2)));
        assert_eq!(ui.track_credit(2).as_deref(), Some("A B C"));
        ui.track.title = "\t \n".into();
        assert_eq!(ui.track_credit(2), None);
        assert_eq!(hit(&ui, 151), None);
        ui.track.title = "Last played".into();
        ui.track.source = None;
        assert_eq!(ui.track_credit(2), None);
        assert_eq!(hit(&ui, 151), None);
    }

    #[test]
    fn music_brand_is_visible_in_both_themes_with_or_without_artwork() {
        let mut ui = Ui::demo(NOW);
        for dpi in [96, 120, 144, 192] {
            for light in [false, true] {
                ui.cfg.light = light;
                ui.light_bar = light;
                let green = |s: &Surface, r: R| {
                    let r = r.scaled(dpi);
                    let w = s.size().0;
                    let colored = s
                        .pixels()
                        .chunks_exact(w)
                        .skip(r.top as usize)
                        .take((r.bottom - r.top) as usize)
                        .flat_map(|line| &line[r.left as usize..r.right as usize])
                        .filter(|&&c| {
                            let g = c >> 8 & 255;
                            g > (c >> 16 & 255) + 55 && g > (c & 255) + 30
                        })
                        .count();
                    assert!(
                        colored > 28,
                        "dpi {dpi}, light {light}, y={} colored={colored}",
                        r.top
                    );
                };
                let (card, _) = render(&ui, Some(Page::Media), dpi);
                green(&card, R(17, 10, 26, 28));
                let (mixer, _) = render(&ui, Some(Page::Mixer), dpi);
                green(&mixer, R(23, 211, 34, 32));
                let art = ui.track.cover.take();
                let (strip, _) = render(&ui, Some(Page::Strip(Widget::Player)), dpi);
                green(&strip, ui.player_geometry().art);
                let (card, _) = render(&ui, Some(Page::Media), dpi);
                green(&card, R(19, 53, 72, 72));
                ui.track.cover = art;
            }
        }
    }

    #[test]
    fn one_logical_layout_matches_all_mixed_dpi_strip_sizes() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.fit_title = true;
        ui.cfg.mixer = true;
        ui.cfg.speaker = true;
        ui.cfg.microphone = true;
        ui.cfg.speed = true;
        ui.cfg.timers = true;
        ui.cfg.system = true;
        ui.cfg.brightness = true;
        for live in [false, true] {
            ui.cfg.live_traffic = live;
            let logical = ui.strip_widths();
            for dpi in [96, 120, 144, 168, 192] {
                let pixels = ui.widths(dpi);
                for part in crate::layout::ALL {
                    let i = part as usize;
                    assert_eq!((logical[i], 40), ui.size(Some(Page::Strip(part))));
                    assert_eq!(pixels[i], crate::canvas::px(logical[i], dpi));
                }
            }
        }
        ui.cfg.media = false;
        ui.cfg.mixer = false;
        ui.cfg.speaker = false;
        ui.cfg.microphone = false;
        ui.cfg.ai = false;
        ui.cfg.battery = false;
        ui.cfg.speed = false;
        ui.cfg.downloads = false;
        ui.cfg.timers = false;
        ui.cfg.system = false;
        ui.cfg.brightness = false;
        assert_eq!(ui.strip_widths(), [0; crate::layout::N]);
    }
    #[test]
    fn fixed_lengths_ignore_custom_gap_and_hide_the_control() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Player;
        ui.detail = Detail::PlayerLook;
        ui.cfg.fit_title = false;
        ui.cfg.control_gap = 0;
        let width = ui.player_geometry().controls;
        ui.cfg.control_gap = 32;
        assert_eq!(ui.player_geometry().controls, width);
        for dpi in [96, 120, 144, 192] {
            for fit in [false, true] {
                ui.cfg.fit_title = fit;
                let list = disjoint_controls(&ui, dpi);
                let gaps = list
                    .0
                    .iter()
                    .filter(|(_, a)| matches!(a, Action::ControlGap(_)))
                    .count();
                assert_eq!(gaps, usize::from(fit));
            }
        }
    }

    #[test]
    fn auto_width_fits_the_longer_visible_line_and_leaves_ten_percent_before_actions() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.fit_title = true;
        ui.cfg.controls_left = false;
        ui.cfg.control_gap = 0;
        for (title, artist) in [
            ("Конец", "Платина"),
            ("Sky", "Северный ветер"),
            ("Возвращение", "S"),
            ("Я", ""),
            ("", "Долгий путь"),
        ] {
            ui.track.title = title.into();
            ui.track.artist = artist.into();
            let title = crate::canvas::label_width(
                if title.is_empty() {
                    "Медиа"
                } else {
                    title
                },
                14,
                600,
            );
            let artist = crate::canvas::label_width(
                if artist.is_empty() {
                    ui.track.name
                } else {
                    artist
                },
                12,
                500,
            );
            let g = ui.player_geometry();
            assert_eq!(g.text_w, (title.max(artist) + 2).max(12));
            assert_eq!(g.controls - g.text_x - g.text_w, (g.text_w + 9) / 10);
            ui.cfg.control_gap = 12;
            assert_eq!(ui.player_geometry().controls, g.controls + 12);
            ui.cfg.control_gap = 0;
        }
        ui.track.title = "Sky".into();
        ui.cfg.density[Widget::Player as usize] = Density::Compact;
        let x = ui.player_geometry().controls;
        ui.track.artist = "Very long artist ".repeat(10);
        assert_eq!(ui.player_geometry().controls, x);
        ui.cfg.density[Widget::Player as usize] = Density::Mini;
        assert_eq!(ui.player_geometry().text_w, 0);
        ui.cfg.density[Widget::Player as usize] = Density::Full;
        assert_eq!(ui.player_geometry().text_w, 144);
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
    fn dynamic_artist_and_title_have_the_same_pixels_as_a_wide_text_box() {
        let page = Some(Page::Strip(Widget::Player));
        let mut ui = Ui::demo(NOW);
        ui.cfg.control_gap = 0;
        ui.cfg.controls_left = false;
        ui.cfg.motion = false;
        for (title, artist) in [
            ("Конец", "Платина"),
            ("А", "Северный ветер"),
            ("Море", ""),
            ("Возвращение", "S"),
        ] {
            ui.track.title = title.into();
            ui.track.artist = artist.into();
            for dpi in [96, 120, 144, 168, 192] {
                ui.cfg.fit_title = true;
                let g = ui.player_geometry();
                let (fit, _) = render(&ui, page, dpi);
                ui.cfg.fit_title = false;
                let (wide, _) = render(&ui, page, dpi);
                let from = crate::canvas::px(g.text_x, dpi) as usize;
                let to = crate::canvas::px(g.controls, dpi) as usize;
                for (a, b) in fit
                    .pixels()
                    .chunks_exact(fit.size().0)
                    .zip(wide.pixels().chunks_exact(wide.size().0))
                {
                    assert_eq!(&a[from..to], &b[from..to], "{title}/{artist} at {dpi} dpi");
                }
            }
        }
    }
    #[test]
    fn regular_and_thin_redraw_existing_widgets_with_the_same_targets() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.speed = true;
        ui.cfg.show_rates = false;
        ui.cfg.live_traffic = false;
        ui.cfg.downloads = true;
        ui.cfg.mixer = true;
        ui.cfg.speaker = true;
        ui.cfg.microphone = true;
        ui.reduced = true;
        for widget in [
            Widget::Mixer,
            Widget::Speaker,
            Widget::Microphone,
            Widget::Speed,
            Widget::Downloads,
            Widget::Player,
            Widget::Battery,
            Widget::Limits,
        ] {
            let page = Some(Page::Strip(widget));
            for dpi in [96, 120, 144, 192] {
                ui.cfg.thin_icons = true;
                let (mut surface, hits) = render(&ui, page, dpi);
                let before = surface.pixels().to_vec();
                ui.cfg.thin_icons = false;
                let after = ui.draw(&mut surface, page, NOW, None);
                assert_eq!(hits.0, after.0);
                let coverage =
                    |pixels: &[u32]| pixels.iter().map(|p| u64::from(p >> 24)).sum::<u64>();
                assert!(
                    coverage(surface.pixels()) > coverage(&before),
                    "{widget:?} at {dpi}"
                );
                ui.cfg.thin_icons = true;
                ui.draw(&mut surface, page, NOW, None);
                assert_eq!(surface.pixels(), before);
            }
        }
    }

    #[test]
    fn mini_icons_shrink_the_visible_mark_without_sacrificing_the_hit_target() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.speed = true;
        ui.cfg.show_rates = false;
        ui.cfg.live_traffic = false;
        ui.cfg.downloads = true;
        ui.cfg.mixer = true;
        ui.cfg.speaker = true;
        ui.cfg.microphone = true;
        for widget in [
            Widget::Mixer,
            Widget::Speaker,
            Widget::Microphone,
            Widget::Speed,
            Widget::Downloads,
        ] {
            for dpi in [96, 144, 192] {
                let mut previous = usize::MAX;
                for mode in [Density::Full, Density::Mini] {
                    ui.cfg.set_widget_size(widget, mode);
                    let (surface, hits) = render(&ui, Some(Page::Strip(widget)), dpi);
                    let width = ui.icon_strip_width(widget);
                    assert!(width >= 28);
                    assert!(hits.0.iter().any(|(rect, _)| *rect == R(0, 0, width, 40)));
                    let ink = surface.pixels().iter().filter(|p| **p >> 24 > 48).count();
                    assert!(
                        ink > 6 && ink < previous,
                        "{widget:?} {dpi} {mode:?} ink {ink}, previous {previous}"
                    );
                    previous = ink;
                }
            }
        }
    }

    #[test]
    fn every_supported_size_shrinks_its_widget_but_keeps_details_and_controls() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.fit_title = false;
        let mut prev = [i32::MAX; crate::layout::N];
        for size in [Density::Full, Density::Compact, Density::Mini] {
            ui.cfg.density = [size; 3];
            let widths = ui.widths(96);
            for (i, w) in crate::layout::ALL.into_iter().take(3).enumerate() {
                if w == Widget::Limits && size == Density::Compact {
                    // A legacy or injected Compact is displayed as Full.
                    assert_eq!(widths[i], prev[i]);
                } else {
                    assert!(widths[i] < prev[i], "{w:?} {size:?}");
                }
                let (_, hits) = render(&ui, Some(Page::Strip(w)), 96);
                assert_eq!(
                    hits.hit(
                        if w == Widget::Player {
                            ui.player_geometry().art.0 + 10
                        } else {
                            14
                        },
                        18
                    ),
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
    fn actual_devices_only_after_inventory_even_with_cached_levels_and_offline_enabled() {
        let mut ui = Ui {
            section: Section::Devices,
            ..Ui::default()
        };
        ui.cfg.show_offline = true;
        let rows = |ui: &Ui| {
            let hits = disjoint_controls(ui, 120);
            assert!(hits.0.iter().any(|e| e.1 == Action::ReadDevices));
            hits.0
                .into_iter()
                .filter_map(|(_, a)| match a {
                    Action::EditDevice(d) => Some(d),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(rows(&ui).is_empty());
        ui.devices = crate::devices::DeviceBook::from_history(Ui::demo(NOW).devices.history(), NOW);
        for connection in [Connection::Absent, Connection::Unavailable] {
            ui.devices.observe([Sample::status(connection); 3], NOW);
            assert!(rows(&ui).is_empty());
            assert_eq!(ui.battery_width(), 0);
            assert_eq!(ui.device_pages(), 1);
        }
        let mut samples = [Sample::default(); 3];
        samples[1] = Sample::status(Connection::Usb);
        ui.devices.observe(samples, NOW);
        assert_eq!(rows(&ui), [Peripheral::Keyboard]);
        assert_eq!(ui.battery_width(), 0);
        ui.cfg.enabled_devices[1] = false;
        assert_eq!(rows(&ui), [Peripheral::Keyboard]);
        ui.devices.observe([Sample::default(); 3], NOW);
        assert!(rows(&ui).is_empty());
    }
    #[test]
    fn actual_devices_bluetooth_starts_at_first_card_without_phantom_hid_pages() {
        let mut ui = Ui::default();
        for n in 1..=4 {
            ui.accessories.push(crate::devices::bluetooth::Accessory {
                key: n,
                name: format!("BT {n}"),
                percent: 64,
            });
            assert_eq!(ui.device_pages(), if n > 3 { 2 } else { 1 });
            let (card, hits) = render(&ui, Some(Page::Battery), 96);
            assert_eq!(hits.0.iter().any(|e| e.1 == Action::NextDevices), n > 3);
            if n == 1 {
                assert!(card.size().1 < 300);
            }
        }
        ui.cfg.toggle_bluetooth_device(1);
        assert_eq!(ui.device_pages(), 1);
    }
    #[test]
    fn disabled_and_hidden_devices_keep_a_path_back_to_their_controls() {
        let mut ui = Ui {
            section: Section::Devices,
            ..Ui::default()
        };
        ui.cfg.battery = false;
        for detail in [Detail::Main, Detail::Bluetooth] {
            ui.detail = detail;
            let controls = disjoint_controls(&ui, 144);
            assert!(
                controls
                    .0
                    .iter()
                    .any(|e| e.1 == Action::GoTo(Section::Panel))
            );
        }
        ui.cfg.battery = true;
        ui.accessories.push(crate::devices::bluetooth::Accessory {
            key: 42,
            name: "Synthetic".into(),
            percent: 64,
        });
        ui.cfg.toggle_bluetooth_device(42);
        assert!(ui.devices_visible().next().is_none());
        assert_ne!(ui.inventory_status(), crate::tr!(cfg_no_equipment));
        let (_, hits) = render(&ui, Some(Page::Battery), 144);
        assert!(
            hits.0
                .iter()
                .any(|e| e.1 == Action::Detail(Detail::Bluetooth))
        );
    }
    #[test]
    fn taskbar_ai_weight_also_changes_the_logo_without_moving_the_caption() {
        use crate::charge::{Change, Weight};
        let mut ui = Ui::demo(NOW);
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        ui.data[0].rows[0].percent = Some(63.);
        ui.cfg
            .adjust_limit(None, Change::Style(BatteryStyle::Number));
        let page = Some(Page::Strip(Widget::Limits));
        for mode in [Density::Full, Density::Mini] {
            ui.cfg.adjust_limit(None, Change::Size(mode));
            for (dpi, light) in [(96, false), (120, true), (144, false), (192, true)] {
                ui.light_bar = light;
                let width = ui.size(page).0;
                let rect = indicators::Gauge::limit(ui.cfg.limit_look(None))
                    .tile(R(0, 0, width, 40))
                    .icon
                    .scaled(dpi);
                let mass = [Weight::Fine, Weight::Regular, Weight::Bold].map(|weight| {
                    ui.cfg.adjust_limit(None, Change::Weight(weight));
                    assert_eq!(width, ui.size(page).0);
                    let surface = render(&ui, page, dpi).0;
                    let mut sum = 0;
                    for row in surface
                        .pixels()
                        .chunks_exact(surface.size().0)
                        .take(rect.bottom as usize)
                        .skip(rect.top as usize)
                    {
                        for pixel in &row[rect.left as usize..rect.right as usize] {
                            sum += pixel >> 24;
                        }
                    }
                    sum
                });
                assert!(
                    mass[0] < mass[1] && mass[1] < mass[2],
                    "{mode:?} at {dpi} DPI, logo alpha coverage {mass:?}"
                );
            }
        }
    }
    #[test]
    fn actual_limit_weights_change_the_taskbar_at_every_density() {
        use crate::charge::{Change, Space, Weight};
        let mut ui = Ui::demo(NOW);
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        ui.data[0].rows[0].percent = Some(63.);
        let page = Some(Page::Strip(Widget::Limits));
        let mut same = Vec::new();
        for mode in [Density::Full, Density::Mini] {
            ui.cfg.adjust_limit(None, Change::Size(mode));
            ui.cfg.adjust_limit(None, Change::Space(Space::Tight));
            for style in indicators::STYLES {
                ui.cfg.adjust_limit(None, Change::Style(style));
                for (dpi, light) in [(96, false), (144, true)] {
                    ui.light_bar = light;
                    let mut pixels = |weight| {
                        ui.cfg.adjust_limit(None, Change::Weight(weight));
                        render(&ui, page, dpi).0.pixels().to_vec()
                    };
                    let (fine, regular, bold) = (
                        pixels(Weight::Fine),
                        pixels(Weight::Regular),
                        pixels(Weight::Bold),
                    );
                    if fine == regular || regular == bold || fine == bold {
                        same.push((style, mode, dpi));
                    }
                }
            }
        }
        assert!(
            same.is_empty(),
            "indistinguishable taskbar weights: {same:?}"
        );
    }
    #[test]
    fn device_states_never_invent_levels_and_honour_user_switches() {
        let mut ui = Ui::demo(NOW);
        let keyboard = equipment::charge_at(ui.devices.0[1], NOW);
        assert_eq!(keyboard.caption(), "USB");
        assert_eq!(keyboard.percent, None);
        assert!(!keyboard.bright());
        assert_eq!(equipment::charge_at(ui.devices.0[2], NOW).caption(), "≈58%");
        assert_eq!(ui.widths(96)[2], 84); // USB without a battery reading stays menu-only.
        ui.devices.0[1].sample.battery = Some(Battery {
            percent: 70,
            charging: true,
        });
        assert_eq!(ui.widths(96)[2], 126); // USB charging with a live level shows on the taskbar.
        ui.devices.0[2].sample = Sample::status(Connection::NoLink);
        let sleeping = equipment::charge_at(ui.devices.0[2], NOW);
        assert_eq!(sleeping.caption(), "≈58%");
        assert!(sleeping.bright());
        let stale = equipment::charge_at(ui.devices.0[2], NOW + 3600);
        assert_eq!(stale.caption(), "~58%");
        assert_eq!(stale.percent, Some(58));
        assert!(!stale.bright());
        ui.cfg.show_offline = false;
        assert_eq!(ui.widths(96)[2], 84);
        ui.devices.0[1].sample.connection = Connection::Wireless;
        assert_eq!(ui.widths(96)[2], 84);
        ui.cfg.enabled_devices[1] = false;
        assert_eq!(ui.widths(96)[2], 42);
        ui.cfg.battery = false;
        assert_eq!(ui.widths(96)[2], 0);
    }
    pub(super) fn disjoint_controls(ui: &Ui, dpi: u32) -> Hits {
        let page = Some(Page::Settings);
        let (w, visible) = ui.size(page);
        // Off-screen controls are in the keyboard order. The viewport suite
        // separately scrolls through the canvas and clicks each visible row.
        let h = visible + ui.max_scroll();
        let (_, targets) = render(ui, page, dpi);
        for (i, &(r, a)) in targets.0.iter().enumerate() {
            assert!(
                r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h,
                "off screen {a:?}: {r:?}"
            );
            assert_eq!(targets.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(a));
            for &(other, b) in &targets.0[..i] {
                assert!(
                    r.0 + r.2 <= other.0
                        || other.0 + other.2 <= r.0
                        || r.1 + r.3 <= other.1
                        || other.1 + other.3 <= r.1,
                    "overlap {a:?} {r:?} / {b:?} {other:?}"
                );
            }
        }
        targets
    }
    #[test]
    fn theme_icons_allow_direct_choice_in_both_window_widths() {
        use crate::model::Appearance::{Dark, Light, System};
        let mut ui = Ui::demo(NOW);
        for width in [404, 706] {
            ui.max_width = width;
            for active in [Dark, Light, System] {
                ui.section = Section::General;
                ui.cfg.set_appearance(active, false);
                let hits = disjoint_controls(&ui, 144);
                for theme in [Dark, Light, System] {
                    let action = Action::Theme(theme);
                    let rect = hits
                        .0
                        .iter()
                        .find(|(_, a)| *a == action)
                        .expect("all themes have a dedicated icon")
                        .0;
                    assert!(rect.2 >= 30 && rect.3 >= 30);
                    assert_eq!(
                        hits.hit(rect.0 + rect.2 / 2, rect.1 + rect.3 / 2),
                        Some(action)
                    );
                }
            }
        }
    }
    #[test]
    fn switch_motion_is_local_reversible_and_respects_reduced_motion() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Panel;
        let page = Some(Page::Settings);
        for dpi in [96, 120, 144, 192] {
            ui.slide = None;
            ui.reduced = false;
            ui.cfg.locked = false;
            let (_, hits) = render(&ui, page, dpi);
            let mut slide = hits.slide(Action::Lock, None).expect("switch has a thumb");
            let r = hits.0.iter().find(|e| e.1 == Action::Lock).unwrap().0;
            let rail = R(r.0 + r.2 - 38, r.1, 38, r.3).scaled(dpi);
            ui.cfg.locked = true;
            ui.slide = Some(slide);
            let (mut s, active) = render(&ui, page, dpi);
            let first = s.pixels().to_vec();
            assert!(slide.advance(67));
            let reverse = active.slide(Action::Lock, Some(slide)).unwrap();
            assert_eq!(reverse.thumb(), slide.thumb());
            assert!(s.step_selector(slide.thumb()));
            let w = s.size().0;
            let mut changed = 0usize;
            for (i, (a, b)) in s.pixels().iter().zip(&first).enumerate() {
                if a != b {
                    changed += 1;
                    assert!((rail.left..rail.right).contains(&((i % w) as i32)));
                    assert!((rail.top..rail.bottom).contains(&((i / w) as i32)));
                }
            }
            assert!(changed > 30);
            assert!(!slide.advance(200));
            assert!(s.step_selector(slide.thumb()));
            ui.slide = None;
            let (rest, _) = render(&ui, page, dpi);
            assert!(s.pixels() == rest.pixels(), "no jump at end, {dpi}");
            {
                ui.reduced = true;
                ui.slide = Some(reverse);
                let (mut static_frame, _) = render(&ui, page, dpi);
                assert!(!static_frame.step_selector(reverse.thumb()));
            }
        }
    }

    #[test]
    fn selector_motion_is_continuous_bounded_and_only_changes_one_row() {
        let mut ui = Ui::demo(NOW);
        ui.reduced = false;
        ui.section = Section::Player;
        ui.detail = Detail::PlayerLook;
        ui.cfg.title_limit = 96;
        let page = Some(Page::Settings);
        for dpi in [96, 120, 144, 192] {
            ui.cfg.title_limit = 96;
            ui.slide = None;
            let (_, hits) = render(&ui, page, dpi);
            let start = Action::TitleLimit(96);
            let goal = Action::TitleLimit(200);
            assert!(hits.slide(start, None).is_none());
            assert!(hits.slide(Action::Close, None).is_none());
            let mut slide = hits.slide(goal, None).unwrap();
            let from = slide.thumb();
            let (top, bottom) = {
                let r = hits.0.iter().find(|e| e.1 == goal).unwrap().0.scaled(dpi);
                (r.top as usize, r.bottom as usize)
            };
            ui.cfg.title_limit = 200;
            ui.slide = Some(slide);
            let (mut s, active) = render(&ui, page, dpi);
            let (w, h) = s.size();
            let original = s.pixels().to_vec();
            assert!(slide.advance(67));
            let mid = slide.thumb();
            assert!(mid.0 > from.0);
            let reverse = active.slide(start, Some(slide)).unwrap();
            assert_eq!(reverse.thumb(), mid);
            assert!(s.step_selector(slide.thumb()));
            let after = s.pixels().to_vec();
            assert_ne!(original, after);
            for y in 0..h {
                if y < top || y >= bottom {
                    assert_eq!(&after[y * w..(y + 1) * w], &original[y * w..(y + 1) * w]);
                }
            }
            assert!(!slide.advance(200));
            assert!(slide.thumb().0 > mid.0);
            ui.slide = Some(slide);
            let resting = render(&ui, page, dpi).0;
            ui.slide = None;
            assert_eq!(resting.pixels(), render(&ui, page, dpi).0.pixels());
        }
    }
    #[test]
    fn selector_respects_windows_motion_preference() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Player;
        ui.detail = Detail::PlayerLook;
        ui.cfg.title_limit = 96;
        let page = Some(Page::Settings);
        let (_, hits) = render(&ui, page, 96);
        ui.cfg.title_limit = 200;
        let expected = render(&ui, page, 96).0;
        ui.slide = Some(hits.slide(Action::TitleLimit(200), None).unwrap());
        {
            ui.reduced = true;
            let (mut s, _) = render(&ui, page, 96);
            assert_eq!(s.pixels(), expected.pixels());
            assert!(!s.step_selector(ui.slide.unwrap().thumb()));
        }
    }
    #[test]
    fn taskbar_surface_has_no_backplate_even_during_a_drag() {
        let mut ui = Ui::demo(NOW);
        let page = Some(Page::Strip(Widget::Battery));
        for moving in [None, Some(Widget::Battery)] {
            ui.moving = moving;
            let (s, _) = render(&ui, page, 96);
            let (w, h) = s.size();
            for y in 4..h - 4 {
                assert_eq!(s.pixels()[w * y + 1], 0x01000000);
            }
        }
    }
    #[test]
    fn screen_routing_panel_has_every_choice_including_disabled_widgets() {
        use crate::screens::{NoticeScreen, Route};
        let mut ui = Ui::demo(NOW);
        ui.detail = Detail::Screens;
        for width in [404, 474, 623, 624, 706] {
            ui.max_width = width;
            for dpi in [96, 144] {
                let targets = disjoint_controls(&ui, dpi);
                let has = |a| targets.0.iter().any(|e| e.1 == a);
                for w in crate::layout::ALL {
                    for route in [Route::Primary, Route::Secondary, Route::Both] {
                        assert!(has(Action::Route(w, route)));
                    }
                }
                for target in [
                    NoticeScreen::Primary,
                    NoticeScreen::Secondary,
                    NoticeScreen::Cursor,
                ] {
                    assert!(has(Action::NoticeScreen(target)));
                }
                assert!(has(Action::AllPrimary));
                assert!(has(Action::Detail(Detail::Main)));
            }
        }
    }
    #[test]
    fn only_installed_or_connected_sources_have_controls() {
        use crate::music::{Player::*, Source, Sources};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Player;
        ui.inventory = Default::default();
        ui.sessions = Sources::default();
        ui.track = Default::default();
        let spot = Source::app(Spotify);
        let browser = Source::app(Browser);
        ui.inventory.installed.include(spot);
        ui.sessions.include(spot);
        ui.sessions.include(browser);
        for width in [404, 474, 623, 624, 706] {
            ui.max_width = width;
            for dpi in [96, 144] {
                ui.detail = Detail::Music;
                let list = disjoint_controls(&ui, dpi);
                let items: Vec<_> = list
                    .0
                    .iter()
                    .filter_map(|&(_, a)| {
                        if let Action::Source(v) = a {
                            Some(v)
                        } else {
                            None
                        }
                    })
                    .collect();
                assert_eq!(items, vec![spot, browser]);
                for action in [Action::RefreshMusic, Action::AllSources] {
                    assert!(list.0.iter().any(|e| e.1 == action), "{action:?}");
                }
            }
        }
        ui.detail = Detail::Music;
        ui.inventory.installed = Sources::example().apps();
        for player in [Vlc, Screenbox, Foobar, Deezer, Winamp, MediaPlayer, Tidal] {
            ui.inventory.installed.include(Source::app(player));
        }
        let mut all = Vec::new();
        for page in 0..ui.music_pages() {
            ui.music_page = page;
            for (_, a) in disjoint_controls(&ui, 120).0 {
                if let Action::Source(s) = a {
                    assert!(!all.contains(&s));
                    all.push(s);
                }
            }
        }
        assert_eq!(all, ui.music_sources().iter().collect::<Vec<_>>());
    }
    #[test]
    fn panel_owns_visibility_and_appearance_and_devices_link_to_the_same_gallery() {
        let mut ui = Ui::demo(NOW);
        let battery = Action::Detail(Detail::Battery(crate::charge::Scope::Common));
        ui.cfg.speed = true;
        ui.cfg.microphone = true;
        ui.cfg.mixer = true;
        for width in [404, 623, 624, 706] {
            ui.max_width = width;
            ui.section = Section::Panel;
            let targets = disjoint_controls(&ui, 120);
            for size in [Density::Full, Density::Compact, Density::Mini] {
                assert_eq!(
                    targets
                        .0
                        .iter()
                        .filter(|e| e.1 == Action::PanelScale(size))
                        .count(),
                    usize::from(size != Density::Compact),
                    "{size:?}"
                );
            }
            for a in [
                Action::Media,
                Action::Battery,
                Action::Ai,
                Action::Speaker,
                Action::Microphone,
                Action::Mixer,
                Action::Downloads,
                Action::Speed,
                Action::Lock,
                Action::Detail(Detail::Screens),
            ] {
                assert!(targets.0.iter().any(|e| e.1 == a), "{a:?}");
            }
            assert!(targets.contains(Action::WidgetSettings(Widget::Battery)));
            assert!(!targets.contains(battery));
            ui.section = Section::Devices;
            assert!(disjoint_controls(&ui, 120).contains(battery));
            ui.section = Section::Appearance;
            let controls = disjoint_controls(&ui, 120);
            assert!(controls.0.iter().any(|e| e.1 == battery));
            assert!(
                controls
                    .0
                    .iter()
                    .any(|e| e.1 == Action::Detail(Detail::LimitStyle(None)))
            );
        }
    }
    #[test]
    fn limits_gallery_has_independent_scopes_live_previews_and_no_compact() {
        use crate::charge::{Change, Space, Weight};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Panel;
        for width in [404, 474, 623, 624, 706] {
            ui.max_width = width;
            for scope in [None, Some(0), Some(2)] {
                ui.detail = Detail::LimitStyle(scope);
                for dpi in [96, 144] {
                    let targets = disjoint_controls(&ui, dpi);
                    let has = |a| targets.0.iter().any(|e| e.1 == a);
                    for s in indicators::STYLES {
                        assert!(has(Action::Tune(Change::Style(s))));
                    }
                    for ch in [
                        Change::Size(Density::Full),
                        Change::Size(Density::Mini),
                        Change::Weight(Weight::Fine),
                        Change::Space(Space::Airy),
                        Change::Shine(false),
                        Change::Reset,
                    ] {
                        assert_eq!(
                            has(Action::Tune(ch)),
                            !matches!(ch, Change::Size(_)),
                            "{scope:?} {ch:?}"
                        );
                    }
                    assert!(!has(Action::Tune(Change::Size(Density::Compact))));
                    assert!(has(Action::Detail(Detail::Main)));
                    for i in [None, Some(0), Some(1), Some(2)] {
                        assert!(has(Action::Detail(Detail::LimitStyle(i))));
                    }
                    assert!(!has(Action::Detail(Detail::LimitStyle(Some(3)))));
                }
            }
        }
        let before = ui.cfg.clone();
        let page = Some(Page::Settings);
        let (mut preview, _) = render(&ui, page, 96);
        let w = preview.size().0;
        let old = preview.pixels()[w * 104..w * 149].to_vec();
        ui.draw(
            &mut preview,
            page,
            NOW,
            Some(Action::Tune(Change::Style(BatteryStyle::Dots))),
        );
        assert_ne!(preview.pixels()[w * 104..w * 149], old);
        assert_eq!(ui.cfg, before);
    }
    #[test]
    fn hovering_icon_only_sources_previews_names_and_preserves_every_hit_region() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Panel;
        ui.detail = Detail::LimitStyle(None);
        ui.max_width = 404;
        ui.clients.push("DeepSeek");
        let page = Some(Page::Settings);
        let before = ui.cfg.clone();
        let (mut preview, original) = render(&ui, page, 96);
        let w = preview.size().0;
        let old = preview.pixels()[w * 104..w * 149].to_vec();
        for provider in [1, 5] {
            let hover = Action::Detail(Detail::LimitStyle(Some(provider)));
            let hits = ui.draw(&mut preview, page, NOW, Some(hover));
            assert!(preview.pixels()[w * 104..w * 149] != old);
            assert_eq!(hits.0, original.0);
            assert_eq!(ui.cfg, before);
        }
    }
    #[test]
    fn limit_styles_keep_stale_zero_and_remaining_visually_distinct() {
        use crate::charge::{Change, Space};
        let mut ui = Ui::demo(NOW);
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        let page = Some(Page::Strip(Widget::Limits));
        for mode in [Density::Full, Density::Mini] {
            ui.cfg.adjust_limit(None, Change::Size(mode));
            ui.cfg.adjust_limit(None, Change::Space(Space::Tight));
            for style in indicators::STYLES {
                ui.cfg.adjust_limit(None, Change::Style(style));
                let base = ui.ai_width();
                for (dpi, light) in [(96, false), (144, true)] {
                    ui.light_bar = light;
                    ui.data[0].captured = NOW;
                    ui.data[0].rows[0].percent = Some(68.);
                    let (live, hits) = render(&ui, page, dpi);
                    assert!(live.has_sheen(), "{style:?} {mode:?} {dpi}");
                    assert_eq!(hits.hit(base - 1, 20), Some(Action::Open(Page::Limits)));
                    ui.data[0].rows[0].percent = Some(0.);
                    let (zero, _) = render(&ui, page, dpi);
                    assert!(zero.pixels() != live.pixels(), "{style:?} {mode:?}");
                    ui.data[0].captured = NOW - 3601;
                    let (expired, _) = render(&ui, page, dpi);
                    assert!(!expired.has_sheen());
                    assert!(expired.pixels() != zero.pixels(), "{style:?} {mode:?}");
                    assert_eq!(ui.ai_width(), base);
                }
            }
        }
        ui.data[0].captured = NOW;
        ui.data[0].rows[0].percent = Some(100.);
        ui.cfg.adjust_limit(None, Change::Shine(false));
        assert!(!render(&ui, page, 120).0.has_sheen());
        ui.cfg.adjust_limit(None, Change::Shine(true));
        ui.reduced = true;
        assert!(!render(&ui, page, 120).0.has_sheen());
    }
    #[test]
    fn only_numeric_indicator_presets_are_offered_for_counts_and_balances() {
        use crate::charge::Change;
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Panel;
        ui.cfg
            .adjust_limit(None, Change::Style(BatteryStyle::Contour));
        for (i, sample) in [(0, "358"), (5, "41.02 USD")] {
            ui.data[0].provider = CLIENTS[i].0.into();
            ui.data[0].rows.truncate(1);
            ui.data[0].rows[0].percent = None;
            ui.data[0].rows[0].amount = Some(sample.into());
            ui.detail = Detail::LimitStyle(Some(i));
            for max in [404, 706] {
                ui.max_width = max;
                let styles: Vec<_> = disjoint_controls(&ui, 144)
                    .0
                    .into_iter()
                    .filter_map(|(_, a)| match a {
                        Action::Tune(Change::Style(style)) => Some(style),
                        _ => None,
                    })
                    .collect();
                assert_eq!(styles, [BatteryStyle::Number, BatteryStyle::Stack]);
            }
        }
        // All edits remain possible for the general preset, including offline.
        ui.clients.clear();
        ui.data.clear();
        ui.detail = Detail::LimitStyle(None);
        let all = disjoint_controls(&ui, 96).0;
        assert_eq!(
            all.iter()
                .filter(|e| matches!(e.1, Action::Tune(Change::Style(_))))
                .count(),
            12
        );
        assert!(
            all.iter()
                .all(|e| !matches!(e.1, Action::Detail(Detail::LimitStyle(Some(_)))))
        );
    }
    #[test]
    fn limit_gallery_reaches_every_available_client_by_controls_alone() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Panel;
        ui.max_width = 404;
        for &(id, _) in &CLIENTS[3..] {
            let mut s = ui.data[0].clone();
            s.provider = id.into();
            ui.data.push(s);
        }
        ui.detail = Detail::LimitStyle(None);
        let mut seen = [false; CLIENTS.len()];
        for _ in 0..CLIENTS.len() {
            let controls = disjoint_controls(&ui, 120);
            let mut next = None;
            for (_, action) in controls.0 {
                if let Action::Detail(Detail::LimitStyle(Some(i))) = action {
                    seen[i] = true;
                    next = Some(next.unwrap_or(0).max(i));
                }
            }
            if seen.iter().all(|b| *b) {
                break;
            }
            ui.detail = Detail::LimitStyle(next);
        }
        assert!(seen.iter().all(|b| *b), "{seen:?}");
    }
    #[test]
    fn both_galleries_follow_columns_with_the_arrow_keys() {
        use crate::charge::{Change, Scope};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Panel;
        for detail in [Detail::LimitStyle(None), Detail::Battery(Scope::Common)] {
            ui.detail = detail;
            ui.max_width = 404;
            let controls = disjoint_controls(&ui, 120);
            let index = |style| {
                controls
                    .0
                    .iter()
                    .position(|e| e.1 == Action::Tune(Change::Style(style)))
                    .unwrap()
            };
            for pair in indicators::STYLES.windows(5) {
                let top = index(pair[0]);
                let bottom = index(pair[4]);
                assert_eq!(controls.adjacent_style(top, true), Some(bottom));
                assert_eq!(controls.adjacent_style(bottom, false), Some(top));
            }
        }
    }
    #[test]
    fn numeric_quotas_never_get_a_fictional_progress_scale() {
        use crate::charge::Change;
        let mut ui = Ui::demo(NOW);
        ui.data.truncate(1);
        ui.data[0].rows.truncate(1);
        let page = Some(Page::Strip(Widget::Limits));
        let q = &mut ui.data[0].rows[0];
        q.percent = None;
        q.amount = Some("12.34 EUR".into());
        ui.cfg.adjust_limit(None, Change::Size(Density::Mini));
        ui.cfg
            .adjust_limit(None, Change::Style(BatteryStyle::Contour));
        let (money, _) = render(&ui, page, 120);
        let width = ui.ai_width();
        ui.cfg
            .adjust_limit(None, Change::Style(BatteryStyle::Number));
        assert_eq!(ui.ai_width(), width);
        assert!(money.pixels() == render(&ui, page, 120).0.pixels());
        ui.data[0].rows[0].amount = Some("00.00 EUR".into());
        assert!(money.pixels() != render(&ui, page, 120).0.pixels());
        ui.data[0].captured = NOW - 3601;
        assert_eq!(ui.ai_width(), width);
    }
    #[test]
    fn charge_gallery_has_all_variants_reachable_and_hover_preserves_configuration() {
        use crate::charge::{Change, Scope, Space, Weight};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Appearance;
        for page in [Page::Battery, Page::Settings] {
            assert!(
                render(&ui, Some(page), 96)
                    .1
                    .0
                    .iter()
                    .any(|e| e.1 == Action::Detail(Detail::Battery(Scope::Common)))
            );
        }
        for width in [404, 474, 623, 624, 706] {
            ui.max_width = width;
            for scope in [
                Scope::Common,
                Scope::Bluetooth,
                Scope::Device(Peripheral::Keyboard),
            ] {
                ui.detail = Detail::Battery(scope);
                ui.cfg.adjust(scope, Change::Style(BatteryStyle::Contour));
                ui.cfg.adjust(scope, Change::Weight(Weight::Bold));
                for dpi in [96, 144] {
                    let targets = disjoint_controls(&ui, dpi);
                    let has = |a| targets.0.iter().any(|e| e.1 == a);
                    for s in indicators::STYLES {
                        assert!(has(Action::Tune(Change::Style(s))))
                    }
                    for ch in [
                        Change::Size(Density::Mini),
                        Change::Weight(Weight::Fine),
                        Change::Space(Space::Airy),
                        Change::Shine(false),
                        Change::Reset,
                    ] {
                        let shared_size = matches!(ch, Change::Size(_));
                        assert_eq!(has(Action::Tune(ch)), !shared_size, "{scope:?} {ch:?}");
                    }
                    assert!(has(Action::Detail(Detail::DeviceIcons(
                        DeviceFamily::from_scope(scope),
                        Some(scope)
                    ))));
                    assert!(!has(Action::GoTo(Section::Panel)));
                    assert!(has(Action::Detail(Detail::Main)));
                }
            }
        }
        let before = ui.cfg.clone();
        let page = Some(Page::Settings);
        let (mut preview, _) = render(&ui, page, 96);
        let w = preview.size().0;
        let old = preview.pixels()[w * 117..w * 170].to_vec();
        ui.draw(
            &mut preview,
            page,
            NOW,
            Some(Action::Tune(Change::Style(BatteryStyle::Fill))),
        );
        assert_ne!(preview.pixels()[w * 117..w * 170], old);
        assert_eq!(ui.cfg, before);
    }
    #[test]
    fn text_free_contours_obey_level_and_show_no_reading_as_a_distinct_state() {
        let mut ui = Ui::demo(NOW);
        ui.reduced = true;
        ui.cfg.enabled_devices = [true, false, false];
        let page = Some(Page::Strip(Widget::Battery));
        for dpi in [96, 120, 144, 192] {
            for size in [Density::Full, Density::Compact, Density::Mini] {
                ui.cfg.density[2] = size;
                for style in [
                    BatteryStyle::Contour,
                    BatteryStyle::Frame,
                    BatteryStyle::Arc,
                ] {
                    ui.cfg.style = style;
                    let mut unique = Vec::new();
                    for level in [
                        None,
                        Some(0),
                        Some(1),
                        Some(25),
                        Some(50),
                        Some(99),
                        Some(100),
                    ] {
                        ui.devices.0[0].last = None;
                        ui.devices.0[0].sample.battery = level.map(|percent| Battery {
                            percent,
                            charging: false,
                        });
                        let (s, _) = render(&ui, page, dpi);
                        let (w, h) = s.size();
                        assert!(w <= crate::canvas::px(42, dpi) as usize && w > 0);
                        assert!(
                            s.pixels()[..w]
                                .iter()
                                .chain(&s.pixels()[(h - 1) * w..])
                                .all(|x| *x == 0x01000000)
                        );
                        assert!(
                            !unique
                                .iter()
                                .any(|img: &Vec<u32>| img.as_slice() == s.pixels()),
                            "{style:?} {dpi} {size:?} {level:?}"
                        );
                        unique.push(s.pixels().to_vec());
                    }
                    // Changing "exact" to "estimated" must never insert a label on an icon-only gauge.
                    ui.devices.0[0].sample.mv = Some(3850);
                    assert_eq!(
                        unique.last().unwrap().as_slice(),
                        render(&ui, page, dpi).0.pixels()
                    );
                    ui.devices.0[0].sample.mv = None;
                }
            }
        }
        assert_eq!(indicators::STYLES.len(), 12);
    }
    #[test]
    fn mixed_widget_widths_and_effects_follow_the_device_not_its_slot() {
        use crate::charge::{Change, Scope, Space};
        let mut ui = Ui::demo(NOW);
        let page = Some(Page::Strip(Widget::Battery));
        let m = Scope::Device(Peripheral::Mouse);
        let h = Scope::Device(Peripheral::Headset);
        ui.cfg.adjust(m, Change::Style(BatteryStyle::Frame));
        ui.cfg.adjust(h, Change::Style(BatteryStyle::Number));
        ui.cfg.adjust(m, Change::Shine(false));
        let width = ui.battery_width();
        let number = equipment::unit(ui.cfg.look(h));
        assert_eq!(width, 42 + number);
        ui.cfg.adjust(h, Change::Shine(false));
        assert!(!render(&ui, page, 96).0.has_sheen());
        ui.cfg.adjust(m, Change::Space(Space::Tight));
        let tight = ui.battery_width();
        assert!(tight < width);
        let mut draft = ui.cfg.profiles.edit(Peripheral::Headset);
        draft.rank = 0;
        ui.cfg.profiles.apply(draft);
        assert_eq!(ui.battery_width(), tight);
        ui.cfg.adjust(m, Change::Shine(true));
        let (mut window, _) = render(&ui, page, 96);
        assert!(window.has_sheen());
        let before = window.pixels().to_vec();
        assert!(window.shimmer(17));
        for (i, p) in before.iter().enumerate() {
            if *p != window.pixels()[i] {
                assert!(i % window.size().0 >= number as usize)
            }
        }
        ui.cfg.enabled_devices[0] = false;
        assert_eq!(ui.battery_width(), number);
    }
    #[test]
    fn charge_icons_change_the_real_strip_for_each_physical_device() {
        use crate::charge::{Change, Icon, Scope};
        let mut ui = Ui::demo(NOW);
        ui.reduced = true;
        ui.cfg.bluetooth = false;
        for device in Peripheral::ALL {
            ui.cfg.enabled_devices = [false; 3];
            ui.cfg.enabled_devices[device as usize] = true;
            let sample = &mut ui.devices.0[device as usize].sample;
            sample.connection = Connection::Wireless;
            sample.battery = Some(Battery {
                percent: 78,
                charging: false,
            });
            let scope = Scope::Device(device);
            let strip = Some(Page::Strip(Widget::Battery));
            for dpi in [96, 144, 192] {
                for style in indicators::STYLES {
                    ui.cfg.adjust(scope, Change::Style(style));
                    let mut variants = Vec::new();
                    for icon in [Icon::Classic, Icon::Second, Icon::Third, Icon::Fourth] {
                        ui.cfg.adjust(scope, Change::Icon(icon));
                        let (s, _) = render(&ui, strip, dpi);
                        assert!(
                            !variants
                                .iter()
                                .any(|old: &Vec<u32>| old.as_slice() == s.pixels()),
                            "{device:?} {icon:?} {style:?}"
                        );
                        variants.push(s.pixels().to_vec());
                    }
                }
            }
        }
    }
    #[test]
    fn charge_modes_have_distinct_pixels_and_valid_sizes() {
        let mut ui = Ui::demo(NOW);
        for dpi in [96, 120, 144, 192] {
            for density in [Density::Full, Density::Compact, Density::Mini] {
                ui.cfg.density[2] = density;
                let mut images = Vec::new();
                for style in indicators::STYLES {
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
    fn bluetooth_defaults_to_all_and_never_promotes_wired_devices() {
        let mut ui = Ui::demo(NOW);
        let width = ui.battery_width();
        let card = Some(Page::Battery);
        ui.accessories = (0..5)
            .map(|i| crate::devices::bluetooth::Accessory {
                key: u64::from(i) + 1,
                name: format!("Устройство {i}"),
                percent: i * 20,
            })
            .collect();
        ui.cfg.bluetooth = true;
        assert_eq!(ui.battery_width(), width + 5 * 42);
        ui.cfg.toggle_bluetooth_device(3);
        assert_eq!(ui.battery_width(), width + 4 * 42);
        ui.accessories.reverse();
        assert!(
            !ui.devices_visible()
                .any(|(_, _, name)| name == "Устройство 2")
        );
        ui.cfg.toggle_bluetooth_device(3);
        ui.cfg.bluetooth = false;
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
                    .any(|e| e.1 == Action::Detail(Detail::Battery(crate::charge::Scope::Common)))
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
        assert_eq!(widths, [276, 210, 84, 0, 0, 0, 36, 0, 0, 0, 0]);
        for (i, w) in crate::layout::ALL.into_iter().take(3).enumerate() {
            let (s, h) = render(&ui, Some(Page::Strip(w)), 96);
            assert_eq!(s.size(), (widths[i] as usize, 40));
            assert_eq!(
                h.hit(
                    if w == Widget::Player {
                        ui.player_geometry().art.0 + 10
                    } else {
                        14
                    },
                    18
                ),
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
                profile: None,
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
        let rows = Ui::ordered(ui.snapshot(1).unwrap());
        assert_eq!(rows[0].label, "gemini-5h");
        assert_eq!(caption(&rows[2].label), "Claude/GPT  Неделя");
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
    fn player_settings_offer_the_three_transport_buttons_while_media_is_enabled() {
        use crate::storage::MediaButton::*;
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Player;
        let has = |ui: &Ui, button| {
            render(ui, Some(Page::Settings), 120)
                .1
                .contains(Action::MediaButton(button))
        };
        for mode in [Density::Full, Density::Mini] {
            ui.cfg.set_widget_size(Widget::Player, mode);
            for b in [Previous, Play, Next] {
                assert!(has(&ui, b));
            }
        }
        ui.cfg.media = false;
        assert!(!has(&ui, Play));
    }
    #[test]
    fn hotkeys_have_distinct_targets_and_only_animate_while_visible() {
        use crate::shortcut::{Hotkey, HotkeyAction as A};
        use std::time::{Duration, Instant};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Hotkeys;
        ui.reduced = false;
        for width in [404, 624, 706] {
            ui.max_width = width;
            for (i, a) in A::ALL.into_iter().enumerate() {
                ui.cfg.set_hotkey(
                    a,
                    Hotkey::from_parts(
                        true,
                        true,
                        true,
                        if i < 10 {
                            0x60 + i as u16
                        } else {
                            0x70 + i as u16 - 10
                        },
                    )
                    .unwrap(),
                );
            }
            let hits = disjoint_controls(&ui, 96);
            for action in A::ALL {
                assert!(hits.contains(Action::RecordHotkey(action)));
                assert!(hits.contains(Action::ToggleHotkey(action)));
                assert!(hits.contains(Action::ClearHotkey(action)));
            }
            assert!(hits.refresh_delay().is_none());
        }
        let delay = |ui: &Ui| render(ui, Some(Page::Settings), 96).1.refresh_delay();
        ui.key_press = Some((A::Downloads, Instant::now() + Duration::from_secs(2)));
        assert!(delay(&ui).is_some());
        ui.reduced = true;
        assert!(delay(&ui).is_none());
        ui.reduced = false;
        ui.max_height = 174;
        ui.scroll = ui.max_scroll();
        assert!(delay(&ui).is_none());
        ui.scroll = 0;
        ui.section = Section::Sound;
        assert!(delay(&ui).is_none());
        ui.section = Section::Hotkeys;
        ui.key_press = Some((A::Downloads, Instant::now() - Duration::from_secs(1)));
        assert!(delay(&ui).is_none());
    }

    #[test]
    fn microphone_shortcuts_and_feedback_stay_separate_from_channel_controls() {
        use crate::shortcut::MicKey;
        let mut ui = Ui::demo(NOW);
        let mic = ui.audio.mic.as_ref().unwrap().id;
        ui.section = Section::Hotkeys;
        for width in [404, 706] {
            ui.max_width = width;
            for dpi in [96, 120, 144, 192] {
                for key in [MicKey::Off, MicKey::CtrlAltM, MicKey::CtrlShiftM] {
                    ui.cfg.mic_key = key;
                    for recording in [false, true] {
                        ui.recording = recording.then_some(Recording {
                            action: HotkeyAction::Microphone,
                            held: Default::default(),
                        });
                        let hits = disjoint_controls(&ui, dpi);
                        let has = |a| hits.0.iter().any(|e| e.1 == a);
                        assert!(has(Action::RecordHotkey(HotkeyAction::Microphone)));
                        assert!(!has(Action::Microphone));
                        assert_eq!(
                            has(Action::ClearHotkey(HotkeyAction::Microphone)),
                            key != MicKey::Off && !recording
                        );
                    }
                }
                ui.recording = None;
            }
        }
        ui.section = Section::Sound;
        let sound = disjoint_controls(&ui, 144);
        assert!(sound.contains(Action::Mute(mic)));
        assert!(!sound.contains(Action::RecordHotkey(HotkeyAction::Microphone)));
        ui.mic_pending = MicPending::Shortcut;
        for page in [Page::Strip(Widget::Microphone), Page::Mixer, Page::Settings] {
            assert!(
                !render(&ui, Some(page), 144)
                    .1
                    .0
                    .iter()
                    .any(|e| e.1 == Action::Mute(mic))
            );
        }
        for state in [Some(true), Some(false), None] {
            ui.notice = Some(crate::notice::Notice::Microphone { muted: state });
            let (_, hits) = render(&ui, Some(Page::Notice), 144);
            assert_eq!(hits.hit(27, 21), Some(Action::ReadNotice));
            assert!(!hits.0.iter().any(|e| matches!(e.1, Action::Mute(_))));
        }
    }

    #[test]
    fn slider_stops_if_the_presented_session_disappears_or_moves() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.active_only = true;
        let output = ui.audio.output.as_ref().unwrap().id;
        let app = ui.audio.sessions[1].id;
        assert!(ui.slider_present(output));
        assert!(ui.slider_present(app));
        ui.audio.sessions[1].active = false;
        assert!(!ui.slider_present(app));
        ui.cfg.active_only = false;
        ui.max_height = 300;
        assert!(!ui.slider_present(app));
        ui.audio_page = 1;
        assert!(ui.slider_present(app));
        ui.outputs = Some(OutputMenu::example());
        assert!(!ui.slider_present(app) && !ui.slider_present(output));
    }
    #[test]
    fn speaker_only_routes_clicks_to_the_current_output_endpoint_and_reflects_state() {
        let mut ui = Ui::demo(NOW);
        let widget = Widget::Speaker;
        assert_eq!(ui.widths(96)[widget as usize], 0);
        ui.cfg.speaker = true;
        let out = ui.audio.output.as_ref().unwrap().id;
        assert_eq!(ui.widths(144)[widget as usize], 51);
        let page = Some(Page::Strip(widget));
        let (unmuted, hits) = render(&ui, page, 96);
        assert_eq!(hits.hit(16, 18), Some(Action::Mute(out)));
        ui.speaker_pending = MicPending::Button;
        let (busy, busy_hits) = render(&ui, page, 96);
        assert!(!busy_hits.0.iter().any(|e| matches!(e.1, Action::Mute(_))));
        assert_ne!(unmuted.pixels(), busy.pixels());
        ui.speaker_pending = MicPending::Idle;
        ui.audio.output.as_mut().unwrap().muted = true;
        let (muted, muted_hits) = render(&ui, page, 96);
        assert_eq!(muted_hits.hit(16, 18), Some(Action::Mute(out)));
        assert_ne!(unmuted.pixels(), muted.pixels());
        ui.audio.output = None;
        let (_, missing_hits) = render(&ui, page, 96);
        assert_eq!(missing_hits.hit(16, 18), Some(Action::Open(Page::Mixer)));
        for state in [Some(true), Some(false), None] {
            ui.notice = Some(crate::notice::Notice::Speaker { muted: state });
            let (_, notice_hits) = render(&ui, Some(Page::Notice), 144);
            assert_eq!(notice_hits.hit(27, 21), Some(Action::ReadNotice));
            assert!(!notice_hits.0.iter().any(|e| matches!(e.1, Action::Mute(_))));
        }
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
    fn output_picker_never_shares_clicks_with_mute_or_session_levels() {
        let mut ui = Ui::demo(NOW);
        let page = Some(Page::Mixer);
        let (_, targets) = render(&ui, page, 96);
        assert_eq!(targets.hit(223, 26), Some(Action::Outputs(true)));
        ui.outputs = Some(OutputMenu::example());
        for height in [340, 440, 1080] {
            ui.max_height = height;
            for dpi in [96, 144] {
                let (_, targets) = render(&ui, page, dpi);
                let (w, h) = ui.size(page);
                let items = &ui.outputs.as_ref().unwrap().data;
                assert!(h <= height);
                let has = |a| targets.0.iter().any(|p| p.1 == a);
                assert!(
                    has(Action::Outputs(false))
                        && has(Action::SoundSettings)
                        && !has(Action::Close)
                );
                assert!(has(Action::UseOutput(items.entries[1].id)));
                assert!(!has(Action::UseOutput(items.current.unwrap())));
                for (i, &(r, a)) in targets.0.iter().enumerate() {
                    assert!(!matches!(a, Action::Mute(_) | Action::Level(_)));
                    assert!(r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h);
                    for &(other, b) in &targets.0[..i] {
                        assert!(
                            r.0 + r.2 <= other.0
                                || other.0 + other.2 <= r.0
                                || r.1 + r.3 <= other.1
                                || other.1 + other.3 <= r.1,
                            "overlap {a:?} {b:?}"
                        );
                    }
                }
            }
        }
        let menu = ui.outputs.as_mut().unwrap();
        menu.pending = Some(menu.data.entries[1].id);
        let (_, hits) = render(&ui, page, 96);
        assert!(
            !hits
                .0
                .iter()
                .any(|(_, a)| matches!(a, Action::UseOutput(_)))
        );
        let menu = ui.outputs.as_mut().unwrap();
        menu.pending = None;
        menu.data.entries.clear();
        let (_, empty) = render(&ui, page, 96);
        assert!(empty.0.iter().any(|(_, a)| *a == Action::SoundSettings));
    }
    #[test]
    fn taskbar_glyphs_change_the_real_strip_without_moving_targets_or_neighbours() {
        use crate::storage::{DownloadIcon, MixerIcon, SpeedIcon};
        let mut ui = Ui::demo(NOW);
        ui.cfg.downloads = true;
        ui.cfg.mixer = true;
        ui.cfg.speed = true;
        ui.cfg.live_traffic = false;
        ui.cfg.show_rates = false;
        ui.speed.running = None;
        ui.download = Default::default();
        ui.master_level = None;
        for size in [Density::Full, Density::Mini] {
            for (dpi, light) in [(96, false), (144, true), (192, false)] {
                ui.light_bar = light;
                for (widget, other) in [
                    (Widget::Downloads, Widget::Speed),
                    (Widget::Mixer, Widget::Downloads),
                    (Widget::Speed, Widget::Mixer),
                ] {
                    ui.cfg.set_widget_size(widget, size);
                    ui.cfg.icons = Default::default();
                    let strip = Some(Page::Strip(widget));
                    let neighbor = Some(Page::Strip(other));
                    let (first, original) = render(&ui, strip, dpi);
                    let unchanged = render(&ui, neighbor, dpi).0;
                    let mut seen = Vec::new();
                    for index in 0..4 {
                        match widget {
                            Widget::Downloads => {
                                ui.cfg.icons.downloads = DownloadIcon::CHOICES[index]
                            }
                            Widget::Mixer => ui.cfg.icons.mixer = MixerIcon::CHOICES[index],
                            Widget::Speed => ui.cfg.icons.speed = SpeedIcon::CHOICES[index],
                            _ => unreachable!(),
                        }
                        let (surface, hits) = render(&ui, strip, dpi);
                        assert_eq!(hits.0, original.0);
                        assert_eq!(surface.size(), first.size());
                        let pixels = surface.pixels().to_vec();
                        assert!(!seen.contains(&pixels), "{widget:?} {index} {size:?} {dpi}");
                        seen.push(pixels);
                        assert_eq!(unchanged.pixels(), render(&ui, neighbor, dpi).0.pixels());
                    }
                }
            }
        }
    }

    #[test]
    fn player_tab_motion_can_reverse_and_only_repaints_the_underline() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Player;
        ui.reduced = false;
        let page = Some(Page::Settings);
        let start = Action::Detail(Detail::Main);
        let goal = Action::Detail(Detail::PlayerLook);
        for (width, dpi) in [(706, 96), (404, 120), (706, 144), (404, 192)] {
            ui.max_width = width;
            ui.detail = Detail::Main;
            ui.slide = None;
            let (_, initial) = render(&ui, page, dpi);
            assert!(initial.slide(start, None).is_none());
            let mut slide = initial.slide(goal, None).unwrap();
            let R(_, y, _, h) = initial.0.iter().find(|e| e.1 == goal).unwrap().0;
            ui.detail = Detail::PlayerLook;
            ui.slide = Some(slide);
            let (mut surface, targets) = render(&ui, page, dpi);
            let before = surface.pixels().to_vec();
            assert!(slide.advance(58));
            let reverse = targets.slide(start, Some(slide)).unwrap();
            assert_eq!(reverse.thumb(), slide.thumb());
            assert!(surface.step_selector(slide.thumb()));
            let band = R(0, y + h - 2, width, 2).scaled(dpi);
            let (w, _) = surface.size();
            let pixels = surface.pixels();
            assert_ne!(before, pixels);
            let first = band.top as usize * w;
            let last = band.bottom as usize * w;
            assert_eq!(before[..first], pixels[..first]);
            assert_eq!(before[last..], pixels[last..]);
        }
    }

    #[test]
    fn master_level_replaces_the_mixer_icon_without_changing_the_hit_area() {
        let mut ui = Ui::demo(NOW);
        let page = Some(Page::Strip(Widget::Mixer));
        for mode in [Density::Full, Density::Mini] {
            ui.cfg.set_widget_size(Widget::Mixer, mode);
            for (dpi, light) in [(96, false), (144, true), (192, false)] {
                ui.light_bar = light;
                ui.master_level = None;
                let (base, hits) = render(&ui, page, dpi);
                let mut previous = base.pixels().to_vec();
                for v in [0, 1, 39, 99, 100] {
                    ui.master_level = Some(v);
                    let (s, targets) = render(&ui, page, dpi);
                    assert_eq!(hits.0, targets.0);
                    assert!(s.pixels() != previous, "{v} {mode:?} {dpi}");
                    assert!(s.pixels() != base.pixels());
                    previous = s.pixels().to_vec();
                }
            }
        }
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
    fn local_traffic_is_opt_in_and_does_not_reflow_the_taskbar_or_mask_test_progress() {
        let mut ui = Ui::demo(NOW);
        ui.cfg.speed = true;
        ui.cfg.show_rates = false;
        let page = Some(Page::Strip(Widget::Speed));
        let icon = ui.size(page);
        assert_eq!(icon.0, 36);
        ui.cfg.live_traffic = true;
        let stable = ui.size(page);
        assert!(
            stable.0 > 100 && stable.0 <= 176,
            "traffic width: {stable:?}"
        );
        let mut old = None;
        for rate in [
            None,
            Some(0),
            Some(960),
            Some(4_000),
            Some(519_998),
            Some(5_123_456),
            Some(1_200_000_000),
        ] {
            ui.traffic = rate.map(|n| crate::traffic::Rates { down: n, up: n / 3 });
            assert_eq!(ui.size(page), stable);
            for dpi in [96, 120, 144, 192] {
                let (s, hits) = render(&ui, page, dpi);
                assert_eq!(hits.hit(80, 20), Some(Action::Open(Page::Speed)));
                let (w, h) = s.size();
                if dpi == 96 {
                    let pixels = s.pixels().to_vec();
                    assert!(old.as_ref() != Some(&pixels));
                    old = Some(pixels);
                }
                let mut count = [0; 2];
                for (i, pixel) in s.pixels().iter().enumerate() {
                    if pixel >> 24 > 20 {
                        assert!((h / 5..h - h / 5).contains(&(i / w)));
                        count[usize::from(i % w >= w / 2)] += 1;
                    }
                }
                assert!(count.iter().all(|v| *v > 30));
            }
        }
        let samples = ui.speed.history.len();
        ui.speed.begin();
        assert_eq!(ui.size(page).0, 80);
        assert_eq!(ui.speed.history.len(), samples);
    }
    #[test]
    fn speed_strip_keeps_both_directions_on_one_line_and_separates_stale_values() {
        use crate::speed::{Event, Failure, Phase};
        let mut ui = Ui::demo(NOW);
        ui.cfg.speed = true;
        ui.cfg.show_rates = true;
        let strip = Some(Page::Strip(Widget::Speed));
        for (down, up) in [
            (0.01, 0.07),
            (1.2, 12.4),
            (100., 0.02),
            (9999.9, 999.5),
            (999_999., 10_000.),
        ] {
            let report = &mut ui.speed.history[0].report;
            report.down_mbps = down;
            report.up_mbps = up;
            assert!(ui.size(strip).0 <= 145);
            for dpi in [96, 120, 144, 192] {
                let (s, _) = render(&ui, strip, dpi);
                let (w, h) = s.size();
                let mut halves = [0; 2];
                for (i, pixel) in s.pixels().iter().enumerate() {
                    if pixel >> 24 > 20 {
                        assert!(
                            i / w >= h / 5 && i / w < h - h / 5,
                            "speed wrapped at {dpi} dpi"
                        );
                        halves[usize::from(i % w >= w / 2)] += 1;
                    }
                }
                assert!(halves.iter().all(|n| *n > 40));
            }
        }
        let page = Some(Page::Speed);
        ui.speed.begin();
        ui.speed.apply(Event::Retry(Phase::Latency), NOW);
        assert!(ui.speed.live.retrying);
        ui.speed.apply(Event::Finished(Err(Failure::TimedOut)), NOW);
        let (failed, targets) = render(&ui, page, 96);
        assert_eq!(targets.hit(170, 267), Some(Action::RunSpeed));
        ui.speed.history[0].report.down_mbps = 3.;
        let (next, _) = render(&ui, page, 96);
        let hero = failed.size().0 * 208;
        assert!(
            failed.pixels()[..hero] == next.pixels()[..hero],
            "an expired result leaked into the failed attempt"
        );
    }
    #[test]
    fn speed_settings_show_more_than_the_latest_test_and_include_jitter() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Network;
        for width in [404, 706] {
            ui.max_width = width;
            for dpi in [96, 144] {
                let (before, _) = render(&ui, Some(Page::Settings), dpi);
                ui.speed.history[1].report.jitter_ms += 4.3;
                let (after, _) = render(&ui, Some(Page::Settings), dpi);
                assert!(
                    before.pixels() != after.pixels(),
                    "missing prior jitter in speed history"
                );
            }
        }
    }
    #[test]
    fn history_has_stable_height_and_every_valid_run_is_reachable_without_a_new_request() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Network;
        let sample = ui.speed.history[0];
        ui.speed.history = (0..23)
            .map(|i| crate::speed::Reading {
                finished: NOW - i * 600,
                ..sample
            })
            .collect();
        for page in [Page::Speed, Page::Settings] {
            ui.speed_page = 0;
            let size = ui.size(Some(page));
            let mut rows = Vec::new();
            for index in 0..ui.history_pages(page) {
                ui.speed_page = index;
                assert_eq!(size, ui.size(Some(page)));
                let (_, hits) = render(&ui, Some(page), 96);
                assert_eq!(
                    hits.0.iter().any(|e| e.1 == Action::SpeedPage(index + 1)),
                    index + 1 < ui.history_pages(page)
                );
                assert_eq!(
                    hits.0
                        .iter()
                        .any(|e| e.1 == Action::SpeedPage(index.saturating_sub(1))),
                    index != 0
                );
                if page == Page::Settings {
                    disjoint_controls(&ui, 96);
                }
                rows.extend(ui.history_range(page));
            }
            assert_eq!(
                rows,
                (usize::from(page == Page::Speed)..23).collect::<Vec<_>>()
            );
            assert!(ui.speed.running.is_none());
            ui.speed_page = usize::MAX;
            assert_eq!(ui.history_range(page).end, 23);
        }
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
            .map(|(d, _, label)| (d.primary().unwrap(), label))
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
    fn first_update_check_centers_a_single_line_until_a_timestamp_exists() {
        use crate::updates::Check;
        let mut ui = Ui::demo(NOW);
        ui.demo = false;
        ui.section = Section::App;
        ui.program.helper = true;
        ui.program.record.status = Check::Waiting;
        for installed in [false, true] {
            ui.program.installed = installed;
            for last in [None, Some(NOW)] {
                ui.program.record.last = last;
                let (s, hits) = render(&ui, Some(Page::Settings), 96);
                let x = hits
                    .0
                    .iter()
                    .find(|e| e.1 == Action::UpdateChecks)
                    .unwrap()
                    .0
                    .0;
                let pixel =
                    |x: i32, y: i32| s.pixels()[y as usize * s.size().0 + x as usize] & 0xffffff;
                let card = pixel(x + 54, 138);
                let text = |dy| (x + 60..x + 260).any(|dx| pixel(dx, dy) != card);
                assert!((115..146).any(text), "update headline is missing");
                assert_eq!(
                    (150..168).any(text),
                    last.is_some(),
                    "only show real check times"
                );
                if last.is_none() {
                    let mut ink = (100..175).filter(|&dy| text(dy));
                    let mid = ink.next().unwrap() + ink.next_back().unwrap() + 1;
                    assert!(
                        (mid - 2 * 137).abs() <= 5,
                        "center the headline on its icon"
                    );
                }
            }
        }
    }

    #[test]
    fn release_notes_footer_contains_only_version_navigation() {
        use crate::updates::Release;
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        ui.detail = Detail::Release(Release::ALL[0]);
        for width in [404, 624, 706] {
            ui.max_width = width;
            for light in [false, true] {
                ui.cfg.light = light;
                let (s, hits) = render(&ui, Some(Page::Settings), 96);
                let older = Action::Detail(Detail::Release(Release::ALL[1]));
                let R(x, y, w, h) = hits
                    .0
                    .iter()
                    .find(|e| e.1 == older)
                    .expect("previous version")
                    .0;
                let right = s.size().0 - 20;
                let from = (x + w + 6) as usize;
                assert!(from + 100 < right);
                for dy in y..y + h {
                    let start = dy as usize * s.size().0;
                    let row = &s.pixels()[start + from..start + right];
                    assert!(
                        row.iter().all(|pixel| *pixel == row[0]),
                        "unexpected text to the right of version navigation at {width} DIP"
                    );
                }
            }
        }
    }

    #[test]
    fn release_history_is_offline_and_cannot_install_or_change_the_update_policy() {
        use crate::updates::{Activity, Check, Release, Version};
        let releases = Release::ALL;
        assert_eq!(releases[0], Release::V0110);
        assert_eq!(releases[0].version(), Version::current());
        for pair in releases.windows(2) {
            assert!(pair[0].version() > pair[1].version());
            assert_eq!(pair[0].older(), Some(pair[1]));
            assert_eq!(pair[1].newer(), Some(pair[0]));
        }
        assert_eq!(releases[0].newer(), None);
        assert_eq!(releases.last().unwrap().older(), None);
        assert_eq!(
            Release::V0110.published().unwrap().to_string(),
            "2027-01-02"
        );
        assert_eq!(
            Release::V0110.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.10")
        );
        assert_eq!(Release::V019.published().unwrap().to_string(), "2027-01-02");
        assert_eq!(
            Release::V019.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.9")
        );
        assert_eq!(Release::V018.published().unwrap().to_string(), "2027-01-02");
        assert_eq!(
            Release::V018.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.8")
        );
        assert_eq!(Release::V017.published().unwrap().to_string(), "2027-01-01");
        assert_eq!(
            Release::V017.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.7")
        );
        assert_eq!(Release::V016.published().unwrap().to_string(), "2026-12-31");
        assert_eq!(
            Release::V016.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.6")
        );
        assert_eq!(Release::V015.published().unwrap().to_string(), "2026-12-31");
        assert_eq!(
            Release::V015.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.5")
        );
        assert_eq!(Release::V014.published().unwrap().to_string(), "2026-12-31");
        assert_eq!(
            Release::V014.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.4")
        );
        assert_eq!(Release::V013.published().unwrap().to_string(), "2026-12-29");
        assert_eq!(
            Release::V013.url().as_deref(),
            Some("https://github.com/mikitajr/Barlets/releases/tag/v0.1.3")
        );
        for release in releases {
            assert_eq!(release.url().is_some(), release.published().is_some());
        }
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        for (limit, dpi) in [(404, 96), (624, 120), (706, 192)] {
            ui.max_width = limit;
            for (helper, activity, status) in [
                (false, Activity::Idle, Check::Waiting),
                (true, Activity::Idle, Check::Offline),
                (
                    true,
                    Activity::Idle,
                    Check::Release(Version::parse("999.9.9").unwrap()),
                ),
                (true, Activity::Downloading, Check::Waiting),
                (true, Activity::Checking, Check::Waiting),
            ] {
                ui.program.helper = helper;
                ui.program.activity = activity;
                ui.program.record.status = status;
                ui.detail = Detail::Main;
                let list = disjoint_controls(&ui, dpi);
                for (index, release) in releases.into_iter().enumerate() {
                    assert_eq!(
                        list.contains(Action::Detail(Detail::Release(release))),
                        index < 2
                    );
                }
            }
            for release in releases {
                ui.detail = Detail::Release(release);
                assert_eq!(ui.detail.parent(), Detail::Main);
                let links = disjoint_controls(&ui, dpi);
                let has = |a| links.0.iter().any(|e| e.1 == a);
                assert!(has(Action::Detail(Detail::Main)));
                for other in [release.older(), release.newer()].into_iter().flatten() {
                    assert!(has(Action::Detail(Detail::Release(other))));
                }
                assert_eq!(has(Action::Releases), release.published().is_some());
                assert!(links.0.iter().all(|e| !matches!(
                    e.1,
                    Action::CheckNow
                        | Action::InstallUpdate
                        | Action::OpenRelease
                        | Action::UpdateChecks
                        | Action::Automatic
                        | Action::DeferUpdate
                )));
            }
        }
        ui.cfg.light = false;
        ui.max_width = 706;
        ui.detail = Detail::Release(releases[0]);
        let older = Action::Detail(Detail::Release(releases[1]));
        let (_, first) = render(&ui, Some(Page::Settings), 96);
        let r = first.0.iter().find(|e| e.1 == older).unwrap().0;
        let (x0, y0) = (r.0 as usize, (r.1 - 460) as usize);
        for release in releases {
            ui.detail = Detail::Release(release);
            let (s, _) = render(&ui, Some(Page::Settings), 96);
            let w = s.size().0;
            let rows = &s.pixels()[(y0 + 93) * w..(y0 + 117) * w];
            let star = rows
                .chunks_exact(w)
                .any(|row| row[x0 + 6..x0 + 30].contains(&0xffffffff));
            assert_eq!(star, release == releases[0]);
        }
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
    fn manual_check_and_automatic_update_toggle_are_separate_from_the_offer() {
        use crate::updates::{Activity, Check, Version};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        ui.cfg.check_updates = false;
        for version in [Version::current(), Version::parse("999.9.9").unwrap()] {
            ui.program.record.complete(Check::Release(version));
            for width in [404, 706] {
                ui.max_width = width;
                let hits = disjoint_controls(&ui, 144);
                let has = |target| hits.0.iter().any(|e| e.1 == target);
                assert!(has(Action::CheckNow));
                assert!(!has(Action::Automatic));
                assert_eq!(has(Action::InstallUpdate), version > Version::current());
            }
        }
        ui.cfg.auto_install = true;
        ui.cfg.check_updates = true;
        let hits = disjoint_controls(&ui, 96);
        assert!(hits.0.iter().any(|v| v.1 == Action::Automatic));
        ui.program.activity = Activity::Downloading;
        assert!(disjoint_controls(&ui, 96).0.iter().all(|v| !matches!(
            v.1,
            Action::CheckNow | Action::InstallUpdate | Action::Automatic
        )));
    }
    #[test]
    fn download_offers_defer_once_and_never_treats_an_older_release_as_an_offer() {
        use crate::updates::{Activity, Check, Version};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        ui.program.installed = true;
        ui.program.helper = true;
        for width in [404, 706] {
            ui.max_width = width;
            ui.defer_install = false;
            ui.program.activity = Activity::Idle;
            ui.program
                .record
                .complete(Check::Ahead(Version::parse("0.1.0").unwrap()));
            let invalid = |a| matches!(a, Action::InstallUpdate | Action::DeferUpdate);
            assert!(!disjoint_controls(&ui, 144).0.iter().any(|e| invalid(e.1)));
            ui.program.activity = Activity::Downloading;
            assert_eq!(
                disjoint_controls(&ui, 144)
                    .0
                    .iter()
                    .filter(|e| e.1 == Action::DeferUpdate)
                    .count(),
                1
            );
            ui.defer_install = true;
            assert!(!disjoint_controls(&ui, 144).0.iter().any(|e| invalid(e.1)));
        }
    }
    #[test]
    fn updates_have_one_install_button_only_for_a_managed_available_release() {
        use crate::updates::{Activity, Check, Version};
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        ui.program.helper = true;
        ui.program
            .record
            .complete(Check::Release(Version::parse("999.9.9").unwrap()));
        for (installed, portable) in [(true, false), (false, true), (false, false)] {
            ui.program.installed = installed;
            ui.program.portable = portable;
            let managed = installed || portable;
            for activity in [Activity::Idle, Activity::Checking, Activity::Downloading] {
                ui.program.activity = activity;
                for width in [404, 706] {
                    ui.max_width = width;
                    let (_, targets) = render(&ui, Some(Page::Settings), 96);
                    let has = |a| targets.0.iter().any(|e| e.1 == a);
                    assert_eq!(has(Action::CheckNow), activity == Activity::Idle);
                    assert_eq!(
                        has(Action::Automatic),
                        managed && activity != Activity::Downloading
                    );
                    assert_eq!(
                        has(Action::InstallUpdate),
                        managed && activity == Activity::Idle
                    );
                    assert_eq!(
                        has(Action::OpenRelease),
                        !managed && activity == Activity::Idle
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
    fn successful_update_toast_fits_every_locale_and_keeps_close_separate() {
        use crate::{
            i18n::{self, Language},
            notice::Notice,
            updates::{Release, Version},
        };
        let previous = i18n::language();
        let mut ui = Ui::demo(NOW);
        ui.notice = Some(Notice::Updated);
        assert_eq!(Release::current().unwrap().version(), Version::current());
        let (w, h) = ui.size(Some(Page::Notice));
        for (dpi, light) in [
            (96, false),
            (120, true),
            (144, false),
            (192, true),
            (288, false),
        ] {
            ui.cfg.light = light;
            for language in Language::ALL {
                if language == Language::System {
                    continue;
                }
                i18n::set_language(language);
                let (s, hits) = render(&ui, Some(Page::Notice), dpi);
                let title = crate::tr!(update_installed);
                assert!(
                    s.text_width(title, 15, 650) < w - 88,
                    "{language:?} {dpi} {title}"
                );
                let width = s.text_width(env!("CARGO_PKG_VERSION"), 13, 550) + 4;
                assert!(s.text_width(crate::tr!(release_notes), 13, 600) < w - width - 100);
                assert_eq!(hits.hit(24, 22), Some(Action::ReadNotice));
                assert_eq!(hits.hit(w - 26, h - 27), Some(Action::ReadNotice));
                assert_eq!(hits.hit(w - 24, 22), Some(Action::HideNotice));
            }
        }
        i18n::set_language(previous);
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
                assert!(!targets.contains(Action::LowNotice));
                for control in [Action::GoTo(Section::Devices), Action::ReleaseNotice] {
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
            for section in Section::ALL
                .into_iter()
                .chain([Section::Alerts, Section::App])
            {
                ui.section = section;
                let (w, h) = ui.size(page);
                assert!(w <= width && w <= 728 && h <= 560, "oversized {w} {h}");
                let h = h + ui.max_scroll();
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
                        section == Section::Panel
                    );
                    assert_eq!(
                        targets.contains(Action::Detail(Detail::PlayerLook)),
                        section == Section::Player
                    );
                    if section != Section::Panel {
                        assert!(
                            !targets.0.iter().any(|e| matches!(
                                e.1,
                                Action::Media
                                    | Action::Battery
                                    | Action::Ai
                                    | Action::Speed
                                    | Action::Downloads
                                    | Action::Speaker
                                    | Action::Microphone
                                    | Action::Mixer
                                    | Action::PanelScale(..)
                                    | Action::Lock
                            )),
                            "{section:?}"
                        );
                    }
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
        let out = ui.audio.output.as_ref().unwrap().id;
        let mic = ui.audio.mic.as_ref().unwrap().id;
        for a in [
            Action::SelectPriority(Priority::Weekly),
            Action::ShowProvider(2),
            Action::NextProviders,
            Action::Device(Peripheral::Keyboard),
            Action::EditDevice(Peripheral::Keyboard),
            Action::LowNotice,
            Action::ReleaseNotice,
            Action::LanguageMenu,
            Action::Detail(Detail::Music),
            Action::Detail(Detail::Battery(crate::charge::Scope::Common)),
            Action::Mixer,
            Action::Speaker,
            Action::Microphone,
            Action::Mute(out),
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
            Action::Theme(crate::model::Appearance::Dark),
            Action::Theme(crate::model::Appearance::Light),
            Action::Theme(crate::model::Appearance::System),
        ] {
            assert!(reachable.contains(&a), "{a:?}");
        }
        assert!(
            !reachable
                .iter()
                .any(|a| matches!(a, Action::QuotaLayout(_)))
        );
    }
    #[test]
    fn actual_limits_layout_lives_in_taskbar_gallery_for_all_services_only() {
        let mut ui = Ui::demo(NOW);
        for detail in [
            Detail::Main,
            Detail::LimitStyle(None),
            Detail::LimitStyle(Some(0)),
        ] {
            ui.section = if detail == Detail::Main {
                Section::Limits
            } else {
                Section::Panel
            };
            ui.detail = detail;
            for width in [404, 706] {
                ui.max_width = width;
                let hits = disjoint_controls(&ui, 144);
                for layout in crate::model::QuotaStyle::ALL {
                    assert_eq!(
                        hits.0.iter().any(|e| e.1 == Action::QuotaLayout(layout)),
                        detail == Detail::LimitStyle(None)
                    );
                }
            }
        }
    }
    #[test]
    fn interactive_targets_are_disjoint_and_keyboard_reachable() {
        for ui in [Ui::demo(NOW), Ui::default()] {
            for page in [
                Some(Page::Limits),
                Some(Page::Media),
                Some(Page::Battery),
                Some(Page::Speed),
                Some(Page::Mixer),
                Some(Page::Downloads),
                Some(Page::Timers),
                Some(Page::System),
                Some(Page::Brightness),
                Some(Page::Settings),
                None,
            ] {
                let (w, h) = ui.size(page);
                let h = h + if page == Some(Page::Settings) {
                    ui.max_scroll()
                } else {
                    0
                };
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
            for style in indicators::STYLES {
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
    fn gentle_effects_reuse_the_mask_and_respect_reduced_motion() {
        let mut ui = Ui::demo(NOW);
        for dpi in [96, 120, 144, 192] {
            for style in indicators::STYLES {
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
                    Action::Refresh(usize::MAX),
                    Action::Open(Page::Settings),
                    Action::Refresh(0),
                ] {
                    let &(r, _) = hits.0.iter().find(|item| item.1 == a).unwrap();
                    assert_eq!(hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(a));
                }
                assert!(!hits.contains(Action::Close));
                for page in [
                    Page::Media,
                    Page::Battery,
                    Page::Mixer,
                    Page::Downloads,
                    Page::Speed,
                ] {
                    let (_, card_hits) = render(&ui, Some(page), dpi);
                    assert!(
                        !card_hits.contains(Action::Close),
                        "{page:?} must not show a close button"
                    );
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
        let language = std::env::var("BARLETS_PREVIEW_LANGUAGE")
            .ok()
            .and_then(|code| serde_json::from_value(serde_json::Value::String(code)).ok())
            .unwrap_or(crate::i18n::Language::Ru);
        crate::i18n::set_language(language);
        let filter = std::env::var("BARLETS_PREVIEW_ONLY").ok();
        let dir = std::path::Path::new("target/previews");
        std::fs::create_dir_all(dir).unwrap();
        for light in [true, false] {
            for dpi in [96, 144, 192] {
                for (name, page) in [
                    ("strip", None),
                    ("playing", Some(Page::Strip(Widget::Player))),
                    ("playing-artist", Some(Page::Strip(Widget::Player))),
                    ("limits", Some(Page::Limits)),
                    ("media", Some(Page::Media)),
                    ("speed", Some(Page::Speed)),
                    ("speed-live", Some(Page::Speed)),
                    ("speed-timeout", Some(Page::Speed)),
                    ("speed-empty", Some(Page::Speed)),
                    ("speed-strip", Some(Page::Strip(Widget::Speed))),
                    ("speed-traffic", Some(Page::Strip(Widget::Speed))),
                    ("downloads", Some(Page::Downloads)),
                    ("downloads-progress", Some(Page::Downloads)),
                    ("downloads-done", Some(Page::Downloads)),
                    ("downloads-error", Some(Page::Downloads)),
                    ("downloads-strip", Some(Page::Strip(Widget::Downloads))),
                    ("settings-downloads", Some(Page::Settings)),
                    ("settings-download-tools", Some(Page::Settings)),
                    ("settings-download-install", Some(Page::Settings)),
                    ("settings-download-queue", Some(Page::Settings)),
                    ("settings-download-history", Some(Page::Settings)),
                    ("settings-download-updates", Some(Page::Settings)),
                    ("settings-download-updates-narrow", Some(Page::Settings)),
                    ("settings-appearance", Some(Page::Settings)),
                    ("settings-appearance-narrow", Some(Page::Settings)),
                    ("settings-glyph-mouse", Some(Page::Settings)),
                    ("settings-glyph-keyboard", Some(Page::Settings)),
                    ("settings-glyph-headset", Some(Page::Settings)),
                    ("settings-glyph-bluetooth", Some(Page::Settings)),
                    ("settings-glyph-speaker", Some(Page::Settings)),
                    ("settings-glyph-controller", Some(Page::Settings)),
                    ("settings-glyph-mic", Some(Page::Settings)),
                    ("settings-glyph-narrow", Some(Page::Settings)),
                    ("settings-appearance-downloads", Some(Page::Settings)),
                    ("settings-player-look", Some(Page::Settings)),
                    ("settings-player-look-narrow", Some(Page::Settings)),
                    ("media-no-cover", Some(Page::Media)),
                    ("mixer", Some(Page::Mixer)),
                    ("mixer-outputs", Some(Page::Mixer)),
                    ("battery", Some(Page::Battery)),
                    ("settings", Some(Page::Settings)),
                    ("settings-display", Some(Page::Settings)),
                    ("settings-display-mixed", Some(Page::Settings)),
                    ("settings-general", Some(Page::Settings)),
                    ("settings-general-narrow", Some(Page::Settings)),
                    ("settings-panel", Some(Page::Settings)),
                    ("settings-panel-narrow", Some(Page::Settings)),
                    ("settings-panel-mini", Some(Page::Settings)),
                    ("settings-panel-mini-narrow", Some(Page::Settings)),
                    ("settings-panel-mixed", Some(Page::Settings)),
                    ("settings-artist", Some(Page::Settings)),
                    ("settings-title", Some(Page::Settings)),
                    ("settings-no-text", Some(Page::Settings)),
                    ("settings-display-narrow", Some(Page::Settings)),
                    ("settings-refresh", Some(Page::Settings)),
                    ("settings-hotkeys", Some(Page::Settings)),
                    ("settings-hotkeys-blank", Some(Page::Settings)),
                    ("settings-hotkeys-narrow", Some(Page::Settings)),
                    ("settings-hotkeys-record", Some(Page::Settings)),
                    ("settings-hotkeys-busy", Some(Page::Settings)),
                    ("settings-hotkeys-conflict", Some(Page::Settings)),
                    ("settings-record", Some(Page::Settings)),
                    ("meter", Some(Page::Strip(Widget::Mixer))),
                    ("meter-digit", Some(Page::Strip(Widget::Mixer))),
                    ("settings-sources", Some(Page::Settings)),
                    ("settings-sources-narrow", Some(Page::Settings)),
                    ("settings-player", Some(Page::Settings)),
                    ("settings-player-narrow", Some(Page::Settings)),
                    ("settings-devices", Some(Page::Settings)),
                    ("settings-ai-balance", Some(Page::Settings)),
                    ("settings-ai-offline", Some(Page::Settings)),
                    ("settings-taskbar-narrow", Some(Page::Settings)),
                    ("settings-level-colors", Some(Page::Settings)),
                    ("settings-level-colors-narrow", Some(Page::Settings)),
                    ("settings-level-gallery", Some(Page::Settings)),
                    ("battery-levels", Some(Page::Battery)),
                    ("limits-levels", Some(Page::Limits)),
                    ("strip-levels", None),
                    ("limits-profiles", Some(Page::Limits)),
                    ("strip-profiles", Some(Page::Strip(Widget::Limits))),
                    ("strip-profiles-mini", Some(Page::Strip(Widget::Limits))),
                    ("settings-profiles", Some(Page::Settings)),
                    ("accounts", Some(Page::Settings)),
                    ("accounts-auto", Some(Page::Settings)),
                    ("limits-auto", Some(Page::Limits)),
                    ("limits-aged", Some(Page::Limits)),
                    ("accounts-narrow", Some(Page::Settings)),
                    ("accounts-edit", Some(Page::Settings)),
                    ("accounts-entry", Some(Page::Settings)),
                    ("settings-ai-style", Some(Page::Settings)),
                    ("settings-ai-style-provider", Some(Page::Settings)),
                    ("settings-ai-style-narrow", Some(Page::Settings)),
                    ("settings-ai-style-many", Some(Page::Settings)),
                    ("strip-ai", Some(Page::Strip(Widget::Limits))),
                    ("settings-charge", Some(Page::Settings)),
                    ("identify-1", None),
                    ("identify-2", None),
                    ("settings-screens", Some(Page::Settings)),
                    ("settings-screens-four", Some(Page::Settings)),
                    ("settings-screens-four-mid", Some(Page::Settings)),
                    ("settings-screens-four-narrow", Some(Page::Settings)),
                    ("settings-screens-many", Some(Page::Settings)),
                    ("settings-system", Some(Page::Settings)),
                    ("settings-general-thin", Some(Page::Settings)),
                    ("settings-player-group", Some(Page::Settings)),
                    ("playing-pair", Some(Page::Strip(Widget::Player))),
                    ("playing-group", Some(Page::Strip(Widget::Player))),
                    ("settings-language", Some(Page::Settings)),
                    ("settings-accent", Some(Page::Settings)),
                    ("settings-bluetooth", Some(Page::Settings)),
                    ("settings-fixed", Some(Page::Settings)),
                    ("settings-screens-narrow", Some(Page::Settings)),
                    ("settings-screens-offline", Some(Page::Settings)),
                    ("settings-charge-narrow", Some(Page::Settings)),
                    ("settings-charge-device", Some(Page::Settings)),
                    ("settings-edit", Some(Page::Settings)),
                    ("settings-edit-narrow", Some(Page::Settings)),
                    ("settings-limits", Some(Page::Settings)),
                    ("settings-sound", Some(Page::Settings)),
                    ("settings-sound-narrow", Some(Page::Settings)),
                    ("toast-microphone", Some(Page::Notice)),
                    ("settings-network", Some(Page::Settings)),
                    ("settings-network-narrow", Some(Page::Settings)),
                    ("settings-network-history", Some(Page::Settings)),
                    ("settings-alerts", Some(Page::Settings)),
                    ("settings-alerts-no-charge", Some(Page::Settings)),
                    ("settings-updates", Some(Page::Settings)),
                    ("settings-updates-current", Some(Page::Settings)),
                    ("settings-updates-no-helper", Some(Page::Settings)),
                    ("settings-updates-no-helper-narrow", Some(Page::Settings)),
                    ("settings-updates-manual", Some(Page::Settings)),
                    ("settings-updates-auto", Some(Page::Settings)),
                    ("settings-update-notes", Some(Page::Settings)),
                    ("settings-update-notes-narrow", Some(Page::Settings)),
                    ("settings-update-stable", Some(Page::Settings)),
                    ("settings-update-narrow", Some(Page::Settings)),
                    ("settings-update-portable", Some(Page::Settings)),
                    ("settings-update-downloading", Some(Page::Settings)),
                    ("toast-update", Some(Page::Notice)),
                    ("toast-updated", Some(Page::Notice)),
                    ("toast", Some(Page::Notice)),
                    ("settings-narrow", Some(Page::Settings)),
                    ("mic", Some(Page::Strip(Widget::Microphone))),
                    ("clock", Some(Page::Limits)),
                    ("empty", Some(Page::Limits)),
                ] {
                    if filter
                        .as_ref()
                        .is_some_and(|s| !s.split(',').any(|item| item == name))
                    {
                        continue;
                    }
                    if dpi == 192
                        && !matches!(
                            name,
                            "playing-artist"
                                | "speed-strip"
                                | "speed-traffic"
                                | "playing"
                                | "identify-1"
                                | "identify-2"
                        )
                    {
                        continue;
                    }
                    let mut ui = if name == "empty" {
                        Ui::default()
                    } else {
                        Ui::demo(NOW)
                    };
                    ui.cfg.light = light;
                    ui.section = match name {
                        "settings-download-updates" | "settings-download-updates-narrow" => {
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                                ui.can_back = true;
                            }
                            sample::download_offers(&mut ui);
                            Section::Downloads
                        }
                        "settings-glyph-mouse"
                        | "settings-glyph-keyboard"
                        | "settings-glyph-headset"
                        | "settings-glyph-bluetooth"
                        | "settings-glyph-speaker"
                        | "settings-glyph-controller"
                        | "settings-glyph-mic"
                        | "settings-glyph-narrow" => {
                            let family = match name {
                                "settings-glyph-mic" => DeviceFamily::Microphone,
                                "settings-glyph-keyboard" => DeviceFamily::Keyboard,
                                "settings-glyph-headset" => DeviceFamily::Headset,
                                "settings-glyph-bluetooth" => DeviceFamily::Bluetooth,
                                "settings-glyph-speaker" => DeviceFamily::Speaker,
                                "settings-glyph-controller" => DeviceFamily::Controller,
                                "settings-glyph-narrow" => {
                                    ui.max_width = 404;
                                    ui.cfg.thin_icons = true;
                                    DeviceFamily::Keyboard
                                }
                                _ => DeviceFamily::Mouse,
                            };
                            ui.cfg
                                .icons
                                .devices
                                .set(DeviceFamily::Microphone, DeviceGlyph::Second);
                            ui.cfg
                                .icons
                                .devices
                                .set(DeviceFamily::Mouse, DeviceGlyph::Third);
                            ui.detail = Detail::DeviceIcons(family, None);
                            Section::Appearance
                        }
                        "settings-appearance"
                        | "settings-appearance-narrow"
                        | "settings-appearance-downloads" => {
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            if name.ends_with("downloads") {
                                ui.can_back = true;
                                ui.detail = Detail::Widget(Widget::Downloads);
                                ui.cfg.icons.downloads = crate::storage::DownloadIcon::CloudDown;
                            }
                            Section::Appearance
                        }
                        "settings-download-queue" => {
                            use crate::download::external::Tool;
                            sample::download_offers(&mut ui);
                            ui.download_panel.jobs.enqueue(Tool::Video, true);
                            ui.download_panel.jobs.enqueue(Tool::Gallery, true);
                            ui.download_panel.begin_tool();
                            ui.download_panel.jobs.progress(Tool::Video, 62);
                            Section::Downloads
                        }
                        "settings-downloads"
                        | "settings-download-tools"
                        | "settings-download-install"
                        | "settings-download-history" => {
                            ui.download_panel.tools = Some([true, name == "settings-downloads"]);
                            if name == "settings-download-history" {
                                ui.detail = Detail::History;
                                ui.download_panel.history = sample::download_history(NOW);
                            } else if name == "settings-download-install" {
                                use crate::download::external::Tool;
                                ui.download_panel.jobs.enqueue(Tool::Gallery, false);
                                ui.download_panel.begin_tool();
                                ui.download_panel.jobs.progress(Tool::Gallery, 62);
                            }
                            Section::Downloads
                        }
                        "downloads" | "downloads-progress" | "downloads-strip"
                        | "downloads-done" | "downloads-error" => {
                            use crate::download::{Error, Progress, Stage};
                            let d = &mut ui.download;
                            d.link.replace("https://example.org/alps.mp4");
                            ui.download_editing = name == "downloads";
                            match name {
                                "downloads-error" => d.stage = Stage::Failed(Error::Incomplete),
                                "downloads-progress" | "downloads-done" | "downloads-strip" => {
                                    d.name = "Afterglow in the Alps.mp4".into();
                                    d.cover = Some(sample::cover(1));
                                    d.progress = Progress {
                                        bytes: 80_600_000,
                                        total: Some(128_000_000),
                                        rate: 3_750_000,
                                        fraction: Some(0.63),
                                        index: 1,
                                        count: 1,
                                    };
                                    d.stage = Stage::Receiving;
                                    if name == "downloads-done" {
                                        d.stage = Stage::Done;
                                        d.file = Some(
                                            std::path::PathBuf::from(r"C:\Downloads").join(&d.name),
                                        );
                                        d.saved = 1;
                                        d.file_size = 128_000_000;
                                        d.progress.fraction = Some(1.);
                                        d.progress.bytes = 128_000_000;
                                    }
                                }
                                _ => {}
                            }
                            Section::Downloads
                        }
                        "media-no-cover" => {
                            ui.track.cover = None;
                            ui.track.name = "Yandex Music";
                            ui.track.source = Some(Kind::App);
                            Section::Player
                        }
                        "speed-traffic" => {
                            ui.cfg.speed = true;
                            ui.cfg.live_traffic = true;
                            ui.traffic = Some(crate::traffic::Rates {
                                down: 12_540_142,
                                up: 872_255,
                            });
                            Section::Network
                        }
                        "mixer-outputs" => {
                            ui.outputs = Some(OutputMenu::example());
                            Section::Sound
                        }
                        "settings-fixed" => {
                            ui.detail = Detail::PlayerLook;
                            Section::Player
                        }
                        "settings-language" => {
                            ui.language_menu = true;
                            Section::General
                        }
                        "settings-ai-balance" => {
                            ui.clients.push("DeepSeek");
                            ui.detail = Detail::LimitStyle(Some(5));
                            Section::Panel
                        }
                        "settings-ai-offline" => {
                            ui.clients.clear();
                            ui.data.clear();
                            ui.detail = Detail::LimitStyle(None);
                            Section::Panel
                        }
                        "limits-profiles"
                        | "strip-profiles"
                        | "settings-profiles"
                        | "accounts"
                        | "accounts-auto"
                        | "limits-auto"
                        | "limits-aged"
                        | "accounts-narrow"
                        | "accounts-edit"
                        | "accounts-entry"
                        | "strip-profiles-mini" => {
                            use crate::quota::Profile;
                            ui.cfg.level_colors = true;
                            ui.demo = false;
                            ui.clients.truncate(2);
                            ui.data.truncate(2);
                            let ru = language == crate::i18n::Language::Ru;
                            ui.data[0].profile =
                                Profile::new("one", if ru { "Личный" } else { "Personal" });
                            ui.data[0].profile.as_mut().unwrap().active = true;
                            let mut extra = ui.data[0].clone();
                            extra.profile =
                                Profile::new("two", if ru { "Работа" } else { "Studio" });
                            extra.captured = NOW - 17 * 60;
                            extra.rows[0].percent = Some(34.);
                            extra.rows[0].reset = Some(NOW + 2040);
                            extra.rows[1].percent = Some(84.);
                            extra.rows[1].reset = Some(NOW + 18 * 3600 + 5 * 60);
                            ui.data.insert(1, extra);
                            ui.cfg.priority = Priority::Short;
                            ui.cfg.adjust_limit(
                                None,
                                crate::charge::Change::Style(BatteryStyle::Number),
                            );
                            if name.ends_with("mini") {
                                ui.cfg
                                    .adjust_limit(None, crate::charge::Change::Size(Density::Mini));
                                ui.cfg.adjust_limit(
                                    None,
                                    crate::charge::Change::Style(BatteryStyle::Under),
                                );
                            }
                            if matches!(name, "accounts-auto" | "limits-auto" | "limits-aged") {
                                for (i, s) in ui.data.iter_mut().take(2).enumerate() {
                                    s.profile = Profile::new(
                                        &format!("local-{i:032x}"),
                                        &format!("#{}", i + 1),
                                    );
                                }
                                ui.data[0].profile.as_mut().unwrap().active = true;
                                if name == "limits-aged" {
                                    ui.data[1].captured = NOW - 7200;
                                }
                            }
                            if name.starts_with("accounts") {
                                ui.data[2].profile =
                                    Profile::new("third", if ru { "Основной" } else { "Personal" });
                                if name == "accounts-auto" {
                                    ui.data[2].profile = Profile::new(
                                        "local-00000000000000000000000000000009",
                                        "#1",
                                    );
                                }
                                ui.data[2].profile.as_mut().unwrap().active = true;
                                for (sample, mail) in ui.data.iter_mut().zip([
                                    "alex@work.example",
                                    "alex@home.example",
                                    "sam@studio.example",
                                ]) {
                                    if let Some(profile) = &mut sample.profile {
                                        profile.set_email(Some(mail));
                                    }
                                }
                                if name != "accounts-entry" {
                                    ui.detail = Detail::Accounts;
                                }
                                if name.ends_with("narrow") {
                                    ui.max_width = 404;
                                }
                                if name.ends_with("edit") {
                                    ui.accounts.edit = AccountEdit::new(&ui, 1);
                                }
                                Section::Limits
                            } else {
                                Section::Panel
                            }
                        }
                        "settings-level-colors"
                        | "settings-level-colors-narrow"
                        | "settings-level-gallery"
                        | "limits-levels"
                        | "battery-levels"
                        | "strip-levels" => {
                            ui.cfg.level_colors = true;
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            if name.ends_with("gallery") {
                                ui.detail = Detail::Battery(crate::charge::Scope::Common);
                            }
                            ui.devices.0[0].sample.battery = Some(Battery {
                                percent: 36,
                                charging: false,
                            });
                            ui.devices.0[2].sample.battery = Some(Battery {
                                percent: 14,
                                charging: false,
                            });
                            Section::Panel
                        }
                        "settings-taskbar-narrow" => {
                            ui.max_width = 404;
                            Section::Panel
                        }
                        "settings-ai-style"
                        | "settings-ai-style-narrow"
                        | "settings-ai-style-many"
                        | "settings-ai-style-provider" => {
                            use crate::charge::Change;
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            if name.ends_with("many") {
                                for &(id, _) in &CLIENTS[3..] {
                                    let mut snapshot = ui.data[0].clone();
                                    snapshot.provider = id.into();
                                    ui.data.push(snapshot);
                                }
                            }
                            let provider = if name.ends_with("many") {
                                Some(6)
                            } else if name.ends_with("provider") {
                                Some(1)
                            } else {
                                None
                            };
                            ui.detail = Detail::LimitStyle(provider);
                            ui.cfg
                                .adjust_limit(None, Change::Style(BatteryStyle::Contour));
                            if provider.is_some() {
                                ui.cfg.accent = crate::model::Accent::Lilac;
                                ui.cfg
                                    .adjust_limit(provider, Change::Style(BatteryStyle::Cells));
                                ui.cfg.adjust_limit(provider, Change::Size(Density::Mini));
                            }
                            Section::Panel
                        }
                        "strip-ai" => {
                            use crate::charge::Change;
                            ui.cfg
                                .adjust_limit(Some(0), Change::Style(BatteryStyle::Contour));
                            ui.cfg
                                .adjust_limit(Some(1), Change::Style(BatteryStyle::Cells));
                            ui.cfg
                                .adjust_limit(Some(2), Change::Style(BatteryStyle::Stack));
                            Section::Panel
                        }
                        "settings-accent" => {
                            ui.cfg.level_colors = false;
                            ui.cfg.adjust_limit(
                                None,
                                crate::charge::Change::Style(BatteryStyle::Ring),
                            );
                            ui.cfg.accent = crate::model::Accent::Lilac;
                            ui.cfg.style = BatteryStyle::Contour;
                            Section::Panel
                        }
                        "settings-bluetooth" => {
                            ui.detail = Detail::Bluetooth;
                            ui.accessories =
                                ["AirPods Pro", "MX Master 3S", "DualSense", "Keychron K3"]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, name)| crate::devices::bluetooth::Accessory {
                                        key: 1 + i as u64,
                                        name: name.into(),
                                        percent: [72, 40, 68, 81][i],
                                    })
                                    .collect();
                            ui.cfg.toggle_bluetooth_device(3);
                            Section::Devices
                        }
                        "settings-system" | "settings-general-thin" => {
                            ui.cfg.follow_windows = name == "settings-system";
                            ui.cfg.thin_icons = name.ends_with("thin");
                            Section::General
                        }
                        "playing-pair" | "playing-group" | "settings-player-group" => {
                            sample::players(&mut ui, if name.ends_with("pair") { 2 } else { 3 });
                            ui.cfg.fit_title = true;
                            Section::Player
                        }
                        "speed-empty" => {
                            ui.speed = Default::default();
                            Section::Network
                        }
                        "speed-live" | "speed-timeout" => {
                            use crate::speed::{Event, Failure, Phase};
                            ui.speed.begin();
                            ui.speed.live.started = std::time::Instant::now()
                                .checked_sub(std::time::Duration::from_secs(3));
                            ui.speed.apply(Event::Latency(22.8, 3.8), NOW);
                            for v in [111., 174., 312., 288., 442., 502., 479.] {
                                ui.speed.apply(Event::Rate(Phase::Download, v), NOW);
                            }
                            for v in [65., 188., 94., 203., 280.] {
                                ui.speed.apply(Event::Rate(Phase::Upload, v), NOW);
                            }
                            ui.speed.apply(Event::Progress(Phase::Upload, 80), NOW);
                            if name == "speed-timeout" {
                                ui.speed.apply(Event::Finished(Err(Failure::TimedOut)), NOW);
                            }
                            Section::Network
                        }
                        "playing-artist" => {
                            ui.cfg.fit_title = true;
                            ui.cfg.control_gap = 0;
                            ui.track.title = "Moon".into();
                            ui.track.artist = "Summer Echo".into();
                            Section::Player
                        }
                        "settings-sources" | "settings-sources-narrow" => {
                            ui.detail = Detail::Music;
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            ui.sessions = crate::music::Sources::example();
                            Section::Player
                        }
                        "settings-player"
                        | "settings-player-narrow"
                        | "settings-player-look"
                        | "settings-player-look-narrow" => {
                            if name.starts_with("settings-player-look") {
                                ui.detail = Detail::PlayerLook;
                                ui.cfg.motion = true;
                                ui.cfg.effect = Effect::Prism;
                            }
                            ui.cfg.fit_title = true;
                            ui.cfg.control_gap = 0;
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            Section::Player
                        }
                        "settings-screens"
                        | "settings-screens-four"
                        | "settings-screens-four-mid"
                        | "settings-screens-many"
                        | "settings-screens-four-narrow"
                        | "settings-screens-narrow"
                        | "settings-screens-offline" => {
                            use crate::screens::{Display, NoticeScreen, Route};
                            ui.detail = Detail::Screens;
                            ui.cfg.mixer = true;
                            ui.cfg.route(Widget::Player, Route::Secondary);
                            ui.cfg.route(Widget::Limits, Route::Both);
                            ui.cfg.route(Widget::Battery, Route::Secondary);
                            ui.cfg.screens.notice = NoticeScreen::Cursor;
                            ui.displays.resize(2, Display::default());
                            ui.displays[0] = Display {
                                id: 1,
                                x: 0,
                                y: 0,
                                width: 1920,
                                height: 1080,
                                dpi: 96,
                                taskbar: true,
                            };
                            if name.ends_with("narrow") {
                                ui.max_width = 404
                            }
                            if name.ends_with("-mid") {
                                ui.max_width = 624;
                            }
                            if !name.ends_with("offline") {
                                ui.displays[1] = Display {
                                    id: 2,
                                    x: 1920,
                                    ..ui.displays[0]
                                }
                            }
                            if name.contains("-four") || name.ends_with("-many") {
                                let total = if name.ends_with("-many") { 9 } else { 4 };
                                for i in 2..total {
                                    ui.displays.push(Display {
                                        id: (i + 1) as u64,
                                        x: if i == 2 { -2560 } else { 0 },
                                        y: if i == 2 { 0 } else { -1440 * (i - 2) },
                                        width: 2560,
                                        height: 1440,
                                        dpi: 144,
                                        taskbar: true,
                                    });
                                }
                                ui.cfg.toggle_screen(Widget::Battery, 2, &ui.displays);
                                ui.cfg.toggle_screen(Widget::Downloads, 3, &ui.displays);
                                ui.cfg.toggle_screen(Widget::Limits, 3, &ui.displays);
                                ui.cfg.set_notice_on(Some(3), &ui.displays);
                            }
                            Section::Panel
                        }
                        "settings-charge" | "settings-charge-narrow" | "settings-charge-device" => {
                            use crate::charge::{Change, Icon, Scope, Weight};
                            if name.ends_with("narrow") {
                                ui.max_width = 404
                            }
                            let scope = if name.ends_with("device") {
                                Scope::Device(Peripheral::Headset)
                            } else {
                                Scope::Common
                            };
                            ui.detail = Detail::Battery(scope);
                            ui.cfg
                                .adjust(Scope::Common, Change::Style(BatteryStyle::Contour));
                            if name.ends_with("device") {
                                ui.cfg.adjust(scope, Change::Style(BatteryStyle::Frame));
                                ui.cfg.adjust(scope, Change::Weight(Weight::Fine));
                                ui.cfg.adjust(scope, Change::Icon(Icon::Third));
                            }
                            Section::Panel
                        }
                        "settings-devices" => Section::Devices,
                        "settings-edit" | "settings-edit-narrow" => {
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            let mut draft = ui.cfg.profiles.edit(Peripheral::Headset);
                            draft.name.replace("HyperX");
                            draft.rank = 0;
                            draft.low = Some(30);
                            ui.device_draft = Some(draft);
                            Section::Devices
                        }
                        "settings-display-mixed" => Section::Panel,
                        "settings-general" | "settings-general-narrow" => {
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            Section::General
                        }
                        "settings-panel"
                        | "settings-panel-narrow"
                        | "settings-panel-mini"
                        | "settings-panel-mini-narrow"
                        | "settings-panel-mixed" => {
                            ui.cfg = crate::storage::Settings::first_run();
                            ui.cfg.light = light;
                            if name.contains("-mini") {
                                ui.cfg.set_panel_scale(Density::Mini);
                            } else if name.ends_with("mixed") {
                                ui.cfg.set_widget_size(Widget::Battery, Density::Compact);
                            }
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            Section::Panel
                        }
                        "settings-artist" | "settings-title" | "settings-no-text" => {
                            ui.cfg.set_player_artist(name == "settings-artist");
                            ui.cfg.set_player_title(name == "settings-title");
                            ui.cfg.fit_title = true;
                            Section::Player
                        }
                        "settings-display" | "settings-display-narrow" => {
                            ui.cfg.speed = true;
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            ui.cfg.mixer = true;
                            ui.cfg.microphone = true;
                            ui.cfg.set_panel_scale(Density::Mini);
                            Section::Panel
                        }
                        "settings-refresh" => {
                            ui.refreshes.example(Action::Rescan);
                            Section::Limits
                        }
                        "settings-hotkeys"
                        | "settings-hotkeys-blank"
                        | "settings-hotkeys-narrow"
                        | "settings-hotkeys-record"
                        | "settings-hotkeys-busy"
                        | "settings-hotkeys-conflict" => {
                            use crate::shortcut::{Hotkey, HotkeyAction as A, Modifiers};
                            if !name.ends_with("blank") {
                                for (action, chord) in [
                                    (A::Downloads, "Ctrl + Shift + D"),
                                    (A::Limits, "Alt + L"),
                                    (A::Battery, "Ctrl + Alt + B"),
                                    (A::Media, "F8"),
                                    (A::Mixer, "Ctrl + Alt + M"),
                                    (A::Microphone, "Ctrl + Shift + M"),
                                ] {
                                    ui.cfg.set_hotkey(
                                        action,
                                        Hotkey::try_from(chord.to_owned()).unwrap(),
                                    );
                                }
                            }
                            if name == "settings-hotkeys" || name.ends_with("narrow") {
                                ui.cfg.enable_hotkey(A::Media, false);
                            }
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                                ui.cfg.set_hotkey(
                                    A::Speed,
                                    Hotkey::try_from("Ctrl + Alt + Shift + Num 9".to_string())
                                        .unwrap(),
                                );
                            }
                            if name.ends_with("record") {
                                ui.recording = Some(Recording {
                                    action: A::Mixer,
                                    held: Modifiers {
                                        ctrl: true,
                                        shift: true,
                                        ..Default::default()
                                    },
                                });
                            }
                            if name.ends_with("conflict") {
                                ui.recording = Some(Recording {
                                    action: A::Mixer,
                                    held: Modifiers::default(),
                                });
                                ui.key_conflict = Some(A::Limits);
                                ui.status = crate::tr!(hotkey_conflict, action = A::Limits.title());
                            }
                            if name.ends_with("busy") {
                                ui.key_unavailable[A::Battery as usize] = true;
                            }
                            Section::Hotkeys
                        }
                        "settings-record" => {
                            ui.recording = Some(Recording {
                                action: HotkeyAction::Microphone,
                                held: Default::default(),
                            });
                            Section::Hotkeys
                        }
                        "meter" | "meter-digit" => {
                            ui.master_level = Some(68);
                            Section::Sound
                        }
                        "settings-limits" => Section::Limits,
                        "settings-sound" => Section::Sound,
                        "settings-sound-narrow" => {
                            ui.max_width = 404;
                            Section::Sound
                        }
                        "toast-microphone" => {
                            ui.notice =
                                Some(crate::notice::Notice::Microphone { muted: Some(true) });
                            Section::Sound
                        }
                        "settings-network" => Section::Network,
                        "settings-network-narrow" | "settings-network-history" => {
                            ui.cfg.speed = true;
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            let samples = ui.speed.history.clone();
                            ui.speed.history = (0..23)
                                .map(|i| crate::speed::Reading {
                                    finished: NOW - i * 2580,
                                    ..samples[i as usize % 4]
                                })
                                .collect();
                            Section::Network
                        }
                        "settings-alerts" => Section::Alerts,
                        "settings-alerts-no-charge" => {
                            ui.cfg.low_notice = false;
                            ui.cfg.check_updates = false;
                            Section::Alerts
                        }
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
                        "toast-updated" => {
                            ui.notice = Some(crate::notice::Notice::Updated);
                            Section::App
                        }
                        "settings-updates-current" => Section::App,
                        "settings-updates-no-helper" | "settings-updates-no-helper-narrow" => {
                            ui.program = Default::default();
                            ui.demo = false;
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            Section::App
                        }
                        "settings-updates-manual" | "settings-updates-auto" => {
                            let auto = name == "settings-updates-auto";
                            ui.cfg.check_updates = auto;
                            ui.cfg.auto_install = auto;
                            Section::App
                        }
                        "settings-update-notes"
                        | "settings-update-notes-narrow"
                        | "settings-update-stable" => {
                            if name.ends_with("narrow") {
                                ui.max_width = 404;
                            }
                            ui.detail = Detail::Release(if name.ends_with("stable") {
                                crate::updates::Release::ALL[1]
                            } else {
                                crate::updates::Release::ALL[0]
                            });
                            Section::App
                        }
                        "settings-update-portable" | "settings-update-downloading" => {
                            ui.program.installed = false;
                            ui.program.portable = true;
                            ui.cfg.auto_install = true;
                            if name.ends_with("downloading") {
                                ui.program.activity = crate::updates::Activity::Downloading;
                            }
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
                        _ => Section::Panel,
                    };
                    if ui.detail.indicator_link().is_some()
                        || matches!(
                            name,
                            "settings-level-colors"
                                | "settings-level-colors-narrow"
                                | "settings-accent"
                        )
                    {
                        ui.section = Section::Appearance;
                    }
                    ui.cfg.clock = name == "clock";
                    ui.light_bar = light;
                    let s = if name == "meter" {
                        let (w, h) = Ui::METER_SIZE;
                        let mut s = Surface::new(w, h, dpi).unwrap();
                        ui.draw_master_meter(&mut s, 68);
                        s
                    } else if let Some(number) = name.strip_prefix("identify-") {
                        let display = crate::screens::Display {
                            width: 1920,
                            height: 1080,
                            dpi,
                            ..Default::default()
                        };
                        Ui::display_label(number.parse().unwrap(), display, light).unwrap()
                    } else {
                        render(&ui, page, dpi).0
                    };
                    viewport_tests::save_preview(
                        &s,
                        light,
                        &dir.join(format!(
                            "{name}-{}-{dpi}.png",
                            if light { "light" } else { "dark" }
                        )),
                    );
                }
            }
        }
    }

    #[test]
    fn strip_hover_background_appears_only_on_icon_only_speed_mixer_and_mic() {
        let draw_strip = |ui: &Ui, widget: Widget, hover: Option<Action>| -> Vec<u32> {
            let page = Some(Page::Strip(widget));
            let (w, h) = ui.size(page);
            let mut s = Surface::new(w, h, 96).unwrap();
            ui.draw(&mut s, page, NOW, hover);
            s.pixels().to_vec()
        };
        for light in [false, true] {
            let mut ui = Ui::demo(NOW);
            ui.light_bar = light;
            ui.cfg.motion = false;
            ui.cfg.speed = true;
            ui.cfg.mixer = true;
            ui.cfg.speaker = true;
            ui.cfg.microphone = true;
            ui.cfg.downloads = true;

            // Player (single): no hover fill on widget body; transport buttons draw a compact centered squircle.
            let base = draw_strip(&ui, Widget::Player, None);
            assert_eq!(
                draw_strip(&ui, Widget::Player, Some(Action::Open(Page::Media))),
                base
            );
            let (pw, ph) = ui.size(Some(Page::Strip(Widget::Player)));
            let pw = pw as usize;
            assert_eq!(ph, 40);
            for button in [Transport::Previous, Transport::Toggle, Transport::Next] {
                let hovered = draw_strip(&ui, Widget::Player, Some(Action::Control(button)));
                assert_ne!(
                    hovered, base,
                    "player {button:?} light={light} should draw compact hover background"
                );
                let changed_rows: Vec<_> = (0..40usize)
                    .filter(|&y| hovered[y * pw..(y + 1) * pw] != base[y * pw..(y + 1) * pw])
                    .collect();
                assert!(!changed_rows.is_empty());
                assert!(
                    *changed_rows.first().unwrap() >= 8 && *changed_rows.last().unwrap() < 32,
                    "player {button:?} light={light} hover should stay centered and compact, got rows {:?}",
                    (changed_rows.first(), changed_rows.last())
                );
            }

            // Player (grouped): no hover fill on open cell; compact centered hover on toggle button.
            let mut grouped = Ui::demo(NOW);
            grouped.light_bar = light;
            grouped.cfg.motion = false;
            sample::players(&mut grouped, 2);
            let g_base = draw_strip(&grouped, Widget::Player, None);
            let sid = grouped.players[0].0.session_id;
            let rev = grouped.players[0].0.revision;
            assert_eq!(
                draw_strip(&grouped, Widget::Player, Some(Action::OpenPlayer(sid))),
                g_base
            );
            let (gw, _) = grouped.size(Some(Page::Strip(Widget::Player)));
            let gw = gw as usize;
            let g_hovered = draw_strip(
                &grouped,
                Widget::Player,
                Some(Action::PlayerControl(rev, Transport::Toggle)),
            );
            assert_ne!(
                g_hovered, g_base,
                "grouped toggle light={light} should draw compact hover background"
            );
            let g_rows: Vec<_> = (0..40usize)
                .filter(|&y| g_hovered[y * gw..(y + 1) * gw] != g_base[y * gw..(y + 1) * gw])
                .collect();
            assert!(
                *g_rows.first().unwrap() >= 8 && *g_rows.last().unwrap() < 32,
                "grouped toggle light={light} hover should stay compact, got rows {:?}",
                (g_rows.first(), g_rows.last())
            );

            // AI Limits, Devices (Battery), and Downloads: no hover fill.
            for (widget, page) in [
                (Widget::Limits, Page::Limits),
                (Widget::Battery, Page::Battery),
                (Widget::Downloads, Page::Downloads),
            ] {
                let base = draw_strip(&ui, widget, None);
                assert_eq!(
                    draw_strip(&ui, widget, Some(Action::Open(page))),
                    base,
                    "{widget:?} light={light} should not draw hover background"
                );
            }

            // Speedtest showing last rates, live traffic, or running percentage: no hover fill.
            ui.cfg.show_rates = true;
            ui.cfg.live_traffic = false;
            assert_eq!(
                draw_strip(&ui, Widget::Speed, Some(Action::Open(Page::Speed))),
                draw_strip(&ui, Widget::Speed, None),
                "speed with rates light={light}"
            );
            ui.cfg.live_traffic = true;
            assert_eq!(
                draw_strip(&ui, Widget::Speed, Some(Action::Open(Page::Speed))),
                draw_strip(&ui, Widget::Speed, None),
                "speed with live traffic light={light}"
            );
            ui.cfg.live_traffic = false;
            ui.cfg.show_rates = false;
            assert!(ui.speed.begin());
            assert_eq!(
                draw_strip(&ui, Widget::Speed, Some(Action::Open(Page::Speed))),
                draw_strip(&ui, Widget::Speed, None),
                "speed while running light={light}"
            );
            ui.speed.running = None;

            // Speedtest in icon-only mode: keeps hover background.
            assert_ne!(
                draw_strip(&ui, Widget::Speed, Some(Action::Open(Page::Speed))),
                draw_strip(&ui, Widget::Speed, None),
                "icon-only speed light={light} must keep hover background"
            );

            // Single-icon Mixer, Speaker, and Microphone widgets: keep hover background.
            assert_ne!(
                draw_strip(&ui, Widget::Mixer, Some(Action::Open(Page::Mixer))),
                draw_strip(&ui, Widget::Mixer, None),
                "mixer light={light} must keep hover background"
            );
            let speaker_action = ui
                .audio
                .output
                .as_ref()
                .map_or(Action::Open(Page::Mixer), |o| Action::Mute(o.id));
            assert_ne!(
                draw_strip(&ui, Widget::Speaker, Some(speaker_action)),
                draw_strip(&ui, Widget::Speaker, None),
                "speaker light={light} must keep hover background"
            );
            let mic_action = ui
                .audio
                .mic
                .as_ref()
                .map_or(Action::Open(Page::Mixer), |m| Action::Mute(m.id));
            assert_ne!(
                draw_strip(&ui, Widget::Microphone, Some(mic_action)),
                draw_strip(&ui, Widget::Microphone, None),
                "microphone light={light} must keep hover background"
            );
        }
    }
}
