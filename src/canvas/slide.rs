//! Two short-lived crops of the right-hand pane. Copy only whole physical
//! pixels so text stays as sharp in motion as it is in the stationary view.
#[cfg(test)]
use super::px;
use super::{R, Surface};
const DURATION: u32 = 232;
pub struct PageSlide {
    size: (usize, usize),
    start: usize,
    width: usize,
    count: usize,
    forward: bool,
    old: Vec<u32>,
    new: Vec<u32>,
}
impl PageSlide {
    pub fn start(page: &Surface, area: R, forward: bool) -> Option<Self> {
        let (w, h) = page.size();
        if area.0 < 0
            || area.1 < 0
            || area.2 <= 0
            || area.3 <= 0
            || area.0.checked_add(area.2).is_none()
            || area.1.checked_add(area.3).is_none()
        {
            return None;
        }
        let r = area.scaled(page.dpi);
        if r.left < 0
            || r.top < 0
            || r.right as usize > w
            || r.bottom as usize > h
            || r.left >= r.right
            || r.top >= r.bottom
        {
            return None;
        }
        let width = (r.right - r.left) as usize;
        let count = (r.bottom - r.top) as usize;
        let len = width.checked_mul(count)?;
        if len > 2_500_000 {
            return None;
        }
        let mut old = Vec::new();
        let mut new = Vec::new();
        old.try_reserve_exact(len).ok()?;
        new.try_reserve_exact(len).ok()?;
        let start = r.top as usize * w + r.left as usize;
        Self::crop(&mut old, page, start, width, count);
        Some(Self {
            size: page.size(),
            start,
            width,
            count,
            forward,
            old,
            new,
        })
    }
    fn crop(out: &mut Vec<u32>, page: &Surface, start: usize, width: usize, count: usize) {
        out.clear();
        for row in page.pixels()[start..].chunks(page.size().0).take(count) {
            out.extend_from_slice(&row[..width]);
        }
    }
    pub fn target(&mut self, page: &Surface) -> bool {
        if page.size() != self.size {
            return false;
        }
        Self::crop(&mut self.new, page, self.start, self.width, self.count);
        true
    }
    pub fn frame(&self, page: &mut Surface, ms: u32) -> bool {
        if self.size != page.size() || self.new.len() != self.old.len() {
            return false;
        }
        let t = ms.min(DURATION) as f32 / DURATION as f32;
        let fraction = 1. - (1. - t).powi(3) * (1. + 2.45 * t);
        let shift = (self.width as f32 * fraction).round() as usize;
        let (left, right, offset) = if self.forward {
            (&self.old, &self.new, shift)
        } else {
            (&self.new, &self.old, self.width - shift)
        };
        let split = self.width - offset;
        for ((dst, a), b) in page.buf()[self.start..]
            .chunks_mut(self.size.0)
            .zip(left.chunks_exact(self.width))
            .zip(right.chunks_exact(self.width))
        {
            dst[..split].copy_from_slice(&a[offset..]);
            dst[split..self.width].copy_from_slice(&b[..offset]);
        }
        ms < DURATION
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slide_preserves_sidebar_and_bezel_and_reverses() {
        for dpi in [96, 120, 144, 192] {
            for forward in [true, false] {
                let mut page = Surface::new(220, 116, dpi).unwrap();
                let area = R(65, 10, 140, 96);
                let mut old = 0xff15151a;
                let mut new = 0xff363641;
                if !forward {
                    std::mem::swap(&mut old, &mut new);
                }
                page.clear(old);
                let mut slide = PageSlide::start(&page, area, forward).unwrap();
                page.clear(new);
                assert!(slide.target(&page));
                let check = |s: &Surface, a, b| {
                    let at =
                        |x, y| s.pixels()[px(y, dpi) as usize * s.size().0 + px(x, dpi) as usize];
                    assert_eq!(at(55, 40), new);
                    assert_eq!(at(212, 40), new);
                    assert_eq!(at(74, 5), new);
                    assert_eq!(at(74, 50), a);
                    assert_eq!(at(196, 50), b);
                };
                assert!(slide.frame(&mut page, 0));
                check(&page, old, old);
                assert!(slide.frame(&mut page, 80));
                check(&page, 0xff15151a, 0xff363641);
                assert!(!slide.frame(&mut page, 260));
                check(&page, new, new);
                assert!(!slide.frame(&mut Surface::new(200, 100, dpi).unwrap(), 5));
            }
        }
        let s = Surface::new(80, 60, 96).unwrap();
        assert!(PageSlide::start(&s, R(-2, 1, 82, 30), true).is_none());
        assert!(PageSlide::start(&s, R(0, 0, 0, 8), false).is_none());
        assert!(PageSlide::start(&s, R(5, 0, 82, 30), false).is_none());
    }
}
