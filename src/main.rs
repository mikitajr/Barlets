#![windows_subsystem = "windows"]
//! UI thread, window events, visibility and scheduling.
mod account_control;
mod audio_control;
mod brightness_control;
mod device_edit;
mod download_control;
mod drag;
mod glance;
mod hotkeys;
mod insight_control;
mod master;
mod mic_activity;
mod motion;
mod panels;
mod player_audio;
mod player_controls;
mod profile_control;
mod refresh_control;
mod reporting;
mod slider;
mod system_control;
mod time_control;
mod tool_input;
use motion::{T_EXPOSURE, T_SELECTOR, VISIBILITY};
mod native;
mod nav;
mod scrub;
use scrub::T_PLAYHEAD;
mod toast;
mod updater;
mod worker;

use barlets::{
    devices::Sample,
    layout::Widget,
    model::{Filter, animate},
    quota::CLIENTS,
    screens::NoticeScreen,
    storage::{self, wide},
    view::{Action, Detail, DownloadAction, Page, Section, Ui},
};
use native::{Tray, Window};
use std::{
    cell::RefCell,
    mem::size_of,
    ptr::{null, null_mut},
    sync::mpsc::Receiver,
};
use windows_sys::Win32::{
    Foundation::*,
    UI::{
        Accessibility::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::NIN_SELECT,
        WindowsAndMessaging::*,
    },
};
use worker::{Hardware, Media, Relay, Update};
const DISMISS: u32 = WM_APP + 3;
const REQUEST: u32 = WM_APP + 4;
const REPOSITION: u32 = WM_APP + 5;

const T_FRAME: usize = 1;
const T_TIME: usize = 2;
const T_STOP: usize = 3;
const T_MESSAGE: usize = 4;
const T_POSITION: usize = 5;
const T_SETTLE: usize = 19;
const T_IDENTIFY: usize = 22;
const T_SPEED_VIEW: usize = 13;
const T_DRAG: usize = 6;
const T_OUTSIDE: usize = 7;
const T_IMPORT: usize = 8;
const MOUSE_LEAVE: u32 = 0x02a3;
fn watch_leave(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // TrackMouseEvent consumes the request immediately. Windows posts at most
    // one leave message, even if a click renews an existing hover request.
    unsafe {
        TrackMouseEvent(&mut track);
    }
}
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn with_age_refresh(scheduled: Option<i64>, charge: Option<i64>) -> Option<i64> {
    scheduled.into_iter().chain(charge).min()
}
#[cfg(test)]
mod scheduling_tests {
    use super::*;
    #[cfg(feature = "local-preview")]
    #[test]
    #[ignore = "requires a separate Windows desktop without Barlets"]
    fn preview_recognizes_the_installer_and_stable_copy_but_never_acts_on_them() {
        let mut mode = Mode::args();
        assert_eq!(mode.class, storage::CLASS);
        assert!(mode.preview());
        assert!(!mode.yields_to_stable());
        for class in ["Barlets.Setup.v1", storage::STABLE_CLASS] {
            let mut peer = Window::new(class, Some(DefWindowProcW), false).unwrap();
            assert!(mode.yields_to_stable());
            mode.demo = true;
            assert!(!mode.yields_to_stable());
            mode.demo = false;
            assert_ne!(unsafe { IsWindow(peer.raw) }, 0);
            peer.destroy();
            assert!(!mode.yields_to_stable());
        }
    }

    #[test]
    fn a_device_age_tick_preserves_an_earlier_quota_reset() {
        for (next, expected) in [(None, 60), (Some(2), 2), (Some(60), 60), (Some(120), 60)] {
            assert_eq!(with_age_refresh(next, Some(60)), Some(expected));
            assert_eq!(with_age_refresh(next, None), next);
        }
    }
}

struct Mode {
    class: String,
    updates: bool,
    demo: bool,
    smoke: bool,
    sample: Option<String>,
    duration: u32,
    initial: Option<Page>,
}
impl Mode {
    fn args() -> Self {
        let args: Vec<_> = std::env::args().skip(1).collect();
        let flag = |name: &str| args.iter().any(|a| a == name);
        let smoke = flag("--smoke");
        let sample = args
            .iter()
            .position(|a| a == "--sample")
            .and_then(|i| args.get(i + 1))
            .cloned();
        let scenario = sample.as_deref().unwrap_or("");
        let demo = flag("--demo")
            || smoke
            || matches!(
                scenario,
                "animation"
                    | "limits"
                    | "settings"
                    | "settings-only"
                    | "media"
                    | "static"
                    | "ambient"
                    | "first-run"
                    | "contour"
                    | "dual"
                    | "dual-play"
                    | "players"
                    | "tools"
                    | "monitor"
                    | "monitor-card"
            );
        let initial = if flag("--settings")
            || flag("--updates")
            || matches!(scenario, "settings" | "settings-only")
        {
            Some(Page::Settings)
        } else if flag("--mixer") || scenario == "mixer" {
            Some(Page::Mixer)
        } else if flag("--brightness") {
            Some(Page::Brightness)
        } else if flag("--timers") {
            Some(Page::Timers)
        } else if flag("--system-monitor") || scenario == "monitor-card" {
            Some(Page::System)
        } else if flag("--downloads") {
            Some(Page::Downloads)
        } else if flag("--speed") {
            Some(Page::Speed)
        } else if flag("--media") || scenario == "media" {
            Some(Page::Media)
        } else if flag("--battery") {
            Some(Page::Battery)
        } else if flag("--limits") || scenario == "limits" || flag("--demo") {
            Some(Page::Limits)
        } else {
            None
        };
        let class = if smoke {
            "Barlets.Smoke.v1".into()
        } else if sample.is_some() {
            format!("Barlets.Sample.{}", std::process::id())
        } else if demo {
            "Barlets.Demo.v1".into()
        } else {
            storage::CLASS.into()
        };
        let duration = if scenario == "settings-only" {
            0 // This interactive sample exits when the user closes the one window.
        } else if sample.is_some() {
            args.last()
                .and_then(|x| x.parse::<u32>().ok())
                .unwrap_or(30)
                .clamp(2, 3700)
        } else {
            0
        };
        Self {
            class,
            updates: flag("--updates"),
            demo,
            smoke,
            sample,
            duration,
            initial,
        }
    }
    fn preview(&self) -> bool {
        storage::PREVIEW && !self.isolated()
    }
    fn yields_to_stable(&self) -> bool {
        // Only a developer build yields. Never post to the stable window or
        // ask an installed copy to exit on behalf of the preview.
        self.preview()
            && [storage::STABLE_CLASS, "Barlets.Setup.v1"]
                .iter()
                .any(|name| {
                    // FindWindowW only borrows the NUL-terminated class during the call.
                    unsafe { !FindWindowW(wide(name).as_ptr(), null()).is_null() }
                })
    }
    fn isolated(&self) -> bool {
        self.demo || self.sample.is_some()
    }
    /// Benchmark only live read-only system data on top of the same quiet
    /// synthetic desktop. Device writes, account access, hotkeys and persistence
    /// all stay isolated, just like in the other demo scenarios.
    fn sample_meters(&self) -> bool {
        matches!(
            self.sample.as_deref(),
            Some("tools" | "monitor" | "monitor-card")
        ) && !self.smoke
    }
    fn settings_only(&self) -> bool {
        self.sample.as_deref() == Some("settings-only")
    }
}
struct Host {
    ui: Ui,
    light_control: brightness_control::Control,
    system_control: system_control::Control,
    time_control: time_control::Control,
    mic_activity: mic_activity::Control,
    tool_input: tool_input::Input,
    reflow: panels::Reflow,
    profile_file: profile_control::Files,
    updater: updater::Controller,
    usage: Option<Box<barlets::usage::Session>>,
    control: Window,
    slots: Vec<[Window; barlets::layout::N]>,
    desktop: native::Desktop,
    origin: usize,
    drag: Option<drag::Drag>,
    card_drag: Option<drag::CardDrag>,
    card_dragged: bool,
    anchor: Option<Widget>,
    fly: Window,
    toast: toast::Toast,
    glance: glance::Preview,
    labels: Vec<native::identify::Label>,
    page: Option<Page>,
    mode: Mode,
    tx: Relay,
    rx: Receiver<Update>,
    media: Option<Media>,
    hardware: Option<Hardware>,
    scrub: Option<scrub::Scrub>,
    pending_seek: Option<scrub::PendingSeek>,
    slider: Option<slider::Slider>,
    controls: audio_control::Controls,
    hotkeys: hotkeys::Registrations,
    master: master::Master,
    player_audio: player_audio::PlayerAudio,
    peaks: worker::peaks::Peaks,
    speed: Option<worker::SpeedJob>,
    traffic: Option<worker::Traffic>,
    traffic_view: motion::TrafficView,
    tray: Option<Tray>,
    created: u32,
    shell_events: ShellEvents,
    changed: u32,

    popup_epoch: usize,
    pointer_was_down: bool,
    xbuttons_were_down: (bool, bool),
    nav: nav::NavHistory,
    down: Option<(HWND, Action)>,
    period: u32,
    exposure: Option<motion::Exposure>,
    ticks: u32,
    highlights: u64,
    system_motion: bool,
    slide_start: std::time::Instant,

