//! Media gestures use the revision painted on the track. Changing sessions or
//! losing capture cancels the gesture without sending a command to the new item.
use super::*;
use barlets::{
    canvas::{R, dip},
    media::{Timeline, Transport},
};
use std::time::{Duration, Instant};
pub(super) const T_PLAYHEAD: usize = 10;

/// Windows may accept a seek before its timeline has changed. Keep the last
/// requested position separate from real samples, including for reverse seeks.
#[derive(Clone, Copy)]
pub(super) struct PendingSeek {
    revision: u64,
    session: u64,
    issued: Instant,
    target: Timeline,
    checked: bool,
}

impl PendingSeek {
    fn preview(self, ui: &Ui, age: Duration) -> Option<(i64, u32)> {
        let remaining = Duration::from_millis(1800).checked_sub(age)?;
        let line = ui.timeline?;
        if remaining.is_zero()
            || self.revision != ui.track.revision
            || self.session != ui.track.session_id
            || !ui.track.seekable
            || line.total_ms != self.target.total_ms
            || line.seek != self.target.seek
        {
            return None;
        }
        let position = self.target.elapsed(ui.clock_ms, ui.track.playing);
        // Ignore the immediate pre-seek sample and acknowledgements for
        // earlier targets. Some players round reported times to whole seconds.
        if line.updated_ms >= self.target.updated_ms
            && line
                .elapsed(ui.clock_ms, ui.track.playing)
                .abs_diff(position)
                <= 500
        {
            return None;
        }
        Some((position, remaining.as_millis().max(1) as u32))
    }
}

