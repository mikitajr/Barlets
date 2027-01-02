//! A single device picker, reachable from Appearance, Battery and Sound.
//! The live tile and the small previews share the actual taskbar renderer.
use super::*;
use crate::charge::Scope;

impl Ui {
    pub(super) fn icon_weight_row(&self, p: &mut Paint, b: Body, dy: i32, title: &str) {
        let width = (b.w - 118).min(236);
        let label = R(b.x, b.y + dy, b.w - width - 8, 36);
        let size = indicators::caption_size(p.s, title, label.2, b.text(), 550);
        p.s.left(label, title, size, 550, p.t.ink);
        p.choices(
            b.end(dy, width),
            &[
                (crate::tr!(icons_regular), Action::ThinIcons(false)),
                (crate::tr!(icons_thin), Action::ThinIcons(true)),
            ],
            Some(Action::ThinIcons(self.cfg.thin_icons)),
        );
    }

    pub(super) fn device_gallery_link(
        &self,
        p: &mut Paint,
        b: Body,
        dy: i32,
        origin: Option<Scope>,
    ) {
        let t = p.t;
        let r = b.row(dy);
        if let Some(scope) = origin.filter(|s| *s != Scope::Common) {
            let family = DeviceFamily::from_scope(scope);
            let glyph = self.cfg.device_glyph(family);
            let action = Action::Detail(Detail::DeviceIcons(family, origin));
            p.target(r, action);
            if p.hover == Some(action) {
                p.s.fill(r, 11, blend(t.bg, t.ink, 0.06));
            }
            p.s.left(
                R(r.0, r.1, r.2 / 2, 36),
                crate::tr!(charge_icon),
                b.text(),
                500,
                t.ink,
            );
            let name = glyph.design_name(family);
            let x = r.0 + r.2 - 32 - p.s.text_width(name, 13, 550);
            p.s.mark(R(x - 31, r.1 + 7, 22, 22), family.mark(&self.cfg), t.ink);
            p.s.left(R(x, r.1, r.2 - (x - r.0), 36), name, 13, 550, t.muted);
            p.s.mark(R(r.0 + r.2 - 18, r.1 + 10, 16, 16), Mark::Right, t.dim);
            return;
        }
        let count = if origin.is_some() {
            5
        } else {
            DeviceFamily::ALL.len()
        };
        let span = (b.w - 98).min(34 * count as i32);
        let left = b.x + b.w - span;
        let label = R(b.x, r.1, left - b.x - 6, 36);
        let title = crate::tr!(cfg_device_icons);
        let title = if p.s.text_width(title, b.text(), 550) + 22 > label.2 {
            crate::tr!(cfg_devices)
        } else {
            title
        };
        let text = if let Some(Action::Detail(Detail::DeviceIcons(f, _))) = p.hover {
            f.title()
        } else {
            title
        };
        let font = indicators::caption_size(p.s, text, label.2 - 20, b.text(), 550);
        p.s.left(
            R(label.0, label.1, label.2 - 18, 36),
            text,
            font,
            550,
            t.ink,
        );
        let w = p.s.text_width(text, font, 550).min(label.2 - 18);
        p.s.mark(R(label.0 + w + 3, label.1 + 11, 14, 14), Mark::Right, t.dim);
        for (i, &family) in DeviceFamily::ALL[..count].iter().enumerate() {
            let x = left + span * i as i32 / count as i32;
            let right = left + span * (i as i32 + 1) / count as i32;
            let action = Action::Detail(Detail::DeviceIcons(family, origin));
            // The title and the first leading icon share a single keyboard stop.
            let start = if i == 0 { b.x } else { x };
            p.target(R(start, r.1, right - start, 36), action);
            let hot = p.hover == Some(action);
            let center = (x + right) / 2;
            if hot {
                p.s.fill(R(center - 15, r.1 + 3, 30, 30), 10, t.raised);
            }
            p.s.mark(
                R(center - 10, r.1 + 8, 20, 20),
                family.mark(&self.cfg),
                if hot { t.ink } else { t.muted },
            );
        }
    }

