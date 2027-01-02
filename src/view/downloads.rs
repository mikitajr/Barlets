//! An independent composer, memory-only queue and compact live transfer view.
mod queue_card;
use super::*;
use crate::{
    download::{self, Progress, Stage},
    i18n::number,
};
use DownloadAction as D;
use download::external::Tool;

#[derive(Default)]
pub struct DownloadPanel {
    pub composer: download::edit::Line,
    pub composer_error: Option<download::Error>,
    pub queue: download::queue::Queue,
    pub queue_page: usize,
    pub tools: Option<[bool; 2]>,
    pub versions: [Option<String>; 2],
    pub offers: [Option<download::install::ToolOffer>; 2],
    pub checking_tools: bool,
    pub jobs: download::install::InstallQueue,
    pub proxy: Option<download::edit::Line>,
    pub history: download::history::Listing,
    pub loading: bool,
    pub confirming: bool,
}

impl DownloadPanel {
    /// Only explicitly offered updates go into the one-click batch. Installing
    /// a missing executable always requires its own button.
    pub fn tool_action(&self, tool: Tool) -> Option<DownloadAction> {
        let i = tool.index();
        if self.jobs.state(tool).is_some() {
            return None;
        }
        match self.tools?[i] {
            true if self.offers[i].is_some() => Some(D::Update(tool)),
            false => Some(D::Install(tool)),
            _ => None,
        }
    }

    pub fn can_update_both(&self) -> bool {
        Tool::ALL
            .into_iter()
            .all(|tool| self.tool_action(tool) == Some(D::Update(tool)))
    }

    pub fn enqueue_tools(&mut self, action: D) {
        if action == D::UpdateAll && !self.can_update_both() {
            return;
        }
        for tool in Tool::ALL {
            if let Some(op) = self.tool_action(tool)
                && (op == action || action == D::UpdateAll)
            {
                self.jobs.enqueue(tool, op == D::Update(tool));
            }
        }
    }

