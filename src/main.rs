#![windows_subsystem = "windows"]
//! UI thread, window events, visibility and scheduling.
mod native;
mod worker;

use barlets::{
    devices::{Display, Reading},
    model::{Filter, animate},
    quota::CLIENTS,
    storage::{self, wide},
    view::{Action, Page, Ui},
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
use worker::{Media, Mouse, Relay, Update};
const DISMISS: u32 = WM_APP + 3;
const REQUEST: u32 = WM_APP + 4;
const REPOSITION: u32 = WM_APP + 5;

const T_FRAME: usize = 1;
const T_TIME: usize = 2;
const T_STOP: usize = 3;
const T_MESSAGE: usize = 4;
const T_POSITION: usize = 5;
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

struct Mode {
    class: String,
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
                "animation" | "limits" | "settings" | "media" | "static"
            );
        let initial = if flag("--settings") || scenario == "settings" {
            Some(Page::Settings)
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
    control: Window,
    strip: Window,
    player: Window,
    fly: Window,
    page: Option<Page>,
    mode: Mode,
    tx: Relay,
    rx: Receiver<Update>,
    media: Option<Media>,
    mouse: Option<Mouse>,
    tray: Option<Tray>,
    created: u32,
    shell_events: ShellEvents,
    changed: u32,

    down: Option<Action>,
    animating: bool,
    system_motion: bool,

    frames: u64,
    strip_paints: u64,
    card_paints: u64,
    readings: u32,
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
                clients: barlets::sources::detect(),
                has_spotify: std::env::current_exe()
                    .is_ok_and(|p| p.with_file_name("barlets-spotify.exe").is_file()),
                ..Ui::default()
            }
        };
        if let Some(s) = mode.sample.as_deref() {
            ui.cfg = storage::Settings::default();
            if s == "idle" {
                ui.cfg.filter = Filter::Spotify;
                ui.cfg.motion = false;
            }
            if s == "static" {
                ui.track.playing = false;
            }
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
        Some(Self {
            ui,
            control,
            strip: Window::slot(format!("{}.Metrics", mode.class), Some(procedure)),
            player: Window::slot(format!("{}.Player", mode.class), Some(procedure)),
            fly,
            page: None,
            mode,
            tx,
            rx,
            media: None,
            mouse: None,
            tray,
            created,
            shell_events: ShellEvents::attach(),
            changed,

            down: None,
            animating: false,
            system_motion: native::system_motion(),

            frames: 0,
            strip_paints: 0,
            card_paints: 0,
            readings: 0,
        })
    }
    fn start(&mut self) {
        self.sync_workers();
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
        if self.ui.cfg.battery {
            self.mouse
                .get_or_insert_with(|| Mouse::start(self.tx.clone()));
        } else {
            self.mouse = None;
            self.ui.battery = Display::Unknown;
        }
        if self.ui.cfg.media {
            if let Some(m) = &self.media {
                m.filter(self.ui.cfg.filter)
            } else {
                self.media = Some(Media::start(self.tx.clone(), self.ui.cfg.filter))
            }
        } else {
            self.media = None;
            self.ui.track = Default::default();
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
        if !(self.ui.cfg.tray_only && self.tray.is_some())
            && let Some(bar) = native::Taskbar::inspect()
        {
            self.ui.light_bar = native::light_taskbar();
            let player_size = self.ui.size(Some(Page::PlayerStrip));
            let metrics_size = self.ui.size(None);
            let player = if self.ui.cfg.media { player_size.0 } else { 0 };
            let metrics = self.ui.metrics_width();
            let slots = bar.slots(player, metrics);
            self.strip.dock(&bar, slots.metrics, metrics_size);
            self.player.dock(&bar, slots.player, player_size);
        } else {
            self.strip.hide();
            self.player.hide();
        }
        if self.page.is_some() {
            self.place_card(false)
        }
        self.schedule();
    }
    fn place_card(&mut self, activate: bool) {
        let mut target = if self.page == Some(Page::Media) && self.player.visible() {
            self.player.rect()
        } else if self.strip.visible() {
            self.strip.rect()
        } else {
            native::tray_rect(self.control.raw)
        };
        if let Some(bar) = native::Taskbar::inspect() {
            target.top = bar.bounds.top;
            target.bottom = bar.bounds.bottom;
        }
        let (info, scale) = native::monitor(POINT {
            x: (target.left + target.right) / 2,
            y: (target.top + target.bottom) / 2,
        });
        self.ui.max_height = barlets::canvas::dip(info.rcWork.bottom - info.rcWork.top, scale) - 24;
        let size = self.ui.size(self.page);
        let (point, dpi) = native::flyout_position(target, size);
        self.fly.show(
            point,
            size,
            dpi,
            activate && !self.mode.smoke && self.mode.sample.is_none(),
        );
    }
    fn open(&mut self, page: Page) {
        self.ui.status.clear();
        self.fly.focus = None;
        self.page = Some(page);
        if page == Page::Limits {
            self.reload();
        }
        self.place_card(true);
        self.schedule();
    }
    fn close(&mut self) {
        self.page = None;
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
    fn save(&mut self) {
        if !self.mode.isolated() && storage::save("settings", &self.ui.cfg).is_err() {
            self.message("Не удалось сохранить настройки");
        }
    }
    fn repaint(&self) {
        self.player.repaint();
        if self.strip.visible() {
            self.strip.repaint();
        }
        if self.page.is_some() {
            self.fly.repaint();
        }
    }
    fn schedule(&mut self) {
        let visible = self.player.visible();
        let active = animate(
            self.ui.track.playing,
            self.ui.cfg.motion && self.system_motion && self.ui.cfg.media,
            visible,
        );
        // Only a visible, playing session may have a periodic frame timer. Time-sensitive
        // values instead schedule the next visible boundary or expiration once.
        unsafe {
            if active != self.animating {
                if active {
                    self.animating = SetTimer(self.control.raw, T_FRAME, 83, None) != 0
                } else {
                    KillTimer(self.control.raw, T_FRAME);
                    self.animating = false;
                }
            }
            KillTimer(self.control.raw, T_TIME);
            let t = now();
            let mut next = None;
            if self.ui.cfg.ai && (self.strip.visible() || self.page == Some(Page::Limits)) {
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
            if self.page == Some(Page::Battery) && matches!(self.ui.battery, Display::LastKnown(_))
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
                Update::Battery(sample) if self.ui.cfg.battery => {
                    self.readings += 1;
                    if matches!(sample, Some(Reading::Live(_))) {
                        self.ui.battery_at = Some(now())
                    }
                    let new = self.ui.battery.observe(sample);
                    changed |= self.ui.battery != new;
                    self.ui.battery = new;
                }
                Update::Music(t) if self.ui.cfg.media => {
                    if t.source != self.ui.track.source
                        || t.title != self.ui.track.title
                        || t.artist != self.ui.track.artist
                    {
                        self.ui.saved = false;
                    }
                    self.ui.track = t;
                    changed = true;
                }
                Update::Message(m) => self.message(m),
                Update::Favorite(selection, result) => {
                    self.ui.saving = false;
                    if selection.matches(&self.ui.track) {
                        self.ui.saved = result == Some(0);
                        if self.page == Some(Page::Media) {
                            self.message(match result {
                                Some(0) => "В избранном Spotify",
                                Some(2) => "Подключение · barlets-spotify connect CLIENT_ID",
                                Some(3) => "Подключите Spotify повторно",
                                Some(4) => "В Spotify сейчас другой трек",
                                Some(6) => "Слишком много запросов. Попробуйте позже",
                                _ => "Не удалось добавить в избранное",
                            })
                        }
                    }
                    changed = true;
                }
                Update::Refreshed(ok) => {
                    self.ui.refreshing = false;
                    self.reload();
                    if self.page == Some(Page::Limits) {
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
    fn action(&mut self, a: Action) {
        let old = self.ui.cfg.clone();
        let cfg = &mut self.ui.cfg;
        match a {
            Action::Open(p) => {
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
            Action::Clock => cfg.clock = !cfg.clock,
            Action::ShowProvider(i) => cfg.toggle_provider(CLIENTS[i].0),
            Action::SelectPriority(v) => cfg.priority = v,
            Action::More => {
                self.ui.group = self.ui.group.wrapping_add(1);
                self.place_card(false)
            }
            Action::Refresh(i) => {
                if self.mode.isolated() {
                    self.message("Пример · без запросов")
                } else if !self.ui.refreshing {
                    let providers: Vec<_> = self
                        .ui
                        .providers()
                        .into_iter()
                        .filter(|&j| j < 2 && (i == usize::MAX || i == j))
                        .map(|j| CLIENTS[j].0)
                        .collect();
                    if providers.is_empty() {
                        self.message("Данные передаёт клиент")
                    } else {
                        self.ui.refreshing = true;
                        self.tx.refresh(providers);
                    }
                }
            }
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
            Action::Star => {
                if !self.ui.spotify_track() || self.ui.saved || self.ui.saving {
                    return;
                }
                if self.page != Some(Page::Media) {
                    self.open(Page::Media);
                }
                if self.mode.isolated() {
                    self.ui.saved = true;
                    self.message("Пример · библиотека не изменена")
                } else if let Some(request) = self.ui.track.selection() {
                    self.ui.saving = true;
                    self.message("Сверяем трек со Spotify…");
                    self.tx.favorite(request);
                }
            }
            Action::SetFilter(f) => {
                if cfg.filter == f {
                    return;
                }
                cfg.filter = f;
                if !self.mode.demo {
                    self.ui.track = Default::default();
                }
            }
            Action::Style(style) => cfg.style = style,
            Action::Light(light) => cfg.light = light,
            Action::Battery => cfg.battery = !cfg.battery,
            Action::Media => cfg.media = !cfg.media,
            Action::Ai => cfg.ai = !cfg.ai,
            Action::Motion => cfg.motion = !cfg.motion,
            Action::Tray => {
                if self.tray.is_some() {
                    cfg.tray_only = !cfg.tray_only
                } else {
                    self.message("Значок недоступен в этом режиме");
                }
            }
            Action::Rescan => {
                self.layout();
                self.message("Расположение обновлено");
                return;
            }
        }
        if old != self.ui.cfg {
            if old.media != self.ui.cfg.media
                || old.filter != self.ui.cfg.filter
                || old.battery != self.ui.cfg.battery
            {
                self.sync_workers()
            }
            if old.media != self.ui.cfg.media || old.filter != self.ui.cfg.filter {
                self.ui.saved = false;
            }
            if old.ai != self.ui.cfg.ai {
                self.reload()
            }
            self.save();
            self.layout();
        }
        self.schedule();
        self.repaint();
    }
    fn timer(&mut self, id: usize) {
        if id != T_FRAME {
            unsafe {
                KillTimer(self.control.raw, id);
            }
        }
        match id {
            T_FRAME if self.animating => {
                self.frames += 1;
                self.ui.frame = self.ui.frame.wrapping_add(1);
                self.player.animate(&self.ui);
            }
            T_TIME => {
                self.repaint();
                self.schedule();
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
            _ => {}
        }
    }
    fn keyboard(&mut self, key: u32) {
        match key as u16 {
            VK_ESCAPE => self.close(),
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
                self.fly.repaint();
            }
            _ => {}
        }
    }
    fn handle(&mut self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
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
        let player = hwnd == self.player.raw;
        let win = if card {
            &mut self.fly
        } else if player {
            &mut self.player
        } else {
            &mut self.strip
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
                    } else if player {
                        Some(Page::PlayerStrip)
                    } else {
                        None
                    },
                    now(),
                );
            }
            WM_ERASEBKGND => return Some(1),
            WM_MOUSEACTIVATE if !card => return Some(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => self.down = win.hit(l),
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
                        self.action(a);
                    }
                }
            }
            WM_RBUTTONUP => self.open(Page::Settings),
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
                        SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                    }
                }
            }
            0x02a3 => {
                win.focus = None;
                win.repaint();
            }
            WM_KEYDOWN if card => self.keyboard(w as u32),
            WM_ACTIVATE
                if card
                    && (w & 0xffff) == WA_INACTIVE as usize
                    && !self.mode.smoke
                    && self.mode.sample.is_none() =>
            {
                unsafe {
                    PostMessageW(hwnd, DISMISS, 0, 0);
                }
                return None;
            }
            DISMISS => {
                if unsafe { GetForegroundWindow() } != self.fly.raw {
                    self.close()
                }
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
            WM_TIMECHANGE | WM_POWERBROADCAST | WM_DEVICECHANGE => {
                if let Some(m) = &self.mouse {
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
            REQUEST => self.open(match w {
                1 => Page::Media,
                2 => Page::Battery,
                3 => Page::Limits,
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
                Some(Page::Media) => 1,
                Some(Page::Battery) => 2,
                Some(Page::Limits) => 3,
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
                    "frames={} strip_paints={} card_paints={} hid_attempts={} session={} playing={} quotas={} player_visible={} metrics_visible={} tray={}",
                    host.frames,
                    host.strip_paints,
                    host.card_paints,
                    host.readings,
                    host.ui.track.source.is_some(),
                    host.ui.track.playing,
                    host.ui.data.len(),
                    host.player.visible(),
                    host.strip.visible(),
                    host.tray.is_some()
                );
            }
            host.tray = None;
            host.media = None;
            host.mouse = None;
            host.strip.destroy();
            host.player.destroy();
            host.fly.destroy();
            DestroyWindow(host.control.raw);
        }
    }
}
