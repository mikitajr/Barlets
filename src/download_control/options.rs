//! Discovery, installs and history inspection are on demand. No tool runs for a status check.
use super::*;
use download::{
    external::{self, Tool},
    history::Listing,
    install,
    proxy::Proxy,
};

pub enum Message {
    Tools([bool; 2]),
    Progress(Tool, u8),
    Installed(Tool, Result<(), Error>, [bool; 2]),
    History(Listing, bool),
    WriteFailed,
}

fn present() -> [bool; 2] {
    [Tool::Video, Tool::Gallery].map(|t| external::installed(t).is_some())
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
        let p = &mut self.ui.download_panel;
        p.proxy = None;
        p.confirming = false;
        self.transfer.reload = None;
    }
    pub(crate) fn discover_tools(&mut self) {
        if !self.in_download_options() || self.transfer.scan || self.transfer.installing.is_some() {
            return;
        }
        if self.mode.isolated() {
            self.ui.download_panel.tools = Some([true, false]);
            return;
        }
        let tx = self.tx.clone();
        let launch = thread::Builder::new()
            .name("download-tools".into())
            .spawn(move || {
                tx.post(Update::DownloadService(Message::Tools(present())));
            });
        self.transfer.scan = launch.is_ok();
        if !self.transfer.scan {
            self.message(Error::Busy.message())
        }
    }
    fn install_tool(&mut self, tool: Tool) {
        if self.transfer.installing.is_some()
            || self.transfer.scan
            || self
                .ui
                .download_panel
                .tools
                .map(|items| items[usize::from(tool == Tool::Gallery)])
                != Some(false)
        {
            return;
        }
        if self.mode.isolated() {
            self.message(barlets::tr!(app_demo_install));
            return;
        }
        let endpoint = &self.ui.cfg.download_proxy;
        let proxy = if endpoint.is_empty() {
            None
        } else {
            let Ok(proxy) = Proxy::parse(endpoint) else {
                self.message(barlets::tr!(dl_proxy_error));
                return;
            };
            Some(proxy)
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let tx = self.tx.clone();
        self.ui.download_panel.tool_error = None;
        let work = thread::Builder::new()
            .name("download-install".into())
            .spawn(move || {
                let result = install::install(tool, proxy.as_ref(), &stop, |percent| {
                    tx.post(Update::DownloadService(Message::Progress(tool, percent)));
                });
                tx.post(Update::DownloadService(Message::Installed(
                    tool,
                    result,
                    present(),
                )));
            });
        match work {
            Ok(worker) => {
                self.transfer.installing = Some((cancel, worker));
                self.ui.download_panel.installing = Some((tool, 0));
            }
            Err(_) => self.ui.download_panel.tool_error = Some((tool, Error::Busy)),
        }
    }
    pub(crate) fn history_request(&mut self, page: usize, clear: bool) {
        if !self.in_download_history() {
            return;
        }
        if self.mode.isolated() {
            self.ui.download_panel.history = if clear {
                Listing::default()
            } else {
                Listing::sample(now())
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
        let panel = &mut self.ui.download_panel;
        match event {
            Message::Tools(tools) => {
                self.ui.refreshes.finish(Action::Download(D::Tools), true);
                self.transfer.scan = false;
                panel.tools = Some(tools);
                panel.tool_error = panel
                    .tool_error
                    .filter(|(tool, _)| !tools[usize::from(*tool == Tool::Gallery)]);
            }
            Message::Progress(tool, pct) => {
                if let Some((current, value)) = panel.installing.as_mut()
                    && *current == tool
                {
                    *value = pct;
                }
            }
            Message::Installed(tool, result, tools) => {
                self.transfer.installing = None;
                panel.installing = None;
                panel.tools = Some(tools);
                if let Err(e) = result
                    && e != Error::Cancelled
                    && !tools[usize::from(tool == Tool::Gallery)]
                {
                    panel.tool_error = Some((tool, e));
                }
            }
            Message::History(list, failed) => {
                self.ui
                    .refreshes
                    .finish(Action::Download(D::RefreshHistory), !failed);
                self.transfer.clearing = false;
                panel.loading = false;
                if self.in_download_history() {
                    self.ui.download_panel.history = list;
                    if failed {
                        self.message(barlets::tr!(dl_history_error))
                    }
                    if let Some(page) = self.transfer.reload.take() {
                        self.history_request(page, false);
                    }
                }
            }
            Message::WriteFailed => {
                if self.in_download_options() || self.page == Some(Page::Downloads) {
                    self.message(barlets::tr!(dl_history_error));
                }
            }
        }
        if self.in_download_options() {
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
            D::Tools if self.transfer.installing.is_none() => {
                let a = Action::Download(action);
                self.ui.refreshes.start(a);
                self.discover_tools();
                if !self.transfer.scan {
                    self.ui.refreshes.finish(a, self.mode.isolated());
                }
                self.fly.repaint();
            }
            D::Install(tool) => self.install_tool(tool),
            D::StopInstall(tool) => {
                if let Some((t, _)) = self.ui.download_panel.installing
                    && t == tool
                    && let Some((stop, _)) = &self.transfer.installing
                {
                    stop.store(true, Ordering::Release);
                }
            }
            _ => {}
        }
    }
}
