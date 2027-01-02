//! Public single-item routes only. A successful metadata command does
//! not itself establish that there is a downloadable file.
use super::{
    Control, Error, Page, Quality,
    external::{self, Tool},
    net,
};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Site {
    YouTube,
    TikTok,
    Instagram,
    Pinterest,
    X,
    Vk,
    SoundCloud,
    Vimeo,
    Reddit,
    Imgur,
}
use Site::*;
struct Route {
    site: Site,
    url: String,
    id: String,
    tool: Tool,
}
fn numeric(id: &str) -> bool {
    (1..=24).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}
fn slug(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn sub(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.'))
}
fn pin_host(host: &str) -> bool {
    let host = host.strip_prefix("www.").unwrap_or(host);
    sub(host, "pinterest.com")
        || matches!(
            host,
            "pinterest.de"
                | "pinterest.co.uk"
                | "pinterest.fr"
                | "pinterest.es"
                | "pinterest.ru"
                | "pinterest.it"
                | "pinterest.jp"
                | "pinterest.ca"
                | "pinterest.com.au"
        )
}
fn site(host: &str) -> Option<Site> {
    Some(match host {
        "youtu.be" | "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
            YouTube
        }
        "www.tiktok.com" | "tiktok.com" | "m.tiktok.com" | "vm.tiktok.com" | "vt.tiktok.com" => {
            TikTok
        }
        "instagram.com" | "www.instagram.com" | "m.instagram.com" => Instagram,
        "pin.it" => Pinterest,
        "x.com" | "www.x.com" | "mobile.x.com" | "twitter.com" | "mobile.twitter.com"
        | "www.twitter.com" => X,
        "vk.com" | "www.vk.com" | "m.vk.com" | "vkvideo.ru" | "www.vkvideo.ru" | "m.vkvideo.ru" => {
            Vk
        }
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com" | "on.soundcloud.com" => {
            SoundCloud
        }
        "vimeo.com" | "www.vimeo.com" | "player.vimeo.com" => Vimeo,
        "reddit.com" | "www.reddit.com" | "old.reddit.com" | "redd.it" => Reddit,
        "imgur.com" | "www.imgur.com" | "m.imgur.com" => Imgur,
        _ if pin_host(host) => Pinterest,
        _ => return None,
    })
}
pub(super) fn recognized(url: &str) -> bool {
    url.split_once("://")
        .and_then(|(_, tail)| tail.split('/').next())
        .and_then(site)
        .is_some()
}
pub(super) fn quality_available(url: &str) -> bool {
    route(url).is_some_and(|route| route.tool == Tool::Video && route.site != SoundCloud)
}
fn vk_id(value: &str) -> bool {
    value
        .strip_prefix('-')
        .unwrap_or(value)
        .split_once('_')
        .is_some_and(|(owner, id)| numeric(owner) && numeric(id))
}
fn route(url: &str) -> Option<Route> {
    let (host, tail) = url.strip_prefix("https://")?.split_once('/')?;
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let parts = path
        .trim_end_matches('/')
        .split('/')
        .take(8)
        .collect::<Vec<_>>();
    let site = site(host)?;
    let mut tool = Tool::Video;
    let (link, id) = match site {
        YouTube => {
            let id = match parts.as_slice() {
                [id] if host == "youtu.be" => *id,
                ["watch"] => query.split('&').find_map(|s| s.strip_prefix("v="))?,
                ["shorts" | "embed" | "live", id] => *id,
                _ => return None,
            };
            if !slug(id) || id.len() != 11 {
                return None;
            }
            (format!("https://www.youtube.com/watch?v={id}"), id)
        }
        TikTok => match parts.as_slice() {
            [author, kind @ ("video" | "photo"), id]
                if author
                    .strip_prefix('@')
                    .is_some_and(|s| slug(&s.replace('.', "")))
                    && numeric(id) =>
            {
                if *kind == "photo" {
                    tool = Tool::Gallery
                }
                (format!("https://www.tiktok.com/{author}/{kind}/{id}"), *id)
            }
            [key] if matches!(host, "vm.tiktok.com" | "vt.tiktok.com") && slug(key) => {
                (format!("https://{host}/{key}/"), "")
            }
            ["t", key] if slug(key) => (format!("https://www.tiktok.com/t/{key}/"), ""),
            _ => return None,
        },
        Instagram => match parts.as_slice() {
            [kind @ ("p" | "reel" | "reels" | "tv"), id] if slug(id) => {
                if *kind == "p" {
                    tool = Tool::Gallery
                }
                (format!("https://www.instagram.com/{kind}/{id}/"), *id)
            }
            _ => return None,
        },
        X => {
            let (author, id, photo) = match parts.as_slice() {
                ["i", "web", "status", id] => ("i", *id, false),
                [user, "status", id] => (*user, *id, false),
                [user, "status", id, part @ ("video" | "photo"), n] if numeric(n) => {
                    (*user, *id, *part == "photo")
                }
                _ => return None,
            };
            if !slug(author) || !numeric(id) {
                return None;
            }
            if photo {
                tool = Tool::Gallery
            }
            (format!("https://x.com/{author}/status/{id}"), id)
        }
        Pinterest => {
            tool = Tool::Gallery;
            match parts.as_slice() {
                ["pin", name] => {
                    let id = name.rsplit_once("--").map_or(*name, |(_, n)| n);
                    if !numeric(id) || id.starts_with('0') {
                        return None;
                    }
                    (format!("https://www.pinterest.com/pin/{id}/"), id)
                }
                [key] if host == "pin.it" && slug(key) => (format!("https://pin.it/{key}"), ""),
                _ => return None,
            }
        }
        Imgur => {
            tool = Tool::Gallery;
            match parts.as_slice() {
                [kind @ ("gallery" | "a"), name] => {
                    let id = name.rsplit_once('-').map_or(*name, |(_, n)| n);
                    if !slug(id) || !(5..=10).contains(&id.len()) {
                        return None;
                    }
                    (format!("https://imgur.com/{kind}/{id}"), id)
                }
                [id] if slug(id) && (5..=10).contains(&id.len()) => {
                    (format!("https://imgur.com/{id}"), *id)
                }
                _ => return None,
            }
        }
        Vk => {
            let [item] = parts.as_slice() else {
                return None;
            };
            let item = if matches!(*item, "video" | "clips") {
                let target = query.split('&').find_map(|s| s.strip_prefix("z="))?;
                target.split(['/', '%']).next()?
            } else {
                *item
            };
            let id = item
                .strip_prefix("video")
                .or_else(|| item.strip_prefix("clip"))?;
            if !vk_id(id) {
                return None;
            }
            (format!("https://{host}/{item}"), id)
        }
        SoundCloud => match parts.as_slice() {
            [artist, track]
                if slug(artist)
                    && slug(track)
                    && !matches!(
                        *artist,
                        "discover"
                            | "stream"
                            | "search"
                            | "you"
                            | "charts"
                            | "stations"
                            | "tags"
                            | "upload"
                    ) =>
            {
                (format!("https://soundcloud.com/{artist}/{track}"), "")
            }
            [id] if host == "on.soundcloud.com" && slug(id) => {
                (format!("https://on.soundcloud.com/{id}"), "")
            }
            _ => return None,
        },
        Vimeo => match parts.as_slice() {
            [id] | ["video", id] if numeric(id) => (format!("https://vimeo.com/{id}"), *id),
            _ => return None,
        },
        Reddit => {
            tool = Tool::Gallery;
            match parts.as_slice() {
                ["r", community, "comments", id] | ["r", community, "comments", id, _]
                    if slug(community) && slug(id) =>
                {
                    (
                        format!("https://www.reddit.com/r/{community}/comments/{id}/"),
                        *id,
                    )
                }
                ["gallery", id] if slug(id) => {
                    (format!("https://www.reddit.com/gallery/{id}"), *id)
                }
                [id] if host == "redd.it" && slug(id) => (format!("https://redd.it/{id}"), *id),
                _ => return None,
            }
        }
    };
    Some(Route {
        site,
        url: link,
        id: id.into(),
        tool,
    })
}
fn domains(site: Site) -> &'static [&'static str] {
    match site {
        YouTube => &["googlevideo.com"],
        TikTok => &[
            "tiktok.com",
            "tiktokcdn.com",
            "tiktokcdn-us.com",
            "tiktokcdn-eu.com",
            "tiktokv.com",
            "ibytedtos.com",
            "byteoversea.com",
            "tiktokcdn-eu.net",
        ],
        X => &["twimg.com"],
        Instagram => &["cdninstagram.com", "fbcdn.net"],
        Pinterest => &["pinimg.com"],
        Vk => &[
            "vk-cdn.net",
            "vkuser.net",
            "userapi.com",
            "vk.com",
            "vkvideo.ru",
            "mycdn.me",
            "okcdn.ru",
            "vkuseraudio.net",
            "vkvideo-cdn.net",
        ],
        SoundCloud => &["sndcdn.com", "soundcloud.com"],
        Reddit => &["redd.it", "redditmedia.com"],
        Vimeo => &["vimeocdn.com", "vimeo.com", "vimeo.map.fastly.net"],
        Imgur => &["i.imgur.com"],
    }
}
fn media_url(site: Site, raw: &str, poster: bool) -> Option<String> {
    let url = net::normalize(raw).ok()?;
    let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
    if path.is_empty()
        || host.contains(':')
        || !(domains(site).iter().any(|d| sub(host, d))
            || poster && matches!(site, YouTube) && sub(host, "ytimg.com"))
    {
        return None;
    }
    Some(url)
}
fn restricted(item: &Value) -> bool {
    !item.is_object()
        || [
            "is_private",
            "private",
            "protected",
            "is_live",
            "is_upcoming",
            "has_drm",
            "is_login_required",
            "needs_auth",
            "is_restricted",
            "is_protected",
            "is_paid",
            "is_locked",
        ]
        .iter()
        .any(|k| {
            item.get(k)
                .is_some_and(|v| !v.is_null() && v != false && v != 0)
        })
        || [
            "can_download",
            "allow_download",
            "downloadable",
            "is_downloadable",
            "download_allowed",
        ]
        .iter()
        .any(|k| item.get(k).is_some_and(|v| v == false || v == 0))
        || item["availability"]
            .as_str()
            .is_some_and(|v| !matches!(v, "public" | "unlisted"))
        || item["live_status"]
            .as_str()
            .is_some_and(|v| !matches!(v, "not_live" | "was_live"))
        || item["http_headers"].as_object().is_some_and(|headers| {
            headers.keys().any(|k| {
                ["authorization", "cookie", "proxy-authorization"]
                    .iter()
                    .any(|n| k.eq_ignore_ascii_case(n))
            })
        })
}
fn title(item: &Value) -> String {
    ["title", "alt_description", "description", "filename"]
        .into_iter()
        .filter_map(|k| item[k].as_str())
        .find(|s| !s.trim().is_empty() && !s.contains("://"))
        .unwrap_or("")
        .chars()
        .take(128)
        .filter(|c| !c.is_control())
        .collect()
}
fn video(site: Site, item: &Value) -> Option<Page> {
    if restricted(item)
        || item["_type"].as_str().is_some_and(|kind| kind != "video")
        || [
            "entries",
            "requested_formats",
            "fragments",
            "fragment_base_url",
        ]
        .iter()
        .any(|k| !item[k].is_null())
        || !matches!(item["protocol"].as_str()?, "https" | "m3u8" | "m3u8_native")
        || item["acodec"] == "none"
        // yt-dlp labels an offered original with this exact format id.
        // Its public dump can omit the separate "downloadable" flag.
        || matches!(site, SoundCloud) && (item["format_id"] != "download" || item["protocol"] != "https")
    {
        return None;
    }
    if item["vcodec"] == "none"
        && item["formats"].as_array().is_some_and(|formats| {
            formats
                .iter()
                .any(|v| v["vcodec"].as_str().is_some_and(|t| t != "none"))
        })
    {
        return None;
    }
    let url = media_url(site, item["url"].as_str()?, false)?;
    let poster = item["thumbnail"]
        .as_str()
        .and_then(|v| media_url(site, v, true));
    if poster.as_ref() == Some(&url) {
        return None;
    }
    Some(Page {
        title: title(item),
        poster,
        items: vec![url],
    })
}
fn consistent_id(site: Site, item: &Value, wanted: &str) -> bool {
    if wanted.is_empty() {
        return true;
    }
    let field = match site {
        X => "tweet_id",
        Pinterest => "pin_id",
        Instagram => "shortcode",
        Reddit => "post_id",
        _ => return true,
    };
    match &item[field] {
        Value::String(id) => id == wanted,
        Value::Number(id) => id.to_string() == wanted,
        Value::Null => true,
        _ => false,
    }
}
fn gallery(site: Site, root: &Value, id: &str) -> Option<Page> {
    let mut page = Page::default();
    for row in root.as_array()? {
        let record = row.as_array()?;
        match record.first()?.as_u64()? {
            2 => {
                let info = record.get(1)?;
                if restricted(info) || !consistent_id(site, info, id) {
                    return None;
                }
                page.title = title(info);
            }
            3 => {
                let info = record.get(2)?;
                if restricted(info) || !consistent_id(site, info, id) {
                    return None;
                }
                let url = media_url(site, record.get(1)?.as_str()?, false)?;
                if site == Pinterest {
                    let path = url.split('?').next()?.to_ascii_lowercase();
                    if ![".jpg", ".jpeg", ".png", ".webp", ".gif", ".avif"]
                        .iter()
                        .any(|ext| path.ends_with(ext))
                    {
                        return None;
                    }
                }
                if page.title.is_empty() {
                    page.title = title(info)
                }
                if !page.items.contains(&url) {
                    if page.items.len() >= 100 {
                        return None;
                    }
                    page.items.push(url);
                }
            }
            // No recursive jobs, failed items or unrecognized commands.
            _ => return None,
        }
    }
    (!page.items.is_empty()).then_some(page)
}

