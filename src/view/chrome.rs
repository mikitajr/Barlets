//! Shared colours, shape and title controls for the taskbar flyouts.
use super::*;

pub(super) fn window_theme(light: bool) -> Theme {
    if light {
        Theme {
            levels: None,
            bg: 0xf9f8f5,
            surface: 0xefeeeb,
            raised: 0xe4e3df,
            edge: 0xdad9d6,
            ink: 0x1a1b1e,
            muted: 0x454950,
            dim: 0x65686e,
            accent: 0x1b1b1e,
            warning: 0xb53f18,
            contrast: 0xffffff,
        }
    } else {
        Theme {
            levels: None,
            bg: 0x101013,
            surface: 0x1a1a1f,
            raised: 0x343338,
            edge: 0x303036,
            ink: 0xf8f8f7,
            muted: 0xd5d5da,
            dim: 0xa9abb3,
            accent: 0xf6f6f7,
            warning: 0xff8167,
            contrast: 0x141618,
        }
    }
}

pub(super) fn header_button(
    p: &mut Paint,
    r: R,
    action: Action,
    mark: Mark,
    color: Color,
    bg: Color,
    size: i32,
) {
    p.target(r, action);
    if p.hover == Some(action) {
        p.s.fill(r.inset(1), 7, blend(bg, color, 0.12));
    }
    p.s.mark(
        R(r.0 + (r.2 - size) / 2, r.1 + (r.3 - size) / 2, size, size),
        mark,
        color,
    );
}

impl Paint<'_> {
    pub(super) fn head_icon(&mut self, r: R, action: Action, mark: Mark, size: i32) {
        header_button(self, r, action, mark, self.t.ink, self.t.bg, size);
    }
    pub(super) fn rule(&mut self, x: i32, y: i32, w: i32) {
        self.s.fill(R(x, y, w, 1), 0, self.t.edge);
    }
    pub(super) fn header(&mut self, label: &str) {
        self.header_at(label, 18);
    }
    pub(super) fn header_at(&mut self, label: &str, x: i32) {
        self.s
            .left(R(x, 9, W - 86 - x, 32), label, 19, 700, self.t.ink);
        self.head_icon(
            R(W - 72, 9, 32, 32),
            Action::Open(Page::Settings),
            Mark::Settings,
            19,
        );
        self.head_icon(R(W - 40, 9, 32, 32), Action::Close, Mark::Close, 17);
    }
}
