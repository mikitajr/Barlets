pub type Color = u32;
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct R(pub i32, pub i32, pub i32, pub i32);
use crate::storage::wide;
mod ambient;
mod brands;
mod effect;
mod expand;
pub use expand::Expansion;
mod gauge;
mod indicator;
mod labels;
mod roll;
mod selector;
mod slide;
pub(crate) use gauge::Profile;
pub use slide::PageSlide;
mod symbols;
pub use symbols::Mark;
mod typeface;
pub use effect::EffectSpec;
/// Natural DirectWrite advances are device independent, so the taskbar can size the child
/// before allocating its pixel buffer. Share the existing thread's formats if available.
pub fn label_width(text: &str, size: i32, weight: i32) -> i32 {
    label_widths([(text, size, weight)])[0]
}
pub(crate) fn label_widths<const N: usize>(labels: [(&str, i32, i32); N]) -> [i32; N] {
    // At cold start there is no resident Surface yet. Keep one DirectWrite
    // context alive for all labels belonging to the same widget.
    let fonts = typeface::Fonts::new();
    labels.map(|(text, size, weight)| {
        fonts
            .width(text, 96, size, weight)
            .unwrap_or_else(|| text.chars().count() as i32 * (size + 2) / 2)
    })
}
use std::{collections::BTreeMap, mem::size_of, ptr::null_mut};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform,
};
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
pub const fn blend(a: Color, b: Color, fraction: f32) -> Color {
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
fn cover_radius(rect: R) -> f32 {
    (rect.2.min(rect.3) as f32 * 0.225).clamp(4.0, 14.0)
}
const MAX_SURFACE_PIXELS: i32 = 16_000_000;

pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    w: usize,
    h: usize,
    pub dpi: u32,
    thin_icons: bool,
    fonts: BTreeMap<(i32, i32, bool), HFONT>,
    labels: labels::Labels,
    #[cfg(test)]
    pub(crate) overflow: Option<Vec<(R, String, i32)>>,
    mask: Option<Box<Surface>>,
    text_engine: typeface::Fonts,
    effects: Vec<effect::Layer>,
    sheen: ambient::Sheen,
    pill: Option<Box<selector::Layer>>,
    roll: Option<Box<roll::Layers>>,
}
fn dib_color(v: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(v as u8, (v >> 8) as u8, (v >> 16) as u8, 255)
}