    frames: u64,
    strip_paints: u64,
    card_paints: u64,
    readings: u32,
    charge_deadline: Option<i64>,
    low_charge: barlets::devices::LowCharge,
    attempts: [i64; 2],
    scans: refresh_control::Scans,
    transfer: download_control::Transfer,
}
impl Host {
    fn new(mode: Mode) -> Option<Self> {
        let initial_cfg = if mode.demo || mode.sample.is_some() {
            storage::Settings::default()
        } else {
            storage::settings()
        };
        barlets::i18n::set_language(initial_cfg.language);
        let control = Window::new(&mode.class, Some(procedure), false)?;
        let fly = Window::new(
            &if mode.smoke {
                "Barlets.Smoke.Flyout.v1".into()
            } else {
                format!("{}.Flyout", mode.class)
            },
            Some(procedure),
            true,
        )?;
        let (tx, rx) = Relay::channel(control.raw as usize);
        let mut ui = if mode.demo {
            Ui::demo(now())
        } else {
            Ui {
                cfg: initial_cfg,

                devices: storage::devices(now()),
                speed: storage::speed(now()),

                ..Ui::default()
            }
        };
        if let Some(s) = mode.sample.as_deref() {
            ui.cfg = if s == "first-run" {
                storage::Settings::first_run()
            } else {
                storage::Settings::default()
            };
            if mode.sample_meters() {
                ui.track.playing = false;
                ui.cfg.system = true;
                if s == "tools" {
                    ui.cfg.brightness = true;
                    ui.cfg.timers = true;
                    ui.mic_recent = false;
                    ui.cfg
                        .set_display_mode(Widget::Microphone, barlets::visibility::Mode::Auto);
                }
            }
            if s == "traffic" {
                ui.cfg.speed = true;
                ui.cfg.live_traffic = true;
            }
            if s == "microphone" {
                ui.cfg
                    .set_display_mode(Widget::Microphone, barlets::visibility::Mode::Always);
            }
            if s == "players" {
                barlets::view::sample::players(&mut ui, 3);
            }
            if mode.settings_only() {
                ui.cfg.downloads = true;
                ui.cfg.speed = true;
                ui.cfg.mixer = true;
                ui.cfg.fit_title = true;
                ui.cfg.control_gap = 0;
                ui.sessions = barlets::music::Sources::example();
                ui.section = Section::Player;
            }
            if s == "idle" {
                ui.cfg.filter = Filter::Spotify;
                ui.cfg.motion = false;
            }
            if matches!(s, "dual" | "contour" | "dual-play") {
                ui.cfg.style = barlets::model::BatteryStyle::Contour;
                if s != "contour" {
                    for item in barlets::layout::ALL {
                        ui.cfg.route(item, barlets::screens::Route::Both);
                    }
                }
            }
            if matches!(
                s,
                "static" | "ambient" | "first-run" | "settings" | "dual" | "contour"
            ) {
                ui.track.playing = false;
            }
        }
        if mode.demo
            && let Some(id) =
                std::env::args().find_map(|s| s.strip_prefix("--look=").map(str::to_owned))
            && let Some(look) = barlets::model::QuotaStyle::ALL
                .into_iter()
                .find(|t| t.slug() == id)
        {
            ui.cfg.quota_style = look;
            ui.cfg.light = look == barlets::model::QuotaStyle::Paper;
        }
        if ui.cfg.follow_windows {
            ui.cfg.resolve_windows(native::light_apps())
        }
        let created = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
        let changed = unsafe { RegisterWindowMessageW(wide(storage::CHANGE).as_ptr()) };
        let tray = if mode.smoke || mode.demo {
            None
        } else {
            Tray::add(control.raw)
        };
        let system_motion =
            native::system_motion() && !matches!(mode.sample.as_deref(), Some("idle" | "static"));
        if mode.updates {
            ui.section = Section::App;
        }
        let updater = updater::Controller::new(&mut ui.program, mode.isolated());
        let transfer = download_control::Transfer::new(mode.isolated());
        let low_charge = if !mode.isolated() && ui.cfg.low_notice {
            storage::alerts(now())
        } else {
            Default::default()
        };
        Some(Self {
            ui,
            light_control: Default::default(),
            system_control: Default::default(),
            time_control: time_control::Control::new(mode.isolated()),
            mic_activity: Default::default(),
            tool_input: Default::default(),
            reflow: Default::default(),
            profile_file: Default::default(),
            updater,
            usage: None,
            control,
            desktop: native::Desktop::default(),
            origin: 0,
            slots: Vec::new(),
            drag: None,
            card_drag: None,
            card_dragged: false,
            anchor: None,
            fly,
            toast: Default::default(),
            glance: Default::default(),
            labels: Vec::new(),
            page: None,
            mode,
            tx,
            rx,
            media: None,
            hardware: None,
            scrub: None,
            pending_seek: None,
            slider: None,
            controls: Default::default(),
            hotkeys: Default::default(),
            master: Default::default(),
            player_audio: Default::default(),
            peaks: Default::default(),
            speed: None,
            traffic: None,
            traffic_view: Default::default(),
            tray,
            created,
            shell_events: ShellEvents::attach(),
            changed,

            popup_epoch: 0,
            pointer_was_down: false,
            xbuttons_were_down: (false, false),
            nav: nav::NavHistory::default(),
            down: None,
            period: 0,
            exposure: None,
            ticks: 0,
            highlights: 0,
            system_motion,
            slide_start: std::time::Instant::now(),

            frames: 0,
            strip_paints: 0,
            card_paints: 0,
            readings: 0,
            charge_deadline: None,
            low_charge,
            attempts: [0; 2],
            scans: Default::default(),
            transfer,
        })
    }
    fn start(&mut self) {
        if self.ui.cfg.ai && !self.mode.demo {
            self.discover_ai();
        }
        if self.ui.cfg.media && !self.mode.isolated() {
            self.discover_music();
        }
        let alerts = self.time_startup();
        if self.mode.sample_meters() && self.ui.cfg.timers {
            use barlets::timers::Command;
            self.time_action(Command::SetCountdown(3_900));
            self.time_action(Command::CountdownToggle);
        }
        self.sync_mic_activity();
        self.sync_workers();
        self.restore_hotkeys();
        self.sync_audio();
        self.reload();
        self.layout();
        self.dispatch_time(alerts);
        if let Some(p) = self.mode.initial {
            self.open_card(p, false);
        }
        self.restore_usage();
        if self.mode.duration > 0 {
            unsafe {
                SetTimer(self.control.raw, T_STOP, self.mode.duration * 1000, None);
            }
        }
    }
    fn sync_workers(&mut self) {
        if self.mode.demo {
            return;
        }
        let enabled = worker::Probes::from_settings(&self.ui.cfg);
        if !enabled.bluetooth || !self.ui.cfg.battery {
            self.ui.accessories.clear();
        }
        if self.ui.cfg.battery {
            for (state, active) in self.ui.devices.0.iter_mut().zip(enabled.hid) {
                if !active && state.present() {
                    let product = state.sample.product;
                    let model = state.sample.model;
                    state.sample = Sample::status(
                        if state.sample.connection == barlets::devices::Connection::Usb {
                            barlets::devices::Connection::Usb
                        } else {
                            barlets::devices::Connection::Detected
                        },
                    );
                    state.sample.product = product;
                    state.sample.model = model;
                }
            }
            if let Some(h) = &mut self.hardware {
                h.set_skip_extras(self.ui.cfg.hidden_devices.clone());
                self.ui.probing |= h.configure(enabled);
            } else {
                self.ui.probing = true;
                self.hardware = Some(Hardware::start(
                    self.tx.clone(),
                    enabled,
                    self.ui.devices.clone(),
                    !self.mode.isolated(),
                    self.ui.cfg.hidden_devices.clone(),
                ));
            }
        } else {
            self.hardware = None;
            self.ui.refreshes.cancel(Action::ReadDevices);
            self.ui.probing = false;
            for state in &mut self.ui.devices.0 {
                state.sample = Sample::default();
            }
            self.ui.devices.1.clear();
        }
        if self.ui.cfg.media {
            if let Some(m) = &mut self.media {
                m.filter(self.ui.cfg.music())
            } else {
                self.media = Some(Media::start(self.tx.clone(), self.ui.cfg.music()));
            }
        } else {
            self.media = None;
            self.ui.sessions = Default::default();
            self.ui.players.clear();
            self.ui.track = Default::default();
            self.ui.timeline = None;
        }
    }
    fn reload(&mut self) {
        if self.mode.demo {
            return;
        }
        if !self.ui.cfg.ai {
            self.scans.reload_queued = false;
            self.ui.data.clear();
            self.ui.group = 0;
        } else if self.scans.loading {
            // Several profile writers may signal together. Follow the in-flight
            // scan with one final read so an older result cannot win the race.
            self.scans.reload_queued = true;
        } else {
            self.scans.loading = self.tx.load_quotas();
        }
    }
    fn open(&mut self, page: Page) {
        self.finish_collapse();
        let from_glance = self.page.is_none()
            && !self.fly.visible()
            && self.glance.can_expand(self.origin, self.anchor, page);
        self.open_card(page, from_glance)
    }
    fn open_card(&mut self, page: Page, from_glance: bool) {
        self.step_expansion(true);
        if from_glance {
            self.glance.remember_expanded();
            self.clear_nav();
        } else {
            self.glance.last_expanded = None;
            self.hide_glance();
        }
        self.cancel_light_drag();
        if self.page != Some(page) {
            self.ui.pinned = false;
        }
        self.opened(page);
        self.cancel_slider();
        self.ui.language_menu = false;
        self.labels.clear();
        self.leave_editors();
        self.end_slide();
        self.hide_notice();
        self.ui.device_draft = None;
        self.ui.detail = Detail::Main;
        self.ui.recording = None;
        self.cancel_scrub();
        self.down = None;
        self.ui.status.clear();
        self.fly.focus = None;
        self.popup_epoch = self.popup_epoch.wrapping_add(1);
        self.ui.scroll = 0;
        self.ui.speed_page = 0;
        self.ui.device_page = 0;
        self.ui.provider_page = 0;
        self.ui.screen_page = 0;
        self.page = Some(page);
        if page == Page::Brightness {
            self.brightness_open();
        }
        if page == Page::Settings && self.ui.section == Section::Downloads {
            self.discover_tools();
        }
        if page == Page::Downloads {
            self.ui.download_editing = true;
            self.ui.download.unread = false;
            self.repaint_widget(Widget::Downloads);
        }
        if !self.mode.isolated()
            && (page == Page::Media
                || (page == Page::Settings && self.ui.section == Section::Player))
        {
            self.discover_music();
        }
        self.sync_audio();
        if !self.ui.pinned && !self.mode.smoke && self.mode.sample.is_none() {
            self.pointer_was_down = native::mouse_down();
            self.xbuttons_were_down = native::xbuttons_down();
            // The desktop, title bars and other MA_NOACTIVATE surfaces need not send
            // WM_ACTIVATE. Check the physical button only while a flyout is visible.
            unsafe {
                SetTimer(self.control.raw, T_OUTSIDE, 30, None);
            }
        }
        if page == Page::Limits {
            self.ui.group = 0;
            self.reload();
            self.check_accounts();
        }
        self.present_card(true, from_glance);
        if from_glance {
            self.hide_glance();
        }
        self.schedule();
    }
    fn outside(&mut self) {
        if self.ui.download.folder_busy || self.profile_dialog_open() || self.ui.pinned {
            return;
        }
        if self.page.is_none() && self.ui.notice.is_none() {
            unsafe {
                KillTimer(self.control.raw, T_OUTSIDE);
            }
            return;
        }
        if self.drag.is_some() || self.card_drag.is_some() {
            return;
        }
        let x_now = native::xbuttons_down();
        let x_prev = self.xbuttons_were_down;
        self.xbuttons_were_down = x_now;
        if self.page.is_some() && ((x_now.0 && !x_prev.0) || (x_now.1 && !x_prev.1)) {
            let at = native::cursor();
            let over_owned =
                self.fly.contains(at) || self.slots.iter().flatten().any(|w| w.contains(at));
            if !over_owned && unsafe { GetForegroundWindow() } == self.fly.raw {
                self.navigate_step(x_now.0 && !x_prev.0);
                return;
            }
        }
        let current = native::mouse_down();
        let pressed = current && !self.pointer_was_down;
        self.pointer_was_down = current;
        if !pressed {
            return;
        }
        let at = native::cursor();
        if self
            .toast
            .window
            .as_ref()
            .is_some_and(|win| win.contains(at))
        {
            return;
        }
        if self.fly.contains(at) || self.slots.iter().flatten().any(|w| w.contains(at)) {
            return;
        }
        self.close();
    }
    fn close(&mut self) {
        if self.mode.settings_only() {
            unsafe { PostQuitMessage(0) };
            return;
        }
        self.ui.pinned = false;
        self.cancel_light_drag();
        self.abort_card_drag();
        if self.fly.expanding() {
            unsafe {
                KillTimer(self.control.raw, glance::T_EXPAND);
            }
        }
        self.glance.collapsing = None;
        self.glance.last_expanded = None;
        self.cancel_slider();
        self.ui.language_menu = false;
        self.labels.clear();
        self.leave_editors();
        self.end_slide();
        self.dismiss_notice();
        self.ui.device_draft = None;
        self.ui.detail = Detail::Main;
        self.ui.recording = None;
        self.cancel_scrub();
        unsafe {
            KillTimer(self.control.raw, T_OUTSIDE);
        }
        self.page = None;
        self.clear_nav();
        self.refresh_clock();
        self.sync_audio();
        self.fly.hide();
        self.down = None;
        self.ui.status.clear();
        self.flush_update_notice();
        self.schedule()
    }
    fn message(&mut self, msg: &str) {
        self.ui.status = msg.into();
        if self.page == Some(Page::Limits) {
            self.place_card(false)
        }
        self.fly.repaint();
        unsafe {
            SetTimer(self.control.raw, T_MESSAGE, 6000, None);
        }
    }
    fn ready_to_restart(&self) -> bool {
        !self.mode.isolated()
            && !self.download_busy()
            && !self.profile_dialog_open()
            && self.ui.time_entry.is_none()
            && self.ui.daylight.is_none()
            && !self.ui.brightness.busy()
            && !matches!(
                self.ui.profile_file,
                barlets::workspaces::FileState::Confirm(..)
            )
            && self.tool_input.light.is_none()
            && !self.ui.pinned
            && self.drag.is_none()
            && self.card_drag.is_none()
            && self.down.is_none()
            && self.scrub.is_none()
            && self.slider.is_none()
            && self.speed.is_none()
            && !self.ui.mic_busy()
            && !self.ui.speaker_busy()
            && !self.ui.defer_install
            && self.ui.recording.is_none()
            && self.ui.device_draft.is_none()
            && self.ui.accounts.edit.is_none()
            && self.ui.download_panel.proxy.is_none()
    }
    fn save(&mut self) {
        if !self.mode.isolated() && storage::save("settings", &self.ui.cfg).is_err() {
            self.message(barlets::tr!(app_save_failed));
        }
    }
    fn repaint(&self) {
        for slot in self.slots.iter().flatten() {
            slot.repaint();
        }
        if self.page.is_some() {
            self.fly.repaint();
        }
    }
    fn speed_clock(&self) {
        // Repaint elapsed time only while the user is watching a requested test.
        unsafe {
            if self.speed.is_some() && self.page == Some(Page::Speed) {
                SetTimer(self.control.raw, T_SPEED_VIEW, 1000, None);
            } else {
                KillTimer(self.control.raw, T_SPEED_VIEW);
            }
        }
    }
    fn schedule(&mut self) {
        self.speed_clock();
        self.ui.reduced = !self.system_motion;
        self.sync_brightness();
        self.motion();
        self.playback_clock();
        self.release_timer(false);
        self.tool_update_timer(false);
        // All quota, device age and import timers fire at their next relevant boundary.
        unsafe {
            KillTimer(self.control.raw, T_IMPORT);
            if !self.mode.isolated()
                && !self.scans.loading
                && let Some(delay) = self
                    .ui
                    .refresh_delays(now(), self.attempts)
                    .into_iter()
                    .flatten()
                    .min()
            {
                SetTimer(
                    self.control.raw,
                    T_IMPORT,
                    delay.saturating_mul(1000).max(250),
                    None,
                );
            }
        }
        self.schedule_time();
    }

