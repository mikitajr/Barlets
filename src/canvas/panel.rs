//! The panel border and sidebar do not change on hover. Rasterize them
//! once with the regular paths and keep identical scanlines as solid runs.
//! Only static icon pixels and panel chrome are kept here. Text and actions
//! are evaluated separately for the current model.
use super::{Color, R, Surface, blend};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    dpi: u32,
    w: i32,
    h: i32,
    edge: Color,
    bg: Color,
    rail: Option<(i32, Color)>,
}

impl Key {
    fn draw(self, s: &mut Surface) {
        let Self {
            w,
            h,
            edge,
            bg,
            rail,
            ..
        } = self;
        s.fill(R(0, 0, w, h), 16, edge);
        s.fill(R(1, 1, w - 2, h - 2), 15, bg);
        if let Some((side, ink)) = rail {
            s.fill(R(1, 1, side - 1, h - 2), 15, ink);
            s.fill(R(side - 18, 1, 18, h - 2), 0, ink);
            s.fill(R(side, 1, 1, h - 2), 0, blend(bg, edge, 0.63));
        }
    }
}

struct Band {
    rows: u32,
    end: u32,
}

pub(super) struct Backdrop {
    key: Key,
    bands: Box<[Band]>,
    runs: Box<[(u32, Color)]>,
}

impl Backdrop {
    fn capture(key: Key, pixels: &[u32], stride: usize) -> Option<Box<Self>> {
        let mut bands: Vec<Band> = Vec::new();
        let mut runs = Vec::new();
        let mut previous = &[][..];
        for row in pixels.chunks_exact(stride) {
            if row == previous {
                bands.last_mut()?.rows += 1;
                continue;
            }
            previous = row;
            let mut line = row;
            while let Some(&color) = line.first() {
                // Very large, unusual surfaces can take the original drawing
                // path. Bound the total retained run data to 16 KiB per window.
                if bands.len() + runs.len() >= 2047 {
                    return None;
                }
                let n = line.iter().position(|&v| v != color).unwrap_or(line.len());
                runs.push((n as u32, color));
                line = &line[n..];
            }
            bands.push(Band {
                rows: 1,
                end: runs.len() as u32,
            });
        }
        Some(Box::new(Self {
            key,
            bands: bands.into_boxed_slice(),
            runs: runs.into_boxed_slice(),
        }))
    }

    fn restore(&self, pixels: &mut [u32], stride: usize) {
        let mut rows = pixels.chunks_exact_mut(stride);
        let mut first = 0;
        for band in &self.bands {
            let row = rows.next().expect("same surface dimensions");
            let mut x = 0;
            for &(n, ink) in &self.runs[first..band.end as usize] {
                let end = x + n as usize;
                row[x..end].fill(ink);
                x = end;
            }
            first = band.end as usize;
            for repeat in rows.by_ref().take(band.rows as usize - 1) {
                repeat.copy_from_slice(row);
            }
        }
        debug_assert!(rows.next().is_none());
    }
}

impl Surface {
    pub(crate) fn begin_panel(
        &mut self,
        w: i32,
        h: i32,
        edge: Color,
        bg: Color,
        rail: Option<(i32, Color)>,
    ) {
        let key = Key {
            dpi: self.dpi,
            w,
            h,
            edge,
            bg,
            rail,
        };
        self.reset_layers();
        self.stamps.panel();
        let stride = self.w;
        if let Some(cache) = self.backdrop.take().filter(|c| c.key == key) {
            cache.restore(self.buf(), stride);
            self.backdrop = Some(cache);
        } else {
            self.buf().fill(0);
            key.draw(self);
            self.backdrop = Backdrop::capture(key, self.pixels(), stride);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_matches_fresh_edges_after_hover_language_and_theme_changes() {
        for (w, h, dpi) in [
            (404, 385, 96),
            (624, 390, 120),
            (706, 536, 144),
            (359, 200, 192),
            (287, 170, 288),
        ] {
            let mut s = Surface::new(w, h, dpi).unwrap();
            let mut direct = Surface::new(w, h, dpi).unwrap();
            for (edge, bg, rail) in [
                (0x555555, 0x141519, None),
                (0x555555, 0x141519, Some((62, 0x181818))),
                (0x888888, 0xffffff, Some((194, 0xeaeaea))),
                (0x888888, 0xffffff, None),
            ] {
                let key = Key {
                    dpi,
                    w,
                    h,
                    edge,
                    bg,
                    rail,
                };
                direct.clear(0);
                key.draw(&mut direct);
                for i in 0..2 {
                    s.begin_panel(w, h, edge, bg, rail);
                    assert!(s.backdrop.is_some());
                    assert!(
                        s.pixels() == direct.pixels(),
                        "panel mismatch {dpi} {rail:?} {i}"
                    );
                    s.fill(R(10, 15, w - 22, h - 48), 9, 0xc0ffee);
                    s.left(R(8, 4, 162, 28), "Temporary text", 14, 550, 0xe0e0e0);
                    s.finish();
                }
            }
        }
    }
}
