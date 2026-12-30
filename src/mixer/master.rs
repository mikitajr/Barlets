use super::{
    percentage,
    wasapi::{Apartment, CONTEXT, default_endpoint},
};
use windows::Win32::{
    Media::Audio::{Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, eRender},
    System::Com::CLSCTX_ALL,
};

/// One lazy COM connection per short-lived gesture worker. Drop the
/// enumerator before the apartment. Never retain the selected output.
#[derive(Default)]
pub struct MasterVolume {
    connection: Option<(IMMDeviceEnumerator, Apartment)>,
}

impl MasterVolume {
    /// Apply a signed delta and return only the observed output level.
    pub fn change(&mut self, delta: i32) -> Option<u8> {
        if self.connection.is_none() {
            let (apartment, devices) = Apartment::open().ok()?;
            self.connection = Some((devices, apartment));
        }
        let (devices, _) = self.connection.as_ref()?;
        let level = change_default(devices, delta);
        if level.is_none() {
            // The audio service can restart. Retry on new input only.
            self.connection = None;
        }
        level
    }
}

fn change_default(devices: &IMMDeviceEnumerator, delta: i32) -> Option<u8> {
    let (endpoint, key) = default_endpoint(devices, eRender)?;
    // SAFETY: all calls use the retained render endpoint on its owning thread.
    // Only the master level is written. The event context outlives the call.
    let volume: IAudioEndpointVolume = unsafe { endpoint.Activate(CLSCTX_ALL, None) }.ok()?;
    adjust(
        delta,
        || default_endpoint(devices, eRender).is_some_and(|(_, current)| current == key),
        || unsafe { volume.GetMasterVolumeLevelScalar().ok() },
        |target| unsafe { volume.SetMasterVolumeLevelScalar(target, &CONTEXT).ok() },
    )
}

fn adjust(
    delta: i32,
    mut same_device: impl FnMut() -> bool,
    mut read: impl FnMut() -> Option<f32>,
    write: impl FnOnce(f32) -> Option<()>,
) -> Option<u8> {
    let current = read()?;
    let level = percentage(current)?;
    let target = (current + delta as f32 / 100.).clamp(0., 1.);
    if !same_device() {
        return None;
    }
    if target == current {
        return Some(level);
    }
    write(target)?;
    let actual = percentage(read()?)?;
    same_device().then_some(actual)
}

#[cfg(test)]
mod tests {
    use super::adjust;

    #[test]
    #[ignore = "read-only check of the current Windows playback endpoint and worker lifetime"]
    fn repeated_zero_delta_reads_share_one_master_connection() {
        std::thread::spawn(|| {
            let mut session = super::MasterVolume::default();
            assert!(session.connection.is_none());
            let mut times = Vec::new();
            for _ in 0..96 {
                let t = std::time::Instant::now();
                let observed = session.change(0).expect("no available output");
                times.push(t.elapsed().as_micros());
                assert!(observed <= 100);
                assert!(session.connection.is_some());
            }
            times.sort_unstable();
            eprintln!(
                "read-only master, 96 samples, median={} us, p95={} us",
                times[47], times[91]
            );
        })
        .join()
        .unwrap();
    }

    #[test]
    fn relative_level_preserves_fractions_and_reports_device_readback() {
        let mut reads = [0.426, 0.47].into_iter();
        let actual = adjust(
            5,
            || true,
            || reads.next(),
            |target| {
                assert!((target - 0.476).abs() < f32::EPSILON);
                Some(())
            },
        );
        assert_eq!(actual, Some(47));
    }

    #[test]
    fn accumulated_steps_clamp_and_unchanged_levels_skip_writes() {
        for (start, delta, expected) in [(0.8, -5, 75), (0.2, i32::MIN, 0), (0.8, i32::MAX, 100)] {
            let level = std::cell::Cell::new(start);
            assert_eq!(
                adjust(
                    delta,
                    || true,
                    || Some(level.get()),
                    |target| {
                        level.set(target);
                        Some(())
                    },
                ),
                Some(expected)
            );
        }
        for (start, delta, expected) in [(0.0, -5, 0), (1.0, 5, 100), (0.426, 0, 43)] {
            assert_eq!(
                adjust(
                    delta,
                    || true,
                    || Some(start),
                    |_| panic!("unexpected write")
                ),
                Some(expected)
            );
        }
    }

    #[test]
    fn invalid_levels_and_changed_defaults_never_report_success() {
        for bad in [None, Some(f32::NAN), Some(-0.2), Some(1.1)] {
            assert_eq!(
                adjust(1, || true, || bad, |_| panic!("unexpected write")),
                None
            );
            let mut reads = [Some(0.5), bad].into_iter().flatten();
            assert_eq!(adjust(1, || true, || reads.next(), |_| Some(())), None);
        }
        assert_eq!(adjust(1, || true, || Some(0.5), |_| None), None);
        assert_eq!(
            adjust(1, || false, || Some(0.5), |_| panic!("wrong output")),
            None
        );
        let mut same = [true, false].into_iter();
        assert_eq!(
            adjust(1, || same.next().unwrap(), || Some(0.5), |_| Some(())),
            None
        );
    }
}