    fn schedule_time(&mut self) {
        let t = now();
        // A hardware event can reschedule the common clock just before
        // WM_TIMER arrives. Apply an elapsed deadline before replacing it.
        if self.charge_deadline.is_some_and(|at| at <= t) {
            self.repaint_widget(Widget::Battery);
            if self.page == Some(Page::Battery)
                || (self.page == Some(Page::Settings)
                    && matches!(self.ui.section, Section::Devices | Section::Panel))
            {
                self.fly.repaint();
            }
        }
        let charge = self.ui.charge_refresh_in(
            t,
            self.any_visible(Widget::Battery),
            self.page,
            self.glance.active_key(),
        );
        self.charge_deadline = charge.map(|seconds| t.saturating_add(seconds));
        unsafe {
            KillTimer(self.control.raw, T_TIME);
            let mut next = None;
            let showing_limits = self.page == Some(Page::Limits)
                || (self.page == Some(Page::Settings)
                    && matches!(self.ui.section, Section::Limits | Section::Panel));
            if self.ui.cfg.ai && (self.any_visible(Widget::Limits) || showing_limits) {
                for s in &self.ui.data {
                    if showing_limits && s.fresh(t) {
                        let age = t.saturating_sub(s.captured).max(0);
                        let minute = 60 - age % 60;
                        next = Some(next.map_or(minute, |old: i64| old.min(minute)));
                    }
                    for reset in s
                        .rows
                        .iter()
                        .flat_map(|q| q.reset.into_iter().chain(q.reminder_at()))
                        .chain([s.captured.saturating_add(3601)])
                    {
                        if reset > t {
                            let mut delta = reset.saturating_sub(t);
                            if self.page == Some(Page::Limits) {
                                delta = (delta - 1) % 60 + 1;
                            }
                            next = Some(next.map_or(delta, |old: i64| old.min(delta)));
                        }
                    }
                }
            }
            if let Some(seconds) = with_age_refresh(next, charge) {
                SetTimer(
                    self.control.raw,
                    T_TIME,
                    seconds.clamp(1, 86400) as u32 * 1000,
                    None,
                );
            }
        }
    }
    fn updates(&mut self) {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Update::Devices(binding, report, accessories, bluetooth_complete)
                    if self.ui.cfg.battery
                        && self.hardware.as_ref().is_some_and(|h| h.binding == binding) =>
                {
                    self.readings += 1;
                    let scanned = bluetooth_complete
                        && !report
                            .primary
                            .iter()
                            .any(|s| s.connection == barlets::devices::Connection::Unavailable);
                    self.ui.refreshes.finish(Action::ReadDevices, scanned);
                    let time = now();
                    if !self.mode.isolated() && self.ui.cfg.low_notice {
                        let before = self.low_charge;
                        if let Some(items) = self.low_charge.observe_visible_at(
                            self.ui.cfg.profiles.thresholds(self.ui.cfg.low_level),
                            &report.primary,
                            accessories
                                .iter()
                                .filter(|a| self.ui.cfg.bluetooth_visible(a.key)),
                            time,
                            || self.ui.notice.is_none() && native::notifications_allowed(),
                        ) {
                            self.show_notice(barlets::notice::Notice::Battery {
                                items,
                                preview: false,
                            });
                            if self.ui.notice.is_none() {
                                self.low_charge = before;
                            }
                        }
                        if before != self.low_charge {
                            let _ = storage::save("alerts", &self.low_charge);
                        }
                    }
                    let width = self.ui.battery_width();
                    let old_height =
                        (self.page == Some(Page::Battery)).then(|| self.ui.size(self.page).1);
                    let dirty = self.ui.devices.observe_report(report, time)
                        || self.ui.probing
                        || self.ui.accessories != accessories;
                    self.ui.accessories = accessories;
                    self.ui.device_page %= self.ui.device_pages();
                    if self.ui.device_draft.as_ref().is_some_and(|d| {
                        !self
                            .ui
                            .devices
                            .slot_state(d.slot)
                            .is_some_and(|(_, st)| st.present())
                    }) {
                        self.ui.device_draft = None;
                        self.fly.focus = Some(Action::ReadDevices);
                    }
                    self.ui.probing = false;
                    if dirty {
                        if self.ui.battery_width() != width
                            || old_height.is_some_and(|h| h != self.ui.size(self.page).1)
                        {
                            changed = true
                        } else {
                            self.repaint_widget(Widget::Battery);
                            self.schedule_time();
                            if self.page == Some(Page::Battery)
                                || self.page == Some(Page::Settings)
                                    && matches!(self.ui.section, Section::Devices | Section::Panel)
                            {
                                self.fly.repaint();
                            }
                        }
                    }
                }
                Update::Progress(key, revision, value)
                    if self.media.as_ref().is_some_and(|m| m.binding == key) =>
                {
                    if value.is_none() && self.holding_playhead(revision) {
                        continue;
                    }
                    let before = self.ui.timeline;
                    if self.ui.update_timeline(revision, value) {
                        self.ui.clock_ms = chrono::Utc::now().timestamp_millis();
                        if self.page == Some(Page::Media) && self.ui.track.revision == revision {
                            if before.map(|t| (t.total_ms, t.seek))
                                != value.map(|t| (t.total_ms, t.seek))
                            {
                                self.cancel_scrub();
                                self.place_card(false);
                            }
                            self.fly.repaint();
                        }
                        if self.ui.cfg.media_progress {
                            self.repaint_widget(Widget::Player);
                        }
                        self.playback_clock();
                    }
                }
                Update::Players(key, found)
                    if self.media.as_ref().is_some_and(|m| m.binding == key) =>
                {
                    self.ui.sessions = found;
                    if matches!(self.page, Some(Page::Media | Page::Settings)) {
                        self.fly.repaint();
                    }
                }
                Update::Inventory(list) => {
                    self.scans.music = false;
                    self.ui.refreshes.finish(Action::RefreshMusic, true);
                    let inv_changed = self.ui.inventory != list;
                    self.ui.inventory = list;
                    if matches!(self.page, Some(Page::Settings | Page::Media)) {
                        self.fly.repaint();
                    }
                    if inv_changed && self.ui.cfg.media {
                        self.repaint_widget(Widget::Player);
                    }
                }
                Update::Music(key, mut songs)
                    if self.media.as_ref().is_some_and(|m| m.binding == key) =>
                {
                    self.preserve_seek_timelines(&mut songs);
                    self.confirm_transport(&songs);
                    let (t, value) = self.ui.bind_players(songs);
                    if self.ui.track.revision != t.revision
                        && matches!(
                            self.down,
                            Some((_, Action::Control(_) | Action::CopyTrack(_)))
                        )
                    {
                        self.down = None;
                    }
                    if self.scrub.is_some() && !scrub::same_target(&self.ui, &t, value) {
                        self.cancel_scrub();
                    }
                    self.ui.timeline = value;
                    self.ui.clock_ms = chrono::Utc::now().timestamp_millis();
                    let new_track = t.revision != self.ui.track.revision
                        || t.source != self.ui.track.source
                        || t.title != self.ui.track.title
                        || t.artist != self.ui.track.artist;
                    if new_track {
                        // A click can be queued between this update and the strip paint.
                        // Only the single-player buttons depend on the current selection.
                        // Group controls already carry a checked session revision.
                        for row in &mut self.slots {
                            row[Widget::Player as usize]
                                .hits
                                .0
                                .retain(|(_, action)| !matches!(action, Action::Control(_)));
                        }
                    }
                    self.ui.track = t;
                    if !self.mode.isolated()
                        && self.ui.inventory.browser_icon.is_none()
                        && self
                            .ui
                            .player_tracks()
                            .any(|track| track.source == Some(barlets::model::Kind::Browser))
                    {
                        self.discover_music();
                    }
                    changed = true;
                }
                Update::Outputs(epoch, ticket, list, result) => {
                    self.output_update(epoch, ticket, list, result)
                }
                Update::Brightness(evt) => {
                    self.brightness_event(evt);
                    self.check_light_drag();
                }
                Update::MicActivity(evt) => changed |= self.mic_activity_event(evt),
                Update::System(evt) => self.system_event(evt),
                Update::ProfileFile(reply) => self.profile_reply(reply),
                Update::MicResult(muted) => self.mic_result(muted),
                Update::SpeakerResult(muted) => self.speaker_result(muted),
                Update::Master(serial, level, settled) => {
                    self.master_result(serial, level, settled)
                }
                Update::PlayerLevel(id, serial, level, settled) => {
                    self.player_result(id, serial, level, settled)
                }
                Update::Mixer(epoch, serial, snapshot, ok) => {
                    self.audio_update(epoch, serial, snapshot, ok)
                }
                Update::Traffic(id, rates)
                    if self.traffic.as_ref().is_some_and(|worker| worker.id == id) =>
                {
                    if self.ui.traffic != rates {
                        self.ui.traffic = rates;
                        self.repaint_traffic(&self.traffic_view.shown);
                    }
                }
                Update::Speed(ev) => {
                    let end = matches!(ev, barlets::speed::Event::Finished(_));
                    if self.ui.speed.apply(ev, now())
                        && !self.mode.isolated()
                        && storage::save("speed", &self.ui.speed.history).is_err()
                    {
                        self.message(barlets::tr!(app_result_failed));
                    }
                    if end {
                        self.ui.speed_page = 0;
                        self.speed = None;
                        changed = true;
                    } else {
                        if matches!(
                            ev,
                            barlets::speed::Event::Progress(..) | barlets::speed::Event::Retry(_)
                        ) {
                            self.repaint_widget(Widget::Speed);
                        }
                        if self.page == Some(Page::Speed) {
                            self.fly.repaint();
                        }
                    }
                }
                Update::ControlFailed(key, revision, sent)
                    if self.media.as_ref().is_some_and(|m| m.binding == key) =>
                {
                    self.reject_transport(revision, sent);
                }
                Update::SeekFailed(key, revision, sent)
                    if self.media.as_ref().is_some_and(|m| m.binding == key) =>
                {
                    if self.reject_seek(revision, Some(sent)) && self.page == Some(Page::Media) {
                        self.message(barlets::tr!(app_media_unavailable));
                    }
                }
                Update::Reported(packet) => self.usage_confirmed(packet),
                Update::Message(m) => self.message(barlets::i18n::text(m)),
                Update::Download(id, event) => self.transfer_update(id, event),
                Update::DownloadPaste(epoch, text) => self.paste_ready(epoch, text),
                Update::DownloadFolder(how, result) => self.folder_reply(how, result),
                Update::DownloadService(message) => self.service_update(message),
                Update::Quotas(data) => {
                    self.scans.loading = false;
                    if std::mem::take(&mut self.scans.reload_queued) {
                        self.reload();
                    }
                    if self.ui.cfg.ai && !self.mode.demo {
                        // Never jump back to the first group when a helper finishes.
                        if self.ui.data != data {
                            if self.ui.detail == Detail::Accounts {
                                // Mouse buttons must not change targets underneath the pointer.
                                self.down = None;
                                if let Some(edit) = self.ui.accounts.edit.as_ref() {
                                    if let Some(n) = data
                                        .iter()
                                        .filter(|s| s.profile.is_some())
                                        .position(|s| edit.matches(s))
                                    {
                                        self.ui.accounts.page = n / barlets::view::ACCOUNT_ROWS;
                                    } else {
                                        self.ui.accounts.edit = None;
                                    }
                                }
                            }
                            let resets =
                                self.ui
                                    .insights
                                    .observe(&data, now(), self.ui.cfg.reset_alerts);
                            self.ui.data = data;
                            self.dispatch_resets(resets);
                            changed = true;
                        } else {
                            self.schedule();
                        }
                        if !self.scans.loading && std::mem::take(&mut self.scans.check_on_load) {
                            self.check_accounts();
                        }
                    }
                }
                Update::CheckedAccounts => {
                    // A change has already sent the normal cache notification.
                    self.scans.checking_accounts = false;
                }
                Update::Discovered(clients, commands) => {
                    self.scans.ai = false;
                    self.ui.clients = clients;
                    self.ui.commands = commands;
                    if self.scans.user_scan {
                        if self.ui.cfg.ai
                            && self.ui.commands.iter().any(|v| *v)
                            && !self.ui.refreshing
                        {
                            self.refresh(Some(usize::MAX));
                        }
                        if !self.ui.refreshing {
                            self.scans.user_scan = false;
                            self.ui.refreshes.finish(Action::Rescan, true);
                        }
                    } else {
                        self.scans.check_on_load = true;
                    }
                    self.reload();
                    changed = true;
                }
                Update::Release(task, result) => {
                    if matches!(task, updater::Task::Apply { .. }) {
                        self.ui.defer_install = false;
                    }
                    self.release_result(task, result);
                }
                Update::Refreshed(ok) => {
                    self.ui.refreshing = false;
                    if !self.scans.ai && std::mem::take(&mut self.scans.user_scan) {
                        self.ui.refreshes.finish(Action::Rescan, ok);
                    }
                    self.reload();
                    if let Some(i) = self.scans.quota.take() {
                        self.ui.refreshes.finish(Action::Refresh(i), ok);
                    }
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            self.arrange();
        }
    }
    /// Unsubmitted data belongs to the current page. In particular an
    /// abandoned import must never offer to overwrite a later profile.
    fn leave_editors(&mut self) {
        self.leave_download_options();
        self.ui.accounts.edit = None;
        self.profile_file.leave(&mut self.ui.profile_file);
        self.ui.time_entry = None;
        self.ui.daylight = None;
    }

    fn select_section(&mut self, section: Section) {
        self.select_section_at(section, None);
    }

