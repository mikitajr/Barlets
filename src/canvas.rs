pub type Color = u32;
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct R(pub i32, pub i32, pub i32, pub i32);
use crate::storage::wide;
use std::{collections::BTreeMap, mem::size_of, ptr::null_mut};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};
impl R {
    pub fn hit(self, x: i32, y: i32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
    pub fn inset(self, amount: i32) -> Self {
        Self(
            self.0 + amount,
            self.1 + amount,
            self.2 - amount * 2,
            self.3 - amount * 2,
        )
    }
    pub fn scaled(self, dpi: u32) -> RECT {
        RECT {
            left: px(self.0, dpi),
            top: px(self.1, dpi),
            right: px(self.0 + self.2, dpi),
            bottom: px(self.1 + self.3, dpi),
        }
    }
}
pub fn px(dip: i32, dpi: u32) -> i32 {
    (dip as f64 * dpi as f64 / 96.0).round() as i32
}
pub fn dip(pixel: i32, dpi: u32) -> i32 {
    (pixel as f64 * 96.0 / dpi.max(1) as f64).floor() as i32
}
pub fn blend(a: Color, b: Color, fraction: f32) -> Color {
    let t = (fraction.clamp(0.0, 1.0) * 256.) as u32;
    let rb = ((a & 0xff00ff) * (256 - t) + (b & 0xff00ff) * t) >> 8;
    let g = ((a & 0xff00) * (256 - t) + (b & 0xff00) * t) >> 8;
    (rb & 0xff00ff) | (g & 0xff00)
}
struct Label {
    rect: R,
    text: String,
    size: i32,
    weight: i32,
    color: Color,
    align: u32,
    icon: bool,
}
pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    w: usize,
    h: usize,
    pub dpi: u32,
    fonts: BTreeMap<(i32, i32, bool), HFONT>,
    labels: Vec<Label>,
}
impl Surface {
    pub fn new(w: i32, h: i32, dpi: u32) -> Option<Self> {
        if !(48..=768).contains(&dpi) || !(1..=1400).contains(&w) || !(1..=1400).contains(&h) {
            return None;
        }
        let (w, h) = (px(w, dpi), px(h, dpi));
        if w * h > 16_000_000 {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        // A top-down 32-bit DIB has exactly width*height addressable, aligned u32 pixels.
        // This !Send wrapper owns the DC and bitmap. GDI work is flushed before CPU access.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            if previous.is_null() {
                DeleteObject(bitmap);
                DeleteDC(dc);
                return None;
            }
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                w: w as usize,
                h: h as usize,
                dpi,
                fonts: BTreeMap::new(),
                labels: Vec::new(),
            })
        }
    }
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }
    pub fn pixels(&self) -> &[u32] {
        // DIB memory lives exactly as long as self, drawing occurs only with &mut self.
        unsafe { std::slice::from_raw_parts(self.bits, self.w * self.h) }
    }
    fn buf(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.w * self.h) }
    }
    pub fn clear(&mut self, c: Color) {
        self.labels.clear();
        self.buf().fill(c)
    }
    pub fn fill(&mut self, r: R, radius: i32, c: Color) {
        let R(x, y, w, h) = r;
        let (left, top, right, bottom) = (
            px(x, self.dpi),
            px(y, self.dpi),
            px(x + w, self.dpi),
            px(y + h, self.dpi),
        );
        if right <= left || bottom <= top {
            return;
        }
        let rad = px(radius, self.dpi)
            .max(0)
            .min((bottom - top) / 2)
            .min((right - left) / 2);
        let width = self.w;
        let height = self.h as i32;
        let pixels = self.buf();
        for row in top.max(0)..bottom.min(height) {
            let mut l = left;
            let mut r = right;
            let v = rad - (row - top).min(bottom - 1 - row);
            let line = &mut pixels[row as usize * width..(row as usize + 1) * width];
            if v > 0 {
                let dy = v as f32 - 0.5;
                let corner = rad as f32 - ((rad * rad) as f32 - dy * dy).max(0.).sqrt();
                let fade = 1.0 - corner.fract();
                l += corner as i32;
                r -= corner as i32;
                for i in [l, r - 1] {
                    if let Some(pixel) = line.get_mut(i as usize) {
                        *pixel = blend(*pixel, c, fade);
                    }
                }
                l += 1;
                r -= 1;
            }
            l = l.max(0);
            r = r.min(width as i32);
            if l < r {
                line[l as usize..r as usize].fill(c)
            }
        }
    }
    /// Clockwise gauge with a soft edge. A missing measurement has no filled arc.
    pub fn ring(&mut self, r: R, thickness: i32, fraction: f32, track: Color, ink: Color) {
        let R(x, y, d, _) = r;
        let ratio = self.dpi as f32 / 96.;
        let radius = d as f32 * ratio / 2.;
        let (cx, cy) = (x as f32 * ratio + radius, y as f32 * ratio + radius);
        let inner = radius - thickness as f32 * ratio;
        let limit = fraction.clamp(0., 1.) * std::f32::consts::TAU;
        let width = self.w;
        let height = self.h as i32;
        let buf = self.buf();
        for j in (cy - radius).max(0.) as i32..((cy + radius).ceil() as i32).min(height) {
            let dy = j as f32 + 0.5 - cy;
            for i in (cx - radius).max(0.) as i32..((cx + radius).ceil() as i32).min(width as i32) {
                let dx = i as f32 + 0.5 - cx;
                let dist = (dx * dx + dy * dy).sqrt();
                let coverage = (radius + 0.5 - dist).min(dist - inner + 0.5);
                if coverage <= 0. {
                    continue;
                }
                let angle = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
                let pixel = &mut buf[j as usize * width + i as usize];
                *pixel = blend(*pixel, if angle < limit { ink } else { track }, coverage);
            }
        }
    }
    pub fn sparkle(&mut self, cx: i32, cy: i32, r: i32, color: Color) {
        let (cx, cy, r) = (px(cx, self.dpi), px(cy, self.dpi), px(r, self.dpi).max(1));
        let width = self.w;
        let height = self.h as i32;
        let buf = self.buf();
        for j in (cy - r).max(0)..(cy + r).min(height) {
            let y = (j as f32 + 0.5 - cy as f32).abs() / r as f32;
            let half = (1. - y.sqrt()).powi(2) * r as f32 + 0.4;
            for i in (cx - r).max(0)..(cx + r).min(width as i32) {
                let alpha = half + 0.5 - (i as f32 + 0.5 - cx as f32).abs();
                if alpha > 0.0 {
                    let p = &mut buf[j as usize * width + i as usize];
                    *p = blend(*p, color, alpha);
                }
            }
        }
    }
    fn text(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color, align: u32) {
        self.labels.push(Label {
            rect: r,
            text: s.into(),
            size,
            weight,
            color: c,
            align,
            icon: weight == 0,
        });
    }
    pub fn left(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color) {
        self.text(r, s, size, weight, c, DT_LEFT)
    }
    pub fn center(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color) {
        self.text(r, s, size, weight, c, DT_CENTER)
    }
    pub fn right(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color) {
        self.text(r, s, size, weight, c, DT_RIGHT)
    }
    pub fn icon(&mut self, r: R, glyph: char, size: i32, c: Color) {
        self.text(r, &glyph.to_string(), size, 0, c, DT_CENTER)
    }
    pub fn finish(&mut self) {
        // Flush the GDI command buffer before exposing any DIB memory again.
        unsafe {
            for label in self.labels.drain(..) {
                let size = px(label.size, self.dpi);
                let key = (size, label.weight, label.icon);
                let font = *self.fonts.entry(key).or_insert_with(|| {
                    let family = if label.icon {
                        "Segoe Fluent Icons"
                    } else {
                        "Segoe UI"
                    };
                    CreateFontW(
                        -size,
                        0,
                        0,
                        0,
                        if label.icon { 400 } else { label.weight },
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        0,
                        0,
                        CLEARTYPE_QUALITY as u32,
                        0,
                        wide(family).as_ptr(),
                    )
                });
                if font.is_null() {
                    continue;
                }
                let old = SelectObject(self.dc, font);
                let c = label.color;
                SetTextColor(
                    self.dc,
                    ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff),
                );
                let mut rect = label.rect.scaled(self.dpi);
                let text = wide(&label.text);
                DrawTextW(
                    self.dc,
                    text.as_ptr(),
                    (text.len() - 1) as i32,
                    &mut rect,
                    label.align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                SelectObject(self.dc, old);
            }
            GdiFlush();
        }
    }
    /// # Safety
    /// The destination must be a live window DC on this thread, obtained with BeginPaint or GetDC.
    pub unsafe fn present(&self, dest: HDC) {
        unsafe {
            BitBlt(
                dest,
                0,
                0,
                self.w as i32,
                self.h as i32,
                self.dc,
                0,
                0,
                SRCCOPY,
            );
            GdiFlush();
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        // Restore the original stock bitmap before releasing our objects.
        unsafe {
            SelectObject(self.dc, self.previous);
            for &font in self.fonts.values() {
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixel_mapping_matches_hit_targets() {
        assert_eq!(px(40, 144), 60);
        assert_eq!(dip(64, 192), 32);
        assert!(R(10, 20, 20, 20).hit(29, 39));
        assert!(!R(10, 20, 20, 20).hit(30, 39));
        assert_eq!(px(-5, 192), -10);
    }
    #[test]
    fn preserves_rgb_and_antialiased_edges() {
        assert_eq!(blend(0x001020, 0xF04000, 0.5), 0x782810);
        let mut s = Surface::new(20, 20, 96).unwrap();
        s.fill(R(0, 0, 20, 20), 0, 0x132030);
        s.fill(R(1, 1, 18, 18), 9, 0xFFE066);
        assert_eq!(s.pixels().get(210), Some(&0xFFE066));
        assert_eq!(s.pixels()[0], 0x132030);
        assert_eq!(s.pixels()[21], 0x132030);
        assert!(s.pixels().iter().any(|&p| p != 0x132030 && p != 0xFFE066));
    }
}
