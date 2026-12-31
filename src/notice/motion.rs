//! Motion shared by non-activating notifications and item previews.
//! All positions are physical pixels. No frame counter and no persistent timer.
use std::time::{Duration, Instant};

const RISE: Duration = Duration::from_millis(240);
const FALL: Duration = Duration::from_millis(176);
const TRACK: Duration = Duration::from_millis(168);
pub const STEP_MS: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landing {
    pub x: i32,
    pub y: i32,
    /// Available pixels between the bottom of the card and the taskbar.
    pub gap: i32,
    pub travel: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub alpha: u8,
    /// Crop from the bottom while the card rises past the work area edge.
    pub trim: u32,
}

#[derive(Clone, Copy, Debug)]
struct Tween {
    at: Instant,
    duration: Duration,
    from: f32,
    to: f32,
}
impl Tween {
    fn still(at: Instant, value: f32) -> Self {
        Self {
            at,
            duration: Duration::ZERO,
            from: value,
            to: value,
        }
    }
    fn active(self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) < self.duration
    }
    fn sample(self, now: Instant, exit: bool) -> f32 {
        if !self.active(now) {
            return self.to;
        }
        let t = now.saturating_duration_since(self.at).as_secs_f32() / self.duration.as_secs_f32();
        // Enter with a short push and a long, soft landing. On dismissal the
        // card leaves rest slowly, picking up speed as the text fades away.
        let u = 1.0 - t;
        let progress = if exit {
            t * t * (2.0 - t)
        } else {
            1.0 - u * u * u * (1.0 + 2.0 * t)
        };
        self.from + (self.to - self.from) * progress
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Slide {
    pub home: Landing,
    lift: Tween,
    track: Tween,
}
impl Slide {
    pub fn new(home: Landing, now: Instant, animate: bool) -> Self {
        let lift = if animate {
            Tween {
                at: now,
                duration: RISE,
                from: 0.0,
                to: 1.0,
            }
        } else {
            Tween::still(now, 1.0)
        };
        Self {
            home,
            lift,
            track: Tween::still(now, home.x as f32),
        }
    }
    /// Keep a common bottom edge when the new item has a different height.
    /// Only interpolate nearby horizontal anchors on the same display.
    pub fn place(&mut self, home: Landing, now: Instant, glide: bool) {
        if home.x != self.home.x {
            let from = self.track.sample(now, false);
            let to = home.x as f32;
            self.track = if glide && (to - from).abs() > 0.5 {
                Tween {
                    at: now,
                    duration: TRACK,
                    from,
                    to,
                }
            } else {
                Tween::still(now, to)
            };
        } else if !glide {
            self.track = Tween::still(now, home.x as f32);
        }
        self.home = home;
    }
    pub fn closing(&self) -> bool {
        self.lift.to == 0.0
    }
    pub fn finish(&mut self) {
        self.lift.duration = Duration::ZERO;
        self.track.duration = Duration::ZERO;
    }
    /// A direction change starts at the current fractional position. A quick
    /// return from a half-dismissed card takes less time than a full entrance.
    pub fn set_open(&mut self, open: bool, now: Instant, animate: bool) {
        if open == self.closing() {
            let from = self.lift.sample(now, self.closing());
            let (to, full) = if open { (1.0, RISE) } else { (0.0, FALL) };
            self.lift = Tween {
                at: now,
                from,
                to,
                duration: full.mul_f32((to - from).abs().sqrt()),
            };
        }
        if !animate {
            self.finish();
        }
    }
    pub fn frame(&self, now: Instant) -> Option<(Frame, Option<u32>)> {
        if self.closing() && !self.lift.active(now) {
            return None;
        }
        let level = self.lift.sample(now, self.closing()).clamp(0.0, 1.0);
        let fade = (level * 1.22).min(1.0);
        let shift = (self.home.travel as f32 * (1.0 - level)).round() as i32;
        let frame = Frame {
            x: self.track.sample(now, false).round() as i32,
            y: self.home.y.saturating_add(shift),
            alpha: (255.0 * fade * fade * (3.0 - 2.0 * fade)).round().max(1.0) as u8,
            trim: shift.saturating_sub(self.home.gap.max(0)).max(0) as u32,
        };
        let moving = self.lift.active(now) || self.track.active(now);
        Some((frame, moving.then_some(STEP_MS)))
    }
    /// Include the exit in the user's timeout. A held notification sleeps
    /// until the exact beginning of its exit, even after a delayed frame.
    pub fn timed(&mut self, now: Instant, end: Instant, animate: bool) -> Option<(Frame, u32)> {
        if now >= end {
            return None;
        }
        let mut wake = end;
        if !animate {
            self.finish();
        } else if !self.closing() {
            let out = end - FALL;
            if now >= out {
                self.set_open(false, out, true);
            } else {
                wake = out;
            }
        }
        let (frame, next) = self.frame(now)?;
        let ms = (wake - now)
            .as_micros()
            .div_ceil(1000)
            .clamp(1, u32::MAX as u128) as u32;
        Some((frame, next.map_or(ms, |n| n.min(ms))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HOME: Landing = Landing {
        x: -1800,
        y: -240,
        gap: 8,
        travel: 24,
    };

    #[test]
    fn motion_is_monotone_clipped_and_idle_between_edges() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for dpi in [48, 96, 120, 144, 192, 384, 768] {
            let home = Landing {
                gap: dpi / 12,
                travel: dpi / 4,
                ..HOME
            };
            let mut s = Slide::new(home, start, true);
            let mut prev = s.timed(start, at(8000), true).unwrap().0;
            assert_eq!(prev.y, home.y + home.travel);
            assert_eq!(prev.alpha, 1);
            for ms in 1..8000 {
                let (p, next) = s.timed(at(ms), at(8000), true).unwrap();
                assert!(next > 0 && u64::from(next) <= 8000 - ms);
                assert!(p.y - p.trim as i32 <= home.y + home.gap);
                assert_eq!(p.x, HOME.x);
                if ms < 4000 {
                    assert!(p.y <= prev.y && p.alpha >= prev.alpha);
                } else {
                    assert!(p.y >= prev.y && p.alpha <= prev.alpha);
                }
                if ms == 4000 {
                    assert_eq!((p.y, p.trim, p.alpha, next), (HOME.y, 0, 255, 3824));
                }
                prev = p;
            }
            assert!(prev.alpha < 5);
            assert!(s.timed(at(8000), at(8000), true).is_none());
        }
    }

    #[test]
    fn reverse_at_current_position_and_follow_each_new_anchor() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut s = Slide::new(HOME, start, true);
        let halfway = s.frame(at(95)).unwrap().0;
        s.set_open(false, at(95), true);
        assert_eq!(s.frame(at(95)).unwrap().0, halfway);
        let leaving = s.frame(at(155)).unwrap().0;
        assert!(leaving.y > halfway.y && leaving.alpha < halfway.alpha);
        s.set_open(true, at(155), true);
        assert_eq!(s.frame(at(155)).unwrap().0, leaving);
        let rest = s.frame(at(500)).unwrap();
        assert_eq!(rest.1, None);
        s.place(
            Landing {
                x: HOME.x + 60,
                ..HOME
            },
            at(500),
            true,
        );
        let part = s.frame(at(570)).unwrap().0;
        assert!((HOME.x + 1..HOME.x + 60).contains(&part.x));
        s.place(HOME, at(570), true);
        assert_eq!(s.frame(at(570)).unwrap().0, part);
        assert_eq!(s.frame(at(800)).unwrap(), rest);
        s.set_open(false, at(850), true);
        assert!(s.frame(at(1200)).is_none());
    }

    #[test]
    fn reduced_motion_and_late_timers_respect_the_deadline() {
        let start = Instant::now();
        let end = start + Duration::from_millis(1800);
        let mut s = Slide::new(HOME, start, false);
        assert_eq!(
            s.timed(start, end, false),
            Some((
                Frame {
                    x: HOME.x,
                    y: HOME.y,
                    trim: 0,
                    alpha: 255
                },
                1800
            ))
        );
        assert!(s.timed(end, end, false).is_none());
        let mut s = Slide::new(HOME, start, true);
        let p = s
            .timed(end - Duration::from_millis(35), end, true)
            .unwrap()
            .0;
        assert!(p.alpha < 64 && p.y > HOME.y);
        assert!(
            s.timed(end - Duration::from_millis(15), end, false)
                .is_none()
        );
        let mut s = Slide::new(HOME, start, true);
        s.set_open(false, start + Duration::from_millis(15), false);
        assert!(s.frame(end).is_none());
    }
}