    fn select_section_at(&mut self, section: Section, target: Option<Action>) {
        self.hide_notice();
        if self.page != Some(Page::Settings) {
            return;
        }
        let saved = if target.is_some()
            && let Some(from) = self.current_nav()
        {
            self.nav.visit(from);
            self.ui.can_back = true;
            None
        } else {
            self.record_nav(nav::NavTarget::Settings {
                section,
                detail: Detail::Main,
            })
        };
        self.ui.device_draft = None;
        self.leave_editors();
        self.ui.section = section;
        if section == Section::Limits {
            self.check_accounts();
        }
        if section == Section::Downloads {
            self.discover_tools();
        }
        if section == Section::Player && !self.mode.isolated() {
            self.discover_music();
        }
        self.ui.detail = Detail::Main;
        self.ui.scroll = if let Some(action) = target {
            self.ui.link_scroll(action)
        } else {
            saved.unwrap_or(0).clamp(0, self.ui.max_scroll())
        };
        self.ui.speed_page = 0;
        self.ui.status.clear();
        let link = section
            .parent()
            .map(Action::GoTo)
            .unwrap_or(Action::Tab(section));
        self.fly.focus = target.or(Some(link));
        self.sync_audio();
        self.schedule();
        self.fly.repaint();
    }

    fn action(&mut self, a: Action) {
        if self.profile_dialog_open() || self.ui.refreshes.busy(a) {
            return;
        }

        self.cancel_slider();
        if self.ui.language_menu && !matches!(a, Action::Language(_) | Action::LanguageMenu) {
            self.ui.language_menu = false;
        }
        if !self.labels.is_empty() && !matches!(a, Action::ScreenPage(_)) {
            self.labels.clear();
        }
        if self.ui.download_panel.proxy.is_some()
            && matches!(
                a,
                Action::Download(
                    DownloadAction::Install(_)
                        | DownloadAction::Update(_)
                        | DownloadAction::UpdateAll
                        | DownloadAction::Tools
                ) | Action::Open(Page::Downloads)
            )
            && !self.apply_proxy()
        {
            return;
        }
        self.usage_action(a);
        self.start_slide(a);
        if !matches!(
            a,
            Action::RecordHotkey(_) | Action::ClearHotkey(_) | Action::ToggleHotkey(_)
        ) {
            self.ui.recording = None;
            self.ui.key_conflict = None;
        }
        let old = self.ui.cfg.clone();
        let cfg = &mut self.ui.cfg;
        match a {
            Action::Pin => return self.toggle_pin(),
            Action::ShowTools => {
                if let Detail::Widget(w) = self.ui.detail {
                    return self.select_section_at(Section::Panel, Some(Action::WidgetSettings(w)));
                }
                return self.show_tool(Widget::Brightness);
            }
            Action::Tool(w) => match w {
                Widget::Brightness => cfg.brightness = !cfg.brightness,
                Widget::Timers => cfg.timers = !cfg.timers,
                Widget::System => cfg.system = !cfg.system,
                _ => return,
            },
            Action::Profile(which) => cfg.switch_profile(which),
            Action::Smart(w, mode) => cfg.set_display_mode(w, mode),
            Action::Threshold(level) => cfg.visibility.threshold = level,
            Action::TransferSettings(op) => return self.transfer_settings(op),
            Action::ControlsLeft(left) => cfg.controls_left = left,
            Action::Insight(command) => return self.insight_action(command),
            Action::EditClock(field) => return self.begin_clock(field),
            Action::SubmitClock(apply) => {
                self.finish_clock(apply);
                return;
            }
            Action::Time(cmd) => return self.clock_command(cmd),
            Action::LapPage(by) => return self.browse_laps(i32::from(by)),
            Action::Brightness(cmd) => return self.brightness_command(cmd),
            Action::Daylight(edit) => return self.daylight_action(edit),
            Action::System(cmd) => return self.system_command(cmd),
            Action::Tab(section) => return self.select_section(section),
            Action::GoTo(section) => {
                let focus = self.ui.link_target(section);
                return self.select_section_at(section, focus);
            }
            Action::StyleFor(widget) => return self.action(Action::Detail(Detail::Widget(widget))),
            Action::WidgetSettings(widget) => {
                return match widget {
                    Widget::Brightness => self.action(Action::Open(Page::Brightness)),
                    Widget::Timers => self.action(Action::Open(Page::Timers)),
                    Widget::System => self.action(Action::Open(Page::System)),
                    _ => self.select_section(Section::from_widget(widget)),
                };
            }
            Action::Back => {
                self.navigate_step(true);
                return;
            }
            Action::Open(p) => {
                if p == Page::Settings
                    && let Some(w) = self.page.and_then(Page::tool)
                {
                    return self.action(Action::Detail(Detail::Widget(w)));
                }
                let next_section = if p == Page::Settings
                    && let Some(from) = self.page
                {
                    Section::from_page(from)
                } else {
                    self.ui.section
                };
                let dest = if p == Page::Settings {
                    nav::NavTarget::Settings {
                        section: next_section,
                        detail: Detail::Main,
                    }
                } else {
                    nav::NavTarget::Card {
                        page: p,
                        outputs: false,
                    }
                };
                let saved = self.record_nav(dest);
                self.ui.section = next_section;
                self.open(p);
                if p == Page::Settings
                    && let Some(scroll) = saved
                {
                    self.ui.scroll = scroll.clamp(0, self.ui.max_scroll());
                    self.fly.repaint();
                }
                return;
            }
            Action::Close => {
                self.close();
                return;
            }
            Action::Mixer => cfg.mixer = !cfg.mixer,
            Action::Speaker => cfg.speaker = !cfg.speaker,
            Action::Microphone => cfg.microphone = !cfg.microphone,
            Action::Downloads => cfg.downloads = !cfg.downloads,
            Action::Download(DownloadAction::Collection(all)) => cfg.download_all = all,
            Action::Download(DownloadAction::KeepHistory) => {
                cfg.download_history = !cfg.download_history
            }
            Action::Download(DownloadAction::DefaultFolder) => {
                cfg.download_folder = None;
                self.ui.download.error = None;
            }
            Action::Download(d) => {
                self.download_action(d);
                return;
            }
            Action::RecordHotkey(action) => return self.start_recording(action),
            Action::ToggleHotkey(action) => return self.toggle_hotkey(action),
            Action::ClearHotkey(action) => {
                return self.bind_hotkey(action, barlets::shortcut::Hotkey::Off);
            }
            Action::AudioStep(step) => cfg.audio_step = step,
            Action::ActiveOnly => cfg.active_only = !cfg.active_only,
            Action::Outputs(open) => {
                self.browse_outputs(open);
                return;
            }
            Action::UseOutput(id) => {
                self.switch_output(id);
                return;
            }
            Action::OutputPage(page) => {
                if let Some(menu) = &mut self.ui.outputs {
                    menu.page = page.min(menu.pages(self.ui.max_height) - 1);
                    self.fly.focus = None;
                    self.fly.repaint();
                }
                return;
            }
            Action::SoundSettings => {
                self.sound_settings();
                return;
            }
            Action::AudioPage(index) => {
                self.audio_page(index);
                return;
            }
            Action::Level(_) => return,
            Action::Mute(id) => {
                self.mute(id);
                return;
            }
            Action::Speed => cfg.speed = !cfg.speed,
            Action::Extended(v) => cfg.extended = v,
            Action::SpeedView(view) => cfg.set_speed_view(view),
            Action::SpeedPage(page) => {
                if let Some(view) = self.page
                    && (view == Page::Speed
                        || (view == Page::Settings && self.ui.section == Section::Network))
                {
                    self.ui.speed_page = page.min(self.ui.history_pages(view).saturating_sub(1));
                    self.fly.focus = None;
                    self.fly.repaint();
                }
                return;
            }
            Action::RunSpeed => {
                if !self.mode.isolated()
                    && self.page == Some(Page::Speed)
                    && self.speed.is_none()
                    && self.ui.speed.begin()
                {
                    self.ui.speed_page = 0;
                    self.speed = Some(worker::SpeedJob::start(self.tx.clone(), cfg.extended));
                    self.arrange();
                }
            }
            Action::StopSpeed => {
                if let Some(job) = &self.speed {
                    job.cancel();
                }
            }
            Action::SpeedSite => {
                if !self.mode.isolated() && self.page == Some(Page::Speed) {
                    // Fixed public URL, only opened from the explicit site link.
                    unsafe {
                        windows_sys::Win32::UI::Shell::ShellExecuteW(
                            self.fly.raw,
                            null(),
                            wide("https://speed.cloudflare.com/").as_ptr(),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        );
                    }
                }
            }
            Action::Clock => cfg.clock = !cfg.clock,
            Action::Account(a) => {
                self.account_action(a);
                return;
            }
            Action::ShowProvider(i) => cfg.toggle_provider(CLIENTS[i].0),
            Action::NextProviders => {
                self.ui.provider_page = (self.ui.provider_page + 1) % self.ui.provider_pages();
                self.fly.repaint();
                return;
            }
            Action::SelectPriority(v) => cfg.priority = v,
            Action::QuotaLayout(v) => {
                self.ui.group = 0;
                cfg.quota_style = v;
            }
            Action::More => {
                self.ui.group = self.ui.group.wrapping_add(1);
                self.place_card(false)
            }
            Action::Refresh(i) => self.refresh(Some(i)),
            Action::Seek(_) => return,
            Action::OpenPlayer(session) => {
                if self.ui.player_by_id(session).is_none() {
                    return;
                }
                if self.ui.track.session_id != session {
                    self.cancel_scrub();
                    self.ui.select_player(session);
                }
                self.open(Page::Media);
                return;
            }
            Action::PlayerControl(revision, action) => {
                return self.issue_transport(revision, action);
            }
            Action::Control(action) => return self.issue_transport(self.ui.track.revision, action),
            Action::AllSources => cfg.toggle_all_sources(),
            Action::Source(v) => {
                let available = self.ui.music_sources();
                if available.has(v) {
                    self.ui.cfg.toggle_available_source(v, available);
                }
            }
            Action::RefreshMusic => {
                self.ui.music_page = 0;
                self.refresh_list(a);
                return;
            }
            Action::MusicPage(n) => {
                self.ui.music_page = n;
                self.fly.repaint();
                return;
            }
            Action::CopyTrack(revision) => {
                if self.page == Some(Page::Media)
                    && !self.mode.isolated()
                    && let Some(credit) = self.ui.track_credit(revision)
                {
                    let ok = native::clipboard::copy(self.fly.raw, &credit);
                    self.message(if ok {
                        barlets::tr!(app_copied)
                    } else {
                        barlets::tr!(app_copy_error)
                    });
                }
                return;
            }
            Action::Detail(detail) => {
                let origin = self.ui.detail.indicator_link();
                if self.page == Some(Page::Settings) && self.ui.detail == detail {
                    return;
                }
                let from = self.ui.detail;
                let next_section = match detail {
                    Detail::History => Section::Downloads,
                    Detail::Release(_) => Section::App,
                    Detail::Bluetooth => Section::Devices,
                    Detail::Accounts => Section::Limits,
                    Detail::Battery(_)
                        if self.page == Some(Page::Settings)
                            && self.ui.section == Section::Devices =>
                    {
                        Section::Devices
                    }
                    Detail::LimitStyle(_)
                        if self.page == Some(Page::Settings)
                            && self.ui.section == Section::Limits =>
                    {
                        Section::Limits
                    }
                    Detail::DeviceIcons(..)
                        if self.page == Some(Page::Settings)
                            && matches!(self.ui.section, Section::Devices | Section::Sound) =>
                    {
                        self.ui.section
                    }
                    Detail::Battery(_)
                    | Detail::LimitStyle(_)
                    | Detail::DeviceIcons(..)
                    | Detail::Daylight
                    | Detail::Widget(_) => Section::Appearance,
                    Detail::Screens | Detail::Visibility | Detail::Profiles => Section::Panel,
                    Detail::Music | Detail::PlayerLook => Section::Player,
                    Detail::Main => self.ui.section,
                };
                let saved = self.record_nav(nav::NavTarget::Settings {
                    section: next_section,
                    detail,
                });
                self.leave_editors();
                self.ui.section = next_section;
                match detail {
                    Detail::Accounts => {
                        self.ui.accounts.page = 0;
                        self.check_accounts();
                    }
                    Detail::Screens => self.ui.screen_page = 0,
                    Detail::Music => {
                        self.ui.music_page = 0;
                        if !self.mode.isolated() && self.page == Some(Page::Settings) {
                            self.discover_music();
                        }
                    }
                    _ => {}
                }
                if self.page != Some(Page::Settings) {
                    self.open(Page::Settings)
                }
                self.ui.status.clear();
                self.ui.device_draft = None;
                self.turn_detail(detail);
                self.ui.detail = detail;
                self.ui.scroll = saved.unwrap_or(0).clamp(0, self.ui.max_scroll());
                if detail == Detail::History {
                    self.history_request(0, false);
                } else if detail == Detail::Main && self.ui.section == Section::Downloads {
                    self.discover_tools();
                }
                self.fly.focus = match detail {
                    Detail::Widget(_) => Some(Action::Detail(detail)),
                    Detail::DeviceIcons(family, _) => Some(Action::DeviceGlyph(
                        family,
                        self.ui.cfg.device_glyph(family),
                    )),
                    Detail::Battery(scope) if matches!(from, Detail::DeviceIcons(..)) => {
                        Some(Action::Detail(Detail::DeviceIcons(
                            barlets::storage::DeviceFamily::from_scope(scope),
                            Some(scope),
                        )))
                    }
                    Detail::Battery(scope) => Some(Action::Tune(barlets::charge::Change::Style(
                        self.ui.cfg.look(scope).style,
                    ))),
                    Detail::LimitStyle(provider) => Some(Action::Tune(
                        barlets::charge::Change::Style(self.ui.limit_style(provider)),
                    )),
                    Detail::Main => {
                        if let Detail::Widget(_) = from {
                            Some(Action::Detail(from))
                        } else if let Detail::DeviceIcons(family, _) = from {
                            Some(Action::Detail(Detail::DeviceIcons(family, None)))
                        } else if let Detail::Release(v) = from {
                            let anchor = if v == barlets::updates::Release::ALL[0] {
                                v
                            } else {
                                barlets::updates::Release::ALL[1]
                            };
                            self.ui.scroll = self.ui.max_scroll();
                            Some(Action::Detail(Detail::Release(anchor)))
                        } else if let Some((link, row)) = origin {
                            if self.ui.section == Section::Appearance {
                                let height = self.ui.size(Some(Page::Settings)).1;
                                self.ui.scroll = saved.unwrap_or_else(|| {
                                    (row.end + 10 - height).clamp(0, self.ui.max_scroll())
                                });
                            } else {
                                self.ui.scroll = 0;
                            }
                            Some(Action::Detail(link))
                        } else if from == Detail::PlayerLook {
                            Some(Action::Detail(Detail::Main))
                        } else {
                            Some(Action::Tab(self.ui.section))
                        }
                    }
                    Detail::PlayerLook => Some(Action::Detail(Detail::PlayerLook)),
                    Detail::Release(_) => Some(Action::Detail(Detail::Main)),
                    Detail::Bluetooth | Detail::Music | Detail::History | Detail::Accounts => None,
                    Detail::Profiles => Some(Action::Profile(self.ui.cfg.workspaces.active)),
                    Detail::Screens | Detail::Visibility | Detail::Daylight => None,
                };
                if from == Detail::Daylight || detail == Detail::Daylight {
                    self.sync_brightness();
                }
                self.fly.repaint();
                return;
            }
            Action::Tune(change) => {
                match self.ui.detail {
                    Detail::Battery(scope) => cfg.adjust(scope, change),
                    Detail::LimitStyle(provider) => cfg.adjust_limit(provider, change),
                    _ => return,
                }
                if let barlets::charge::Change::Shine(old) = change {
                    self.fly.focus = Some(Action::Tune(barlets::charge::Change::Shine(!old)));
                }
            }
            Action::LanguageMenu => {
                if self.page == Some(Page::Settings)
                    && self.ui.section == Section::General
                    && self.ui.detail == Detail::Main
                {
                    self.ui.language_menu = !self.ui.language_menu;
                    self.fly.focus = Some(if self.ui.language_menu {
                        Action::Language(cfg.language)
                    } else {
                        Action::LanguageMenu
                    });
                    self.fly.repaint();
                }
                return;
            }
            Action::Language(language) => {
                if !self.ui.language_menu {
                    return;
                }
                self.ui.language_menu = false;
                cfg.language = language;
                barlets::i18n::set_language(language);
                self.ui.status.clear();
                self.fly.focus = Some(Action::LanguageMenu);
                self.fly.repaint();
            }
            Action::Theme(choice) => cfg.set_appearance(choice, native::light_apps()),
            Action::Battery => cfg.battery = !cfg.battery,
            Action::Bluetooth => {
                cfg.bluetooth = !cfg.bluetooth;
                self.ui.device_page = 0;
            }
            Action::BluetoothDevice(key) => {
                if cfg.bluetooth && self.ui.accessories.iter().any(|a| a.key == key) {
                    cfg.toggle_bluetooth_device(key);
                    self.ui.device_page = 0;
                }
            }
            Action::NextDevices => {
                self.ui.device_page = (self.ui.device_page + 1) % self.ui.device_pages();
                self.schedule_time();
                self.fly.repaint();
                return;
            }
            Action::EditDevice(_)
            | Action::EditExtraDevice(_)
            | Action::Rename
            | Action::DefaultName
            | Action::Rank(_)
            | Action::DeviceLow(_)
            | Action::CancelDevice => {
                self.profile_control(a);
                return;
            }
            Action::ApplyDevice => {
                let Some(draft) = self.ui.device_draft.take() else {
                    return;
                };
                self.fly.focus = Some(match draft.slot {
                    barlets::devices::DeviceSlot::Primary(d) => Action::EditDevice(d),
                    barlets::devices::DeviceSlot::Extra(k) => Action::EditExtraDevice(k),
                });
                cfg.profiles.apply(draft);
            }
            Action::Device(device) => {
                let v = &mut cfg.enabled_devices[device as usize];
                *v = !*v;
            }
            Action::ExtraDevice(key) => {
                cfg.toggle_extra_device(key);
            }
            Action::Low(level) => cfg.low_level = level,
            Action::DeferUpdate => {
                if self.page == Some(Page::Settings)
                    && self.ui.section == Section::App
                    && self.ui.program.activity == barlets::updates::Activity::Downloading
                    && self.ui.program.managed()
                {
                    self.ui.defer_install = true;
                    self.fly.repaint();
                }
                return;
            }
            Action::CheckNow | Action::InstallUpdate | Action::OpenRelease | Action::Releases => {
                self.release_action(a);
                return;
            }
            Action::Automatic => {
                if !cfg.can_install_automatically(self.ui.program) {
                    return;
                }
                cfg.auto_install = !cfg.auto_install;
            }
            Action::UpdateChecks => {
                if !self.ui.program.configurable() {
                    return;
                }
                cfg.toggle_update_checks();
            }
            Action::LowNotice if cfg.battery => cfg.low_notice = !cfg.low_notice,
            Action::ReleaseNotice if cfg.release_notice_available(self.ui.program) => {
                cfg.release_notice = !cfg.release_notice;
            }
            Action::LowNotice | Action::ReleaseNotice => return,
            Action::NoticeDuration(seconds) => cfg.notice_secs = seconds,
            Action::NoticeCorner(corner) => cfg.corner = corner,
            Action::TestNotice => {
                self.show_notice(barlets::notice::Notice::sample());
                return;
            }
            Action::HideNotice => {
                self.dismiss_notice();
                return;
            }
            Action::ReadNotice => {
                match self.ui.notice.as_ref() {
                    Some(barlets::notice::Notice::Battery { preview: true, .. }) => {
                        self.dismiss_notice()
                    }
                    Some(barlets::notice::Notice::Battery { .. }) => {
                        self.clear_nav();
                        self.open(Page::Battery)
                    }
                    Some(
                        barlets::notice::Notice::Microphone { .. }
                        | barlets::notice::Notice::Speaker { .. },
                    ) => {
                        self.clear_nav();
                        self.ui.section = Section::Sound;
                        self.open(Page::Settings)
                    }
                    Some(barlets::notice::Notice::Time { .. }) => {
                        self.clear_nav();
                        self.open(Page::Timers);
                    }
                    Some(barlets::notice::Notice::Limits { .. }) => {
                        self.clear_nav();
                        self.open(Page::Limits);
                    }
                    Some(barlets::notice::Notice::Profile { .. }) => {
                        self.clear_nav();
                        self.ui.section = Section::Panel;
                        self.open(Page::Settings);
                        self.action(Action::Detail(Detail::Profiles));
                    }
                    Some(barlets::notice::Notice::Update { .. }) => {
                        self.clear_nav();
                        self.ui.section = Section::App;
                        self.open(Page::Settings)
                    }
                    Some(barlets::notice::Notice::Updated) => {
                        self.clear_nav();
                        self.ui.section = Section::App;
                        self.open(Page::Settings);
                        if let Some(release) = barlets::updates::Release::current() {
                            self.action(Action::Detail(Detail::Release(release)));
                        }
                    }
                    None => {}
                }
                return;
            }
            Action::Offline => cfg.show_offline = !cfg.show_offline,
            Action::ReadDevices => {
                self.refresh_list(a);
                return;
            }
            Action::Media => cfg.media = !cfg.media,
            Action::MultiplePlayers => cfg.multiple_players = !cfg.multiple_players,
            Action::MediaProgress => cfg.media_progress = !cfg.media_progress,
            Action::ThinIcons(thin) => cfg.thin_icons = thin,
            Action::DeviceGlyph(family, glyph) => cfg.icons.devices.set(family, glyph),
            Action::ResetDeviceGlyph(family) => cfg.icons.devices.set(family, Default::default()),
            Action::WidgetStyle(change) => cfg.icons.change(change),
            Action::DownloadIcon(icon) => cfg.icons.downloads = icon,
            Action::MixerIcon(icon) => cfg.icons.mixer = icon,
            Action::SpeedIcon(icon) => cfg.icons.speed = icon,
            Action::Ai => cfg.ai = !cfg.ai,
            Action::Motion(v) => {
                cfg.motion = v.is_some();
                if let Some(effect) = v {
                    cfg.effect = effect;
                }
            }
            Action::PlayerTitle => cfg.set_player_title(!cfg.player_title()),
            Action::PlayerArtist => cfg.set_player_artist(!cfg.player_artist()),
            Action::FitTitle => cfg.fit_title = !cfg.fit_title,
            Action::ControlGap(v) => cfg.control_gap = v,
            Action::HoverDelay(v) => cfg.hover_delay_ms = v,
            Action::TitleLimit(v) => cfg.title_limit = v,
            Action::MediaButton(button) => {
                if !cfg.media {
                    return;
                }
                cfg.player_buttons_mut().toggle(button);
            }
            Action::Artwork => cfg.artwork_colors = !cfg.artwork_colors,
            Action::Accent(v) => cfg.accent = v,
            Action::LevelColors(v) => cfg.level_colors = v,
            Action::PanelScale(v) => cfg.set_panel_scale(v),
            Action::Route(w, r) => cfg.route_on(w, r, &self.ui.displays),
            Action::ToggleScreen(w, index) => {
                if index >= self.ui.displays.len() {
                    return;
                }
                cfg.toggle_screen(w, index, &self.ui.displays);
            }
            Action::ScreenPage(page) => {
                self.ui.screen_page = page.min(self.ui.screen_pages() - 1);
                self.fly.focus = None;
                self.fly.repaint();
                return;
            }
            Action::NoticeDisplay(index) => {
                if index >= self.ui.displays.len() {
                    return;
                }
                cfg.set_notice_on(Some(index), &self.ui.displays);
            }
            Action::IdentifyScreens if self.ui.detail == Detail::Screens => {
                self.labels =
                    native::identify::show(&self.mode.class, &self.ui.displays, cfg.light);
                if !self.labels.is_empty()
                    && unsafe { SetTimer(self.control.raw, T_IDENTIFY, 2400, None) } == 0
                {
                    self.labels.clear();
                }
                return;
            }
            Action::IdentifyScreens => return,
            Action::AllPrimary => cfg.screens.primary_only(),
            Action::NoticeScreen(s) => {
                let target = match s {
                    NoticeScreen::Primary => Some(0),
                    NoticeScreen::Secondary => Some(1),
                    NoticeScreen::Cursor => None,
                };
                cfg.set_notice_on(target, &self.ui.displays);
            }
            Action::Lock => cfg.locked = !cfg.locked,
            Action::RefreshInterval(v) => cfg.refresh_mins = v,
            Action::Rescan => {
                self.ui.provider_page = 0;
                self.refresh_list(a);
                return;
            }
        }

        self.settings_changed(old, false);
    }

