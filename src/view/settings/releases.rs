//! Offline release summaries. Clicking a version only changes the settings page.
use super::*;
use crate::updates::{Release, Version};

impl Release {
    fn title(self) -> &'static str {
        match self {
            Self::V0110 => crate::tr!(release_title_0110),
            Self::V019 => crate::tr!(release_title_019),
            Self::V018 => crate::tr!(release_title_018),
            Self::V017 => crate::tr!(release_title_017),
            Self::V016 => crate::tr!(release_title_016),
            Self::V015 => crate::tr!(release_title_015),
            Self::V014 => crate::tr!(release_title_014),
            Self::V013 => crate::tr!(release_title_013),
        }
    }

    fn changes(self) -> impl Iterator<Item = (Section, &'static str)> {
        use crate::i18n::{Key, text};
        use Section::*;
        let entries: &'static [(Section, Key)] = match self {
            Self::V0110 => &[
                (Devices, Key::release_0110_sleep),
                (Alerts, Key::release_0110_updated),
            ],
            Self::V019 => &[
                (Appearance, Key::release_019_monitor),
                (Panel, Key::release_019_edge),
            ],
            Self::V018 => &[
                (Appearance, Key::release_018_brightness),
                (Panel, Key::release_018_tools),
                (Player, Key::release_018_player),
                (Downloads, Key::release_018_queue),
                (Limits, Key::release_018_limits),
            ],
            Self::V017 => &[
                (Player, Key::release_017_effects),
                (Devices, Key::release_017_devices),
                (Player, Key::release_017_browser),
                (Panel, Key::release_017_menus),
                (General, Key::release_017_nav),
            ],
            Self::V016 => &[
                (Sound, Key::release_016_volume),
                (Player, Key::release_016_motion),
                (Player, Key::release_016_player),
                (Panel, Key::release_016_hover),
                (General, Key::release_016_defaults),
            ],
            Self::V015 => &[
                (Player, Key::release_015_player),
                (Panel, Key::release_015_hover),
                (Limits, Key::release_015_ai),
                (General, Key::release_015_general),
                (Alerts, Key::release_015_alerts),
            ],
            Self::V014 => &[
                (Downloads, Key::release_014_downloads),
                (Panel, Key::release_014_display),
                (Sound, Key::release_014_sound),
                (Limits, Key::release_014_ai),
                (Devices, Key::release_014_devices),
            ],
            Self::V013 => &[
                (Panel, Key::release_013_displays),
                (Player, Key::release_013_music),
                (Devices, Key::release_013_battery),
                (Sound, Key::release_013_mixer),
                (Network, Key::release_013_network),
            ],
        };
        entries.iter().map(|&(section, key)| (section, text(key)))
    }
    fn date_label(self) -> String {
        match self.published() {
            Some(date) => date.format(crate::tr!(release_date)).to_string(),
            None => crate::tr!(release_preview).into(),
        }
    }
}

impl Ui {
    fn release_icon(&self, p: &mut Paint, r: R, release: Release) {
        if release.version() != Version::current() {
            p.s.mark(r, Mark::Package, p.t.muted);
            return;
        }
        // Keep the SVG white in both themes. A fine edge separates it from light cards.
        p.s.styled_mark(r, Mark::Star, 0xffffff, 0., None);
        let edge = if self.cfg.light { p.t.ink } else { 0xffffff };
        p.s.styled_mark(r, Mark::Star, edge, 0.85, None);
    }

    pub(super) fn release_history(&self, p: &mut Paint, b: Body, top: i32) {
        let t = p.t;
        let (x, y, w) = (b.x, b.y + top, b.w);
        p.rule(x, y, w);
        let label = crate::tr!(release_history);
        let font = indicators::caption_size(p.s, label, w - 104, 17, 660);
        p.s.left(R(x, y + 9, w - 104, 32), label, font, 660, t.ink);
        p.link(
            R(x + w - 94, y + 9, 94, 32),
            Action::Releases,
            "GitHub",
            Mark::Open,
        );
        const ROW: i32 = 60;
        let card = R(x, y + 49, w, ROW * 2);
        p.s.fill(card, 16, t.surface);
        for (i, release) in Release::ALL.into_iter().take(2).enumerate() {
            let at = card.1 + i as i32 * ROW;
            let act = Action::Detail(Detail::Release(release));
            let bounds = R(x, at, w, ROW);
            p.target(bounds, act);
            if p.hover == Some(act) {
                p.s.fill(bounds.inset(2), 14, blend(t.surface, t.ink, 0.06));
            }
            if i != 0 {
                p.rule(x + 46, at, w - 62);
            }
            let mid = at + ROW / 2;
            self.release_icon(p, R(x + 14, mid - 10, 20, 20), release);
            p.s.mark(R(x + w - 28, mid - 8, 16, 16), Mark::Right, t.muted);

            // Reserve a separate column for published dates, even for the active build.
            let mut width = w - 84;
            if release.published().is_some() {
                let date = release.date_label();
                let date_w = p.s.text_width(&date, 12, 520) + 3;
                p.s.right(
                    R(x + w - 38 - date_w, at, date_w, ROW),
                    &date,
                    12,
                    520,
                    t.dim,
                );
                width -= date_w + 12;
            }
            let title = format!("Barlets {}", release.version());
            let (a, b) = split_note(p.s, release.title(), width);
            let start = mid - if b.is_empty() { 20 } else { 28 };
            p.s.left(R(x + 46, start, width, 21), &title, 14, 660, t.ink);
            p.s.left(R(x + 46, start + 21, width, 17), a, 12, 500, t.dim);
            if !b.is_empty() {
                p.s.left(R(x + 46, start + 38, width, 17), b, 12, 500, t.dim);
            }
        }
    }

