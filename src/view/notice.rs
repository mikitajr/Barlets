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
            Notice::Battery { items, preview } => {
                let tone = t.warning;
                p.s.mark(R(16, 12, 22, 22), Mark::Low, tone);
                p.s.left(R(48, 9, 175, 27), "Низкий заряд", 16, 670, t.ink);
                if *preview {
                    p.s.right(R(201, 9, 78, 27), "Пример", 12, 550, t.dim);
                }
                for (i, item) in items.iter().take(4).enumerate() {
                    let top = 42 + i as i32 * 48;
                    let mark = R(16, top + 9, 22, 22);
                    if let Some(device) = item.device {
                        p.s.peripheral(mark, device, t.muted);
                    } else {
                        p.s.mark(mark, Mark::Bluetooth, t.muted);
                    }
                    p.s.left(R(48, top, 198, 26), item.label(), 14, 550, t.ink);
                    p.s.right(R(245, top, 62, 26), &item.value(), 14, 680, tone);
                    p.meter(R(48, top + 32, w - 67, 5), item.percent, tone, false);
                }
            }
            Notice::Update { version } => {
                p.s.mark(R(16, 12, 22, 22), Mark::Refresh, t.accent);
                p.s.left(R(48, 9, 220, 27), "Обновление Barlets", 16, 660, t.ink);
                p.s.left(
                    R(18, 43, w - 36, 22),
                    &format!("Доступна версия {version}"),
                    14,
                    600,
                    t.ink,
                );
                p.s.left(
                    R(18, 66, w - 36, 22),
                    "Открыть настройки обновлений",
                    13,
                    500,
                    t.dim,
                );
                p.s.mark(R(w - 37, 68, 17, 17), Mark::Right, t.dim);
            }
        }
    }
}