    fn settings_changed(&mut self, old: storage::Settings, already_saved: bool) {
        if old != self.ui.cfg {
            if old.workspaces.active != self.ui.cfg.workspaces.active {
                self.hide_glance();
                self.hide_notice();
                self.ui.status.clear();
                self.ui.accounts.edit = None;
                self.ui.device_draft = None;
                self.ui.cfg.bind_displays(&self.ui.displays);
                self.fly.focus = None;
            }
            if old.private_view() != self.ui.cfg.private_view() {
                self.end_slide();
                self.step_expansion(true);
            }
            self.sync_mic_activity();
            self.ui.scroll = self.ui.scroll.clamp(0, self.ui.max_scroll());
            if old.microphone != self.ui.cfg.microphone
                || old.speaker != self.ui.cfg.speaker
                || old.mixer_readout() != self.ui.cfg.mixer_readout()
            {
                self.sync_audio();
            }
            self.flush_update_notice();
            if match self.ui.notice {
                Some(barlets::notice::Notice::Update { .. }) => {
                    !self.ui.cfg.notify_release(self.ui.program)
                }
                Some(barlets::notice::Notice::Updated) => {
                    !self.ui.cfg.notify_auto_updated(self.ui.program)
                }
                _ => false,
            } {
                self.hide_notice();
            }
            if old.low_notice && !self.ui.cfg.low_notice {
                if matches!(
                    self.ui.notice,
                    Some(barlets::notice::Notice::Battery { .. })
                ) {
                    self.hide_notice();
                }
                self.low_charge = Default::default();
                if !self.mode.isolated() {
                    let _ = storage::save("alerts", &self.low_charge);
                }
            }
            if old.corner != self.ui.cfg.corner
                || old.screens.notice != self.ui.cfg.screens.notice
                || old.screens.notice_index(&self.ui.displays)
                    != self.ui.cfg.screens.notice_index(&self.ui.displays)
                || old.notice_secs != self.ui.cfg.notice_secs
                || old.light != self.ui.cfg.light
            {
                self.place_notice();
                self.tick_notice();
            }
            if old.media != self.ui.cfg.media
                || old.music() != self.ui.cfg.music()
                || old.battery != self.ui.cfg.battery
                || old.enabled_devices != self.ui.cfg.enabled_devices
                || old.hidden_devices != self.ui.cfg.hidden_devices
                || old.bluetooth != self.ui.cfg.bluetooth
            {
                self.sync_workers()
            }
            if old.media != self.ui.cfg.media || old.music() != self.ui.cfg.music() {
                self.clear_transport();
                if self.mode.demo && old.multiple_players != self.ui.cfg.multiple_players {
                    let count = if self.ui.cfg.multiple_players { 3 } else { 1 };
                    barlets::view::sample::players(&mut self.ui, count);
                }
                if !self.mode.demo {
                    self.ui.players.clear();
                    self.ui.track = Default::default();
                    self.ui.timeline = None;
                    self.cancel_scrub();
                }
            }
            if old.ai != self.ui.cfg.ai {
                if self.ui.cfg.ai && !self.mode.demo {
                    self.discover_ai();
                }
                self.ui.insights = Default::default();
                self.reload()
            }
            if !already_saved {
                self.save();
            }
            if !old.auto_install && self.ui.cfg.auto_install {
                self.enable_automatic();
            }
            self.arrange();
        } else {
            self.schedule();
        }
        self.repaint();
    }
    fn timer(&mut self, id: usize) {
        if !matches!(
            id,
            T_FRAME | T_DRAG | T_OUTSIDE | T_SELECTOR | glance::T_EXPAND | panels::T_REFLOW
        ) {
            unsafe {
                KillTimer(self.control.raw, id);
            }
        }
        match id {
            T_FRAME => self.next_frame(),
            panels::T_REFLOW => self.reflow_tick(),
            player_controls::T_TRACK_FADE => self.tick_track_fade(),
            mic_activity::T_MIC_RECENT => {
                if self.tick_mic_recent() {
                    self.arrange()
                }
            }
            tool_input::T_DEADLINE => self.tick_time(),
            brightness_control::T_DAYLIGHT => self.daylight_tick(false),
            tool_input::T_READOUT => self.tick_readout(),
            T_SELECTOR => self.tick_slide(),
            T_SPEED_VIEW if self.page == Some(Page::Speed) => {
                self.speed_clock();
                self.fly.repaint();
            }
            toast::T_NOTICE => self.tick_notice(),
            glance::T_GLANCE => self.tick_glance(),
            glance::T_EXPAND => self.step_expansion(false),
            T_IDENTIFY => self.labels.clear(),
            master::T_VOLUME => self.expire_volume(),
            player_audio::T_PLAYER_VOLUME => self.tick_player_level(),
            player_controls::T_TRANSPORT => self.expire_transport(std::time::Instant::now()),
            audio_control::T_MIXER_SETTLE => self.settle_mixer(),
            refresh_control::T_REFRESH => self.fly.repaint(),
            T_EXPOSURE => self.exposure_changed(),
            updater::T_UPDATE => self.release_tick(),
            download_control::T_TOOL_UPDATE => self.tool_update_tick(),
            reporting::T_REPORT => self.usage_tick(),
            T_IMPORT => {
                self.refresh(None);
                self.schedule();
                if self.page == Some(Page::Limits) {
                    self.fly.repaint();
                }
            }
            T_TIME => {
                self.repaint_widget(Widget::Limits);
                if self.page == Some(Page::Limits)
                    || (self.page == Some(Page::Settings)
                        && matches!(self.ui.section, Section::Limits | Section::Panel))
                {
                    self.fly.repaint();
                }
                self.schedule();
            }
            T_PLAYHEAD => {
                self.playback_clock();
                if self.page == Some(Page::Media) {
                    self.fly.repaint();
                }
                if self.ui.cfg.media_progress {
                    self.repaint_widget(Widget::Player);
                }
            }
            T_STOP => unsafe { PostQuitMessage(0) },
            T_MESSAGE => {
                self.ui.status.clear();
                if self.page == Some(Page::Limits) {
                    self.place_card(false)
                }
                self.fly.repaint();
            }
            T_POSITION | T_SETTLE => self.layout(),
            T_DRAG => self.poll_drag(),
            T_OUTSIDE => self.outside(),
            _ => {}
        }
    }
    fn browsing_history(&self) -> bool {
        self.page.is_some_and(|page| {
            (page == Page::Speed
                || (page == Page::Settings
                    && self.ui.section == Section::Network
                    && self.ui.max_scroll() == 0))
                && self.ui.history_pages(page) > 1
        })
    }
    fn scroll_history(&mut self, step: i32) {
        let page = self.ui.speed_page.saturating_add_signed(step as isize);
        self.action(Action::SpeedPage(page));
    }
    fn show_tool(&mut self, widget: Widget) {
        if self.page == Some(Page::Settings)
            && self.ui.section == Section::Panel
            && self.ui.detail == Detail::Main
        {
            self.ui.scroll = self.ui.max_scroll();
            self.fly.focus = Some(Action::WidgetSettings(widget));
            self.fly.repaint();
        }
    }
    fn scroll_by(&mut self, delta: i32, clear_focus: bool) {
        if self.page != Some(Page::Settings) {
            return;
        }
        let old = self.ui.scroll;
        self.ui.scroll = old.saturating_add(delta).clamp(0, self.ui.max_scroll());
        if self.ui.scroll != old {
            if clear_focus {
                self.fly.focus = None;
            }
            self.fly.repaint();
        }
    }
    fn keyboard(&mut self, key: u32) {
        if self.daylight_keys(key as u16)
            || self.clock_keys(key as u16)
            || self.light_keys(key as u16)
            || self.slider_keys(key as u16)
        {
            return;
        }
        if self.ui.language_menu && key == VK_ESCAPE as u32 {
            self.action(Action::LanguageMenu);
            return;
        }
        if self.page == Some(Page::Settings)
            && (0x30..=0x39).contains(&key)
            && unsafe { GetKeyState(VK_CONTROL as i32) } < 0
        {
            if key == u32::from(b'0') {
                self.action(Action::GoTo(Section::App));
            } else if let Some(section) = Section::numbered((key - 0x31) as usize) {
                self.action(Action::Tab(section));
            }
            return;
        }
        if self.page == Some(Page::Media)
            && key == u32::from(b'C')
            && unsafe { GetKeyState(VK_CONTROL as i32) } < 0
            && unsafe { GetKeyState(VK_MENU as i32) } >= 0
            && unsafe { GetKeyState(VK_SHIFT as i32) } >= 0
        {
            self.action(Action::CopyTrack(self.ui.track.revision));
            return;
        }
        if self.page == Some(Page::Media) && self.seek_keys(key as u16) {
            return;
        }
        match key as u16 {
            VK_ESCAPE
                if self.page == Some(Page::Settings)
                    && self.ui.detail == Detail::Profiles
                    && matches!(
                        self.ui.profile_file,
                        barlets::workspaces::FileState::Confirm(..)
                    ) =>
            {
                self.transfer_settings(barlets::workspaces::Transfer::Cancel);
            }
            VK_ESCAPE if self.in_download_history() && self.ui.download_panel.confirming => {
                self.action(Action::Download(DownloadAction::ConfirmClear(false)))
            }
            VK_ESCAPE
                if self.page == Some(Page::Settings)
                    && matches!(self.ui.detail, Detail::Widget(_) | Detail::Daylight) =>
            {
                if self.ui.can_back {
                    self.navigate_step(true);
                } else {
                    self.close();
                }
            }
            VK_ESCAPE if self.page == Some(Page::Settings) && self.ui.detail != Detail::Main => {
                self.action(Action::Detail(self.ui.detail.parent()))
            }
            VK_ESCAPE
                if self.page == Some(Page::Settings) && self.ui.section.parent().is_some() =>
            {
                self.action(Action::GoTo(Section::General))
            }

            VK_ESCAPE if self.page == Some(Page::Mixer) && self.ui.outputs.is_some() => {
                self.browse_outputs(false)
            }
            VK_ESCAPE => self.close(),
            VK_LEFT | VK_RIGHT
                if self.page == Some(Page::Mixer)
                    && matches!(self.fly.focus, Some(Action::Level(_))) =>
            {
                if let Some(Action::Level(id)) = self.fly.focus {
                    self.nudge(id, if key as u16 == VK_LEFT { -1 } else { 1 });
                }
            }
            VK_PRIOR | VK_NEXT | VK_HOME | VK_END
                if self.page == Some(Page::Settings)
                    && self.ui.detail == Detail::Screens
                    && self.ui.screen_pages() > 1
                    && self.ui.max_scroll() == 0 =>
            {
                let page = match key as u16 {
                    VK_HOME => 0,
                    VK_END => self.ui.screen_pages() - 1,
                    VK_PRIOR => self.ui.screen_page.saturating_sub(1),
                    _ => self.ui.screen_page + 1,
                };
                self.action(Action::ScreenPage(page));
            }
            VK_PRIOR | VK_NEXT | VK_HOME | VK_END
                if self.in_download_history() && self.ui.max_scroll() == 0 =>
            {
                self.page_downloads(match key as u16 {
                    VK_HOME => isize::MIN,
                    VK_END => isize::MAX,
                    VK_PRIOR => -1,
                    _ => 1,
                });
            }
            VK_PRIOR | VK_NEXT | VK_HOME | VK_END if self.browsing_history() => {
                self.scroll_history(match key as u16 {
                    VK_HOME => i32::MIN,
                    VK_END => i32::MAX,
                    VK_PRIOR => -1,
                    _ => 1,
                });
            }
            VK_PRIOR | VK_NEXT | VK_HOME | VK_END if self.page == Some(Page::Settings) => {
                let height = self.ui.size(self.page).1 - 40;
                self.scroll_by(
                    match key as u16 {
                        VK_HOME => -10000,
                        VK_END => 10000,
                        VK_PRIOR => -height,
                        _ => height,
                    },
                    true,
                )
            }
            VK_RETURN | VK_SPACE => {
                if let Some(action) = self.fly.focus.filter(|a| self.fly.hits.contains(*a)) {
                    self.action(action)
                }
            }
            VK_TAB | VK_RIGHT | VK_LEFT | VK_UP | VK_DOWN => {
                let hits = &self.fly.hits.0;
                let n = hits.len();
                if n == 0 {
                    return;
                }
                let back = matches!(key as u16, VK_LEFT | VK_UP)
                    || (key as u16 == VK_TAB && unsafe { GetKeyState(VK_SHIFT as i32) } < 0);
                let idx = hits.iter().position(|(_, a)| Some(*a) == self.fly.focus);
                let vertical = idx
                    .filter(|_| matches!(key as u16, VK_UP | VK_DOWN))
                    .and_then(|i| {
                        self.fly
                            .hits
                            .adjacent_language(i, !back)
                            .or_else(|| self.fly.hits.adjacent_style(i, !back))
                    });
                let next = if let Some(i) = vertical {
                    i
                } else if back {
                    (idx.unwrap_or(0) + n - 1) % n
                } else {
                    idx.map_or(0, |i| (i + 1) % n)
                };
                self.fly.focus = Some(hits[next].1);
                self.ui.slider_focused =
                    matches!(hits[next].1, Action::ControlGap(_) | Action::HoverDelay(_));
                if self.page == Some(Page::Downloads) {
                    self.ui.download_editing =
                        self.fly.focus == Some(Action::Download(DownloadAction::Field));
                }
                let r = hits[next].0;
                let visible = self.ui.size(self.page).1;
                let top = self.fly.hits.first_visible_y(next) + 10;
                if r.1 < top {
                    self.scroll_by(r.1 - top, false)
                } else if r.1 + r.3 > visible - 10 {
                    self.scroll_by(r.1 + r.3 - visible + 10, false)
                }
                self.fly.repaint();
            }
            _ => {}
        }
    }
    fn handle(&mut self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        // Reuse the existing shell and foreground notifications. If a
        // transfer or edit is in progress, retry only while both copies exist.
        if self.mode.preview()
            && hwnd == self.control.raw
            && msg == WM_TIMER
            && matches!(w, T_EXPOSURE | T_SETTLE | T_POSITION | T_TIME)
            && self.mode.yields_to_stable()
        {
            if self.ready_to_restart() {
                unsafe { PostQuitMessage(0) };
                return Some(0);
            }
            // Host::timer disarms the current timer before delivery.
            self.timer(w);
            unsafe {
                SetTimer(self.control.raw, T_EXPOSURE, 1500, None);
            }
            return Some(0);
        }
        if msg == WM_HOTKEY && hwnd == self.control.raw {
            self.hotkey_event(w, l);
            return Some(0);
        }
        if self.glance.window.as_ref().is_some_and(|t| t.raw == hwnd) {
            return self.glance_event(msg, l);
        }
        if self.toast.window.as_ref().is_some_and(|t| t.raw == hwnd) {
            return self.toast_event(msg, w, l);
        }
        if self.profile_dialog_open()
            && (msg == REQUEST
                || msg == native::TRAY
                || msg == WM_HOTKEY
                || (msg == WM_CLOSE && hwnd == self.fly.raw))
        {
            return Some(0);
        }
        if msg == WM_MOUSEWHEEL
            && (self.wheel_over_player(w, l)
                || self.wheel_over_mixer(w, l)
                || self.wheel_over_tool(w, l))
        {
            return Some(0);
        }
        let card = hwnd == self.fly.raw;
        if card && self.fly.expanding() {
            // Never route a click through the moving surface to a control
            // that is still hidden. Keyboard commands and wheel scrolls use the final layout.
            match msg {
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP => return Some(0),
                WM_MOUSEWHEEL | WM_XBUTTONDOWN | WM_XBUTTONUP => self.step_expansion(true),
                WM_KEYDOWN if w as u16 != VK_ESCAPE => self.step_expansion(true),
                _ => {}
            }
        }
        // A click can open/close a menu and the next key can arrive before
        // its posted paint. Resolve input against the current controls once.
        // Leave wheel, pointer motion and ordinary typing fully coalesced.
        let key_needs_hits = msg == WM_KEYDOWN
            && matches!(
                w as u16,
                VK_RETURN | VK_SPACE | VK_TAB | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT
            );
        if card
            && (msg == native::RENDER
                || matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP)
                || key_needs_hits)
        {
            if self.fly.render_pending() {
                self.card_paints += 1;
                self.fly.paint(&self.ui, self.page, now());
                self.refresh_clock();
            }
            if msg == native::RENDER {
                return Some(0);
            }
        }
        if msg == self.created && msg != 0 && hwnd == self.control.raw {
            self.shell_events = ShellEvents::attach();
            unsafe {
                SetTimer(self.control.raw, T_SETTLE, 1500, None);
            }
            if !self.mode.demo {
                self.tray = None;
                self.tray = Tray::add(self.control.raw);
            }
            self.layout();
            return Some(0);
        }
        if self.changed != 0 && msg == self.changed && self.ui.cfg.ai {
            self.reload();
            return Some(0);
        }
        let found = (0..self.slots.len()).find_map(|s| {
            barlets::layout::ALL
                .into_iter()
                .find(|&w| self.widget_at(s, w).raw == hwnd)
                .map(|w| (s, w))
        });
        let screen = found.map_or(0, |v| v.0);
        let part = found.map(|v| v.1);
        if msg == WM_LBUTTONDOWN
            && part.is_some()
            && self.origin != screen
            && self.page.is_some()
            && !self.ui.pinned
        {
            self.close();
        }
        if msg == native::TRAY || (msg == REQUEST && self.page.is_none()) {
            self.origin = 0;
            self.anchor = None;
        }
        if self.drag.is_some() {
            match msg {
                WM_CANCELMODE | WM_CAPTURECHANGED if part.is_some() => {
                    self.end_drag(false);
                    return Some(0);
                }
                WM_MOUSEMOVE | WM_LBUTTONUP if part.is_some() => {
                    if msg == WM_MOUSEMOVE {
                        let at = if self.mode.smoke {
                            let r = self.widget_at(screen, part.unwrap()).rect();
                            POINT {
                                x: r.left + l as i16 as i32,
                                y: r.top + (l >> 16) as i16 as i32,
                            }
                        } else {
                            native::cursor()
                        };
                        self.move_to(at);
                    }
                    if msg == WM_MOUSEMOVE || self.end_drag(true) {
                        return Some(0);
                    }
                }
                WM_DISPLAYCHANGE | WM_DPICHANGED => {
                    self.end_drag(false);
                }
                _ => {}
            }
        }
        if card && self.ui.language_menu && msg == WM_LBUTTONDOWN && self.fly.hit(l).is_none() {
            self.down = None;
            self.action(Action::LanguageMenu);
            return Some(0);
        }
        if card
            && self.page == Some(Page::Settings)
            && self.ui.download_panel.proxy.is_some()
            && matches!(msg, WM_KEYDOWN | WM_CHAR | WM_PASTE | WM_LBUTTONDOWN)
            && self.proxy_event(msg, w, l)
        {
            return Some(0);
        }
        if card && self.page == Some(Page::Settings) && self.settings_slider_event(msg, l) {
            return Some(0);
        }
        if card && self.page == Some(Page::Media) && self.scrub_event(msg, l) {
            return Some(0);
        }
        if card && self.page == Some(Page::Brightness) && self.light_slider_event(msg, l) {
            return Some(0);
        }
        if card && self.page == Some(Page::Mixer) && self.slider_event(msg, l) {
            return Some(0);
        }
        if card
            && self.page == Some(Page::Downloads)
            && matches!(msg, WM_KEYDOWN | WM_CHAR | WM_PASTE | WM_LBUTTONDOWN)
            && self.line_event(msg, w, l)
        {
            return Some(0);
        }
        if card && self.card_drag_event(msg, w, l) {
            return Some(0);
        }
        if let Some(widget) = part {
            self.hover_item(screen, widget, msg, l);
        }
        let win = match part {
            Some(item) => &mut self.slots[screen][item as usize],
            None if card => &mut self.fly,
            None => &mut self.control,
        };
        match msg {
            native::RENDER => {
                self.strip_paints += 1;
                if part == Some(Widget::Mixer) {
                    self.ui.master_level = self.master.level(screen);
                    self.ui.master_phase = self.master.digit_phase(screen);
                }
                let detail = self.ui.player_level;
                if part == Some(Widget::Player) {
                    self.ui.player_level = self.player_audio.feedback(screen);
                }
                if part == Some(Widget::Brightness) {
                    self.ui.brightness_display = screen;
                }
                win.paint(&self.ui, part.map(Page::Strip), now());
                if part == Some(Widget::Timers) {
                    self.time_strip_clock();
                }
                self.ui.player_level = detail;
                self.ui.master_level = None;
                self.ui.master_phase = None;
                if let Some(widget) = part {
                    self.refresh_glance(screen, widget);
                }
                if matches!(part, Some(Widget::Battery | Widget::Limits)) {
                    self.motion();
                }
            }
            WM_ERASEBKGND => return Some(1),
            WM_MOUSEACTIVATE if !card => return Some(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                self.down = win.hit(l).map(|a| (hwnd, a));
                if self.down.is_some() && !self.mode.smoke {
                    watch_leave(hwnd);
                }
                if let Some(item) = part {
                    self.press(screen, item, l);
                }
            }
            WM_LBUTTONUP => {
                if let Some((owner, a)) = self.down.take()
                    && owner == hwnd
                    && Some(a) == win.hit(l)
                {
                    if !card
                        && (a == Action::Open(self.page.unwrap_or(Page::Settings))
                            || (self.page == Some(Page::Media)
                                && a == Action::OpenPlayer(self.ui.track.session_id)))
                        && self.page.is_some()
                    {
                        if !self.ui.pinned
                            && let Some(widget) = part
                            && self.collapse_to_glance(screen, widget, l)
                        {
                            return Some(0);
                        }
                        self.close();
                    } else {
                        if !card
                            && self.page.is_some()
                            && !self.ui.pinned
                            && matches!(a, Action::Control(_) | Action::PlayerControl(..))
                        {
                            self.close()
                        }
                        if !card && matches!(a, Action::Open(_) | Action::OpenPlayer(_)) {
                            self.clear_nav();
                        }
                        self.action(a);
                    }
                }
                if let Some(widget) = part
                    && self.page.is_none()
                {
                    self.refresh_glance(screen, widget);
                }
            }
            WM_RBUTTONUP => {
                let tool = part.map(Page::Strip).or(self.page).and_then(Page::tool);
                if part.is_some() {
                    self.clear_nav();
                    self.origin = screen;
                    self.anchor = part;
                    if let Some(item) = part {
                        self.ui.section = Section::from_widget(item);
                    }
                } else if card
                    && tool.is_none()
                    && let Some(from) = self.page.filter(|&p| p != Page::Settings)
                {
                    let section = Section::from_page(from);
                    let _ = self.record_nav(nav::NavTarget::Settings {
                        section,
                        detail: Detail::Main,
                    });
                    self.ui.section = section;
                }
                if let Some(widget) = tool {
                    if part.is_some() {
                        self.ui.section = Section::Appearance;
                        self.open(Page::Settings);
                        self.ui.detail = Detail::Widget(widget);
                        self.ui.scroll = 0;
                        self.fly.repaint();
                    } else {
                        self.action(Action::Detail(Detail::Widget(widget)));
                    }
                } else {
                    self.open(Page::Settings);
                }
            }
            WM_XBUTTONDOWN if card || (part.is_some() && self.page.is_some()) => {
                self.xbuttons_were_down = native::xbuttons_down();
                match ((w >> 16) & 0xffff) as u16 {
                    XBUTTON1 => {
                        self.navigate_step(true);
                    }
                    XBUTTON2 => {
                        self.navigate_step(false);
                    }
                    _ => {}
                }
                return Some(1);
            }
            WM_XBUTTONUP if card || (part.is_some() && self.page.is_some()) => {
                self.xbuttons_were_down = native::xbuttons_down();
                return Some(1);
            }
            WM_MOUSEMOVE => {
                let action = win.hit(l);
                if action != win.focus {
                    win.focus = action;
                    win.repaint();
                    // Smoke input is posted on a separate desktop. It supplies
                    // its own leave events instead of moving a user's cursor.
                    if !self.mode.smoke {
                        watch_leave(hwnd);
                    }
                }
                if action.is_some() {
                    unsafe {
                        SetCursor(LoadCursorW(
                            null_mut(),
                            if matches!(
                                action,
                                Some(Action::Rename | Action::Download(DownloadAction::Field))
                            ) {
                                IDC_IBEAM
                            } else if matches!(
                                action,
                                Some(Action::Insight(barlets::insights::Command::Evidence(_)))
                            ) {
                                IDC_ARROW
                            } else {
                                IDC_HAND
                            },
                        ));
                    }
                }
            }
            MOUSE_LEAVE | WM_CANCELMODE | WM_CAPTURECHANGED => {
                if self.drag.is_none() && self.down.is_some_and(|(owner, _)| owner == hwnd) {
                    self.down = None;
                }
                if win.focus.take().is_some() {
                    win.repaint();
                }
            }
            WM_MOUSEWHEEL
                if card
                    && self.page == Some(Page::Settings)
                    && self.ui.detail == Detail::Screens
                    && self.ui.screen_pages() > 1
                    && self.ui.max_scroll() == 0 =>
            {
                self.action(Action::ScreenPage(
                    self.ui
                        .screen_page
                        .saturating_add_signed(-((w >> 16) as i16 as isize).signum()),
                ))
            }
            WM_MOUSEWHEEL if card && self.in_download_history() && self.ui.max_scroll() == 0 => {
                self.page_downloads(-((w >> 16) as i16 as isize).signum())
            }
            WM_MOUSEWHEEL if card && self.browsing_history() => {
                self.scroll_history(-((w >> 16) as i16 as i32).signum())
            }
            WM_MOUSEWHEEL if card && self.page == Some(Page::Mixer) => self.mixer_wheel(w, l),
            WM_MOUSEWHEEL if card => {
                if !self.daylight_wheel(w, l) {
                    self.scroll_by(-((w >> 16) as i16 as i32) * 84 / 120, true)
                }
            }
            // The first Escape may cancel a recorder or dismiss a menu.
            // A held key must not also close the surrounding settings window.
            WM_KEYDOWN if card && w == VK_ESCAPE as usize && l & (1 << 30) != 0 => return Some(0),
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
                if card && self.page == Some(Page::Settings) && self.ui.recording.is_some() =>
            {
                let pressed = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                if !pressed || l & (1 << 30) == 0 {
                    self.record_key(w as u16, pressed);
                }
                return Some(0);
            }
            WM_SYSCHAR
                if card
                    && self.page == Some(Page::Settings)
                    && matches!(self.fly.focus, Some(Action::RecordHotkey(_))) =>
            {
                return Some(0);
            }
            WM_CHAR if card && self.ui.accounts.edit.is_some() => {
                if let Some(edit) = &mut self.ui.accounts.edit
                    && edit.name.input(w as u16)
                {
                    self.fly.repaint();
                }
            }
            WM_KEYDOWN if card && self.account_key(w as u16) => {}
            WM_CHAR if card && self.ui.device_draft.is_some() => self.profile_char(w as u16),
            WM_KEYDOWN if card && self.profile_key(w as u16) => {}
            WM_KEYDOWN if card => self.keyboard(w as u32),
            WM_ACTIVATE | WM_ACTIVATEAPP | WM_KILLFOCUS
                if card
                    && self.page.is_some()
                    && self.mode.sample.is_none()
                    && ((msg == WM_ACTIVATE && w & 0xffff == WA_INACTIVE as usize)
                        || (msg == WM_ACTIVATEAPP && w == 0)
                        || msg == WM_KILLFOCUS) =>
            {
                unsafe {
                    PostMessageW(hwnd, DISMISS, self.popup_epoch, 0);
                }
                return None;
            }
            DISMISS => {
                if card
                    && w == self.popup_epoch
                    && !self.ui.download.folder_busy
                    && !self.profile_dialog_open()
                    && !self.ui.pinned
                    && self.drag.is_none()
                    && self.card_drag.is_none()
                    && unsafe { GetForegroundWindow() } != self.fly.raw
                {
                    self.close()
                }
            }
            barlets::updates::AUTO_UPDATED if hwnd == self.control.raw && l == 0 => {
                self.auto_updated(w);
            }
            barlets::updates::HEALTH if hwnd == self.control.raw => {
                let ready = self.tray.is_some()
                    || self.slots.iter().flatten().any(|slot| slot.visible())
                    || self.mode.smoke;
                return Some(match w {
                    0 => isize::from(ready),
                    barlets::updates::AUTOMATIC_UPDATE => isize::from(
                        ready
                            && self.ready_to_restart()
                            && self.ui.cfg.check_updates
                            && self.ui.cfg.auto_install
                            && self.ui.program.activity == barlets::updates::Activity::Downloading,
                    ),
                    barlets::updates::MANUAL_UPDATE => isize::from(
                        ready
                            && self.ready_to_restart()
                            && self.ui.program.installed
                            && self.ui.program.activity == barlets::updates::Activity::Downloading,
                    ),
                    barlets::updates::PORTABLE_UPDATE => isize::from(
                        ready
                            && self.ready_to_restart()
                            && self.ui.program.portable
                            && self.ui.program.activity == barlets::updates::Activity::Downloading,
                    ),
                    barlets::updates::PORTABLE
                        if ready
                            && (self.mode.smoke
                                || (!storage::PREVIEW
                                    && !self.mode.isolated()
                                    && !self.ui.program.installed))
                            && self.ui.program.activity == barlets::updates::Activity::Idle
                            && self.ui.device_draft.is_none()
                            && self.ui.daylight.is_none()
                            && !self.ui.brightness.busy()
                            && self.ui.accounts.edit.is_none()
                            && self.ui.download_panel.proxy.is_none()
                            && self.ui.recording.is_none()
                            && !self.ui.mic_busy()
                            && !self.ui.speaker_busy()
                            && self.drag.is_none()
                            && self.card_drag.is_none()
                            && self.down.is_none()
                            && self.scrub.is_none()
                            && self.slider.is_none()
                            && !self.download_busy()
                            && self.speed.is_none() =>
                    {
                        barlets::updates::PORTABLE as isize
                    }
                    _ => 0,
                });
            }
            WM_TIMER => self.timer(w),
            WM_CLOSE if card => self.close(),
            // A local menu swap may request a preview shutdown. Refuse it while a
            // transfer, shortcut edit, device draft or other operation is pending.
            #[cfg(feature = "local-preview")]
            WM_CLOSE
                if hwnd == self.control.raw && self.mode.preview() && !self.ready_to_restart() =>
            {
                return Some(1);
            }
            WM_CLOSE => unsafe { PostQuitMessage(0) },
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE | WM_THEMECHANGED
            | WM_SYSCOLORCHANGE | REPOSITION => {
                if hwnd == self.control.raw
                    && self.ui.cfg.follow_windows
                    && matches!(msg, WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE)
                {
                    self.ui.cfg.resolve_windows(native::light_apps());
                }
                if msg == WM_DISPLAYCHANGE && hwnd == self.control.raw {
                    self.cancel_light_drag();
                    self.brightness_topology_changed();
                }
                if msg == WM_SETTINGCHANGE {
                    if hwnd == self.control.raw
                        && self.ui.cfg.language == barlets::i18n::Language::System
                    {
                        barlets::i18n::set_language(self.ui.cfg.language);
                    }
                    self.system_motion = native::system_motion();
                    if !self.system_motion {
                        self.step_expansion(true);
                        self.end_slide();
                        self.tick_notice();
                        self.tick_glance();
                    }
                }
                unsafe {
                    SetTimer(self.control.raw, T_POSITION, 150, None);
                    if matches!(msg, WM_SETTINGCHANGE | WM_DISPLAYCHANGE) {
                        SetTimer(self.control.raw, T_SETTLE, 1500, None);
                    }
                }
            }
            VISIBILITY | WM_WTSSESSION_CHANGE => {
                if self.ui.notice.is_some() && !native::notifications_allowed() {
                    self.hide_notice();
                }
                // Allow shell state to settle after a task switch.
                if self.exposure.is_some() {
                    unsafe {
                        SetTimer(self.control.raw, T_EXPOSURE, 140, None);
                    }
                }
            }
            WM_TIMECHANGE | WM_POWERBROADCAST | WM_DEVICECHANGE => {
                // Broadcast once to the controller. No synchronous shell query
                // or full repaint for every window and every USB node.
                if hwnd == self.control.raw {
                    let resumed = msg == WM_POWERBROADCAST
                        && matches!(
                            w as u32,
                            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL
                        );
                    if (resumed || msg == WM_DEVICECHANGE)
                        && let Some(m) = &mut self.hardware
                    {
                        m.refresh();
                    }
                    if msg == WM_POWERBROADCAST && w as u32 == PBT_APMSUSPEND {
                        self.system_control.stop();
                        self.ui.system.pause();
                        self.daylight_power(true);
                    }
                    if resumed {
                        self.cancel_light_drag();
                        self.daylight_power(false);
                    } else if msg == WM_TIMECHANGE {
                        self.daylight_tick(true);
                    }
                    if msg == WM_TIMECHANGE || resumed {
                        self.tick_time();
                        self.usage_tick();
                        self.release_timer(true);
                        self.tool_update_timer(true);
                        self.repaint();
                        self.schedule();
                    }
                    if self.exposure.is_some() && msg != WM_DEVICECHANGE {
                        unsafe {
                            SetTimer(self.control.raw, T_EXPOSURE, 140, None);
                        }
                    }
                }
                return Some(1);
            }
            worker::WAKE => self.updates(),
            native::TRAY => match l as u32 & 0xffff {
                WM_CONTEXTMENU | WM_RBUTTONUP => {
                    self.clear_nav();
                    self.open(Page::Settings)
                }
                NIN_SELECT | WM_LBUTTONUP | 1025 => {
                    self.clear_nav();
                    self.open(if self.ui.cfg.ai {
                        Page::Limits
                    } else if self.ui.cfg.media {
                        Page::Media
                    } else if self.ui.cfg.battery {
                        Page::Battery
                    } else {
                        Page::Settings
                    })
                }
                _ => {}
            },
            REQUEST if w == 6 => {
                self.clear_nav();
                self.ui.section = Section::App;
                self.open(Page::Settings);
            }
            REQUEST => {
                self.clear_nav();
                self.open(match w {
                    1 => Page::Media,
                    2 => Page::Battery,
                    3 => Page::Limits,
                    4 => Page::Speed,
                    5 => Page::Mixer,
                    7 => Page::Downloads,
                    8 => Page::Brightness,
                    9 => Page::Timers,
                    10 => Page::System,
                    _ => Page::Settings,
                })
            }
            _ => return None,
        }
        Some(0)
    }
}
thread_local! {static HOST:RefCell<Option<Host>>=const{RefCell::new(None)};}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Win32 can re-enter while sizing, focusing or hiding a window. Only the outermost call
    // may borrow app state. DefWindowProc handles nested non-client messages.
    // A render received in a nested COM/Win32 loop still owns the
    // window's queued bit. Replay once when the outer handler unwinds.
    thread_local! {
        static DEFERRED:RefCell<Vec<(HWND,u32)>>=const{RefCell::new(Vec::new())};
    }
    let response = HOST.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            if matches!(msg, native::RENDER | worker::WAKE) {
                DEFERRED.with(|q| {
                    let mut q = q.borrow_mut();
                    if q.len() < barlets::layout::N * 2 + 4 && !q.contains(&(hwnd, msg)) {
                        q.push((hwnd, msg));
                    }
                });
                return Some(0);
            }
            return None;
        };
        let response = state.as_mut()?.handle(hwnd, msg, w, l);
        drop(state);
        DEFERRED.with(|q| {
            for (window, id) in q.borrow_mut().drain(..) {
                unsafe {
                    PostMessageW(window, id, 0, 0);
                }
            }
        });
        response
    });
    response.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, w, l) })
}