impl Surface {
    pub fn new(w: i32, h: i32, dpi: u32) -> Option<Self> {
        if !(48..=768).contains(&dpi) || !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
            return None;
        }
        let (w, h) = (px(w, dpi), px(h, dpi));
        if w.checked_mul(h)? > MAX_SURFACE_PIXELS {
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
                thin_icons: false,
                fonts: BTreeMap::new(),
                labels: Default::default(),
                #[cfg(test)]
                overflow: None,
                mask: None,
                text_engine: typeface::Fonts::new(),
                effects: Vec::new(),
                sheen: Default::default(),
                pill: None,
                roll: None,
            })
        }
    }
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }
    pub fn set_thin_icons(&mut self, thin: bool) {
        if self.thin_icons != thin {
            self.thin_icons = thin;
            // The mixer retains its icon mask across clears during a roll.
            self.roll = None;
        }
    }
    pub fn icon_weight(&self) -> f32 {
        if self.thin_icons { 1.0 } else { 1.16 }
    }
    pub fn pixels(&self) -> &[u32] {
        // DIB memory lives exactly as long as self, drawing occurs only with &mut self.
        unsafe { std::slice::from_raw_parts(self.bits, self.w * self.h) }
    }
    fn buf(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.w * self.h) }
    }

    /// Both WIC and the SVG atlas use premultiplied BGRA, matching the top-down DIB.
    pub(crate) fn premultiplied(&mut self, r: R, side: u32, bgra: &[u8]) {
        use tiny_skia::{FilterQuality, PixmapPaint, PixmapRef};
        let Some(src) = PixmapRef::from_bytes(bgra, side, side) else {
            return;
        };
        let rect = r.scaled(self.dpi);
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return;
        }
        let paint = PixmapPaint {
            quality: if width as u32 == side && height as u32 == side {
                FilterQuality::Nearest
            } else {
                FilterQuality::Bilinear
            },
            ..Default::default()
        };
        let tr = Transform::from_row(
            width as f32 / side as f32,
            0.,
            0.,
            height as f32 / side as f32,
            rect.left as f32,
            rect.top as f32,
        );
        // Both views use the same channel order, and no GDI access occurs here.
        let buf =
            unsafe { std::slice::from_raw_parts_mut(self.bits.cast::<u8>(), self.w * self.h * 4) };
        if let Some(mut map) = PixmapMut::from_bytes(buf, self.w as u32, self.h as u32) {
            map.draw_pixmap(0, 0, src, &paint, tr, None);
        }
    }
    pub fn clear_region(&mut self, r: R, argb: Color) {
        let r = r.scaled(self.dpi);
        let (w, h) = (self.w, self.h);
        let left = r.left.clamp(0, w as i32) as usize;
        let right = r.right.clamp(left as i32, w as i32) as usize;
        let pixels = self.buf();
        for y in (r.top.max(0) as usize)..(r.bottom.clamp(0, h as i32) as usize) {
            pixels[y * w + left..y * w + right].fill(argb);
        }
    }
    pub fn clear(&mut self, c: Color) {
        self.effects.clear();
        self.pill = None;
        self.reset_sheen();
        self.labels.clear(self.dpi);
        self.buf().fill(c)
    }
    fn path(&mut self, builder: PathBuilder, c: Color, stroke: f32) {
        let Some(path) = builder.finish() else { return };
        self.draw_path(&path, c, stroke)
    }
    fn draw_path(&mut self, path: &Path, c: Color, stroke: f32) {
        self.paint_path(path, c, stroke, None)
    }
    fn paint_path(&mut self, path: &Path, c: Color, stroke: f32, lower: Option<(f32, Color)>) {
        // A one-physical-pixel transition keeps the level and the matching
        // inverse icon aligned, even on a fractional scale. No temporary bitmap.
        let gradient = lower.map(|(y, ink)| {
            let half = 0.5 / (self.dpi as f32 / 96.);
            (y - half, y + half, ink)
        });
        self.vertical_path(path, c, stroke, gradient);
    }
    fn vertical_path(
        &mut self,
        path: &Path,
        c: Color,
        stroke: f32,
        gradient: Option<(f32, f32, Color)>,
    ) {
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        // The DIB stores B,G,R,A. Swapping the paint channels lets tiny-skia draw into it directly.
        paint.set_color_rgba8(c as u8, (c >> 8) as u8, (c >> 16) as u8, 255);
        if let Some((start, end, ink)) = gradient {
            use tiny_skia::{GradientStop, LinearGradient, Point, SpreadMode};
            if let Some(shader) = LinearGradient::new(
                Point::from_xy(0., start),
                Point::from_xy(0., end),
                vec![
                    GradientStop::new(0., dib_color(c)),
                    GradientStop::new(1., dib_color(ink)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                paint.shader = shader;
            }
        }
        self.raster_path(path, stroke, &paint);
    }

    /// A single antialiased, round-ended stroke with equally spaced colour stops.
    pub(crate) fn color_ramp(&mut self, R(x, y, w, h): R, colors: &[Color]) {
        use tiny_skia::{GradientStop, LinearGradient, Point, SpreadMode};
        if colors.len() < 2 || w <= h || h <= 0 {
            return;
        }
        let radius = h as f32 * 0.5;
        let y = y as f32 + radius;
        let a = Point::from_xy(x as f32 + radius, y);
        let b = Point::from_xy((x + w) as f32 - radius, y);
        let stops = colors
            .iter()
            .enumerate()
            .map(|(i, &color)| {
                GradientStop::new(i as f32 / (colors.len() - 1) as f32, dib_color(color))
            })
            .collect();
        let Some(shader) = LinearGradient::new(a, b, stops, SpreadMode::Pad, Transform::identity())
        else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Default::default()
        };
        let mut path = PathBuilder::new();
        path.move_to(a.x, y);
        path.line_to(b.x, y);
        if let Some(path) = path.finish() {
            self.raster_path(&path, h as f32, &paint);
        }
    }

    fn raster_path(&mut self, path: &Path, stroke: f32, paint: &Paint<'_>) {
        let (w, h) = (self.w as u32, self.h as u32);
        let ratio = self.dpi as f32 / 96.;
        let tr = Transform::from_scale(ratio, ratio);
        // No simultaneous GDI access. A u32 pixel is exactly four adjacent bytes.
        let pixels =
            unsafe { std::slice::from_raw_parts_mut(self.bits.cast::<u8>(), self.w * self.h * 4) };
        let Some(mut map) = PixmapMut::from_bytes(pixels, w, h) else {
            return;
        };
        if stroke > 0. {
            map.stroke_path(
                path,
                paint,
                &Stroke {
                    width: stroke,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                },
                tr,
                None,
            );
        } else {
            map.fill_path(path, paint, FillRule::Winding, tr, None);
        }
    }
    pub fn fill(&mut self, r: R, radius: i32, c: Color) {
        self.tank(r, radius, c, None)
    }
    pub(crate) fn tank(&mut self, r: R, radius: i32, c: Color, lower: Option<(f32, Color)>) {
        let R(x, y, w, h) = r;
        if w <= 0 || h <= 0 {
            return;
        }
        let (l, t, rr, b) = (x as f32, y as f32, (x + w) as f32, (y + h) as f32);
        let a = (radius.max(0) as f32).min(w.min(h) as f32 * 0.5);
        let k = a * 0.5522848;
        let mut p = PathBuilder::new();
        p.move_to(l + a, t);
        p.line_to(rr - a, t);
        p.cubic_to(rr - a + k, t, rr, t + a - k, rr, t + a);
        p.line_to(rr, b - a);
        p.cubic_to(rr, b - a + k, rr - a + k, b, rr - a, b);
        p.line_to(l + a, b);
        p.cubic_to(l + a - k, b, l, b - a + k, l, b - a);
        p.line_to(l, t + a);
        p.cubic_to(l, t + a - k, l + a - k, t, l + a, t);
        p.close();
        if let Some(path) = p.finish() {
            self.paint_path(&path, c, 0., lower);
        }
    }
    /// Fade under a measured series. Points have increasing x, in DIPs.
    pub(crate) fn trace(&mut self, points: &[(f32, f32)], bottom: i32, ink: Color) {
        let ratio = self.dpi as f32 / 96.;
        let end = px(bottom, self.dpi).min(self.h as i32);
        let width = self.w;
        let target = self.buf();
        for pair in points.windows(2) {
            let (x0, y0) = pair[0];
            let (x1, y1) = pair[1];
            if x1 <= x0 {
                continue;
            }
            let left = (x0 * ratio).round().max(0.) as i32;
            let right = ((x1 * ratio).round() as i32).min(width as i32);
            for x in left..right {
                let at = ((x as f32 + 0.5) / ratio - x0) / (x1 - x0);
                let top = ((y0 + (y1 - y0) * at) * ratio).round().max(0.) as i32;
                for y in top..end {
                    let opacity = (42 * (end - y) / (end - top)) as u32;
                    let i = y as usize * width + x as usize;
                    target[i] = over(target[i], ink, opacity);
                }
            }
        }
    }
    pub fn line(&mut self, points: &[(f32, f32)], width: f32, c: Color) {
        if let Some((&(x, y), rest)) = points.split_first() {
            let mut p = PathBuilder::new();
            p.move_to(x, y);
            for &(tx, ty) in rest {
                p.line_to(tx, ty);
            }
            self.path(p, c, width);
        }
    }
    pub fn ring(&mut self, r: R, width: i32, fraction: f32, track: Color, ink: Color) {
        let radius = (r.2 - width) as f32 / 2.;
        let (x, y) = (r.0 as f32 + r.2 as f32 / 2., r.1 as f32 + r.3 as f32 / 2.);
        if let Some(path) = PathBuilder::from_circle(x, y, radius) {
            self.draw_path(&path, track, width as f32)
        }
        if fraction <= 0. {
            return;
        }
        let mut p = PathBuilder::new();
        p.move_to(x, y - radius);
        let arc = std::f32::consts::TAU * fraction.min(1.);
        let steps = (arc * radius).ceil().max(1.) as usize;
        for i in 1..=steps {
            let (s, c) = (i as f32 * arc / steps as f32).sin_cos();
            p.line_to(x + s * radius, y - c * radius);
        }
        self.path(p, ink, width as f32);
    }
    pub fn art(&mut self, r: R, image: &[u8]) {
        const N: usize = 80;
        if image.len() != N * N * 4 {
            return;
        }
        let rect = r.scaled(self.dpi);
        let size = rect.right - rect.left;
        let dpi_scale = 96. / self.dpi as f32;
        let rad = cover_radius(r) / dpi_scale;
        let w = self.w;
        let h = self.h;
        let target = self.buf();
        for j in 0..size {
            let y = (j + rect.top) as usize;
            if y >= h {
                continue;
            }
            let dy = (rad - (j.min(size - 1 - j) as f32 + 0.5)).max(0.);
            for i in 0..size {
                let x = (i + rect.left) as usize;
                if x >= w {
                    continue;
                }
                let dx = (rad - (i.min(size - 1 - i) as f32 + 0.5)).max(0.);
                let distance = if dx > 0. || dy > 0. {
                    rad - (dx * dx + dy * dy).sqrt()
                } else {
                    rad
                };
                let alpha = (distance + 0.5).clamp(0., 1.);
                // Pixel-centred bilinear filtering. The same 80x80 cache serves a small
                // taskbar tile and a larger media card on a high-DPI monitor.
                let at = |q: i32| {
                    let s =
                        ((q as f32 + 0.5) * N as f32 / size as f32 - 0.5).clamp(0., (N - 1) as f32);
                    let a = s as usize;
                    (a, (a + 1).min(N - 1), s - a as f32)
                };
                let (l, r, u) = at(i);
                let (top, bottom, v) = at(j);
                let sample = |row, col| {
                    let k: usize = (row * N + col) * 4;
                    u32::from_le_bytes([image[k], image[k + 1], image[k + 2], 0])
                };
                let color = blend(
                    blend(sample(top, l), sample(top, r), u),
                    blend(sample(bottom, l), sample(bottom, r), u),
                    v,
                );
                let opacity = |row: usize, col: usize| image[(row * N + col) * 4 + 3] as f32;
                let coverage = (1. - v) * ((1. - u) * opacity(top, l) + u * opacity(top, r))
                    + v * ((1. - u) * opacity(bottom, l) + u * opacity(bottom, r));
                // Soft inner reflection on the upper-left edge, a shallow shadow
                // underneath. Preserve image alpha rather than adding an opaque rim.
                let rim = (0.86 - distance * dpi_scale).clamp(0., 1.);
                let angle = 1. - (i + j) as f32 / (size.max(1)) as f32;
                let tint = if angle > 0. { 0xffffff } else { 0 };
                let shade = blend(color, tint, rim * angle.abs() * 0.43);
                target[y * w + x] =
                    over(target[y * w + x], shade, (alpha * coverage).round() as u32);
            }
        }
    }
    pub fn text_width(&self, text: &str, size: i32, weight: i32) -> i32 {
        self.text_engine
            .width(text, self.dpi, size, weight)
            .unwrap_or_else(|| text.chars().count() as i32 * (size + 2) / 2)
    }
    fn text(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color, align: u32) {
        #[cfg(test)]
        if weight > 0 && self.overflow.is_some() {
            let width = self.text_width(s, size, weight);
            if width > r.2
                && let Some(lines) = self.overflow.as_mut()
            {
                lines.push((r, s.to_owned(), width));
            }
        }
        self.labels.push(r, s, size, weight, c, align);
    }
    pub fn left(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color) {
        self.text(r, s, size, weight, c, DT_LEFT)
    }
    pub fn center(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color) {
        self.text(r, s, size, weight, c, DT_CENTER)
    }
    /// Shade only the existing artwork. Preserve its rounded alpha mask and
    /// use a short crossfade without a second DIB or a new taskbar window.
    pub(crate) fn cover_meter(&mut self, r: R, level: Option<u8>, phase: u8) {
        let b = r.scaled(self.dpi);
        let stride = self.w;
        if b.left < 0 || b.top < 0 || b.right > stride as i32 || b.bottom > self.h as i32 {
            return;
        }
        let rows = || {
            (b.top..b.bottom).map(|y| {
                let start = y as usize * stride;
                start + b.left as usize..start + b.right as usize
            })
        };
        let mut original = Vec::new();
        if phase != 255 {
            original.reserve(((b.right - b.left) * (b.bottom - b.top)) as usize);
        }
        let pixels = self.buf();
        for row in rows() {
            if phase != 255 {
                original.extend_from_slice(&pixels[row.clone()]);
            }
            for px in &mut pixels[row] {
                *px = (*px & 0xff000000) | blend(*px, 0, 0.78);
            }
        }
        let R(x, y, w, h) = r;
        let big = w > 48;
        let pad = if big { 10 } else { 4 };
        let height = if big { 4 } else { 2 };
        let rail = R(x + pad, y + h - height - pad, w - 2 * pad, height);
        let digits = level.map_or_else(|| "—".to_string(), |v| v.to_string());
        let size = if big {
            23
        } else if w < 28 {
            11
        } else {
            13
        };
        let top = if big {
            self.mark(R(x + (w - 16) / 2, y + 7, 16, 16), Mark::Speaker, 0xeeeeef);
            22
        } else {
            0
        };
        self.center(
            R(x, y + top, w, rail.1 - y - top),
            &digits,
            size,
            700,
            0xffffff,
        );
        if let Some(v) = level {
            self.fill(rail, height, 0x646469);
            if v != 0 {
                self.fill(
                    R(
                        rail.0,
                        rail.1,
                        ((rail.2 * i32::from(v.min(100)) + 50) / 100).max(height),
                        height,
                    ),
                    height,
                    0xffffff,
                );
            }
        }
        if phase != 255 {
            self.finish();
            let mut source = original.into_iter();
            let pixels = self.buf();
            for row in rows() {
                for (p, from) in pixels[row].iter_mut().zip(&mut source) {
                    *p = (from & 0xff000000) | blend(from, *p, f32::from(phase) / 255.);
                }
            }
        }
    }
    pub fn right(&mut self, r: R, s: &str, size: i32, weight: i32, c: Color) {
        self.text(r, s, size, weight, c, DT_RIGHT)
    }
    pub fn icon(&mut self, r: R, glyph: char, size: i32, c: Color) {
        self.text(r, &glyph.to_string(), size, 0, c, DT_CENTER)
    }
    pub fn finish(&mut self) {
        if self.labels.pending().is_empty() {
            return;
        }
        // DirectWrite supplies grayscale coverage at device resolution, without ClearType
        // fringes on transparent pixels. Reserve a double-size DIB only on pure GDI.
        let scale = if !self.text_engine.available() && self.dpi < 144 {
            2
        } else {
            1
        };
        let needed = self.labels.pending().iter().fold((1, 1), |(w, h), run| {
            let r = run.label.rect.scaled(self.dpi);
            (w.max(r.right - r.left), h.max(r.bottom - r.top))
        });
        let (mw, mh) = (needed.0 * scale, needed.1 * scale);
        if self
            .mask
            .as_ref()
            .is_none_or(|m| m.w < mw as usize || m.h < mh as usize)
        {
            self.mask = Self::new(mw, mh, 96).map(Box::new);
        }
        let Some(mask) = &mut self.mask else { return };
        // The scratch DC and destination DIB are distinct, owned buffers. We flush after
        // each DrawTextW before combining the coverage into the premultiplied destination.
        unsafe {
            let dst = std::slice::from_raw_parts_mut(self.bits, self.w * self.h);
            SetTextColor(mask.dc, 0xFFFFFF);
            let (runs, bytes) = self.labels.flush();
            for run in runs {
                let label = &run.label;
                let r = label.rect.scaled(self.dpi);
                if let Some(ink) = &run.ink {
                    ink.paint(dst, self.w, r.left, r.top, label.color);
                    continue;
                }
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                if w <= 0 || h <= 0 {
                    continue;
                }
                let stride = mask.w;
                let scale = if self.text_engine.mask(mask, label, self.dpi) {
                    run.ink = labels::Ink::capture(mask, w, h, bytes);
                    1
                } else {
                    let mut rect = RECT {
                        left: 0,
                        top: 0,
                        right: w * scale,
                        bottom: h * scale,
                    };
                    let size = px(label.size, self.dpi) * scale;
                    let font = *self
                        .fonts
                        .entry((size, label.weight, label.icon))
                        .or_insert_with(|| {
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
                                ANTIALIASED_QUALITY as u32,
                                0,
                                wide(family).as_ptr(),
                            )
                        });
                    if font.is_null() {
                        continue;
                    }

                    let height = (h * scale) as usize;
                    mask.buf()[..stride * height].fill(0);
                    let old = SelectObject(mask.dc, font);
                    let text = wide(&label.text);
                    DrawTextW(
                        mask.dc,
                        text.as_ptr(),
                        (text.len() - 1) as i32,
                        &mut rect,
                        label.align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    SelectObject(mask.dc, old);
                    GdiFlush();

                    scale
                };
                let src = mask.pixels();
                for j in 0..h {
                    let y = (r.top + j) as usize;
                    if y >= self.h {
                        continue;
                    }
                    for i in 0..w {
                        let x = (r.left + i) as usize;
                        if x >= self.w {
                            continue;
                        }
                        let pos = (j as usize * stride + i as usize) * scale as usize;
                        let a = if scale == 1 {
                            src[pos] & 255
                        } else {
                            ((src[pos] & 255)
                                + (src[pos + 1] & 255)
                                + (src[pos + stride] & 255)
                                + (src[pos + stride + 1] & 255)
                                + 2)
                                / 4
                        };
                        if a != 0 {
                            let color = &mut dst[y * self.w + x];
                            *color = over(*color, label.color, a);
                        }
                    }
                }
            }
        }
    }
    /// # Safety
    /// The window must belong to this thread and have WS_EX_LAYERED set.
    pub unsafe fn present(&self, window: windows_sys::Win32::Foundation::HWND) -> bool {
        unsafe { self.present_alpha(window, 255) }
    }
    /// # Safety
    /// The window must belong to this thread and have WS_EX_LAYERED set.
    pub unsafe fn present_alpha(
        &self,
        window: windows_sys::Win32::Foundation::HWND,
        opacity: u8,
    ) -> bool {
        unsafe { self.present_layer(window, opacity, None, 0) }
    }
    /// Submit geometry and opacity together so the compositor never sees
    /// a relocated window with the preceding frame's alpha or dimensions.
    /// # Safety
    /// The window must belong to this thread and have WS_EX_LAYERED set.
    pub unsafe fn present_layer(
        &self,
        window: windows_sys::Win32::Foundation::HWND,
        opacity: u8,
        at: Option<windows_sys::Win32::Foundation::POINT>,
        trim: u32,
    ) -> bool {
        let visible = (self.w, self.h.saturating_sub(trim as usize).max(1));
        // Same window and ownership requirements as present_region.
        unsafe { self.present_region(window, opacity, at, visible) }
    }

    /// Submit only the top-left portion of a reusable backing store.
    /// # Safety
    /// The window must belong to this thread and have WS_EX_LAYERED set.
    pub unsafe fn present_region(
        &self,
        window: windows_sys::Win32::Foundation::HWND,
        opacity: u8,
        at: Option<windows_sys::Win32::Foundation::POINT>,
        visible: (usize, usize),
    ) -> bool {
        use windows_sys::Win32::{
            Foundation::{POINT, SIZE},
            UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
        };
        if !(1..=self.w).contains(&visible.0) || !(1..=self.h).contains(&visible.1) {
            return false;
        }
        let origin = POINT::default();
        let size = SIZE {
            cx: visible.0 as i32,
            cy: visible.1 as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                window,
                null_mut(),
                at.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                &size,
                self.dc,
                &origin,
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }
}
fn over(dst: u32, fg: u32, alpha: u32) -> u32 {
    if alpha == 0 {
        return dst;
    }
    if alpha == 255 {
        return fg | 0xff000000;
    }
    let mut result = (alpha + ((dst >> 24) * (255 - alpha) + 127) / 255) << 24;
    for shift in [0, 8, 16] {
        let value =
            (((fg >> shift) & 255) * alpha + ((dst >> shift) & 255) * (255 - alpha) + 127) / 255;
        result |= value << shift;
    }
    result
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
    fn coverage_remains_premultiplied_for_transparent_text_and_corners() {
        let mut s = Surface::new(100, 40, 96).unwrap();
        s.buf().fill(0);
        s.fill(R(0, 0, 40, 40), 16, 0xffffee);
        s.left(R(44, 0, 56, 40), "72%", 14, 600, 0xeeeeee);
        s.finish();
        let mut gray = 0;
        for (i, p) in s.pixels().iter().copied().enumerate() {
            let a = p >> 24;
            if i % 100 > 44 && a > 0 && a < 255 {
                gray += 1;
            }
            assert!((p & 255) <= a && ((p >> 8) & 255) <= a && ((p >> 16) & 255) <= a);
        }
        assert!(gray > 12);
        assert_eq!(s.pixels()[0], 0);
    }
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
        assert_eq!(s.pixels().get(210), Some(&0xffffe066));
        assert_eq!(s.pixels()[0], 0xff132030);
        assert_eq!(s.pixels()[21], 0xff132030);
        assert!(
            s.pixels()
                .iter()
                .any(|&p| p != 0xff132030 && p != 0xffffe066)
        );
    }

    #[test]
    fn provider_marks_keep_color_and_do_not_embed_identical_sets_twice() {
        let mut s = Surface::new(32, 32, 96).unwrap();
        for light in [false, true] {
            for (id, _, _) in crate::providers::CATALOG {
                s.clear(0);
                s.brand(R(0, 0, 20, 20), id, light);
                let mut color = 0;
                for &pixel in s.pixels() {
                    let [b, g, r, a] = pixel.to_le_bytes();
                    if a > 90 && r.max(g).max(b) - r.min(g).min(b) > 12 {
                        color += 1;
                    }
                }
                assert!(color >= 3, "neutral {id}, light={light}");
            }
        }
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/marks.bgra"));
        assert!(bytes.len() <= 27 * 27776);
    }

    #[test]
    fn native_provider_blit_matches_a_cropped_reference_across_backgrounds() {
        // For the cropped glyph the generic rasterizer sees the same samples.
        // Its fixed-point rounding may differ by one level per channel.
        let mut straight = Surface::new(32, 32, 96).unwrap();
        let mut crop = Surface::new(32, 32, 96).unwrap();
        for bg in [0x01000000, 0xff19191b, 0xfffefdfc] {
            for id in ["codex", "antigravity", "claude", "grok", "deepseek"] {
                for side in [16, 20, 24, 28, 32] {
                    straight.clear(bg);
                    crop.clear(bg);
                    straight.brand(R(0, 0, side, side), id, false);
                    crop.brand(R(-1, -1, side, side), id, false);
                    for y in 1..side as usize {
                        for x in 1..side as usize {
                            let a = straight.pixels()[y * 32 + x].to_le_bytes();
                            let b = crop.pixels()[(y - 1) * 32 + x - 1].to_le_bytes();
                            assert!(
                                a.into_iter().zip(b).all(|(m, n)| m.abs_diff(n) <= 1),
                                "{id} {side} {x} {y} {a:?} {b:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn brand_masks_are_distinct_and_smooth_at_native_dpi() {
        let mut s = Surface::new(72, 40, 96).unwrap();
        let mut icons = Vec::new();
        for (name, _) in crate::quota::CLIENTS {
            s.clear(0);
            s.brand(R(2, 2, 16, 16), name, false);
            let pixels = s.pixels().to_vec();
            assert!(
                pixels.iter().filter(|&&p| p >> 24 > 0).count() > 38,
                "invisible {name}"
            );
            assert!(
                pixels
                    .iter()
                    .filter(|&&p| p >> 24 > 0 && p >> 24 < 255)
                    .count()
                    > 12,
                "aliased {name}"
            );
            assert!(!icons.contains(&pixels), "duplicate {name}");
            icons.push(pixels);
        }
    }
    #[test]
    fn transparent_cyrillic_labels_have_real_coverage_without_color_fringes() {
        let mut s = Surface::new(140, 32, 96).unwrap();
        s.clear(0);
        s.left(R(2, 0, 134, 32), "Лимиты 87%", 14, 600, 0xffffff);
        s.finish();
        let mut coverage = 0;
        for &p in s.pixels() {
            assert_eq!(p & 255, (p >> 8) & 255);
            coverage += p >> 24;
        }
        assert!(coverage > 46000, "insufficient coverage {coverage}");
    }

    #[test]
    fn inline_captions_use_real_font_advances() {
        for dpi in [96, 120, 144, 192] {
            let s = Surface::new(280, 40, dpi).unwrap();
            let text_width = |s1: &str| s.text_width(s1, 12, 600);
            assert!(text_width("WWW") > text_width("iii") * 2);
            assert!((54..=72).contains(&text_width("Gemini  5 ч")));
            assert!(text_width("Claude/GPT  Неделя") < 146);
        }
    }

    #[test]
    fn native_icons_use_premultiplied_color_and_clip_to_the_target() {
        for dpi in [96, 120, 144, 192] {
            let mut s = Surface::new(32, 32, dpi).unwrap();
            let data = [0, 0, 128, 128].repeat(16);
            s.clear(0xff0000ff);
            s.premultiplied(R(-3, -3, 24, 24), 4, &data);
            let (w, h) = s.size();
            let center = s.pixels()[(h / 3) * w + w / 3];
            assert_eq!(center >> 24, 255);
            assert!((126..=129).contains(&((center >> 16) & 255)));
            assert!((126..=129).contains(&(center & 255)));
            assert_eq!(s.pixels()[w * h - 1], 0xff0000ff);
            s.premultiplied(R(0, 0, 32, 32), 4, &data[..2]);
            assert_eq!(s.pixels()[w * h - 1], 0xff0000ff);
        }
    }

    #[test]
    fn album_cover_sampling_softens_scaled_edges() {
        let mut s = Surface::new(120, 120, 96).unwrap();
        let data: Vec<_> = (0..6400)
            .flat_map(|i| {
                if i % 80 < 40 {
                    [0, 0, 0, 255]
                } else {
                    [255, 255, 255, 255]
                }
            })
            .collect();
        s.art(R(0, 0, 120, 120), &data);
        assert!(
            s.pixels()[60 * 120 + 57..60 * 120 + 63]
                .iter()
                .any(|&v| (1..=254).contains(&(v & 255)))
        );
    }
    #[test]
    fn label_masks_survive_recoloring_but_never_reuse_the_wrong_glyphs() {
        use crate::i18n::{self, Language};
        let previous = i18n::language();
        for dpi in [96, 120, 144, 192] {
            let paint = |surface: &mut Surface, frame: usize| {
                surface.clear(if frame % 2 == 0 {
                    0x01000000
                } else {
                    0xff224466
                });
                let title = if frame < 3 {
                    "Лимиты AI"
                } else {
                    "AI limits"
                };
                let color = if frame == 0 { 0xffffff } else { 0xef7348 };
                let offset = if frame == 2 { -7 } else { 4 };
                surface.left(R(offset, -3, 92, 26), title, 13, 600, color);
                surface.finish();
                if frame % 3 == 2 {
                    surface.right(R(107, 15, 44, 26), "100%", 14, 700, color);
                } else {
                    surface.center(R(101, 14, 46, 26), "0%", 13, 600, color);
                }
                surface.finish();
                surface.finish();
            };
            let mut s = Surface::new(148, 32, dpi).unwrap();
            for frame in 0..7 {
                i18n::set_language(if frame < 4 {
                    Language::Ru
                } else {
                    Language::En
                });
                paint(&mut s, frame);
                let mut fresh = Surface::new(148, 32, dpi).unwrap();
                paint(&mut fresh, frame);
                assert!(s.pixels() == fresh.pixels(), "frame {frame}, dpi {dpi}");
                if frame == 1 {
                    assert_eq!(s.labels.hits(), 2);
                }
                if frame == 4 {
                    assert_eq!(s.labels.hits(), 0);
                }
            }
        }
        i18n::set_language(previous);
    }
    #[test]
    fn directwrite_shapes_a_small_semibold_caption() {
        let mut mask = Surface::new(145, 23, 96).unwrap();
        mask.clear(0);
        let label = Label {
            rect: R(0, 0, 145, 23),
            text: "Лимиты  81%".into(),
            size: 13,
            weight: 600,
            color: 0xffffff,
            align: DT_LEFT,
            icon: false,
        };
        assert!(typeface::Fonts::new().mask(&mut mask, &label, 96));
        let p = mask.pixels();
        assert!(p.iter().filter(|&&c| c & 255 > 192).count() > 70);
        assert!(p.iter().filter(|&&c| c & 255 > 0 && c & 255 < 255).count() > 45);
    }
}
