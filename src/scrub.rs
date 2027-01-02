//! Media gestures use the revision painted on the track. Changing sessions or
//! losing capture cancels the gesture without sending a command to the new item.
use super::*;
use barlets::{
    canvas::{R, dip},
    media::{Timeline, Transport},
};
use std::time::{Duration, Instant};
pub(super) const T_PLAYHEAD: usize = 10;

const WHEEL_QUIET: Duration = Duration::from_millis(70);
const WHEEL_MAX_WAIT: Duration = Duration::from_millis(140);
const SEEK_WAIT: Duration = Duration::from_millis(1800);

/// A separate lane for each displayed session. The optimistic timeline is
/// independent of delayed samples and of the card's selected player.
#[derive(Default)]
pub(super) struct WheelSeeks(Vec<WheelSeek>);

struct WheelSeek {
    session: u64,
    revision: u64,
    item: u64,
    target: Timeline,
    remainder: i32,
    last_input: Instant,
    first_input: Instant,
    due: Option<Instant>,
    issued: Option<Instant>,
    checked: bool,
}

impl WheelSeek {
    fn valid(&self, track: &barlets::media::Track, line: Option<Timeline>) -> bool {
        track.seekable
            && track.source.is_some()
            && self.session == track.session_id
            && self.revision == track.revision
            && self.item == track.item_id
            && line.is_some_and(|l| {
                l.total_ms == self.target.total_ms && l.seek.is_some() && l.seek == self.target.seek
            })
    }

    fn confirmed(&self, track: &barlets::media::Track, line: Timeline, wall: i64) -> bool {
        self.due.is_none()
            && self.issued.is_some()
            && line.updated_ms >= self.target.updated_ms
            && line
                .elapsed(wall, track.playing)
                .abs_diff(self.target.elapsed(wall, track.playing))
                <= 500
    }
}

impl WheelSeeks {
    fn queue(
        &mut self,
        track: &barlets::media::Track,
        line: Option<Timeline>,
        delta: i16,
        wall: i64,
        now: Instant,
    ) -> bool {
        let Some(line) =
            line.filter(|l| track.seekable && track.source.is_some() && l.seek.is_some())
        else {
            self.0.retain(|p| p.session != track.session_id);
            return false;
        };
        self.0.retain(|p| {
            p.session != track.session_id
                || (p.valid(track, Some(line))
                    && now.saturating_duration_since(p.last_input) < SEEK_WAIT)
        });
        let i = self
            .0
            .iter()
            .position(|p| p.session == track.session_id)
            .unwrap_or_else(|| {
                self.0.push(WheelSeek {
                    session: track.session_id,
                    revision: track.revision,
                    item: track.item_id,
                    target: line,
                    remainder: 0,
                    last_input: now,
                    first_input: now,
                    due: None,
                    issued: None,
                    checked: false,
                });
                self.0.len() - 1
            });
        let p = &mut self.0[i];
        if now.saturating_duration_since(p.last_input) >= Duration::from_millis(500) {
            p.remainder = 0;
        }
        p.last_input = now;
        let total = p.remainder + i32::from(delta);
        p.remainder = total % 120;
        let amount = i64::from(total / 120) * 5000;
        if amount == 0 {
            return false;
        }
        let base = p.target.elapsed(wall, track.playing);
        let at_ms = line.clamp_position(base.saturating_add(amount)).unwrap();
        if at_ms == base {
            return false;
        }
        if p.due.is_none() {
            p.first_input = now;
        }
        p.target = Timeline {
            at_ms,
            updated_ms: wall,
            ..line
        };
        p.due = Some((now + WHEEL_QUIET).min(p.first_input + WHEEL_MAX_WAIT));
        p.checked = false;
        true
    }

    fn reject(&mut self, revision: u64, issued: Option<Instant>) -> bool {
        let before = self.0.len();
        self.0.retain(|p| {
            !(p.revision == revision
                && p.due.is_none()
                && issued.is_none_or(|stamp| p.issued == Some(stamp)))
        });
        self.0.len() != before
    }

