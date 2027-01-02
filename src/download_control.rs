//! A transfer owns a single cancellable worker. Closing the card never owns
//! the lifetime of the operation. Completion events carry a generation number.
mod options;
mod prefill;
mod previews;
mod proxy;
use super::*;
use barlets::{
    download::{
        self, Control, Error, Event, Stage,
        edit::{self, Key},
        folder, history,
    },
    view::DownloadAction as D,
};
pub use options::Message;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

pub(super) const T_TOOL_UPDATE: usize = 30;

pub(super) struct Transfer {
    id: usize,
    prefill: prefill::Prefill,
    previews: previews::Previews,
    active: Option<(Arc<Control>, JoinHandle<()>)>,
    installing: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    tool_check: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    tool_clock: barlets::updates::Scheduler,
    tool_record: download::install::ToolRecord,
    tool_boot: i64,
    tool_armed: Option<i64>,
    scan: bool,
    reload: Option<usize>,
    clearing: bool,
}
impl Transfer {
    pub(super) fn new(isolated: bool) -> Self {
        let tool_record = if isolated {
            Default::default()
        } else {
            storage::tool_updates()
        };
        let tool_clock = barlets::updates::Scheduler::with_interval(
            tool_record.last_check,
            download::install::CHECK_INTERVAL,
        );
        Self {
            id: 0,
            prefill: Default::default(),
            previews: Default::default(),
            active: None,
            installing: None,
            tool_check: None,
            tool_clock,
            tool_record,
            tool_boot: now() + 20,
            tool_armed: None,
            scan: false,
            reload: None,
            clearing: false,
        }
    }
    fn next(&mut self) -> usize {
        self.id = self.id.wrapping_add(1);
        self.id
    }
    pub(super) fn shutdown(&mut self) {
        self.previews.cancel();
        if let Some((stop, _)) = &self.installing {
            stop.store(true, Ordering::Release);
        }
        if let Some((stop, _)) = &self.tool_check {
            stop.store(true, Ordering::Release);
        }
        if let Some((c, thread)) = self.active.take() {
            c.stop();
            // The UI pump has already stopped. Let the worker discard its own
            // staging file before returning to Windows.
            let _ = thread.join();
        }
        if let Some((_, thread)) = self.installing.take() {
            let _ = thread.join();
        }
        if let Some((_, thread)) = self.tool_check.take() {
            let _ = thread.join();
        }
    }
}
fn edit_key(key: u16) -> Option<Key> {
    match key {
        VK_HOME => Some(Key::Home),
        VK_END => Some(Key::End),
        VK_LEFT => Some(Key::Left),
        VK_RIGHT => Some(Key::Right),
        VK_DELETE => Some(Key::Delete),
        VK_BACK => Some(Key::Backspace),
        _ => None,
    }
}
impl Host {
    pub(super) fn download_busy(&self) -> bool {
        self.transfer.active.is_some()
            || self.ui.download_panel.queue.busy()
            || self.ui.download.folder_busy
            || self.ui.download_panel.jobs.busy()
            || self.transfer.clearing
    }
    fn show_download_change(&mut self, before: i32) {
        if self.page == Some(Page::Downloads) && before != self.ui.size(self.page).1 {
            self.place_card(false)
        } else if self.page == Some(Page::Downloads)
            || self.page == Some(Page::Settings) && self.ui.section == Section::Downloads
        {
            self.fly.repaint()
        }
    }
    pub(super) fn transfer_update(&mut self, id: usize, event: Event) {
        if id != self.transfer.id
            || self.transfer.active.is_none() && !matches!(event, Event::Artwork(_))
        {
            return;
        }
        let open = self.page == Some(Page::Downloads);
        let before = self.ui.size(Some(Page::Downloads)).1;
        let done = matches!(event, Event::Finished(_));
        if done {
            self.transfer.active = None;
            self.down = self.down.filter(|(_, a)| !matches!(a, Action::Download(_)));
        }
        let icon = matches!(
            event,
            Event::Progress(_) | Event::Finished(_) | Event::Item { .. }
        );
        self.ui.download.accept(event, open);
        if done && let Some(job) = self.ui.download_panel.queue.active() {
            let job_id = job.id;
            let error = if let Stage::Failed(error) = self.ui.download.stage {
                Some(error)
            } else {
                None
            };
            let remaining = self.ui.download.remaining();
            self.ui
                .download_panel
                .queue
                .finish(job_id, error, remaining);
        }
        if done && self.ui.download_panel.jobs.busy() {
            self.start_next_tool();
        }
        if done {
            self.start_next_download();
        }
        if done && self.in_download_history() {
            self.history_request(0, false);
        }
        if icon {
            self.repaint_widget(Widget::Downloads)
        }
        if open {
            self.show_download_change(before);
        }
    }
    fn start_transfer(&mut self) {
        if self.transfer.prefill.pending() || self.ui.download.folder_busy {
            return;
        }
        let url = match download::validate(self.ui.download_panel.composer.value()) {
            Ok(link) => link,
            Err(err) => {
                self.ui.download_panel.composer_error = Some(err);
                return;
            }
        };
        if self.mode.isolated() {
            self.message(barlets::tr!(app_demo_install));
            return;
        }
        let request = download::queue::Request {
            url,
            folder: self.ui.cfg.download_folder.clone(),
            collection: self.ui.cfg.download_all,
            quality: self.ui.cfg.download_quality,
            remember: self.ui.cfg.download_history,
            proxy: self.ui.cfg.download_proxy.clone(),
            ..Default::default()
        };
        if let Err(error) = Control::for_proxy(&request.proxy) {
            self.ui.download_panel.composer_error = Some(error);
            return;
        }
        match self.ui.download_panel.queue.enqueue(request) {
            Ok(_) => {
                self.ui.download_panel.composer = Default::default();
                self.ui.download_panel.composer_error = None;
                self.ui.download_editing = true;
                self.fly.focus = Some(Action::Download(D::Field));
                self.start_next_download();
            }
            Err(error) => self.ui.download_panel.composer_error = Some(error),
        }
    }
    /// A host transition, never a paint/open hook: queued work continues while
    /// every flyout is closed. Tool publication owns the same serial lane.
    pub(super) fn start_next_download(&mut self) {
        if self.transfer.active.is_some()
            || self.transfer.installing.is_some()
            || self.transfer.scan
            || self.transfer.tool_check.is_some()
        {
            return;
        }
        let before = self.ui.size(Some(Page::Downloads)).1;
        let mut changed = false;
        while let Some(job) = self.ui.download_panel.queue.begin() {
            changed = true;
            let job_id = job.id;
            let id = self.transfer.next();
            let request = job.request;
            let control = match Control::for_proxy(&request.proxy) {
                Ok(control) => Arc::new(control.with_quality(request.quality)),
                Err(error) => {
                    self.ui
                        .download_panel
                        .queue
                        .finish(job_id, Some(error), request.album);
                    continue;
                }
            };
            let relay = self.tx.clone();
            let worker = control.clone();
            let folder_busy = self.ui.download.folder_busy;
            self.ui.download = download::State::default();
            self.ui.download.link.replace(&request.url);
            self.ui.download.begin();
            self.ui.download.folder_busy = folder_busy;
            self.ui.download.saved = request.saved;
            if let Some(album) = request.album.clone() {
                self.ui.download.accept(Event::Album(album), false);
            }
            let result = thread::Builder::new()
                .name("download".into())
                .spawn(move || {
                    let mut journal = request.remember.then(history::Journal::default);
                    download::run(
                        &request.url,
                        request.folder.as_deref(),
                        request.collection,
                        request.album,
                        &worker,
                        |event| {
                            if let Some(j) = journal.as_mut()
                                && matches!(
                                    event,
                                    Event::Item { .. } | Event::Saved(..) | Event::Finished(_)
                                )
                            {
                                j.observe(&event, now());
                            }
                            if matches!(event, Event::Finished(_))
                                && let Some(j) = journal.take()
                                && j.commit().is_err()
                            {
                                relay.post(Update::DownloadService(Message::WriteFailed));
                            }
                            relay.post(Update::Download(id, event))
                        },
                    );
                });
            if let Ok(handle) = result {
                self.transfer.active = Some((control, handle));
                self.repaint_widget(Widget::Downloads);
                self.show_download_change(before);
                return;
            }
            self.ui
                .download
                .accept(Event::Finished(Err(Error::Busy)), false);
            let remaining = self.ui.download.remaining();
            self.ui
                .download_panel
                .queue
                .finish(job_id, Some(Error::Busy), remaining);
        }
        if changed {
            self.repaint_widget(Widget::Downloads);
            self.show_download_change(before);
        }
    }
    fn folder_dialog(&mut self, how: D) {
        if self.ui.download.folder_busy || self.mode.isolated() {
            return;
        }
        let (path, expected) = match how {
            D::Reveal | D::OpenFile
                if self.page == Some(Page::Downloads) && self.ui.download.stage == Stage::Done =>
            {
                let Some(path) = self.ui.download.file.clone() else {
                    return;
                };
                (Some(path), self.ui.download.file_size)
            }
            D::OpenSaved(id) | D::RevealSaved(id) if self.in_download_history() => {
                let Some(item) = self.ui.download_panel.history.find(id) else {
                    return;
                };
                let Some(p) = item.available() else { return };
                (Some(p.to_owned()), item.bytes)
            }
            D::Choose | D::ShowFolder => (self.ui.cfg.download_folder.clone(), 0),
            _ => return,
        };
        let relay = self.tx.clone();
        let hwnd = self.fly.raw as usize;
        self.ui.download.error = None;
        self.ui.download.folder_busy = true;
        let result = thread::Builder::new()
            .name("save-folder".into())
            .spawn(move || {
                let path = path.or_else(folder::default_folder);
                let result = match how {
                    D::Choose => folder::pick(
                        hwnd,
                        path.as_deref().unwrap_or_else(|| std::path::Path::new("")),
                    ),
                    D::OpenSaved(_) | D::OpenFile => path
                        .ok_or(Error::Missing)
                        .and_then(|p| folder::open_download(&p, expected))
                        .map(|_| None),
                    D::RevealSaved(_) | D::Reveal => path
                        .filter(|p| folder::inspect(p, expected) == folder::Presence::Present)
                        .ok_or(Error::Missing)
                        .and_then(|p| folder::reveal(&p))
                        .map(|_| None),
                    _ => path
                        .ok_or(Error::Folder)
                        .and_then(|p| folder::reveal(&p))
                        .map(|_| None),
                };
                relay.post(Update::DownloadFolder(how, result));
            });
        if result.is_err() {
            self.ui.download.folder_busy = false;
            self.ui.download.error = Some(Error::Folder);
        }
    }
    pub(super) fn folder_reply(&mut self, how: D, result: Result<Option<PathBuf>, Error>) {
        let size = self.ui.size(Some(Page::Downloads)).1;
        self.ui.download.folder_busy = false;
        self.pointer_was_down = native::mouse_down();
        match result {
            Ok(Some(path)) => {
                self.ui.cfg.download_folder = Some(path);
                self.ui.download.error = None;
                self.save();
            }
            Ok(None) if how != D::Choose && unsafe { GetForegroundWindow() } != self.fly.raw => {
                self.close();
                return;
            }
            Err(_) if matches!(how, D::OpenSaved(_) | D::RevealSaved(_)) => {
                if self.in_download_history() {
                    self.message(barlets::tr!(dl_open_error));
                    self.history_request(self.ui.download_panel.history.page, false);
                }
            }
            Err(error) => self.ui.download.error = Some(error),
            _ => {}
        }
        self.show_download_change(size)
    }