    /// A scan may have changed a queued offer. Never silently turn an
    /// update into an install (or overwrite a tool that just appeared).
    pub fn begin_tool(&mut self) -> Option<(Tool, bool)> {
        while let Some((tool, replace)) = self.jobs.begin() {
            let i = tool.index();
            if self.tools.is_some_and(|t| t[i] == replace) && (!replace || self.offers[i].is_some())
            {
                return Some((tool, replace));
            }
            self.jobs.finish(tool, None);
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadAction {
    Field,
    Paste,
    Clear,
    Start,
    Quality(download::Quality),
    PauseJob(u64),
    StopJob(u64),
    CancelQueued(u64),
    MoveQueued(u64, bool),
    QueuePage(usize),
    RetryJob(u64),
    DismissJob(u64),
    NextFailure(u64),
    Pause,
    Stop,
    Reset,
    Choose,
    DefaultFolder,
    Reveal,
    ShowFolder,
    Collection(bool),
    OpenFile,
    EditProxy,
    ApplyProxy,
    PasteProxy,
    ClearProxy,
    Tools,
    Install(Tool),
    Update(Tool),
    UpdateAll,
    StopInstall(Tool),
    KeepHistory,
    HistoryPage(usize),
    RefreshHistory,
    ClearHistory,
    ConfirmClear(bool),
    OpenSaved(u64),
    RevealSaved(u64),
}
fn a(d: D) -> Action {
    Action::Download(d)
}
const FIELD: R = R(18, 64, 320, 46);
const TEXT: R = R(32, 64, 204, 46);

pub(super) fn bytes(value: u64) -> String {
    let mut size = value as f64;
    let mut prefix = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if size < 1000. {
            break;
        }
        size /= 1000.;
        prefix = next;
    }
    format!(
        "{} {prefix}",
        number(size, usize::from(size < 100. && value >= 1000))
    )
}
pub(super) fn eta(progress: Progress) -> Option<String> {
    let total = progress.total?;
    if progress.rate == 0 || progress.bytes >= total {
        return None;
    }
    let seconds = (total - progress.bytes).div_ceil(progress.rate);
    let time = if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds / 60) % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    Some(crate::tr!(dl_left, time = time))
}
pub(super) fn transfer_status(d: &download::State) -> String {
    let progress = d.progress;
    let status = match d.stage {
        Stage::Resolving => crate::tr!(dl_wait),
        Stage::Stopping => crate::tr!(dl_stopping),
        Stage::Done => crate::tr!(dl_saved),
        Stage::Paused => crate::tr!(dl_paused),
        _ if d.joining => crate::tr!(dl_joining),
        _ => crate::tr!(dl_active),
    };
    if progress.count > 1 {
        format!("{status}   {} / {}", progress.index, progress.count)
    } else {
        status.into()
    }
}
fn progress_color(light: bool) -> Color {
    if light { 0x007b64 } else { 0x63dfbd }
}
pub(super) fn fitted(s: &Surface, text: &str, width: i32, base: i32) -> i32 {
    (11..=base)
        .rev()
        .find(|&pt| s.text_width(text, pt, 600) <= width - 14)
        .unwrap_or(11)
}
fn button(p: &mut Paint, r: R, d: D, text: &str, primary: bool, enabled: bool) {
    let t = p.t;
    let base = if primary && enabled {
        t.accent
    } else {
        t.surface
    };
    if enabled {
        p.button(r, a(d), base, r.3 / 2)
    } else {
        p.s.fill(r, r.3 / 2, base)
    }
    let color = if !enabled {
        t.dim
    } else if primary {
        t.contrast
    } else {
        t.ink
    };
    p.s.center(r, text, fitted(p.s, text, r.2, 14), 600, color);
}
impl Ui {
    pub fn download_folder_name(&self) -> String {
        if self.cfg.private_view() {
            return crate::tr!(queue_private).into();
        }
        self.cfg
            .download_folder
            .as_deref()
            .map(download::basename)
            .unwrap_or_else(|| crate::tr!(dl_title).into())
    }
    pub fn download_click(&mut self, s: &Surface, x: i32, extend: bool) {
        let line = &mut self.download_panel.composer;
        let width = |v: &str| s.text_width(v, 13, 500);
        let view = line.viewport(TEXT.2 - 3, width);
        line.point(line.closest(x - TEXT.0, view, width), extend);
    }
    // The download target never changes width when a transfer starts.
    pub(super) fn download_meter(
        p: &mut Paint,
        area: R,
        icons: crate::storage::TaskbarIcons,
        fraction: f32,
        paused: bool,
    ) {
        use crate::storage::Gauge;
        let view = icons.widgets.download_progress;
        let R(x, y, width, _) = area;
        let cx = x + width / 2;
        let cy = y + if view.gauge == Gauge::Line { 18 } else { 20 };
        let side = (width - 8).max(24);
        let color = if paused { p.t.dim } else { p.t.accent };
        let track = blend(p.t.dim, p.t.bg, 0.44);
        let fraction = fraction.clamp(0., 1.);
        match view.gauge {
            Gauge::Ring => p.s.ring(
                R(cx - side / 2, cy - side / 2, side, side),
                2,
                fraction,
                track,
                color,
            ),
            Gauge::Line => {
                let w = width - 10;
                p.s.fill(R(x + 5, y + 31, w, 3), 2, track);
                if fraction > 0. {
                    p.s.fill(
                        R(
                            x + 5,
                            y + 31,
                            ((w as f32 * fraction).round() as i32).max(2),
                            3,
                        ),
                        2,
                        color,
                    );
                }
            }
            Gauge::Off => {}
        }
        if paused {
            for dx in [-4, 1] {
                p.s.fill(R(cx + dx, cy - 5, 3, 10), 1, color);
            }
        } else if view.percent {
            let percent = if fraction >= 1. {
                100
            } else {
                (fraction * 100.).floor() as u8
            };
            let ring = view.gauge == Gauge::Ring;
            let number = if ring {
                percent.to_string()
            } else {
                format!("{percent}%")
            };
            let room = if ring { side - 6 } else { width - 1 };
            let font =
                indicators::caption_size(p.s, &number, room, if ring { 11 } else { 13 }, 650);
            p.s.center(
                R(cx - room / 2, cy - 10, room, 20),
                &number,
                font,
                650,
                color,
            );
        } else {
            let side = if view.gauge == Gauge::Ring {
                14
            } else if width <= 28 {
                16
            } else {
                20
            };
            p.s.mark(
                R(cx - side / 2, cy - side / 2, side, side),
                icons.downloads.mark(),
                color,
            );
        }
    }

