//! Standalone 3-band stereo biquad EQ PoC (no external crates, no I/O).
//! Bands: low shelf 120 Hz (Q=1/sqrt(2)), peak 350 Hz (Q=1), high shelf 4500 Hz (Q=1/sqrt(2)).
//! Invariants:
//! - `sample_rate` in `10_000..=384_000` Hz (Nyquist > 4500 Hz); gains finite in `-9..=9` dB.
//! - Coefficients computed in `f64`, normalized to `f32`, checked for strict Jury stability
//!   (`|a2| < 1`, `1 + a1 + a2 > 0`, `1 - a1 + a2 > 0`) and finiteness.
//! - Exact zero-gain bypass (`gains == [0.0; 3]`, incl. `-0.0`) leaves samples and state untouched.
//! - Headroom preattenuation uses cascade peak magnitude (+1% margin), folded into band 0.
//! - `process` allocates nothing, uses no transcendentals, clears negligible state in pairs,
//!   keeps per-channel TDF-II state independent, and ignores an odd trailing sample.

use std::f64::consts::TAU;

const MIN_SR: u32 = 10_000;
const MAX_SR: u32 = 384_000;
const GAIN_LIMIT_DB: f32 = 9.0;
const DENORMAL_EPS: f32 = 1e-20;
const HEADROOM: f64 = 1.01;
const BAND_HZ: [f64; 3] = [120.0, 350.0, 4500.0];

