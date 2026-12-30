//! Pure per-monitor placement. The work area and anchor are physical desktop
//! coordinates, including negative origins. The returned DPI sizes both the
//! render surface and the coordinate transform used for hit testing.
use super::*;

pub(crate) fn constrain(ui: &mut Ui, area: RECT, dpi: u32) {
    ui.max_height = dip(area.bottom - area.top, dpi) - 24;
    ui.max_width = dip(area.right - area.left, dpi) - 24;
    ui.scroll = ui.scroll.clamp(0, ui.max_scroll());
}

pub(crate) fn place(
    area: RECT,
    dpi: u32,
    target: RECT,
    size: (i32, i32),
    pinned: bool,
) -> (POINT, u32) {
    // A scrollable settings page uses the monitor's scale. An unusually
    // tall fixed card may exceed the work area on a small, zoomed screen.
    // Re-rasterize only that card at the largest fitting DPI. Do not stretch
    // its pixels or change the Windows DPI or the taskbar item.
    let fit = |span: i32, logical: i32| {
        ((i64::from(span) * 96) / i64::from(logical + 16)).clamp(48, dpi as i64) as u32
    };
    let dpi = fit(area.right - area.left, size.0).min(fit(area.bottom - area.top, size.1));
    let gap = px(8, dpi);
    let (w, h) = (px(size.0, dpi), px(size.1, dpi));
    let left = area.left + gap;
    let top = area.top + gap;
    let right = area.right - gap;
    let bottom = area.bottom - gap;
    let x = if pinned {
        target.left.clamp(left, (right - w).max(left))
    } else {
        anchor((target.left + target.right) / 2, w, left, right)
    };
    let above = target.top - gap - h;
    let y = if pinned {
        target.top
    } else if above >= top {
        above
    } else {
        target.bottom + gap
    };
    (
        POINT {
            x,
            y: y.clamp(top, (bottom - h).max(top)),
        },
        dpi,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cards_fit_scaled_desktops_and_stay_on_their_origin_monitor() {
        let mut ui = Ui::demo(1_798_538_400);
        let mut errors = Vec::new();
        let mut count = 0;
        for (width, height, scales) in [
            (1280, 720, &[96, 120, 144][..]),
            (1366, 768, &[96, 120, 144, 168][..]),
            (1920, 1080, &[96, 120, 144, 192][..]),
            (2048, 1080, &[96, 120, 144][..]),
            (2560, 1440, &[96, 120, 144, 168, 192][..]),
            (2560, 1600, &[144, 168, 192][..]),
            (3440, 1440, &[96, 120, 144, 192][..]),
            (3840, 2160, &[96, 120, 144, 168, 192, 216, 240][..]),
            (1080, 1920, &[120, 168, 192, 240][..]),
            (5120, 2880, &[192, 240, 288][..]),
        ] {
            for &scale in scales {
                let bar = px(48, scale);
                for (left, top, upper) in
                    [(0, 0, false), (-width, -420, false), (1920, -height, true)]
                {
                    let area = RECT {
                        left,
                        top: top + if upper { bar } else { 0 },
                        right: left + width,
                        bottom: top + height - if upper { 0 } else { bar },
                    };
                    constrain(&mut ui, area, scale);
                    for page in [
                        Page::Settings,
                        Page::Mixer,
                        Page::Limits,
                        Page::Battery,
                        Page::Downloads,
                        Page::Media,
                        Page::Speed,
                        Page::Spotify,
                        Page::Notice,
                    ] {
                        let size = ui.size(Some(page));
                        for x in [area.left, area.left + width / 2, area.right - px(32, scale)] {
                            let y = if upper { top } else { area.bottom };
                            let target = RECT {
                                left: x,
                                top: y,
                                right: x + px(32, scale),
                                bottom: y + bar,
                            };
                            let (pos, dpi) = place(area, scale, target, size, false);
                            let card = RECT {
                                left: pos.x,
                                top: pos.y,
                                right: pos.x + px(size.0, dpi),
                                bottom: pos.y + px(size.1, dpi),
                            };
                            count += 1;
                            if card.left < area.left
                                || card.top < area.top
                                || card.right > area.right
                                || card.bottom > area.bottom
                            {
                                errors.push(format!(
                                    "{width}x{height} at {scale} dpi, {page:?} {size:?}"
                                ));
                                continue;
                            }
                            if page == Page::Settings {
                                assert_eq!(scale, dpi);
                            }
                            let (again, fixed_dpi) = place(area, scale, card, size, true);
                            assert_eq!((again.x, again.y, fixed_dpi), (pos.x, pos.y, dpi));
                        }
                    }
                }
            }
        }
        errors.sort();
        errors.dedup();
        eprintln!("{count} placements, {} distinct overflows", errors.len());
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }
}