    pub(super) fn download_strip(&self, p: &mut Paint) {
        let d = &self.download;
        let t = p.t;
        let width = self.icon_strip_width(Widget::Downloads);
        let icon = |side| {
            Self::icon_rect(
                R(0, 0, width, 40),
                self.cfg.widget_size(Widget::Downloads),
                side,
            )
        };
        let cx = width / 2;
        p.target(R(0, 0, width, 40), Action::Open(Page::Downloads));
        p.hits.3.push((R(0, 0, width, 40), Glance::Download));
        if d.stage.active() {
            if let Some(fraction) = d.progress.fraction {
                Self::download_meter(
                    p,
                    R(0, 0, width, 40),
                    self.cfg.icons,
                    fraction,
                    d.stage == Stage::Paused,
                );
                return;
            }
            let color = if d.stage == Stage::Paused {
                t.dim
            } else {
                t.accent
            };
            let side = (width - 8).max(24);
            p.s.ring(
                R(cx - side / 2, 20 - side / 2, side, side),
                2,
                0.,
                blend(t.dim, t.bg, 0.44),
                color,
            );
            if d.stage == Stage::Paused {
                for x in [cx - 4, cx + 1] {
                    p.s.fill(R(x, 15, 3, 10), 1, color)
                }
            } else if d.stage == Stage::Receiving && d.progress.bytes > 0 {
                // A fixed-length arc moves only with received blocks. Its length
                // carries no completion estimate for an unknown total size.
                // A prime number of positions avoids a full turn per common
                // power-of-two transfer buffer, including 1 MiB and 4 MiB.
                let angle =
                    ((d.progress.bytes / BLOCK_SIZE) % 31) as f32 * std::f32::consts::TAU / 31.;
                let radius = (side - 2) as f32 / 2.;
                let points: [(f32, f32); 13] = std::array::from_fn(|i| {
                    let a = angle + i as f32 * std::f32::consts::FRAC_PI_2 / 12.;
                    (cx as f32 + a.sin() * radius, 20. - a.cos() * radius)
                });
                p.s.line(&points, 2., color);
                p.s.mark(
                    R(cx - 7, 13, 14, 14),
                    self.cfg.icons.downloads.mark(),
                    color,
                );
            } else {
                p.s.mark(R(cx - 7, 13, 14, 14), Mark::Clock, color);
            }
        } else if !self.download_panel.queue.pending().is_empty() {
            p.s.mark(icon(20), Mark::Clock, t.ink);
            p.s.fill(R(width - 10, 7, 5, 5), 3, t.accent);
        } else if d.unread && d.stage == Stage::Done {
            p.s.mark(icon(22), Mark::Done, progress_color(self.light_bar));
        } else {
            p.s.mark(icon(20), self.cfg.icons.downloads.mark(), t.ink);
            if d.unread && matches!(d.stage,Stage::Failed(e) if e!=download::Error::Cancelled) {
                p.s.fill(R(width - 10, 8, 6, 6), 3, t.warning);
            }
        }
    }
    fn link_field(&self, p: &mut Paint) {
        let t = p.t;
        let line = &self.download_panel.composer;
        let text = line.value();
        let measure = |s: &str| p.s.text_width(s, 13, 500);
        let visible = line.viewport(TEXT.2 - 3, measure);
        let range = line.range();
        let offset = |i: usize| measure(&text[visible.start..i.clamp(visible.start, visible.end)]);
        let (start, end, caret) = (offset(range.start), offset(range.end), offset(line.caret()));
        let focused = self.download_editing || p.hover == Some(a(D::Field));
        p.s.fill(
            FIELD,
            15,
            if focused {
                blend(t.ink, t.bg, 0.31)
            } else {
                t.edge
            },
        );
        p.s.fill(FIELD.inset(1), 14, t.surface);
        p.target(R(FIELD.0, FIELD.1, 224, FIELD.3), a(D::Field));
        if text.is_empty() {
            p.s.left(
                R(TEXT.0 + 3, TEXT.1, TEXT.2 - 4, TEXT.3),
                crate::tr!(dl_url),
                13,
                500,
                t.dim,
            )
        } else if self.cfg.private_view() {
            p.s.left(TEXT, crate::tr!(queue_private), 13, 500, t.muted);
        } else {
            if start < end && focused {
                p.s.fill(
                    R(TEXT.0 + start, TEXT.1 + 11, end - start, 24),
                    4,
                    blend(t.surface, t.ink, 0.20),
                )
            }
            p.s.left(TEXT, &text[visible], 13, 500, t.ink);
        }
        if focused && start == end && !self.cfg.private_view() {
            p.s.fill(R(TEXT.0 + caret, TEXT.1 + 14, 1, 18), 0, t.ink);
        }
        let paste = if text.is_empty() {
            R(245, 71, 86, 32)
        } else {
            R(292, 71, 39, 32)
        };
        if !text.is_empty() {
            p.head_icon(R(248, 71, 32, 32), a(D::Clear), Mark::Close, 15);
            p.head_icon(paste, a(D::Paste), Mark::Copy, 17);
        } else {
            p.button(paste, a(D::Paste), t.raised, 16);
            p.s.center(
                paste,
                crate::tr!(cfg_paste),
                fitted(p.s, crate::tr!(cfg_paste), 86, 13),
                600,
                t.ink,
            );
        }
    }
}
const BLOCK_SIZE: u64 = 64 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_download_activity_changes_only_when_receiving_bytes() {
        let mut ui = Ui::demo(1798538400);
        ui.download.progress.fraction = None;
        let render = |ui: &Ui, now| {
            let mut s = Surface::new(36, 40, 144).unwrap();
            ui.draw(&mut s, Some(Page::Strip(Widget::Downloads)), now, None);
            s.pixels().to_vec()
        };
        for light in [false, true] {
            ui.light_bar = light;
            for size in [Density::Full, Density::Mini] {
                ui.cfg.set_widget_size(Widget::Downloads, size);
                ui.download.stage = Stage::Receiving;
                ui.download.progress.bytes = BLOCK_SIZE;
                let first = render(&ui, 1);
                assert_eq!(first, render(&ui, 999));
                ui.download.progress.bytes = BLOCK_SIZE * 5;
                assert_ne!(first, render(&ui, 1), "{light} {size:?}");
                for block in [1024 * 1024, 4 * 1024 * 1024] {
                    ui.download.progress.bytes = block;
                    let before = render(&ui, 1);
                    ui.download.progress.bytes += block;
                    assert!(before != render(&ui, 1), "unchanged after {block} bytes");
                }
                for stage in [Stage::Paused, Stage::Resolving, Stage::Stopping] {
                    ui.download.stage = stage;
                    let still = render(&ui, 1);
                    ui.download.progress.bytes += BLOCK_SIZE * 3;
                    assert_eq!(still, render(&ui, 99), "{stage:?}");
                }
                ui.download.stage = Stage::Receiving;
                ui.download.progress.fraction = Some(0.5);
                let known = render(&ui, 1);
                ui.download.progress.bytes += BLOCK_SIZE * 5;
                assert_eq!(known, render(&ui, 99));
                ui.download.progress.fraction = None;
            }
        }
    }

