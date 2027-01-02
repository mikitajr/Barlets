//! Pixel-centred sampling for both static and moving 80×80 album covers.
//! Keep the same two horizontal RGB blends and then one vertical blend.
//! Alpha uses the original fractional positions until the final rounding.
use super::{Color, R, Surface, blend, blend_weight, cover_radius, over};

pub(super) const COVER_SIDE: usize = 80;
pub(super) type Row = [[u8; 4]; COVER_SIDE];

pub(super) fn rows(image: &[u8]) -> &[Row] {
    image.as_chunks::<4>().0.as_chunks::<COVER_SIDE>().0
}

#[derive(Clone, Copy, Default)]
pub(super) struct Tap {
    pub unit: f32,
    fraction: f32,
    low: u8,
    high: u8,
    weight: u16,
}
impl Tap {
    fn at(sample: f32, unit: f32) -> Self {
        let sample = sample.clamp(0., (COVER_SIDE - 1) as f32);
        let low = sample as u8;
        let high = (low + 1).min((COVER_SIDE - 1) as u8);
        let fraction = sample - low as f32;
        Self {
            unit,
            fraction,
            low,
            high,
            weight: (fraction * 256.) as u16,
        }
    }
    pub fn moving(pos: f32, center: f32, half: f32) -> Self {
        let unit = ((pos - (center - half)) / (2. * half)).clamp(0., 1.);
        Self::at(unit * COVER_SIDE as f32 - 0.5, unit)
    }
    fn fixed(pos: i32, size: i32) -> Self {
        Self::at(
            (pos as f32 + 0.5) * COVER_SIDE as f32 / size as f32 - 0.5,
            0.,
        )
    }
    #[inline]
    pub fn rows(self, data: &[Row]) -> (&Row, &Row) {
        (&data[self.low as usize], &data[self.high as usize])
    }
}

pub(super) struct Sample {
    pub rgb: Color,
    texels: [u32; 4],
}
impl Sample {
    #[inline(always)]
    pub fn new(rows: (&Row, &Row), x: Tap, y: Tap) -> Self {
        let a = u32::from_le_bytes(rows.0[x.low as usize]);
        let b = u32::from_le_bytes(rows.0[x.high as usize]);
        let c = u32::from_le_bytes(rows.1[x.low as usize]);
        let d = u32::from_le_bytes(rows.1[x.high as usize]);
        let rgb = blend_weight(
            blend_weight(a, b, x.weight.into()),
            blend_weight(c, d, x.weight.into()),
            y.weight.into(),
        );
        Self {
            rgb,
            texels: [a, b, c, d],
        }
    }
    #[inline]
    pub fn opaque(&self) -> bool {
        let [a, b, c, d] = self.texels;
        (a & b & c & d) >> 24 == 255
    }
    #[inline]
    pub fn alpha(&self, x: Tap, y: Tap) -> f32 {
        let [a, b, c, d] = self.texels;
        let tx = x.fraction;
        let ty = y.fraction;
        let alpha = |v: u32| (v >> 24) as f32;
        (1. - ty) * ((1. - tx) * alpha(a) + tx * alpha(b))
            + ty * ((1. - tx) * alpha(c) + tx * alpha(d))
    }
}

impl Surface {
    pub fn art(&mut self, r: R, image: &[u8]) {
        if image.len() != COVER_SIDE * COVER_SIDE * 4 {
            return;
        }
        let rect = r.scaled(self.dpi);
        let size = rect.right - rect.left;
        if size <= 0 {
            return;
        }
        let data = rows(image);
        let dpi_scale = 96. / self.dpi as f32;
        let radius = cover_radius(r) / dpi_scale;
        let distance = |i: i32| (radius - (i.min(size - 1 - i) as f32 + 0.5)).max(0.);
        let w = self.w;
        let left = rect.left.clamp(0, w as i32);
        let right = rect.right.clamp(0, w as i32);
        let top = rect.top.clamp(0, self.h as i32);
        let bottom = rect.top.saturating_add(size).clamp(0, self.h as i32);
        let pixels = self.buf();

        // Precompute the horizontal coordinates once per block. The ordinary
        // taskbar cover fits in one block, with bounded stack use at any DPI.
        let mut columns = [(Tap::default(), 0f32); 128];
        for start in (left..right).step_by(columns.len()) {
            let count = columns.len().min((right - start) as usize);
            let block = &mut columns[..count];
            for (i, column) in block.iter_mut().enumerate() {
                let x = start - rect.left + i as i32;
                *column = (Tap::fixed(x, size), distance(x));
            }
            for row in top..bottom {
                let j = row - rect.top;
                let y = Tap::fixed(j, size);
                let rows = y.rows(data);
                let dy = distance(j);
                let at = row as usize * w + start as usize;
                for (i, (&(x, dx), dst)) in
                    block.iter().zip(&mut pixels[at..at + count]).enumerate()
                {
                    let sample = Sample::new(rows, x, y);
                    if dx == 0. && dy == 0. && sample.opaque() {
                        *dst = sample.rgb | 0xff00_0000;
                        continue;
                    }
                    let edge = radius - (dx * dx + dy * dy).sqrt();
                    let coverage = (edge + 0.5).clamp(0., 1.);
                    let alpha = (coverage * sample.alpha(x, y)).round() as u32;
                    // Upper-left reflection and shallow lower shadow.
                    let rim = (0.86 - edge * dpi_scale).clamp(0., 1.);
                    let angle = 1. - (start - rect.left + i as i32 + j) as f32 / size as f32;
                    let tint = if angle > 0. { 0xffffff } else { 0 };
                    let rgb = blend(sample.rgb, tint, rim * angle.abs() * 0.43);
                    *dst = over(*dst, rgb, alpha);
                }
            }
        }
    }
}
