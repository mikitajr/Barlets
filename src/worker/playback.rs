//! Preserve visible session ordering without using a slot index as a command target.
use super::{MediaBinding, Timeline, Track, music};
use barlets::model::Kind;
pub(super) type Song = (Track, Option<Timeline>);
pub(super) type Previous = Option<(MediaBinding, Vec<Track>)>;

pub(super) fn select<'a>(
    previous: &Previous,
    key: MediaBinding,
    native: &'a [Track],
) -> Vec<&'a Track> {
    if !key.filter.multiple {
        return native.first().into_iter().collect();
    }
    let old = previous
        .as_ref()
        .filter(|(binding, _)| *binding == key)
        .map_or(&[][..], |(_, tracks)| tracks.as_slice());
    let mut visible: Vec<&Track> = native.iter().collect();
    // Stable sort preserves ranked newcomers. Reranking on Play/Pause must
    // not make another session take the spot beneath a held mouse button.
    visible.sort_by_key(|t| {
        old.iter()
            .position(|v| v.session_id == t.session_id)
            .unwrap_or(old.len() + usize::from(t.source == Some(Kind::Browser)))
    });
    visible.truncate(music::MAX_SESSIONS);
    visible
}

/// Compare metadata without rebuilding covers or cloning strings on position updates.
pub(super) fn announce(previous: &mut Previous, binding: MediaBinding, visible: &[&Track]) -> bool {
    if previous
        .as_ref()
        .is_some_and(|(key, last)| *key == binding && last.iter().eq(visible.iter().copied()))
    {
        return false;
    }
    *previous = Some((binding, visible.iter().copied().cloned().collect()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use barlets::model::Filter;
    fn item(kind: Kind, id: u64, title: &str) -> Track {
        Track {
            source: Some(kind),
            session_id: id,
            revision: id + 50,
            title: title.into(),
            artist: "Sample".into(),
            playing: true,
            toggle: true,
            ..Default::default()
        }
    }
    fn key() -> MediaBinding {
        let mut key = MediaBinding::new(Filter::All);
        key.filter.multiple = true;
        key
    }
    #[test]
    fn reordering_or_pausing_does_not_move_the_other_controls() {
        let k = key();
        let mut native = vec![
            item(Kind::Spotify, 1, "Late"),
            item(Kind::Browser, 2, "Second"),
        ];
        let mut history = None;
        let initial = select(&history, k, &native);
        assert!(announce(&mut history, k, &initial));
        native[0].playing = false;
        native[0].revision += 10;
        native.swap(0, 1);
        let selected = select(&history, k, &native);
        assert_eq!(
            selected.iter().map(|t| t.session_id).collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(!selected.iter().any(|t| t.revision == 51));
        assert!(announce(&mut history, k, &selected));
        assert_eq!(select(&history, k, &native[0..1])[0].session_id, 2);
    }
    #[test]
    fn caps_grouped_sessions_and_selects_first_in_single_mode() {
        let k = key();
        let native = (1..=12)
            .map(|id| item(Kind::Spotify, id, "Title"))
            .collect::<Vec<_>>();
        assert_eq!(select(&None, k, &native).len(), music::MAX_SESSIONS);
        let single = MediaBinding::new(Filter::All);
        let picked = select(&None, single, &native);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].session_id, 1);
    }
}
