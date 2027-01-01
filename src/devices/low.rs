//! One optional, silent custom notification per low-charge episode.
//! Use only fresh wireless samples from the normal worker. No new timers or I/O.
use super::{Connection, Peripheral, Sample, bluetooth::Accessory};
use crate::notice::Charge;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LowCharge {
    held: [Option<Episode>; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Episode {
    at: i64,
    threshold: u8,
}

impl LowCharge {
    /// Suppress a duplicate after a restart. Discard old entries because a charge
    /// cycle may have happened while the process was away.
    pub fn restored(mut self, now: i64) -> Self {
        for entry in &mut self.held {
            *entry = entry.filter(|e| {
                e.at > 0
                    && (0..86_400).contains(&now.saturating_sub(e.at))
                    && matches!(e.threshold, 10 | 20 | 30)
            });
        }
        self
    }

    #[cfg(test)]
    fn observe(
        &mut self,
        thresholds: [u8; 4],
        samples: &[Sample; 3],
        others: &[Accessory],
    ) -> Option<Vec<Charge>> {
        self.observe_at(thresholds, samples, others, 1000, true)
    }

    pub fn observe_at(
        &mut self,
        thresholds: [u8; 4],
        samples: &[Sample; 3],
        others: &[Accessory],
        now: i64,
        allowed: bool,
    ) -> Option<Vec<Charge>> {
        self.observe_visible_at(thresholds, samples, others, now, || allowed)
    }

    /// Accept an already-filtered view of Bluetooth devices without cloning them.
    /// Query the shell at most once, and only for a new low-battery episode.
    pub fn observe_visible_at<'a>(
        &mut self,
        thresholds: [u8; 4],
        samples: &[Sample; 3],
        others: impl IntoIterator<Item = &'a Accessory>,
        now: i64,
        allowed: impl FnOnce() -> bool,
    ) -> Option<Vec<Charge>> {
        let allowed = std::cell::LazyCell::new(allowed);
        let mut items = Vec::new();
        let mut check = |i: usize, pct: u8, approx: bool, can_warn: bool| {
            let threshold = thresholds[i].min(100);
            if pct > 100 {
                return;
            }
            if self.held[i].is_some_and(|e| e.threshold != threshold)
                || pct >= threshold.saturating_add(5)
            {
                self.held[i] = None;
            }
            if self.held[i].is_none() && can_warn && pct <= threshold && *allowed {
                self.held[i] = Some(Episode { at: now, threshold });
                items.push(Charge {
                    device: Peripheral::ALL.get(i).copied(),
                    product: samples.get(i).and_then(|s| s.product),
                    model: samples.get(i).map(|s| s.model).unwrap_or_default(),
                    percent: pct,
                    estimated: approx,
                });
            }
        };
        for (i, s) in samples.iter().enumerate() {
            // A real recovery on USB can rearm a later wireless warning.
            if let Some(b) = s.validated().battery {
                check(
                    i,
                    b.percent,
                    s.mv.is_some(),
                    s.connection == Connection::Wireless && !b.charging,
                );
            }
        }
        // No stable Bluetooth ID or user-defined accessory name in the notification.
        if let Some(lowest) = others.into_iter().map(|d| d.percent).min() {
            check(3, lowest, false, true);
        }
        (!items.is_empty()).then_some(items)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Battery;
    fn text(items: &[Charge]) -> String {
        items
            .iter()
            .map(|d| format!("{}  {}", d.label(), d.value()))
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn low(pct: u8) -> Sample {
        Sample {
            connection: Connection::Wireless,
            battery: Some(Battery {
                percent: pct,
                charging: false,
            }),
            mv: None,
            product: None,
            model: crate::devices::ModelName::default(),
        }
    }
    #[test]
    fn restart_remembers_only_recent_episodes_and_rejects_future_dates() {
        let t = 1_800_000_000;
        let mut a = LowCharge::default();
        let data = [low(8), Sample::default(), Sample::default()];
        assert!(a.observe_at([20; 4], &data, &[], t, true).is_some());
        let serialized = serde_json::to_string(&a).unwrap();
        let restart = |at| {
            serde_json::from_str::<LowCharge>(&serialized)
                .unwrap()
                .restored(at)
        };
        let mut b = restart(t + 100);
        assert!(b.observe_at([20; 4], &data, &[], t + 101, true).is_none());
        assert!(
            restart(t + 86400)
                .observe_at([20; 4], &data, &[], t + 86400, true)
                .is_some()
        );
        assert!(
            restart(t - 1)
                .observe_at([20; 4], &data, &[], t - 1, true)
                .is_some()
        );
        assert_eq!(restart(i64::MAX), LowCharge::default());
    }

    #[test]
    fn a_suppressed_low_does_not_consume_the_alert_and_a_silent_recovery_rearms_it() {
        let mut a = LowCharge::default();
        let mut read = |s, allowed| {
            a.observe_at(
                [20; 4],
                &[s, Sample::default(), Sample::default()],
                &[],
                12,
                allowed,
            )
        };
        assert!(read(low(20), false).is_none());
        assert!(read(low(19), true).is_some());
        assert!(read(low(12), false).is_none());
        assert!(read(low(10), true).is_none());
        assert!(read(low(25), false).is_none());
        assert!(read(low(17), true).is_some());
    }

    #[test]
    fn notification_permission_is_queried_only_for_new_visible_low_readings() {
        let mut a = LowCharge::default();
        let calls = std::cell::Cell::new(0);
        let mut read = |s, bt: &[Accessory]| {
            a.observe_visible_at(
                [20; 4],
                &[s, Sample::default(), Sample::default()],
                bt.iter().filter(|d| d.key != 77),
                1000,
                || {
                    calls.set(calls.get() + 1);
                    true
                },
            )
        };
        let hidden = Accessory {
            key: 77,
            name: "Hidden".into(),
            percent: 1,
        };
        let visible = Accessory {
            key: 88,
            name: "Visible".into(),
            percent: 12,
        };
        assert!(read(low(60), std::slice::from_ref(&hidden)).is_none());
        assert_eq!(calls.get(), 0);
        let bt = [hidden, visible];
        let alert = read(low(13), &bt).unwrap();
        assert_eq!(alert.len(), 2);
        assert_eq!(alert[1].percent, 12);
        assert_eq!(calls.get(), 1);
        assert!(read(low(10), &bt).is_none());
        assert!(read(low(30), &[]).is_none());
        assert_eq!(calls.get(), 1);
    }
    #[test]
    fn normal_readings_do_not_change_any_persisted_bytes() {
        let mut a = LowCharge::default();
        assert!(
            a.observe([10, 20, 30, 20], &[low(47), low(89), low(60)], &[])
                .is_none()
        );
        assert_eq!(a, LowCharge::default());
    }

    #[test]
    fn a_personal_threshold_only_affects_the_chosen_physical_device() {
        let mut a = LowCharge::default();
        let samples = [
            low(19),
            Sample::default(),
            Sample {
                product: Some(crate::devices::Product::CloudCoreWireless),
                ..low(23)
            },
        ];
        assert_eq!(
            a.observe([10, 20, 30, 20], &samples, &[])
                .as_deref()
                .map(text)
                .as_deref(),
            Some("HyperX Cloud Core Wireless  23%")
        );
        // Raising the mouse threshold must not unlock an unrelated notification.
        assert_eq!(
            a.observe([20, 20, 30, 20], &samples, &[])
                .as_deref()
                .map(text)
                .as_deref(),
            Some("Беспроводная мышь  19%")
        );
        assert!(a.observe([20, 20, 30, 20], &samples, &[]).is_none());
    }
    #[test]
    fn one_alert_with_hysteresis_even_after_disconnect_and_restore() {
        let mut a = LowCharge::default();
        let mut read = |s| a.observe([20; 4], &[s, Sample::default(), Sample::default()], &[]);
        assert!(read(low(55)).is_none());
        assert_eq!(
            read(low(20)).as_deref().map(text).as_deref(),
            Some("Беспроводная мышь  20%")
        );
        for s in [
            low(20),
            low(19),
            Sample::default(),
            low(21),
            low(19),
            low(24),
            low(15),
        ] {
            assert!(read(s).is_none());
        }
        assert!(read(low(25)).is_none());
        assert!(read(low(0)).is_some());
    }
    #[test]
    fn a_bad_voltage_cannot_trigger_or_consume_a_low_warning() {
        let mut a = LowCharge::default();
        let mut read = |mv| {
            a.observe(
                [20; 4],
                &[
                    Sample::default(),
                    Sample::default(),
                    Sample {
                        mv: Some(mv),
                        ..low(0)
                    },
                ],
                &[],
            )
        };
        assert!(read(0).is_none());
        assert!(read(3475).is_some());
    }

    #[test]
    fn a_valid_usb_recovery_rearms_the_next_wireless_warning() {
        let mut a = LowCharge::default();
        let mut read = |s| a.observe([20; 4], &[Sample::default(), s, Sample::default()], &[]);
        let cable = |percent| Sample {
            connection: Connection::Usb,
            ..low(percent)
        };
        assert!(read(low(19)).is_some());
        assert!(read(Sample::status(Connection::Usb)).is_none());
        assert!(read(cable(24)).is_none());
        assert!(read(low(19)).is_none());
        assert!(read(cable(25)).is_none());
        assert!(read(cable(15)).is_none());
        assert!(read(low(15)).is_some());
    }

    #[test]
    fn low_charge_ignores_usb_and_charging_and_combines_real_wireless_devices() {
        let mut a = LowCharge::default();
        let cable = Sample {
            connection: Connection::Usb,
            ..low(8)
        };
        let mut charging = low(9);
        charging.battery.as_mut().unwrap().charging = true;
        assert!(
            a.observe([20; 4], &[cable, charging, Sample::default()], &[])
                .is_none()
        );
        let bt = Accessory {
            key: 1,
            name: "Личное имя".into(),
            percent: 13,
        };
        let headset = Sample {
            mv: Some(3560),
            product: Some(crate::devices::Product::CloudCoreWireless),
            ..low(15)
        };
        let devices = [low(7), cable, headset];
        let msg = a
            .observe([20; 4], &devices, std::slice::from_ref(&bt))
            .unwrap();
        assert_eq!(
            text(&msg),
            "Беспроводная мышь  7%\nHyperX Cloud Core Wireless  ≈15%\nBluetooth  13%"
        );
        assert!(a.observe([20; 4], &devices, &[bt]).is_none());
    }
}
