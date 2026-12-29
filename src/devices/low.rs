//! One optional, silent custom notification per low-charge episode.
//! Use only fresh wireless samples from the normal worker. No new timers or I/O.
use super::{Connection, Peripheral, Sample, bluetooth::Accessory};
use crate::notice::Charge;

#[derive(Default)]
pub struct LowCharge {
    held: [bool; 4],
    previous: [u8; 4],
}

impl LowCharge {
    pub fn observe(
        &mut self,
        thresholds: [u8; 4],
        samples: &[Sample; 3],
        others: &[Accessory],
    ) -> Option<Vec<Charge>> {
        let mut items = Vec::new();
        let mut check = |i: usize, pct: u8, approx: bool, charging: bool| {
            let threshold = thresholds[i].min(100);
            if self.previous[i] != threshold {
                self.held[i] = false;
                self.previous[i] = threshold;
            }
            if pct > 100 {
                return;
            }
            if pct >= threshold.saturating_add(5) {
                self.held[i] = false;
            }
            if !self.held[i] && !charging && pct <= threshold {
                self.held[i] = true;
                items.push(Charge {
                    device: Peripheral::ALL.get(i).copied(),
                    percent: pct,
                    estimated: approx,
                });
            }
        };
        for (i, s) in samples.iter().enumerate() {
            if s.connection == Connection::Wireless
                && let Some(b) = s.battery
            {
                check(i, b.percent, s.mv.is_some(), b.charging);
            }
        }
        // No stable Bluetooth ID or user-defined accessory name in the notification.
        if let Some(lowest) = others.iter().map(|d| d.percent).min() {
            check(3, lowest, false, false);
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
            .map(|d| format!("{} · {}", d.label(), d.value()))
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
        }
    }
    #[test]
    fn a_personal_threshold_only_affects_the_chosen_physical_device() {
        let mut a = LowCharge::default();
        let samples = [low(19), Sample::default(), low(23)];
        assert_eq!(
            a.observe([10, 20, 30, 20], &samples, &[])
                .as_deref()
                .map(text)
                .as_deref(),
            Some("HyperX Cloud Core Wireless · 23%")
        );
        // Raising the mouse threshold must not unlock an unrelated notification.
        assert_eq!(
            a.observe([20, 20, 30, 20], &samples, &[])
                .as_deref()
                .map(text)
                .as_deref(),
            Some("Беспроводная мышь · 19%")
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
            Some("Беспроводная мышь · 20%")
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
            name: "Личное имя".into(),
            percent: 13,
        };
        let headset = Sample {
            mv: Some(3560),
            ..low(15)
        };
        let devices = [low(7), cable, headset];
        let msg = a
            .observe([20; 4], &devices, std::slice::from_ref(&bt))
            .unwrap();
        assert_eq!(
            text(&msg),
            "Беспроводная мышь · 7%\nHyperX Cloud Core Wireless · ≈15%\nBluetooth · 13%"
        );
        assert!(a.observe([20; 4], &devices, &[bt]).is_none());
    }
}
