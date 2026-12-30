//! Taskbar transport buttons. The full player remains available from the cover.
use super::{Density, Settings, Widget};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaButton {
    Previous,
    Play,
    Next,
    Favorite,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerButtons {
    pub previous: bool,
    pub play: bool,
    pub next: bool,
    pub favorite: bool,
}
impl PlayerButtons {
    pub const PLAY_ONLY: Self = Self {
        previous: false,
        play: true,
        next: false,
        favorite: false,
    };
    pub fn enabled(self, which: MediaButton) -> bool {
        match which {
            MediaButton::Previous => self.previous,
            MediaButton::Play => self.play,
            MediaButton::Next => self.next,
            MediaButton::Favorite => self.favorite,
        }
    }
    pub fn toggle(&mut self, which: MediaButton) {
        let key = match which {
            MediaButton::Previous => &mut self.previous,
            MediaButton::Play => &mut self.play,
            MediaButton::Next => &mut self.next,
            MediaButton::Favorite => &mut self.favorite,
        };
        *key = !*key;
    }
}
impl Default for PlayerButtons {
    fn default() -> Self {
        Self {
            previous: true,
            play: true,
            next: true,
            favorite: true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ButtonSets {
    pub regular: PlayerButtons,
    pub mini: PlayerButtons,
}
impl Default for ButtonSets {
    fn default() -> Self {
        Self {
            regular: PlayerButtons::default(),
            mini: PlayerButtons::PLAY_ONLY,
        }
    }
}
impl Settings {
    pub fn player_buttons(&self) -> PlayerButtons {
        if self.widget_size(Widget::Player) == Density::Mini {
            self.buttons.mini
        } else {
            self.buttons.regular
        }
    }
    pub fn player_buttons_mut(&mut self) -> &mut PlayerButtons {
        if self.widget_size(Widget::Player) == Density::Mini {
            &mut self.buttons.mini
        } else {
            &mut self.buttons.regular
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mini_and_standard_player_button_sets_survive_switching_and_restarting() {
        let mut cfg = Settings::default();
        assert_eq!(cfg.player_buttons(), PlayerButtons::default());
        cfg.player_buttons_mut().toggle(MediaButton::Previous);
        cfg.set_widget_size(Widget::Player, Density::Mini);
        assert_eq!(cfg.player_buttons(), PlayerButtons::PLAY_ONLY);
        cfg.player_buttons_mut().toggle(MediaButton::Favorite);
        cfg.set_widget_size(Widget::Player, Density::Compact);
        let mut restart = super::super::decode_settings(serde_json::to_value(&cfg).unwrap());
        assert_eq!(
            restart.player_buttons(),
            PlayerButtons {
                previous: false,
                ..PlayerButtons::default()
            }
        );
        restart.set_widget_size(Widget::Player, Density::Mini);
        assert_eq!(
            restart.player_buttons(),
            PlayerButtons {
                favorite: true,
                ..PlayerButtons::PLAY_ONLY
            }
        );
    }
}
