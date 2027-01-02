//! A single toolbar. Collapse the optional captions before shrinking the title.
use super::*;

impl Ui {
    pub(super) fn settings_header(&self, p: &mut Paint, b: Body, close_x: i32) {
        let close = R(close_x, b.y + 20, 32, 32);
        if !matches!(self.detail, Detail::Main | Detail::PlayerLook) {
            p.head_icon(
                R(b.x - 5, b.y + 20, 32, 32),
                if matches!(self.detail, Detail::Widget(_) | Detail::Daylight) && self.can_back {
                    Action::Back
                } else {
                    Action::Detail(self.detail.parent())
                },
                Mark::Back,
                20,
            );
            let name = match self.detail {
                Detail::Widget(_) => crate::tr!(panel_widgets),
                Detail::Daylight => crate::tr!(brightness_schedule),
                Detail::Battery(_) => crate::tr!(charge_gallery),
                Detail::DeviceIcons(..) => crate::tr!(cfg_device_icons),
                Detail::LimitStyle(_) => crate::tr!(limit_gallery),
                Detail::Accounts => crate::tr!(cfg_profiles),
                Detail::Bluetooth => "Bluetooth",
                Detail::Screens => crate::tr!(cfg_displays),
                Detail::Profiles => crate::tr!(space_title),
                Detail::Visibility => crate::tr!(smart_title),
                Detail::Music => crate::tr!(cfg_sources),
                Detail::History => crate::tr!(dl_history),
                Detail::Release(_) => crate::tr!(release_notes),
                Detail::Main | Detail::PlayerLook => unreachable!(),
            };
            let refresh = match self.detail {
                Detail::Accounts if self.commands.iter().any(|v| *v) => {
                    Some((Action::Refresh(usize::MAX), self.refreshing))
                }
                Detail::Music => Some((Action::RefreshMusic, false)),
                Detail::Bluetooth if self.cfg.battery && self.cfg.bluetooth => {
                    Some((Action::ReadDevices, self.probing))
                }
                Detail::History if !self.download_panel.confirming => Some((
                    Action::Download(DownloadAction::RefreshHistory),
                    self.download_panel.loading,
                )),
                _ => None,
            };
            if let Some((action, blocked)) = refresh {
                self.refresh_button(
                    p,
                    R(close.0 - 128, b.y + 20, 118, 32),
                    action,
                    Some(crate::tr!(cfg_rescan_list)),
                    blocked,
                );
            }
            let title_w = b.w
                - if refresh.is_some() {
                    200
                } else if self.detail == Detail::Daylight {
                    132
                } else if matches!(
                    self.detail,
                    Detail::Battery(_)
                        | Detail::LimitStyle(_)
                        | Detail::Screens
                        | Detail::DeviceIcons(..)
                        | Detail::Widget(_)
                ) {
                    180
                } else {
                    72
                };
            let name = if self.detail == Detail::History && p.s.text_width(name, 16, 700) > title_w
            {
                crate::tr!(history_title)
            } else {
                name
            };
            let font =
                indicators::caption_size(p.s, name, title_w, if b.w < 360 { 18 } else { 22 }, 700);
            p.s.left(R(b.x + 34, b.y + 16, title_w, 40), name, font, 700, p.t.ink);
            if self.detail == Detail::Daylight {
                let on = self
                    .daylight
                    .as_ref()
                    .map_or(self.cfg.daylight.enabled, |e| e.draft.enabled);
                p.switch(
                    R(close.0 - 60, b.y + 17, 46, 38),
                    Action::Daylight(crate::brightness::schedule::Edit::Toggle),
                    on,
                );
            }
            if let Detail::Widget(widget) = self.detail {
                p.text_button(
                    R(close.0 - 112, b.y + 20, 104, 32),
                    Action::WidgetStyle(crate::storage::WidgetChange::Reset(widget)),
                    crate::tr!(cfg_reset),
                );
            }
            if let Detail::DeviceIcons(family, _) = self.detail {
                p.text_button(
                    R(close.0 - 112, b.y + 20, 104, 32),
                    Action::ResetDeviceGlyph(family),
                    crate::tr!(cfg_reset),
                );
            }
            if self.detail == Detail::Screens {
                p.text_button(
                    R(close.0 - 112, b.y + 20, 104, 32),
                    Action::AllPrimary,
                    crate::tr!(cfg_primary),
                );
            }
            if matches!(self.detail, Detail::Battery(_) | Detail::LimitStyle(_)) {
                let button = if matches!(
                    self.detail,
                    Detail::Battery(crate::charge::Scope::Common) | Detail::LimitStyle(None)
                ) {
                    crate::tr!(cfg_reset)
                } else {
                    crate::tr!(cfg_inherit)
                };
                p.text_button(
                    R(close.0 - 112, b.y + 20, 104, 32),
                    Action::Tune(crate::charge::Change::Reset),
                    button,
                );
            }
        } else {
            self.main_header(p, b, close);
        }
        p.head_icon(close, Action::Close, Mark::Close, 19);
        if !matches!(self.detail, Detail::Battery(_) | Detail::LimitStyle(_)) {
            p.rule(b.x, b.y + 68, b.w);
        }
    }

