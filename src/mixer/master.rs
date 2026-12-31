use super::{
    percentage,
    wasapi::{Apartment, CONTEXT, default_endpoint},
};
use windows::Win32::{
    Media::Audio::{Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, eRender},
    System::Com::CLSCTX_ALL,
};

/// Compose clamped steps without an unbounded per-notch queue. For example
/// 98 + 5 - 2 ends at 98, even if both messages precede the first audio write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WheelSteps {
    shift: i16,
    low: u8,
    high: u8,
}
impl Default for WheelSteps {
    fn default() -> Self {
        Self {
            shift: 0,
            low: 0,
            high: 100,
        }
    }
}
impl WheelSteps {
    pub fn push(&mut self, amount: i32) {
        let by = amount.clamp(-100, 100) as i16;
        let shifted = |v: u8| (i16::from(v) + by).clamp(0, 100) as u8;
        self.low = shifted(self.low);
        self.high = shifted(self.high);
        self.shift = if self.low == self.high {
            0
        } else {
            (self.shift + by).clamp(-100, 100)
        };
    }
    fn scalar(self, volume: f32) -> f32 {
        (volume + f32::from(self.shift) / 100.)
            .clamp(f32::from(self.low) / 100., f32::from(self.high) / 100.)
    }
    pub fn preview(self, volume: u8) -> u8 {
        (i16::from(volume) + self.shift).clamp(i16::from(self.low), i16::from(self.high)) as u8
    }
}

/// One short-lived worker per burst. COM objects are released before the
/// apartment. Only the identity of the last successfully written device and
/// its fractional target are retained while the driver catches up.
#[derive(Default)]
pub struct MasterVolume {
    connection: Option<(IMMDeviceEnumerator, Apartment)>,
    target: Option<(String, f32)>,
}
impl MasterVolume {
    fn devices(&mut self) -> Option<&IMMDeviceEnumerator> {
        if self.connection.is_none() {
            let (apartment, devices) = Apartment::open().ok()?;
            self.connection = Some((devices, apartment));
        }
        Some(&self.connection.as_ref()?.0)
    }
    pub fn apply(&mut self, steps: WheelSteps) -> Option<u8> {
        let previous = self.target.take();
        let devices = self.devices()?;
        let next = apply_default(devices, steps, previous);
        if next.is_none() {
            self.connection = None;
        }
        let (key, level) = next?;
        self.target = Some((key, level));
        percentage(level)
    }

    /// The end-of-burst check is read-only. Never replay a command or adjust
    /// a different playback endpoint while trying to confirm a previous one.
    pub fn observe(&mut self) -> Option<u8> {
        let _ = self.devices()?;
        let (devices, _) = self.connection.as_ref()?;
        let (endpoint, key) = default_endpoint(devices, eRender)?;
        if self
            .target
            .as_ref()
            .is_some_and(|(previous, _)| previous != &key)
        {
            return None;
        }
        // SAFETY: the render endpoint and the COM apartment are both live on this thread.
        let volume: IAudioEndpointVolume = unsafe { endpoint.Activate(CLSCTX_ALL, None) }.ok()?;
        let level = percentage(unsafe { volume.GetMasterVolumeLevelScalar() }.ok()?)?;
        default_endpoint(devices, eRender)
            .is_some_and(|(_, id)| id == key)
            .then_some(level)
    }
    pub fn finish(&mut self) {
        self.target = None;
    }
}

fn apply_default(
    devices: &IMMDeviceEnumerator,
    steps: WheelSteps,
    previous: Option<(String, f32)>,
) -> Option<(String, f32)> {
    let (endpoint, key) = default_endpoint(devices, eRender)?;
    // SAFETY: the active render endpoint is retained on this worker and all
    // calls use its owning thread. The event context outlives each setter.
    let volume: IAudioEndpointVolume = unsafe { endpoint.Activate(CLSCTX_ALL, None) }.ok()?;
    let base = previous
        .filter(|(id, _)| *id == key)
        .map(|(_, level)| level);
    let next = adjust(
        base,
        steps,
        || default_endpoint(devices, eRender).is_some_and(|(_, current)| current == key),
        || unsafe { volume.GetMasterVolumeLevelScalar().ok() },
        |target| unsafe { volume.SetMasterVolumeLevelScalar(target, &CONTEXT).ok() },
    )?;
    Some((key, next))
}

