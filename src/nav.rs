//! Bounded in-flyout navigation history shared by the Settings back arrow and Mouse4/Mouse5.
use super::*;

const MAX_NAV: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NavTarget {
    Card { page: Page, outputs: bool },
    Settings { section: Section, detail: Detail },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NavEntry {
    pub target: NavTarget,
    pub scroll: i32,
}

#[derive(Default, Debug)]
pub(super) struct NavHistory {
    back: Vec<NavEntry>,
    forward: Vec<NavEntry>,
}

fn push_bounded(stack: &mut Vec<NavEntry>, entry: NavEntry) {
    if stack.len() >= MAX_NAV {
        stack.remove(0);
    }
    stack.push(entry);
}

impl NavHistory {
    pub(super) fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
    }

    pub(super) fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    // A deep link into the icon list is a deliberate new visit even if the user
    // has just left Appearance. Back must take them to the widget they came from.
    pub(super) fn visit(&mut self, current: NavEntry) {
        push_bounded(&mut self.back, current);
        self.forward.clear();
    }

    pub(super) fn record(&mut self, current: NavEntry, dest: NavTarget) -> Option<i32> {
        if current.target == dest {
            return None;
        }
        // Changing a tab or picking a device is not a new page. Keep the
        // parent as the next Back destination, including its scroll offset.
        if let (
            NavTarget::Settings {
                section,
                detail: from,
            },
            NavTarget::Settings {
                section: next,
                detail: to,
            },
        ) = (current.target, dest)
            && section == next
            && matches!(
                (from, to),
                (Detail::Battery(_), Detail::Battery(_))
                    | (Detail::LimitStyle(_), Detail::LimitStyle(_))
                    | (Detail::DeviceIcons(..), Detail::DeviceIcons(..))
                    | (Detail::Widget(_), Detail::Widget(_))
                    | (Detail::Main, Detail::PlayerLook)
                    | (Detail::PlayerLook, Detail::Main)
            )
        {
            return Some(current.scroll);
        }
        // Returning directly to the previous screen (e.g. via Detail::parent,
        // GoTo(General) or Outputs(false)) pops back instead of creating a loop.
        if self.back.last().is_some_and(|prev| prev.target == dest) {
            let prev = self.back.pop().unwrap();
            push_bounded(&mut self.forward, current);
            return Some(prev.scroll);
        }
        // Leaving release notes via the Detail::Main header button unwinds any
        // sibling release pages stacked above that same section's Main screen.
        if let NavTarget::Settings {
            section,
            detail: Detail::Main,
        } = dest
            && matches!(
                current.target,
                NavTarget::Settings {
                    section: cur_section,
                    detail: Detail::Release(_),
                } if cur_section == section
            )
            && let Some(idx) = self.back.iter().rposition(|entry| entry.target == dest)
            && self.back[idx + 1..].iter().all(|entry| {
                matches!(
                    entry.target,
                    NavTarget::Settings {
                        section: s,
                        detail: Detail::Release(_),
                    } if s == section
                )
            })
        {
            let scroll = self.back[idx].scroll;
            self.back.truncate(idx);
            push_bounded(&mut self.forward, current);
            return Some(scroll);
        }
        self.visit(current);
        None
    }

    pub(super) fn step(&mut self, current: NavEntry, back: bool) -> Option<NavEntry> {
        let dest = if back {
            self.back.pop()?
        } else {
            self.forward.pop()?
        };
        let opposite = if back {
            &mut self.forward
        } else {
            &mut self.back
        };
        push_bounded(opposite, current);
        Some(dest)
    }
}

impl Host {
    pub(super) fn clear_nav(&mut self) {
        self.nav.clear();
        self.ui.can_back = false;
        self.card_dragged = false;
    }

    pub(super) fn current_nav(&self) -> Option<NavEntry> {
        let page = self.page?;
        let target = match page {
            Page::Settings => NavTarget::Settings {
                section: self.ui.section,
                detail: self.ui.detail,
            },
            Page::Strip(_) | Page::Notice => return None,
            other => NavTarget::Card {
                page: other,
                outputs: other == Page::Mixer && self.ui.outputs.is_some(),
            },
        };
        Some(NavEntry {
            target,
            scroll: if page == Page::Settings {
                self.ui.scroll
            } else {
                0
            },
        })
    }

    pub(super) fn outputs_from_settings(&self) -> bool {
        matches!(
            self.nav.back.last().map(|e| e.target),
            Some(NavTarget::Settings {
                section: Section::Sound,
                detail: Detail::Main
            })
        )
    }

    pub(super) fn record_nav(&mut self, dest: NavTarget) -> Option<i32> {
        let cur = self.current_nav()?;
        let scroll = self.nav.record(cur, dest);
        self.ui.can_back = self.nav.can_back();
        scroll
    }