    fn edited_link(&mut self) {
        self.ui.download_panel.composer_error = None;
        self.ui.status.clear();
        self.ui.download_editing = true;
    }
    fn paste_link(&mut self, replace: bool) {
        if self.mode.isolated() {
            self.message(barlets::tr!(app_no_paste));
            return;
        }
        let Some(link) = native::clipboard::paste(self.fly.raw, edit::LIMIT + 1) else {
            self.ui.download_panel.composer_error = Some(Error::Invalid);
            return;
        };
        if replace {
            self.ui.download_panel.composer.all()
        }
        if link.trim().is_empty() || !self.ui.download_panel.composer.replace(link.trim()) {
            self.ui.download_panel.composer_error = Some(Error::Invalid);
        } else {
            self.edited_link();
        }
    }
    pub(super) fn download_action(&mut self, d: D) {
        if matches!(d, D::Clear | D::Reset | D::Paste | D::Field) {
            self.transfer.prefill.cancel();
        }
        let size = self.ui.size(Some(Page::Downloads)).1;
        if self.page == Some(Page::Downloads)
            && !matches!(d, D::Field | D::Paste | D::Clear | D::Reset | D::Start)
        {
            self.ui.download_editing = false;
        }
        if self.ui.download.folder_busy {
            return;
        }
        if matches!(
            d,
            D::Choose
                | D::ShowFolder
                | D::Reveal
                | D::OpenFile
                | D::RevealSaved(_)
                | D::OpenSaved(_)
        ) {
            if self.page == Some(Page::Downloads)
                || self.page == Some(Page::Settings) && self.ui.section == Section::Downloads
            {
                self.folder_dialog(d);
            }
        } else if let D::Quality(quality) = d {
            if self.page == Some(Page::Downloads)
                && download::Quality::available(self.ui.download_panel.composer.value())
            {
                self.ui.cfg.download_quality = quality;
                self.save();
            }
        } else if self.page == Some(Page::Settings) && self.ui.section == Section::Downloads {
            self.option_action(d);
        } else if self.page == Some(Page::Downloads) || matches!(d, D::PauseJob(_) | D::StopJob(_))
        {
            match d {
                D::PauseJob(id) | D::StopJob(id) if self.ui.download_panel.queue.current(id) => {
                    if let Some((control, _)) = &self.transfer.active {
                        match d {
                            D::PauseJob(_) if self.ui.download.stage == Stage::Receiving => {
                                control.pause(true);
                                self.ui.download.stage = Stage::Paused;
                            }
                            D::PauseJob(_) if self.ui.download.stage == Stage::Paused => {
                                self.ui.download.stage = Stage::Receiving;
                                control.pause(false);
                            }
                            D::StopJob(_)
                                if self.ui.download.stage.active()
                                    && self.ui.download.stage != Stage::Stopping =>
                            {
                                self.ui.download.stage = Stage::Stopping;
                                control.stop();
                            }
                            _ => return,
                        }
                        self.repaint_widget(Widget::Downloads);
                    }
                }
                D::CancelQueued(id) => {
                    self.ui.download_panel.queue.cancel(id);
                }
                D::MoveQueued(id, earlier) => {
                    if self.ui.download_panel.queue.move_job(id, earlier)
                        && let Some(index) = self
                            .ui
                            .download_panel
                            .queue
                            .pending()
                            .iter()
                            .position(|job| job.id == id)
                    {
                        self.ui.download_panel.queue_page = index / self.ui.download_queue_rows();
                    }
                }
                D::QueuePage(page) => {
                    self.ui.download_panel.queue_page = page.min(
                        self.ui
                            .download_panel
                            .queue
                            .pending()
                            .len()
                            .saturating_sub(1)
                            / self.ui.download_queue_rows(),
                    );
                }
                D::RetryJob(id) => {
                    if let Err(error) = self.ui.download_panel.queue.retry(id)
                        && error != Error::Missing
                    {
                        self.ui.download_panel.composer_error = Some(error);
                    }
                    self.start_next_download();
                }
                D::NextFailure(id) => self.ui.download_panel.queue.next_failure(id),
                D::DismissJob(id) => {
                    self.ui.download_panel.queue.dismiss(id);
                }
                D::Field => self.ui.download_editing = true,
                D::Clear | D::Reset => {
                    self.ui.download_panel.composer = Default::default();
                    self.ui.download_panel.composer_error = None;
                    self.ui.download_editing = true;
                    self.fly.focus = Some(Action::Download(D::Field));
                }
                D::Tools => {
                    let _ = self.record_nav(nav::NavTarget::Settings {
                        section: Section::Downloads,
                        detail: Detail::Main,
                    });
                    self.ui.section = Section::Downloads;
                    self.open(Page::Settings);
                    return;
                }
                D::Start => self.start_transfer(),
                D::Paste => self.paste_link(true),
                _ => return,
            }
        }
        if matches!(
            d,
            D::Start | D::CancelQueued(_) | D::MoveQueued(..) | D::RetryJob(_) | D::DismissJob(_)
        ) {
            self.repaint_widget(Widget::Downloads);
        }
        self.show_download_change(size)
    }
    pub(super) fn line_event(&mut self, msg: u32, w: usize, l: isize) -> bool {
        // Windows re-enables the owner just before the picker thread posts
        // its result. Accept text immediately. Start still waits for the
        // selected folder in download_busy().
        let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
        let key = w as u16;
        // Editing or moving the caret takes priority over a delayed paste.
        // Leave Enter gated until the new draft arrives to avoid starting
        // the previous URL. An edit does not queue a download.
        if msg == WM_PASTE
            || msg == WM_LBUTTONDOWN && self.fly.hit(l) == Some(Action::Download(D::Field))
            || msg == WM_CHAR && key >= 32 && !ctrl
            || msg == WM_KEYDOWN
                && (edit_key(key).is_some()
                    || key == VK_TAB
                    || ctrl && matches!(key, VK_A | VK_C | VK_V | VK_X)
                    || shift && key == VK_INSERT)
        {
            self.transfer.prefill.cancel();
        }
        let paste = msg == WM_PASTE
            || msg == WM_KEYDOWN && (ctrl && key == u16::from(b'V') || shift && key == VK_INSERT);
        let before = self.ui.size(Some(Page::Downloads)).1;
        if paste {
            self.paste_link(!self.ui.download_editing);
        } else if msg == WM_LBUTTONDOWN && self.fly.hit(l) == Some(Action::Download(D::Field)) {
            self.ui.download_editing = true;
            self.down = None;
            self.fly.focus = Some(Action::Download(D::Field));
            self.fly.point_link(&mut self.ui, l, shift)
        } else if !self.ui.download_editing {
            return false;
        } else if msg == WM_CHAR {
            if key < 32 || key == 127 || ctrl {
                return true;
            }
            if self.ui.download_panel.composer.character(key) {
                self.edited_link();
            } else if !(0xd800..=0xdbff).contains(&key) {
                self.ui.download_panel.composer_error = Some(Error::Invalid)
            }
        } else if msg == WM_KEYDOWN {
            let line = &mut self.ui.download_panel.composer;
            let unit = edit_key(key);
            if let Some(k) = unit {
                line.key(k, shift, ctrl);
                if matches!(k, Key::Delete | Key::Backspace) {
                    self.edited_link()
                }
            } else if key == VK_RETURN {
                if l & (1 << 30) == 0 && !line.value().is_empty() {
                    self.start_transfer()
                }
            } else if ctrl && key == u16::from(b'A') {
                line.all()
            } else if ctrl && (key == u16::from(b'C') || key == u16::from(b'X')) {
                if !self.mode.isolated()
                    && !line.selected().is_empty()
                    && native::clipboard::copy(self.fly.raw, line.selected())
                    && key == u16::from(b'X')
                {
                    line.replace("");
                    self.edited_link();
                }
            } else if key == VK_TAB {
                self.ui.download_editing = false;
                self.fly.focus = Some(Action::Download(D::Field));
                return false;
            } else {
                return key == VK_SPACE;
            }
        } else {
            return false;
        }
        self.show_download_change(before);
        true
    }
}
