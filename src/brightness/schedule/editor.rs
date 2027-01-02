//! A settings draft is never the live schedule. Closing or navigating away
//! discards it. Times share the same 24-hour digit entry as Barlets alarms.
use super::{MAX_DISPLAYS, Schedule, State, identifiable};
use crate::timers::{Entry, Field};

pub const PAGE_SIZE: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    Toggle,
    Clock(usize, Field),
    Nudge(usize, i16),
    Level(usize, u8),
    Screen(u64),
    Page(usize),
    Reset,
    Apply,
}

#[derive(Clone, Debug)]
pub struct Editor {
    pub draft: Schedule,
    pub page: usize,
    pub clock: Option<(usize, Entry)>,
    pub preview: Option<(usize, u8)>,
}

impl Editor {
    pub fn new(schedule: &Schedule) -> Self {
        Self {
            draft: schedule.clone(),
            page: 0,
            clock: None,
            preview: None,
        }
    }

    pub fn minute(&self, slot: usize) -> u16 {
        let Some(p) = self.draft.points.get(slot) else {
            return 0;
        };
        p.minute
    }

    fn set_minute(&mut self, slot: usize, value: u16) {
        if let Some(p) = self.draft.points.get_mut(slot) {
            p.minute = value;
        }
    }

    pub fn shown(&self) -> Schedule {
        let mut s = self.draft.clone();
        if let Some((slot, entry)) = self.clock {
            let time =
                u16::from(entry.value(Field::Hours)) * 60 + u16::from(entry.value(Field::Minutes));
            if let Some(p) = s.points.get_mut(slot) {
                p.minute = time;
            }
        }
        if let Some((i, level)) = self.preview
            && let Some(p) = s.points.get_mut(i)
        {
            p.level = level;
        }
        s
    }

    pub fn finish_clock(&mut self, save: bool) {
        if let Some((slot, entry)) = self.clock.take()
            && save
        {
            let time =
                u16::from(entry.value(Field::Hours)) * 60 + u16::from(entry.value(Field::Minutes));
            self.set_minute(slot, time);
        }
    }

    pub fn screens(&self, st: &State) -> Vec<u64> {
        let mut ids: Vec<_> = st
            .displays
            .iter()
            .filter(|d| d.compatible() && identifiable(d, st))
            .map(|d| d.screen_id)
            .collect();
        // Keep a saved screen removable while it is unplugged.
        for &id in &self.draft.screens {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    pub fn edit(&mut self, action: Edit, st: &State) {
        self.finish_clock(true);
        self.preview = None;
        match action {
            Edit::Toggle => {
                self.draft.enabled = !self.draft.enabled;
                if self.draft.enabled && self.draft.screens.is_empty() {
                    self.draft.screens = self.screens(st);
                }
            }
            Edit::Clock(slot, field) if slot < 3 && field != Field::Seconds => {
                let minute = self.minute(slot);
                let mut entry = Entry::time((minute / 60) as u8, (minute % 60) as u8);
                entry.select(field);
                self.clock = Some((slot, entry));
            }
            Edit::Nudge(slot, by) if slot < 3 => {
                let value = (i32::from(self.minute(slot)) + i32::from(by)).rem_euclid(1440) as u16;
                self.set_minute(slot, value);
            }
            Edit::Level(i, v) if v <= 100 && i < 3 => self.draft.points[i].level = v,
            Edit::Screen(id) => {
                let idx = self.draft.screens.iter().position(|v| *v == id);
                if let Some(i) = idx {
                    self.draft.screens.remove(i);
                } else if self.draft.screens.len() < MAX_DISPLAYS && self.screens(st).contains(&id)
                {
                    self.draft.screens.push(id);
                }
                self.page = self
                    .page
                    .min(self.screens(st).len().saturating_sub(1) / PAGE_SIZE);
            }
            Edit::Page(index) => {
                self.page = index.min(self.screens(st).len().saturating_sub(1) / PAGE_SIZE)
            }
            Edit::Reset => *self = Self::new(&Schedule::default()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brightness::{Backend, Display, Status, Target};

    #[test]
    fn exact_clock_edits_and_slider_previews_are_local_until_apply() {
        let live = Schedule::default();
        let st = State::default();
        let mut e = Editor::new(&live);
        e.edit(Edit::Clock(1, Field::Hours), &st);
        for digit in [1, 9, 0, 0] {
            e.clock.as_mut().unwrap().1.digit(digit);
        }
        assert_eq!(e.shown().points[1].minute, 19 * 60);
        assert!(e.shown().valid_times());
        e.edit(Edit::Nudge(0, 60), &st);
        assert!(e.draft.valid_times());
        e.edit(Edit::Clock(2, Field::Hours), &st);
        e.clock.as_mut().unwrap().1.change(1);
        e.finish_clock(false);
        assert_eq!(e.minute(2), 23 * 60);
        e.edit(Edit::Nudge(2, 90), &st);
        assert_eq!(e.minute(2), 30);
        e.preview = Some((2, 0));
        assert_eq!(e.shown().points[2].level, 0);
        assert_eq!(live.points[2].level, 10);
        assert_eq!(e.draft.points[2].level, 10);
        e.edit(Edit::Level(2, 0), &st);
        assert_eq!(e.draft.points[2].level, 0);
        assert_ne!(e.draft, live);
        e.edit(Edit::Reset, &st);
        assert_eq!(e.draft, live);
    }

    #[test]
    fn select_displays_once_and_never_implicitly_enroll_a_new_or_transient_one() {
        let mut st = State::default();
        for n in 1..=12 {
            st.displays.push(Display {
                screen_id: n + 10,
                target: Target { epoch: 0, id: n },
                stable: n != 7,
                status: Status::Ready,
                backend: Backend::Internal,
                value: Some(70),
                ..Display::default()
            });
        }
        let mut e = Editor::new(&Schedule::default());
        e.edit(Edit::Toggle, &st);
        assert_eq!(e.draft.screens.len(), 11);
        assert!(e.draft.active());
        e.edit(Edit::Screen(17), &st);
        assert!(!e.draft.screens.contains(&17));
        e.edit(Edit::Page(50), &st);
        assert_eq!(e.page, 2);
        st.displays[11].screen_id = 900;
        assert!(!e.draft.screens.contains(&900));
        assert!(e.screens(&st).contains(&22));
        e.edit(Edit::Screen(22), &st);
        assert!(!e.screens(&st).contains(&22));
        e.edit(Edit::Screen(900), &st);
        assert!(e.draft.screens.contains(&900));
        e.edit(Edit::Toggle, &st);
        e.edit(Edit::Toggle, &st);
        assert_eq!(e.draft.screens.len(), 11);
    }
}