    pub(super) fn navigate_step(&mut self, back: bool) -> bool {
        if self.page.is_none() {
            return false;
        }
        if back && !self.nav.can_back() {
            if self.page == Some(Page::Settings) && self.ui.detail != Detail::Main {
                self.action(Action::Detail(self.ui.detail.parent()));
                return true;
            }
            if self.page == Some(Page::Settings) && self.ui.section.parent().is_some() {
                self.action(Action::GoTo(Section::General));
                return true;
            }
            if self.page == Some(Page::Mixer) && self.ui.outputs.is_some() {
                self.browse_outputs(false);
                return true;
            }
            return false;
        }
        let Some(cur) = self.current_nav() else {
            return false;
        };
        let Some(dest) = self.nav.step(cur, back) else {
            return false;
        };
        self.ui.can_back = self.nav.can_back();
        self.hide_notice();
        self.cancel_slider();
        self.ui.language_menu = false;
        self.labels.clear();
        self.leave_editors();
        self.ui.device_draft = None;
        self.ui.recording = None;
        self.ui.key_conflict = None;
        self.ui.status.clear();
        match dest.target {
            NavTarget::Settings { section, detail } => {
                if self.page != Some(Page::Settings) {
                    self.ui.section = section;
                    self.open_card(Page::Settings, false);
                    if detail != Detail::Main {
                        self.ui.detail = detail;
                        if detail == Detail::Daylight {
                            self.sync_brightness();
                        }
                        if detail == Detail::History {
                            self.history_request(0, false);
                        } else if detail == Detail::Accounts {
                            self.ui.accounts.page = 0;
                            self.check_accounts();
                        } else if detail == Detail::Music && !self.mode.isolated() {
                            self.discover_music();
                        }
                    } else if section == Section::Limits {
                        self.check_accounts();
                    }
                    self.ui.scroll = dest.scroll.clamp(0, self.ui.max_scroll());
                    self.fly.repaint();
                } else {
                    if self.ui.section == section && self.ui.detail != detail {
                        self.turn_detail(detail);
                    } else {
                        self.end_slide();
                    }
                    self.ui.section = section;
                    self.ui.detail = detail;
                    self.ui.speed_page = 0;
                    if section == Section::Limits || detail == Detail::Accounts {
                        self.check_accounts();
                    }
                    if detail == Detail::History {
                        self.history_request(0, false);
                    } else if section == Section::Downloads && detail == Detail::Main {
                        self.discover_tools();
                    }
                    if section == Section::Player
                        && !self.mode.isolated()
                        && matches!(detail, Detail::Main | Detail::PlayerLook | Detail::Music)
                    {
                        self.discover_music();
                    }
                    self.ui.scroll = dest.scroll.clamp(0, self.ui.max_scroll());
                    self.fly.focus = if let Detail::Widget(_) = detail {
                        Some(Action::Detail(detail))
                    } else {
                        None
                    };
                    self.sync_audio();
                    self.schedule();
                    self.fly.repaint();
                }
            }
            NavTarget::Card { page, outputs } => {
                if self.page != Some(page) {
                    self.open_card(page, false);
                    if page == Page::Mixer && outputs {
                        self.set_outputs(true);
                    }
                } else if page == Page::Mixer && self.ui.outputs.is_some() != outputs {
                    self.set_outputs(outputs);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use barlets::updates::Release;

    fn card(page: Page, outputs: bool) -> NavEntry {
        NavEntry {
            target: NavTarget::Card { page, outputs },
            scroll: 0,
        }
    }

    fn settings(section: Section, detail: Detail, scroll: i32) -> NavEntry {
        NavEntry {
            target: NavTarget::Settings { section, detail },
            scroll,
        }
    }

    #[test]
    fn card_to_settings_round_trips_with_back_and_forward() {
        let mut nav = NavHistory::default();
        let limits_card = card(Page::Limits, false);
        let limits_cfg = settings(Section::Limits, Detail::Main, 0);

        assert!(!nav.can_back());
        assert_eq!(nav.record(limits_card, limits_cfg.target), None);
        assert!(nav.can_back());

        let back = nav.step(settings(Section::Limits, Detail::Main, 48), true);
        assert_eq!(back, Some(limits_card));
        assert!(!nav.can_back());

        let forward = nav.step(limits_card, false);
        assert_eq!(forward, Some(settings(Section::Limits, Detail::Main, 48)));
        assert!(nav.can_back());
    }

    #[test]
    fn multi_step_settings_navigation_restores_scroll_in_both_directions() {
        let mut nav = NavHistory::default();
        let panel = settings(Section::Panel, Detail::Main, 30);
        let limits = settings(Section::Limits, Detail::Main, 85);
        let accounts = settings(Section::Limits, Detail::Accounts, 12);

        assert_eq!(nav.record(panel, limits.target), None);
        assert_eq!(nav.record(limits, accounts.target), None);

        assert_eq!(nav.step(accounts, true), Some(limits));
        assert_eq!(nav.step(limits, true), Some(panel));
        assert!(!nav.can_back());
        assert_eq!(nav.step(panel, true), None);

        assert_eq!(nav.step(panel, false), Some(limits));
        assert_eq!(nav.step(limits, false), Some(accounts));
        assert_eq!(nav.step(accounts, false), None);
    }

    #[test]
    fn explicit_back_buttons_pop_history_without_creating_loops() {
        let mut nav = NavHistory::default();
        let general = settings(Section::General, Detail::Main, 24);
        let app = settings(Section::App, Detail::Main, 0);
        assert_eq!(nav.record(general, app.target), None);
        // Clicking GoTo(General) pops General and pushes App onto forward.
        assert_eq!(nav.record(app, general.target), Some(24));
        assert!(!nav.can_back());
        assert_eq!(nav.step(general, false), Some(app));

        // Same for Mixer -> Outputs(true) -> Outputs(false).
        nav.clear();
        let mixer = card(Page::Mixer, false);
        let outputs = card(Page::Mixer, true);
        assert_eq!(nav.record(mixer, outputs.target), None);
        assert_eq!(nav.record(outputs, mixer.target), Some(0));
        assert!(!nav.can_back());
        assert_eq!(nav.step(mixer, false), Some(outputs));
    }

    #[test]
    fn release_notes_sibling_chain_unwinds_cleanly_to_updates_main() {
        let mut nav = NavHistory::default();
        let app = settings(Section::App, Detail::Main, 60);
        let r0 = settings(Section::App, Detail::Release(Release::ALL[0]), 0);
        let r1 = settings(Section::App, Detail::Release(Release::ALL[1]), 14);

        assert_eq!(nav.record(app, r0.target), None);
        assert_eq!(nav.record(r0, r1.target), None);
        assert_eq!(nav.record(r1, app.target), Some(60));
        assert!(!nav.can_back());
        assert_eq!(nav.step(app, false), Some(r1));
    }

    #[test]
    fn changing_a_player_tab_or_a_gallery_filter_is_not_navigation() {
        let mut nav = NavHistory::default();
        let player = settings(Section::Player, Detail::Main, 0);
        let style = settings(Section::Player, Detail::PlayerLook, 0);
        assert_eq!(nav.record(player, style.target), Some(player.scroll));
        assert!(!nav.can_back());
        let appearance = settings(Section::Appearance, Detail::Main, 83);
        let common = settings(Section::Appearance, Detail::LimitStyle(None), 0);
        let one = settings(Section::Appearance, Detail::LimitStyle(Some(0)), 0);
        nav.record(style, appearance.target);
        nav.record(appearance, common.target);
        nav.record(common, one.target);
        assert_eq!(nav.step(one, true), Some(appearance));
        assert_eq!(nav.step(appearance, true), Some(style));
        assert!(!nav.can_back());
    }

    #[test]
    fn device_tabs_remember_the_origin_and_return_to_the_same_scope() {
        use barlets::{charge::Scope, devices::Peripheral, storage::DeviceFamily};
        let scope = Scope::Device(Peripheral::Keyboard);
        let mut nav = NavHistory::default();
        let gallery = settings(Section::Devices, Detail::Battery(scope), 169);
        let keyboard = settings(
            Section::Devices,
            Detail::DeviceIcons(DeviceFamily::Keyboard, Some(scope)),
            76,
        );
        let mic = settings(
            Section::Devices,
            Detail::DeviceIcons(DeviceFamily::Microphone, Some(scope)),
            76,
        );
        assert_eq!(nav.record(gallery, keyboard.target), None);
        assert_eq!(nav.record(keyboard, mic.target), Some(76));
        assert_eq!(nav.step(mic, true), Some(gallery));
        assert_eq!(nav.step(gallery, false), Some(mic));
        assert_eq!(nav.record(mic, gallery.target), Some(169));
        assert!(!nav.can_back());
    }

    #[test]
    fn opening_the_icon_link_from_downloads_always_returns_there() {
        let mut nav = NavHistory::default();
        let all = settings(Section::Appearance, Detail::Main, 0);
        let downloads = settings(Section::Downloads, Detail::Main, 66);
        let icons = settings(Section::Appearance, Detail::Widget(Widget::Downloads), 123);
        nav.record(all, downloads.target);
        nav.visit(downloads);
        assert_eq!(nav.step(icons, true), Some(downloads));
        assert_eq!(nav.step(downloads, false), Some(icons));
        assert_eq!(nav.step(icons, true), Some(downloads));
        assert_eq!(nav.step(downloads, true), Some(all));
        assert!(!nav.can_back());
    }

    #[test]
    fn history_is_bounded_and_clears_completely() {
        let mut nav = NavHistory::default();
        for i in 0..(MAX_NAV + 10) {
            let from = settings(
                if i % 2 == 0 {
                    Section::Panel
                } else {
                    Section::Player
                },
                Detail::Main,
                i as i32,
            );
            let to = NavTarget::Settings {
                section: if i % 2 == 0 {
                    Section::Devices
                } else {
                    Section::Limits
                },
                detail: Detail::Main,
            };
            let _ = nav.record(from, to);
        }
        assert_eq!(nav.back.len(), MAX_NAV);
        nav.clear();
        assert!(!nav.can_back());
        assert!(nav.forward.is_empty());
    }
}
