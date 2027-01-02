//! One taskbar scale, stored in the slots that an older Barlets can read.
//! The original player slot now encodes label visibility and is never a size.
use super::{Density, Settings, Widget};

const ICONS: [Widget; 8] = [
    Widget::Speed,
    Widget::Mixer,
    Widget::Speaker,
    Widget::Microphone,
    Widget::Downloads,
    Widget::Brightness,
    Widget::Timers,
    Widget::System,
];

impl Settings {
    /// read_mini_widgets accepts each icon slot at most once.
    fn base_scale(&self) -> Option<Density> {
        let scale = match self.mini_widgets.len() {
            0 => Density::Full,
            n if n == ICONS.len() => Density::Mini,
            _ => return None,
        };
        (self.density[Widget::Battery as usize] == scale
            && self.density[Widget::Limits as usize] == scale)
            .then_some(scale)
    }

    /// Keep a mixed legacy profile unchanged until the first explicit choice.
    pub fn panel_scale(&self) -> Option<Density> {
        self.base_scale()
            .filter(|&v| self.indicators_match_scale(v))
    }

    pub(crate) fn mini_player(&self) -> bool {
        self.base_scale() == Some(Density::Mini)
    }

    pub fn set_panel_scale(&mut self, scale: Density) {
        if scale == Density::Compact {
            return;
        }
        self.set_widget_size(Widget::Battery, scale);
        self.set_widget_size(Widget::Limits, scale);
        self.mini_widgets.clear();
        if scale == Density::Mini {
            self.mini_widgets.extend(ICONS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        charge::{Change, Icon, Scope, Space, Weight},
        model::BatteryStyle,
        quota::CLIENTS,
        storage::{decode_settings, layout_compat},
    };

    fn roundtrip(cfg: &Settings) -> Settings {
        let raw = layout_compat::encode(cfg).unwrap();
        decode_settings(serde_json::from_slice(&raw).unwrap())
    }

    #[test]
    fn scaling_keeps_player_content_and_invisible_widgets_in_sync() {
        for (artist, title) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut cfg = Settings::first_run();
            cfg.set_player_artist(artist);
            cfg.set_player_title(title);
            assert!(!cfg.downloads && !cfg.speed);
            let default = cfg.clone();
            for size in [Density::Mini, Density::Full] {
                cfg.set_panel_scale(size);
                cfg = roundtrip(&cfg);
                assert_eq!(cfg.panel_scale(), Some(size));
                assert_eq!(cfg.mini_player(), size == Density::Mini);
                for widget in crate::layout::ALL {
                    if widget != Widget::Player {
                        assert_eq!(cfg.widget_size(widget), size);
                    }
                }
                assert_eq!((cfg.player_artist(), cfg.player_title()), (artist, title));
                assert_eq!(cfg.player_buttons(), default.player_buttons());
                assert_eq!(cfg.positions, default.positions);
                assert_eq!(cfg.screens, default.screens);
                assert_eq!(cfg.control_gap, default.control_gap);
            }
            assert_eq!(cfg, default);
        }
    }

    #[test]
    fn legacy_mixed_scale_waits_for_a_choice_and_keeps_unrelated_style_fields() {
        let mut cfg = Settings::first_run();
        let device = Scope::Bluetooth;
        cfg.adjust(device, Change::Icon(Icon::Third));
        cfg.adjust_limit(Some(0), Change::Weight(Weight::Fine));
        cfg.adjust_limit(Some(0), Change::Style(BatteryStyle::Contour));
        cfg.adjust(device, Change::Space(Space::Tight));
        let base = cfg.clone();
        assert_eq!(cfg.panel_scale(), Some(Density::Full));
        cfg.adjust_limit(Some(0), Change::Size(Density::Mini));
        assert_eq!(cfg.panel_scale(), None);
        cfg.adjust(device, Change::Size(Density::Compact));
        cfg.set_widget_size(Widget::Mixer, Density::Mini);
        cfg.set_widget_size(Widget::Battery, Density::Compact);
        let mut loaded = roundtrip(&cfg);
        assert_eq!(loaded, cfg);
        assert_eq!(loaded.panel_scale(), None);
        loaded.set_panel_scale(Density::Compact);
        assert_eq!(loaded, cfg);
        for size in [Density::Mini, Density::Full] {
            loaded.set_panel_scale(size);
            loaded = roundtrip(&loaded);
            assert_eq!(loaded.panel_scale(), Some(size));
            assert_eq!(loaded.look(device).size, size);
            for i in 0..CLIENTS.len() {
                assert_eq!(loaded.limit_look(Some(i)).size, size);
            }
        }
        assert_eq!(loaded, base);
    }
}