    #[test]
    fn mini_download_keeps_statuses_visible_and_inside_its_click_target() {
        let mut ui = Ui::demo(1798538400);
        for dpi in [96, 144, 192] {
            for light in [false, true] {
                ui.light_bar = light;
                for (size, width) in [(Density::Full, 36), (Density::Mini, 28)] {
                    ui.cfg.set_widget_size(Widget::Downloads, size);
                    let mut pictures = Vec::new();
                    for (stage, fraction, unread) in [
                        (Stage::Idle, None, false),
                        (Stage::Receiving, Some(0.25), false),
                        (Stage::Receiving, Some(0.75), false),
                        (Stage::Receiving, None, false),
                        (Stage::Paused, Some(0.5), false),
                        (Stage::Done, None, true),
                        (Stage::Failed(download::Error::Network), None, true),
                    ] {
                        ui.download.stage = stage;
                        ui.download.progress.fraction = fraction;
                        ui.download.unread = unread;
                        // Extra canvas detects drawing that would be clipped on the taskbar.
                        let mut surface = Surface::new(36, 40, dpi).unwrap();
                        let hits = ui.draw(
                            &mut surface,
                            Some(Page::Strip(Widget::Downloads)),
                            1798538400,
                            None,
                        );
                        for (x, y) in [(0, 0), (width - 1, 0), (0, 39), (width - 1, 39)] {
                            assert_eq!(hits.hit(x, y), Some(Action::Open(Page::Downloads)));
                        }
                        assert_eq!(hits.hit(width, 20), None, "{size:?} {stage:?}");
                        let edge = crate::canvas::px(width, dpi) as usize;
                        for line in surface.pixels().chunks_exact(surface.size().0) {
                            assert!(line[edge..].iter().all(|&pixel| pixel == 0x01000000));
                        }
                        let pixels = surface.pixels().to_vec();
                        assert!(pixels.iter().filter(|&&pixel| pixel != 0x01000000).count() > 40);
                        assert!(pictures.iter().all(|previous| previous != &pixels));
                        pictures.push(pixels);
                    }
                }
            }
        }
    }
}