pub(super) fn adjust(
    previous: Option<f32>,
    steps: WheelSteps,
    mut same_device: impl FnMut() -> bool,
    read: impl FnOnce() -> Option<f32>,
    write: impl FnOnce(f32) -> Option<()>,
) -> Option<f32> {
    let current = previous.or_else(read)?;
    percentage(current)?;
    let target = steps.scalar(current);
    if !same_device() {
        return None;
    }
    if target == current {
        return Some(current);
    }
    write(target)?;
    same_device().then_some(target)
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
                let observed = session.observe().expect("no available output");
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

    fn steps(delta: i32) -> super::WheelSteps {
        let mut steps = super::WheelSteps::default();
        steps.push(delta);
        steps
    }
    #[test]
    fn fast_steps_do_not_rollback_when_windows_returns_the_previous_sample() {
        let mut reads = [0.40, 0.42, 0.40, 0.40, 0.42, 0.44].into_iter();
        let mut writes = Vec::new();
        let mut levels = Vec::new();
        let mut previous = None;
        for _ in 0..3 {
            previous = adjust(
                previous,
                steps(2),
                || true,
                || reads.next(),
                |v| {
                    writes.push((v * 100.).round() as u8);
                    Some(())
                },
            );
            levels.push(super::percentage(previous.unwrap()).unwrap());
        }
        assert_eq!(levels, [42, 44, 46]);
        assert_eq!(writes, [42, 44, 46]);
        assert_eq!(reads.len(), 5, "only one initial hardware read");
        let next = adjust(None, steps(-2), || true, || Some(0.61), |_| Some(())).unwrap();
        assert_eq!(
            super::percentage(next),
            Some(59),
            "next burst follows an external change"
        );
    }
    #[test]
    fn alternating_batches_match_sequential_clamping_for_every_starting_level() {
        for sequence in [
            &[5, -2, 3][..],
            &[-60, 35, -6, 5],
            &[120, -68, 2],
            &[-180, 238, -12, -12, 1],
            &[i32::MIN, i32::MAX, -20],
            &[9, -3, 8, -9, -11, 94, -84, 5],
        ] {
            let mut steps = super::WheelSteps::default();
            for &amount in sequence {
                steps.push(amount);
            }
            for initial in 0u8..=100 {
                let target = sequence.iter().fold(i32::from(initial), |v, &d| {
                    v.saturating_add(d).clamp(0, 100)
                }) as u8;
                assert_eq!(steps.preview(initial), target);
                assert_eq!(
                    super::percentage(steps.scalar(f32::from(initial) / 100.)),
                    Some(target)
                );
            }
        }
    }
    #[test]
    fn relative_level_preserves_fractions_and_skips_redundant_writes() {
        let target = adjust(None, steps(5), || true, || Some(0.426), |_| Some(())).unwrap();
        assert!((target - 0.476).abs() < f32::EPSILON);
        for (start, delta) in [(0.0, -5), (1.0, 5), (0.426, 0)] {
            assert_eq!(
                adjust(
                    None,
                    steps(delta),
                    || true,
                    || Some(start),
                    |_| panic!("unexpected write")
                ),
                Some(start)
            );
        }
    }
    #[test]
    fn invalid_levels_and_changed_defaults_never_report_success() {
        for bad in [None, Some(f32::NAN), Some(-0.2), Some(1.1)] {
            assert_eq!(
                adjust(
                    None,
                    steps(1),
                    || true,
                    || bad,
                    |_| panic!("unexpected write")
                ),
                None
            );
        }
        assert_eq!(
            adjust(None, steps(1), || true, || Some(0.5), |_| None),
            None
        );
        assert_eq!(
            adjust(
                None,
                steps(1),
                || false,
                || Some(0.5),
                |_| panic!("wrong output")
            ),
            None
        );
        let mut same = [true, false].into_iter();
        assert_eq!(
            adjust(
                Some(0.5),
                steps(1),
                || same.next().unwrap(),
                || None,
                |_| Some(())
            ),
            None
        );
    }
}
