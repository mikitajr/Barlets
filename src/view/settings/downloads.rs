//! Download destinations, local tools and a paged view of local results.
use super::*;
use crate::download::{
    external::Tool,
    folder::{self, Presence},
    history::Outcome,
    install::InstallState,
};
use crate::view::downloads::{bytes, fitted};
use DownloadAction as D;
use chrono::{DateTime, Local};

fn a(d: D) -> Action {
    Action::Download(d)
}
fn time(at: i64) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|d| {
            let local = d.with_timezone(&Local);
            format!(
                "{}  {}",
                local.format(crate::tr!(speed_date)),
                local.format("%H:%M")
            )
        })
        .unwrap_or_default()
}
fn success(light: bool) -> Color {
    if light { 0x00795e } else { 0x6ddfbf }
}

const TOOL_TOP: i32 = 313;
const TOOL_STEP: i32 = 57;

/// Keep the end of a custom path visible, even inside a compact flyout.
fn folder_caption<'a>(s: &Surface, path: &'a str, width: i32) -> std::borrow::Cow<'a, str> {
    if s.text_width(path, 14, 600) <= width {
        return path.into();
    }
    // Measure a bounded number of UTF-8 suffixes even for a deeply nested
    // destination. An already fitting path remains borrowed.
    let mut left = 0;
    let mut tail = path.len();
    let remaining = (width - s.text_width("…", 14, 600) - 2).max(0);
    while left < tail {
        let mut mid = left + (tail - left) / 2;
        while !path.is_char_boundary(mid) {
            mid -= 1;
        }
        if s.text_width(&path[mid..], 14, 600) <= remaining {
            tail = mid;
        } else {
            left = mid + path[mid..].chars().next().unwrap().len_utf8();
        }
    }
    // Prefer a complete directory name over several characters of its parent.
    if let Some(i) = path[tail..].find(['/', '\\'])
        && tail + i + 1 < path.len()
    {
        tail += i;
    }
    format!("…{}", &path[tail..]).into()
}

