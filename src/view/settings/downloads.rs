//! Download destinations, local tools and a paged view of local results.
use super::*;
use crate::download::{
    external::Tool,
    folder::{self, Presence},
    history::Outcome,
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

impl Ui {
    pub(super) fn download_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let c = &self.cfg;
        let panel = &self.download_panel;
        let b = Body { y: b.y - 36, ..b };

        let to = R(b.x, b.y + 121, b.w, 65);
        p.s.fill(to, 16, t.surface);
        let reset = c.download_folder.is_some();
        let right = if reset { 88 } else { 44 };
        let edit = R(to.0, to.1, to.2 - right, to.3);
        p.bare(edit, a(D::Choose));
        p.s.mark(R(to.0 + 15, to.1 + 22, 21, 21), Mark::Folder, t.ink);
        p.s.left(
            R(to.0 + 48, to.1 + 8, edit.2 - 52, 24),
            &self.download_folder_name(),
            15,
            650,
            t.ink,
        );
        let path = c
            .download_folder
            .as_ref()
            .map(|f| f.to_string_lossy())
            .unwrap_or_else(|| "~/Downloads".into());
        p.s.left(
            R(to.0 + 48, to.1 + 33, edit.2 - 52, 23),
            &path,
            12,
            500,
            t.muted,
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
            197,
            crate::tr!(dl_gallery),
            &[
                (crate::tr!(dl_all), a(D::Collection(true))),
                (crate::tr!(dl_first), a(D::Collection(false))),
            ],
            a(D::Collection(c.download_all)),
        );
        if let Some(line) = &panel.proxy {
            let input = R(b.x, b.y + 245, b.w - 86, 38);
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
            if start < end {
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
            } else {
                p.s.left(area, &text[view], 13, 500, t.ink)
            }
            if start == end {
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
            p.s.left(
                R(b.x, b.y + 245, b.w - b.width() - 6, 38),
                crate::tr!(dl_proxy),
                b.text(),
                500,
                t.ink,
            );
            let label = if c.download_proxy.is_empty() {
                crate::tr!(dl_direct)
            } else {
                c.download_proxy
                    .strip_prefix("http://")
                    .unwrap_or(crate::tr!(dl_failed))
            };
            p.link(b.end(246, b.width()), a(D::EditProxy), label, Mark::Edit);
        }
        p.rule(b.x, b.y + 295, b.w);
        p.small(b, 307, crate::tr!(dl_engines));
        self.refresh_button(
            p,
            R(b.x + b.w - 116, b.y + 302, 116, 32),
            a(D::Tools),
            Some(crate::tr!(cfg_rescan_list)),
            panel.installing.is_some(),
        );
        for (i, tool) in [Tool::Video, Tool::Gallery].into_iter().enumerate() {
            let y = 337 + i as i32 * 45;
            let name = tool.name();
            let installed = panel.tools.map(|status| status[i]);
            p.s.mark(
                R(b.x + 2, b.y + y + 11, 18, 18),
                if i == 0 {
                    Mark::Download
                } else {
                    Mark::Package
                },
                t.muted,
            );
            let action = b.end(y + 2, 134);
            let caption = R(b.x + 31, b.y + y + 20, action.0 - b.x - 43, 20);
            p.s.left(R(caption.0, b.y + y, caption.2, 22), name, 14, 600, t.ink);
            let (status, ink) = if let Some((current, progress)) = panel.installing
                && current == tool
            {
                (format!("{progress}%"), success(c.light))
            } else if installed == Some(true) {
                (crate::tr!(dl_system_path).into(), success(c.light))
            } else if installed == Some(false) {
                (crate::tr!(dl_not_installed).into(), t.muted)
            } else {
                ("…".into(), t.dim)
            };
            let pt = if p.s.text_width(&status, 12, 500) <= caption.2 {
                12
            } else {
                11
            };
            p.s.left(caption, &status, pt, 500, ink);
            if let Some((current, progress)) = panel.installing
                && current == tool
            {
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
                p.head_icon(b.end(y + 2, 34), a(D::StopInstall(tool)), Mark::Close, 17);
            } else if installed == Some(true) {
                p.s.mark(R(b.x + b.w - 26, b.y + y + 11, 18, 18), Mark::Done, ink);
            } else if installed.is_some() {
                if panel.installing.is_some() {
                    continue;
                }
                let retry = panel.tool_error.is_some_and(|(item, _)| item == tool);
                let label = if retry {
                    crate::tr!(setup_retry)
                } else {
                    crate::tr!(setup_install)
                };
                p.button(action, a(D::Install(tool)), t.surface, 18);
                p.s.center(action, label, fitted(p.s, label, 134, 13), 600, t.ink)
            }
        }
        p.rule(b.x, b.y + 427, b.w);
        let history = R(b.x, b.y + 442, b.w, 48);
        p.button(history, Action::Detail(Detail::History), t.surface, 15);
        p.s.mark(R(b.x + 14, history.1 + 15, 18, 18), Mark::Clock, t.ink);
        p.s.left(
            R(b.x + 44, history.1, b.w - 84, 48),
            crate::tr!(dl_history),
            14,
            600,
            t.ink,
        );
        p.s.mark(
            R(b.x + b.w - 32, history.1 + 15, 18, 18),
            Mark::Right,
            t.muted,
        );
        if self.status.is_empty() {
            let error = self
                .download
                .error
                .or_else(|| panel.tool_error.map(|(_, e)| e));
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
            let tone = match (item.result, item.presence) {
                (Outcome::Failed, _) => t.warning,
                (Outcome::Saved, Some(Presence::Present)) => success(self.cfg.light),
                _ => t.dim,
            };
            let ext = item
                .name
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_uppercase())
                .filter(|s| s.len() <= 5);
            let tile = R(b.x, y + 10, 40, 40);
            p.s.fill(tile, 12, blend(t.surface, tone, 0.12));
            if let Some(ext) = ext {
                p.s.center(tile, &ext, 11, 700, tone)
            } else {
                p.s.mark(tile.inset(11), Mark::Download, tone)
            }
            let name = if item.name.is_empty() {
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
                if folder::can_open(path) {
                    p.head_icon(
                        R(b.x + b.w - 75, y + 13, 34, 34),
                        a(D::OpenSaved(item.id)),
                        Mark::Open,
                        18,
                    );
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
    fn both_download_tools_keep_a_readable_status_beside_install_actions() {
        use crate::i18n::{self, Language};
        let previous = i18n::language();
        let mut ui = Ui::demo(1_798_538_400);
        for language in Language::ALL {
            i18n::set_language(language);
            for dpi in [96, 144, 192] {
                for light in [false, true] {
                    ui.cfg.light = light;
                    for width in [310, 464] {
                        for (tools, installing, error) in [
                            (Some([false; 2]), None, None),
                            (Some([true; 2]), None, None),
                            (None, None, None),
                            (Some([false; 2]), Some((Tool::Video, 0)), None),
                            (Some([false; 2]), Some((Tool::Gallery, 100)), None),
                            (
                                Some([false; 2]),
                                None,
                                Some((Tool::Video, crate::download::Error::Network)),
                            ),
                        ] {
                            ui.download_panel.tools = tools;
                            ui.download_panel.installing = installing;
                            ui.download_panel.tool_error = error;
                            let mut s = Surface::new(width, 550, dpi).unwrap();
                            s.overflow = Some(Vec::new());
                            let mut p = Paint {
                                s: &mut s,
                                t: window_theme(light),
                                hits: Hits::default(),
                                slide: None,
                                hover: None,
                                device: None,
                                now: 1_798_538_400,
                            };
                            ui.download_options(
                                &mut p,
                                Body {
                                    x: 0,
                                    y: 36,
                                    w: width,
                                },
                            );
                            let hits = p.hits;
                            s.finish();
                            for (i, tool) in [Tool::Video, Tool::Gallery].into_iter().enumerate() {
                                let area = R(31, 364 + i as i32 * 45, 130, 13).scaled(dpi);
                                let visible = s
                                    .pixels()
                                    .chunks_exact(s.size().0)
                                    .skip(area.top as usize)
                                    .take((area.bottom - area.top) as usize)
                                    .flat_map(|line| &line[area.left as usize..area.right as usize])
                                    .filter(|&&pixel| pixel != 0)
                                    .count();
                                assert!(
                                    visible > 12,
                                    "status missing {language:?} {dpi} {width} {tool:?} tools={tools:?} installing={installing:?}"
                                );
                                let button = hits
                                    .0
                                    .iter()
                                    .find(|(_, action)| *action == a(D::Install(tool)));
                                assert_eq!(
                                    button.is_some(),
                                    tools.is_some_and(|s| !s[i]) && installing.is_none()
                                );
                                if let Some((r, action)) = button {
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
                                assert_eq!(
                                    cancel.is_some(),
                                    installing.is_some_and(|(current, _)| current == tool)
                                );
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
                                    .all(|(r, _, _)| r.1 < 337 || r.1 >= 427),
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
            ui.download_panel.installing = Some((Tool::Gallery, 40));
            let hit = hit_targets(&ui, dpi);
            assert!(hit.contains(&a(D::StopInstall(Tool::Gallery))));
            assert!(
                !hit.iter()
                    .any(|a| matches!(a, Action::Download(D::Install(_))))
            );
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
