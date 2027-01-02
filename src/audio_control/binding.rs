//! One audio subscription at a time. Popup identity and audio identity change independently.
use barlets::mixer::AudioScope;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Scope {
    #[default]
    Off,
    Endpoints {
        render: bool,
        capture: bool,
    },
    Mixer,
}
impl Scope {
    pub(super) fn audio_scope(self) -> AudioScope {
        match self {
            Self::Off => AudioScope::default(),
            Self::Endpoints { render, capture } => AudioScope {
                render,
                capture,
                sessions: false,
            },
            Self::Mixer => AudioScope {
                render: true,
                capture: true,
                sessions: true,
            },
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Binding {
    epoch: usize,
    scope: Scope,
}

impl Binding {
    #[must_use]
    pub(super) fn reconcile(
        &mut self,
        mixer: bool,
        settings: bool,
        speaker: bool,
        microphone: bool,
        demo: bool,
    ) -> Option<(usize, Scope)> {
        let next = if !demo && mixer {
            Scope::Mixer
        } else if !demo && (settings || speaker || microphone) {
            Scope::Endpoints {
                render: settings || speaker,
                capture: settings || microphone,
            }
        } else {
            Scope::Off
        };
        if next == self.scope {
            return None;
        }
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.scope = next;
        Some((self.epoch, next))
    }

    #[must_use]
    pub(super) fn accepts(&self, epoch: usize) -> bool {
        self.scope != Scope::Off && epoch != 0 && self.epoch == epoch
    }

    #[cfg(test)]
    pub(super) fn scope(&self) -> Scope {
        self.scope
    }
}

#[cfg(test)]
mod tests {
    use super::{Binding, Scope};

    #[test]
    fn default_never_accepts_zero_epoch() {
        let mut b = Binding::default();
        assert_eq!(b.scope(), Scope::Off);
        assert!(!b.accepts(0));
        assert!(!b.accepts(1));

        let stay_idle = b.reconcile(false, false, false, false, false);
        assert_eq!(stay_idle, None);
        let demo_idle = b.reconcile(true, true, true, true, true);
        assert_eq!(demo_idle, None);
        assert_eq!(b.scope(), Scope::Off);
        assert!(!b.accepts(0));

        let started = b.reconcile(false, true, false, false, false);
        assert_eq!(
            started,
            Some((
                1,
                Scope::Endpoints {
                    render: true,
                    capture: true,
                }
            ))
        );
        assert!(!b.accepts(0));
        assert!(b.accepts(1));
        assert!(!b.accepts(2));
    }

    #[test]
    fn exhaustive_boolean_combinations() {
        let mut demo_off = 0usize;
        let mut mixer_on = 0usize;
        let mut endpoints_on = 0usize;
        let mut idle_off = 0usize;

        for mask in 0..32u8 {
            let mixer = (mask & 1) != 0;
            let settings = (mask & 2) != 0;
            let speaker = (mask & 4) != 0;
            let microphone = (mask & 8) != 0;
            let demo = (mask & 16) != 0;

            let expected = if demo {
                demo_off += 1;
                Scope::Off
            } else if mixer {
                mixer_on += 1;
                Scope::Mixer
            } else if settings || speaker || microphone {
                endpoints_on += 1;
                Scope::Endpoints {
                    render: settings || speaker,
                    capture: settings || microphone,
                }
            } else {
                idle_off += 1;
                Scope::Off
            };

            let mut from_off = Binding::default();
            let first = from_off.reconcile(mixer, settings, speaker, microphone, demo);
            assert_eq!(from_off.scope(), expected);
            assert!(!from_off.accepts(0));
            if expected == Scope::Off {
                assert_eq!(first, None);
                assert!(!from_off.accepts(1));
            } else {
                assert_eq!(first, Some((1, expected)));
                assert!(from_off.accepts(1));
                let repeat = from_off.reconcile(mixer, settings, speaker, microphone, demo);
                assert_eq!(repeat, None);
                assert!(from_off.accepts(1));
            }

            let mut from_mixer = Binding::default();
            let boot = from_mixer.reconcile(true, false, false, false, false);
            assert_eq!(boot, Some((1, Scope::Mixer)));
            let second = from_mixer.reconcile(mixer, settings, speaker, microphone, demo);
            assert_eq!(from_mixer.scope(), expected);
            if expected == Scope::Mixer {
                assert_eq!(second, None);
                assert!(from_mixer.accepts(1));
            } else {
                assert_eq!(second, Some((2, expected)));
                assert!(!from_mixer.accepts(1));
                assert_eq!(from_mixer.accepts(2), expected != Scope::Off);
            }
        }

        assert_eq!((demo_off, mixer_on, endpoints_on, idle_off), (16, 8, 7, 1));
    }

    #[test]
    fn stale_replies_rejected_across_stop_and_same_mode_restart() {
        let mut b = Binding::default();

        let start_first = b.reconcile(false, false, false, true, false);
        assert_eq!(
            start_first,
            Some((
                1,
                Scope::Endpoints {
                    render: false,
                    capture: true,
                }
            ))
        );
        assert!(b.accepts(1));

        for _unrelated_ui_popup_epoch in 1..=4usize {
            let unchanged = b.reconcile(false, false, false, true, false);
            assert_eq!(unchanged, None);
            assert!(b.accepts(1));
        }

        // Opening Sound settings upgrades capture-only to render+capture.
        let both = b.reconcile(false, true, false, true, false);
        assert_eq!(
            both,
            Some((
                2,
                Scope::Endpoints {
                    render: true,
                    capture: true,
                }
            ))
        );
        assert!(!b.accepts(1));
        assert!(b.accepts(2));
        // Unpinning while Sound settings are open keeps the same render+capture worker.
        assert_eq!(b.reconcile(false, true, false, false, false), None);
        assert!(b.accepts(2));

        // Closing settings releases the last subscription.
        let stopped = b.reconcile(false, false, false, false, false);
        assert_eq!(stopped, Some((3, Scope::Off)));
        assert_eq!(b.scope(), Scope::Off);
        assert!(!b.accepts(0));
        assert!(!b.accepts(2));
        assert!(!b.accepts(3));

        // Pinning the speaker button starts a render-only worker on a fresh epoch.
        let restarted = b.reconcile(false, false, true, false, false);
        assert_eq!(
            restarted,
            Some((
                4,
                Scope::Endpoints {
                    render: true,
                    capture: false,
                }
            ))
        );
        assert!(!b.accepts(3));
        assert!(b.accepts(4));
    }

    #[test]
    fn closing_mixer_keeps_pinned_endpoints_alive() {
        let mut b = Binding::default();
        assert_eq!(
            b.reconcile(true, false, true, false, false),
            Some((1, Scope::Mixer))
        );
        assert_eq!(
            b.reconcile(false, false, true, false, false),
            Some((
                2,
                Scope::Endpoints {
                    render: true,
                    capture: false,
                }
            ))
        );
        assert!(!b.accepts(1));
        assert!(b.accepts(2));
    }

    #[test]
    fn mixer_priority_and_demo_override_transitions() {
        let mut b = Binding::default();

        assert_eq!(b.reconcile(false, false, false, false, false), None);
        let opened = b.reconcile(true, false, false, false, false);
        assert_eq!(opened, Some((1, Scope::Mixer)));
        assert!(b.accepts(1));

        // Closing mixer with settings open downgrades to Endpoints and rejects late Mixer data.
        let to_endpoints = b.reconcile(false, true, false, false, false);
        assert_eq!(
            to_endpoints,
            Some((
                2,
                Scope::Endpoints {
                    render: true,
                    capture: true,
                }
            ))
        );
        assert!(!b.accepts(1));
        assert!(b.accepts(2));

        // Re-opening mixer upgrades to a fresh Mixer epoch.
        let to_mixer = b.reconcile(true, true, true, true, false);
        assert_eq!(to_mixer, Some((3, Scope::Mixer)));
        assert!(!b.accepts(2));
        assert!(b.accepts(3));

        // Demo mode forces Off immediately regardless of active flags.
        let demo_stop = b.reconcile(true, true, true, true, true);
        assert_eq!(demo_stop, Some((4, Scope::Off)));
        assert!(!b.accepts(3));
        assert!(!b.accepts(4));
        assert_eq!(b.reconcile(false, true, false, false, true), None);

        // Exiting demo starts a newer epoch and rejects pre-demo replies.
        let post_demo = b.reconcile(true, false, false, false, false);
        assert_eq!(post_demo, Some((5, Scope::Mixer)));
        assert!(!b.accepts(3));
        assert!(!b.accepts(4));
        assert!(b.accepts(5));
    }
}