    fn main_header(&self, p: &mut Paint, b: Body, close: R) {
        let (title, _, page) = self.section.info();
        let back = self
            .section
            .parent()
            .map(Action::GoTo)
            .or(self.can_back.then_some(Action::Back));
        let mut left = b.x;
        if let Some(action) = back {
            p.head_icon(R(b.x - 5, b.y + 20, 32, 32), action, Mark::Back, 20);
            left += 36;
        }

        let mut right = close.0 - 8;
        let size = if b.w < 380 { 19 } else { 22 };
        let min_title = p.s.text_width(title, size.min(18), 700) + 10;
        let room = right - left - min_title;
        let mut take = |width: i32| {
            let slot = R(right - width, b.y + 19, width, 34);
            right -= width + 6;
            slot
        };
        match self.section {
            Section::Panel => {
                let action = Action::Detail(Detail::Screens);
                if room < 186 {
                    p.head_icon(take(34), action, Mark::Layout, 19);
                } else {
                    p.link(take(111), action, crate::tr!(cfg_displays), Mark::Right);
                }
                let toggle = take(66);
                p.s.mark(
                    R(toggle.0, toggle.1 + 8, 18, 18),
                    if self.cfg.locked {
                        Mark::Lock
                    } else {
                        Mark::Unlock
                    },
                    if self.cfg.locked { p.t.ink } else { p.t.dim },
                );
                p.switch(toggle, Action::Lock, self.cfg.locked);
            }
            Section::App if self.program.configurable() => {
                self.refresh_button(
                    p,
                    take(118),
                    Action::CheckNow,
                    Some(crate::tr!(cfg_check)),
                    self.program.activity != crate::updates::Activity::Idle,
                );
            }
            Section::Alerts => {
                p.link(
                    take(104),
                    Action::TestNotice,
                    crate::tr!(cfg_preview),
                    Mark::Bell,
                );
            }
            Section::Hotkeys => {
                take(48);
                self.hotkey_count(p, b);
            }
            _ => {
                if let Some(page) = page {
                    let profiles = self.section == Section::Limits && self.offers_accounts();
                    let refresh = page == Page::Battery && self.cfg.battery;
                    let style = match self.section {
                        Section::Devices if self.device_draft.is_none() => Some(Action::Detail(
                            Detail::Battery(crate::charge::Scope::Common),
                        )),
                        Section::Limits => Some(Action::Detail(Detail::LimitStyle(None))),
                        Section::Downloads if self.download_panel.proxy.is_none() => {
                            Some(Action::StyleFor(Widget::Downloads))
                        }
                        Section::Sound => Some(Action::StyleFor(Widget::Mixer)),
                        Section::Network => Some(Action::StyleFor(Widget::Speed)),
                        _ => None,
                    };
                    let (caption, width) = match page {
                        Page::Mixer => (crate::tr!(cfg_mixer), 90),
                        Page::Speed => (crate::tr!(cfg_test), 86),
                        _ => (crate::tr!(cfg_open), 90),
                    };
                    let width = width.max((p.s.text_width(caption, 13, 550) + 42).min(118));
                    let extra = if refresh || profiles { 120 } else { 0 };
                    let compact_open =
                        extra != 0 || room < width + if style.is_some() { 96 } else { 0 };
                    let open = if compact_open { 34 } else { width };
                    let avail = room - open - 6;
                    let compact_style = avail < extra + 88;
                    let compact_extra = avail < 150 && style.is_some();
                    let slot = take(open);
                    if compact_open {
                        p.head_icon(slot, Action::Open(page), Mark::Open, 18);
                    } else {
                        p.link(slot, Action::Open(page), caption, Mark::Open);
                    }
                    if profiles {
                        let action = Action::Detail(Detail::Accounts);
                        if compact_extra {
                            p.head_icon(take(34), action, Mark::Profiles, 19);
                        } else {
                            p.link(take(110), action, crate::tr!(cfg_profiles), Mark::Right);
                        }
                    }
                    if refresh {
                        self.refresh_button(
                            p,
                            take(if compact_extra { 34 } else { 114 }),
                            Action::ReadDevices,
                            (!compact_extra).then_some(crate::tr!(cfg_rescan_list)),
                            self.probing,
                        );
                    }
                    if let Some(action) = style {
                        if compact_style {
                            p.head_icon(take(34), action, Mark::Appearance, 18);
                        } else {
                            let label = if matches!(action, Action::StyleFor(_)) {
                                crate::tr!(cfg_icon)
                            } else {
                                crate::tr!(cfg_style)
                            };
                            let slot = take(82);
                            p.tool(slot, action);
                            let mark = R(slot.0 + 9, slot.1 + 9, 16, 16);
                            // Confirm the applied choice right where the user
                            // opened it, even when the widget itself is hidden.
                            match action {
                                Action::StyleFor(Widget::Downloads) => {
                                    p.s.mark(mark, self.cfg.icons.downloads.mark(), p.t.muted)
                                }
                                Action::StyleFor(Widget::Mixer) => {
                                    p.s.mark(mark, self.cfg.icons.mixer.mark(), p.t.muted)
                                }
                                Action::StyleFor(Widget::Speed) => {
                                    p.speed_mark(mark, self.cfg.icons.speed, p.t.muted)
                                }
                                _ => p.s.mark(mark, Mark::Appearance, p.t.muted),
                            }
                            let font = indicators::caption_size(p.s, label, slot.2 - 38, 13, 580);
                            p.s.center(
                                R(slot.0 + 27, slot.1, slot.2 - 33, slot.3),
                                label,
                                font,
                                580,
                                p.t.ink,
                            );
                        }
                    }
                }
            }
        }
        let area = R(left, b.y + 16, right - left, 40);
        let font = indicators::caption_size(p.s, title, area.2, size, 700);
        p.s.left(area, title, font, 700, p.t.ink);
    }
}
