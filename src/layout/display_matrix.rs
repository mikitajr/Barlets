//! Taskbars use local pixels. The shell rectangles below are independent of Rail's free spans.
use super::*;
use crate::{screens::Display, storage::Settings};

const DPIS: [u32; 5] = [96, 120, 144, 168, 192];
const RESOLUTIONS: [(i32, i32); 10] = [
    (1080, 1920),
    (1280, 720),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (2048, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 2160),
    (5120, 1440),
];

// Replay the original permutation order, including its first-wins tie break.
fn reference(rail: &Rail, widths: Widths, anchors: Anchors) -> Slots {
    let mut order: Vec<_> = (0..N)
        .filter(|&i| widths[i] > 0 && rail.zones.iter().any(|s| s.1 - s.0 >= widths[i]))
        .collect();
    let mut best = (u8::MAX, i64::MAX);
    let mut chosen = [None; N];
    loop {
        let mut zones = rail.zones.clone();
        let mut slots = [None; N];
        let mut penalty = 0;
        for &i in &order {
            let goal = rail.preferred(i, anchors, widths, slots, 0);
            if let Some(hit) = project(&zones, goal, widths[i], 0) {
                slots[i] = Some(hit.x);
                reserve(&mut zones, hit.x - rail.gap, hit.x + widths[i] + rail.gap);
            } else {
                penalty += [14, 13, 12, 10, 11, 12, 9, 11, 10, 12, 10][i];
            }
        }
        let mut distance = 0;
        for &i in &order {
            if let Some(x) = slots[i] {
                distance += i64::from((x - rail.preferred(i, anchors, widths, slots, 0)).abs());
            }
        }
        if (penalty, distance) < best {
            best = (penalty, distance);
            chosen = slots;
        }
        if !legacy_advance(&mut order) {
            return chosen;
        }
    }
}

// Independent copy of the pre-eleven-widget iteration, so a change to the
// production budget cannot weaken comparisons for established layouts.
fn legacy_advance(values: &mut [usize]) -> bool {
    if values.len() > 6 {
        values[4..].reverse();
    }
    let Some(i) = values.windows(2).rposition(|pair| pair[0] < pair[1]) else {
        return false;
    };
    let j = values.iter().rposition(|&n| n > values[i]).unwrap();
    values.swap(i, j);
    values[i + 1..].reverse();
    true
}