    pub(super) fn device_icons(
        &self,
        p: &mut Paint,
        b: Body,
        family: DeviceFamily,
        origin: Option<Scope>,
    ) {
        let t = p.t;
        let tabs = DeviceFamily::ALL.map(|f| ("", Action::Detail(Detail::DeviceIcons(f, origin))));
        p.choices(
            R(b.x, b.y + 74, b.w, 44),
            &tabs,
            Some(Action::Detail(self.detail)),
        );
        let selected = self.cfg.device_glyph(family);
        let (preview, art) = match p.hover {
            Some(Action::Detail(Detail::DeviceIcons(f, _))) => (f, self.cfg.device_glyph(f)),
            Some(Action::DeviceGlyph(f, choice)) if family == f => (family, choice),
            Some(Action::ResetDeviceGlyph(f)) if family == f => (family, DeviceGlyph::default()),
            _ => (family, selected),
        };
        let card = R(b.x, b.y + 132, b.w, 76);
        p.s.fill(card, 16, t.surface);
        let title = preview.title();
        let text_w = b.w - 148;
        let size = indicators::caption_size(p.s, title, text_w, 16, 650);
        p.s.left(
            R(card.0 + 17, card.1 + 12, text_w, 26),
            title,
            size,
            650,
            t.ink,
        );
        p.s.left(
            R(card.0 + 17, card.1 + 38, text_w, 23),
            art.design_name(preview),
            13,
            500,
            t.muted,
        );
        let sample = R(card.0 + card.2 - 122, card.1 + 18, 108, 40);
        let thin = if let Some(Action::ThinIcons(thin)) = p.hover {
            thin
        } else {
            self.cfg.thin_icons
        };
        p.s.set_thin_icons(thin);
        self.device_preview(p, sample, preview, art);
        p.s.set_thin_icons(self.cfg.thin_icons);

        let gap = 8;
        let step = (b.w + gap) / 4;
        for (i, choice) in DeviceGlyph::ALL.into_iter().enumerate() {
            let row = i as i32 / 4;
            let col = i as i32 % 4;
            let x = b.x + step * col;
            let width = if col == 3 { b.x + b.w - x } else { step - gap };
            let r = R(x, b.y + 222 + row * 73, width, 65);
            let action = Action::DeviceGlyph(family, choice);
            let hot = p.hover == Some(action);
            p.target(r, action);
            let on = selected == choice;
            let (fill, ink) = if on {
                (t.accent, t.contrast)
            } else if hot {
                (blend(t.surface, t.ink, 0.095), t.ink)
            } else {
                (t.surface, t.ink)
            };
            p.s.fill(r, 15, fill);
            if on {
                p.s.mark(R(x + width - 21, r.1 + 7, 13, 13), Mark::Check, ink);
            }
            p.s.mark(
                R(x + width / 2 - 16, r.1 + 16, 32, 32),
                Mark::Device(family, choice),
                ink,
            );
        }
        p.rule(b.x, b.y + 453, b.w);
        self.icon_weight_row(p, b, 470, crate::tr!(cfg_all_icons));
    }