    pub(super) fn release_details(&self, p: &mut Paint, b: Body, release: Release) {
        let t = p.t;
        let (x, y, w) = (b.x, b.y, b.w);
        let title = format!("Barlets {}", release.version());
        let published = release.published().is_some();
        let width = w - 48 - if published { 104 } else { 0 };
        self.release_icon(p, R(x + 6, y + 93, 24, 24), release);
        p.s.left(R(x + 48, y + 81, width, 30), &title, 20, 680, t.ink);
        let subtitle = release.date_label();
        let size = indicators::caption_size(p.s, &subtitle, width, 12, 540);
        p.s.left(R(x + 48, y + 110, width, 20), &subtitle, size, 540, t.dim);
        if published {
            p.link(
                R(x + w - 95, y + 87, 95, 34),
                Action::Releases,
                "GitHub",
                Mark::Open,
            );
        }
        for (idx, (section, text)) in release.changes().enumerate() {
            let (name, mark, _) = section.info();
            let at = y + 145 + idx as i32 * 60;
            p.s.fill(R(x, at + 2, 36, 36), 12, t.surface);
            p.s.mark(R(x + 8, at + 10, 20, 20), mark, t.ink);
            let (left, right) = split_note(p.s, text, w - 48);
            let at = if right.is_empty() { at } else { at - 7 };
            p.s.left(R(x + 48, at, w - 48, 20), name, 14, 630, t.ink);
            p.s.left(R(x + 48, at + 21, w - 48, 17), left, 12, 500, t.dim);
            if !right.is_empty() {
                p.s.left(R(x + 48, at + 38, w - 48, 17), right, 12, 500, t.dim);
            }
        }
        p.rule(x, y + 447, w);
        for (previous, entry) in [(true, release.older()), (false, release.newer())] {
            let Some(other) = entry else {
                continue;
            };
            let r = R(if previous { x } else { x + w - 94 }, y + 460, 94, 34);
            let action = Action::Detail(Detail::Release(other));
            let caption = other.version().to_string();
            if previous {
                p.button(r, action, t.surface, 17);
                p.s.mark(R(x + 11, r.1 + 9, 16, 16), Mark::Back, t.muted);
                p.s.center(R(x + 22, r.1, 66, r.3), &caption, 13, 580, t.ink);
            } else {
                p.link(r, action, &caption, Mark::Right);
            }
        }
    }
}

/// Balance a short localized note over at most two lines. Prefer a space
/// near the middle. Scripts without word spacing break on a character.
fn split_note<'a>(s: &Surface, text: &'a str, width: i32) -> (&'a str, &'a str) {
    if s.text_width(text, 12, 500) < width {
        return (text, "");
    }
    let mid = text.len() / 2;
    let words = text
        .match_indices(' ')
        .map(|(idx, _)| idx)
        .min_by_key(|i| i.abs_diff(mid));
    let cut = words
        .filter(|&i| i.abs_diff(mid) <= text.len() / 5)
        .unwrap_or_else(|| {
            text.char_indices()
                .map(|(i, _)| i)
                .take_while(|i| *i <= mid)
                .last()
                .unwrap_or(0)
        });
    let (a, b) = text.split_at(cut);
    (a.trim_end(), b.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Language};

    #[test]
    fn preview_status_fits_the_narrowest_card_in_every_language() {
        let previous = i18n::language();
        let width = 404 - super::super::NARROW - 32 - 76;
        for dpi in [96, 120, 144, 192] {
            let s = Surface::new(404, 64, dpi).unwrap();
            for language in Language::ALL {
                i18n::set_language(language);
                for (label, font, weight) in [
                    (crate::tr!(release_preview), 14, 660),
                    (crate::tr!(cfg_preview_updates), 12, 520),
                ] {
                    assert!(
                        s.text_width(label, font, weight) < width,
                        "{language:?} {dpi} {label}"
                    );
                }
            }
        }
        i18n::set_language(previous);
    }

    #[test]
    fn release_notes_keep_twelve_point_text_at_minimum_width() {
        let baseline = i18n::language();
        let mut too_long = std::collections::BTreeSet::new();
        let width = 404 - super::super::NARROW - 32 - 48;
        for dpi in [96, 120, 144, 192] {
            let surface = Surface::new(404, 64, dpi).unwrap();
            for language in Language::ALL {
                if language == Language::System {
                    continue;
                }
                i18n::set_language(language);
                for release in Release::ALL {
                    for (section, description) in release.changes() {
                        let (a, b) = split_note(&surface, description, width);
                        assert_eq!(
                            a.chars()
                                .chain(b.chars())
                                .filter(|c| !c.is_whitespace())
                                .count(),
                            description.chars().filter(|c| !c.is_whitespace()).count()
                        );
                        for line in [a, b] {
                            let need = surface.text_width(line, 12, 500);
                            if need >= width {
                                too_long
                                    .insert(format!("{language:?} {release:?} {section:?} {line}"));
                            }
                        }
                    }
                }
            }
        }
        i18n::set_language(baseline);
        assert!(
            too_long.is_empty(),
            "{}",
            too_long.into_iter().collect::<Vec<_>>().join("\n")
        );
    }
}
