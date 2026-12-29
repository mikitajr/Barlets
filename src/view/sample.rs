//! Synthetic artwork used only by the explicit preview modes and renderer tests.
use super::{R, Surface, blend};
use std::sync::{Arc, OnceLock};
pub fn cover(index: usize) -> Arc<Vec<u8>> {
    static COVERS: [OnceLock<Arc<Vec<u8>>>; 3] = [const { OnceLock::new() }; 3];
    let i = index % 3;
    COVERS[i].get_or_init(|| draw(i)).clone()
}
fn draw(index: usize) -> Arc<Vec<u8>> {
    let Some(mut tile) = Surface::new(80, 80, 96) else {
        return Arc::new(vec![255; 80 * 80 * 4]);
    };
    let (a, b, c, sky) = match index {
        0 => (0x432358, 0xf15f73, 0xffd490, 0x211c36),
        1 => (0x273b71, 0x4feac6, 0xc0feea, 0x0c2249),
        _ => (0x391767, 0xc984f8, 0xeee7ff, 0x311e59),
    };
    for y in 0..80 {
        tile.fill(R(0, y, 80, 1), 0, blend(a, b, y as f32 / 79.));
    }
    let cx = [48, 22, 44][index];
    tile.fill(R(cx - 14, 15, 28, 28), 14, c);
    for x in 0..80 {
        let wet = 36. + 8. * (x as f32 * 0.07 + index as f32 * 1.6).sin();
        for j in 0..4 {
            let h = (wet + j as f32 * 10. + (x as f32 * 0.1 + j as f32 * 1.5).sin() * 6.) as i32;
            tile.fill(R(x, h, 1, 80 - h), 0, blend(b, sky, 0.3 + j as f32 * 0.23));
        }
    }
    Arc::new(tile.pixels().iter().flat_map(|p| p.to_le_bytes()).collect())
}
