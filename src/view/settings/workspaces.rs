//! Panel profiles, portable settings and taskbar visibility rules.
use super::*;
use crate::{
    visibility::{Mode, Threshold},
    workspaces::{FileState, Profile, Transfer},
};

impl Ui {
    pub(super) fn profile_links(&self, p: &mut Paint, b: Body) {
        let half = (b.w - 10) / 2;
        for (i, (mark, label, detail)) in [
            (
                Mark::Profiles,
                self.cfg.workspaces.active.label(),
                Detail::Profiles,
            ),
            (Mark::Eye, crate::tr!(smart_title), Detail::Visibility),
        ]
        .into_iter()
        .enumerate()
        {
            let area = R(b.x + i as i32 * (half + 10), b.y + 84, half, 40);
            let action = Action::Detail(detail);
            p.button(area, action, p.t.surface, 13);
            p.s.mark(R(area.0 + 12, area.1 + 11, 18, 18), mark, p.t.muted);
            let w = half - 63;
            p.s.left(
                R(area.0 + 38, area.1, w, 40),
                label,
                indicators::caption_size(p.s, label, w, 14, 610),
                610,
                p.t.ink,
            );
            p.s.mark(
                R(area.0 + half - 23, area.1 + 12, 16, 16),
                Mark::Right,
                p.t.dim,
            );
        }
    }

    pub(super) fn visibility_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        for (i, (widget, mark, label, hint)) in [
            (
                Widget::Player,
                Mark::Music,
                crate::tr!(screen_player),
                crate::tr!(smart_music),
            ),
            (
                Widget::Microphone,
                Mark::Mic,
                crate::tr!(screen_microphone),
                crate::tr!(smart_mic),
            ),
            (
                Widget::Timers,
                Mark::Timer,
                crate::tr!(timers_title),
                crate::tr!(smart_timers),
            ),
            (
                Widget::Battery,
                Mark::Power,
                crate::tr!(screen_battery),
                crate::tr!(smart_charge),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 89 + 88 * i as i32;
            let act = |mode| Action::Smart(widget, mode);
            let r = b.end(y, (b.w - 120).min(244));
            let w = r.0 - b.x - 33;
            p.s.mark(R(b.x + 1, r.1 + 9, 18, 18), mark, t.muted);
            p.s.left(
                R(b.x + 28, r.1, w, 36),
                label,
                indicators::caption_size(p.s, label, w, b.text(), 600),
                600,
                t.ink,
            );
            p.choices(
                r,
                &[
                    (crate::tr!(cfg_off), act(Mode::Hidden)),
                    (crate::tr!(smart_always), act(Mode::Always)),
                    (crate::tr!(smart_auto), act(Mode::Auto)),
                ],
                Some(act(self.cfg.display_mode(widget))),
            );
            let font = indicators::caption_size(p.s, hint, b.w - 2, 12, 500);
            p.s.left(R(b.x + 1, r.1 + 40, b.w - 2, 20), hint, font, 500, t.dim);
            if i < 3 {
                p.rule(b.x, r.1 + 73, b.w);
            }
        }
        if self.cfg.smart(Widget::Battery) {
            let levels = Threshold::ALL;
            let entries = std::array::from_fn::<_, 4, _>(|i| {
                (
                    ["20%", "30%", "40%", "50%"][i],
                    Action::Threshold(levels[i]),
                )
            });
            p.row(
                b,
                439,
                crate::tr!(smart_threshold),
                &entries,
                Action::Threshold(self.cfg.visibility.threshold),
            );
        }
    }

