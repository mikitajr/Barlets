//! Single publisher-provided downloads. Players, feeds, related tracks and
//! links inside scripts are never sources of audio.
use super::{
    Page, net,
    page::{attr, next_tag, raw_text, unescape},
};
use serde_json::Value;

enum Route<'a> {
    StockMusic(&'a str),
    Transistor,
    Buzzsprout,
}

fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn route(url: &str) -> Option<Route<'_>> {
    if url.len() > 8192 {
        return None;
    }
    let url = url.split(['?', '#']).next()?.strip_prefix("https://")?;
    let (host, path) = url.split_once('/')?;
    let path = path.strip_suffix('/').unwrap_or(path);
    if matches!(host, "www.free-stock-music.com" | "free-stock-music.com") {
        let name = path.strip_suffix(".html")?;
        return slug(name).then_some(Route::StockMusic(name));
    }
    if matches!(host, "www.buzzsprout.com" | "buzzsprout.com") {
        let (show, episode) = path.split_once("/episodes/")?;
        return (number(show) && slug(episode) && number(episode.split('-').next()?))
            .then_some(Route::Buzzsprout);
    }
    let show = host.strip_suffix(".transistor.fm")?;
    let (section, episode) = path.split_once('/')?;
    (slug(show)
        && ((section == "episodes" && slug(episode))
            || (section.strip_prefix('s').is_some_and(number) && number(episode))))
    .then_some(Route::Transistor)
}

pub(super) fn recognizes(url: &str) -> bool {
    route(url).is_some()
}

impl Route<'_> {
    fn button(&self, attrs: &str) -> bool {
        let class = |name| {
            attr(attrs, "class").is_some_and(|s| s.split_ascii_whitespace().any(|c| c == name))
        };
        match self {
            // The waveform control isn't a download. This separate button
            // must explicitly offer the MP3 named by the track page.
            Self::StockMusic(track) => {
                class("downloadSingle")
                    && class("mp3-file")
                    && attr(attrs, "download").and_then(|s| s.strip_suffix(".mp3")) == Some(*track)
            }
            Self::Transistor => {
                class("site-episode-download")
                    && attr(attrs, "title")
                        .is_some_and(|s| s.eq_ignore_ascii_case("Download Episode"))
            }
            Self::Buzzsprout => true,
        }
    }

    fn matches(&self, base: &str, url: &str) -> bool {
        let base = base
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/');
        if let Self::StockMusic(track) = self {
            let Some((origin, _)) = base.rsplit_once('/') else {
                return false;
            };
            let Some(path) = url
                .strip_prefix(origin)
                .and_then(|s| s.strip_prefix("/music/"))
            else {
                return false;
            };
            return path.split_once("/mp3/").is_some_and(|(artist, file)| {
                slug(artist) && file.strip_suffix(".mp3") == Some(*track)
            });
        }
        let Some((path, query)) = url.split_once('?') else {
            return false;
        };
        let mut flags = query.split('&').filter_map(|s| s.strip_prefix("download="));
        if flags.next() != Some("true") || flags.next().is_some() {
            return false;
        }
        let Some(stem) = path.strip_suffix(".mp3") else {
            return false;
        };
        if matches!(self, Self::Buzzsprout) {
            return stem == base;
        }
        // Validate the optional Podtrac prefix without rewriting the URL.
        stem.strip_prefix("https://media.transistor.fm/")
            .or_else(|| {
                stem.strip_prefix("https://dts.podtrac.com/redirect.mp3/media.transistor.fm/")
            })
            .and_then(|s| s.split_once('/'))
            .is_some_and(|(show, episode)| slug(show) && slug(episode))
    }
}

fn restricted(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(restricted),
        Value::Object(obj) => obj.iter().any(|(key, value)| match key.as_str() {
            "requiresSubscription" => {
                value == true
                    || value
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("true"))
            }
            "isAccessibleForFree" => {
                value == false
                    || value
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("false"))
            }
            _ => restricted(value),
        }),
        _ => false,
    }
}