    fn holding(&self, revision: u64) -> bool {
        self.0
            .iter()
            .any(|p| p.revision == revision && p.last_input.elapsed() < SEEK_WAIT)
    }
}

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
    fn wheel_bursts_coalesce_and_accumulate_from_the_latest_target() {
        let mut ui = Ui::demo(1000);
        ui.track.playing = false;
        let start = Instant::now();
        let wall = ui.clock_ms;
        let mut seeks = WheelSeeks::default();
        assert!(!seeks.queue(&ui.track, ui.timeline, 60, wall, start));
        assert!(seeks.queue(&ui.track, ui.timeline, 60, wall, start));
        assert_eq!(seeks.0[0].target.at_ms, 111_000);
        for ms in [20, 40, 60, 80, 100, 120] {
            assert!(seeks.queue(
                &ui.track,
                ui.timeline,
                120,
                wall,
                start + Duration::from_millis(ms)
            ));
        }
        assert_eq!(seeks.0.len(), 1);
        assert_eq!(seeks.0[0].target.at_ms, 141_000);
        assert_eq!(seeks.0[0].due, Some(start + WHEEL_MAX_WAIT));
        // A pre-seek sample and an acknowledgement for an earlier target
        // cannot undo the last intent, including a reverse wheel burst.
        let stale = ui.timeline.unwrap();
        assert!(!seeks.0[0].confirmed(&ui.track, stale, wall));
        assert!(seeks.queue(
            &ui.track,
            Some(stale),
            -240,
            wall,
            start + Duration::from_millis(130)
        ));
        assert_eq!(seeks.0[0].target.at_ms, 131_000);
        seeks.0[0].due = None;
        seeks.0[0].issued = Some(start);
        assert!(!seeks.0[0].confirmed(&ui.track, stale, wall));
        assert!(seeks.0[0].confirmed(&ui.track, seeks.0[0].target, wall));
    }

    #[test]
    fn wheel_targets_are_clamped_and_cannot_cross_sessions_items_or_ranges() {
        let mut ui = Ui::demo(1000);
        ui.track.playing = false;
        let start = Instant::now();
        let mut seeks = WheelSeeks::default();
        assert!(seeks.queue(&ui.track, ui.timeline, i16::MAX, ui.clock_ms, start));
        assert_eq!(seeks.0[0].target.at_ms, 200_000);
        assert!(seeks.queue(&ui.track, ui.timeline, i16::MIN, ui.clock_ms, start));
        assert_eq!(seeks.0[0].target.at_ms, 0);
        for change in 0..5 {
            let mut track = ui.track.clone();
            let mut line = ui.timeline;
            match change {
                0 => track.session_id += 1,
                1 => track.revision += 1,
                2 => track.item_id += 1,
                3 => line.as_mut().unwrap().total_ms += 1,
                _ => line.as_mut().unwrap().seek = None,
            }
            assert!(!seeks.0[0].valid(&track, line));
        }
        let mut live = ui.timeline.unwrap();
        live.seek = None;
        assert!(!seeks.queue(&ui.track, Some(live), 120, ui.clock_ms, start));
        assert!(seeks.0.is_empty());
        assert!(!seeks.queue(&ui.track, None, 120, ui.clock_ms, start));
    }

    #[test]
    fn old_wheel_failures_cannot_clear_a_newer_or_still_queued_seek() {
        let ui = Ui::demo(1000);
        let start = Instant::now();
        let mut seeks = WheelSeeks::default();
        seeks.queue(&ui.track, ui.timeline, 120, ui.clock_ms, start);
        assert!(!seeks.reject(ui.track.revision, Some(start)));
        seeks.0[0].due = None;
        seeks.0[0].issued = Some(start + Duration::from_millis(80));
        assert!(!seeks.reject(ui.track.revision, Some(start)));
        assert!(seeks.reject(ui.track.revision, Some(start + Duration::from_millis(80))));
        assert!(seeks.0.is_empty());
    }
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
    /// A temporarily absent timeline during command feedback is not evidence
    /// that a seekable item became live. Preserve only the exact old revision.
    pub(super) fn preserve_seek_timelines(
        &self,
        songs: &mut [(barlets::media::Track, Option<Timeline>)],
    ) {
        for (track, line) in songs {
            if line.is_none()
                && track.seekable
                && self.holding_playhead(track.revision)
                && let Some((old, previous)) = self.ui.player_by_id(track.session_id)
                && old.revision == track.revision
                && old.item_id == track.item_id
            {
                *line = previous;
            }
        }
    }

    pub(super) fn wheel_seek_player(&mut self, session: u64, delta: i16) {
        let wall = chrono::Utc::now().timestamp_millis();
        let Some((track, line)) = self.ui.player_by_id(session) else {
            return;
        };
        let changed = self
            .player_audio
            .seeks
            .queue(track, line, delta, wall, Instant::now());
        if changed && self.ui.track.session_id == session {
            self.pending_seek = None;
            self.ui.preview_time = None;
        }
        self.playback_clock();
        self.repaint_progress();
    }

    /// Flush at most one latest target per lane after a short quiet interval.
    /// The existing one-shot playhead clock also bounds acknowledgement waits.
    fn wheel_seek_clock(&mut self) -> Option<u32> {
        let now = Instant::now();
        let wall = self.ui.clock_ms;
        let ui = &self.ui;
        let media = &self.media;
        let isolated = self.mode.isolated();
        let demo = self.mode.demo;
        let mut demos = Vec::new();
        let mut recheck = false;
        let mut delay: Option<u32> = None;
        self.player_audio.seeks.0.retain_mut(|p| {
            let Some((track, line)) = ui.player_by_id(p.session) else {
                return false;
            };
            if !ui.cfg.media
                || !p.valid(track, line)
                || now.saturating_duration_since(p.last_input) >= SEEK_WAIT
            {
                return false;
            }
            if p.confirmed(track, line.unwrap(), wall) {
                return false;
            }
            if p.due.is_some_and(|at| at <= now) {
                p.target.at_ms = p.target.elapsed(wall, track.playing);
                p.target.updated_ms = wall;
                p.due = None;
                if demo {
                    demos.push((p.revision, p.target));
                    return false;
                }
                p.issued = if isolated {
                    Some(now)
                } else {
                    media.as_ref().and_then(|m| {
                        m.control(
                            p.revision,
                            Transport::Seek(p.target.at_ms, p.target.total_ms),
                        )
                    })
                };
                if p.issued.is_none() {
                    return false;
                }
                p.checked = false;
            }
            let next = if let Some(at) = p.due {
                Some(at)
            } else if let Some(issued) = p.issued {
                if !p.checked && now.saturating_duration_since(issued) >= Duration::from_millis(460)
                {
                    p.checked = true;
                    recheck = true;
                }
                Some(if p.checked {
                    p.last_input + SEEK_WAIT
                } else {
                    issued + Duration::from_millis(460)
                })
            } else {
                None
            };
            if let Some(at) = next {
                let ms = at
                    .saturating_duration_since(now)
                    .as_millis()
                    .clamp(10, u32::MAX as u128) as u32;
                delay = Some(delay.map_or(ms, |d| d.min(ms)));
            }
            true
        });
        for (revision, target) in demos {
            self.ui.update_timeline(revision, Some(target));
        }
        if recheck && let Some(media) = &self.media {
            media.recheck_position();
        }
        let previews = self
            .player_audio
            .seeks
            .0
            .iter()
            .filter(|p| p.due.is_some() || p.issued.is_some())
            .map(|p| (p.session, p.revision, p.target))
            .collect();
        self.ui.set_player_seek_previews(previews);
        delay
    }

    pub(super) fn holding_playhead(&self, revision: u64) -> bool {
        self.player_audio.seeks.holding(revision)
            || (self.ui.track.revision == revision
                && (self.scrub.is_some()
                    || self.pending_seek.is_some_and(|s| {
                        s.revision == revision
                            && s.session == self.ui.track.session_id
                            && s.issued.elapsed() < Duration::from_millis(1800)
                    })))
    }

    pub(super) fn reject_seek(&mut self, revision: u64, issued: Option<Instant>) -> bool {
        if self.player_audio.seeks.reject(revision, issued) {
            self.playback_clock();
            self.repaint_progress();
            return true;
        }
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
        let wheel_delay = self.wheel_seek_clock();
        let mut visible = card || wheel_delay.is_some();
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
        if let Some(ms) = wheel_delay {
            delay = Some(delay.map_or(ms, |d| d.min(ms)));
        }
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
                let ms = 460 - age as u32;
                delay = Some(delay.map_or(ms, |d| d.min(ms)));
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
