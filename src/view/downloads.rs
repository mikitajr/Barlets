//! Download flyout. Text, previews and taskbar share a single transfer state.
use super::*;
use crate::{
    download::{self, Progress, Stage},
    i18n::number,
};
use DownloadAction as D;
use download::external::Tool;

#[derive(Default)]
pub struct DownloadPanel {
    pub tools: Option<[bool; 2]>,
    pub installing: Option<(Tool, u8)>,
    pub tool_error: Option<(Tool, download::Error)>,
    pub proxy: Option<download::edit::Line>,
    pub history: download::history::Listing,
    pub loading: bool,
    pub confirming: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadAction {
    Field,
    Paste,
    Clear,
    Start,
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
        self.cfg
            .download_folder
            .as_deref()
            .map(download::basename)
            .unwrap_or_else(|| crate::tr!(dl_title).into())
    }
    pub fn download_click(&mut self, s: &Surface, x: i32, extend: bool) {
        let line = &mut self.download.link;
        let width = |v: &str| s.text_width(v, 13, 500);
        let view = line.viewport(TEXT.2 - 3, width);
        line.point(line.closest(x - TEXT.0, view, width), extend);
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
        p.bare(R(0, 0, width, 40), Action::Open(Page::Downloads));
        p.hits.3.push((R(0, 0, width, 40), Glance::Download));
        if d.stage.active() {
            let color = if d.stage == Stage::Paused {
                t.dim
            } else {
                t.accent
            };
            let fraction = d.progress.fraction.unwrap_or(0.);
            let side = (width - 8).max(24);
            p.s.ring(
                R(cx - side / 2, 20 - side / 2, side, side),
                2,
                fraction,
                blend(t.dim, t.bg, 0.44),
                color,
            );
            if d.stage == Stage::Paused {
                for x in [cx - 4, cx + 1] {
                    p.s.fill(R(x, 15, 3, 10), 1, color)
                }
            } else if d.progress.fraction.is_none()
                && d.stage == Stage::Receiving
                && d.progress.bytes > 0
            {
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
                p.s.mark(R(cx - 7, 13, 14, 14), Mark::Download, color);
            } else if d.progress.fraction.is_none() {
                p.s.mark(R(cx - 7, 13, 14, 14), Mark::Clock, color);
            } else {
                p.s.mark(R(cx - 7, 13, 14, 14), Mark::Download, color);
            }
        } else if d.unread && d.stage == Stage::Done {
            p.s.mark(icon(22), Mark::Done, progress_color(self.light_bar));
        } else {
            p.s.mark(icon(20), Mark::Download, t.ink);
            if d.unread && matches!(d.stage,Stage::Failed(e) if e!=download::Error::Cancelled) {
                p.s.fill(R(width - 10, 8, 6, 6), 3, t.warning);
            }
        }
    }
    fn link_field(&self, p: &mut Paint) {
        let t = p.t;
        let line = &self.download.link;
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
        if focused && start == end {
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
    pub(super) fn download_height(&self) -> i32 {
        if self.download.stage.active() || self.download.stage == Stage::Done {
            248
        } else if self.download.error.is_some() || matches!(self.download.stage, Stage::Failed(_)) {
            250
        } else {
            218
        }
    }
    pub(super) fn download_card(&self, p: &mut Paint) {
        let t = p.t;
        let d = &self.download;
        p.header(crate::tr!(dl_title));
        p.head_icon(
            R(244, 9, 33, 32),
            Action::Detail(Detail::History),
            Mark::Clock,
            18,
        );
        p.rule(18, 49, 320);
        if d.stage.active() || d.stage == Stage::Done {
            self.transfer_summary(p);
            return;
        }
        self.link_field(p);
        let error = d.error.or(if let Stage::Failed(e) = d.stage {
            Some(e)
        } else {
            None
        });
        let shift = if let Some(e) = error {
            p.s.left(
                R(21, 115, 316, 26),
                e.message(),
                13,
                550,
                if e == download::Error::Cancelled {
                    t.muted
                } else {
                    t.warning
                },
            );
            32
        } else {
            0
        };
        let row = R(18, 117 + shift, 320, 32);
        p.bare(row, a(if d.saved > 0 { D::Reveal } else { D::Choose }));
        p.s.mark(R(21, row.1 + 7, 18, 18), Mark::Folder, t.dim);
        let name = if d.saved > 0 {
            format!(
                "{}  {} / {}",
                crate::tr!(dl_saved),
                d.saved,
                d.progress.count
            )
        } else {
            self.download_folder_name()
        };
        p.s.left(R(48, row.1, 258, 32), &name, 13, 550, t.muted);
        p.s.mark(
            R(312, row.1 + 8, 16, 16),
            if d.saved > 0 { Mark::Open } else { Mark::Right },
            t.dim,
        );
        let submit = R(18, 160 + shift, 320, 40);
        if error == Some(download::Error::EngineMissing) {
            button(
                p,
                submit,
                D::Tools,
                crate::tr!(dl_engines),
                true,
                !d.folder_busy,
            );
            return;
        }
        let enabled = !d.folder_busy && !d.link.value().is_empty();
        button(
            p,
            submit,
            D::Start,
            if d.saved > 0 {
                crate::tr!(dl_resume)
            } else if error.is_some() && d.error.is_none() {
                crate::tr!(setup_retry)
            } else {
                crate::tr!(dl_save)
            },
            true,
            enabled,
        );
    }

    fn transfer_summary(&self, p: &mut Paint) {
        let t = p.t;
        let d = &self.download;
        let progress = d.progress;
        let done = d.stage == Stage::Done;
        let paused = d.stage == Stage::Paused;
        let pending = matches!(d.stage, Stage::Stopping | Stage::Resolving);
        let tone = if paused || pending {
            t.muted
        } else {
            progress_color(self.cfg.light)
        };
        let thumbnail = R(18, 65, 58, 58);
        if let Some(art) = &d.cover {
            p.s.art(thumbnail, art);
        } else {
            // A compact file tile for formats without embedded artwork.
            p.s.fill(thumbnail, 14, blend(t.surface, tone, 0.12));
            if let Some((_, ext)) = d.name.rsplit_once('.')
                && ext.len() <= 5
            {
                p.s.mark(R(38, 75, 18, 18), Mark::Download, tone);
                p.s.center(R(19, 95, 56, 20), &ext.to_ascii_uppercase(), 11, 700, tone)
            } else {
                p.s.mark(thumbnail.inset(17), Mark::Package, tone);
            }
        }
        let status = transfer_status(d);
        p.s.left(R(90, 65, 172, 26), &status, 13, 600, tone);
        if let Some(f) = progress.fraction {
            p.s.right(
                R(260, 61, 78, 32),
                &format!("{}%", (f * 100.).floor() as i32),
                20,
                700,
                t.ink,
            );
        }
        let title = if d.name.is_empty() {
            d.link.value().split_once("://").map_or("", |(_, s)| {
                s.split(['/', '?', '#']).next().unwrap_or_default()
            })
        } else {
            &d.name
        };
        p.s.left(R(90, 93, 248, 26), title, 14, 600, t.ink);
        let bar = R(18, 140, 320, 7);
        p.s.fill(bar, 4, t.raised);
        if let Some(f) = progress.fraction {
            p.s.fill(
                R(
                    bar.0,
                    bar.1,
                    ((bar.2 as f32 * f) as i32).clamp(7, bar.2),
                    bar.3,
                ),
                4,
                tone,
            )
        } else {
            // Data-driven activity without a timer or fictional percentage.
            let step = ((progress.bytes / BLOCK_SIZE) % 42) as i32;
            let x = (21 - (step - 21).abs()) * 12;
            p.s.fill(R(bar.0 + x, bar.1, 68, 7), 4, tone);
        }
        let size = match progress.total {
            Some(n) if !done => format!("{} / {}", bytes(progress.bytes), bytes(n)),
            _ if progress.bytes != 0 => bytes(progress.bytes),
            _ if pending => String::new(),
            _ => crate::tr!(dl_size_unknown).into(),
        };
        p.s.left(R(18, 154, 158, 24), &size, 12, 550, t.muted);
        if let Some(problem) = d.error {
            p.s.right(R(118, 154, 220, 24), problem.message(), 12, 550, t.warning)
        } else if done {
            let folder = d
                .file
                .as_deref()
                .and_then(std::path::Path::parent)
                .map(download::basename)
                .unwrap_or_default();
            let width = p.s.text_width(&folder, 12, 550).min(135);
            p.bare(R(309 - width, 151, width + 31, 30), a(D::Reveal));
            p.s.mark(R(315 - width, 157, 17, 17), Mark::Folder, t.dim);
            p.s.right(R(201, 154, 137, 24), &folder, 12, 550, t.muted);
        } else if !paused && progress.rate > 0 {
            let rate = crate::tr!(dl_speed, rate = bytes(progress.rate));
            let right = if let Some(left) = eta(progress) {
                let full = format!("{rate}   {left}");
                if p.s.text_width(&full, 12, 550) <= 162 {
                    full
                } else {
                    rate
                }
            } else {
                rate
            };
            p.s.right(R(176, 154, 162, 24), &right, 12, 550, t.muted);
        }
        if done {
            button(
                p,
                R(18, 190, 154, 40),
                D::Reset,
                crate::tr!(dl_again),
                false,
                true,
            );
            button(
                p,
                R(180, 190, 158, 40),
                if d.file.as_deref().is_some_and(download::folder::can_open) {
                    D::OpenFile
                } else {
                    D::Reveal
                },
                if d.file.as_deref().is_some_and(download::folder::can_open) {
                    crate::tr!(dl_open)
                } else {
                    crate::tr!(dl_show)
                },
                true,
                true,
            );
        } else if pending {
            button(
                p,
                R(18, 190, 320, 40),
                D::Stop,
                crate::tr!(cfg_cancel),
                false,
                d.stage == Stage::Resolving,
            );
        } else {
            button(
                p,
                R(18, 190, 154, 40),
                D::Stop,
                crate::tr!(cfg_cancel),
                false,
                true,
            );
            button(
                p,
                R(180, 190, 158, 40),
                D::Pause,
                if paused {
                    crate::tr!(dl_resume)
                } else {
                    crate::tr!(dl_pause)
                },
                true,
                true,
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
