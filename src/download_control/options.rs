//! Discovery, daily/manual upstream update checks, verified installs and
//! history inspection. No automatic binary downloads or toast notifications.
use super::*;
use barlets::updates::Trigger;
use download::{
    external::{self, Tool},
    history::Listing,
    install::{self, ToolOffer, ToolRecord},
    proxy::Proxy,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

pub struct ToolScan {
    pub present: [bool; 2],
    pub offers: [Option<ToolOffer>; 2],
    pub record: ToolRecord,
    pub remote: bool,
    pub manual: bool,
    pub ok: bool,
}

pub enum Message {
    Tools(Box<ToolScan>),
    Progress(Tool, u8),
    Installed {
        tool: Tool,
        result: Result<(String, String), Error>,
        present: bool,
    },
    History(Listing, bool),
    Frame(u64, Result<Option<Vec<u8>>, folder::Presence>),
    FramesDone,
    WriteFailed,
}

impl Host {
    fn in_download_options(&self) -> bool {
        self.page == Some(Page::Settings) && self.ui.section == Section::Downloads
    }
    pub(crate) fn in_download_history(&self) -> bool {
        self.in_download_options() && self.ui.detail == Detail::History
    }
    pub(crate) fn leave_download_options(&mut self) {
        self.transfer.prefill.cancel();
        self.transfer.previews.cancel();
        let p = &mut self.ui.download_panel;
        p.history = Listing::default();
        p.proxy = None;
        p.confirming = false;
        self.transfer.reload = None;
    }

    /// Arm the next 24-hour check boundary using the same bounded 30-minute
    /// Win32 timer step as Barlets's own release updater.
    pub(crate) fn tool_update_timer(&mut self, reset: bool) {
        if self.mode.isolated() {
            return;
        }
        let t = now();
        if reset {
            self.transfer.tool_boot = t;
        }
        let next = self
            .transfer
            .tool_clock
            .deadline(
                !self.ui.download_panel.jobs.busy() && !self.transfer.scan,
                t,
            )
            .map(|due| due.max(self.transfer.tool_boot));
        if !reset && next == self.transfer.tool_armed {
            return;
        }
        self.transfer.tool_armed = None;
        unsafe {
            KillTimer(self.control.raw, T_TOOL_UPDATE);
            if let Some(at) = next {
                let delay = at.saturating_sub(t).clamp(0, 1800) as u32 * 1000;
                if SetTimer(self.control.raw, T_TOOL_UPDATE, delay.max(100), None) != 0 {
                    self.transfer.tool_armed = Some(at);
                }
            }
        }
    }

    pub(crate) fn tool_update_tick(&mut self) {
        self.transfer.tool_armed = None;
        let t = now();
        if !self.mode.isolated()
            && !self.ui.download_panel.jobs.busy()
            && !self.transfer.scan
            && self.transfer.tool_check.is_none()
            && self.transfer.tool_clock.deadline(true, t) == Some(t)
        {
            self.check_tool_updates(Trigger::Automatic);
        }
        self.tool_update_timer(false);
    }

    pub(crate) fn discover_tools(&mut self) {
        if !self.in_download_options()
            || self.transfer.scan
            || self.transfer.tool_check.is_some()
            || self.ui.download_panel.jobs.busy()
        {
            return;
        }
        if self.mode.isolated() {
            if self.mode.settings_only() {
                barlets::view::sample::download_offers(&mut self.ui);
            } else {
                self.ui.download_panel.tools = Some([true, false]);
            }
            return;
        }
        let mut record = self.transfer.tool_record.clone();
        let tx = self.tx.clone();
        let launch = thread::Builder::new()
            .name("download-tools".into())
            .spawn(move || {
                let cancel = AtomicBool::new(false);
                let (present, offers) = install::inspect_local(&mut record, &cancel);
                tx.post(Update::DownloadService(Message::Tools(Box::new(
                    ToolScan {
                        present,
                        offers,
                        record,
                        remote: false,
                        manual: false,
                        ok: true,
                    },
                ))));
            });
        self.transfer.scan = launch.is_ok();
        if !self.transfer.scan {
            self.message(Error::Busy.message());
            return;
        }
        // A late local scan must not overwrite newly fetched versions.
        // Resume the daily timer after the local worker replies.
        self.ui.download_panel.checking_tools = true;
        self.tool_update_timer(false);
    }

    fn check_tool_updates(&mut self, trigger: Trigger) {
        if self.mode.isolated()
            || self.ui.download_panel.jobs.busy()
            || self.transfer.scan
            || self.transfer.tool_check.is_some()
        {
            if trigger == Trigger::Manual {
                self.ui.refreshes.finish(Action::Download(D::Tools), false);
            }
            return;
        }
        let t = now();
        if !self.transfer.tool_clock.begin(trigger, true, t) {
            if trigger == Trigger::Manual {
                self.ui.refreshes.cancel(Action::Download(D::Tools));
                self.message(barlets::tr!(app_cooldown));
            }
            return;
        }
        let endpoint = &self.ui.cfg.download_proxy;
        let proxy = if endpoint.is_empty() {
            None
        } else {
            let Ok(proxy) = Proxy::parse(endpoint) else {
                self.transfer.tool_clock.finish();
                if trigger == Trigger::Manual {
                    self.ui.refreshes.finish(Action::Download(D::Tools), false);
                    self.message(barlets::tr!(dl_proxy_error));
                }
                self.tool_update_timer(false);
                return;
            };
            Some(proxy)
        };
        let manual = trigger == Trigger::Manual;
        if manual {
            self.ui.refreshes.start(Action::Download(D::Tools));
        }
        self.transfer.tool_record.last_check = self.transfer.tool_clock.last();
        let _ = storage::save("tools", &self.transfer.tool_record);
        let mut record = self.transfer.tool_record.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let tx = self.tx.clone();
        let work = thread::Builder::new()
            .name("download-tool-check".into())
            .spawn(move || {
                let (present, offers, ok) = install::check_all(&mut record, proxy.as_ref(), &stop);
                tx.post(Update::DownloadService(Message::Tools(Box::new(
                    ToolScan {
                        present,
                        offers,
                        record,
                        remote: true,
                        manual,
                        ok,
                    },
                ))));
            });
        match work {
            Ok(worker) => {
                self.transfer.tool_check = Some((cancel, worker));
                self.ui.download_panel.checking_tools = true;
            }
            Err(_) => {
                self.transfer.tool_clock.finish();
                if manual {
                    self.ui.refreshes.finish(Action::Download(D::Tools), false);
                    self.message(Error::Busy.message());
                }
            }
        }
        self.tool_update_timer(false);
        if self.in_download_options() {
            self.fly.repaint();
        }
    }

    fn request_tools(&mut self, action: D) {
        if self.mode.isolated() {
            self.message(barlets::tr!(app_demo_install));
            return;
        }
        self.ui.download_panel.enqueue_tools(action);
        self.start_next_tool();
    }

    /// The window can be closed while either the preceding job or an ordinary
    /// media download finishes. All transitions happen on the host thread.
    pub(super) fn start_next_tool(&mut self) {
        if self.transfer.active.is_some()
            || self.transfer.scan
            || self.transfer.tool_check.is_some()
            || self.transfer.installing.is_some()
        {
            self.tool_update_timer(false);
            return;
        }
        while let Some((tool, replace)) = self.ui.download_panel.begin_tool() {
            match self.spawn_install(tool, replace) {
                Ok(()) => break,
                Err(error) => {
                    self.ui.download_panel.jobs.finish(tool, Some(error));
                }
            }
        }
        if self.transfer.installing.is_none() {
            self.start_next_download();
        }
        self.tool_update_timer(false);
    }

    fn spawn_install(&mut self, tool: Tool, replace: bool) -> Result<(), Error> {
        let idx = tool.index();
        let endpoint = &self.ui.cfg.download_proxy;
        let proxy = if endpoint.is_empty() {
            None
        } else {
            Some(Proxy::parse(endpoint).map_err(|_| Error::Proxy)?)
        };
        let spec = if replace {
            self.ui.download_panel.offers[idx]
                .as_ref()
                .map(|offer| offer.latest.clone())
        } else {
            self.transfer.tool_record.tools[idx].latest.clone()
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let tx = self.tx.clone();
        let worker = thread::Builder::new()
            .name("download-install".into())
            .spawn(move || {
                let result = install::apply_spec(
                    tool,
                    spec.as_ref(),
                    replace,
                    proxy.as_ref(),
                    &stop,
                    |percent| {
                        tx.post(Update::DownloadService(Message::Progress(tool, percent)));
                    },
                );
                let present = result.is_ok() || external::installed(tool).is_some();
                tx.post(Update::DownloadService(Message::Installed {
                    tool,
                    result,
                    present,
                }));
            })
            .map_err(|_| Error::Busy)?;
        self.transfer.installing = Some((cancel, worker));
        Ok(())
    }

    pub(crate) fn history_request(&mut self, page: usize, clear: bool) {
        if !self.in_download_history() {
            return;
        }
        if self.mode.isolated() {
            self.ui.download_panel.history = if clear {
                Listing::default()
            } else {
                barlets::view::sample::download_history(now())
            };
            self.fly.repaint();
            return;
        }
        if self.ui.download_panel.loading {
            if !clear {
                self.transfer.reload = Some(page);
            }
            return;
        }
        if !clear && self.ui.download_panel.confirming {
            return;
        }
        self.transfer.previews.cancel();
        let tx = self.tx.clone();
        let work = thread::Builder::new()
            .name("download-history".into())
            .spawn(move || {
                let failed = clear && Listing::clear().is_err();
                tx.post(Update::DownloadService(Message::History(
                    Listing::load(page),
                    failed,
                )));
            });
        if work.is_ok() {
            self.ui.download_panel.loading = true;
            self.transfer.clearing = clear;
            self.fly.repaint();
        } else {
            self.message(Error::Busy.message());
        }
    }
    pub(crate) fn page_downloads(&mut self, delta: isize) {
        let list = &self.ui.download_panel.history;
        let page = list.page.saturating_add_signed(delta).min(list.pages() - 1);
        if page != list.page && !self.ui.download_panel.loading {
            self.history_request(page, false);
        }
    }
    pub(crate) fn service_update(&mut self, event: Message) {
        let for_tools = matches!(
            &event,
            Message::Tools(_) | Message::Installed { .. } | Message::Progress(..)
        );
        match event {
            Message::Tools(scan) => {
                let ToolScan {
                    present,
                    offers,
                    record,
                    remote,
                    manual,
                    ok,
                } = *scan;
                if remote {
                    self.transfer.tool_check = None;
                    self.transfer.tool_clock.finish();
                    self.ui.download_panel.checking_tools = false;
                    if manual {
                        self.ui.refreshes.finish(Action::Download(D::Tools), ok);
                    }
                } else {
                    self.transfer.scan = false;
                    self.ui.download_panel.checking_tools = false;
                }
                // Discovery, upstream checks and publication are serialized. An
                // unchanged local scan must not rewrite the cache on each visit.
                if self.transfer.tool_record != record {
                    if !self.mode.isolated() {
                        let _ = storage::save("tools", &record);
                    }
                    self.transfer.tool_record = record;
                }
                let panel = &mut self.ui.download_panel;
                panel.tools = Some(present);
                panel.versions = self
                    .transfer
                    .tool_record
                    .tools
                    .each_ref()
                    .map(|t| t.local_version.clone());
                panel.offers = offers;
                for tool in Tool::ALL {
                    let i = tool.index();
                    if present[i] && panel.offers[i].is_none() {
                        panel.jobs.clear_error(tool);
                    }
                }
                self.start_next_tool();
            }
            Message::Progress(tool, pct) => {
                self.ui.download_panel.jobs.progress(tool, pct);
            }
            Message::Installed {
                tool,
                result,
                present,
            } => {
                let panel = &mut self.ui.download_panel;
                if !panel.jobs.finish(tool, result.as_ref().err().copied()) {
                    return;
                }
                let idx = tool.index();
                self.transfer.installing = None;
                if let Some(tools) = &mut panel.tools {
                    tools[idx] = present;
                }
                if let Ok((version, sha256)) = result {
                    panel.versions[idx] = Some(version.clone());
                    let cache = &mut self.transfer.tool_record.tools[idx];
                    cache.local_version = Some(version);
                    cache.local_sha256 = Some(sha256);
                    let _ = storage::save("tools", &self.transfer.tool_record);
                    panel.offers[idx] = None;
                } else if !present {
                    panel.versions[idx] = None;
                }
                self.start_next_tool();
            }
            Message::History(list, failed) => {
                self.ui
                    .refreshes
                    .finish(Action::Download(D::RefreshHistory), !failed);
                self.transfer.clearing = false;
                self.ui.download_panel.loading = false;
                if self.in_download_history() {
                    if failed {
                        self.message(barlets::tr!(dl_history_error))
                    }
                    if let Some(page) = self.transfer.reload.take() {
                        self.history_request(page, false);
                    } else {
                        self.transfer.previews.start(&list, &self.tx);
                        self.ui.download_panel.history = list;
                    }
                }
            }
            Message::Frame(id, frame) => {
                if !self.in_download_history()
                    || !self
                        .transfer
                        .previews
                        .apply(&mut self.ui.download_panel.history, id, frame)
                {
                    return;
                }
            }
            Message::FramesDone => {
                if self.transfer.previews.finished()
                    && self.in_download_history()
                    && !self.ui.download_panel.loading
                {
                    self.transfer
                        .previews
                        .start(&self.ui.download_panel.history, &self.tx);
                }
                return;
            }
            Message::WriteFailed => {
                if self.in_download_options() || self.page == Some(Page::Downloads) {
                    self.message(barlets::tr!(dl_history_error));
                }
            }
        }
        if self.in_download_options() && (!for_tools || !self.in_download_history()) {
            self.fly.repaint();
        }
    }
    pub(super) fn option_action(&mut self, action: D) {
        self.ui.status.clear();
        if self.in_download_history() {
            let panel = &mut self.ui.download_panel;
            match action {
                D::RefreshHistory if !panel.confirming && !panel.loading => {
                    let page = panel.history.page;
                    let a = Action::Download(action);
                    self.ui.refreshes.start(a);
                    self.history_request(page, false);
                    if !self.ui.download_panel.loading {
                        self.ui.refreshes.finish(a, self.mode.isolated());
                    }
                    self.fly.repaint();
                }
                D::HistoryPage(n) if !panel.confirming => self.history_request(n, false),
                D::ClearHistory if !panel.loading && panel.history.count > 0 => {
                    panel.confirming = true;
                    self.fly.focus = Some(Action::Download(D::ConfirmClear(false)));
                }
                D::ConfirmClear(clear) if panel.confirming => {
                    panel.confirming = false;
                    self.fly.focus = Some(Action::Download(D::KeepHistory));
                    let page = if clear { 0 } else { panel.history.page };
                    self.history_request(page, clear);
                }
                _ => {}
            }
            return;
        }
        match action {
            D::EditProxy | D::ApplyProxy | D::PasteProxy | D::ClearProxy => {
                self.proxy_action(action)
            }
            D::Tools if !self.ui.download_panel.jobs.busy() => {
                if self.mode.isolated() {
                    let a = Action::Download(action);
                    self.ui.refreshes.start(a);
                    self.ui.download_panel.tools = Some([true, false]);
                    self.ui.refreshes.finish(a, true);
                    self.fly.repaint();
                } else {
                    self.check_tool_updates(Trigger::Manual);
                }
            }
            D::Install(_) | D::Update(_) | D::UpdateAll => self.request_tools(action),
            D::StopInstall(tool) => {
                if self.ui.download_panel.jobs.cancel(tool)
                    && let Some((stop, _)) = &self.transfer.installing
                {
                    stop.store(true, Ordering::Release);
                }
                self.start_next_tool();
            }
            _ => {}
        }
    }
}
