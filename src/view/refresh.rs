//! Feedback belongs to the requesting control. Success is shown only after
//! the worker replies. A settled control needs one wake-up to restore its label.
use super::*;
use std::time::{Duration, Instant};
const MIN_SPIN: Duration = Duration::from_millis(360);
const HOLD: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Running(u32),
    Done(bool),
}
struct Entry {
    action: Action,
    start: Instant,
    reply: Option<(Instant, bool)>,
}
impl Entry {
    fn state(&self, now: Instant) -> State {
        match self.reply {
            Some((end, _)) if now >= end + HOLD => State::Idle,
            Some((end, ok)) if now >= end => State::Done(ok),
            _ => {
                State::Running((now.saturating_duration_since(self.start).as_millis() % 900) as u32)
            }
        }
    }
}
#[derive(Default)]
pub struct Refreshes {
    entries: Vec<Entry>,
}
impl Refreshes {
    #[cfg(test)]
    pub(super) fn example(&mut self, action: Action) {
        let start = Instant::now() - MIN_SPIN;
        self.start_at(action, start);
        self.finish_at(action, true, start);
    }
    pub fn start(&mut self, action: Action) -> bool {
        self.start_at(action, Instant::now())
    }
    fn start_at(&mut self, action: Action, now: Instant) -> bool {
        if matches!(self.state_at(action, now), State::Running(_)) {
            return false;
        }
        self.entries
            .retain(|e| e.action != action && e.state(now) != State::Idle);
        self.entries.push(Entry {
            action,
            start: now,
            reply: None,
        });
        true
    }
    pub fn finish(&mut self, action: Action, ok: bool) {
        self.finish_at(action, ok, Instant::now());
    }
    fn finish_at(&mut self, action: Action, ok: bool, now: Instant) {
        if let Some(e) = self
            .entries
            .iter_mut()
            .find(|e| e.action == action && e.reply.is_none())
        {
            e.reply = Some((now.max(e.start + MIN_SPIN), ok));
        }
    }
    pub fn cancel(&mut self, action: Action) {
        self.entries.retain(|e| e.action != action);
    }
    fn state_at(&self, action: Action, now: Instant) -> State {
        self.entries
            .iter()
            .find(|e| e.action == action)
            .map_or(State::Idle, |e| e.state(now))
    }
    pub fn busy(&self, action: Action) -> bool {
        matches!(self.state_at(action, Instant::now()), State::Running(_))
    }
    pub(super) fn showing(&self, action: Action) -> bool {
        !matches!(self.state_at(action, Instant::now()), State::Idle)
    }
    fn deadline(e: &Entry, now: Instant, reduced: bool) -> Option<u32> {
        let until = match e.state(now) {
            State::Running(_) if !reduced => return Some(40),
            State::Running(_) => e.reply?.0,
            State::Done(_) => e.reply?.0 + HOLD,
            State::Idle => return None,
        };
        Some((until.saturating_duration_since(now).as_millis() as u32).max(10))
    }
    #[cfg(test)]
    fn delay_at(&self, now: Instant, reduced: bool) -> Option<u32> {
        self.entries
            .iter()
            .filter_map(|e| Self::deadline(e, now, reduced))
            .min()
    }
}

impl Hits {
    pub fn refresh_delay(&self) -> Option<u32> {
        self.2
    }
}