/// Direct clear tracks only. The muxer also checks the actual sample tables
/// before publishing. Labels in a helper response cannot establish validity.
pub(super) struct Tracks {
    pub title: String,
    pub poster: Option<String>,
    pub video: String,
    pub audio: String,
    pub sizes: [Option<u64>; 2],
}
pub(super) enum Selection {
    Files(Page),
    Pair(Tracks),
}
fn tracks(site: Site, item: &Value) -> Option<Tracks> {
    if restricted(item)
        || !matches!(site, YouTube | Vimeo | Vk | Reddit | X | TikTok | Instagram)
        || item["_type"].as_str().is_some_and(|kind| kind != "video")
        || !item["entries"].is_null()
        || item["protocol"] != "https+https"
    {
        return None;
    }
    let [v, a] = item["requested_formats"].as_array()?.as_slice() else {
        return None;
    };
    for stream in [v, a] {
        if restricted(stream)
            || stream["protocol"] != "https"
            || !stream["fragments"].is_null()
            || !stream["fragment_base_url"].is_null()
            || !stream["manifest_url"].is_null()
        {
            return None;
        }
    }
    if v["ext"] != "mp4"
        || !v["vcodec"].as_str()?.starts_with("avc1")
        || v["acodec"] != "none"
        || a["vcodec"] != "none"
        || a["ext"] != "m4a"
        || !a["acodec"].as_str()?.starts_with("mp4a")
    {
        return None;
    }
    let video = media_url(site, v["url"].as_str()?, false)?;
    let audio = media_url(site, a["url"].as_str()?, false)?;
    if video == audio {
        return None;
    }
    Some(Tracks {
        title: title(item),
        poster: item["thumbnail"]
            .as_str()
            .and_then(|v| media_url(site, v, true)),
        video,
        audio,
        sizes: [v["filesize"].as_u64(), a["filesize"].as_u64()],
    })
}

