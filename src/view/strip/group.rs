//! A single taskbar child, with an independent clickable area per session.
//! The monitor may offer less space than the ideal layout. The cover and
//! progress take priority over transport shortcuts and long labels.
use super::*;
use crate::{canvas::EffectSpec, media::Timeline, music::Player};

const CAPTION_INSET: i32 = 10;
const TOGGLE_WIDTH: i32 = 25;
const MULTI_BTN_W: i32 = 21;
const MULTI_BTN_MINI_W: i32 = 19;

#[derive(Clone, Copy)]
struct Segment {
    area: R,
    art: R,
    open: R,
    controls: [Option<(R, Transport)>; 3],
    text: R,
}

impl Segment {
    #[cfg(test)]
    fn first_control(&self) -> Option<R> {
        self.controls.into_iter().flatten().next().map(|(r, _)| r)
    }
}

fn surface_width(s: &Surface) -> i32 {
    (s.size().0 as f64 * 96. / s.dpi as f64).round() as i32
}

impl Ui {
    fn group_has_labels(&self) -> bool {
        self.players.len() <= 4 && (self.cfg.player_artist() || self.cfg.player_title())
    }

    fn group_caption<'a>(&self, track: &'a Track) -> (&'a str, i32, Option<&'a str>) {
        let title = self.cfg.player_title();
        let by = if self.cfg.private_view() {
            self.artist_label_for(track)
        } else if track.artist.trim().is_empty() {
            Player::from_label(track.name).map_or(track.name, Player::caption)
        } else {
            &track.artist
        };
        let label = if !title {
            by
        } else if self.cfg.private_view() {
            Self::caption_for(track)
        } else if track.title.trim().is_empty() {
            crate::tr!(music_untitled)
        } else {
            &track.title
        };
        let size = if self.cfg.mini_player() { 12 } else { 13 };
        (
            label,
            size,
            (title && self.cfg.player_artist()).then_some(by),
        )
    }

    pub(super) fn control_spacing(&self, preview: bool) -> i32 {
        let gap = if preview {
            self.gap_preview.unwrap_or(self.cfg.control_gap)
        } else {
            self.cfg.control_gap
        };
        i32::from(gap.min(32))
    }

    pub fn group_widths(&self) -> [i32; 4] {
        self.group_widths_on(None)
    }

    fn group_widths_on(&self, preview: Option<&Surface>) -> [i32; 4] {
        let n = self.players.len() as i32;
        if n < 2 {
            return [0; 4];
        }
        let mini = self.cfg.mini_player();
        let cfg_buttons = self.cfg.player_buttons();
        let btn_count = super::transports(cfg_buttons).count() as i32;
        let any_ctrl = btn_count > 0
            && self
                .players
                .iter()
                .any(|(t, _)| super::transports(cfg_buttons).any(|a| t.allows(t.revision, a)));
        let multi_w = if mini { MULTI_BTN_MINI_W } else { MULTI_BTN_W };
        let full_ctrl_w = if !any_ctrl {
            0
        } else if btn_count == 1 {
            TOGGLE_WIDTH
        } else {
            btn_count * multi_w
        };
        let minimum = if mini { 30 } else { 34 };
        let single_button = if any_ctrl {
            if mini { 54 } else { 60 }
        } else {
            minimum
        };
        let all_buttons = if any_ctrl && btn_count > 1 {
            (if mini { 24 } else { 28 }) + 8 + full_ctrl_w
        } else {
            single_button
        };
        let labels = self.group_has_labels();
        let limit = i32::from(self.cfg.title_limit.clamp(72, 256));
        let expanded = if labels && self.cfg.fit_title {
            // Equal cells keep the transport and effect boundaries independent
            // of session order. Measure once during layout, never on a clock tick.
            let longest = self
                .players
                .iter()
                .map(|(track, _)| {
                    let (label, size, by) = self.group_caption(track);
                    if let Some(s) = preview {
                        s.text_width(label, size, 600)
                            .max(by.map_or(0, |name| s.text_width(name, 11, 500)))
                    } else if let Some(name) = by {
                        let [first, second] =
                            crate::canvas::label_widths([(label, size, 600), (name, 11, 500)]);
                        first.max(second)
                    } else {
                        crate::canvas::label_width(label, size, 600)
                    }
                })
                .max()
                .unwrap_or_default();
            let text = (longest + 2).clamp(12, limit);
            let tail = if any_ctrl {
                let trailing = if self.cfg.controls_left {
                    2
                } else {
                    (text + 9) / 10
                };
                full_ctrl_w + trailing + self.control_spacing(preview.is_some())
            } else {
                2
            };
            let art = if mini { 24 } else { 28 };
            art + CAPTION_INSET + text + tail
        } else if labels {
            let ideal = match n {
                2 => 196,
                3 => 149,
                4 => 114,
                _ => all_buttons,
            };
            ideal.min(limit + all_buttons).max(all_buttons)
        } else {
            all_buttons
        };
        let medium = expanded
            .min(if btn_count > 1 {
                if mini { 108 } else { 124 }
            } else if mini {
                98
            } else {
                110
            })
            .max(single_button);
        [expanded, medium, single_button, minimum].map(|each| n * each.min(456 / n).max(minimum))
    }

    fn cells(
        &self,
        width: i32,
        height: i32,
        preview: bool,
    ) -> impl Iterator<Item = (Segment, &Track, Option<Timeline>)> {
        let count = self.players.len() as i32;
        let mini = self.cfg.mini_player();
        let labels = self.group_has_labels();
        let mut wanted = [Transport::Toggle; 3];
        let mut wanted_len = 0usize;
        for action in super::transports(self.cfg.player_buttons()) {
            wanted[wanted_len] = action;
            wanted_len += 1;
        }
        let multi_w = if mini { MULTI_BTN_MINI_W } else { MULTI_BTN_W };
        let gap = self.control_spacing(preview);
        let leading = self.cfg.controls_left;
        let fit = self.cfg.fit_title;
        let min_text = if fit { 12 } else { 37 };
        let limit = i32::from(self.cfg.title_limit.clamp(72, 256));
        let oy = (height - 40) / 2;
        self.players
            .iter()
            .enumerate()
            .map(move |(idx, (track, line))| {
                let left = width * idx as i32 / count;
                let right = width * (idx as i32 + 1) / count;
                let w = right - left;
                let size = if mini || w < 60 { 24 } else { 28 };
                let has_allowed = wanted[..wanted_len]
                    .iter()
                    .any(|&a| track.allows(track.revision, a));
                let mut controls = [None; 3];
                let ctrl_total = if !has_allowed || w < 52 {
                    0
                } else if wanted_len > 1 && w >= size + 8 + wanted_len as i32 * multi_w {
                    let total = wanted_len as i32 * multi_w;
                    let start_x = if leading { left } else { right - total };
                    for (k, &action) in wanted[..wanted_len].iter().enumerate() {
                        controls[k] =
                            Some((R(start_x + k as i32 * multi_w, 0, multi_w, height), action));
                    }
                    total
                } else {
                    let primary = if wanted[..wanted_len].contains(&Transport::Toggle)
                        && track.allows(track.revision, Transport::Toggle)
                    {
                        Transport::Toggle
                    } else {
                        wanted[..wanted_len]
                            .iter()
                            .copied()
                            .find(|&a| track.allows(track.revision, a))
                            .unwrap()
                    };
                    let single_w = if w < 60 { 21 } else { TOGGLE_WIDTH };
                    let x = if leading { left } else { right - single_w };
                    controls[0] = Some((R(x, 0, single_w, height), primary));
                    single_w
                };
                let start = if leading { left + ctrl_total } else { left };
                let open = R(start, 0, w - ctrl_total, height);
                let available = open.2 - size - CAPTION_INSET;
                let prefix = if leading && fit && ctrl_total > 0 {
                    gap
                } else {
                    0
                };
                let text_width = if !leading && fit && ctrl_total > 0 {
                    // Invert text + ceil(text / 10) using this monitor's slot.
                    (available - gap) * 10 / 11
                } else {
                    available - prefix - 2
                };
                let text = if labels && text_width >= min_text {
                    R(
                        start + prefix + size + CAPTION_INSET,
                        oy,
                        text_width.min(limit),
                        40,
                    )
                } else {
                    R(0, 0, 0, 0)
                };
                let inset = if text.2 == 0 {
                    (open.2 - size) / 2
                } else {
                    5 + prefix
                };
                let art = R(
                    start + inset,
                    oy + (40 - size) / 2 - i32::from(self.cfg.media_progress && line.is_some()),
                    size,
                    size,
                );
                (
                    Segment {
                        area: R(left, 0, w, height),
                        art,
                        open,
                        controls,
                        text,
                    },
                    track,
                    *line,
                )
            })
    }

    pub(super) fn paint_group(&self, p: &mut Paint, preview: Option<R>) {
        let t = p.t;
        let (x, y, width, height, light) = if let Some(row) = preview {
            let w = self.group_widths_on(Some(p.s))[0].min(row.2 - 12);
            p.s.fill(row, 16, t.surface);
            (
                row.0 + (row.2 - w) / 2,
                row.1 + (row.3 - 40) / 2,
                w,
                40,
                self.cfg.light,
            )
        } else {
            (
                0,
                0,
                surface_width(p.s),
                super::surface_height(p.s),
                self.light_bar,
            )
        };
        let oy = (height - 40) / 2;
        let shift = |r: R| R(r.0 + x, r.1 + y, r.2, r.3);
        for (cell, track, line) in self.cells(width, height, preview.is_some()) {
            let Segment {
                area,
                art,
                open,
                controls,
                text,
            } = cell;
            let (art, text) = (shift(art), shift(text));
            if preview.is_some() && track.playing {
                self.preview_background(p, shift(area), art, track);
            }
            if area.0 != 0 {
                p.s.fill(
                    shift(R(area.0, oy + 10, 1, 20)),
                    1,
                    blend(t.bg, t.ink, 0.19),
                );
            }
            if preview.is_none() {
                p.target(open, Action::OpenPlayer(track.session_id));
            }
            self.paint_track_content(p, track, [art, text], light, |p, track| {
                if text.2 > 0 {
                    let (label, size, by) = self.group_caption(track);
                    let r = if by.is_some() {
                        R(text.0, y + oy + 4, text.2, 18)
                    } else {
                        text
                    };
                    // The group cap and a custom gap can leave a title one or
                    // two glyphs short. Use one smaller text step if it fits whole.
                    let size = if p.s.text_width(label, size, 600) >= r.2
                        && p.s.text_width(label, size - 1, 600) < r.2
                    {
                        size - 1
                    } else {
                        size
                    };
                    p.s.left(r, label, size, 600, t.ink);
                    if let Some(by) = by {
                        p.s.left(R(text.0, y + oy + 21, text.2, 16), by, 11, 500, t.muted);
                    }
                }
            });
            if self.strip_art(track).is_some()
                && let Some(brand) = Self::brand_for(track)
            {
                let badge = R(art.0 + art.2 - 11, art.1 + art.3 - 11, 14, 14);
                p.s.fill(badge, 7, t.bg);
                self.paint_player_brand(p.s, badge.inset(1), brand, Some(track.name), light);
            }
            if preview.is_none() {
                self.paint_player_level(p, track, art);
            }
            self.track_progress(p, art, y + oy, track, line);
            for (r, action) in controls.into_iter().flatten() {
                let allowed = track.allows(track.revision, action);
                if preview.is_none() {
                    if allowed {
                        let act = Action::PlayerControl(track.revision, action);
                        p.target(r, act);
                        if p.hover == Some(act) {
                            p.transport_hover(shift(r));
                        }
                    } else {
                        p.target(r, Action::OpenPlayer(track.session_id));
                    }
                }
                p.control_icon(
                    self,
                    track,
                    shift(r),
                    action,
                    if allowed { t.ink } else { t.dim },
                );
            }
        }
    }

    pub(in crate::view) fn group_effect(&self, s: &mut Surface, t: Theme) {
        let sh = super::surface_height(s);
        let oy = (sh - 40) / 2;
        for (index, (cell, track, line)) in self.cells(surface_width(s), sh, false).enumerate() {
            if self.player_opacity(index, track) == 0 {
                continue;
            }
            let cover = if self.cfg.artwork_colors {
                self.track_art(track).map(|data| data.as_slice())
            } else {
                None
            };
            let art_image = self.strip_art(track);
            let freeze_cover_interior = self.track_fading()
                || self
                    .player_level
                    .is_some_and(|l| l.session == track.session_id && l.phase > 0);
            let progress = (self.cfg.media_progress
                && track.source.is_some()
                && line.is_some_and(|v| v.total_ms > 0))
            .then_some(R(cell.art.0 + 2, oy + 37, cell.art.2 - 4, 2));
            let badge = (self.strip_art(track).is_some()
                && Player::from_label(track.name).is_some())
            .then_some(R(
                cell.art.0 + cell.art.2 - 11,
                cell.art.1 + cell.art.3 - 11,
                14,
                14,
            ));
            s.prepare_player_effect(
                index,
                cell.area,
                EffectSpec {
                    art: cell.art,
                    leading_controls: cell.open.0 > cell.area.0,
                    style: self.cfg.effect,
                    accent: t.accent,
                    light: self.light_bar,
                    art_image,
                    freeze_cover_interior,
                    protect: [progress, badge],
                },
                cover,
                index as u32 * 37,
            );
        }
    }

    pub(in crate::view) fn track_progress(
        &self,
        p: &mut Paint,
        art: R,
        y: i32,
        track: &Track,
        line: Option<Timeline>,
    ) {
        if !self.cfg.media_progress || track.source.is_none() {
            return;
        }
        let Some(line) = line.filter(|v| v.total_ms > 0) else {
            return;
        };
        let w = art.2 - 4;
        let x = art.0 + 2;
        let at_ms = self.player_position(track, line);
        let fill = progress_pixels(Timeline { at_ms, ..line }, false, self.clock_ms, w);
        let t = p.t;
        // A short rail follows the artwork. Leave the two caption baselines
        // entirely clear. The expanded player retains the full-width scrubber.
        p.s.fill(R(x, y + 37, w, 2), 1, blend(t.bg, t.ink, 0.24));
        if fill > 0 {
            p.s.fill(
                R(x, y + 37, fill, 2),
                1,
                if self.visual_playing(track) {
                    t.accent
                } else {
                    t.muted
                },
            );
        }
    }
}

