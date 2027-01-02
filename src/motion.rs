//! One timer drives both visual effects. Foreground changes only invalidate the
//! exposure flag. The callback never queries or retains the foreground window.
use super::*;

pub(super) const VISIBILITY: u32 = WM_APP + 6;
pub(super) const T_EXPOSURE: usize = 9;
pub(super) const T_SELECTOR: usize = 12;
const STATUS: [Widget; 2] = [Widget::Battery, Widget::Limits];
const FADE_PERIOD: u32 = 16;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn traffic_visibility_forgets_disconnected_rates_and_repaints_only_exposed_screens() {
        let mut state = TrafficView::default();
        let mut changed = |shown: &[bool]| {
            let mut dirty = vec![];
            let reset = state.change(shown.len(), |i| shown[i], |i| dirty.push(i));
            (reset, dirty)
        };
        assert_eq!(changed(&[true, false]), (true, vec![0]));
        assert_eq!(changed(&[true, false]), (false, vec![]));
        assert_eq!(changed(&[true, true]), (false, vec![1]));
        assert_eq!(
            changed(&[true, false, false, true, true]),
            (false, vec![3, 4])
        );
        assert_eq!(changed(&[true]), (false, vec![]));
        assert_eq!(changed(&[]), (true, vec![]));
        assert_eq!(changed(&[false, false]), (false, vec![]));
        assert_eq!(changed(&[true; 12]), (true, (0..12).collect()));
    }
}
/// Share one counter across all taskbars. Reuse storage between topology changes.
#[derive(Default)]
pub(super) struct TrafficView {
    pub(super) shown: Vec<bool>,
    running: bool,
}
impl TrafficView {
    fn change(
        &mut self,
        count: usize,
        show: impl Fn(usize) -> bool,
        mut reveal: impl FnMut(usize),
    ) -> bool {
        self.shown.resize(count, false);
        let mut running = false;
        for (i, was) in self.shown.iter_mut().enumerate() {
            let visible = show(i);
            if visible && (!*was || !self.running) {
                reveal(i)
            }
            *was = visible;
            running |= visible;
        }
        let reset = self.running != running;
        self.running = running;
        reset
    }
}
pub(super) struct Exposure {
    event: HWINEVENTHOOK,
    hwnd: HWND,
    session: bool,
    pub(super) exposed: Vec<bool>,
}
impl Exposure {
    pub(super) fn attach(hwnd: HWND, desktop: &native::Desktop) -> Self {
        // Windows delivers these notifications on the registering UI thread, without
        // injecting code or subscribing to user input. The window outlives this guard.
        let event = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        let session = unsafe {
            windows_sys::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(hwnd, 0) != 0
        };
        Self {
            event,
            hwnd,
            session,
            exposed: desktop.exposed(),
        }
    }
}
impl Drop for Exposure {
    fn drop(&mut self) {
        unsafe {
            if !self.event.is_null() {
                UnhookWinEvent(self.event);
            }
            if self.session {
                windows_sys::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification(
                    self.hwnd,
                );
            }
        }
    }
}
unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    HOST.with(|state| {
        if let Ok(b) = state.try_borrow()
            && let Some(host) = b.as_ref()
        {
            unsafe {
                PostMessageW(host.control.raw, VISIBILITY, 0, 0);
            }
        }
    });
}
impl Host {
    pub(super) fn turn_detail(&mut self, detail: Detail) {
        let forward = self.ui.detail.depth() < detail.depth();
        if !self.system_motion || self.ui.detail.depth() == detail.depth() {
            return;
        }
        self.end_slide();
        if self.fly.start_turn(&self.ui, forward, now())
            && unsafe { SetTimer(self.control.raw, T_SELECTOR, 15, None) } == 0
        {
            self.fly.end_turn();
        }
    }
    pub(super) fn start_slide(&mut self, action: Action) {
        if self.fly.turning() {
            self.end_slide();
        }
        if self.page.is_none() || !self.system_motion {
            self.end_slide();
            return;
        }
        let Some(next) = self.fly.hits.slide(action, self.ui.slide) else {
            self.end_slide();
            return;
        };
        self.slide_start = std::time::Instant::now();
        if unsafe { SetTimer(self.control.raw, T_SELECTOR, 15, None) } != 0 {
            self.ui.slide = Some(next);
            self.fly.repaint();
        } else {
            self.end_slide()
        }
    }
    pub(super) fn end_slide(&mut self) {
        let turning = self.fly.end_turn();
        if self.ui.slide.take().is_some() || turning {
            unsafe {
                KillTimer(self.control.raw, T_SELECTOR);
            }
            self.fly.repaint();
        }
    }
    pub(super) fn tick_slide(&mut self) {
        if self.fly.turning() {
            if !self.fly.step_turn() {
                self.end_slide();
            }
            return;
        }
        let Some(slide) = self.ui.slide.as_mut() else {
            return;
        };
        let elapsed = self.slide_start.elapsed().as_millis().min(1000) as u32;
        if !slide.advance(elapsed) || !self.fly.selection(slide.thumb()) {
            self.end_slide();
        }
    }
    pub(super) fn exposure_changed(&mut self) {
        self.flush_update_notice();
        if let Some(tracker) = self.exposure.as_mut() {
            tracker.exposed = self.desktop.exposed();
            self.motion();
            self.playback_clock();
        }
    }
    pub(super) fn repaint_traffic(&self, shown: &[bool]) {
        for (row, visible) in self.slots.iter().zip(shown.iter().copied()) {
            if visible {
                row[Widget::Speed as usize].repaint();
            }
        }
    }
    pub(super) fn motion(&mut self) {
        self.player_audio.retain(&self.ui);
        let enabled = self.system_motion;
        let monitoring = self.ui.cfg.speed
            && self.ui.cfg.live_traffic
            && self.ui.speed.running.is_none()
            && !self.mode.demo;
        let playing = animate(
            self.ui.sync_player_effects(std::time::Instant::now()),
            self.ui.cfg.motion && self.ui.cfg.media,
            enabled,
        );
        let progress = self.ui.cfg.media
            && self.ui.cfg.media_progress
            && self.ui.player_tracks().next().is_some();
        let music_on =
            |row: &[Window; barlets::layout::N]| playing && row[Widget::Player as usize].visible();
        let sheen_on = |row: &[Window; barlets::layout::N]| {
            enabled && STATUS.iter().any(|&w| row[w as usize].has_sheen())
        };
        let traffic_on = |row: &[Window; barlets::layout::N]| {
            monitoring && row[Widget::Speed as usize].visible()
        };
        if self.mode.preview()
            || self.updater.pending_notice()
            || self.slots.iter().any(|row| {
                music_on(row)
                    || sheen_on(row)
                    || traffic_on(row)
                    || (self.ui.cfg.system && row[Widget::System as usize].visible())
                    || ((self.ui.timers.countdown.running() || self.ui.timers.stopwatch.running())
                        && row[Widget::Timers as usize].visible())
                    || ((progress || self.ui.track_fading())
                        && row[Widget::Player as usize].visible())
            })
        {
            self.exposure
                .get_or_insert_with(|| Exposure::attach(self.control.raw, &self.desktop));
        } else {
            self.exposure = None;
        }
        let exposed = self
            .exposure
            .as_ref()
            .map_or(&[][..], |t| t.exposed.as_slice());
        let music = self
            .slots
            .iter()
            .zip(exposed)
            .any(|(row, &shown)| shown && music_on(row));
        self.peaks.sync(
            &mut self.ui,
            music,
            !self.mode.isolated() && !self.mode.smoke,
        );
        let sheen = self
            .slots
            .iter()
            .zip(exposed)
            .any(|(row, &shown)| shown && sheen_on(row));
        let reset = self.traffic_view.change(
            exposed.len().min(self.slots.len()),
            |i| exposed[i] && traffic_on(&self.slots[i]),
            |i| self.slots[i][Widget::Speed as usize].repaint(),
        );
        if reset {
            self.traffic = None;
            self.ui.traffic = None;
            if self.traffic_view.running {
                self.traffic = worker::Traffic::start(self.tx.clone());
                if self.traffic.is_none() {
                    self.traffic_view.running = false;
                }
            }
        }
        let period = if music && self.ui.player_fading() {
            FADE_PERIOD
        } else {
            barlets::model::frame_period(enabled, music, sheen)
        };
        if self.period != period {
            // SetTimer with an existing ID changes the period in place.
            unsafe {
                if period == 0 {
                    KillTimer(self.control.raw, T_FRAME);
                    self.period = 0;
                } else if SetTimer(self.control.raw, T_FRAME, period, None) != 0 {
                    self.period = period;
                }
            }
        }
        self.sync_system();
        self.track_fade_clock();
        self.time_strip_clock();
    }
    pub(super) fn next_frame(&mut self) {
        if self.period == 0 {
            return;
        }
        let Some(tracker) = &self.exposure else {
            return;
        };
        let exposed = &tracker.exposed;
        self.ticks = self.ticks.wrapping_add(1);
        if self.period <= 32 {
            let fading = self.period == FADE_PERIOD;
            let retired = fading && self.ui.advance_player_effects(std::time::Instant::now());
            self.frames += 1;
            // Only the opacity needs the faster clock. Keep phase, meter
            // requests and unrelated taskbar animations at their normal pace.
            if !fading || self.ticks % 2 == 0 {
                self.ui.frame = self.ui.frame.wrapping_add(1);
                self.peaks.frame(&mut self.ui);
            }
            for (row, shown) in self.slots.iter_mut().zip(exposed.iter().copied()) {
                if shown {
                    row[Widget::Player as usize].animate(&self.ui);
                }
            }
            if retired {
                self.repaint_widget(Widget::Player);
            }
            if fading && !self.ui.player_fading() {
                self.motion();
                return;
            }
            if self.ticks % if fading { 4 } else { 2 } != 0 {
                return;
            }
        }
        self.ui.ambient_frame = self.ui.ambient_frame.wrapping_add(1);
        for (row, shown) in self.slots.iter_mut().zip(exposed.iter().copied()) {
            if shown {
                for w in STATUS {
                    if row[w as usize].shimmer(self.ui.ambient_frame) {
                        self.highlights += 1;
                    }
                }
            }
        }
    }
}
