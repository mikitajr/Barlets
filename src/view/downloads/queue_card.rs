//! The draft, live preview and waiting rows occupy independent compact bands.
use super::*;
impl Ui {
    fn queue_compact(&self) -> bool {
        self.max_height > 0 && self.max_height < 650
    }
    fn live_height(&self) -> i32 {
        if self.queue_compact() { 100 } else { 140 }
    }
    fn failure_height(&self) -> i32 {
        if self.queue_compact() { 48 } else { 80 }
    }
    pub fn download_queue_rows(&self) -> usize {
        if self.max_height <= 0 {
            return 3;
        }
        let failure = if self.download_panel.queue.failure().is_some() {
            self.failure_height()
        } else {
            0
        };
        ((self.max_height - self.queue_offset() - failure - 50) / 48).clamp(1, 3) as usize
    }
    fn composer_bottom(&self) -> i32 {
        if self.queue_compact() {
            return 202 + i32::from(self.download_panel.composer_error.is_some()) * 28;
        }
        239 + i32::from(self.download_panel.composer.has_quality()) * 40
            + i32::from(self.download_panel.composer_error.is_some()) * 28
    }
    fn queue_offset(&self) -> i32 {
        self.composer_bottom()
            + if self.download.stage.active() || self.download.stage == Stage::Done {
                self.live_height()
            } else {
                0
            }
    }
    pub(crate) fn download_height(&self) -> i32 {
        let pending = self.download_panel.queue.pending().len();
        self.queue_offset()
            + if pending > 0 {
                38 + pending.min(self.download_queue_rows()) as i32 * 48
            } else {
                0
            }
            + if self.download_panel.queue.failure().is_some() {
                self.failure_height()
            } else {
                0
            }
            + 12
    }
    pub(in crate::view) fn download_card(&self, p: &mut Paint) {
        let t = p.t;
        let panel = &self.download_panel;
        p.header(crate::tr!(dl_title));
        p.head_icon(
            R(242, 9, 33, 32),
            Action::Detail(Detail::History),
            Mark::Clock,
            18,
        );
        p.rule(18, 49, 320);
        self.link_field(p);
        let quality = panel.composer.has_quality();
        if self.queue_compact() {
            let fw = if quality { 126 } else { 216 };
            p.bare(R(18, 116, fw, 32), a(D::Choose));
            p.s.mark(R(22, 124, 17, 17), Mark::Folder, t.dim);
            p.s.left(
                R(48, 116, fw - 34, 32),
                &self.download_folder_name(),
                12,
                550,
                t.muted,
            );
            let collection = if self.cfg.download_all {
                crate::tr!(queue_collection)
            } else {
                crate::tr!(queue_single)
            };
            button(
                p,
                R(24 + fw, 116, 98, 32),
                D::Collection(!self.cfg.download_all),
                collection,
                false,
                true,
            );
            if quality {
                let values = download::Quality::ALL;
                let index = values
                    .iter()
                    .position(|v| *v == self.cfg.download_quality)
                    .unwrap_or(1);
                button(
                    p,
                    R(252, 116, 86, 32),
                    D::Quality(values[(index + 1) % values.len()]),
                    self.cfg.download_quality.label(),
                    false,
                    true,
                );
            }
        } else {
            let folder = R(18, 116, 320, 32);
            p.bare(folder, a(D::Choose));
            p.s.mark(R(22, 124, 17, 17), Mark::Folder, t.dim);
            p.s.left(
                R(48, 116, 255, 32),
                &self.download_folder_name(),
                13,
                550,
                t.muted,
            );
            p.s.mark(R(314, 125, 14, 14), Mark::Right, t.dim);
            for (index, (all, label)) in [
                (false, crate::tr!(queue_single)),
                (true, crate::tr!(queue_collection)),
            ]
            .into_iter()
            .enumerate()
            {
                let r = R(18 + index as i32 * 164, 153, 156, 30);
                let selected = self.cfg.download_all == all;
                p.button(
                    r,
                    a(D::Collection(all)),
                    if selected { t.raised } else { t.surface },
                    15,
                );
                p.s.center(
                    r,
                    label,
                    fitted(p.s, label, r.2, 12),
                    if selected { 650 } else { 500 },
                    if selected { t.ink } else { t.muted },
                );
            }
            if quality {
                let count = download::Quality::ALL.len() as i32;
                let width = (320 - (count - 1) * 4) / count;
                for (index, value) in download::Quality::ALL.into_iter().enumerate() {
                    let r = R(18 + index as i32 * (width + 4), 191, width, 30);
                    let selected = self.cfg.download_quality == value;
                    p.button(
                        r,
                        a(D::Quality(value)),
                        if selected { t.accent } else { t.surface },
                        15,
                    );
                    p.s.center(
                        r,
                        value.label(),
                        fitted(p.s, value.label(), r.2, 12),
                        600,
                        if selected { t.contrast } else { t.muted },
                    );
                }
            }
        }
        let submit_y = if self.queue_compact() {
            156
        } else {
            193 + i32::from(quality) * 40
        };
        let submit = R(18, submit_y, 320, 36);
        let label = if panel.queue.full() {
            crate::tr!(queue_full)
        } else if panel.queue.busy() || panel.jobs.busy() {
            crate::tr!(queue_add)
        } else {
            crate::tr!(dl_save)
        };
        button(
            p,
            submit,
            D::Start,
            label,
            true,
            !self.download.folder_busy && !panel.composer.value().is_empty() && !panel.queue.full(),
        );
        if let Some(error) = panel.composer_error {
            let label = if error == download::Error::Busy && panel.queue.full() {
                crate::tr!(queue_full)
            } else {
                error.message()
            };
            p.s.left(
                R(21, submit_y + 39, 316, 26),
                label,
                fitted(p.s, label, 316, 12),
                550,
                t.warning,
            );
        }
        if self.download.stage.active() || self.download.stage == Stage::Done {
            self.queue_transfer(p, self.composer_bottom());
        }
        let mut y = self.queue_offset();
        let pending = panel.queue.pending();
        if !pending.is_empty() {
            p.rule(18, y, 320);
            p.s.left(
                R(18, y + 4, 176, 30),
                &crate::tr!(queue_count, count = pending.len()),
                13,
                600,
                t.muted,
            );
            let rows = self.download_queue_rows();
            let pages = pending.len().div_ceil(rows);
            let page = panel.queue_page.min(pages - 1);
            if pages > 1 {
                if page > 0 {
                    p.head_icon(
                        R(218, y + 2, 32, 32),
                        a(D::QueuePage(page - 1)),
                        Mark::Left,
                        16,
                    );
                }
                p.s.center(
                    R(251, y + 2, 50, 32),
                    &format!("{}/{}", page + 1, pages),
                    11,
                    550,
                    t.dim,
                );
                if page + 1 < pages {
                    p.head_icon(
                        R(306, y + 2, 32, 32),
                        a(D::QueuePage(page + 1)),
                        Mark::Right,
                        16,
                    );
                }
            }
            y += 38;
            for (row, job) in pending.iter().skip(page * rows).take(rows).enumerate() {
                let top = y + row as i32 * 48;
                let index = page * rows + row;
                p.s.fill(R(18, top, 320, 44), 12, t.surface);
                let title = if self.cfg.private_view() {
                    crate::tr!(queue_private)
                } else {
                    job.title.as_str()
                };
                p.s.left(R(28, top + 2, 190, 22), title, 12, 550, t.ink);
                let choice = if job.request.collection {
                    crate::tr!(queue_collection)
                } else {
                    crate::tr!(queue_single)
                };
                let caption = if job.has_quality {
                    format!("{}   {}", job.request.quality.label(), choice)
                } else {
                    choice.into()
                };
                p.s.left(R(28, top + 24, 190, 17), &caption, 11, 500, t.dim);
                for (earlier, x, enabled, label) in [
                    (true, 222, index > 0, "↑"),
                    (false, 258, index + 1 < pending.len(), "↓"),
                ] {
                    let r = R(x, top + 6, 32, 32);
                    if enabled {
                        p.button(r, a(D::MoveQueued(job.id, earlier)), t.raised, 16);
                    }
                    p.s.center(r, label, 15, 600, if enabled { t.ink } else { t.dim });
                }
                p.head_icon(
                    R(300, top + 6, 32, 32),
                    a(D::CancelQueued(job.id)),
                    Mark::Close,
                    14,
                );
            }
            y += pending.len().min(rows) as i32 * 48;
        }
        if let Some(failure) = panel.queue.failure() {
            p.rule(18, y + 3, 320);
            let title = if self.cfg.private_view() {
                crate::tr!(queue_private)
            } else {
                &failure.job.title
            };
            let compact = self.queue_compact();
            let more = panel.queue.failure_count() - 1;
            let separator = if compact { 201 } else { 302 };
            if more > 0 {
                let area = R(separator - 59, y + 8, 54, 32);
                p.button(area, a(D::NextFailure(failure.job.id)), t.surface, 14);
                p.s.center(area, &format!("+{more}  ›"), 12, 600, t.ink);
            }
            let width = separator - 24 - if more > 0 { 59 } else { 0 };
            p.s.left(
                R(20, y + if compact { 5 } else { 10 }, width, 22),
                title,
                12,
                550,
                t.muted,
            );
            if compact {
                let error = failure.error.message();
                let area = R(20, y + 24, width, 21);
                p.s.left(area, error, fitted(p.s, error, width, 11), 500, t.warning);
                button(
                    p,
                    R(202, y + 9, 94, 32),
                    D::RetryJob(failure.job.id),
                    crate::tr!(setup_retry),
                    false,
                    !panel.queue.full(),
                );
                p.head_icon(
                    R(304, y + 9, 32, 32),
                    a(D::DismissJob(failure.job.id)),
                    Mark::Close,
                    14,
                );
                if failure.error == download::Error::EngineMissing {
                    p.bare(R(20, y + 5, width, 40), a(D::Tools));
                }
                return;
            }
            p.head_icon(
                R(302, y + 8, 32, 32),
                a(D::DismissJob(failure.job.id)),
                Mark::Close,
                14,
            );
            p.s.left(
                R(20, y + 46, 198, 28),
                failure.error.message(),
                fitted(p.s, failure.error.message(), 198, 11),
                500,
                t.warning,
            );
            button(
                p,
                R(226, y + 44, 112, 32),
                D::RetryJob(failure.job.id),
                crate::tr!(setup_retry),
                false,
                !panel.queue.full(),
            );
            if failure.error == download::Error::EngineMissing {
                p.bare(R(20, y + 46, 198, 28), a(D::Tools));
            }
        }
    }
    /// A compact live preview leaves the composer available throughout a job.
    fn queue_transfer(&self, p: &mut Paint, y: i32) {
        let d = &self.download;
        let t = p.t;
        let private = self.cfg.private_view();
        let done = d.stage == Stage::Done;
        let paused = d.stage == Stage::Paused;
        let tone = if paused || matches!(d.stage, Stage::Stopping | Stage::Resolving) {
            t.muted
        } else {
            progress_color(self.cfg.light)
        };
        p.rule(18, y, 320);
        let art = R(18, y + 10, 44, 44);
        if !private && let Some(cover) = &d.cover {
            p.s.art(art, cover);
        } else {
            p.s.fill(art, 12, blend(t.surface, tone, 0.12));
            p.s.mark(
                art.inset(12),
                if done { Mark::Done } else { Mark::Download },
                tone,
            );
        }
        let status = transfer_status(d);
        p.s.left(
            R(72, y + 7, if self.queue_compact() { 178 } else { 190 }, 23),
            &status,
            12,
            600,
            tone,
        );
        if !self.queue_compact()
            && let Some(fraction) = d.progress.fraction
        {
            p.s.right(
                R(270, y + 7, 68, 23),
                &format!("{}%", (fraction.clamp(0., 1.) * 100.).floor() as u8),
                15,
                650,
                t.ink,
            );
        }
        let title = if private {
            crate::tr!(queue_private)
        } else if !d.name.is_empty() {
            &d.name
        } else {
            self.download_panel
                .queue
                .active()
                .map_or_else(|| crate::tr!(dl_title), |job| job.title.as_str())
        };
        p.s.left(
            R(72, y + if self.queue_compact() { 38 } else { 31 }, 266, 25),
            title,
            13,
            600,
            t.ink,
        );
        let bar = R(18, y + 64, 320, 5);
        p.s.fill(bar, 3, t.raised);
        if let Some(f) = d.progress.fraction {
            p.s.fill(
                R(
                    bar.0,
                    bar.1,
                    ((bar.2 as f32 * f.clamp(0., 1.)) as i32).clamp(0, bar.2),
                    5,
                ),
                3,
                tone,
            );
        }
        let amount = match d.progress.total {
            Some(total) => format!("{} / {}", bytes(d.progress.bytes), bytes(total)),
            None if d.progress.bytes > 0 => bytes(d.progress.bytes),
            _ => crate::tr!(dl_size_unknown).into(),
        };
        p.s.left(R(18, y + 73, 158, 20), &amount, 11, 500, t.dim);
        if d.stage == Stage::Receiving && d.progress.rate > 0 {
            let rate = crate::tr!(dl_speed, rate = bytes(d.progress.rate));
            p.s.right(R(180, y + 73, 158, 20), &rate, 11, 500, t.muted);
        } else if let Some(job) = self.download_panel.queue.active()
            && job.has_quality
        {
            p.s.right(
                R(180, y + 73, 158, 20),
                job.request.quality.label(),
                11,
                550,
                t.muted,
            );
        }
        if self.queue_compact() {
            if done {
                if d.file.is_some() {
                    p.head_icon(R(258, y + 7, 34, 32), a(D::Reveal), Mark::Folder, 17);
                }
                if d.file.as_deref().is_some_and(download::folder::can_open) {
                    p.head_icon(R(302, y + 7, 34, 32), a(D::OpenFile), Mark::Open, 17);
                }
            } else if let Some(job) = self.download_panel.queue.active() {
                let pause = R(258, y + 7, 34, 32);
                if matches!(d.stage, Stage::Receiving | Stage::Paused) {
                    p.button(pause, a(D::PauseJob(job.id)), t.raised, 16);
                    p.transport_glyph(pause, Transport::Toggle, !paused, t.ink);
                }
                if d.stage != Stage::Stopping {
                    p.head_icon(
                        R(302, y + 7, 34, 32),
                        a(D::StopJob(job.id)),
                        Mark::Close,
                        15,
                    );
                }
            }
            return;
        }
        if done {
            button(
                p,
                R(18, y + 101, 154, 32),
                D::Reveal,
                crate::tr!(dl_show),
                false,
                d.file.is_some(),
            );
            button(
                p,
                R(180, y + 101, 158, 32),
                D::OpenFile,
                crate::tr!(dl_open),
                true,
                d.file.as_deref().is_some_and(download::folder::can_open),
            );
        } else if let Some(job) = self.download_panel.queue.active() {
            button(
                p,
                R(18, y + 101, 154, 32),
                D::StopJob(job.id),
                crate::tr!(cfg_cancel),
                false,
                d.stage != Stage::Stopping,
            );
            button(
                p,
                R(180, y + 101, 158, 32),
                D::PauseJob(job.id),
                if paused {
                    crate::tr!(dl_resume)
                } else {
                    crate::tr!(dl_pause)
                },
                true,
                matches!(d.stage, Stage::Paused | Stage::Receiving),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{Quality, queue::Request};
    const NOW: i64 = 1_798_538_400;
    fn request(n: usize) -> Request {
        Request {
            url: format!("https://example.org/{n}.mp4"),
            quality: Quality::FullHd,
            ..Default::default()
        }
    }
    fn prepared() -> Ui {
        let mut ui = Ui::default();
        ui.download_panel
            .composer
            .replace("https://www.youtube.com/watch?v=fixture0001");
        let failed = ui.download_panel.queue.enqueue(request(0)).unwrap();
        ui.download_panel.queue.begin();
        ui.download_panel
            .queue
            .finish(failed, Some(download::Error::Network), None);
        for n in 1..=8 {
            ui.download_panel.queue.enqueue(request(n)).unwrap();
        }
        let active = ui.download_panel.queue.begin().unwrap();
        ui.download.link.replace(&active.request.url);
        ui.download.begin();
        ui.download.accept(
            download::Event::Item {
                name: "Private recording.mp4".into(),
                size: Some(3000),
                index: 1,
                count: 1,
            },
            true,
        );
        ui.download.progress.fraction = Some(0.25);
        ui.download.progress.bytes = 750;
        ui.download.progress.total = Some(3000);
        ui.download_panel.composer_error = Some(download::Error::Invalid);
        ui
    }
    fn render(ui: &Ui, dpi: u32) -> (Vec<u32>, Hits) {
        let (w, h) = ui.size(Some(Page::Downloads));
        let mut surface = Surface::new(w, h, dpi).unwrap();
        let hits = ui.draw(&mut surface, Some(Page::Downloads), NOW, None);
        surface.finish();
        for (i, &(r, action)) in hits.0.iter().enumerate() {
            assert!(
                r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h,
                "{action:?} {r:?}: {w} {h}"
            );
            assert_eq!(hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(action));
            for &(other, _) in &hits.0[..i] {
                assert!(
                    r.0 + r.2 <= other.0
                        || other.0 + other.2 <= r.0
                        || r.1 + r.3 <= other.1
                        || other.1 + other.3 <= r.1,
                    "{r:?} {other:?}"
                );
            }
        }
        (surface.pixels().to_vec(), hits)
    }
    #[test]
    fn composer_and_stable_queue_controls_fit_both_themes_and_short_screens() {
        let mut ui = prepared();
        let active = ui.download_panel.queue.active().unwrap().id;
        let pending = ui.download_panel.queue.pending()[0].id;
        for height in [0, 480, 550, 649, 720, 900] {
            ui.max_height = height;
            for light in [false, true] {
                ui.cfg.light = light;
                for dpi in [96, 144, 192] {
                    let (_, hits) = render(&ui, dpi);
                    assert!(hits.contains(a(D::Field)));
                    assert!(hits.contains(a(D::Start)));
                    assert!(hits.contains(a(D::PauseJob(active))));
                    assert!(hits.contains(a(D::StopJob(active))));
                    assert!(hits.contains(a(D::CancelQueued(pending))));
                    assert!(!hits.contains(a(D::MoveQueued(pending, true))));
                    assert!(hits.contains(a(D::MoveQueued(pending, false))));
                    let qualities = hits
                        .0
                        .iter()
                        .filter(|(_, action)| matches!(action, Action::Download(D::Quality(_))))
                        .count();
                    assert_eq!(
                        qualities,
                        if height > 0 && height < 650 {
                            1
                        } else {
                            Quality::ALL.len()
                        }
                    );
                    if height > 0 {
                        assert!(
                            ui.download_height() <= height,
                            "{height}: {}",
                            ui.download_height()
                        );
                    }
                }
            }
        }
        ui.download_panel.queue_page = usize::MAX;
        render(&ui, 144);
    }
    #[test]
    fn multiple_failed_jobs_keep_visible_separate_controls() {
        let mut ui = prepared();
        let current = ui.download_panel.queue.active().unwrap().id;
        ui.download_panel
            .queue
            .finish(current, Some(download::Error::Blocked), None);
        let id = ui.download_panel.queue.failure().unwrap().job.id;
        for height in [480, 650, 800] {
            ui.max_height = height;
            let (_, hits) = render(&ui, 144);
            for command in [D::RetryJob(id), D::DismissJob(id), D::NextFailure(id)] {
                assert!(hits.contains(a(command)));
            }
            assert!(ui.download_height() <= height);
        }
    }
    #[test]
    fn unsupported_links_hide_quality_and_active_events_preserve_the_draft() {
        let mut ui = prepared();
        ui.download_panel.composer.all();
        ui.download_panel
            .composer
            .replace("https://example.org/archive.zip");
        let draft = ui.download_panel.composer.value().to_owned();
        ui.download.accept(
            download::Event::Progress(download::Progress {
                bytes: 2000,
                ..Default::default()
            }),
            false,
        );
        ui.download.accept(
            download::Event::Finished(Err(download::Error::Network)),
            false,
        );
        assert_eq!(ui.download_panel.composer.value(), draft);
        let (_, hits) = render(&ui, 96);
        assert!(
            !hits
                .0
                .iter()
                .any(|(_, action)| matches!(action, Action::Download(D::Quality(_))))
        );
        assert!(hits.contains(a(D::Start)));
    }
    #[test]
    fn recording_hides_draft_active_and_waiting_contents_without_removing_controls() {
        let mut ui = prepared();
        ui.cfg.switch_profile(crate::workspaces::Profile::Recording);
        let (before, hits) = render(&ui, 96);
        assert!(hits.contains(a(D::Field)));
        let active = ui.download_panel.queue.active().unwrap().id;
        assert!(hits.contains(a(D::PauseJob(active))));
        ui.download.name = "A different private title.mp4".into();
        ui.download.link.all();
        ui.download.link.replace("https://example.net/private");
        ui.download.cover = Some(std::sync::Arc::new(vec![255; 80 * 80 * 4]));
        ui.download_panel.composer.all();
        ui.download_panel
            .composer
            .replace("https://www.youtube.com/watch?v=private0002");
        let pending = ui.download_panel.queue.pending()[0].id;
        ui.download_panel.queue.cancel(pending);
        ui.download_panel
            .queue
            .enqueue(Request {
                url: "https://example.net/another-private.mp4".into(),
                ..Default::default()
            })
            .unwrap();
        let (after, _) = render(&ui, 96);
        assert_eq!(before, after);
    }
}