fn progress_pixels(line: Timeline, playing: bool, now: i64, w: i32) -> i32 {
    let p = line.elapsed(now, playing);
    (p.saturating_mul(i64::from(w)) / line.total_ms.max(1)).clamp(0, i64::from(w)) as i32
}

fn next_pixel(line: Timeline, playing: bool, now: i64, width: i32) -> Option<u32> {
    if !playing || line.rate_milli <= 0 || width <= 0 || line.total_ms <= 0 {
        return None;
    }
    let current = progress_pixels(line, true, now, width);
    if current >= width {
        return None;
    }
    let w = i64::from(width);
    let at = (line
        .total_ms
        .saturating_mul(i64::from(current + 1))
        .saturating_add(w - 1))
        / w;
    let delta = at.saturating_sub(line.elapsed(now, true));
    let rate = i64::from(line.rate_milli);
    let ms = delta.saturating_mul(1000).saturating_add(rate - 1) / rate;
    Some(ms.clamp(250, 60_000) as u32)
}
impl Ui {
    /// Wake only at the next visible DIP, including when animation is disabled.
    pub fn progress_delay(&self, width: i32, now: i64) -> Option<u32> {
        if !self.cfg.media_progress || !self.cfg.media {
            return None;
        }
        if self.players.is_empty() {
            self.track.source?;
            let art = Self::cover_rect(
                self.cfg.density[Widget::Player as usize],
                self.cfg.mini_player(),
            );
            return next_pixel(self.timeline?, self.track.playing, now, art.2 - 4);
        }
        self.cells(width, 40, false)
            .filter_map(|(c, t, line)| next_pixel(line?, t.playing, now, c.art.2 - 4))
            .min()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn group(count: u64) -> Ui {
        let mut ui = Ui::demo(0);
        ui.cfg.multiple_players = true;
        ui.cfg.fit_title = true;
        ui.cfg.control_gap = 0;
        ui.track.title = "Sol".into();
        ui.track.artist = "A".into();
        for i in 1..=count {
            let mut t = ui.track.clone();
            t.session_id = i;
            t.revision = 100 + i;
            ui.players.push((t, ui.timeline));
        }
        ui
    }

    #[test]
    fn both_group_control_sides_keep_cover_buttons_and_session_targets_independent() {
        for controls_left in [true, false] {
            for scale in [Density::Full, Density::Mini] {
                let mut ui = group(2);
                ui.cfg.controls_left = controls_left;
                ui.cfg.set_panel_scale(scale);
                let before: Vec<_> = ui
                    .cells(ui.group_widths()[0], 40, false)
                    .map(|(c, _, _)| c)
                    .collect();
                ui.players[0].0.title = "A longer title ".repeat(20);
                let after: Vec<_> = ui
                    .cells(ui.group_widths()[0], 40, false)
                    .map(|(c, _, _)| c)
                    .collect();
                for (a, b) in before.iter().zip(&after) {
                    assert_eq!((a.art.2, a.art.3), (b.art.2, b.art.3));
                    for ((x, _), (y, _)) in
                        a.controls.iter().flatten().zip(b.controls.iter().flatten())
                    {
                        assert_eq!(x.2, y.2);
                        if controls_left {
                            assert_eq!(x.0 - a.area.0, y.0 - b.area.0);
                        }
                    }
                }
                for width in ui.group_widths() {
                    for dpi in [96, 144, 192] {
                        let mut surface = Surface::new(width, 40, dpi).unwrap();
                        let hits =
                            ui.draw(&mut surface, Some(Page::Strip(Widget::Player)), 0, None);
                        for x in 0..width {
                            assert_eq!(hits.0.iter().filter(|(r, _)| r.hit(x, 20)).count(), 1);
                        }
                        for (cell, track, _) in ui.cells(width, 40, false) {
                            for x in cell.area.0..cell.area.0 + cell.area.2 {
                                assert_eq!(hits.wheel_player(x), Some(track.session_id));
                            }
                            assert_eq!(
                                hits.hit(cell.art.0, 20),
                                Some(Action::OpenPlayer(track.session_id))
                            );
                            for (r, action) in cell.controls.into_iter().flatten() {
                                if controls_left {
                                    assert!(
                                        r.0 + r.2 <= cell.art.0,
                                        "{r:?} must precede {:?}",
                                        cell.art
                                    );
                                } else {
                                    assert!(r.0 >= cell.art.0 + cell.art.2);
                                }
                                assert_eq!(
                                    hits.hit(r.0, 20),
                                    Some(Action::PlayerControl(track.revision, action))
                                );
                            }
                            if cell.text.2 > 0 {
                                assert_eq!(
                                    hits.hit(cell.text.0, 20),
                                    Some(Action::OpenPlayer(track.session_id))
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn grouped_fit_measures_only_visible_lines_and_respects_the_gap() {
        for n in 2..=4 {
            let mut ui = group(n);
            if n == 4 {
                // With 4 players, three 21-DIP buttons already approach the 456 DIP cap.
                *ui.cfg.player_buttons_mut() = PlayerButtons::PLAY_ONLY;
            }
            let narrow = ui.group_widths()[0];
            ui.cfg.control_gap = 8;
            assert_eq!(ui.group_widths()[0], narrow + 8 * n as i32);
            ui.cfg.control_gap = 0;
            ui.players[1].0.artist = "Wide name".into();
            assert!(ui.group_widths()[0] > narrow);
            ui.cfg.set_player_artist(false);
            assert_eq!(ui.group_widths()[0], narrow);
            ui.players[0].0.title = "Longer song".into();
            assert!(ui.group_widths()[0] > narrow);
            ui.cfg.fit_title = false;
            let fixed = ui.group_widths();
            ui.players[0].0.title = "Sol".into();
            ui.cfg.control_gap = 32;
            assert_eq!(ui.group_widths(), fixed);
        }
    }

    #[test]
    fn preview_gap_moves_only_the_preview_and_artist_only_uses_the_primary_font() {
        let mut ui = group(2);
        ui.cfg.controls_left = false;
        ui.cfg.set_player_title(false);
        ui.players[0].0.title = "Invisible ".repeat(10);
        ui.players[1].0.artist = "Summer Echo".into();
        for (scale, size) in [(Density::Full, 13), (Density::Mini, 12)] {
            ui.cfg.set_panel_scale(scale);
            let live = ui.group_widths();
            let s = Surface::new(460, 54, 144).unwrap();
            let measured = s.text_width("Summer Echo", size, 600) + 2;
            let natural = crate::canvas::label_width("Summer Echo", size, 600) + 2;
            ui.gap_preview = Some(0);
            let start = ui.group_widths_on(Some(&s))[0];
            ui.gap_preview = Some(27);
            let preview = ui.group_widths_on(Some(&s))[0];
            assert_eq!(preview, start + 2 * 27);
            assert_eq!(ui.group_widths(), live);
            for (width, drag, gap, text) in
                [(live[0], false, 0, natural), (preview, true, 27, measured)]
            {
                for (cell, _, _) in ui.cells(width, 40, drag) {
                    let caption = cell.text;
                    assert_eq!(caption.2, text);
                    assert_eq!(
                        cell.first_control().unwrap().0 - caption.0 - caption.2,
                        gap + (text + 9) / 10
                    );
                }
            }
        }
    }

    #[test]
    fn grouped_limit_applies_to_text_and_no_gap_is_reserved_without_buttons() {
        let mut ui = group(2);
        ui.cfg.title_limit = 96;
        ui.players[0].0.title = "Long ".repeat(20);
        // Turning off play alone keeps Previous and Next visible in multi-player mode.
        ui.cfg.player_buttons_mut().play = false;
        let two_btn = ui.group_widths();
        for (cell, _, _) in ui.cells(two_btn[0], 40, false) {
            let kinds: Vec<_> = cell
                .controls
                .into_iter()
                .flatten()
                .map(|(_, a)| a)
                .collect();
            assert_eq!(kinds, [Transport::Previous, Transport::Next]);
        }
        // Turning off all buttons removes the transport block and its gap completely.
        *ui.cfg.player_buttons_mut() = PlayerButtons {
            previous: false,
            play: false,
            next: false,
        };
        let widths = ui.group_widths();
        ui.cfg.control_gap = 32;
        assert_eq!(ui.group_widths(), widths);
        for (cell, _, _) in ui.cells(widths[0], 40, false) {
            assert_eq!(cell.text.2, 96);
            assert!(cell.first_control().is_none());
            assert_eq!(cell.open, cell.area);
        }
        ui.cfg.set_player_artist(false);
        ui.cfg.set_player_title(false);
        assert_eq!(ui.group_widths(), [widths[3]; 4]);
    }

    #[test]
    fn every_fallback_routes_cover_and_transport_to_its_own_session() {
        for n in 2..=4 {
            let mut ui = group(n);
            ui.players[0].0.title = "Long ".repeat(30);
            ui.players[1].0.previous = false;
            ui.players[1].0.toggle = false;
            ui.players[1].0.next = false;
            ui.cfg.control_gap = 32;
            let widths = ui.group_widths();
            assert!(widths[0] <= 456 && widths.windows(2).all(|pair| pair[0] >= pair[1]));
            for (tier, width) in widths.into_iter().enumerate() {
                let mut s = Surface::new(width, 40, 120).unwrap();
                let hits = ui.draw(&mut s, Some(Page::Strip(Widget::Player)), 0, None);
                for x in 0..width {
                    let track = &ui.players[(x * n as i32 / width) as usize].0;
                    assert_eq!(hits.wheel_player(x), Some(track.session_id));
                    let open = Action::OpenPlayer(track.session_id);
                    let action = hits.hit(x, 20).unwrap();
                    assert!(
                        action == open
                            || matches!(
                                action,
                                Action::PlayerControl(rev, tr)
                                    if rev == track.revision && track.allows(rev, tr)
                            ),
                        "unexpected {action:?} at x={x} width={width} n={n}"
                    );
                    assert!(hits.glance(x, 20).is_none());
                }
                for (cell, t, _) in ui.cells(width, 40, false) {
                    assert!(
                        cell.open.0 <= cell.art.0
                            && cell.art.0 + cell.art.2 <= cell.open.0 + cell.open.2
                    );
                    assert_eq!(
                        hits.hit(cell.art.0, 20),
                        Some(Action::OpenPlayer(t.session_id))
                    );
                    for (r, tr) in cell.controls.into_iter().flatten() {
                        let expected = if t.allows(t.revision, tr) {
                            Action::PlayerControl(t.revision, tr)
                        } else {
                            Action::OpenPlayer(t.session_id)
                        };
                        assert_eq!(hits.hit(r.0, 20), Some(expected));
                    }
                }
                if tier == 0 && n <= 3 {
                    let t0 = &ui.players[0].0;
                    for tr in [Transport::Previous, Transport::Toggle, Transport::Next] {
                        assert!(
                            hits.contains(Action::PlayerControl(t0.revision, tr)),
                            "missing {tr:?} for n={n} width={width}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn strip_clock_sleeps_until_visible_progress_changes() {
        let mut line = Ui::demo(0).timeline.unwrap();
        line.at_ms = 0;
        assert_eq!(next_pixel(line, true, 0, 20), Some(10_000));
        assert_eq!(next_pixel(line, false, 0, 20), None);
        assert_eq!(progress_pixels(line, true, 9_999, 20), 0);
        assert_eq!(progress_pixels(line, true, 10_000, 20), 1);
        assert_eq!(progress_pixels(line, false, 10_000, 20), 0);
        assert_eq!(next_pixel(line, true, line.total_ms, 20), None);
        line.rate_milli = 2000;
        assert_eq!(next_pixel(line, true, 500, 20), Some(4_500));
        line.total_ms = 0;
        assert_eq!(next_pixel(line, true, 0, 20), None);
    }
}
