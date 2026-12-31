//! Shortcut rows have a single keyboard focus target plus an optional clear button.
//! The Sound shortcut uses the same recording and keycap renderer as this page.
use super::*;
use crate::shortcut::{Hotkey, HotkeyAction as Target, Modifiers};

impl Target {
    pub fn title(self) -> &'static str {
        match self {
            Self::Downloads => crate::tr!(dl_title),
            Self::Limits => crate::tr!(cfg_limits),
            Self::Battery => crate::tr!(screen_battery),
            Self::Media => crate::tr!(cfg_player),
            Self::Mixer => crate::tr!(cfg_mixer),
            Self::Speed => crate::tr!(cfg_network),
            Self::Settings => crate::tr!(hotkey_settings),
            Self::Microphone => crate::tr!(hotkey_mic),
        }
    }

    pub fn page(self) -> Option<Page> {
        Some(match self {
            Self::Downloads => Page::Downloads,
            Self::Limits => Page::Limits,
            Self::Battery => Page::Battery,
            Self::Media => Page::Media,
            Self::Mixer => Page::Mixer,
            Self::Speed => Page::Speed,
            Self::Settings => Page::Settings,
            Self::Microphone => return None,
        })
    }

    fn mark(self) -> Mark {
        match self {
            Self::Downloads => Mark::Download,
            Self::Limits => Mark::Limits,
            Self::Battery => Mark::Power,
            Self::Media => Mark::Music,
            Self::Mixer => Mark::Mix,
            Self::Speed => Mark::Dial,
            Self::Settings => Mark::Settings,
            Self::Microphone => Mark::Mic,
        }
    }
}