#[test]
fn first_run_preserves_exact_slots_across_taskbars_and_scales() {
    let anchors = Settings::first_run().positions;
    for (width, height) in RESOLUTIONS {
        for dpi in (96..=288).step_by(24) {
            let scale = |v| px(v, dpi);
            let margin = scale(4);
            let tray = Span(width - scale(232), width);
            for blocked in [
                [Span(0, scale(436)), tray],
                [Span(width / 2 - scale(268), width / 2 + scale(268)), tray],
            ] {
                let rail = Rail::new(width, dpi, GAP.into(), blocked.to_vec());
                for dips in [
                    [264, 100, 86, 0, 36, 0, 0, 0, 0, 0, 0],
                    [264, 100, 86, 0, 36, 34, 0, 0, 0, 0, 0],
                    [264, 100, 86, 0, 36, 34, 0, 34, 0, 0, 0],
                    [264, 100, 86, 0, 38, 38, 0, 0, 0, 0, 0],
                    [264, 100, 86, 164, 36, 34, 36, 34, 0, 0, 0],
                ] {
                    let widths = dips.map(scale);
                    let slots = rail.arrange(widths, anchors);
                    assert_eq!(
                        slots,
                        reference(&rail, widths, anchors),
                        "{width}x{height} {dpi} dpi {blocked:?} {dips:?}"
                    );
                    for (i, &slot) in slots.iter().enumerate() {
                        if let Some(x) = slot {
                            let clear = |a, b| x + widths[i] + margin <= a || x >= b + margin;
                            assert!(x >= margin && x + widths[i] <= width - margin);
                            assert!(blocked.iter().all(|&Span(a, b)| clear(a, b)));
                            for (j, &other) in slots[..i].iter().enumerate() {
                                assert!(other.is_none_or(|y| clear(y, y + widths[j])));
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn fresh_layout_tracks_the_mixer_and_keeps_wide_device_groups_at_the_tray() {
    use Widget::*;
    let anchors = Settings::first_run().positions;
    for dpi in [96, 120, 144, 168, 192, 240, 288] {
        let scale = |v| px(v, dpi);
        let rail = Rail::new(
            scale(1920),
            dpi,
            GAP.into(),
            vec![
                Span(scale(720), scale(1180)),
                Span(scale(1680), scale(1920)),
            ],
        );
        let (left, right) = rail.edges();
        for devices in [0, 42, 84, 126, 210] {
            for mixer in [0, 36] {
                let sizes = [264, 100, devices, 0, mixer, 0, 0, 0, 0, 0, 0].map(scale);
                let slots = rail.arrange(sizes, anchors);
                let at = |w: Widget| slots[w as usize];
                assert_eq!(at(Mixer), (mixer != 0).then_some(left));
                let offset = if mixer == 0 {
                    0
                } else {
                    scale(mixer) + rail.gap
                };
                assert_eq!(at(Player), Some(left + offset));
                assert_eq!(
                    at(Battery),
                    (devices != 0).then_some(right - scale(devices))
                );
                let room = scale(108).max(scale(devices) + rail.gap);
                assert_eq!(at(Limits), Some(right - room - scale(100)));
                assert!(
                    at(Speed).is_none()
                        && at(Microphone).is_none()
                        && at(Downloads).is_none()
                        && at(Speaker).is_none()
                );
            }
        }
    }
}

#[test]
fn shared_edge_keeps_the_first_winner_for_ties_and_cycles() {
    let rail = Rail::new(1920, 96, 4, vec![Span(680, 1190), Span(1584, 1920)]);
    // Older profiles can still have the player and mixer on the same edge.
    let mut anchors = Preset::Edges.anchors();
    anchors.0[Widget::Mixer as usize] = Anchor::Left(0);
    let mut cycle = anchors;
    cycle.0[Widget::Battery as usize] = Anchor::After(Widget::Limits);
    for positions in [anchors, cycle] {
        for player in [28, 36, 264] {
            let widths = [player, 100, 86, 0, 36, 34, 0, 0, 0, 0, 0];
            assert_eq!(
                rail.arrange(widths, positions),
                reference(&rail, widths, positions)
            );
        }
    }
}

#[test]
fn taskbar_sizes_preserve_shell_clearance_and_use_available_space() {
    for (width, height) in RESOLUTIONS {
        for dpi in DPIS {
            let scale = |v| px(v, dpi);
            let center = width / 2;
            let tray = Span(width - scale(232), width);
            let task_list = Span(center - scale(268), center + scale(268));
            for blocked in [
                vec![Span(0, scale(436)), tray],
                vec![tray, task_list],
                // Secondary taskbar with a guarded task list, an overlapping
                // Start control and two corners. Children can arrive out of order.
                vec![
                    Span(width - scale(152), width),
                    task_list,
                    Span(0, scale(68)),
                    Span(center - scale(294), center - scale(200)),
                ],
            ] {
                let rail = Rail::new(width, dpi, GAP.into(), blocked.clone());
                for dips in [
                    [311, 154, 126, 164, 36, 34, 36, 34, 0, 0, 0],
                    [66, 64, 56, 28, 28, 28, 28, 28, 0, 0, 0],
                    [215, 0, 85, 150, 28, 0, 36, 28, 0, 0, 0],
                    [0, 136, 84, 0, 36, 34, 28, 34, 0, 0, 0],
                ] {
                    check_presets((width, height), dpi, &rail, &blocked, dips.map(scale));
                }
            }
        }
    }
}

fn check_presets(
    (width, height): (i32, i32),
    dpi: u32,
    rail: &Rail,
    blocked: &[Span],
    widths: Widths,
) {
    let margin = px(4, dpi);
    let clear = |x: i32, w: i32, span: Span| x + w + margin <= span.0 || x >= span.1 + margin;
    let safe =
        |x, w| x >= margin && x + w <= width - margin && blocked.iter().all(|&s| clear(x, w, s));
    let packed = widths.iter().sum::<i32>()
        + margin * (widths.iter().filter(|&&w| w > 0).count() as i32 - 1);
    let all_fit = (0..width).any(|x| safe(x, packed));
    for preset in [
        Preset::Edges,
        Preset::MusicAndAi,
        Preset::Left,
        Preset::Right,
    ] {
        let slots = rail.arrange(widths, preset.anchors());
        for (i, widget) in ALL.into_iter().enumerate() {
            let context = || {
                format!(
                    "{width}x{height} {dpi} dpi {preset:?} {widget:?} {blocked:?} {widths:?} {slots:?}"
                )
            };
            let w = widths[i];
            let fits = |x| {
                safe(x, w)
                    && slots.iter().enumerate().all(|(j, &position)| {
                        i == j || position.is_none_or(|y| clear(x, w, Span(y, y + widths[j])))
                    })
            };
            let lane = rail.lane(widget, widths, slots);
            if let Some(x) = slots[i] {
                assert!(w > 0 && fits(x), "{}", context());
                let lane = lane.expect("a placed widget must have a drag lane");
                for cursor in [-width, width / 2, width * 2] {
                    assert!(fits(lane.project(cursor, true).x), "{}", context());
                }
            } else {
                assert!(lane.is_none(), "{}", context());
                // A hidden widget must not fit anywhere between the remaining controls.
                assert!(
                    w == 0 || (!all_fit && !(0..width).any(fits)),
                    "{}",
                    context()
                );
            }
        }
    }
}

#[test]
fn one_pixel_short_cannot_borrow_space_from_the_other_side_of_start() {
    for dpi in DPIS {
        let margin = px(4, dpi);
        let small = px(28, dpi);
        let live = px(150, dpi);
        let widths = [px(311, dpi), 0, 0, live, 0, small, 0, 0, 0, 0, 0];
        let right = 1280 - px(180, dpi);
        let start = px(320, dpi);
        for shortage in [0, 1] {
            let rail = Rail::new(
                1280,
                dpi,
                GAP.into(),
                vec![
                    Span(0, start - 2 * margin - live + shortage),
                    Span(start, right - small - 2 * margin),
                    Span(right, 1280),
                ],
            );
            let slots = rail.arrange(widths, Anchors::default());
            assert_eq!(
                slots,
                [
                    None,
                    None,
                    None,
                    (shortage == 0).then_some(start - margin - live),
                    None,
                    Some(right - margin - small),
                    None,
                    None,
                    None,
                    None,
                    None
                ],
                "{dpi} dpi, shortage {shortage}"
            );
        }
    }
}

#[test]
fn rearranging_monitors_retains_each_drag_offset_and_rescales_the_snapped_pair() {
    let screens = [
        (1280, 720, 0),
        (2048, 1080, -2048),
        (2560, 1440, 1280),
        (3840, 2160, -5888),
    ];
    let rail = |d: Display| {
        let side = px(160, d.dpi);
        Rail::new(
            d.width,
            d.dpi,
            GAP.into(),
            vec![Span(0, side), Span(d.width - side, d.width)],
        )
    };
    for count in 1..=screens.len() {
        let mut displays: Vec<_> = screens[..count]
            .iter()
            .enumerate()
            .map(|(i, &(width, height, x))| Display {
                id: i as u64 + 1,
                x,
                width,
                height,
                dpi: DPIS[i],
                taskbar: true,
                y: 0,
            })
            .collect();
        let mut cfg = Settings::default();
        for (i, &d) in displays.iter().enumerate() {
            let bar = rail(d);
            let widths = [66, 64, 56, 0, 0, 0, 0, 0, 0, 0, 0].map(|w| px(w, d.dpi));
            let mut anchors = Anchors::default();
            let slots = bar.arrange(widths, anchors);
            let player = bar.lane(Widget::Player, widths, slots).unwrap();
            let cursor = d.x + px(164 + 23 * d.id as i32, d.dpi);
            anchors = player.finish(anchors, player.project(cursor - d.x, false));
            let slots = bar.arrange(widths, anchors);
            let limits = bar.lane(Widget::Limits, widths, slots).unwrap();
            let near = slots[0].unwrap() + widths[0] + px(8, d.dpi);
            let moved = limits.finish(anchors, limits.project(near, true));
            assert_eq!(moved.0[1], Anchor::After(Widget::Player));
            cfg.place_on(i, &displays, moved);
        }

        displays.rotate_left(1);
        let primary = displays[0].x;
        for d in &mut displays {
            d.x -= primary;
            d.dpi += 24;
        }
        for (i, &d) in displays.iter().enumerate() {
            let widths = [271, 125, 92, 0, 0, 0, 0, 0, 0, 0, 0].map(|w| px(w, d.dpi));
            let slots = rail(d).arrange(widths, cfg.positions_on(i, &displays));
            let player = d.x + px(164 + 23 * d.id as i32, d.dpi);
            assert_eq!(slots[0].map(|x| d.x + x), Some(player));
            assert_eq!(
                slots[1].map(|x| d.x + x),
                Some(player + widths[0] + px(4, d.dpi))
            );
            assert_eq!(slots[2], Some(d.width - px(164 + 92, d.dpi)));
        }
    }
}

#[test]
fn eleven_widgets_and_smart_hidden_subsets_pack_safely_at_real_dpi() {
    for (width, height) in RESOLUTIONS {
        for dpi in DPIS {
            let scale = |v| px(v, dpi);
            let center = width / 2;
            let blocked = [
                Span(center - scale(268), center + scale(268)),
                Span(width - scale(232), width),
            ];
            let rail = Rail::new(width, dpi, GAP.into(), blocked.to_vec());
            // Old controls remain visible while smart tools disappear separately
            // and together. Include both compact and full everyday widths.
            for tools in 0..8 {
                for base in [
                    [311, 154, 126, 164, 36, 34, 36, 34, 34, 66, 72],
                    [66, 64, 56, 28, 28, 28, 28, 28, 28, 52, 48],
                ] {
                    let widths = std::array::from_fn(|i| {
                        if i < 8 || tools & (1 << (i - 8)) != 0 {
                            scale(base[i])
                        } else {
                            0
                        }
                    });
                    check_presets((width, height), dpi, &rail, &blocked, widths);
                }
            }
        }
    }
}

#[test]
#[ignore = "manual release profiling; prints comparable elapsed times"]
fn profile_legacy_permutations_and_eleven_widget_packing() {
    use std::time::Instant;
    let rail = Rail::new(
        1366,
        144,
        GAP.into(),
        vec![Span(320, 800), Span(1120, 1366)],
    );
    let legacy = [311, 154, 126, 164, 36, 34, 36, 34, 0, 0, 0];
    let full = [311, 154, 126, 164, 36, 34, 36, 34, 34, 66, 72];
    let anchors = Anchors::default();
    for (name, widths, original) in [
        ("legacy reference", legacy, true),
        ("legacy current", legacy, false),
        ("eleven current", full, false),
    ] {
        let start = Instant::now();
        for _ in 0..100 {
            std::hint::black_box(if original {
                reference(&rail, widths, anchors)
            } else {
                rail.arrange(widths, anchors)
            });
        }
        eprintln!("{name}: {:?} / 100 crowded arrangements", start.elapsed());
    }
    assert_eq!(
        rail.arrange(legacy, anchors),
        reference(&rail, legacy, anchors)
    );
}
