//! Silent non-activating notifications share the same type, marks and palette as all flyouts.
use super::*;
use crate::notice::Notice;

impl Ui {
    pub(super) fn notification(&self, p: &mut Paint) {
        let Some(notice) = &self.notice else {
            return;
        };
        let (w, h) = notice.size();
        let t = p.t;
        p.head_icon(R(w - 39, 7, 30, 30), Action::HideNotice, Mark::Close, 16);
        p.target(R(0, 0, w - 40, 41), Action::ReadNotice);
        p.target(R(0, 41, w, h - 41), Action::ReadNotice);
        match notice {
            Notice::Time { .. } | Notice::Limits { .. } | Notice::Profile { .. } => {
                let (mark, label) = match notice {
                    Notice::Time { .. } => (Mark::Bell, crate::tr!(timers_title)),
                    Notice::Limits { .. } => (Mark::Limits, crate::tr!(cfg_limits)),
                    _ => (Mark::Profiles, crate::tr!(space_notification)),
                };
                p.s.mark(R(15, 13, 22, 22), mark, t.ink);
                p.s.left(R(48, 9, w - 88, 28), label, 16, 650, t.ink);
                let mut line = |i: i32, text: &str| {
                    let size = indicators::caption_size(p.s, text, w - 64, 13, 520);
                    p.s.left(R(48, 37 + 23 * i, w - 64, 24), text, size, 520, t.muted);
                };
                match notice {
                    Notice::Time { alerts } => {
                        for (i, &alert) in alerts.iter().take(2).enumerate() {
                            line(i as i32, timers::notice_label(alert));
                        }
                    }
                    Notice::Limits { text } => line(0, text),
                    Notice::Profile { profile } => line(0, profile.label()),
                    _ => unreachable!(),
                }
            }
            Notice::Microphone { muted } | Notice::Speaker { muted } => {
                let (family, label) = if matches!(notice, Notice::Microphone { .. }) {
                    (
                        DeviceFamily::Microphone,
                        match muted {
                            Some(true) => crate::tr!(device_mic_off),
                            Some(false) => crate::tr!(device_mic_on),
                            None => crate::tr!(device_mic_unknown),
                        },
                    )
                } else {
                    (
                        DeviceFamily::Speaker,
                        match muted {
                            Some(true) => crate::tr!(device_speaker_off),
                            Some(false) => crate::tr!(device_speaker_on),
                            None => crate::tr!(device_speaker_unknown),
                        },
                    )
                };
                let area = R(15, 12, 22, 22);
                let mark = family.mark(&self.cfg);
                if *muted == Some(true) {
                    p.s.muted_device(area, mark, t.warning, Some(t.bg));
                } else {
                    p.s.mark(
                        area,
                        mark,
                        if muted.is_none() { t.warning } else { t.accent },
                    );
                }
                p.s.left(R(48, 6, w - 90, 34), label, 14, 630, t.ink);
            }
            Notice::Battery { items, preview } => {
                let tone = t.warning;
                p.s.mark(R(16, 12, 22, 22), Mark::Low, tone);
                let title_width = if *preview { 145 } else { w - 95 };
                p.s.left(
                    R(48, 9, title_width, 27),
                    crate::tr!(device_low_charge),
                    16,
                    670,
                    t.ink,
                );
                if *preview {
                    p.s.right(
                        R(201, 9, 78, 27),
                        crate::tr!(device_preview),
                        12,
                        550,
                        t.dim,
                    );
                }
                for (i, item) in items.iter().take(4).enumerate() {
                    let top = 42 + i as i32 * 48;
                    let mark = R(16, top + 9, 22, 22);
                    let family = item.device.map_or_else(
                        || DeviceFamily::accessory(item.label()),
                        |d| DeviceFamily::from_scope(crate::charge::Scope::Device(d)),
                    );
                    p.s.mark(mark, family.mark(&self.cfg), t.muted);
                    p.s.left(
                        R(48, top, 194, 26),
                        if self.cfg.private_view() {
                            crate::tr!(charge_devices)
                        } else {
                            item.label()
                        },
                        14,
                        550,
                        t.ink,
                    );
                    let tone = t.levels.map_or(tone, |scale| scale.ink(item.percent));
                    p.s.right(R(249, top, 58, 26), &item.value(), 14, 680, tone);
                    p.meter(R(48, top + 32, w - 67, 5), item.percent, tone, false);
                }
            }
            Notice::Updated => {
                p.s.mark(R(15, 13, 22, 22), Mark::Done, t.ink);
                let title = crate::tr!(update_installed);
                let font = indicators::caption_size(p.s, title, w - 88, 16, 650);
                p.s.left(R(48, 9, w - 88, 28), title, font, 650, t.ink);
                let version = env!("CARGO_PKG_VERSION");
                let width = p.s.text_width(version, 13, 550) + 4;
                p.s.left(R(48, 37, width, 24), version, 13, 550, t.muted);
                let label = if crate::updates::Release::current().is_some() {
                    crate::tr!(release_notes)
                } else {
                    crate::tr!(cfg_updates)
                };
                let link = R(60 + width, 37, w - width - 100, 24);
                let font = indicators::caption_size(p.s, label, link.2, 13, 600);
                p.s.right(link, label, font, 600, t.ink);
                p.s.mark(R(w - 34, 41, 16, 16), Mark::Right, t.muted);
            }
            Notice::Update { version } => {
                p.s.mark(R(16, 12, 22, 22), Mark::Refresh, t.accent);
                p.s.left(R(48, 9, 220, 27), crate::tr!(device_update), 16, 660, t.ink);
                p.s.left(
                    R(18, 43, w - 36, 22),
                    &crate::tr!(device_version, version = version),
                    14,
                    600,
                    t.ink,
                );
                p.s.left(
                    R(18, 66, w - 63, 22),
                    crate::tr!(device_update_settings),
                    13,
                    500,
                    t.dim,
                );
                p.s.mark(R(w - 37, 68, 17, 17), Mark::Right, t.dim);
            }
        }
    }
}
