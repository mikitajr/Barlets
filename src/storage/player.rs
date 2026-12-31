use super::{Density, Settings, Widget};

impl Settings {
    pub fn player_artist(&self) -> bool {
        match self.widget_size(Widget::Player) {
            Density::Full => true,
            Density::Compact => self.player_artist_only,
            Density::Mini => false,
        }
    }

    pub fn player_title(&self) -> bool {
        match self.widget_size(Widget::Player) {
            Density::Full => true,
            Density::Compact => !self.player_artist_only,
            Density::Mini => false,
        }
    }

    pub fn set_player_artist(&mut self, show: bool) {
        self.set_player_lines(show, self.player_title());
    }

    pub fn set_player_title(&mut self, show: bool) {
        self.set_player_lines(self.player_artist(), show);
    }

    fn set_player_lines(&mut self, artist: bool, title: bool) {
        // Older versions saved two sets of transport buttons. Opening an old
        // profile must preserve the active set. A label toggle only edits text.
        let buttons = self.player_buttons();
        self.player_artist_only = artist && !title;
        self.density[Widget::Player as usize] = match (artist, title) {
            (true, true) => Density::Full,
            (false, false) => Density::Mini,
            _ => Density::Compact,
        };
        *self.player_buttons_mut() = buttons;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{decode_settings, layout_compat};
    use serde_json::json;

    #[test]
    fn old_player_sizes_retain_their_lines_and_invalid_flags_are_local() {
        for cfg in [Settings::first_run(), Settings::default()] {
            assert!(cfg.player_artist() && cfg.player_title());
        }
        for (size, artist, title) in [
            ("full", true, true),
            ("compact", false, true),
            ("mini", false, false),
        ] {
            let mut profile = json!({"density": [size, "mini", "compact"], "control_gap": 13});
            for flag in [None, Some(json!("invalid")), Some(json!(size != "compact"))] {
                if let Some(flag) = flag {
                    profile["player_artist_only"] = flag;
                }
                let cfg = decode_settings(profile.clone());
                assert_eq!((cfg.player_artist(), cfg.player_title()), (artist, title));
                assert_eq!(cfg.control_gap, 13);
                let saved = serde_json::to_value(cfg).unwrap();
                assert_eq!(saved["density"], profile["density"]);
                assert!(saved.get("player_artist_only").is_none());
            }
        }
    }

    #[test]
    fn changing_text_never_toggles_the_transport_controls() {
        use crate::storage::MediaButton;
        for old in [Density::Full, Density::Mini] {
            let mut cfg = Settings::default();
            cfg.set_widget_size(Widget::Player, old);
            for (artist, title) in [(true, false), (false, false), (false, true), (true, true)] {
                cfg.player_buttons_mut().toggle(MediaButton::Favorite);
                let before = cfg.player_buttons();
                cfg.set_player_artist(artist);
                cfg.set_player_title(title);
                assert_eq!(cfg.player_buttons(), before);
                let saved = layout_compat::encode(&cfg).unwrap();
                cfg = decode_settings(serde_json::from_slice(&saved).unwrap());
                assert_eq!(cfg.player_buttons(), before);
            }
        }
    }

    #[test]
    fn independent_lines_roundtrip_and_select_the_expected_buttons() {
        let mut cfg = Settings::default();
        for (artist, title, size) in [
            (true, false, Density::Compact),
            (false, false, Density::Mini),
            (false, true, Density::Compact),
            (true, true, Density::Full),
        ] {
            cfg.set_player_artist(artist);
            cfg.set_player_title(title);
            let saved = layout_compat::encode(&cfg).unwrap();
            let loaded = decode_settings(serde_json::from_slice(&saved).unwrap());
            assert_eq!(cfg, loaded);
            assert_eq!(
                (loaded.player_artist(), loaded.player_title()),
                (artist, title)
            );
            assert_eq!(loaded.widget_size(Widget::Player), size);
            assert_eq!(
                loaded.player_buttons(),
                if size == Density::Mini {
                    cfg.buttons.mini
                } else {
                    cfg.buttons.regular
                }
            );
        }
        cfg.set_player_title(false);
        cfg.set_widget_size(Widget::Player, Density::Compact);
        assert!(!cfg.player_artist() && cfg.player_title());
    }
}
