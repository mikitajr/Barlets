//! Measures the filter alone, on generated PCM. No capture, endpoint, DLL, driver
//! or device changes. Excluded from the desktop binary and the distribution.
mod bands;
use bands::Eq3;
use std::{hint::black_box, time::Instant};
fn main() {
    const RATE: u32 = 48_000;
    const SECONDS: usize = 60;
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let wave: [f32; 960] = std::array::from_fn(|i| {
        let t = (i / 2) as f32 * std::f32::consts::TAU / RATE as f32;
        (t * 100.).sin() * 0.32 + (t * 1300.).cos() * 0.21 + (t * 6200.).sin() * 0.16
    });
    println!(
        "Synthetic stereo, 48 kHz, f32, buffers=10ms, cores={cores}, filter_bytes={}",
        size_of::<Eq3>()
    );
    for gains in [[0., 0., 0.], [6., -2., 1.5], [9., -9., 9.]] {
        let mut times = [0f64; 7];
        let mut peak = 0f32;
        for cost in &mut times {
            let mut eq = Eq3::new(RATE, gains).unwrap();
            let start = Instant::now();
            for _ in 0..100 * SECONDS {
                let mut buf = black_box(wave);
                eq.process(black_box(&mut buf));
                black_box(&buf);
                peak = peak.max(buf[112].abs());
            }
            *cost = start.elapsed().as_secs_f64();
        }
        times.sort_by(f64::total_cmp);
        let one = times[3] * 100. / SECONDS as f64;
        println!(
            "gains={gains:?} sec_of_input={SECONDS} median_ms={:.3} one_core_pct={one:.4} total_normalized_pct={:.5} observed={peak:.5}",
            times[3] * 1000.,
            one / cores as f64
        );
    }
}
