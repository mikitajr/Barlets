//! Two logical roles, independent of the order Windows enumerates displays.
//! Store placement and policy, never HWNDs, connector names or display IDs.
use crate::{
    layout::{Anchors, N, Widget, Widths},
    storage::Settings,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(usize)]
pub enum Screen {
    #[default]
    Primary,
    Secondary,
}
impl Screen {
    pub const ALL: [Self; 2] = [Self::Primary, Self::Secondary];
    pub fn other(self) -> Self {
        match self {
            Self::Primary => Self::Secondary,
            Self::Secondary => Self::Primary,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    #[default]
    Primary,
    Secondary,
    Both,
}
impl Route {
    pub fn shows(self, screen: Screen, has_secondary: bool) -> bool {
        if !has_secondary {
            return screen == Screen::Primary;
        }
        match screen {
            Screen::Primary => self != Self::Secondary,
            Screen::Secondary => self != Self::Primary,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeScreen {
    #[default]
    Primary,
    Secondary,
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Display {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub taskbar: bool,
}
impl Display {
    pub fn midpoint(self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
    pub fn connected(self) -> bool {
        self.width > 0 && self.height > 0
    }
    /// Relative position for an extended desktop, including negative origins.
    pub fn side(self, first: Display) -> &'static str {
        if !self.connected() {
            return "Не подключён";
        }
        let (x, y) = self.midpoint();
        let (a, b) = first.midpoint();
        if (x - a).abs() >= (y - b).abs() {
            if x < a { "Слева" } else { "Справа" }
        } else if y < b {
            "Сверху"
        } else {
            "Снизу"
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Screens {
    routes: [Route; N],
    secondary: Option<Anchors>,
    pub notice: NoticeScreen,
}
impl Screens {
    pub fn route(&self, w: Widget) -> Route {
        self.routes[w as usize]
    }
    pub fn filter(&self, screen: Screen, has_secondary: bool, widths: Widths) -> Widths {
        std::array::from_fn(|i| {
            if self.routes[i].shows(screen, has_secondary) {
                widths[i]
            } else {
                0
            }
        })
    }
    pub fn primary_only(&mut self) {
        self.routes.fill(Route::Primary);
        self.notice = NoticeScreen::Primary;
    }
}
impl Settings {
    pub fn positions_for(&self, screen: Screen) -> Anchors {
        match screen {
            Screen::Primary => self.positions,
            Screen::Secondary => self.screens.secondary.unwrap_or(self.positions),
        }
    }
    pub fn place(&mut self, screen: Screen, anchors: Anchors) {
        match screen {
            Screen::Primary => self.positions = anchors,
            Screen::Secondary => self.screens.secondary = Some(anchors),
        }
    }
    pub fn route(&mut self, item: Widget, route: Route) {
        if route != Route::Primary {
            // Snapshot only on first assignment. Subsequent drags on either
            // screen, including while undocked, never move the other layout.
            self.screens.secondary.get_or_insert(self.positions);
        }
        self.screens.routes[item as usize] = route;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::ALL;
    #[test]
    fn all_routes_keep_disabled_widgets_absent_and_never_lose_the_only_copy() {
        let widths = [164, 96, 79, 64, 32, 28];
        for mut pattern in 0..3_usize.pow(N as u32) {
            let mut cfg = Settings::default();
            for w in ALL {
                cfg.route(
                    w,
                    [Route::Primary, Route::Secondary, Route::Both][pattern % 3],
                );
                pattern /= 3;
            }
            for mask in 0..1 << N {
                let input =
                    std::array::from_fn(|i| if mask & (1 << i) != 0 { widths[i] } else { 0 });
                let a = cfg.screens.filter(Screen::Primary, true, input);
                let b = cfg.screens.filter(Screen::Secondary, true, input);
                for i in 0..N {
                    assert_eq!(a[i].max(b[i]), input[i]);
                    assert_eq!(
                        a[i] > 0 && b[i] > 0,
                        input[i] > 0 && cfg.screens.routes[i] == Route::Both
                    );
                }
                assert_eq!(cfg.screens.filter(Screen::Primary, false, input), input);
                assert_eq!(cfg.screens.filter(Screen::Secondary, false, input), [0; N]);
            }
        }
    }
    #[test]
    fn pick_correct_side_for_negative_and_vertical_displays() {
        let base = Display {
            width: 1920,
            height: 1080,
            dpi: 96,
            taskbar: true,
            ..Default::default()
        };
        for (x, y, side) in [
            (-1920, 0, "Слева"),
            (1920, -200, "Справа"),
            (0, -1080, "Сверху"),
            (0, 1080, "Снизу"),
        ] {
            let other = Display { x, y, ..base };
            assert_eq!(other.side(base), side);
        }
        assert!(!Display::default().connected());
    }
}