impl Ui {
    pub(super) fn hotkey_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let right = b.x + b.w;
        let narrow = b.w < 380;
        let total = Target::ALL.len();
        let count = Target::ALL
            .into_iter()
            .filter(|&t| {
                self.cfg.active_hotkey(t) != Hotkey::Off && !self.key_unavailable[t as usize]
            })
            .count();
        let counter = R(right - 83, b.y + 21, 46, 30);
        p.s.center(counter, &format!("{count} / {total}"), 13, 600, t.muted);
        if !narrow {
            for i in 0..total {
                p.s.fill(
                    R(counter.0 - 66 + i as i32 * 8, counter.1 + 9, 5, 12),
                    3,
                    if i < count { t.ink } else { t.edge },
                );
            }
        }
        for (i, action) in Target::ALL.into_iter().enumerate() {
            let r = R(b.x, b.y + 80 + i as i32 * 52, b.w, 48);
            self.hotkey_row(p, r, action, false);
        }
        if self.status.is_empty() {
            if self.recording.is_some() {
                p.small(b, 501, crate::tr!(cfg_record));
            } else if self.key_unavailable.contains(&true) {
                p.small(b, 501, crate::tr!(cfg_busy_shortcut));
            }
        }
    }

    pub(super) fn mic_shortcut(&self, p: &mut Paint, b: Body) {
        let action = Target::Microphone;
        let top = if b.w < 380 {
            p.s.left(b.row(350), crate::tr!(cfg_shortcut), b.text(), 550, p.t.ink);
            392
        } else {
            352
        };
        self.hotkey_row(p, R(b.x, b.y + top, b.w, 52), action, true);
        if self.status.is_empty() {
            if self.recording.is_some() {
                p.small(b, top + 64, crate::tr!(cfg_record));
            } else if self.key_unavailable[action as usize] {
                p.small(b, top + 64, crate::tr!(cfg_busy_shortcut));
            }
        }
    }

    fn hotkey_row(&self, p: &mut Paint, r: R, action: Target, sound: bool) {
        let t = p.t;
        let cy = r.1 + r.3 / 2;
        let key = self.cfg.hotkey(action);
        let recording = self.recording.filter(|rec| rec.action == action);
        let conflict = self.key_conflict == Some(action) && !self.status.is_empty();
        let enabled = self.cfg.active_hotkey(action) != Hotkey::Off;
        let paused = !enabled && key != Hotkey::Off;
        let busy = (self.key_unavailable[action as usize] || conflict) && recording.is_none();
        let clear = key != Hotkey::Off && recording.is_none();
        let hit = Action::RecordHotkey(action);
        let hover = p.hover == Some(hit);
        let narrow = r.2 < 380;
        // Keep the switch in the same column whether a shortcut is set or not.
        let compact = r.2 < 425;
        let iconless = !sound && r.2 < 364;
        let toggle = R(r.0 + r.2 - 46, cy - 19, 42, 38);
        let reset = R(toggle.0 - 32, cy - 16, 30, 32);
        let area = R(
            r.0,
            r.1,
            (if clear { reset.0 } else { toggle.0 }) - r.0 - 2,
            r.3,
        );
        p.target(area, hit);
        if recording.is_some() {
            let accent = if self.status.is_empty() {
                t.accent
            } else {
                t.warning
            };
            p.s.fill(area, 13, blend(t.surface, accent, 0.60));
            p.s.fill(area.inset(1), 12, blend(t.surface, t.ink, 0.045));
        } else if hover || sound {
            p.s.fill(
                area,
                13,
                if hover {
                    blend(t.surface, t.ink, 0.055)
                } else {
                    t.surface
                },
            );
        } else if action != Target::Microphone {
            p.s.fill(
                R(
                    r.0 + if iconless { 4 } else { 44 },
                    r.1 + r.3 + 1,
                    r.2 - if iconless { 8 } else { 48 },
                    1,
                ),
                0,
                blend(t.bg, t.edge, 0.58),
            );
        }

        if !iconless {
            let glyph = if sound { Mark::Keyboard } else { action.mark() };
            let icon = R(r.0 + 6, cy - 16, 32, 32);
            if !sound && !hover && recording.is_none() {
                p.s.fill(icon, 10, t.surface);
            }
            p.s.mark(
                icon.inset(6),
                glyph,
                if busy {
                    t.warning
                } else if paused {
                    t.dim
                } else {
                    t.ink
                },
            );
        }
        if clear {
            let drop = reset;
            let erase = Action::ClearHotkey(action);
            p.target(drop, erase);
            if p.hover == Some(erase) {
                p.s.fill(drop.inset(2), 14, t.raised);
            }
            p.s.mark(
                drop.inset(9),
                Mark::Close,
                if p.hover == Some(erase) { t.ink } else { t.dim },
            );
        }
        p.switch(toggle, Action::ToggleHotkey(action), enabled);
        let edge = area.0 + area.2 - if clear { 4 } else { 8 };
        let left = if let Some(record) = recording {
            if record.held == Modifiers::default() {
                let name = crate::tr!(hotkey_press);
                let width =
                    (p.s.text_width(name, 13, 600) + 24).min(if narrow { 137 } else { 190 });
                let pill = R(edge - width, cy - 15, width, 30);
                p.s.fill(pill, 15, t.accent);
                let font = indicators::caption_size(p.s, name, width - 18, 13, 600);
                p.s.center(pill, name, font, 600, t.contrast);
                pill.0
            } else {
                let held = record.held;
                let keys = [
                    held.ctrl.then_some("Ctrl"),
                    held.alt.then_some("Alt"),
                    held.shift.then_some("Shift"),
                    Some("…"),
                ];
                keycaps(
                    p,
                    edge,
                    cy,
                    keys,
                    compact,
                    if held.win {
                        KeyTone::Conflict
                    } else {
                        KeyTone::Active
                    },
                    None,
                )
            }
        } else if clear {
            let label = key.label();
            let mut keys = [None; 4];
            for (slot, part) in keys.iter_mut().zip(label.split('+')) {
                *slot = Some(part.trim());
            }
            let press = self
                .key_press
                .filter(|(target, _)| *target == action && !self.reduced)
                .map(|(_, start)| start.elapsed().as_millis())
                .filter(|&ms| ms < 168)
                .map(|ms| ms as u32);
            if press.is_some() {
                p.wake_after(r, 18);
            }
            let tone = if busy {
                KeyTone::Conflict
            } else if paused {
                KeyTone::Paused
            } else {
                KeyTone::Active
            };
            keycaps(p, edge, cy, keys, compact, tone, press)
        } else {
            let assign = crate::tr!(cfg_assign_key);
            let width = p.s.text_width(assign, 13, 550) + 39;
            let pill = R(edge - width, cy - 15, width, 30);
            let fg = if hover { t.contrast } else { t.muted };
            p.s.fill(
                pill,
                15,
                if hover {
                    t.accent
                } else if sound {
                    t.raised
                } else {
                    t.surface
                },
            );
            p.s.fill(R(pill.0 + 12, cy, 9, 1), 0, fg);
            p.s.fill(R(pill.0 + 16, cy - 4, 1, 9), 0, fg);
            p.s.left(R(pill.0 + 26, pill.1, width - 30, 30), assign, 13, 550, fg);
            pill.0
        };
        if sound && !narrow {
            let label = crate::tr!(cfg_shortcut);
            let area = R(r.0 + 49, cy - 11, left - r.0 - 57, 22);
            let size = indicators::caption_size(p.s, label, area.2, 14, 550);
            p.s.left(area, label, size, 550, t.ink);
        } else if !sound {
            let x = r.0
                + if iconless {
                    6
                } else if narrow {
                    44
                } else {
                    49
                };
            let width = left - x - 6;
            let title = action.title();
            // Fall back to the same short labels as Display before shrinking
            // any action below the surrounding caption size on a narrow panel.
            let title = if p.s.text_width(title, 12, 600) + 1 > width {
                match action {
                    Target::Microphone => crate::tr!(screen_microphone),
                    Target::Speed => crate::tr!(screen_speed),
                    _ => title,
                }
            } else {
                title
            };
            let font =
                indicators::caption_size(p.s, title, width, if narrow { 13 } else { 14 }, 600);
            p.s.left(
                R(x, cy - 11, width, 22),
                title,
                font,
                600,
                if paused { t.muted } else { t.ink },
            );
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyTone {
    Active,
    Paused,
    Conflict,
}

// Draw from the right so the main key and clear affordance line up across rows.
// A key has a 2 px lower edge, a soft top highlight and a contrasting primary face.
fn keycaps(
    p: &mut Paint,
    mut right: i32,
    cy: i32,
    keys: [Option<&str>; 4],
    compact: bool,
    tone: KeyTone,
    press: Option<u32>,
) -> i32 {
    let t = p.t;
    let font = if compact { 11 } else { 13 };
    let long = compact && keys[3].is_some();
    let padding = if long {
        6
    } else if compact {
        9
    } else {
        16
    };
    let gap = if long {
        3
    } else if compact {
        4
    } else {
        6
    };
    let mut left = right;
    for (i, label) in keys.into_iter().flatten().rev().enumerate() {
        let primary = i == 0 && tone != KeyTone::Paused;
        let weight = if primary { 700 } else { 600 };
        let w = (p.s.text_width(label, font, weight) + padding).max(if compact { 25 } else { 31 });
        left = right - w;
        // A short stagger from the main key back toward the modifiers.
        // Keep all hit rectangles fixed, including during the rebound.
        let dy = press.map_or(0, |ms| match ms as i32 - i as i32 * 16 {
            0..=24 => 3,
            25..=41 => 2,
            42..=58 => 1,
            73..=101 => -1,
            _ => 0,
        });
        let outer = R(left, cy + dy - 15, w, 30);
        let rim = if primary {
            blend(t.accent, t.bg, 0.30)
        } else {
            blend(t.surface, t.ink, 0.27)
        };
        let fg = if primary {
            t.contrast
        } else if tone == KeyTone::Paused {
            t.dim
        } else {
            t.ink
        };
        let face = if primary && tone == KeyTone::Conflict {
            t.warning
        } else if primary {
            t.accent
        } else {
            blend(t.surface, t.ink, 0.075)
        };
        let top = R(left, cy + dy - 15, w, 28);
        p.s.fill(outer, 8, rim);
        p.s.fill(top, 8, blend(face, t.ink, 0.12));
        p.s.fill(top.inset(1), 7, face);
        p.s.center(top, label, font, weight, fg);
        right = left - gap;
    }
    left
}