// Subscribe only to the Explorer process that owns the primary taskbar. In particular,
// text carets and window movements in other applications never wake this message loop.
struct ShellEvents(HWINEVENTHOOK);
impl ShellEvents {
    fn attach() -> Self {
        let mut pid = 0;
        // A zero PID would subscribe globally. Stay detached until TaskbarCreated instead.
        unsafe {
            let bar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
            if bar.is_null() || GetWindowThreadProcessId(bar, &mut pid) == 0 || pid == 0 {
                return Self(null_mut());
            }
            Self(SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                null_mut(),
                Some(location),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ))
        }
    }
}
impl Drop for ShellEvents {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // Destruction happens on the same thread that registered the hook.
            unsafe {
                UnhookWinEvent(self.0);
            }
        }
    }
}
unsafe extern "system" fn location(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object != 0 || hwnd.is_null() {
        return;
    }
    let mut name = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), 64) };
    let named = |s: &str| name[..len as usize].iter().copied().eq(s.encode_utf16());
    let relevant = named("Shell_TrayWnd")
        || named("Shell_SecondaryTrayWnd")
        || named("ReBarWindow32")
        || named("MSTaskSwWClass")
        || named("TrayNotifyWnd")
        || (named("WorkerW")
            && unsafe {
                let parent = GetAncestor(hwnd, GA_PARENT);
                let mut parent_name = [0u16; 64];
                let len = GetClassNameW(parent, parent_name.as_mut_ptr(), 64);
                parent_name[..len as usize]
                    .iter()
                    .copied()
                    .eq("Shell_SecondaryTrayWnd".encode_utf16())
            });
    if !relevant {
        return;
    }
    HOST.with(|cell| {
        if let Ok(state) = cell.try_borrow()
            && let Some(host) = state.as_ref()
        {
            unsafe {
                PostMessageW(host.control.raw, REPOSITION, 0, 0);
            }
        }
    });
}
fn main() {
    let mode = Mode::args();
    // OS windows, hooks and the process message pump are owned by this UI thread.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let other = FindWindowW(wide(&mode.class).as_ptr(), null());
        if std::env::args().skip(1).any(|s| s == "--quit") {
            if !other.is_null() {
                PostMessageW(other, WM_CLOSE, 0, 0);
            }
            return;
        }
        if mode.yields_to_stable() {
            return;
        }
        if !other.is_null() {
            let id = match mode.initial {
                _ if mode.updates => 6,
                Some(Page::Media) => 1,
                Some(Page::Battery) => 2,
                Some(Page::Limits) => 3,
                Some(Page::Speed) => 4,
                Some(Page::Mixer) => 5,
                Some(Page::Downloads) => 7,
                Some(Page::Brightness) => 8,
                Some(Page::Timers) => 9,
                Some(Page::System) => 10,
                _ => 0,
            };
            PostMessageW(other, REQUEST, id, 0);
            return;
        }
        let Some(mut app) = Host::new(mode) else {
            std::process::exit(2)
        };
        app.start();
        HOST.with(|c| *c.borrow_mut() = Some(app));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(mut host) = HOST.with(|cell| cell.borrow_mut().take()) {
            if host.mode.sample.is_some() {
                eprintln!(
                    "frames={} highlights={} strip_paints={} card_paints={} hid_attempts={} session={} playing={} quotas={} player_visible={} metrics_visible={} battery_visible={} tray={}",
                    host.frames,
                    host.highlights,
                    host.strip_paints,
                    host.card_paints,
                    host.readings,
                    host.ui.track.source.is_some(),
                    host.ui.track.playing,
                    host.ui.data.len(),
                    host.any_visible(Widget::Player),
                    host.any_visible(Widget::Limits),
                    host.any_visible(Widget::Battery),
                    host.tray.is_some()
                );
            }
            if host.mode.sample_meters() {
                eprintln!(
                    "system_visible={} readings={} process_list={} brightness_visible={} displays={} timer_visible={} timer_running={}",
                    host.any_visible(Widget::System),
                    host.ui.system.history.len(),
                    host.ui
                        .system
                        .reading
                        .as_ref()
                        .is_some_and(|r| r.processes_read),
                    host.any_visible(Widget::Brightness),
                    host.ui.brightness.displays.len(),
                    host.any_visible(Widget::Timers),
                    host.ui.timers.countdown.running()
                );
            }
            host.time_checkpoint();
            host.system_control.stop();
            host.exposure = None;
            host.tray = None;
            host.media = None;
            host.hardware = None;
            host.speed = None;
            host.traffic = None;
            host.transfer.shutdown();
            host.hotkeys = Default::default();
            host.stop_audio();
            for slot in host.slots.iter_mut().flatten() {
                slot.destroy();
            }
            if let Some(win) = &mut host.toast.window {
                win.destroy();
            }
            if let Some(win) = &mut host.glance.window {
                win.destroy();
            }
            host.fly.destroy();
            DestroyWindow(host.control.raw);
        }
    }
}