impl Ui {
    pub(super) fn download_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let c = &self.cfg;
        let panel = &self.download_panel;
        let to = R(b.x, b.y + 84, b.w, 64);
        let reset = c.download_folder.is_some();
        let right = if reset { 88 } else { 44 };
        let edit = R(to.0, to.1, to.2 - right, to.3);
        p.target(edit, a(D::Choose));
        let hover = p.hover == Some(a(D::Choose));
        p.s.fill(to, 14, if hover { t.raised } else { t.surface });
        p.s.mark(R(to.0 + 15, to.1 + 21, 22, 22), Mark::Folder, t.ink);
        let field_w = edit.2 - 77;
        let label = match p.hover {
            Some(Action::Download(D::Choose)) => crate::tr!(dl_choose),
            Some(Action::Download(D::DefaultFolder)) => crate::tr!(cfg_reset),
            Some(Action::Download(D::ShowFolder)) => crate::tr!(cfg_open),
            _ => crate::tr!(dl_path),
        };
        p.s.left(R(to.0 + 49, to.1 + 10, field_w, 19), label, 12, 540, t.dim);
        let path = c
            .download_folder
            .as_ref()
            .map(|f| f.to_string_lossy())
            .unwrap_or_else(|| "~/Downloads".into());
        let path = if c.private_view() {
            crate::tr!(queue_private)
        } else if reset && p.hover == Some(a(D::DefaultFolder)) {
            "~/Downloads"
        } else {
            &path
        };
        p.s.left(
            R(to.0 + 49, to.1 + 29, field_w, 24),
            &folder_caption(p.s, path, field_w),
            14,
            600,
            t.ink,
        );
        p.s.mark(
            R(edit.0 + edit.2 - 22, to.1 + 24, 16, 16),
            Mark::Edit,
            t.dim,
        );
        if reset {
            p.head_icon(
                R(b.x + b.w - 86, to.1 + 15, 36, 36),
                a(D::DefaultFolder),
                Mark::Back,
                17,
            )
        }
        p.head_icon(
            R(b.x + b.w - 43, to.1 + 15, 36, 36),
            a(D::ShowFolder),
            Mark::Open,
            18,
        );
        p.row(
            b,
            160,
            crate::tr!(dl_gallery),
            &[
                (crate::tr!(dl_all), a(D::Collection(true))),
                (crate::tr!(dl_first), a(D::Collection(false))),
            ],
            a(D::Collection(c.download_all)),
        );
        if let Some(line) = &panel.proxy {
            let input = R(b.x, b.y + 207, b.w - 86, 38);
            p.target(R(input.0, input.1, input.2 - 36, input.3), a(D::EditProxy));
            p.s.fill(input, 14, blend(t.ink, t.bg, 0.35));
            p.s.fill(input.inset(1), 13, t.surface);
            let area = R(input.0 + 13, input.1, input.2 - 50, input.3);
            let measure = |s: &str| p.s.text_width(s, 13, 500);
            let view = line.viewport(area.2 - 3, measure);
            let text = line.value();
            let at = |i: usize| measure(&text[view.start..i.clamp(view.start, view.end)]);
            let range = line.range();
            let (start, end, caret) = (at(range.start), at(range.end), at(line.caret()));
            if start < end && !c.private_view() {
                p.s.fill(
                    R(area.0 + start, area.1 + 8, end - start, 22),
                    4,
                    blend(t.bg, t.ink, 0.20),
                );
            }
            if text.is_empty() {
                p.s.left(
                    R(area.0 + 4, area.1, area.2 - 4, 38),
                    "host:port",
                    13,
                    500,
                    t.dim,
                )
            } else if c.private_view() {
                p.s.left(area, crate::tr!(queue_private), 13, 500, t.muted)
            } else {
                p.s.left(area, &text[view], 13, 500, t.ink)
            }
            if start == end && !c.private_view() {
                p.s.fill(R(area.0 + caret, area.1 + 11, 1, 16), 0, t.ink)
            }
            p.head_icon(
                R(input.0 + input.2 - 34, input.1 + 3, 32, 32),
                a(D::ClearProxy),
                Mark::Close,
                15,
            );
            p.head_icon(
                R(b.x + b.w - 82, input.1 + 1, 36, 36),
                a(D::PasteProxy),
                Mark::Copy,
                17,
            );
            let ok = R(b.x + b.w - 38, input.1, 38, 38);
            p.button(ok, a(D::ApplyProxy), t.accent, 19);
            p.s.mark(ok.inset(9), Mark::Check, t.contrast);
        } else {
            p.label(b, 208, crate::tr!(dl_proxy));
            let label = if c.private_view() && !c.download_proxy.is_empty() {
                crate::tr!(queue_private)
            } else if c.download_proxy.is_empty() {
                crate::tr!(dl_direct)
            } else {
                c.download_proxy
                    .strip_prefix("http://")
                    .unwrap_or(crate::tr!(dl_failed))
            };
            let slot = b.end(208, b.width());
            let action = a(D::EditProxy);
            p.target(slot, action);
            if p.hover == Some(action) {
                p.s.fill(slot.inset(2), 11, t.surface);
            }
            p.s.right(R(slot.0, slot.1, slot.2 - 32, 36), label, 13, 550, t.muted);
            p.s.mark(
                R(slot.0 + slot.2 - 21, slot.1 + 10, 16, 16),
                Mark::Edit,
                t.dim,
            );
        }
        p.rule(b.x, b.y + 258, b.w);
        let title = crate::tr!(dl_engines);
        let all = panel.can_update_both();
        let right = b.x + b.w;
        let mut end = right;
        if all {
            let label = crate::tr!(dl_update_all);
            let width = (p.s.text_width(label, 13, 570) + 24).clamp(100, 146);
            p.text_button(b.end(269, width), a(D::UpdateAll), label);
            end -= width + 6;
        }
        let compact = all && end - b.x < p.s.text_width(title, 14, 640) + 118;
        let check = R(
            end - if compact { 34 } else { 100 },
            b.y + 270,
            if compact { 34 } else { 100 },
            34,
        );
        let tools = R(b.x, b.y + 270, check.0 - b.x - 8, 34);
        let size = indicators::caption_size(p.s, title, tools.2, 15, 640);
        p.s.left(tools, title, size, 640, t.ink);
        self.refresh_button(
            p,
            check,
            a(D::Tools),
            (!compact).then_some(crate::tr!(cfg_check)),
            panel.jobs.busy() || panel.checking_tools,
        );
        for (i, tool) in Tool::ALL.into_iter().enumerate() {
            let y = TOOL_TOP + i as i32 * TOOL_STEP;
            let name = tool.name();
            let installed = panel.tools.map(|status| status[i]);
            let offer = (installed == Some(true))
                .then(|| panel.offers[i].as_ref())
                .flatten();
            p.s.mark(
                R(b.x + 2, b.y + y + 11, 18, 18),
                if i == 0 {
                    Mark::Download
                } else {
                    Mark::Package
                },
                t.muted,
            );
            let action = b.end(y + 2, 100);
            let caption = R(b.x + 31, b.y + y + 20, action.0 - b.x - 43, 20);
            let state = panel.jobs.state(tool);
            let error = panel.jobs.error(tool);
            let subtitle: Option<(String, Color)> = if let Some(state) = state {
                Some(match state {
                    InstallState::Running(percent) => (format!("{percent}%"), success(c.light)),
                    InstallState::Queued => (crate::tr!(dl_pending).into(), t.muted),
                    InstallState::Stopping => (crate::tr!(dl_stopping).into(), t.muted),
                })
            } else if let Some(reason) = error {
                let text = reason.message();
                let text = if p.s.text_width(text, 11, 500) <= caption.2 {
                    text
                } else {
                    crate::tr!(dl_failed)
                };
                Some((text.into(), t.warning))
            } else if let Some(off) = offer {
                let full = match &off.current {
                    Some(cur) => format!("{cur} → {}", off.latest.version),
                    None => format!("→ {}", off.latest.version),
                };
                let text = if p.s.text_width(&full, 10, 500) <= caption.2 {
                    full
                } else {
                    format!("→ {}", off.latest.version)
                };
                Some((text, t.dim))
            } else if installed == Some(true) {
                None
            } else if installed == Some(false) {
                Some((crate::tr!(dl_not_installed).into(), t.muted))
            } else {
                Some(("…".into(), t.dim))
            };
            if let Some((status, ink)) = subtitle {
                p.s.left(R(caption.0, b.y + y, caption.2, 22), name, 14, 600, t.ink);
                let pt = (10..=12)
                    .rev()
                    .find(|&pt| p.s.text_width(&status, pt, 500) <= caption.2)
                    .unwrap_or(10);
                p.s.left(caption, &status, pt, 500, ink);
            } else {
                p.s.left(R(caption.0, b.y + y, caption.2, 40), name, 14, 600, t.ink);
            }
            if let Some(state) = state {
                match state {
                    InstallState::Running(progress) => {
                        let track = R(action.0, b.y + y + 18, action.2 - 46, 5);
                        p.s.fill(track, 3, t.raised);
                        if progress > 0 {
                            p.s.fill(
                                R(
                                    track.0,
                                    track.1,
                                    ((track.2 * progress as i32) / 100).max(5),
                                    track.3,
                                ),
                                3,
                                success(c.light),
                            )
                        }
                    }
                    InstallState::Queued => {
                        p.s.mark(R(action.0 + 34, b.y + y + 12, 16, 16), Mark::Clock, t.muted)
                    }
                    InstallState::Stopping => {
                        p.s.mark(R(right - 25, b.y + y + 12, 16, 16), Mark::Clock, t.dim);
                        continue;
                    }
                }
                p.head_icon(b.end(y + 2, 34), a(D::StopInstall(tool)), Mark::Close, 17);
            } else if let Some(op) = panel.tool_action(tool) {
                let label = if error.is_some() {
                    crate::tr!(setup_retry)
                } else if offer.is_some() {
                    crate::tr!(cfg_update)
                } else {
                    crate::tr!(setup_install)
                };
                p.text_button(action, a(op), label);
            } else if installed == Some(true) {
                if let Some(version) = &panel.versions[i] {
                    let left = caption.0 + p.s.text_width(name, 14, 600) + 10;
                    let width = right - left - 36;
                    p.s.right(
                        R(left, b.y + y, width, 40),
                        version,
                        fitted(p.s, version, width, 12),
                        520,
                        t.muted,
                    );
                }
                p.s.mark(
                    R(right - 25, b.y + y + 11, 18, 18),
                    Mark::Done,
                    success(c.light),
                );
            }
        }
        p.rule(b.x, b.y + 427, b.w);
        let history = R(b.x, b.y + 443, b.w, 46);
        p.target(history, Action::Detail(Detail::History));
        if p.hover == Some(Action::Detail(Detail::History)) {
            p.s.fill(history, 12, t.surface);
        }
        p.s.mark(R(b.x + 3, history.1 + 13, 20, 20), Mark::Clock, t.muted);
        p.s.left(
            R(b.x + 33, history.1, b.w - 68, 46),
            crate::tr!(dl_history),
            b.text(),
            560,
            t.ink,
        );
        p.s.mark(
            R(b.x + b.w - 20, history.1 + 15, 16, 16),
            Mark::Right,
            t.muted,
        );
        if self.status.is_empty() {
            let error = match p.hover {
                Some(Action::Download(D::Install(tool) | D::Update(tool))) => {
                    panel.jobs.error(tool)
                }
                _ => None,
            }
            .or(self.download.error);
            if let Some(err) = error {
                p.s.left(
                    R(b.x, b.y + 501, b.w, 25),
                    err.message(),
                    12,
                    500,
                    t.warning,
                )
            } else if panel.proxy.is_some() {
                p.s.left(
                    R(b.x, b.y + 501, b.w, 25),
                    crate::tr!(dl_proxy_hint),
                    12,
                    500,
                    t.dim,
                )
            }
        }
    }

    pub(super) fn download_history(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let panel = &self.download_panel;
        let list = &panel.history;
        if panel.confirming {
            let frame = R(b.x, b.y + 153, b.w, 214);
            p.s.fill(frame, 20, t.surface);
            p.s.mark(R(b.x + b.w / 2 - 13, b.y + 177, 26, 26), Mark::Trash, t.ink);
            let title = crate::tr!(dl_history_confirm);
            p.s.center(
                R(b.x + 12, b.y + 215, b.w - 24, 30),
                title,
                fitted(p.s, title, b.w - 24, 17),
                650,
                t.ink,
            );
            p.s.center(
                R(b.x + 14, b.y + 249, b.w - 28, 28),
                crate::tr!(dl_history_keep_files),
                13,
                500,
                t.muted,
            );
            let width = (b.w - 52) / 2;
            let no = R(b.x + 20, b.y + 301, width, 40);
            let yes = R(b.x + 32 + width, no.1, width, 40);
            p.button(no, a(D::ConfirmClear(false)), t.raised, 20);
            p.s.center(no, crate::tr!(cfg_cancel), 13, 600, t.ink);
            p.button(yes, a(D::ConfirmClear(true)), t.accent, 20);
            p.s.center(yes, crate::tr!(dl_clear), 13, 600, t.contrast);
            return;
        }
        p.check(
            b,
            78,
            crate::tr!(dl_keep_history),
            a(D::KeepHistory),
            self.cfg.download_history,
        );
        p.rule(b.x, b.y + 122, b.w);
        if list.records.is_empty() {
            p.s.mark(R(b.x + b.w / 2 - 18, b.y + 233, 36, 36), Mark::Clock, t.dim);
            p.s.center(
                R(b.x, b.y + 281, b.w, 32),
                if panel.loading {
                    "…"
                } else {
                    crate::tr!(dl_history_empty)
                },
                15,
                600,
                t.muted,
            );
        }
        for (i, item) in list.records.iter().enumerate() {
            let y = b.y + 130 + i as i32 * 61;
            let present = item.available();
            let video = item.video_path().is_some();
            let open = a(D::OpenSaved(item.id));
            let hovered = video && p.hover == Some(open);
            if hovered {
                p.s.fill(R(b.x - 5, y + 3, b.w - 44, 54), 13, t.surface);
            }
            let tone = match (item.result, item.presence) {
                (Outcome::Failed, _) => t.warning,
                (Outcome::Saved, Some(Presence::Present)) => success(self.cfg.light),
                _ => t.dim,
            };
            let ext = (!self.cfg.private_view()).then_some(item).and_then(|item| {
                item.name
                    .rsplit_once('.')
                    .map(|(_, e)| e.to_ascii_uppercase())
                    .filter(|s| s.len() <= 5)
            });
            let tile = R(b.x, y + 10, 40, 40);
            if !self.cfg.private_view()
                && video
                && let Some(pixels) = &item.preview
            {
                p.s.art(tile, pixels);
                let play = if hovered {
                    R(tile.0 + 8, tile.1 + 8, 24, 24)
                } else {
                    R(tile.0 + 22, tile.1 + 22, 18, 18)
                };
                p.s.fill(play, play.2 / 2, 0x141418);
                p.transport_glyph(play, Transport::Toggle, false, 0xffffff);
            } else {
                p.s.fill(tile, 12, blend(t.surface, tone, 0.12));
                if let Some(ext) = ext {
                    p.s.center(tile, &ext, 11, 700, tone)
                } else {
                    p.s.mark(tile.inset(11), Mark::Download, tone)
                }
            }
            let name = if self.cfg.private_view() {
                crate::tr!(queue_private)
            } else if item.name.is_empty() {
                crate::tr!(dl_title)
            } else {
                &item.name
            };
            let caption = if item.bytes > 0 {
                format!("{}   {}", item.label(), bytes(item.bytes))
            } else {
                item.label().to_owned()
            };
            let text_x = b.x + 51;
            let right = b.x + b.w - if present.is_some() { 82 } else { 0 };
            let w = right - text_x;
            p.s.left(
                R(text_x, y + 5, w, 26),
                name,
                14,
                600,
                if present.is_some() { t.ink } else { t.muted },
            );
            let stamp = time(item.at);
            let ts_width = p.s.text_width(&stamp, 12, 500);
            let status_width = w - ts_width - 8;
            let label = if p.s.text_width(&caption, 12, 550) > status_width {
                item.label()
            } else {
                &caption
            };
            p.s.left(R(text_x, y + 30, status_width, 24), label, 12, 550, tone);
            p.s.right(
                R(right - ts_width, y + 30, ts_width + 1, 24),
                &stamp,
                12,
                500,
                t.dim,
            );
            if let Some(path) = present {
                let opener = R(b.x + b.w - 75, y + 13, 34, 34);
                if video {
                    // The thumbnail, title and arrow are one keyboard stop.
                    p.target(R(b.x, y + 3, b.w - 41, 54), open);
                    p.s.mark(opener.inset(8), Mark::Open, t.ink);
                } else if folder::can_open(path) {
                    p.head_icon(opener, open, Mark::Open, 18);
                }
                p.head_icon(
                    R(b.x + b.w - 36, y + 13, 34, 34),
                    a(D::RevealSaved(item.id)),
                    Mark::Folder,
                    17,
                );
            }
            if i + 1 < list.records.len() {
                p.rule(b.x + 51, y + 60, b.w - 51)
            }
        }
        p.rule(b.x, b.y + 442, b.w);
        if list.count > 0 && !panel.loading {
            let clear = crate::tr!(dl_history_clear);
            let width = (p.s.text_width(clear, 13, 550) + 34)
                .min(b.w - if list.pages() > 1 { 148 } else { 10 });
            let button = R(b.x, b.y + 456, width, 36);
            p.button(button, a(D::ClearHistory), t.surface, 18);
            p.s.center(button, clear, fitted(p.s, clear, width, 13), 550, t.muted);
        }
        if list.pages() > 1 {
            let start = b.x + b.w - 136;
            let y = b.y + 457;
            if list.page > 0 {
                p.head_icon(
                    R(start, y, 34, 34),
                    a(D::HistoryPage(list.page - 1)),
                    Mark::Left,
                    18,
                )
            }
            p.s.center(
                R(start + 34, y, 68, 34),
                &format!("{} / {}", list.page + 1, list.pages()),
                13,
                550,
                t.muted,
            );
            if list.page + 1 < list.pages() {
                p.head_icon(
                    R(start + 102, y, 34, 34),
                    a(D::HistoryPage(list.page + 1)),
                    Mark::Right,
                    18,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{edit::Line, history::Listing};

    #[test]
    fn other_update_stays_clickable_while_one_tool_runs() {
        let mut ui = Ui::demo(1_798_538_400);
        ui.section = Section::Downloads;
        crate::view::sample::download_offers(&mut ui);
        assert!(hit_targets(&ui, 144).contains(&a(D::UpdateAll)));
        ui.download_panel.jobs.enqueue(Tool::Video, true);
        assert_eq!(ui.download_panel.begin_tool(), Some((Tool::Video, true)));
        ui.download_panel.jobs.progress(Tool::Video, 14);
        let actions = hit_targets(&ui, 144);
        assert!(actions.contains(&a(D::Update(Tool::Gallery))));
        assert!(actions.contains(&a(D::StopInstall(Tool::Video))));
    }

    #[test]
    fn update_all_never_installs_a_missing_tool_or_replays_a_stale_offer() {
        let mut ui = Ui::demo(1_798_538_400);
        ui.section = Section::Downloads;
        crate::view::sample::download_offers(&mut ui);
        let panel = &mut ui.download_panel;
        panel.tools = Some([true, false]);
        panel.enqueue_tools(D::UpdateAll);
        assert!(!panel.jobs.busy());
        panel.enqueue_tools(D::Update(Tool::Gallery));
        assert!(!panel.jobs.busy());
        panel.tools = Some([true, true]);
        panel.enqueue_tools(D::UpdateAll);
        assert!(!panel.can_update_both());
        assert_eq!(panel.begin_tool(), Some((Tool::Video, true)));
        assert_eq!(panel.jobs.state(Tool::Gallery), Some(InstallState::Queued));
        panel
            .jobs
            .finish(Tool::Video, Some(crate::download::Error::Network));
        panel.offers[Tool::Gallery.index()] = None;
        assert_eq!(panel.begin_tool(), None);
        assert!(!panel.jobs.busy());
    }

    #[test]
    fn queued_buttons_keep_distinct_cancel_targets_in_both_themes() {
        for (width, dpi) in [(404, 96), (624, 144), (706, 192)] {
            let mut ui = Ui::demo(1_798_538_400);
            ui.section = Section::Downloads;
            ui.max_width = width;
            crate::view::sample::download_offers(&mut ui);
            ui.download_panel.enqueue_tools(D::Update(Tool::Gallery));
            assert_eq!(ui.download_panel.begin_tool(), Some((Tool::Gallery, true)));
            ui.download_panel.enqueue_tools(D::Update(Tool::Video));
            for light in [true, false] {
                ui.cfg.light = light;
                let hits = crate::view::tests::disjoint_controls(&ui, dpi);
                for t in Tool::ALL {
                    assert!(hits.contains(a(D::StopInstall(t))));
                    assert!(!hits.contains(a(D::Update(t))));
                }
                assert!(!hits.contains(a(D::UpdateAll)));
            }
            assert!(ui.download_panel.jobs.cancel(Tool::Gallery));
            assert!(!hit_targets(&ui, dpi).contains(&a(D::StopInstall(Tool::Gallery))));
            ui.download_panel
                .jobs
                .finish(Tool::Gallery, Some(crate::download::Error::Cancelled));
            assert_eq!(ui.download_panel.begin_tool(), Some((Tool::Video, true)));
        }
    }

    #[test]
    fn available_video_tile_opens_the_same_saved_file_as_the_open_button() {
        let mut ui = Ui::demo(1_798_538_400);
        ui.section = Section::Downloads;
        ui.detail = Detail::History;
        ui.download_panel.history = Listing::sample(1_798_538_400);
        let hits = crate::view::tests::disjoint_controls(&ui, 144);
        assert_eq!(hits.hit(240, 160), Some(a(D::OpenSaved(5))));
        assert_eq!(hits.hit(240, 282), None);
    }

    #[test]
    fn custom_folder_keeps_the_final_directory_and_separate_actions() {
        let mut ui = Ui::demo(1_798_538_400);
        ui.section = Section::Downloads;
        let path = r"C:\Music\Коллекция\Очень длинное имя каталога\音乐\Альбом 🎧";
        ui.cfg.download_folder = Some(path.into());
        for (width, dpi) in [(404, 96), (624, 120), (706, 144), (404, 192)] {
            ui.max_width = width;
            let hits = crate::view::tests::disjoint_controls(&ui, dpi);
            for action in [D::Choose, D::DefaultFolder, D::ShowFolder] {
                assert!(hits.contains(a(action)));
            }
            let surface = Surface::new(280, 68, dpi).unwrap();
            let caption = folder_caption(&surface, path, 140);
            assert!(
                caption.starts_with('…') && caption.ends_with("Альбом 🎧"),
                "{caption}"
            );
            assert!(surface.text_width(&caption, 14, 600) <= 140);
            assert!(matches!(
                folder_caption(&surface, "~/Downloads", 180),
                std::borrow::Cow::Borrowed(_)
            ));
        }
    }

    #[test]
    fn both_download_tools_keep_a_readable_status_beside_install_actions() {
        use crate::download::install::{ReleaseSpec, ToolOffer};
        use crate::i18n::{self, Language};
        let previous = i18n::language();
        let mut ui = Ui::demo(1_798_538_400);
        let sample_offers = || {
            [
                Some(ToolOffer {
                    current: Some("2026.12.12".into()),
                    latest: ReleaseSpec {
                        version: "2027.01.10".into(),
                        download_url:
                            "https://github.com/yt-dlp/yt-dlp/releases/download/2027.01.10/yt-dlp.exe"
                                .into(),
                        sha256: "a".repeat(64),
                    },
                }),
                Some(ToolOffer {
                    current: Some("1.32.23".into()),
                    latest: ReleaseSpec {
                        version: "1.33.0".into(),
                        download_url:
                            "https://codeberg.org/mikf/gallery-dl/releases/download/v1.33.0/gallery-dl.exe"
                                .into(),
                        sha256: "b".repeat(64),
                    },
                }),
            ]
        };
        for language in Language::ALL {
            i18n::set_language(language);
            for dpi in [96, 144, 192] {
                for light in [false, true] {
                    ui.cfg.light = light;
                    for width in [310, 464] {
                        for (tools, offers, installing, error) in [
                            (Some([false; 2]), [None, None], None, None),
                            (Some([true; 2]), [None, None], None, None),
                            (Some([true; 2]), sample_offers(), None, None),
                            (None, [None, None], None, None),
                            (Some([false; 2]), [None, None], Some((Tool::Video, 0)), None),
                            (
                                Some([true; 2]),
                                sample_offers(),
                                Some((Tool::Gallery, 100)),
                                None,
                            ),
                            (
                                Some([false; 2]),
                                [None, None],
                                None,
                                Some((Tool::Video, crate::download::Error::Network)),
                            ),
                        ] {
                            ui.download_panel.tools = tools;
                            ui.download_panel.versions =
                                [Some("2026.12.12".into()), Some("1.32.23".into())];
                            ui.download_panel.offers = offers.clone();
                            let jobs = &mut ui.download_panel.jobs;
                            *jobs = Default::default();
                            if let Some((tool, pct)) = installing {
                                jobs.enqueue(tool, tools == Some([true; 2]));
                                jobs.begin();
                                jobs.progress(tool, pct);
                            }
                            if let Some((tool, e)) = error {
                                jobs.enqueue(tool, false);
                                jobs.begin();
                                jobs.finish(tool, Some(e));
                            }
                            let mut s = Surface::new(width, 550, dpi).unwrap();
                            s.overflow = Some(Vec::new());
                            let mut p = Paint {
                                s: &mut s,
                                t: window_theme(light),
                                hits: Hits::default(),
                                slide: None,
                                hover: None,
                                cfg: &ui.cfg,
                                weight_sample: DeviceFamily::Mouse,
                                now: 1_798_538_400,
                            };
                            ui.download_options(
                                &mut p,
                                Body {
                                    x: 0,
                                    y: 0,
                                    w: width,
                                },
                            );
                            let hits = p.hits;
                            s.finish();
                            for (i, tool) in [Tool::Video, Tool::Gallery].into_iter().enumerate() {
                                let is_installing =
                                    installing.is_some_and(|(current, _)| current == tool);
                                let has_offer = tools == Some([true; 2]) && offers[i].is_some();
                                let up_to_date =
                                    tools.is_some_and(|st| st[i]) && !has_offer && !is_installing;
                                let top = TOOL_TOP + i as i32 * TOOL_STEP;
                                let band = if up_to_date {
                                    R(31, top + 11, 130, 18)
                                } else {
                                    R(31, top + 24, 130, 13)
                                }
                                .scaled(dpi);
                                let visible = s
                                    .pixels()
                                    .chunks_exact(s.size().0)
                                    .skip(band.top as usize)
                                    .take((band.bottom - band.top) as usize)
                                    .flat_map(|line| &line[band.left as usize..band.right as usize])
                                    .filter(|&&pixel| pixel != 0)
                                    .count();
                                assert!(
                                    visible > 12,
                                    "status missing {language:?} {dpi} {width} {tool:?} tools={tools:?} installing={installing:?}"
                                );
                                if up_to_date {
                                    // The version stays on the same line next to the checkmark.
                                    let version = R(width - 100, top + 11, 64, 18).scaled(dpi);
                                    assert!(
                                        s.pixels()
                                            .chunks_exact(s.size().0)
                                            .skip(version.top as usize)
                                            .take((version.bottom - version.top) as usize)
                                            .flat_map(|line| &line
                                                [version.left as usize..version.right as usize])
                                            .filter(|&&pixel| pixel != 0)
                                            .count()
                                            > 12,
                                        "missing installed version for {tool:?}"
                                    );
                                    let sub = R(31, top + 31, 130, 9).scaled(dpi);
                                    let sub_pixels = s
                                        .pixels()
                                        .chunks_exact(s.size().0)
                                        .skip(sub.top as usize)
                                        .take((sub.bottom - sub.top) as usize)
                                        .flat_map(|line| {
                                            &line[sub.left as usize..sub.right as usize]
                                        })
                                        .filter(|&&pixel| pixel != 0)
                                        .count();
                                    assert_eq!(
                                        sub_pixels, 0,
                                        "unexpected subtitle when up-to-date {language:?} {dpi} {width}"
                                    );
                                }
                                let install_btn = hits
                                    .0
                                    .iter()
                                    .find(|(_, action)| *action == a(D::Install(tool)));
                                assert_eq!(
                                    install_btn.is_some(),
                                    tools.is_some_and(|s| !s[i]) && !is_installing
                                );
                                let update_btn = hits
                                    .0
                                    .iter()
                                    .find(|(_, action)| *action == a(D::Update(tool)));
                                assert_eq!(update_btn.is_some(), has_offer && !is_installing);
                                for button in [install_btn, update_btn].into_iter().flatten() {
                                    let (r, action) = button;
                                    assert!(
                                        r.0 >= 170 && r.0 + r.2 <= width && r.2 >= 100 && r.3 >= 32
                                    );
                                    assert_eq!(
                                        hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2),
                                        Some(*action)
                                    );
                                }
                                let cancel = hits
                                    .0
                                    .iter()
                                    .find(|(_, action)| *action == a(D::StopInstall(tool)));
                                assert_eq!(cancel.is_some(), is_installing);
                                if let Some((r, action)) = cancel {
                                    assert!(
                                        r.0 >= 170 && r.0 + r.2 <= width && r.2 >= 32 && r.3 >= 32
                                    );
                                    assert_eq!(
                                        hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2),
                                        Some(*action)
                                    );
                                }
                            }
                            assert!(
                                s.overflow
                                    .as_ref()
                                    .unwrap()
                                    .iter()
                                    .all(|(r, _, _)| r.1 < 270 || r.1 >= 427),
                                "{:?}",
                                s.overflow
                            );
                        }
                    }
                }
            }
        }
        i18n::set_language(previous);
    }

    fn hit_targets(ui: &Ui, dpi: u32) -> Vec<Action> {
        let page = Some(Page::Settings);
        let (w, h) = ui.size(page);
        let mut s = Surface::new(w, h, dpi).unwrap();
        let hits = ui.draw(&mut s, page, 1_798_538_400, None);
        for &(r, action) in &hits.0 {
            assert_eq!(
                hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2),
                Some(action),
                "{action:?} {dpi} {w}"
            );
            assert!(
                r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h,
                "{r:?} {action:?}"
            );
        }
        hits.0.into_iter().map(|(_, a)| a).collect()
    }
    #[test]
    fn install_is_individual_and_only_shown_for_an_absent_tool() {
        for (width, dpi) in [(404, 144), (706, 96), (706, 192)] {
            let mut ui = Ui::demo(1_798_538_400);
            ui.max_width = width;
            ui.section = Section::Downloads;
            let tools = [Tool::Video, Tool::Gallery];
            for status in [
                None,
                Some([false, false]),
                Some([true, false]),
                Some([false, true]),
                Some([true, true]),
            ] {
                ui.download_panel.tools = status;
                let visible = hit_targets(&ui, dpi);
                for (i, t) in tools.iter().enumerate() {
                    assert_eq!(
                        visible.contains(&a(D::Install(*t))),
                        status.is_some_and(|s| !s[i])
                    );
                    assert!(!visible.contains(&a(D::StopInstall(*t))));
                }
            }
            ui.download_panel.tools = Some([false, false]);
            ui.download_panel.jobs.enqueue(Tool::Gallery, false);
            ui.download_panel.begin_tool();
            ui.download_panel.jobs.progress(Tool::Gallery, 40);
            let hit = hit_targets(&ui, dpi);
            assert!(hit.contains(&a(D::StopInstall(Tool::Gallery))));
            assert!(hit.contains(&a(D::Install(Tool::Video))));
            assert!(!hit.contains(&a(D::Install(Tool::Gallery))));
            assert!(!hit.contains(&a(D::UpdateAll)));
            let mut line = Line::default();
            line.replace("http://[::1]:8080");
            line.all();
            ui.download_panel.proxy = Some(line);
            let hit = hit_targets(&ui, dpi);
            for item in [D::EditProxy, D::PasteProxy, D::ClearProxy, D::ApplyProxy] {
                assert!(hit.contains(&a(item)));
            }
        }
    }

    #[test]
    fn history_and_confirmation_expose_only_valid_actions() {
        let mut ui = Ui::demo(1_798_538_400);
        ui.section = Section::Downloads;
        ui.detail = Detail::History;
        ui.download_panel.history = Listing::sample(1_798_538_400);
        ui.download_panel.history.count = 100;
        ui.download_panel.history.page = 8;
        for (width, dpi) in [(404, 120), (706, 96), (706, 192)] {
            ui.max_width = width;
            let actions = hit_targets(&ui, dpi);
            for row in &ui.download_panel.history.records {
                for item in [D::OpenSaved(row.id), D::RevealSaved(row.id)] {
                    assert_eq!(actions.contains(&a(item)), row.available().is_some());
                }
            }
            for item in [
                D::HistoryPage(7),
                D::RefreshHistory,
                D::HistoryPage(9),
                D::ClearHistory,
                D::KeepHistory,
            ] {
                assert!(actions.contains(&a(item)));
            }
            ui.download_panel.confirming = true;
            let actions = hit_targets(&ui, dpi);
            assert!(
                actions.contains(&a(D::ConfirmClear(false)))
                    && actions.contains(&a(D::ConfirmClear(true)))
            );
            assert_eq!(
                actions
                    .iter()
                    .filter(|a| matches!(a, Action::Download(_)))
                    .count(),
                2
            );
            ui.download_panel.confirming = false;
        }
    }
}