    fn device_preview(&self, p: &mut Paint, area: R, family: DeviceFamily, glyph: DeviceGlyph) {
        let t = p.t;
        let mark = Mark::Device(family, glyph);
        if matches!(family, DeviceFamily::Microphone | DeviceFamily::Speaker) {
            let widget = if family == DeviceFamily::Speaker {
                Widget::Speaker
            } else {
                Widget::Microphone
            };
            let size = self.cfg.widget_size(widget);
            let box_at = |x| Self::icon_rect(R(x, area.1, 40, 40), size, 20);
            p.s.mark(box_at(area.0 + 16), mark, t.ink);
            p.s.fill(R(area.0 + 61, area.1 + 10, 1, 20), 0, t.edge);
            p.s.muted_device(box_at(area.0 + 67), mark, t.warning, Some(t.surface));
        } else {
            let look = self.cfg.look(family.scope());
            let charge = equipment::charge_at(super::gallery::example(76), p.now);
            let ink = charge.color(t, self.cfg.low_level, self.cfg.light);
            let w = indicators::Gauge::device(look).width();
            p.device_tile_mark(
                R(area.0 + area.2 - w - 4, area.1, w, 40),
                mark,
                charge,
                look,
                ink,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::tests::{disjoint_controls, render};

    fn sample() -> Ui {
        let mut ui = Ui::demo(1_798_538_400);
        ui.section = Section::Appearance;
        ui.cfg.battery = true;
        ui.cfg.microphone = true;
        ui.cfg.speaker = true;
        ui.reduced = true;
        ui
    }

    #[test]
    fn one_picker_for_all_families_works_from_each_entry_point() {
        for (width, dpi) in [(404, 96), (624, 120), (706, 144)] {
            let mut ui = sample();
            ui.max_width = width;
            let home = disjoint_controls(&ui, dpi);
            for family in DeviceFamily::ALL {
                let detail = Detail::DeviceIcons(family, None);
                assert!(home.contains(Action::Detail(detail)));
                ui.detail = detail;
                let list = disjoint_controls(&ui, dpi);
                for tab in DeviceFamily::ALL {
                    assert!(list.contains(Action::Detail(Detail::DeviceIcons(tab, None))));
                }
                for (i, glyph) in DeviceGlyph::ALL.into_iter().enumerate() {
                    let id = list
                        .0
                        .iter()
                        .position(|v| v.1 == Action::DeviceGlyph(family, glyph))
                        .unwrap();
                    if i < 8 {
                        let next = list.adjacent_style(id, true).unwrap();
                        assert_eq!(
                            list.0[next].1,
                            Action::DeviceGlyph(family, DeviceGlyph::ALL[i + 4])
                        );
                        assert_eq!(list.adjacent_style(next, false), Some(id));
                    }
                }
                for action in [
                    Action::ThinIcons(true),
                    Action::ThinIcons(false),
                    Action::Detail(Detail::Main),
                    Action::ResetDeviceGlyph(family),
                ] {
                    assert!(list.contains(action), "{family:?} {action:?}");
                }
            }
            ui.detail = Detail::Main;
            ui.section = Section::Sound;
            let audio = disjoint_controls(&ui, dpi);
            for f in [DeviceFamily::Microphone, DeviceFamily::Speaker] {
                assert!(audio.contains(Action::Detail(Detail::DeviceIcons(f, None))));
            }
            ui.section = Section::Devices;
            for scope in [
                Scope::Common,
                Scope::Bluetooth,
                Scope::Device(Peripheral::Keyboard),
            ] {
                ui.detail = Detail::Battery(scope);
                let battery = disjoint_controls(&ui, dpi);
                let detail = Detail::DeviceIcons(DeviceFamily::from_scope(scope), Some(scope));
                assert!(battery.contains(Action::Detail(detail)));
                ui.detail = detail;
                assert!(
                    disjoint_controls(&ui, dpi).contains(Action::Detail(Detail::Battery(scope)))
                );
            }
        }
    }

    #[test]
    fn hovering_changes_only_the_sample_and_not_the_saved_device() {
        let mut ui = sample();
        let family = DeviceFamily::Controller;
        ui.detail = Detail::DeviceIcons(family, None);
        let before = ui.cfg.clone();
        let page = Some(Page::Settings);
        let (mut surface, _) = render(&ui, page, 96);
        let baseline = surface.pixels().to_vec();
        let w = surface.size().0;
        ui.draw(
            &mut surface,
            page,
            0,
            Some(Action::DeviceGlyph(family, DeviceGlyph::Fourth)),
        );
        surface.finish();
        assert!(baseline[132 * w..208 * w] != surface.pixels()[132 * w..208 * w]);
        assert_eq!(ui.cfg, before);
        ui.draw(&mut surface, page, 0, None);
        surface.finish();
        assert!(surface.pixels() == baseline);
    }

    #[test]
    fn active_and_muted_audio_preserve_every_design_and_the_exact_mute_target() {
        let mut ui = sample();
        for (family, widget) in [
            (DeviceFamily::Microphone, Widget::Microphone),
            (DeviceFamily::Speaker, Widget::Speaker),
        ] {
            for thin in [false, true] {
                ui.cfg.thin_icons = thin;
                let mut shapes = Vec::new();
                for glyph in DeviceGlyph::ALL {
                    ui.cfg.icons.devices.set(family, glyph);
                    for muted in [false, true] {
                        let device = if widget == Widget::Microphone {
                            &mut ui.audio.mic
                        } else {
                            &mut ui.audio.output
                        };
                        let audio = device.as_mut().unwrap();
                        audio.muted = muted;
                        let expected = Action::Mute(audio.id);
                        let (surface, hits) = render(&ui, Some(Page::Strip(widget)), 96);
                        assert_eq!(hits.hit(10, 20), Some(expected));
                        assert!(
                            !shapes.iter().any(|a: &Vec<u32>| a == surface.pixels()),
                            "{family:?} {glyph:?} {thin} {muted}"
                        );
                        shapes.push(surface.pixels().to_vec());
                    }
                }
            }
        }
    }

    #[test]
    fn a_controller_and_an_anonymous_bluetooth_accessory_are_independent() {
        use crate::devices::bluetooth::Accessory;
        let mut ui = sample();
        ui.cfg.enabled_devices = [false; 3];
        ui.devices.1.clear();
        ui.cfg.bluetooth = true;
        ui.accessories = vec![
            Accessory {
                key: 1,
                name: "DualSense Wireless Controller".into(),
                percent: 90,
            },
            Accessory {
                key: 2,
                name: "Accessory".into(),
                percent: 90,
            },
        ];
        let strips = |u: &Ui| {
            let (s, _) = render(u, Some(Page::Strip(Widget::Battery)), 120);
            assert_eq!(u.battery_tiles().count(), 2);
            let mut parts = [Vec::new(), Vec::new()];
            let w = s.size().0;
            let cut = u.battery_tiles().next().unwrap().0.scaled(120).right as usize;
            for row in s.pixels().chunks_exact(w) {
                parts[0].extend_from_slice(&row[..cut]);
                parts[1].extend_from_slice(&row[cut..]);
            }
            parts
        };
        let original = strips(&ui);
        ui.cfg
            .icons
            .devices
            .set(DeviceFamily::Controller, DeviceGlyph::Twelfth);
        let swapped = strips(&ui);
        assert!(original[0] != swapped[0] && original[1] == swapped[1]);
        ui.cfg
            .icons
            .devices
            .set(DeviceFamily::Bluetooth, DeviceGlyph::Fifth);
        let both = strips(&ui);
        assert!(swapped[0] == both[0] && swapped[1] != both[1]);
    }
}
