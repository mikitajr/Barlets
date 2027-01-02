//! This list deliberately replaces the channel sliders. A click on a device can
//! never be interpreted as a mute and the wheel does not write volume here.
use super::*;

const START: i32 = 94;
const STEP: i32 = 56;
const END: i32 = 68;

#[derive(Default)]
pub struct OutputMenu {
    pub data: Outputs,
    pub loading: bool,
    pub pending: Option<Id>,
    pub page: usize,
}
impl OutputMenu {
    pub fn request(&self, id: Id, height: i32) -> Option<crate::mixer::OutputRequest> {
        if self.pending.is_some() || self.loading {
            return None;
        }
        let capacity = self.capacity(height);
        let page = self.page.min(self.pages(height) - 1);
        if !self
            .data
            .entries
            .iter()
            .skip(page * capacity)
            .take(capacity)
            .any(|entry| entry.id == id)
        {
            return None;
        }
        self.data.request(id)
    }
    pub fn example() -> Self {
        Self {
            data: Outputs::example(),
            ..Default::default()
        }
    }
    fn capacity(&self, height: i32) -> usize {
        if height <= 0 {
            6
        } else {
            ((height - START - END) / STEP).clamp(1, 6) as usize
        }
    }
    pub fn pages(&self, height: i32) -> usize {
        self.data
            .entries
            .len()
            .div_ceil(self.capacity(height))
            .max(1)
    }
    pub fn reveal_current(&mut self, height: i32) {
        self.page = self
            .data
            .entries
            .iter()
            .position(|v| Some(v.id) == self.data.current)
            .unwrap_or_default()
            / self.capacity(height)
    }
    pub(super) fn height(&self, max: i32) -> i32 {
        let rows = self.data.entries.len().clamp(1, self.capacity(max));
        START + STEP * rows as i32 + END
    }
    pub(super) fn draw(&self, p: &mut Paint, max: i32, status: &str, private: bool) {
        let t = p.t;
        let h = self.height(max);
        p.head_icon(R(10, 9, 32, 32), Action::Outputs(false), Mark::Back, 20);
        p.s.left(
            R(48, 9, W - 98, 32),
            crate::tr!(audio_output_title),
            19,
            700,
            t.ink,
        );
        p.rule(18, 50, W - 36);
        let pages = self.pages(max);
        let page = self.page.min(pages - 1);
        p.s.left(
            R(20, 54, 208, 34),
            crate::tr!(audio_windows_output),
            13,
            550,
            t.muted,
        );
        if pages > 1 {
            if page > 0 {
                p.head_icon(
                    R(222, 55, 30, 30),
                    Action::OutputPage(page - 1),
                    Mark::Back,
                    16,
                )
            }
            p.s.center(
                R(252, 55, 52, 30),
                &format!("{} / {}", page + 1, pages),
                13,
                500,
                t.muted,
            );
            if page + 1 < pages {
                p.head_icon(
                    R(305, 55, 30, 30),
                    Action::OutputPage(page + 1),
                    Mark::Right,
                    16,
                )
            }
        }
        let capacity = self.capacity(max);
        if self.data.entries.is_empty() {
            p.s.center(
                R(18, START, W - 36, STEP - 6),
                if self.loading {
                    crate::tr!(audio_searching)
                } else {
                    crate::tr!(audio_no_outputs)
                },
                14,
                500,
                t.muted,
            );
        }
        for (i, d) in self
            .data
            .entries
            .iter()
            .skip(page * capacity)
            .take(capacity)
            .enumerate()
        {
            let active = self.data.current == Some(d.id);
            let pending = self.pending == Some(d.id);
            let r = R(14, START + STEP * i as i32, W - 28, 50);
            let action = Action::UseOutput(d.id);
            if !active && self.pending.is_none() {
                p.target(r, action)
            }
            let bg = if active {
                blend(t.surface, t.ink, 0.08)
            } else if p.hover == Some(action) {
                t.raised
            } else {
                t.surface
            };
            p.s.fill(r, 15, bg);
            let mark = if private {
                Mark::Speaker
            } else {
                output_mark(&d.name)
            };
            let circle = R(24, r.1 + 8, 34, 34);
            p.s.fill(
                circle,
                17,
                if active {
                    t.accent
                } else {
                    blend(bg, t.ink, 0.075)
                },
            );
            p.s.mark(
                circle.inset(7),
                mark,
                if active { t.contrast } else { t.muted },
            );
            let has_duplicate = !private
                && !d.name.is_empty()
                && self
                    .data
                    .entries
                    .iter()
                    .any(|e| e.id != d.id && e.name == d.name);
            let number = page * capacity + i + 1;
            let name = if private {
                std::borrow::Cow::Owned(crate::tr!(audio_numbered_output, number = number))
            } else if has_duplicate {
                std::borrow::Cow::Owned(format!("{number}  {}", d.name))
            } else {
                d.display_name(number)
            };
            // Separate a driver name from its label when provided by Windows.
            let (top, detail) = name
                .strip_suffix(')')
                .and_then(|n| n.split_once(" ("))
                .unwrap_or((&name, ""));
            let split = !detail.is_empty();
            let y = if split { r.1 + 3 } else { r.1 + 13 };
            p.s.left(R(69, y, 232, 24), top, 14, 600, t.ink);
            if split {
                p.s.left(R(69, r.1 + 25, 232, 20), detail, 12, 500, t.muted)
            }
            let icon = if pending {
                Mark::Clock
            } else if active {
                Mark::Check
            } else {
                Mark::Right
            };
            p.s.mark(
                R(308, r.1 + 16, 18, 18),
                icon,
                if active || pending { t.ink } else { t.dim },
            );
        }
        let note = if !status.is_empty() {
            status
        } else if self.pending.is_some() {
            crate::tr!(audio_checking_output)
        } else {
            crate::tr!(audio_mic_unchanged)
        };
        p.s.center(
            R(12, h - END - 3, W - 24, 24),
            note,
            12,
            500,
            if status.is_empty() { t.dim } else { t.warning },
        );
        p.link(
            R(17, h - 46, W - 34, 34),
            Action::SoundSettings,
            crate::tr!(audio_sound_settings),
            Mark::Open,
        );
    }
}
fn output_mark(name: &str) -> Mark {
    let name = name.to_lowercase();
    if [
        "headset",
        "headphone",
        "earbud",
        "airpods",
        "наушник",
        "гарнитур",
    ]
    .iter()
    .any(|v| name.contains(v))
    {
        Mark::Headphones
    } else if name.contains("bluetooth") {
        Mark::Bluetooth
    } else {
        Mark::Speaker
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotplug_cannot_activate_a_keyboard_target_on_another_page() {
        let mut menu = OutputMenu::example();
        let target = menu.data.entries[1].id;
        let height = 220;
        menu.page = 1;
        assert!(menu.request(target, height).is_some());
        menu.data.entries.swap(1, 2);
        assert!(menu.request(target, height).is_none());
        menu.page = 2;
        assert!(menu.request(target, height).is_some());
        menu.pending = Some(target);
        assert!(menu.request(target, height).is_none());
    }
}
