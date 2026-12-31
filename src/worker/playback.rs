//! Merge the two transports without using a slot index as a command target.
use super::{MediaBinding, Timeline, Track, music, select_site};
use barlets::model::Kind;
pub(super) type Song = (Track, Option<Timeline>);
pub(super) type Previous = Option<(MediaBinding, Vec<Track>)>;

/// Keep the richer, verified site when the same song arrives through the generic
/// browser transport too. Never merge two desktop apps or infer a website.
fn same_recording(app: &Track, site: &Track) -> bool {
    app.source == Some(Kind::Browser)
        && !music::web::is_web(app.revision)
        && !app.title.trim().is_empty()
        && !app.artist.trim().is_empty()
        && app.title.trim().eq_ignore_ascii_case(site.title.trim())
        && app.artist.trim().eq_ignore_ascii_case(site.artist.trim())
}

pub(super) fn select<'a>(
    previous: &Previous,
    key: MediaBinding,
    native: &'a [Track],
    web: &'a [Song],
) -> Vec<&'a Track> {
    let old = previous
        .as_ref()
        .filter(|(binding, _)| *binding == key)
        .map_or(&[][..], |(_, tracks)| tracks.as_slice());
    if !key.filter.multiple {
        let was_site = old.first().is_some_and(|t| music::web::is_web(t.revision));
        let site = web.first().map(|(t, _)| t).filter(|t| {
            native
                .first()
                .is_none_or(|app| select_site(app, t, was_site))
        });
        return site.or_else(|| native.first()).into_iter().collect();
    }
    let mut visible = Vec::with_capacity(native.len() + web.len());
    // Suppress a single native copy per site. Two different browser apps may
    // be playing the same recording and must remain independently operable.
    let mut matched = [false; music::MAX_SESSIONS];
    for app in native {
        if let Some((i, _)) = web
            .iter()
            .take(matched.len())
            .enumerate()
            .find(|(i, (t, _))| !matched[*i] && same_recording(app, t))
        {
            matched[i] = true;
        } else {
            visible.push(app);
        }
    }
    visible.extend(web.iter().map(|(t, _)| t));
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
    const WEB: u64 = 1 << 63;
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
        key.filter.browser = true;
        key
    }
    #[test]
    fn native_and_site_copies_merge_once_and_separate_on_the_next_track() {
        let mut native = vec![
            item(Kind::Spotify, 1, "Rush"),
            item(Kind::Browser, 2, "Rush"),
        ];
        let site = vec![(item(Kind::Browser, WEB + 3, "rush"), None)];
        let k = key();
        let mut last = None;
        let selected = select(&last, k, &native, &site);
        assert_eq!(
            selected.iter().map(|t| t.session_id).collect::<Vec<_>>(),
            [1, WEB + 3]
        );
        assert!(announce(&mut last, k, &selected));
        assert!(!selected.iter().any(|t| t.revision == native[1].revision));
        native[1].title = "Elsewhere".into();
        let selected = select(&last, k, &native, &site);
        assert_eq!(
            selected.iter().map(|t| t.session_id).collect::<Vec<_>>(),
            [1, WEB + 3, 2]
        );
        assert!(announce(&mut last, k, &selected));
        assert!(!announce(&mut last, k, &selected));
        let current = select(&last, k, &native, &[]);
        assert_eq!(
            current.iter().map(|t| t.session_id).collect::<Vec<_>>(),
            [1, 2]
        );
    }
    #[test]
    fn reordering_or_pausing_does_not_move_the_other_controls() {
        let k = key();
        let mut native = vec![
            item(Kind::Spotify, 1, "Late"),
            item(Kind::Browser, 2, "Second"),
        ];
        let mut history = None;
        let initial = select(&history, k, &native, &[]);
        assert!(announce(&mut history, k, &initial));
        native[0].playing = false;
        native[0].revision += 10;
        native.swap(0, 1);
        let selected = select(&history, k, &native, &[]);
        assert_eq!(
            selected.iter().map(|t| t.session_id).collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(!selected.iter().any(|t| t.revision == 51));
        assert!(announce(&mut history, k, &selected));
        assert_eq!(select(&history, k, &native[0..1], &[])[0].session_id, 2);
    }
    #[test]
    fn never_guess_duplicates_for_missing_artists_or_two_apps() {
        let k = key();
        let mut native = vec![item(Kind::Browser, 1, "Mix"), item(Kind::Spotify, 2, "Mix")];
        let mut web = vec![(item(Kind::Browser, WEB + 8, "Mix"), None)];
        native[0].artist.clear();
        web[0].0.artist.clear();
        assert_eq!(select(&None, k, &native, &web).len(), 3);
        let native = (1..=12)
            .map(|id| item(Kind::Spotify, id, "Title"))
            .collect::<Vec<_>>();
        assert_eq!(select(&None, k, &native, &web).len(), music::MAX_SESSIONS);
    }
}