#[inline]
fn flush(x: f32) -> f32 {
    if x.abs() < DENORMAL_EPS { 0.0 } else { x }
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Biquad {
    const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };
    fn from_raw(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Option<Self> {
        if !a0.is_finite() || a0 == 0.0 {
            return None;
        }
        let inv = 1.0 / a0;
        let q = Self {
            b0: (b0 * inv) as f32,
            b1: (b1 * inv) as f32,
            b2: (b2 * inv) as f32,
            a1: (a1 * inv) as f32,
            a2: (a2 * inv) as f32,
        };
        let ok = [q.b0, q.b1, q.b2, q.a1, q.a2].iter().all(|c| c.is_finite());
        (ok && q.a2.abs() < 1.0 && 1.0 + q.a1 + q.a2 > 0.0 && 1.0 - q.a1 + q.a2 > 0.0).then_some(q)
    }
    fn shelf(sr: f64, hz: f64, db: f64, high: bool) -> Option<Self> {
        if db == 0.0 {
            return Some(Self::IDENTITY);
        }
        let (a, s) = (10.0_f64.powf(db / 40.0), if high { 1.0 } else { -1.0 });
        let (sin_w, cos_w) = (TAU * hz / sr).sin_cos();
        let (beta, ap, am) = ((2.0 * a).sqrt() * sin_w, a + 1.0, a - 1.0);
        Self::from_raw(
            a * (ap + s * am * cos_w + beta),
            s * -2.0 * a * (am + s * ap * cos_w),
            a * (ap + s * am * cos_w - beta),
            ap - s * am * cos_w + beta,
            s * 2.0 * (am - s * ap * cos_w),
            ap - s * am * cos_w - beta,
        )
    }
    fn peak(sr: f64, hz: f64, db: f64, q: f64) -> Option<Self> {
        if db == 0.0 {
            return Some(Self::IDENTITY);
        }
        let a = 10.0_f64.powf(db / 40.0);
        let (sin_w, cos_w) = (TAU * hz / sr).sin_cos();
        let alpha = sin_w / (2.0 * q);
        Self::from_raw(
            1.0 + alpha * a,
            -2.0 * cos_w,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos_w,
            1.0 - alpha / a,
        )
    }
    fn mag_sq(&self, w: f64) -> f64 {
        let (s, c) = w.sin_cos();
        let (s2, c2) = (2.0 * s * c, 2.0 * c * c - 1.0);
        let nr = self.b0 as f64 + self.b1 as f64 * c + self.b2 as f64 * c2;
        let ni = -(self.b1 as f64 * s + self.b2 as f64 * s2);
        let dr = 1.0 + self.a1 as f64 * c + self.a2 as f64 * c2;
        let di = -(self.a1 as f64 * s + self.a2 as f64 * s2);
        (nr * nr + ni * ni) / (dr * dr + di * di)
    }
    #[inline]
    fn tick(&self, x: f32, z: &mut [f32; 2]) -> f32 {
        let y = self.b0 * x + z[0];
        let a = self.b1 * x - self.a1 * y + z[1];
        let b = self.b2 * x - self.a2 * y;
        // Truncating each term separately creates asymmetric feedback at the threshold.
        // Reset the *pair* only once the remaining energy is negligible.
        *z = if a.abs() < DENORMAL_EPS && b.abs() < DENORMAL_EPS {
            [0.; 2]
        } else {
            [a, b]
        };
        flush(y)
    }
}

pub struct Eq3 {
    bands: [Biquad; 3],
    state: [[[f32; 2]; 3]; 2],
    bypass: bool,
}

impl Eq3 {
    pub fn new(sample_rate: u32, gains: [f32; 3]) -> Option<Self> {
        let valid_sr = (MIN_SR..=MAX_SR).contains(&sample_rate);
        let valid_g = gains
            .iter()
            .all(|g| g.is_finite() && (-GAIN_LIMIT_DB..=GAIN_LIMIT_DB).contains(g));
        if !valid_sr || !valid_g {
            return None;
        }
        if gains.iter().all(|&g| g == 0.0) {
            return Some(Self {
                bands: [Biquad::IDENTITY; 3],
                state: [[[0.0; 2]; 3]; 2],
                bypass: true,
            });
        }
        let sr = sample_rate as f64;
        let mut bands = [
            Biquad::shelf(sr, BAND_HZ[0], gains[0] as f64, false)?,
            Biquad::peak(sr, BAND_HZ[1], gains[1] as f64, 1.0)?,
            Biquad::shelf(sr, BAND_HZ[2], gains[2] as f64, true)?,
        ];
        let peak = Self::peak_gain(&bands, sr);
        if peak > 1.0 {
            let g = 1.0 / (peak * HEADROOM);
            for c in [&mut bands[0].b0, &mut bands[0].b1, &mut bands[0].b2] {
                *c = (*c as f64 * g) as f32;
            }
        }
        if ![bands[0].b0, bands[0].b1, bands[0].b2]
            .iter()
            .all(|c| c.is_finite())
        {
            return None;
        }
        Some(Self {
            bands,
            state: [[[0.0; 2]; 3]; 2],
            bypass: false,
        })
    }
    fn peak_gain(bands: &[Biquad; 3], sr: f64) -> f64 {
        let (nyq, span, mut max_sq) = (sr * 0.5, (sr * 0.05).ln(), 1.0_f64);
        let mut eval = |hz: f64| {
            let w = TAU * hz / sr;
            let sq = bands.iter().fold(1.0, |acc, b| acc * b.mag_sq(w));
            if sq.is_finite() && sq > max_sq {
                max_sq = sq;
            }
        };
        for hz in [0.0, BAND_HZ[0], BAND_HZ[1], BAND_HZ[2], nyq] {
            eval(hz);
        }
        for i in 0..=256 {
            eval(10.0 * (span * (i as f64 / 256.0)).exp());
        }
        max_sq.sqrt()
    }
    pub fn process(&mut self, interleaved: &mut [f32]) {
        if self.bypass {
            return;
        }
        for frame in interleaved.chunks_exact_mut(2) {
            for (sample, st) in frame.iter_mut().zip(&mut self.state) {
                let mut x = if sample.is_finite() {
                    flush(sample.clamp(-1., 1.))
                } else {
                    0.
                };
                for (band, z) in self.bands.iter().zip(st) {
                    x = band.tick(x, z);
                }
                *sample = x;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sine_rms_peak(sr: u32, gains: [f32; 3], hz: f32) -> (f32, f32) {
        let (warm, meas) = (4_800usize, 4_800usize);
        let mut eq = Eq3::new(sr, gains).unwrap();
        let mut buf = vec![0.0_f32; (warm + meas) * 2];
        for i in 0..(warm + meas) {
            let s = (std::f32::consts::TAU * hz * i as f32 / sr as f32).sin();
            (buf[i * 2], buf[i * 2 + 1]) = (s, s);
        }
        eq.process(&mut buf);
        let (mut sq, mut pk) = (0.0_f64, 0.0_f32);
        for i in warm..(warm + meas) {
            let s = buf[i * 2];
            sq += (s as f64) * (s as f64);
            pk = pk.max(s.abs());
        }
        ((sq / meas as f64).sqrt() as f32, pk)
    }
    #[test]
    fn invalid_pcm_cannot_poison_subsequent_audio() {
        let mut eq = Eq3::new(48000, [6.0, -2.0, 1.5]).unwrap();
        let mut input = [f32::NAN, f32::INFINITY, 0.2, 0.25, 0., 0.];
        eq.process(&mut input);
        assert!(input.iter().all(|v| v.is_finite()));
        assert!(input[2].abs() > 0.0);
    }
    #[test]
    fn invalid_parameters() {
        for sr in [0, 8_000, 9_999, 384_001] {
            assert!(Eq3::new(sr, [0.0; 3]).is_none());
        }
        for g in [-9.1, 9.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for i in 0..3 {
                let mut gs = [0.0; 3];
                gs[i] = g;
                assert!(Eq3::new(48_000, gs).is_none());
            }
        }
        assert!(
            Eq3::new(10_000, [-9.0, 9.0, -9.0]).is_some() && Eq3::new(384_000, [9.0; 3]).is_some()
        );
    }
    #[test]
    fn zero_gain_bypass() {
        let orig = [0.0_f32, -0.0, 0.25, -0.75, f32::MIN_POSITIVE * 0.5, 0.99];
        for gains in [[0.0; 3], [-0.0, 0.0, -0.0]] {
            let mut buf = orig;
            Eq3::new(48_000, gains).unwrap().process(&mut buf);
            assert!(
                buf.iter()
                    .zip(orig)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
        }
    }
    #[test]
    fn stereo_independence() {
        let (mut a, mut b) = ([0.0_f32; 512], [0.0_f32; 512]);
        for i in 0..256 {
            let l = (std::f32::consts::TAU * 120.0 * i as f32 / 48_000.0).sin() * 0.8;
            (a[i * 2], b[i * 2]) = (l, l);
            b[i * 2 + 1] = (std::f32::consts::TAU * 4000.0 * i as f32 / 48_000.0).sin() * 0.8;
        }
        Eq3::new(48_000, [6.0, -3.0, 6.0]).unwrap().process(&mut a);
        Eq3::new(48_000, [6.0, -3.0, 6.0]).unwrap().process(&mut b);
        assert!(a.iter().step_by(2).any(|&s| s != 0.0));
        assert!(a.iter().skip(1).step_by(2).all(|&s| s == 0.0));
        assert!(
            a.iter()
                .step_by(2)
                .zip(b.iter().step_by(2))
                .all(|(x, y)| x.to_bits() == y.to_bits())
        );
    }
    #[test]
    fn bass_vs_upper_mids_and_headroom() {
        let (bass, _) = sine_rms_peak(48_000, [9.0, 0.0, 0.0], 60.0);
        let (mid, _) = sine_rms_peak(48_000, [9.0, 0.0, 0.0], 1_200.0);
        assert!(bass > mid * 2.0, "{bass} vs {mid}");
        for hz in [60.0, 120.0, 350.0, 1_200.0, 4_500.0, 10_000.0] {
            let (_, pk) = sine_rms_peak(48_000, [9.0; 3], hz);
            assert!(pk.is_finite() && pk <= 1.0, "{hz} Hz peak {pk}");
        }
    }
    #[test]
    fn finite_stable_and_denormal_free() {
        for sr in [10_000, 44_100, 48_000, 96_000, 384_000] {
            for gains in [[9.0; 3], [-9.0; 3], [9.0, -9.0, 9.0]] {
                let mut eq = Eq3::new(sr, gains).unwrap();
                let mut buf = vec![0.0_f32; 8_192 * 2];
                (buf[0], buf[1]) = (1.0, -0.5);
                eq.process(&mut buf);
                assert!(
                    buf.iter()
                        .all(|s| s.is_finite() && !s.is_subnormal() && s.abs() <= 2.0)
                );
                if sr == 48_000 {
                    assert!(buf[buf.len() - 64..].iter().all(|&s| s == 0.0));
                }
            }
        }
        let mut tiny = [f32::MIN_POSITIVE * 0.5; 4];
        Eq3::new(48_000, [6.0, 0.0, 0.0])
            .unwrap()
            .process(&mut tiny);
        assert!(tiny.iter().all(|&s| s == 0.0));
    }
}