fn height(item: &Value) -> Option<u32> {
    item["height"]
        .as_u64()
        .map(|h| u32::try_from(h).unwrap_or(u32::MAX))
        .filter(|h| *h > 0)
}

fn bitrate(item: &Value, key: &str) -> u64 {
    item[key]
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.)
        .unwrap_or(0.) as u64
}

/// Compare all eligible formats, so a low combined stream cannot mask a better
/// native AVC/AAC pair. The helper's selected format is only one candidate.
fn select_video(site: Site, item: &Value, quality: Quality) -> Option<Selection> {
    if site == SoundCloud {
        return video(site, item).map(Selection::Files);
    }
    if restricted(item)
        || item["_type"].as_str().is_some_and(|kind| kind != "video")
        || !item["entries"].is_null()
    {
        return None;
    }
    let formats = item["formats"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if formats.len() > 4096 {
        return None;
    }
    let mut best: Option<((u32, u64), Selection)> = None;
    let mut consider = |format: &Value, selected: Option<Selection>| {
        if let Some(selected) = selected
            && let Some(rank) = quality.rank(height(format), bitrate(format, "tbr"))
            && best.as_ref().is_none_or(|(old, _)| rank > *old)
        {
            best = Some((rank, selected));
        }
    };
    let selected_video = item["requested_formats"]
        .as_array()
        .and_then(|f| f.first())
        .unwrap_or(item);
    let selected = if item["requested_formats"].is_null() {
        video(site, item).map(Selection::Files)
    } else {
        tracks(site, item).map(Selection::Pair)
    };
    consider(selected_video, selected);

    let audio = formats
        .iter()
        .filter(|f| {
            !restricted(f)
                && f["protocol"] == "https"
                && f["vcodec"] == "none"
                && f["ext"] == "m4a"
                && f["acodec"].as_str().is_some_and(|c| c.starts_with("mp4a"))
                && f["fragments"].is_null()
                && f["fragment_base_url"].is_null()
                && f["manifest_url"].is_null()
                && f["url"]
                    .as_str()
                    .and_then(|url| media_url(site, url, false))
                    .is_some()
        })
        .max_by_key(|f| bitrate(f, "abr"));
    // Keep only display metadata in candidates; cloning the full formats array
    // for every variant would make a bounded dump quadratic in memory traffic.
    let template = serde_json::json!({"title":title(item),"thumbnail":item["thumbnail"]});
    for format in formats {
        if restricted(format) || format["vcodec"].as_str().is_none_or(|c| c == "none") {
            continue;
        }
        let mut candidate = template.clone();
        for key in [
            "protocol",
            "url",
            "ext",
            "vcodec",
            "acodec",
            "format_id",
            "fragments",
            "fragment_base_url",
            "manifest_url",
            "height",
            "width",
            "filesize",
        ] {
            candidate[key] = format[key].clone();
        }
        candidate["requested_formats"] = Value::Null;
        if format["acodec"].as_str().is_some_and(|c| c != "none") {
            consider(format, video(site, &candidate).map(Selection::Files));
        } else if format["acodec"] == "none"
            && let Some(audio) = audio
        {
            candidate["protocol"] = Value::String("https+https".into());
            candidate["requested_formats"] = Value::Array(vec![format.clone(), audio.clone()]);
            consider(format, tracks(site, &candidate).map(Selection::Pair));
        }
    }
    best.map(|(_, selected)| selected)
}

pub(super) fn select(url: &str, control: &Control) -> Result<Selection, Error> {
    select_with(url, control, |tool, link| {
        external::query(
            tool,
            link,
            control.proxy.as_ref().map(|p| p.as_str()),
            &control.cancel,
            control.quality,
        )
    })
}
fn select_with(
    url: &str,
    control: &Control,
    mut query: impl FnMut(Tool, &str) -> Result<Vec<u8>, Error>,
) -> Result<Selection, Error> {
    let route = route(url).ok_or(Error::NoLink)?;
    let alternate = match (route.site, route.tool) {
        (X | Instagram, Tool::Gallery) => Some(Tool::Video),
        (X | Instagram, Tool::Video) => Some(Tool::Gallery),
        _ => None,
    };
    let mut missing = true;
    for tool in [Some(route.tool), alternate].into_iter().flatten() {
        control.check()?;
        let data = match query(tool, &route.url) {
            Ok(data) => data,
            Err(Error::EngineMissing) => continue,
            Err(Error::NoLink) => {
                missing = false;
                continue;
            }
            Err(error) => return Err(error),
        };
        let parsed: Value = serde_json::from_slice(&data).map_err(|_| Error::NoLink)?;
        // An empty dump offers no media. Never retry a rejected record with
        // another extractor, even if it is the only item in a gallery.
        if parsed.as_array().is_some_and(Vec::is_empty) {
            missing = false;
            continue;
        }
        let result = match tool {
            Tool::Video => select_video(route.site, &parsed, control.quality),
            Tool::Gallery => gallery(route.site, &parsed, &route.id).map(Selection::Files),
        };
        return result.ok_or(Error::NoLink);
    }
    Err(if missing {
        Error::EngineMissing
    } else {
        Error::NoLink
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quality_compares_combined_and_native_pairs_and_keeps_low_fallbacks() {
        let combined = |h| json!({"url":format!("https://v.googlevideo.com/{h}.mp4"),"protocol":"https","vcodec":"avc1","acodec":"mp4a","ext":"mp4","height":h});
        let mut info = combined(360);
        let mut pair = combined(1080);
        pair["acodec"] = json!("none");
        let mut high = pair.clone();
        high["height"] = json!(2160);
        high["url"] = json!("https://v.googlevideo.com/2160.mp4");
        let audio = json!({"url":"https://v.googlevideo.com/audio.m4a","protocol":"https","vcodec":"none","acodec":"mp4a.40.2","ext":"m4a","abr":128});
        info["formats"] = json!([combined(144), combined(360), pair, high, audio]);
        let Some(Selection::Pair(tracks)) = select_video(YouTube, &info, Quality::FullHd) else {
            panic!()
        };
        assert!(tracks.video.ends_with("1080.mp4"));
        let Some(Selection::Files(page)) = select_video(YouTube, &info, Quality::Hd) else {
            panic!()
        };
        assert!(page.items[0].ends_with("360.mp4"));
        let Some(Selection::Pair(tracks)) = select_video(YouTube, &info, Quality::Best) else {
            panic!()
        };
        assert!(tracks.video.ends_with("2160.mp4"));
        // A protected high format cannot suppress a usable public lower one.
        info["formats"][2]["has_drm"] = json!(true);
        let Some(Selection::Files(page)) = select_video(YouTube, &info, Quality::FullHd) else {
            panic!()
        };
        assert!(page.items[0].ends_with("360.mp4"));
        info["availability"] = json!("private");
        assert!(select_video(YouTube, &info, Quality::Best).is_none());
    }

    #[test]
    fn quality_prefers_exact_then_lower_and_never_raises_the_cap() {
        let stream = |h| json!({"height":h,"protocol":"https","vcodec":"avc1","acodec":"mp4a","url":format!("https://v.googlevideo.com/{h}.mp4")});
        let mut info = stream(2160);
        info["formats"] = json!([
            stream(240),
            stream(480),
            stream(720),
            stream(1080),
            stream(1440),
            stream(2160)
        ]);
        for (quality, height) in [
            (Quality::Hd, 720),
            (Quality::FullHd, 1080),
            (Quality::Qhd, 1440),
            (Quality::Uhd, 2160),
            (Quality::Best, 2160),
        ] {
            let Some(Selection::Files(page)) = select_video(YouTube, &info, quality) else {
                panic!()
            };
            assert!(page.items[0].ends_with(&format!("/{height}.mp4")));
        }
        info["formats"] = json!([stream(240)]);
        let Some(Selection::Files(page)) = select_video(YouTube, &info, Quality::Hd) else {
            panic!()
        };
        assert!(page.items[0].ends_with("/240.mp4"));
        info["formats"] = json!([stream(1080), stream(2160)]);
        assert!(select_video(YouTube, &info, Quality::Hd).is_none());
        info["formats"] = Value::Null;
        info["height"] = Value::Null;
        assert!(select_video(YouTube, &info, Quality::Hd).is_some());
    }

    #[test]
    fn empty_dump_tries_the_other_tool_once_on_the_same_public_post() {
        for (link, tools, data) in [
            (
                "https://www.instagram.com/p/ABC/",
                [Tool::Gallery, Tool::Video],
                json!({"url":"https://s.cdninstagram.com/v.mp4","protocol":"https"}),
            ),
            (
                "https://x.com/name/status/42",
                [Tool::Video, Tool::Gallery],
                json!([[3,"https://pbs.twimg.com/photo.jpg",{"tweet_id":42}]]),
            ),
        ] {
            let mut calls = Vec::new();
            let result = select_with(link, &Control::default(), |tool, url| {
                assert_eq!(url, link);
                calls.push(tool);
                if tool == tools[0] {
                    Ok(b"[ ]\n".to_vec())
                } else {
                    Ok(serde_json::to_vec(&data).unwrap())
                }
            });
            assert_eq!(calls, tools);
            assert!(matches!(result, Ok(Selection::Files(page)) if page.items.len() == 1));
        }
    }

    #[test]
    fn empty_dump_respects_missing_tools_single_routes_and_cancellation() {
        let link = "https://www.instagram.com/p/ABC/";
        let control = Control::default();
        let result = select_with(link, &control, |tool, _| match tool {
            Tool::Gallery => Ok(b"[]".to_vec()),
            Tool::Video => Err(Error::EngineMissing),
        });
        assert!(matches!(result, Err(Error::NoLink)));
        let result = select_with("https://vimeo.com/42", &control, |tool, _| {
            assert_eq!(tool, Tool::Video);
            Ok(b"[]".to_vec())
        });
        assert!(matches!(result, Err(Error::NoLink)));
        let result = select_with(link, &control, |tool, _| {
            assert_eq!(tool, Tool::Gallery);
            control.stop();
            Ok(b"[]".to_vec())
        });
        assert!(matches!(result, Err(Error::Cancelled)));
    }

    #[test]
    fn rejected_metadata_and_transfer_errors_do_not_try_another_tool() {
        for response in [
            Ok(b"[".to_vec()),
            Ok(b"{}".to_vec()),
            Ok(br#"[[2,{"private":true}]]"#.to_vec()),
            Ok(br#"[[2,{"needs_auth":true}]]"#.to_vec()),
            Ok(br#"[[2,{"has_drm":true}]]"#.to_vec()),
            Ok(br#"[[3,"https://example.org/photo.jpg",{}]]"#.to_vec()),
            Err(Error::Blocked),
            Err(Error::Timeout),
            Err(Error::Cancelled),
        ] {
            let expected = response.as_ref().err().copied().unwrap_or(Error::NoLink);
            let result = select_with(
                "https://x.com/name/status/42/photo/1",
                &Control::default(),
                |tool, _| {
                    assert_eq!(tool, Tool::Gallery);
                    response.clone()
                },
            );
            assert_eq!(result.err(), Some(expected));
        }
    }

    #[test]
    #[ignore = "Internet access: only the open Blender CC BY test clip metadata, no file stored"]
    fn check_public_video_metadata() {
        let control = Control::default();
        for tool in [Tool::Video, Tool::Gallery] {
            eprintln!(
                "{} detected={}",
                tool.name(),
                external::installed(tool).is_some()
            );
        }
        let url = "https://www.youtube.com/watch?v=YE7VzlLtp-4";
        let result = select(url, &control);
        match result {
            Ok(Selection::Pair(pair)) => {
                assert_ne!(pair.video, pair.audio);
                eprintln!(
                    "Verified separate tracks. Sizes {:?}. Preview {}.",
                    pair.sizes,
                    pair.poster.is_some()
                );
            }
            Ok(Selection::Files(page)) => {
                assert_eq!(page.items.len(), 1);
                eprintln!(
                    "A single public file was offered. Preview={}",
                    page.poster.is_some()
                );
            }
            Err(error) => panic!("No downloadable version of the public clip: {error:?}"),
        }
    }

    #[test]
    #[ignore = "Network, gallery-dl: public upstream test cases, metadata only, no media stored"]
    fn check_public_gallery_metadata() {
        let control = Control::default();
        assert!(external::installed(Tool::Gallery).is_some());
        let mut count = 0;
        for url in [
            "https://imgur.com/zxaY6",
            "https://imgur.com/a/TcBmP",
            "https://www.pinterest.com/pin/725220346239561090/",
            "https://www.pinterest.com/pin/1025272671423645004/",
        ] {
            let item = route(url).unwrap();
            assert_eq!(item.tool, Tool::Gallery);
            match select(url, &control) {
                Ok(Selection::Files(page)) => {
                    let n = page.items.len();
                    assert!(n > 0 && n <= 100);
                    if url.ends_with("/a/TcBmP") {
                        assert!(n > 1, "album silently truncated to one photo");
                    }
                    assert!(
                        page.items
                            .iter()
                            .all(|u| media_url(item.site, u, false).is_some())
                    );
                    eprintln!("{:?} public metadata: {n} item(s)", item.site);
                    count += 1;
                }
                Ok(Selection::Pair(_)) => panic!("expected a gallery"),
                Err(e) => eprintln!("{:?} metadata unavailable: {e:?}", item.site),
            }
        }
        assert!(count > 0);
    }
    #[test]
    fn one_item_routes_drop_tracking_and_never_resolve_feeds() {
        for (link, site) in [
            ("https://youtu.be/BaW_jenozKc?list=skip", Site::YouTube),
            ("https://www.youtube.com/shorts/BaW_jenozKc", Site::YouTube),
            (
                "https://www.youtube.com/watch?list=skip&v=BaW_jenozKc&t=30",
                Site::YouTube,
            ),
            (
                "https://www.tiktok.com/@artist/video/1234567890",
                Site::TikTok,
            ),
            ("https://www.instagram.com/reel/ABC_1234/", Site::Instagram),
            (
                "https://www.pinterest.com/pin/21143251221/",
                Site::Pinterest,
            ),
            ("https://x.com/name/status/1234567890/photo/1", Site::X),
            ("https://twitter.com/i/web/status/122123123123", Site::X),
            ("https://vkvideo.ru/video-100_999", Site::Vk),
            ("https://vk.com/video?z=video-808_123%2Ffoo", Site::Vk),
            (
                "https://www.pinterest.com/pin/a-forest--21143251221/",
                Site::Pinterest,
            ),
            ("https://imgur.com/gallery/sunset-abc1234", Site::Imgur),
            ("https://vk.com/clip123_101", Site::Vk),
            (
                "https://soundcloud.com/artist/track?si=test",
                Site::SoundCloud,
            ),
            ("https://vimeo.com/991111", Site::Vimeo),
        ] {
            let route = route(link).unwrap();
            assert_eq!(route.site, site);
            assert!(!route.url.contains("list=") && !route.url.contains("si=test"));
            assert_eq!(net::normalize(&route.url).unwrap(), route.url);
        }
        for link in [
            "https://youtube.com/playlist?list=12345",
            "https://www.youtube.com/watch?v=short",
            "https://youtube.com.evil.example/watch?v=BaW_jenozKc",
            "https://www.instagram.com/artist/",
            "https://www.tiktok.com/@artist/",
            "https://instagram.com/p/a%0d%0ab/",
            "https://x.com/name/status/1234/other",
            "https://x.com/artist/",
            "https://vk.com/videos-2",
            "https://vk.com/video--13_42",
            "https://vk.com/video?z=wall-112_10",
            "https://www.pinterest.com/pin/this--text/",
            "https://soundcloud.com/user/sets/list",
            "https://soundcloud.com/discover/sets",
            "https://youtu.be/BaW_jenozKc/extra",
        ] {
            assert!(route(link).is_none(), "{link}");
        }
    }
    #[test]
    fn video_requires_an_actual_unrestricted_file_and_the_right_service() {
        let mut good = json!({"id":"BaW_jenozKc","title":"Test","url":"https://v.googlevideo.com/videoplayback?id=1","protocol":"https","vcodec":"avc1","acodec":"mp4a","ext":"mp4","thumbnail":"https://i.ytimg.com/vi/abc/test.jpg"});
        let page = video(Site::YouTube, &good).unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(page.poster.is_some());
        for (key, value) in [
            ("is_live", json!(true)),
            ("has_drm", json!(true)),
            ("availability", json!("private")),
            ("_type", json!("playlist")),
            ("entries", json!([])),
            ("requested_formats", json!([{}, {}])),
            ("url", json!("https://example.net/v.mp4")),
            ("url", json!("https://127.0.0.1/v")),
            ("acodec", json!("none")),
            ("url", json!("https://i.ytimg.com/poster.jpg")),
            ("live_status", json!("is_upcoming")),
            ("http_headers", json!({"Authorization":"ignored"})),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(video(Site::YouTube, &bad).is_none(), "{key}");
        }
        good["vcodec"] = json!("none");
        good["formats"] = json!([{"vcodec":"avc1"}]);
        assert!(video(Site::YouTube, &good).is_none());
    }
    #[test]
    fn only_a_public_original_is_eligible_for_soundcloud() {
        let mut info = json!({"url":"https://cf.sndcdn.com/files/track.wav","protocol":"https","format_id":"download","vcodec":"none","acodec":"pcm"});
        assert!(video(SoundCloud, &info).is_some());
        for (k, v) in [
            ("downloadable", json!(false)),
            ("format_id", json!("http_mp3_128")),
            ("availability", json!("needs_auth")),
            ("protocol", json!("m3u8")),
        ] {
            let original = info[k].clone();
            info[k] = v;
            assert!(video(SoundCloud, &info).is_none());
            info[k] = original;
        }
    }

    #[test]
    fn album_extraction_rejects_replies_and_partial_errors() {
        let one = json!([3,"https://pbs.twimg.com/media/photo.jpg",{"tweet_id":42}]);
        let gallery_data =
            json!([[2,{}],one,one,[3,"https://pbs.twimg.com/media/second.png",{"tweet_id":42}]]);
        assert_eq!(
            gallery(Site::X, &gallery_data, "42").unwrap().items.len(),
            2
        );
        for bad in [
            json!([one, [-1, "error"]]),
            json!([[3,"https://pbs.twimg.com/a.jpg",{"tweet_id":41}]]),
            json!([one, [6, "https://pbs.twimg.com/a", {}]]),
            json!([[3, "https://evil.example/t.jpg", {}]]),
            json!([[3,"https://pbs.twimg.com/a.jpg",{"private":true}]]),
        ] {
            assert!(gallery(Site::X, &bad, "42").is_none())
        }
    }
}