impl Ui {
    /// Empty labels are compact actions. The caller reserves a wider slot
    /// for the three-second result where there is normally just an icon.
    pub(super) fn refresh_button(
        &self,
        p: &mut Paint,
        area: R,
        action: Action,
        idle: Option<&str>,
        blocked: bool,
    ) {
        // Derive the next wake-up from what's actually painted. A different
        // tab, a scrolled header or a concealed control costs nothing.
        let now = Instant::now();
        let entry = self.refreshes.entries.iter().find(|e| e.action == action);
        let state = entry.map_or(State::Idle, |e| e.state(now));
        if let Some(ms) = entry.and_then(|e| Refreshes::deadline(e, now, self.reduced)) {
            p.wake_after(area, ms);
        }
        let t = p.t;
        let (mark, text, ink) = match state {
            State::Running(_) => (Mark::Refresh, idle.map(|_| crate::tr!(cfg_updating)), t.ink),
            State::Done(true) => (Mark::Check, Some(crate::tr!(cfg_refreshed)), t.ink),
            State::Done(false) => (Mark::Close, Some(crate::tr!(cfg_refresh_failed)), t.warning),
            State::Idle => (Mark::Refresh, idle, if blocked { t.dim } else { t.ink }),
        };
        let hover = p.hover == Some(action);
        if !blocked && !matches!(state, State::Running(_)) {
            p.target(area, action);
        }
        let size = if area.3 <= 30 { 15 } else { 16 };
        let cx = area.0 + area.2 / 2;
        let cy = area.1 + area.3 / 2;
        let x = if let Some(label) = text.filter(|_| area.2 >= 65) {
            let bg = if hover && !blocked {
                blend(t.surface, t.ink, 0.09)
            } else {
                t.surface
            };
            let inset = (area.3 - 28).max(0) / 2;
            p.s.fill(
                R(area.0, area.1 + inset, area.2, area.3 - 2 * inset),
                12,
                bg,
            );
            let mut font = 13;
            let max = area.2 - size - 18;
            while font > 10 && p.s.text_width(label, font, 600) > max {
                font -= 1;
            }
            let width = p.s.text_width(label, font, 600).min(max);
            let x = cx - (width + size + 6) / 2;
            p.s.left(
                R(x + size + 6, area.1, width + 3, area.3),
                label,
                font,
                600,
                ink,
            );
            x
        } else {
            if hover && !blocked {
                p.s.fill(area.inset(1), area.3 / 2, t.surface);
            }
            cx - size / 2
        };
        let glyph = R(x, cy - size / 2, size, size);
        match state {
            State::Running(ms) if !self.reduced => p.s.turn_refresh(glyph, ink, ms as f32 / 900.),
            State::Running(_) => p.s.mark(glyph, Mark::Clock, ink),
            _ => p.s.mark(glyph, mark, ink),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn delay(ui: &Ui, page: Page) -> Option<u32> {
        let (w, h) = ui.size(Some(page));
        let mut s = Surface::new(w, h, 96).unwrap();
        ui.draw(&mut s, Some(page), 0, None).refresh_delay()
    }
    #[test]
    fn refresh_timer_stops_when_its_control_is_not_visible() {
        let mut ui = Ui::demo(0);
        ui.section = Section::Devices;
        assert!(ui.refreshes.start(Action::ReadDevices));
        assert_eq!(delay(&ui, Page::Settings), Some(40));
        ui.max_height = 320;
        ui.scroll = 72;
        // The Devices refresh action is pinned until the screen is too
        // short to keep a toolbar. Once off-screen, it needs no timer.
        assert_eq!(delay(&ui, Page::Settings), Some(40));
        ui.max_height = 270;
        assert_eq!(delay(&ui, Page::Settings), None);
        ui.scroll = 0;
        ui.detail = Detail::Bluetooth;
        assert_eq!(delay(&ui, Page::Settings), Some(40));
        ui.cfg.bluetooth = false;
        assert_eq!(delay(&ui, Page::Settings), None);
        ui.detail = Detail::Main;
        ui.section = Section::Panel;
        assert_eq!(delay(&ui, Page::Settings), None);
        assert_eq!(delay(&ui, Page::Battery), Some(40));
        ui.cfg.battery = false;
        assert_eq!(delay(&ui, Page::Battery), None);
    }

    #[test]
    fn refresh_timer_stops_under_the_pinned_header() {
        let mut ui = Ui::demo(0);
        ui.section = Section::Limits;
        ui.max_height = 288;
        ui.clients = crate::quota::CLIENTS.iter().take(5).map(|c| c.1).collect();
        assert!(ui.refreshes.start(Action::Rescan));
        ui.scroll = 90;
        assert_eq!(delay(&ui, Page::Settings), Some(40));
        ui.scroll = ui.max_scroll();
        assert_eq!(delay(&ui, Page::Settings), None);
        ui.scroll = 240;
        assert_eq!(delay(&ui, Page::Settings), Some(40));
    }

    #[test]
    fn every_manual_refresh_has_inline_progress_and_a_reusable_hit_target() {
        use DownloadAction as D;
        use Section::*;
        let settings = Page::Settings;
        let main = Detail::Main;
        let now = 1_798_538_400;
        for (page, section, detail, action) in [
            (settings, Limits, main, Action::Rescan),
            (settings, Devices, main, Action::ReadDevices),
            (settings, Devices, Detail::Bluetooth, Action::ReadDevices),
            (settings, Player, Detail::Music, Action::RefreshMusic),
            (settings, Downloads, main, Action::Download(D::Tools)),
            (
                settings,
                Downloads,
                Detail::History,
                Action::Download(D::RefreshHistory),
            ),
            (settings, App, main, Action::CheckNow),
            (Page::Limits, Limits, main, Action::Refresh(usize::MAX)),
            (Page::Limits, Limits, main, Action::Refresh(0)),
            (Page::Battery, Devices, main, Action::ReadDevices),
        ] {
            let mut ui = Ui::demo(now);
            ui.demo = false;
            ui.section = section;
            ui.detail = detail;
            for (width, dpi, light) in [(404, 96, true), (706, 144, false)] {
                ui.max_width = width;
                ui.cfg.light = light;
                let (w, h) = ui.size(Some(page));
                let mut s = Surface::new(w, h, dpi).unwrap();
                let draw = |ui: &Ui, s: &mut Surface, enabled: bool| {
                    let hits = ui.draw(s, Some(page), now, None);
                    let mut matches = hits.0.iter().filter(|e| e.1 == action);
                    let hit = matches.next();
                    assert_eq!(hit.is_some(), enabled, "{action:?} {page:?} {detail:?}");
                    assert!(matches.next().is_none());
                    if let Some(&(r, _)) = hit {
                        assert_eq!(hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(action));
                        assert!(r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h);
                    }
                    s.pixels().to_vec()
                };
                let idle = draw(&ui, &mut s, true);
                let start = Instant::now() - MIN_SPIN;
                assert!(ui.refreshes.start_at(action, start));
                assert!(!ui.refreshes.start(action));
                assert_eq!(delay(&ui, page), Some(40));
                let busy = draw(&ui, &mut s, false);
                assert!(idle != busy, "{action:?} {page:?}");
                ui.refreshes.finish(action, true);
                let done = draw(&ui, &mut s, true);
                assert!(done != busy && done != idle, "{action:?} {page:?}");
                assert!(ui.status.is_empty());
                ui.refreshes.cancel(action);
                assert_eq!(delay(&ui, page), None);
            }
        }
    }

    #[test]
    fn refresh_waits_for_a_reply_holds_three_seconds_and_then_sleeps() {
        let start = Instant::now();
        let reply = start + Duration::from_secs(8);
        let mut f = Refreshes::default();
        assert_eq!(f.delay_at(start, false), None);
        let action = Action::Rescan;
        assert!(f.start_at(action, start));
        assert!(!f.start_at(action, start + Duration::from_secs(1)));
        assert!(matches!(f.state_at(action, reply), State::Running(_)));
        assert_eq!(f.delay_at(reply, false), Some(40));
        assert_eq!(f.delay_at(reply, true), None);
        f.finish_at(action, true, reply);
        assert_eq!(f.delay_at(reply, false), Some(3000));
        assert_eq!(
            f.state_at(action, reply + Duration::from_millis(2999)),
            State::Done(true)
        );
        assert_eq!(
            f.state_at(action, reply + Duration::from_secs(3)),
            State::Idle
        );
        assert_eq!(f.delay_at(reply + Duration::from_secs(3), false), None);
    }

    #[test]
    fn instant_reply_finishes_the_spin_and_cannot_mask_another_action() {
        let start = Instant::now();
        let mut f = Refreshes::default();
        let device = Action::ReadDevices;
        let ai = Action::Refresh(0);
        f.start_at(device, start);
        f.start_at(ai, start);
        f.finish_at(device, false, start);
        assert!(matches!(f.state_at(device, start), State::Running(_)));
        assert!(!f.start_at(device, start));
        let done = start + MIN_SPIN;
        assert_eq!(f.delay_at(start, true), Some(MIN_SPIN.as_millis() as u32));
        assert_eq!(f.state_at(device, done), State::Done(false));
        assert!(matches!(f.state_at(ai, done), State::Running(_)));
        assert_eq!(f.state_at(Action::Refresh(1), done), State::Idle);
        assert!(f.start_at(device, done + Duration::from_millis(50)));
        assert_eq!(f.entries.len(), 2);
        f.cancel(device);
        f.finish_at(device, true, done);
        assert_eq!(f.state_at(device, done), State::Idle);
    }
}
