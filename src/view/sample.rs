//! Synthetic artwork used only by the explicit preview modes and renderer tests.
use super::blend;
use std::sync::{Arc, OnceLock};
pub fn cover(index: usize) -> Arc<Vec<u8>> {
    static COVERS: [OnceLock<Arc<Vec<u8>>>; 3] = [const { OnceLock::new() }; 3];
    let i = index % 3;
    COVERS[i].get_or_init(|| draw(i)).clone()
}
fn draw(index: usize) -> Arc<Vec<u8>> {
    let (a, b, c, sky) = match index {
        0 => (0x432358, 0xf15f73, 0xffd490, 0x211c36),
        1 => (0x273b71, 0x4feac6, 0xc0feea, 0x0c2249),
        _ => (0x391767, 0xc984f8, 0xeee7ff, 0x311e59),
    };
    let mut tile = Vec::with_capacity(80 * 80 * 4);
    let cx = [48., 22., 44.][index];
    // Integrate the edges instead of rounding ridge heights to whole pixels.
    // These samples are immutable, shared by every synthetic preview frame.
    for y in 0..80 {
        let v = y as f32 + 0.5;
        let base = blend(a, b, y as f32 / 79.);
        for x in 0..80 {
            let u = x as f32 + 0.5;
            let sun = ((u - cx).powi(2) + (v - 29.).powi(2)).sqrt();
            let mut ink = blend(base, c, 14.55 - sun);
            let wet = 36. + 8. * (u * 0.07 + index as f32 * 1.6).sin();
            for j in 0..4 {
                let h = wet + j as f32 * 10. + (u * 0.1 + j as f32 * 1.5).sin() * 6.;
                ink = blend(
                    ink,
                    blend(b, sky, 0.3 + j as f32 * 0.23),
                    0.5 + (v - h) * 0.82,
                );
            }
            tile.extend_from_slice(&(ink | 0xff000000).to_le_bytes());
        }
    }
    Arc::new(tile)
}
