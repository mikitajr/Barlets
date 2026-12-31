//! Media gestures use the revision painted on the track. Changing sessions or
//! losing capture cancels the gesture without sending a command to the new item.
use super::*;
use barlets::{
    canvas::{R, dip},
    media::Transport,
};
pub(super) const T_PLAYHEAD: usize = 10;

pub(super) fn same_target(
    ui: &Ui,
    track: &barlets::media::Track,
    next: Option<barlets::media::Timeline>,
) -> bool {
    let old = &ui.track;
    track.seekable
        && old.revision == track.revision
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
    fn new_art_and_progress_keep_capture_but_a_different_seek_range_does_not() {
        let ui = Ui::demo(1000);
        let mut next = ui.track.clone();
        next.cover = None;
        next.playing = false;
        let mut line = ui.timeline.unwrap();
        line.at_ms += 500;
        assert!(same_target(&ui, &next, Some(line)));
        assert!(!same_target(&ui, &next, None));
        for change in 0..4 {
            let mut t = next.clone();
            let mut v = line;
            match change {
                0 => t.revision += 1,
                1 => v.total_ms += 1000,
                2 => v.seek = None,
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
    pub(super) fn playback_clock(&mut self) {
        unsafe {
            KillTimer(self.control.raw, T_PLAYHEAD);
        }
        let card = self.page == Some(Page::Media);
        let now = chrono::Utc::now().timestamp_millis();
        self.ui.clock_ms = now;
        let mini = self.glance.player().and_then(|id| self.ui.player_by_id(id));
        let mut visible = card || mini.is_some();
        let mut delay = None;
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
        if let Some((track, Some(line))) = mini
            && track.playing
            && line.rate_milli > 0
            && line.elapsed(now, true) < line.total_ms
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
        if self.mode.demo {
            self.ui.timeline = Some(barlets::media::Timeline {
                at_ms: pos,
                updated_ms: self.ui.clock_ms,
                ..line
            });
            self.playback_clock();
        } else if !self.mode.isolated()
            && let Some(media) = &self.media
        {
            media.control(revision, Transport::Seek(pos, total));
        }
        self.fly.repaint();
    }
    pub(super) fn seek_keys(&mut self, key: u16) -> bool {
        let Some(Action::Seek(revision)) = self.fly.focus else {
            return false;
        };
        let Some(line) = self.ui.timeline else {
            return false;
        };
        let elapsed = line.elapsed(self.ui.clock_ms, self.ui.track.playing);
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
            WM_CANCELMODE | WM_CAPTURECHANGED => self.cancel_scrub(),
            _ => return false,
        }
        self.fly.repaint();
        true
    }
}