pub(super) fn same_target(
    ui: &Ui,
    track: &barlets::media::Track,
    next: Option<barlets::media::Timeline>,
) -> bool {
    let old = &ui.track;
    track.seekable
        && old.revision == track.revision
        && old.session_id == track.session_id
        && old.source.is_some()
        && old.source == track.source
        && old.title == track.title
        && old.artist == track.artist
        && matches!((ui.timeline,next),(Some(a),Some(b)) if a.total_ms==b.total_ms && a.seek.is_some() && a.seek==b.seek)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_time_follows_playback_only_until_confirmation_or_timeout() {
        let mut ui = Ui::demo(1000);
        let target = Timeline {
            at_ms: 50_000,
            ..ui.timeline.unwrap()
        };
        let mut pending = PendingSeek {
            revision: ui.track.revision,
            session: ui.track.session_id,
            issued: Instant::now(),
            target,
            checked: false,
        };
        ui.clock_ms = target.updated_ms + 650;
        let age = Duration::from_millis(650);
        assert_eq!(pending.preview(&ui, age).unwrap().0, 50_650);
        ui.track.playing = false;
        assert_eq!(pending.preview(&ui, age).unwrap().0, 50_000);
        assert_eq!(pending.preview(&ui, Duration::from_millis(1800)), None);
        pending.session += 1;
        assert_eq!(pending.preview(&ui, age), None);
        pending.session -= 1;
        ui.timeline = Some(Timeline {
            at_ms: 49_650,
            ..target
        });
        assert_eq!(pending.preview(&ui, age), None);
    }
    #[test]
    fn new_art_and_progress_keep_capture_but_a_different_seek_range_does_not() {
        let ui = Ui::demo(1000);
        let mut next = ui.track.clone();
        next.cover = None;
        next.playing = false;
        let mut line = ui.timeline.unwrap();
        line.at_ms += 500;
        assert!(same_target(&ui, &next, Some(line)));
        assert!(!same_target(&ui, &next, None));
        for change in 0..5 {
            let mut t = next.clone();
            let mut v = line;
            match change {
                0 => t.revision += 1,
                1 => v.total_ms += 1000,
                2 => v.seek = None,
                3 => t.session_id += 1,
                _ => t.seekable = false,
            }
            assert!(!same_target(&ui, &t, Some(v)));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Scrub {
    revision: u64,
    total: i64,
    bar: R,
}
impl Host {
    pub(super) fn holding_playhead(&self, revision: u64) -> bool {
        self.ui.track.revision == revision
            && (self.scrub.is_some()
                || self.pending_seek.is_some_and(|s| {
                    s.revision == revision
                        && s.session == self.ui.track.session_id
                        && s.issued.elapsed() < Duration::from_millis(1800)
                }))
    }

    pub(super) fn reject_seek(&mut self, revision: u64, issued: Option<Instant>) -> bool {
        if !self
            .pending_seek
            .is_some_and(|p| p.revision == revision && issued.is_none_or(|stamp| stamp == p.issued))
        {
            return false;
        }
        self.pending_seek = None;
        self.playback_clock();
        self.repaint_progress();
        true
    }
    fn repaint_progress(&self) {
        if self.page == Some(Page::Media) {
            self.fly.repaint();
        }
        if self.ui.cfg.media_progress {
            self.repaint_widget(Widget::Player);
        }
    }
    pub(super) fn playback_clock(&mut self) {
        unsafe {
            KillTimer(self.control.raw, T_PLAYHEAD);
        }
        let card = self.page == Some(Page::Media);
        let now = chrono::Utc::now().timestamp_millis();
        self.ui.clock_ms = now;
        let mut visible = card;
        let pending = self
            .pending_seek
            .and_then(|p| p.preview(&self.ui, p.issued.elapsed()));
        if pending.is_none() {
            self.pending_seek = None;
        }
        if self.scrub.is_none() {
            self.ui.preview_time = pending.map(|(position, _)| position);
        }
        // A paused player also needs a single wake-up if it never acknowledges.
        let mut delay = pending.map(|(_, ms)| ms);
        // A setter can succeed before Windows supplies a fresh position
        // and a paused player may never broadcast another event. Ask the
        // existing media worker once, only for an unacknowledged gesture.
        if card
            && let Some(request) = &mut self.pending_seek
            && !request.checked
        {
            let age = request.issued.elapsed().as_millis();
            if age >= 460 {
                request.checked = true;
                if let Some(media) = &self.media {
                    media.recheck_position();
                }
            } else {
                delay = Some(460 - age as u32);
            }
        }
        if self.ui.cfg.media_progress
            && let Some(exposure) = &self.exposure
        {
            for (row, shown) in self.slots.iter().zip(&exposure.exposed) {
                let player = &row[Widget::Player as usize];
                if *shown && player.visible() {
                    visible = true;
                    if let Some(ms) = self.ui.progress_delay(player.dock_width, now) {
                        delay = Some(delay.map_or(ms, |v: u32| v.min(ms)));
                    }
                }
            }
        }
        if let Some(media) = &mut self.media {
            media.show_timeline(visible);
        }
        if card
            && self.ui.track.playing
            && let Some(line) = self.ui.timeline
            && line.elapsed(now, true) < line.total_ms
            && line.rate_milli > 0
        {
            delay = Some(delay.unwrap_or(1000).min(1000));
        }
        if let Some(period) = delay {
            unsafe {
                SetTimer(self.control.raw, T_PLAYHEAD, period, None);
            }
        }
    }
    pub(super) fn cancel_scrub(&mut self) {
        self.ui.preview_time = None;
        if self.scrub.take().is_some() && unsafe { GetCapture() } == self.fly.raw {
            unsafe {
                ReleaseCapture();
            }
        }
    }
    fn seek_to(&mut self, revision: u64, total: i64, ms: i64) {
        if self.page != Some(Page::Media)
            || !self.ui.track.seekable
            || self.ui.track.revision != revision
        {
            return;
        }
        let Some(line) = self.ui.timeline.filter(|line| line.total_ms == total) else {
            return;
        };
        let Some(pos) = line.clamp_position(ms) else {
            return;
        };
        let target = Timeline {
            at_ms: pos,
            updated_ms: chrono::Utc::now().timestamp_millis(),
            ..line
        };
        if self.mode.demo {
            self.ui.update_timeline(revision, Some(target));
        } else if !self.mode.isolated() {
            let Some(issued) = self
                .media
                .as_ref()
                .and_then(|media| media.control(revision, Transport::Seek(pos, total)))
            else {
                self.message(barlets::tr!(app_media_unavailable));
                return;
            };
            self.pending_seek = Some(PendingSeek {
                revision,
                session: self.ui.track.session_id,
                issued,
                target,
                checked: false,
            });
        }
        self.playback_clock();
        self.repaint_progress();
    }
    pub(super) fn seek_keys(&mut self, key: u16) -> bool {
        let Some(Action::Seek(revision)) = self.fly.focus else {
            return false;
        };
        let Some(line) = self.ui.timeline else {
            return false;
        };
        let elapsed = self
            .ui
            .preview_time
            .unwrap_or_else(|| line.elapsed(self.ui.clock_ms, self.ui.track.playing));
        let at = match key {
            VK_LEFT => elapsed.saturating_sub(5000),
            VK_RIGHT => elapsed.saturating_add(5000),
            VK_HOME => 0,
            VK_END => line.total_ms,
            _ => return false,
        };
        self.seek_to(revision, line.total_ms, at);
        true
    }
    pub(super) fn scrub_event(&mut self, msg: u32, l: LPARAM) -> bool {
        if msg == WM_LBUTTONDOWN
            && let Some(Action::Seek(revision)) = self.fly.hit(l)
            && revision == self.ui.track.revision
            && let Some(line) = self.ui.timeline
            && let Some((r, _)) = self
                .fly
                .hits
                .0
                .iter()
                .find(|(_, a)| *a == Action::Seek(revision))
        {
            self.down = None;
            self.scrub = Some(Scrub {
                revision,
                total: line.total_ms,
                bar: *r,
            });
            self.fly.focus = Some(Action::Seek(revision));
            unsafe {
                SetCapture(self.fly.raw);
            }
        }
        let Some(gesture) = self.scrub else {
            return false;
        };
        match msg {
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
                let x = dip(l as i16 as i32, self.fly.dpi);
                let at = self
                    .ui
                    .timeline
                    .and_then(|t| t.at_x(x, gesture.bar.0, gesture.bar.2));
                self.ui.preview_time = at;
                if msg == WM_LBUTTONUP {
                    self.cancel_scrub();
                    if let Some(at) = at {
                        self.seek_to(gesture.revision, gesture.total, at);
                    }
                }
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                self.cancel_scrub();
                self.playback_clock();
            }
            _ => return false,
        }
        self.fly.repaint();
        true
    }
}
