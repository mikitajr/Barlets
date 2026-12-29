//! Free horizontal spans in taskbar-client pixels. All values use one monitor's DPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span(pub i32, pub i32);
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Slots {
    pub player: Option<i32>,
    pub metrics: Option<i32>,
}
pub fn allocate(width: i32, gap: i32, player: i32, metrics: i32, mut blocked: Vec<Span>) -> Slots {
    // Gaps include rounded margins on each side so adjacent hit targets never share a pixel.
    blocked.sort_unstable_by_key(|r| r.0);
    let mut free = Vec::new();
    let mut left = gap;
    for Span(start, end) in blocked.into_iter().chain([Span(width, width)]) {
        let right = start.min(width) - gap;
        if right > left {
            free.push(Span(left, right));
        }
        left = left.max(end + gap);
    }
    let mut slots = Slots::default();
    if metrics > 0
        && let Some(last) = free.iter_mut().rev().find(|r| r.1 - r.0 >= metrics)
    {
        slots.metrics = Some(last.1 - metrics);
        last.1 -= metrics + gap;
    }
    if player > 0
        && let Some(first) = free.iter().find(|r| r.1 - r.0 >= player)
    {
        slots.player = Some(first.0);
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserve_both_ends_and_preserve_an_existing_monitor() {
        let occupied = vec![
            Span(1584, 1920),
            Span(740, 1170),
            Span(4, 328),
            Span(1535, 1582),
        ];
        assert_eq!(
            allocate(1920, 6, 304, 168, occupied),
            Slots {
                player: Some(334),
                metrics: Some(1361)
            }
        );
    }
    #[test]
    fn without_neighbors_align_to_the_left_and_before_tray() {
        assert_eq!(
            allocate(1920, 4, 300, 150, vec![Span(730, 1160), Span(1584, 1920)]),
            Slots {
                player: Some(4),
                metrics: Some(1430)
            }
        );
    }
    #[test]
    fn full_taskbar_never_covers_a_button() {
        assert_eq!(
            allocate(
                800,
                4,
                300,
                160,
                vec![Span(0, 200), Span(340, 750), Span(700, 800)]
            ),
            Slots::default()
        );
        assert_eq!(
            allocate(1200, 6, 302, 145, vec![Span(0, 860), Span(1080, 1200)]),
            Slots {
                player: None,
                metrics: Some(929)
            }
        );
    }
    #[test]
    fn if_only_one_slot_fits_keep_the_metrics() {
        assert_eq!(
            allocate(800, 6, 255, 140, vec![Span(0, 400), Span(750, 800)]),
            Slots {
                player: None,
                metrics: Some(604)
            }
        );
        assert_eq!(
            allocate(800, 6, 255, 0, vec![Span(0, 400), Span(750, 800)]),
            Slots {
                player: Some(406),
                metrics: None
            }
        );
    }
}