pub(super) fn extract(base: &str, mut html: &str) -> Option<Page> {
    let route = route(base)?;
    if html.len() > 2 * 1024 * 1024 {
        return None;
    }
    let (mut title, mut og_title, mut cover) = (None, None, None);
    let mut found = None;
    let mut candidates = 0;
    while let Some((tag, attrs)) = next_tag(&mut html) {
        match tag.as_str() {
            "title" => {
                title.get_or_insert(raw_text(&mut html, &tag)?);
            }
            "script" | "style" | "textarea" | "template" | "noscript" | "iframe" => {
                let body = raw_text(&mut html, &tag)?;
                if tag == "script"
                    && attr(attrs, "type")
                        .and_then(|s| s.split(';').next())
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/ld+json"))
                    && restricted(&serde_json::from_str(body).ok()?)
                {
                    return None;
                }
            }
            "base" if attr(attrs, "href").is_some() => return None,
            "meta" => match attr(attrs, "property") {
                Some("og:title") if og_title.is_none() => og_title = attr(attrs, "content"),
                Some("og:image") if cover.is_none() => cover = attr(attrs, "content"),
                _ => {}
            },
            "a" if route.button(attrs) => {
                let Some(href) = attr(attrs, "href") else {
                    continue;
                };
                if href.len() > 8192
                    || !href.contains(".mp3")
                    || attr(attrs, "hidden").is_some()
                    || attr(attrs, "disabled").is_some()
                    || attr(attrs, "aria-disabled").is_some_and(|s| s.eq_ignore_ascii_case("true"))
                {
                    continue;
                }
                candidates += 1;
                if candidates > 64 {
                    return None;
                }
                let Ok(url) = net::resolve(base, &unescape(href)) else {
                    continue;
                };
                if route.matches(base, &url) {
                    if found.as_ref().is_some_and(|other| other != &url) {
                        return None;
                    }
                    found = Some(url);
                }
            }
            _ => {}
        }
    }
    let item = found?;
    let raw = og_title.or(title).unwrap_or_default();
    let end = raw.char_indices().nth(4096).map_or(raw.len(), |(i, _)| i);
    let title = unescape(&raw[..end])
        .split_whitespace()
        .take(240)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(240)
        .collect();
    let poster = cover
        .filter(|s| s.len() <= 8192)
        .and_then(|s| net::resolve(base, &unescape(s)).ok())
        .filter(|s| {
            matches!(
                s.split('?')
                    .next()
                    .and_then(|s| s.rsplit_once('.'))
                    .map(|(_, ext)| ext),
                Some("jpg" | "jpeg" | "png" | "webp" | "avif")
            )
        });
    Some(Page {
        title,
        poster,
        items: vec![item],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = "https://www.free-stock-music.com/example-track.html";
    const EPISODE: &str = "https://my-show.transistor.fm/episodes/first";
    const BUZZ: &str = "https://www.buzzsprout.com/123/episodes/456-first";
    const DOWNLOAD: &str = r#"<a class="icon site-episode-download" title="Download Episode"
        href="https://media.transistor.fm/a/b.mp3?download=true&amp;src=site">Download</a>"#;

    #[test]
    fn only_dedicated_single_track_routes() {
        for base in [SONG, EPISODE, BUZZ, "https://show.transistor.fm/s1/2/?t=7"] {
            assert!(recognizes(base), "{base}");
        }
        for base in [
            "https://soundcloud.com/user/song",
            "https://www.free-stock-music.com/",
            "https://www.free-stock-music.com/music/mp3/song.mp3",
            "https://my-show.transistor.fm/episodes",
            "https://my-show.transistor.fm/episodes/first/transcript",
            "https://other.example/episodes/first",
            "https://my-show.transistor.fm.example/episodes/first",
            "https://www.buzzsprout.com/123/episodes",
            "https://www.buzzsprout.com/123/episodes/456-first.mp3",
        ] {
            assert!(!recognizes(base), "{base}");
        }
    }

    #[test]
    fn track_download_requires_the_named_mp3_button_matching_the_pasted_track() {
        let player = r#"<div class='audioCont audioWaveFromCont aiwf1''>
            <audio controlslist='nodownload' src='/preview.mp3'></audio></div>
            <a class="downloadSingle mp3-file" href="/music/artist/mp3/other.mp3"
                download="other.mp3">Related</a>
            <a class="downloadSingle wav-file" href="/music/artist/wav/example-track.rar">WAV</a>"#;
        assert!(extract(SONG, player).is_none());
        let button = r#"<a id="dbmp3_0" class="downloadSingle mp3-file"
            href="/music/artist/mp3/example-track.mp3" download="example-track.mp3">MP3</a>"#;
        let html = format!("<title>Song &amp; artist</title>{player}{button}{button}");
        let page = extract(SONG, &html).unwrap();
        assert_eq!(page.title, "Song & artist");
        assert_eq!(
            page.items,
            ["https://www.free-stock-music.com/music/artist/mp3/example-track.mp3"]
        );
        for invalid in [
            button.replace("download=", "data-download="),
            button.replace("/music", "https://other.example/music"),
            button.replace("downloadSingle", "downloadLinkTrackList"),
            button.replace("href=", "aria-disabled='true' href="),
        ] {
            assert!(extract(SONG, &invalid).is_none());
        }
    }

    #[test]
    fn podcast_uses_the_export_button_and_keeps_episode_metadata() {
        let html = format!(
            r#"<title>Show</title>
            <meta property='og:title' content='Episode 1 &amp; 2'>
            <meta property='og:image' content='/cover.jpg'>
            <link rel=alternate type='application/rss+xml' href='/feed.xml'>
            <audio src='/preview.mp3'></audio>{DOWNLOAD}<title>SVG</title>"#
        );
        for base in [EPISODE, "https://my-show.transistor.fm/s1/1"] {
            let page = extract(base, &html).unwrap();
            assert_eq!(page.title, "Episode 1 & 2");
            assert_eq!(
                page.poster.as_deref(),
                Some("https://my-show.transistor.fm/cover.jpg")
            );
            assert_eq!(
                page.items,
                ["https://media.transistor.fm/a/b.mp3?download=true&src=site"]
            );
        }
    }

    #[test]
    fn transistor_keeps_the_publishers_podtrac_download_link_intact() {
        let html = DOWNLOAD.replace(
            "https://media.",
            "https://dts.podtrac.com/redirect.mp3/media.",
        );
        let page = extract(EPISODE, &html).unwrap();
        assert_eq!(
            page.items,
            [
                "https://dts.podtrac.com/redirect.mp3/media.transistor.fm/a/b.mp3?download=true&src=site"
            ]
        );
        assert!(
            extract(
                EPISODE,
                &html.replace("media.transistor.fm", "other.example")
            )
            .is_none()
        );
    }

    #[test]
    fn no_player_hidden_disabled_non_audio_or_ambiguous_downloads() {
        for html in [
            format!("<script>{DOWNLOAD}</script><template>{DOWNLOAD}</template>"),
            format!("{DOWNLOAD}{}", DOWNLOAD.replace("/b.mp3", "/c.mp3")),
            format!(
                r#"{DOWNLOAD}<script type="application/ld+json">{{"requiresSubscription":true}}</script>"#
            ),
            DOWNLOAD.replace("mp3?", "exe?"),
            DOWNLOAD.replace("download=true", "download=false"),
            DOWNLOAD.replace("site-episode-download", "site-episode-player"),
            DOWNLOAD.replace("https://media.transistor.fm", "https://localhost"),
            DOWNLOAD.replace("href=", "hidden href="),
        ] {
            assert!(extract(EPISODE, &html).is_none(), "{html}");
        }
    }

    #[test]
    fn buzzsprout_requires_an_explicit_download_for_the_same_episode() {
        let html = format!(r#"<a href="{BUZZ}.mp3?download=true"><b>MP3 Download</b></a>"#);
        let page = extract(&format!("{BUZZ}?t=42"), &html).unwrap();
        assert_eq!(page.items, [format!("{BUZZ}.mp3?download=true")]);
        for other in [
            html.replace("456", "457"),
            html.replace("?download=true", ""),
            html.replace("www.buzzsprout.com", "other.example"),
            html.replace("download=true", "embed=download=true"),
        ] {
            assert!(extract(BUZZ, &other).is_none());
        }
    }
}