    pub(super) fn profile_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let action = Action::TransferSettings;
        let confirm = matches!(self.profile_file, FileState::Confirm(..));
        for (i, (profile, mark, description)) in [
            (Profile::Everyday, Mark::Layout, crate::tr!(space_personal)),
            (Profile::Work, Mark::Limits, crate::tr!(space_work_hint)),
            (Profile::Gaming, Mark::Game, crate::tr!(space_gaming_hint)),
            (
                Profile::Recording,
                Mark::Shield,
                crate::tr!(space_recording_hint),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let row = R(b.x, b.y + 82 + 65 * i as i32, b.w, 59);
            let active = self.cfg.workspaces.active == profile;
            let select = Action::Profile(profile);
            if !confirm {
                p.target(row, select);
            }
            if active || p.hover == Some(select) {
                p.s.fill(
                    row,
                    15,
                    if active {
                        t.surface
                    } else {
                        blend(t.bg, t.ink, 0.042)
                    },
                );
            }
            let tile = R(row.0 + 10, row.1 + 11, 36, 36);
            p.s.fill(
                tile,
                12,
                if active {
                    t.ink
                } else {
                    blend(t.bg, t.ink, 0.07)
                },
            );
            p.s.mark(tile.inset(8), mark, if active { t.contrast } else { t.ink });
            let w = row.2 - 96;
            let text = if self.cfg.workspaces.customized(profile) && profile != Profile::Recording {
                crate::tr!(space_personal)
            } else {
                description
            };
            p.s.left(
                R(row.0 + 59, row.1 + 7, w, 23),
                profile.label(),
                15,
                640,
                t.ink,
            );
            p.s.left(
                R(row.0 + 59, row.1 + 30, w, 21),
                text,
                indicators::caption_size(p.s, text, w, 12, 500),
                500,
                t.dim,
            );
            if active {
                p.s.mark(
                    R(row.0 + row.2 - 32, row.1 + 20, 19, 19),
                    Mark::Check,
                    t.ink,
                );
            }
        }

        p.rule(b.x, b.y + 352, b.w);
        let half = (b.w - 10) / 2;
        let left = R(b.x, b.y + 401, half, 38);
        let right = R(b.x + half + 10, left.1, half, 38);
        if let FileState::Confirm(profile, count) = self.profile_file {
            let msg = crate::tr!(space_confirm, profile = profile.label(), keys = count);
            p.s.left(
                R(b.x, b.y + 364, b.w, 29),
                &msg,
                indicators::caption_size(p.s, &msg, b.w, 13, 580),
                580,
                t.ink,
            );
            p.text_button(left, action(Transfer::Cancel), crate::tr!(cfg_cancel));
            p.button(right, action(Transfer::Apply), t.ink, 16);
            p.s.center(right, crate::tr!(space_apply), 13, 620, t.contrast);
            p.small(b, 453, crate::tr!(space_undo_hint));
            return;
        }
        p.group(b, 367, crate::tr!(space_file));
        for (area, how, label, icon) in [
            (
                left,
                Transfer::Export,
                crate::tr!(space_export),
                Mark::Export,
            ),
            (
                right,
                Transfer::Import,
                crate::tr!(space_import),
                Mark::Import,
            ),
        ] {
            let ink = if self.profile_file == FileState::Busy {
                t.dim
            } else {
                p.button(area, action(how), t.surface, 13);
                t.ink
            };
            let w = area.2 - 43;
            let size = indicators::caption_size(p.s, label, w, 14, 610);
            let pack = (p.s.text_width(label, size, 610) + 24).min(area.2 - 16);
            let x = area.0 + (area.2 - pack) / 2;
            p.s.mark(R(x, area.1 + 10, 18, 18), icon, ink);
            p.s.left(R(x + 24, area.1, pack - 23, area.3), label, size, 610, ink);
        }
        let (msg, color) = match self.profile_file {
            FileState::Failed => (crate::tr!(space_failed), t.warning),
            FileState::Exported => (crate::tr!(space_exported), t.muted),
            FileState::Imported => (crate::tr!(space_imported), t.muted),
            FileState::Restored => (crate::tr!(space_restored), t.muted),
            _ => (crate::tr!(space_privacy), t.dim),
        };
        let undo = self.can_undo_import && self.profile_file != FileState::Busy;
        if undo {
            p.text_button(
                b.end(449, 110),
                action(Transfer::Undo),
                crate::tr!(space_undo),
            );
        }
        let w = if undo { b.w - 120 } else { b.w };
        p.s.left(
            R(b.x, b.y + 449, w, 36),
            msg,
            indicators::caption_size(p.s, msg, w, 12, 510),
            510,
            color,
        );
    }
}
