#![windows_subsystem = "windows"]
//! UI thread, window events, visibility and scheduling.
mod audio_control;
mod device_edit;
mod drag;
mod motion;
use motion::{T_EXPOSURE, VISIBILITY};
mod native;
mod scrub;
use scrub::T_PLAYHEAD;
mod spotify;
mod toast;
mod updater;
mod worker;

use barlets::{
    devices::Sample,
    layout::Widget,
    model::{Filter, animate},
    quota::CLIENTS,
    storage::{self, wide},
    view::{Action, Page, Section, Ui},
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
const T_DRAG: usize = 6;
const T_OUTSIDE: usize = 7;
const T_IMPORT: usize = 8;
fn now() -> i64 {
    chrono::Utc::now().timestamp()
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
                "animation" | "limits" | "settings" | "media" | "static" | "ambient"
            );
        let initial = if flag("--settings") || flag("--updates") || scenario == "settings" {
            Some(Page::Settings)
        } else if flag("--mixer") || scenario == "mixer" {
            Some(Page::Mixer)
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
        let duration = if sample.is_some() {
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
    fn isolated(&self) -> bool {
        self.demo || self.sample.is_some()
    }
}
struct Host {
    ui: Ui,
    updater: updater::Controller,
    control: Window,
    slots: [Window; barlets::layout::N],
    drag: Option<drag::Drag>,
    anchor: Option<Widget>,
    fly: Window,
    toast: toast::Toast,
    page: Option<Page>,
    mode: Mode,
    tx: Relay,
    rx: Receiver<Update>,
    media: Option<Media>,
    hardware: Option<Hardware>,
    scrub: Option<scrub::Scrub>,
    controls: audio_control::Controls,
    speed: Option<worker::SpeedJob>,
    tray: Option<Tray>,
    created: u32,
    shell_events: ShellEvents,
    changed: u32,

    popup_epoch: usize,
    pointer_was_down: bool,
    down: Option<Action>,
    period: u32,
    exposure: Option<motion::Exposure>,
    ticks: u32,
    highlights: u64,
    system_motion: bool,

    frames: u64,
    strip_paints: u64,
    card_paints: u64,
    readings: u32,
    low_charge: barlets::devices::LowCharge,
    attempts: [i64; 2],
    report_refresh: bool,
    shortcut: Option<(u64, HWND, std::time::Instant, barlets::shortcut::Chord)>,
    delivery: Option<spotify::Dispatch>,
    last_shortcut: Option<std::time::Instant>,
}
impl Host {
    fn new(mode: Mode) -> Option<Self> {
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
                cfg: storage::settings(),
                connected: spotify::connected(),
                can_bind: spotify::built_in().is_some(),
                devices: storage::devices(now()),
                speed: storage::speed(now()),
                has_spotify: std::env::current_exe()
                    .is_ok_and(|p| p.with_file_name("barlets-spotify.exe").is_file()),
                ..Ui::default()
            }
        };
        if let Some(s) = mode.sample.as_deref() {
            ui.cfg = storage::Settings::default();
            if s == "microphone" {
                ui.cfg.microphone = true;
            }
            if s == "idle" {
                ui.cfg.filter = Filter::Spotify;
                ui.cfg.motion = false;
                ui.cfg.eco = true;
            }
            if s == "static" {
                ui.cfg.eco = true;
            }
            if matches!(s, "static" | "ambient" | "settings") {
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
        let created = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
        let changed = unsafe { RegisterWindowMessageW(wide(storage::CHANGE).as_ptr()) };
        let tray = if mode.smoke || mode.demo {
            None
        } else {
            Tray::add(control.raw)
        };
        if tray.is_none() {
            ui.cfg.tray_only = false
        }
        if mode.updates {
            ui.section = Section::App;
        }
        let updater = updater::Controller::new(&mut ui.program, mode.isolated());
        let low_charge = if !mode.isolated() && ui.cfg.low_notice {
            storage::alerts(now())
        } else {
            Default::default()
        };
        Some(Self {
            ui,
            updater,
            control,
            slots: [
                "Player",
                "Metrics",
                "Battery",
                "Speed",
                "Mixer",
                "Microphone",
            ]
            .map(|role| Window::slot(format!("{}.{role}", mode.class), Some(procedure))),
            drag: None,
            anchor: None,
            fly,
            toast: Default::default(),
            page: None,
            mode,
            tx,
            rx,
            media: None,
            hardware: None,
            scrub: None,
            controls: Default::default(),
            speed: None,
            tray,
            created,
            shell_events: ShellEvents::attach(),
            changed,

            popup_epoch: 0,
            pointer_was_down: false,
            down: None,
            period: 0,
            exposure: None,
            ticks: 0,
            highlights: 0,
            system_motion: native::system_motion(),

            frames: 0,
            strip_paints: 0,
            card_paints: 0,
            readings: 0,
            low_charge,
            attempts: [0; 2],
            report_refresh: false,
            shortcut: None,
            delivery: None,
            last_shortcut: None,
        })
    }
    fn start(&mut self) {
        if self.ui.cfg.ai && !self.mode.demo {
            self.tx.discover();
        }
        self.sync_workers();
        self.sync_audio();
        self.reload();
        self.layout();
        if let Some(p) = self.mode.initial {
            self.open(p);
        }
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
        let eco = self.ui.cfg.eco;
        if self.ui.cfg.battery && (enabled.bluetooth || enabled.hid.into_iter().any(|e| e)) {
            for (state, active) in self.ui.devices.0.iter_mut().zip(enabled.hid) {
                if !active {
                    state.sample = Sample::default();
                }
            }
            if let Some(h) = &mut self.hardware {
                h.configure(enabled, eco)
            } else {
                self.ui.probing = true;
                self.hardware = Some(Hardware::start(
                    self.tx.clone(),
                    enabled,
                    eco,
                    self.ui.devices,
                    !self.mode.isolated(),
                ));
            }
        } else {
            self.hardware = None;
            self.ui.probing = false;
            for state in &mut self.ui.devices.0 {
                state.sample = Sample::default();
            }
        }
        if self.ui.cfg.media {
            if let Some(m) = &mut self.media {
                m.filter(self.ui.cfg.filter)
            } else {
                self.media = Some(Media::start(self.tx.clone(), self.ui.cfg.filter))
            }
        } else {
            self.media = None;
            self.ui.track = Default::default();
            self.ui.timeline = None;
        }
    }
    fn reload(&mut self) {
        if self.mode.demo {
            return;
        }
        self.ui.data = if self.ui.cfg.ai {
            CLIENTS
                .iter()
                .filter_map(|(id, _)| storage::snapshot(id))
                .collect()
        } else {
            vec![]
        };
        self.ui.group = 0;
    }
    fn layout(&mut self) {
        if self.drag.is_some() {
            unsafe {
                SetTimer(self.control.raw, T_POSITION, 150, None);
            }
            return;
        }
        if !(self.ui.cfg.tray_only && self.tray.is_some())
            && let Some(bar) = native::Taskbar::inspect()
        {
            self.ui.light_bar = native::light_taskbar();
            let slots = bar
                .rail(self.ui.cfg.gap)
                .arrange(self.ui.widths(bar.dpi), self.ui.cfg.positions);
            for (i, item) in barlets::layout::ALL.into_iter().enumerate() {
                self.slots[i].dock(&bar, slots[i], self.ui.size(Some(Page::Strip(item))));
            }
        } else {
            for slot in &mut self.slots {
                slot.hide();
            }
        }
        if self.page.is_some() {
            self.place_card(false)
        }
        self.exposure_changed();
        self.schedule();
    }
    fn place_card(&mut self, activate: bool) {
        let anchor = match self.page {
            Some(Page::Media | Page::Spotify) => Some(Widget::Player),
            Some(Page::Battery) => Some(Widget::Battery),
            Some(Page::Speed) => Some(Widget::Speed),
            Some(Page::Mixer) => Some(Widget::Mixer),
            Some(Page::Limits) => Some(Widget::Limits),
            _ => self.anchor,
        };
        let mut target = anchor
            .filter(|&item| self.widget(item).visible())
            .map(|w| self.widget(w).rect())
            .unwrap_or_else(|| native::tray_rect(self.control.raw));
        if let Some(bar) = native::Taskbar::inspect() {
            target.top = bar.bounds.top;
            target.bottom = bar.bounds.bottom;
        }
        let (info, scale) = native::monitor(POINT {
            x: (target.left + target.right) / 2,
            y: (target.top + target.bottom) / 2,
        });
        self.ui.max_height = barlets::canvas::dip(info.rcWork.bottom - info.rcWork.top, scale) - 24;
        self.ui.max_width = barlets::canvas::dip(info.rcWork.right - info.rcWork.left, scale) - 24;
        self.ui.scroll = self.ui.scroll.clamp(0, self.ui.max_scroll());
        let size = self.ui.size(self.page);
        let (mut point, dpi) = native::flyout_position(target, size);
        if self.page == Some(Page::Settings)
            && !activate
            && self.fly.visible()
            && dpi == self.fly.dpi
        {
            let r = self.fly.rect();
            let gap = barlets::canvas::px(8, dpi);
            let area = info.rcWork;
            point.x = r.left.clamp(
                area.left + gap,
                (area.right - gap - barlets::canvas::px(size.0, dpi)).max(area.left + gap),
            );
            point.y = r.top.clamp(
                area.top + gap,
                (area.bottom - gap - barlets::canvas::px(size.1, dpi)).max(area.top + gap),
            );
        }
        self.fly.show(
            point,
            size,
            dpi,
            activate && !self.mode.smoke && self.mode.sample.is_none(),
        );
    }
    fn open(&mut self, page: Page) {
        self.hide_notice();
        self.ui.device_draft = None;
        self.ui.recording_shortcut = false;
        self.cancel_scrub();
        self.down = None;
        self.ui.status.clear();
        self.fly.focus = None;
        self.popup_epoch = self.popup_epoch.wrapping_add(1);
        self.ui.scroll = 0;
        self.ui.device_page = 0;
        self.ui.provider_page = 0;
        self.page = Some(page);
        self.sync_audio();
        if !self.mode.smoke && self.mode.sample.is_none() {
            self.pointer_was_down = native::mouse_down();
            // The desktop, title bars and other MA_NOACTIVATE surfaces need not send
            // WM_ACTIVATE. Check the physical button only while a flyout is visible.
            unsafe {
                SetTimer(self.control.raw, T_OUTSIDE, 30, None);
            }
        }
        if page == Page::Limits {
            self.reload();
        }
        self.place_card(true);
        self.schedule();
    }
    fn outside(&mut self) {
        if (self.page.is_none() && self.ui.notice.is_none()) || self.drag.is_some() {
            return;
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
        if self.fly.contains(at)
            || barlets::layout::ALL
                .into_iter()
                .any(|w| self.widget(w).contains(at))
        {
            return;
        }
        self.close();
    }
    fn close(&mut self) {
        self.hide_notice();
        self.ui.device_draft = None;
        self.ui.recording_shortcut = false;
        self.cancel_scrub();
        unsafe {
            KillTimer(self.control.raw, T_OUTSIDE);
        }
        self.page = None;
        self.sync_audio();
        if self.shortcut.take().is_some() {
            self.ui.saving = false;
        }
        self.fly.hide();
        self.down = None;
        self.ui.status.clear();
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
    fn idle_update_allowed(&self) -> bool {
        self.ui.cfg.check_updates
            && self.ui.cfg.auto_install
            && !self.mode.isolated()
            && self.page.is_none()
            && self.drag.is_none()
            && self.down.is_none()
            && self.scrub.is_none()
            && self.speed.is_none()
            && self.shortcut.is_none()
            && self.delivery.is_none()
            && self.ui.notice.is_none()
            && !self.ui.track.playing
            && barlets::updates::idle()
            && native::notifications_allowed()
    }
    fn save(&mut self) {
        if !self.mode.isolated() && storage::save("settings", &self.ui.cfg).is_err() {
            self.message("Не удалось сохранить настройки");
        }
    }
    fn repaint(&self) {
        for slot in &self.slots {
            slot.repaint();
        }
        if self.page.is_some() {
            self.fly.repaint();
        }
    }
    fn schedule(&mut self) {
        self.ui.reduced = !self.system_motion;
        self.motion();
        self.playback_clock();
        self.release_timer(false);
        // All quota, device age and import timers fire at their next relevant boundary.
        unsafe {
            KillTimer(self.control.raw, T_IMPORT);
            if !self.mode.isolated()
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
            KillTimer(self.control.raw, T_TIME);
            let t = now();
            let mut next = None;
            if self.ui.cfg.ai
                && (self.widget(Widget::Limits).visible() || self.page == Some(Page::Limits))
            {
                for s in &self.ui.data {
                    if self.page == Some(Page::Limits) && s.fresh(t) {
                        let age = t.saturating_sub(s.captured).max(0);
                        let minute = 60 - age % 60;
                        next = Some(next.map_or(minute, |old: i64| old.min(minute)));
                    }
                    for reset in s
                        .rows
                        .iter()
                        .filter_map(|q| q.reset)
                        .chain([s.captured.saturating_add(3601)])
                    {
                        if reset > t {
                            let mut delta = reset - t;
                            if self.page == Some(Page::Limits) {
                                delta = (delta - 1) % 60 + 1;
                            }
                            next = Some(next.map_or(delta, |old: i64| old.min(delta)));
                        }
                    }
                }
            }
            if self.page == Some(Page::Battery)
                && self
                    .ui
                    .devices
                    .0
                    .iter()
                    .any(|state| state.sample.battery.is_none() && state.last.is_some())
            {
                next = Some(60)
            }
            if let Some(seconds) = next {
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
                Update::Devices(enabled, samples, accessories)
                    if self.ui.cfg.battery
                        && worker::Probes::from_settings(&self.ui.cfg) == enabled =>
                {
                    self.readings += 1;
                    let time = now();
                    if !self.mode.isolated() && self.ui.cfg.low_notice {
                        let before = self.low_charge;
                        let allowed = self.ui.notice.is_none() && native::notifications_allowed();
                        if let Some(items) = self.low_charge.observe_at(
                            self.ui.cfg.profiles.thresholds(self.ui.cfg.low_level),
                            &samples,
                            &accessories,
                            time,
                            allowed,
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
                    changed |= self.ui.devices.observe(samples, time)
                        || self.ui.probing
                        || self.ui.accessories != accessories;
                    self.ui.accessories = accessories;
                    self.ui.device_page %= self.ui.device_pages();
                    self.ui.probing = false;
                }
                Update::Progress(key, revision, value)
                    if self.media.as_ref().is_some_and(|m| m.binding == key)
                        && self.ui.track.revision == revision =>
                {
                    let before = self.ui.timeline;
                    self.ui.timeline = value;
                    self.ui.clock_ms = chrono::Utc::now().timestamp_millis();
                    if self.page == Some(Page::Media) && before != value {
                        if before.map(|t| (t.total_ms, t.seek))
                            != value.map(|t| (t.total_ms, t.seek))
                        {
                            self.cancel_scrub();
                            self.place_card(false);
                        }
                        self.playback_clock();
                        self.fly.repaint();
                    }
                }
                Update::Music(key, t, value)
                    if self.media.as_ref().is_some_and(|m| m.binding == key) =>
                {
                    if self.ui.track.revision != t.revision
                        && matches!(
                            self.down,
                            Some(Action::Star | Action::LikeHere | Action::Control(_))
                        )
                    {
                        self.down = None;
                    }
                    self.cancel_scrub();
                    self.ui.timeline = value;
                    self.ui.clock_ms = chrono::Utc::now().timestamp_millis();
                    if t.source != self.ui.track.source
                        || t.title != self.ui.track.title
                        || t.artist != self.ui.track.artist
                    {
                        self.ui.saved = false;
                    }
                    self.ui.track = t;
                    changed = true;
                }
                Update::Mixer(epoch, serial, snapshot, ok) => {
                    self.audio_update(epoch, serial, snapshot, ok)
                }
                Update::Speed(ev) => {
                    let end = matches!(ev, barlets::speed::Event::Finished(_));
                    if self.ui.speed.apply(ev, now())
                        && !self.mode.isolated()
                        && storage::save("speed", &self.ui.speed.history).is_err()
                    {
                        self.message("Не удалось сохранить результат");
                    }
                    if end {
                        self.speed = None;
                        changed = true;
                    } else {
                        self.widget(Widget::Speed).repaint();
                        if self.page == Some(Page::Speed) {
                            self.fly.repaint();
                        }
                    }
                }
                Update::Message(m) => self.message(m),
                Update::Shortcut(key, revision, confirmed)
                    if self.media.as_ref().is_some_and(|m| m.binding == key) =>
                {
                    if let Some((id, previous, start, shortcut)) = self.shortcut.take() {
                        self.ui.saving = false;
                        if !confirmed
                            || revision != id
                            || self.ui.track.revision != revision
                            || !self.ui.spotify_track()
                            || start.elapsed().as_millis() > 2000
                            || unsafe { GetForegroundWindow() } != previous
                        {
                            self.message("Команда отменена. Сменился трек или окно");
                        } else if !self.mode.isolated() {
                            self.begin_shortcut(revision, shortcut, previous);
                        }
                        changed = true;
                    }
                }
                Update::DetectedShortcut(epoch, key) => {
                    self.ui.detecting_shortcut = false;
                    if epoch == self.popup_epoch && self.page == Some(Page::Spotify) {
                        if let Some(chord) = key {
                            self.ui.cfg.spotify_key = chord.label();
                            self.ui.spotify_notice = "Сочетание получено от Spotify".into();
                            self.save();
                        } else {
                            self.ui.spotify_notice =
                                "Не найдено. Нажмите на сочетание и задайте своё".into();
                        }
                    }
                    changed = true;
                }
                Update::SpotifyAccount(login, code) => {
                    self.ui.authorizing = false;
                    self.ui.connected = spotify::connected();
                    if code == Some(0) {
                        self.ui.cfg.spotify_library = login && self.ui.connected;
                        self.save();
                    }
                    self.ui.saved = false;
                    self.ui.spotify_notice = match (code, login) {
                        (Some(0), true) if self.ui.connected => "Spotify подключён",
                        (Some(0), false) => "Локальный доступ удалён",
                        (Some(7), _) => "Вход отменён",
                        (Some(2), _) => "Проверьте Client ID и Redirect URI",
                        _ => "Не удалось изменить подключение",
                    }
                    .into();
                    changed = true;
                }
                Update::Favorite(selection, result) => {
                    self.ui.saving = false;
                    if matches!(result, Some(2) | Some(3)) {
                        self.ui.connected = false;
                        self.ui.spotify_notice = "Подключите Spotify повторно".into();
                        if self.page == Some(Page::Media) {
                            self.open(Page::Spotify);
                        }
                    }
                    if selection.matches(&self.ui.track) {
                        self.ui.saved = result == Some(0);
                        if self.page == Some(Page::Media) {
                            self.message(match result {
                                Some(0) => "В избранном Spotify",
                                Some(2) => "Подключите Spotify в настройках",
                                Some(3) => "Подключите Spotify повторно",
                                Some(4) => "В Spotify сейчас другой трек",
                                Some(6) => "Слишком много запросов. Попробуйте позже",
                                _ => "Не удалось добавить в избранное",
                            })
                        }
                    }
                    changed = true;
                }
                Update::Discovered(clients, commands) => {
                    self.ui.clients = clients;
                    self.ui.commands = commands;
                    changed = true;
                }
                Update::Release(task, result) => self.release_result(task, result),
                Update::Refreshed(ok) => {
                    self.ui.refreshing = false;
                    self.reload();
                    if self.report_refresh && self.page == Some(Page::Limits) {
                        self.message(if ok {
                            "Данные обновлены"
                        } else {
                            "Не удалось обновить"
                        });
                    }
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            self.layout();
        }
    }
    fn refresh(&mut self, manual: Option<usize>) {
        if self.mode.isolated() {
            self.message("Пример · без запросов");
            return;
        }
        if self.ui.refreshing {
            return;
        }
        let epoch = now();
        let due = self.ui.refresh_delays(epoch, self.attempts);
        let mut list = Vec::new();
        for (i, &(id, name)) in CLIENTS.iter().take(2).enumerate() {
            let run = if let Some(provider) = manual {
                self.ui.commands[i]
                    && self.ui.clients.contains(&name)
                    && (i == provider
                        || (provider == usize::MAX && self.ui.cfg.provider_visible(id)))
            } else {
                due[i] == Some(0)
            };
            if run {
                self.attempts[i] = epoch;
                list.push(id);
            }
        }
        if list.is_empty() {
            if manual.is_some() {
                self.message("Данные передаёт клиент")
            }
        } else {
            self.report_refresh = manual.is_some();
            self.ui.refreshing = true;
            self.tx.refresh(list);
        }
    }
    fn action(&mut self, a: Action) {
        if a != Action::RecordShortcut {
            self.ui.recording_shortcut = false;
        }
        let old = self.ui.cfg.clone();
        let cfg = &mut self.ui.cfg;
        match a {
            Action::Tab(section) | Action::GoTo(section) => {
                self.hide_notice();
                if self.page != Some(Page::Settings) {
                    return;
                }
                self.ui.device_draft = None;
                self.ui.section = section;
                self.ui.scroll = 0;
                self.ui.status.clear();
                self.fly.focus = Some(a);
                self.sync_audio();
                self.fly.repaint();
                return;
            }
            Action::Open(p) => {
                if p == Page::Settings
                    && let Some(from) = self.page
                {
                    self.ui.section = Section::from_page(from);
                }
                self.open(p);
                return;
            }
            Action::Close => {
                self.close();
                return;
            }
            Action::Quit => {
                unsafe { PostQuitMessage(0) }
                return;
            }
            Action::Mixer => cfg.mixer = !cfg.mixer,
            Action::Microphone => cfg.microphone = !cfg.microphone,
            Action::AudioStep(step) => cfg.audio_step = step,
            Action::ActiveOnly => cfg.active_only = !cfg.active_only,
            Action::AudioPage(index) => {
                self.ui.audio_page = index.min(self.ui.audio_pages() - 1);
                self.fly.focus = None;
                self.fly.repaint();
                return;
            }
            Action::Level(_) => return,
            Action::Mute(id) => {
                self.mute(id);
                return;
            }
            Action::Speed => cfg.speed = !cfg.speed,
            Action::Extended(v) => cfg.extended = v,
            Action::ShowRates => cfg.show_rates = !cfg.show_rates,
            Action::RunSpeed => {
                if !self.mode.isolated()
                    && self.page == Some(Page::Speed)
                    && self.speed.is_none()
                    && self.ui.speed.begin()
                {
                    self.speed = Some(worker::SpeedJob::start(self.tx.clone(), cfg.extended));
                    self.layout();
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
            Action::Control(action) => {
                if self.mode.demo {
                    if action == barlets::media::Transport::Toggle {
                        self.ui.track.playing = !self.ui.track.playing;
                    }
                } else if self.mode.sample.is_none()
                    && let Some(m) = &self.media
                {
                    m.control(self.ui.track.revision, action)
                }
            }
            Action::Spotify => {
                self.open(Page::Spotify);
                return;
            }
            Action::UseLibrary(library) => {
                if self.page != Some(Page::Spotify)
                    || self.ui.saving
                    || self.ui.authorizing
                    || (library && !(self.ui.connected && self.ui.has_spotify))
                {
                    return;
                }
                cfg.spotify_library = library;
                self.ui.saved = false;
                self.ui.spotify_notice.clear();
            }
            Action::RecordShortcut if self.page == Some(Page::Spotify) => {
                self.ui.recording_shortcut = !self.ui.recording_shortcut;
                self.ui.status.clear();
                self.fly.repaint();
                return;
            }
            Action::ResetShortcut if self.page == Some(Page::Spotify) => {
                cfg.spotify_key.clear();
                self.ui.spotify_notice = "Стандартное сочетание Spotify".into();
                self.ui.status.clear();
            }
            Action::PasteShortcut if self.page == Some(Page::Spotify) => {
                if self.mode.isolated() {
                    self.message("Пример · вставка отключена");
                    return;
                }
                if let Some(v) = spotify::paste_chord(self.fly.raw) {
                    cfg.spotify_key = v.label();
                    self.ui.spotify_notice = "Сочетание сохранено".into();
                    self.ui.status.clear();
                } else {
                    self.message("Вставьте сочетание вроде Alt + Shift + B");
                    return;
                }
            }
            Action::DetectShortcut if self.page == Some(Page::Spotify) => {
                if self.mode.isolated() {
                    self.message("Пример · поиск отключён");
                    return;
                }
                if !self.ui.detecting_shortcut {
                    self.ui.detecting_shortcut = true;
                    self.ui.status.clear();
                    self.ui.spotify_notice.clear();
                    self.tx.detect_spotify_key(self.popup_epoch);
                    self.fly.repaint();
                }
                return;
            }
            Action::RecordShortcut
            | Action::PasteShortcut
            | Action::DetectShortcut
            | Action::ResetShortcut => return,

            Action::SpotifyLogin
            | Action::SpotifyDisconnect
            | Action::SpotifyDashboard
            | Action::SpotifyCallback => {
                if self.mode.isolated() {
                    self.message("Пример · команды отключены");
                    return;
                }
                if self.page != Some(Page::Spotify) || !self.ui.has_spotify {
                    return;
                }
                match a {
                    Action::SpotifyDashboard => {
                        if !spotify::dashboard(self.fly.raw) {
                            self.message("Не удалось открыть кабинет")
                        }
                    }
                    Action::SpotifyCallback => {
                        self.message(if spotify::copy_callback(self.fly.raw) {
                            "Redirect URI скопирован"
                        } else {
                            "Не удалось скопировать URI"
                        })
                    }
                    _ if !self.ui.saving && !self.ui.authorizing => {
                        let id = if a == Action::SpotifyLogin {
                            let Some(id) = spotify::client_id(self.fly.raw) else {
                                self.message("Скопируйте Client ID из кабинета Spotify");
                                return;
                            };
                            Some(id)
                        } else {
                            None
                        };
                        self.ui.authorizing = true;
                        self.ui.status.clear();
                        self.ui.spotify_notice.clear();
                        self.tx.account(id);
                    }
                    _ => {}
                }
            }
            Action::Star | Action::LikeHere => {
                if !self.ui.spotify_track()
                    || (self.ui.saved && a == Action::Star)
                    || self.ui.saving
                    || self.ui.authorizing
                {
                    return;
                }
                if self.ui.cfg.spotify_library
                    && (!self.ui.connected || !self.ui.has_spotify)
                    && a == Action::Star
                {
                    self.open(Page::Spotify);
                    return;
                }
                if self.mode.isolated() {
                    self.message("Пример · библиотека не изменена")
                } else if self.ui.cfg.spotify_library && a == Action::Star {
                    if self.page != Some(Page::Media) {
                        self.open(Page::Media);
                    }
                    if let Some(request) = self.ui.track.selection() {
                        self.ui.saving = true;
                        self.message("Сверяем трек со Spotify…");
                        self.tx.favorite(request);
                    }
                } else if (a == Action::Star || self.page == Some(Page::Spotify))
                    && let Some(media) = self.media.as_ref()
                {
                    let id = self.ui.track.revision;
                    if self
                        .last_shortcut
                        .is_some_and(|s| s.elapsed().as_millis() < 750)
                    {
                        return;
                    }
                    if media.check_spotify(id) {
                        self.shortcut = Some((
                            id,
                            unsafe { GetForegroundWindow() },
                            std::time::Instant::now(),
                            self.ui.cfg.chord(),
                        ));
                        self.ui.saving = true;
                    } else {
                        self.message("Сессия Spotify недоступна");
                    }
                }
            }
            Action::SetFilter(f) => {
                if cfg.filter == f {
                    return;
                }
                cfg.filter = f;
                if !self.mode.demo {
                    self.ui.track = Default::default();
                    self.ui.timeline = None;
                }
            }
            Action::Style(style) => cfg.style = style,
            Action::Light(light) => cfg.light = light,
            Action::Battery => cfg.battery = !cfg.battery,
            Action::Bluetooth => {
                cfg.bluetooth = !cfg.bluetooth;
                self.ui.device_page = 0;
            }
            Action::NextDevices => {
                self.ui.device_page = (self.ui.device_page + 1) % self.ui.device_pages();
                self.fly.repaint();
                return;
            }
            Action::EditDevice(_)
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
                self.fly.focus = Some(Action::EditDevice(draft.device));
                cfg.profiles.apply(draft);
            }
            Action::Device(device) => {
                let v = &mut cfg.enabled_devices[device as usize];
                *v = !*v;
            }
            Action::Low(level) => cfg.low_level = level,
            Action::CheckNow | Action::InstallUpdate | Action::OpenRelease | Action::Releases => {
                self.release_action(a);
                return;
            }
            Action::Automatic(idle) => {
                if self.ui.program.installed && cfg.check_updates {
                    cfg.auto_install = idle;
                }
            }
            Action::UpdateChecks => cfg.check_updates = !cfg.check_updates,
            Action::LowNotice => cfg.low_notice = !cfg.low_notice,
            Action::ReleaseNotice => cfg.release_notice = !cfg.release_notice,
            Action::NoticeDuration(seconds) => cfg.notice_secs = seconds,
            Action::NoticeCorner(corner) => cfg.corner = corner,
            Action::TestNotice => {
                self.show_notice(barlets::notice::Notice::sample());
                return;
            }
            Action::HideNotice => {
                self.hide_notice();
                return;
            }
            Action::ReadNotice => {
                match self.ui.notice.as_ref() {
                    Some(barlets::notice::Notice::Battery { preview: true, .. }) => {
                        self.hide_notice()
                    }
                    Some(barlets::notice::Notice::Battery { .. }) => self.open(Page::Battery),
                    Some(barlets::notice::Notice::Update { .. }) => {
                        self.ui.section = Section::App;
                        self.open(Page::Settings)
                    }
                    None => {}
                }
                return;
            }
            Action::Offline => cfg.show_offline = !cfg.show_offline,
            Action::ReadDevices => {
                if !self.ui.probing
                    && let Some(h) = &self.hardware
                {
                    self.ui.probing = true;
                    h.refresh();
                }
            }
            Action::Media => cfg.media = !cfg.media,
            Action::Ai => cfg.ai = !cfg.ai,
            Action::Motion(v) => {
                cfg.motion = v.is_some();
                if let Some(effect) = v {
                    cfg.effect = effect;
                }
            }
            Action::FitTitle => cfg.fit_title = !cfg.fit_title,
            Action::ControlGap(v) => cfg.control_gap = v,
            Action::TitleLimit(v) => cfg.title_limit = v,
            Action::Simple => cfg.simple_controls = !cfg.simple_controls,
            Action::Artwork => cfg.artwork_colors = !cfg.artwork_colors,
            Action::Backdrop(v) => cfg.backdrop = v,
            Action::Accent(v) => cfg.accent = v,
            Action::Density(widget, v) => cfg.density[widget as usize] = v,
            Action::Gap(v) => cfg.gap = v,
            Action::Preset(v) => cfg.positions = v.anchors(),
            Action::Lock => cfg.locked = !cfg.locked,
            Action::Eco => cfg.eco = !cfg.eco,
            Action::RefreshInterval(v) => cfg.refresh_mins = v,
            Action::Tray => {
                if self.tray.is_some() {
                    cfg.tray_only = !cfg.tray_only
                } else {
                    self.message("Значок недоступен в этом режиме");
                }
            }
            Action::Rescan => {
                if !self.mode.isolated() {
                    self.tx.discover();
                    if let Some(h) = &self.hardware {
                        h.refresh();
                    }
                    self.reload();
                }
                self.layout();
                self.message("Список обновлён");
                return;
            }
        }
        if old != self.ui.cfg {
            if old.microphone != self.ui.cfg.microphone || old.tray_only != self.ui.cfg.tray_only {
                self.sync_audio();
            }
            if old.notify_release()
                && !self.ui.cfg.notify_release()
                && matches!(self.ui.notice, Some(barlets::notice::Notice::Update { .. }))
            {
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
                || old.notice_secs != self.ui.cfg.notice_secs
                || old.light != self.ui.cfg.light
            {
                self.place_notice();
                self.tick_notice();
            }
            if old.media != self.ui.cfg.media
                || old.filter != self.ui.cfg.filter
                || old.battery != self.ui.cfg.battery
                || old.enabled_devices != self.ui.cfg.enabled_devices
                || old.bluetooth != self.ui.cfg.bluetooth
                || old.eco != self.ui.cfg.eco
            {
                self.sync_workers()
            }
            if old.media != self.ui.cfg.media || old.filter != self.ui.cfg.filter {
                self.ui.saved = false;
                if self.shortcut.take().is_some() {
                    self.ui.saving = false;
                }
            }
            if old.ai != self.ui.cfg.ai {
                if self.ui.cfg.ai && !self.mode.demo {
                    self.tx.discover();
                }
                self.reload()
            }
            self.save();
            self.layout();
        }
        self.schedule();
        self.repaint();
    }
    fn timer(&mut self, id: usize) {
        if !matches!(id, T_FRAME | T_DRAG | T_OUTSIDE) {
            unsafe {
                KillTimer(self.control.raw, id);
            }
        }
        match id {
            T_FRAME => self.next_frame(),
            toast::T_NOTICE => self.tick_notice(),
            spotify::T_SHORTCUT => self.advance_shortcut(),
            T_EXPOSURE => self.exposure_changed(),
            updater::T_UPDATE => self.release_tick(),
            T_IMPORT => {
                self.refresh(None);
                self.schedule();
                if self.page == Some(Page::Limits) {
                    self.fly.repaint();
                }
            }
            T_TIME => {
                self.repaint();
                self.schedule();
            }
            T_PLAYHEAD if self.page == Some(Page::Media) => {
                self.playback_clock();
                self.fly.repaint();
            }
            T_STOP => unsafe { PostQuitMessage(0) },
            T_MESSAGE => {
                self.ui.status.clear();
                if self.page == Some(Page::Limits) {
                    self.place_card(false)
                }
                self.fly.repaint();
            }
            T_POSITION => self.layout(),
            T_DRAG => self.poll_drag(),
            T_OUTSIDE => self.outside(),
            _ => {}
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
    fn record_key(&mut self, key: u16) {
        if matches!(
            key,
            VK_SHIFT
                | VK_MENU
                | VK_CONTROL
                | VK_LWIN
                | VK_RWIN
                | VK_LCONTROL
                | VK_RCONTROL
                | VK_LSHIFT
                | VK_RSHIFT
                | VK_LMENU
                | VK_RMENU
        ) {
            return;
        }
        if key == VK_ESCAPE {
            self.ui.recording_shortcut = false;
            self.ui.status.clear();
        } else if let Some(chord) = spotify::record(key) {
            self.ui.cfg.spotify_key = chord.label();
            self.ui.recording_shortcut = false;
            self.ui.status.clear();
            self.ui.spotify_notice = "Сочетание сохранено".into();
            self.save();
        } else {
            self.message("Используйте Ctrl или Alt и букву или цифру")
        }
        self.fly.repaint();
    }
    fn keyboard(&mut self, key: u32) {
        if self.page == Some(Page::Settings)
            && (0x31..0x31 + Section::ALL.len() as u32).contains(&key)
            && unsafe { GetKeyState(VK_CONTROL as i32) } < 0
        {
            self.action(Action::Tab(Section::ALL[(key - 0x31) as usize]));
            return;
        }
        if self.page == Some(Page::Media) && self.seek_keys(key as u16) {
            return;
        }
        match key as u16 {
            VK_ESCAPE => self.close(),
            VK_LEFT | VK_RIGHT
                if self.page == Some(Page::Mixer)
                    && matches!(self.fly.focus, Some(Action::Level(_))) =>
            {
                if let Some(Action::Level(id)) = self.fly.focus {
                    self.nudge(id, if key as u16 == VK_LEFT { -1 } else { 1 });
                }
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
                if let Some(action) = self.fly.focus {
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
                let next = if back {
                    (idx.unwrap_or(0) + n - 1) % n
                } else {
                    idx.map_or(0, |i| (i + 1) % n)
                };
                self.fly.focus = Some(hits[next].1);
                let r = hits[next].0;
                let visible = self.ui.size(self.page).1;
                if r.1 < 10 {
                    self.scroll_by(r.1 - 10, false)
                } else if r.1 + r.3 > visible - 10 {
                    self.scroll_by(r.1 + r.3 - visible + 10, false)
                }
                self.fly.repaint();
            }
            _ => {}
        }
    }
    fn handle(&mut self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if self.toast.window.as_ref().is_some_and(|t| t.raw == hwnd) {
            return self.toast_event(msg, w, l);
        }
        let card = hwnd == self.fly.raw;
        if msg == self.created && msg != 0 && hwnd == self.control.raw {
            self.shell_events = ShellEvents::attach();
            if !self.mode.demo {
                self.tray = None;
                self.tray = Tray::add(self.control.raw);
            }
            self.layout();
            return Some(0);
        }
        if self.changed != 0 && msg == self.changed && self.ui.cfg.ai {
            self.reload();
            self.layout();
            self.schedule();
            return Some(0);
        }
        let part = barlets::layout::ALL
            .into_iter()
            .find(|&w| self.widget(w).raw == hwnd);
        if self.drag.is_some() {
            match msg {
                WM_CANCELMODE | WM_CAPTURECHANGED if part.is_some() => {
                    self.end_drag(false);
                    return Some(0);
                }
                WM_MOUSEMOVE if part.is_some() => {
                    let x = if self.mode.smoke {
                        self.widget(part.unwrap()).rect().left + l as i16 as i32
                    } else {
                        native::cursor().x
                    };
                    self.move_to(x);
                    return Some(0);
                }
                WM_LBUTTONUP if part.is_some() => {
                    if self.end_drag(true) {
                        return Some(0);
                    }
                }
                WM_DISPLAYCHANGE | WM_DPICHANGED => {
                    self.end_drag(false);
                }
                _ => {}
            }
        }
        if card && self.page == Some(Page::Media) && self.scrub_event(msg, l) {
            return Some(0);
        }
        if card && self.page == Some(Page::Mixer) && self.slider_event(msg, l) {
            return Some(0);
        }
        let win = match part {
            Some(item) => &mut self.slots[item as usize],
            None if card => &mut self.fly,
            None => &mut self.control,
        };
        match msg {
            native::RENDER => {
                if card {
                    self.card_paints += 1;
                } else {
                    self.strip_paints += 1;
                }
                win.paint(
                    &self.ui,
                    if card {
                        self.page
                    } else {
                        part.map(Page::Strip)
                    },
                    now(),
                );
                if matches!(part, Some(Widget::Battery | Widget::Limits)) {
                    self.motion();
                }
            }
            WM_ERASEBKGND => return Some(1),
            WM_MOUSEACTIVATE if !card => return Some(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                self.down = win.hit(l);
                if let Some(item) = part {
                    self.press(item, l as i16 as i32);
                }
            }
            WM_LBUTTONUP => {
                if let Some(a) = self.down.take()
                    && Some(a) == win.hit(l)
                {
                    if !card
                        && a == Action::Open(self.page.unwrap_or(Page::Settings))
                        && self.page.is_some()
                    {
                        self.close();
                    } else {
                        if !card && self.page.is_some() && matches!(a, Action::Control(_)) {
                            self.close()
                        }
                        self.action(a);
                    }
                }
            }
            WM_RBUTTONUP => {
                self.anchor = part;
                if let Some(item) = part {
                    self.ui.section = Section::from_widget(item);
                }
                self.open(Page::Settings)
            }
            WM_MOUSEMOVE => {
                let action = win.hit(l);
                if action != win.focus {
                    win.focus = action;
                    win.repaint();
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        TrackMouseEvent(&mut track);
                    }
                }
                if action.is_some() {
                    unsafe {
                        SetCursor(LoadCursorW(
                            null_mut(),
                            if action == Some(Action::Rename) {
                                IDC_IBEAM
                            } else {
                                IDC_HAND
                            },
                        ));
                    }
                }
            }
            0x02a3 => {
                win.focus = None;
                win.repaint();
            }
            WM_MOUSEWHEEL if card && self.page == Some(Page::Mixer) => self.mixer_wheel(w, l),
            WM_MOUSEWHEEL if card => self.scroll_by(-((w >> 16) as i16 as i32) * 84 / 120, true),
            WM_KEYDOWN | WM_SYSKEYDOWN
                if card && self.page == Some(Page::Spotify) && self.ui.recording_shortcut =>
            {
                if l & (1 << 30) == 0 {
                    self.record_key(w as u16);
                }
                return Some(0);
            }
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
                    && self.drag.is_none()
                    && unsafe { GetForegroundWindow() } != self.fly.raw
                {
                    self.close()
                }
            }
            barlets::updates::HEALTH if hwnd == self.control.raw => {
                let ready = self.tray.is_some()
                    || self.slots.iter().any(|slot| slot.visible())
                    || self.mode.smoke;
                return Some(match w {
                    0 => isize::from(ready),
                    1 => isize::from(ready && self.idle_update_allowed()),
                    barlets::updates::PORTABLE
                        if ready
                            && (self.mode.smoke
                                || (!self.mode.isolated() && !self.ui.program.installed))
                            && self.ui.program.activity == barlets::updates::Activity::Idle
                            && self.ui.device_draft.is_none()
                            && !self.ui.recording_shortcut
                            && !self.ui.authorizing
                            && !self.ui.saving
                            && self.delivery.is_none()
                            && self.shortcut.is_none()
                            && self.drag.is_none()
                            && self.down.is_none()
                            && self.scrub.is_none()
                            && self.speed.is_none() =>
                    {
                        barlets::updates::PORTABLE as isize
                    }
                    _ => 0,
                });
            }
            WM_TIMER => self.timer(w),
            WM_CLOSE if card => self.close(),
            WM_CLOSE => unsafe { PostQuitMessage(0) },
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE | REPOSITION => {
                if msg == WM_SETTINGCHANGE {
                    self.system_motion = native::system_motion();
                }
                unsafe {
                    SetTimer(self.control.raw, T_POSITION, 150, None);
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
                if msg == WM_TIMECHANGE
                    || (msg == WM_POWERBROADCAST
                        && matches!(
                            w as u32,
                            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL
                        ))
                {
                    self.release_timer(true);
                }
                self.exposure_changed();
                if (msg == WM_DEVICECHANGE
                    || msg == WM_POWERBROADCAST
                        && matches!(
                            w as u32,
                            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL
                        ))
                    && let Some(m) = &self.hardware
                {
                    m.refresh();
                }
                self.repaint();
                self.schedule();
                return Some(1);
            }
            worker::WAKE => self.updates(),
            native::TRAY => match l as u32 & 0xffff {
                WM_CONTEXTMENU | WM_RBUTTONUP => self.open(Page::Settings),
                NIN_SELECT | WM_LBUTTONUP | 1025 => self.open(if self.ui.cfg.ai {
                    Page::Limits
                } else if self.ui.cfg.media {
                    Page::Media
                } else if self.ui.cfg.battery {
                    Page::Battery
                } else {
                    Page::Settings
                }),
                _ => {}
            },
            REQUEST if w == 6 => {
                self.ui.section = Section::App;
                self.open(Page::Settings);
            }
            REQUEST => self.open(match w {
                1 => Page::Media,
                2 => Page::Battery,
                3 => Page::Limits,
                4 => Page::Speed,
                5 => Page::Mixer,
                _ => Page::Settings,
            }),
            _ => return None,
        }
        Some(0)
    }
}
thread_local! {static HOST:RefCell<Option<Host>>=const{RefCell::new(None)};}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Win32 can re-enter while sizing, focusing or hiding a window. Only the outermost call
    // may borrow app state. DefWindowProc handles nested non-client messages.
    let response = HOST.with(|cell| {
        cell.try_borrow_mut()
            .ok()?
            .as_mut()?
            .handle(hwnd, msg, w, l)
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
    let class = String::from_utf16_lossy(&name[..len as usize]);
    if !matches!(
        class.as_str(),
        "Shell_TrayWnd" | "ReBarWindow32" | "MSTaskSwWClass" | "TrayNotifyWnd"
    ) {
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
        if !other.is_null() {
            let id = match mode.initial {
                _ if mode.updates => 6,
                Some(Page::Media) => 1,
                Some(Page::Battery) => 2,
                Some(Page::Limits) => 3,
                Some(Page::Speed) => 4,
                Some(Page::Mixer) => 5,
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
                    host.widget(Widget::Player).visible(),
                    host.widget(Widget::Limits).visible(),
                    host.widget(Widget::Battery).visible(),
                    host.tray.is_some()
                );
            }
            host.exposure = None;
            host.tray = None;
            host.media = None;
            host.hardware = None;
            host.speed = None;
            host.stop_audio();
            for slot in &mut host.slots {
                slot.destroy();
            }
            if let Some(win) = &mut host.toast.window {
                win.destroy();
            }
            host.fly.destroy();
            DestroyWindow(host.control.raw);
        }
    }
}
