//! A local draft shared by timers and the brightness schedule.
use super::{Clock, Command, MAX_COUNTDOWN_SECS, State, Tab};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Hours,
    Minutes,
    Seconds,
}
impl Field {
    pub const ALL: [Self; 3] = [Self::Hours, Self::Minutes, Self::Seconds];
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    alarm: bool,
    parts: [u8; 3],
    field: Field,
    pending: bool,
}
impl Entry {
    pub fn time(hour: u8, minute: u8) -> Self {
        Self {
            alarm: true,
            parts: [hour.min(23), minute.min(59), 0],
            field: Field::Hours,
            pending: false,
        }
    }
    pub fn from_state(state: &State, clock: Clock) -> Option<Self> {
        match state.tab {
            Tab::Countdown if !state.countdown.running() => {
                let s = state
                    .countdown
                    .remaining(clock)
                    .div_ceil(1000)
                    .min(u64::from(MAX_COUNTDOWN_SECS)) as u32;
                Some(Self {
                    alarm: false,
                    parts: [(s / 3600) as u8, (s / 60 % 60) as u8, (s % 60) as u8],
                    field: if s >= 3600 {
                        Field::Hours
                    } else {
                        Field::Minutes
                    },
                    pending: false,
                })
            }
            Tab::Alarm => Some(Self::time(state.alarm.hour, state.alarm.minute)),
            _ => None,
        }
    }
    pub fn fields(&self) -> &'static [Field] {
        &Field::ALL[..if self.alarm { 2 } else { 3 }]
    }
    pub fn active(&self) -> Field {
        self.field
    }
    pub fn value(&self, which: Field) -> u8 {
        self.parts[which as usize]
    }
    fn max(&self) -> u8 {
        match (self.field, self.alarm) {
            (Field::Hours, true) => 23,
            (Field::Hours, false) => 99,
            _ => 59,
        }
    }
    pub fn select(&mut self, which: Field) {
        if self.fields().contains(&which) {
            self.field = which;
            self.pending = false;
        }
    }
    pub fn step(&mut self, offset: i32) {
        let max = self.fields().len() as i32 - 1;
        self.select(Field::ALL[(self.field as i32 + offset.clamp(-2, 2)).clamp(0, max) as usize]);
    }
    pub fn change(&mut self, by: i32) {
        let range = i32::from(self.max()) + 1;
        let new = (i32::from(self.value(self.field)) + by % range).rem_euclid(range);
        self.parts[self.field as usize] = new as u8;
        self.pending = false;
    }
    pub fn backspace(&mut self) {
        if !self.pending && self.value(self.field) == 0 {
            self.step(-1);
        }
        self.parts[self.field as usize] = 0;
        self.pending = false;
    }
    pub fn digit(&mut self, digit: u8) {
        if digit > 9 {
            return;
        }
        let max = self.max();
        let value = if self.pending {
            self.value(self.field) * 10 + digit
        } else {
            digit
        };
        if value > max {
            return;
        }
        self.parts[self.field as usize] = value;
        if self.pending || value > max / 10 {
            self.step(1);
        } else {
            self.pending = true;
        }
    }
    pub fn command(&self) -> Option<Command> {
        let [h, m, s] = self.parts;
        if self.alarm {
            Some(Command::SetAlarm(h, m))
        } else {
            let duration = u32::from(h) * 3600 + u32::from(m) * 60 + u32::from(s);
            (duration > 0).then_some(Command::EditCountdown(duration))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn countdown_edits_are_inert_until_applied_and_skip_an_invalid_zero() {
        let mut state = State::default();
        let clock = Clock::now();
        let saved = state.clone();
        let mut entry = Entry::from_state(&state, clock).unwrap();
        entry.backspace();
        assert_eq!(entry.command(), None);
        for d in [1, 2, 3, 4] {
            entry.digit(d);
        }
        assert_eq!(entry.command(), Some(Command::EditCountdown(754)));
        entry.select(Field::Hours);
        entry.change(-1);
        assert_eq!(entry.value(Field::Hours), 99);
        assert_eq!(state, saved);
        state.command(Command::CountdownToggle, clock);
        assert!(Entry::from_state(&state, clock).is_none());
    }
    #[test]
    fn alarm_entry_is_24_hour_and_commit_does_not_arm_it() {
        let mut state = State {
            tab: Tab::Alarm,
            ..Default::default()
        };
        let clock = Clock::now();
        let mut entry = Entry::from_state(&state, clock).unwrap();
        for d in [2, 8, 3, 5, 9] {
            entry.digit(d);
        }
        assert_eq!(entry.command(), Some(Command::SetAlarm(23, 59)));
        entry.change(1);
        entry.select(Field::Hours);
        entry.change(1);
        entry.select(Field::Seconds);
        assert_eq!(entry.active(), Field::Hours);
        assert_eq!(entry.command(), Some(Command::SetAlarm(0, 0)));
        state.command(entry.command().unwrap(), clock);
        assert_eq!((state.alarm.hour, state.alarm.minute), (0, 0));
        assert_eq!(state.next_wake_ms(clock), None);
    }
}
