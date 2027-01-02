//! Public, anonymous media pages. No network I/O or client state here.
use super::{Page, Quality, net};
use serde_json::Value;
use std::fmt::Write;

enum Service<'a> {
    Archive(&'a str),
    Commons,
    Nasa(&'a str),
    PeerTube(&'a str),
}

fn service(url: &str) -> Option<Service<'_>> {
    let url = url.split(['?', '#']).next()?.strip_prefix("https://")?;
    let (host, path) = url.split_once('/')?;
    let path = path.strip_suffix('/').unwrap_or(path);
    if matches!(host, "commons.wikimedia.org" | "commons.m.wikimedia.org")
        && (path.starts_with("wiki/File:")
            || path.starts_with("wiki/File%3A")
            || path.starts_with("wiki/File%3a"))
    {
        return Some(Service::Commons);
    }
    let (route, id) = path.rsplit_once('/')?;
    if !(1..=128).contains(&id.len())
        || !id.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return None;
    }
    match (host, route) {
        ("archive.org" | "www.archive.org", "details" | "metadata") => Some(Service::Archive(id)),
        ("images.nasa.gov", "details") | ("images-api.nasa.gov", "asset") => {
            Some(Service::Nasa(id))
        }
        // PeerTube is federated. Only recognize an exact video UUID route
        // on the supplied host. net::resolve enforces the network rules.
        (_, "w" | "videos/watch" | "api/v1/videos")
            if peer_id(id)
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                && host
                    .rsplit_once('.')?
                    .1
                    .starts_with(|c: char| c.is_ascii_alphabetic()) =>
        {
            Some(Service::PeerTube(id))
        }
        _ => None,
    }
}

fn peer_id(id: &str) -> bool {
    (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        || (id.len() == 36
            && id.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            }))
}

/// One anonymous metadata request replaces the HTML request. Do not retry
/// restricted, absent or malformed API results as generic pages.
pub(super) fn endpoint(url: &str) -> Option<String> {
    let path = match service(url)? {
        Service::Commons => return None,
        Service::Archive(id) => format!("https://archive.org/metadata/{id}"),
        Service::Nasa(id) => format!("https://images-api.nasa.gov/asset/{id}"),
        Service::PeerTube(id) => format!("/api/v1/videos/{id}"),
    };
    net::resolve(url, &path).ok()
}

pub(super) fn quality_available(url: &str) -> bool {
    matches!(service(url), Some(Service::PeerTube(_)))
}

#[cfg(test)]
pub(super) fn extract(base: &str, html: &str) -> Option<Page> {
    extract_with_quality(base, html, Quality::default())
}

pub(super) fn extract_with_quality(base: &str, html: &str, quality: Quality) -> Option<Page> {
    if html.len() > 2 * 1024 * 1024 {
        return None;
    }
    let site = service(base)?;
    if matches!(site, Service::Commons) {
        return commons(base, html);
    }
    let data: Value = serde_json::from_str(html).ok()?;
    if !data["error"].is_null() {
        return None;
    }
    match site {
        Service::Archive(id) => archive(base, id, &data),
        Service::Nasa(id) => nasa(base, id, &data),
        Service::PeerTube(id) => peertube(base, id, &data, quality),
        Service::Commons => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Image,
    Audio,
    Video,
}

fn kind(name: &str) -> Option<Kind> {
    let ext = name.rsplit_once('.')?.1;
    if ext.len() > 5 {
        return None;
    }
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif" | "heic" | "heif" | "bmp" | "tif"
        | "tiff" => Some(Kind::Image),
        "mp4" | "webm" | "mov" | "m4v" | "mkv" | "avi" | "mpeg" | "mpg" | "ogv" | "ts" => {
            Some(Kind::Video)
        }
        "mp3" | "m4a" | "flac" | "aac" | "wav" | "ogg" | "oga" | "opus" | "weba" => {
            Some(Kind::Audio)
        }
        _ => None,
    }
}

fn title(text: &Value, fallback: &str) -> String {
    text.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

// Only inspect the fixed, quoted attributes emitted by the Commons template.
fn wiki_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let text = tag.split_once(key)?.1.trim_start();
    let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    Some(text[1..].split_once(quote)?.0)
}

// Wikimedia's file page has a separate fullMedia block for the original
// download. The preview and file history can contain many other sizes.
fn commons(base: &str, html: &str) -> Option<Page> {
    let panel = |key| {
        let (_, tail) = html.split_once(key)?;
        tail.split_once("</div>").map(|(content, _)| content)
    };
    let preview = panel("class=\"fullImageLink\"").or_else(|| panel("class='fullImageLink'"));
    let media = panel("class=\"fullMedia\"")
        .or_else(|| panel("class='fullMedia'"))
        .or(preview)?;
    let anchor = media.split_once("<a")?.1.split_once('>')?.0;
    let link = |raw: &str| {
        let href = raw.split(['?', '#']).next()?.replace("&amp;", "&");
        net::resolve(base, &href).ok()
    };
    let original = link(wiki_attr(anchor, " href=")?)?;
    let path = original.strip_prefix("https://upload.wikimedia.org/wikipedia/commons/")?;
    let (a, rest) = path.split_once('/')?;
    let (ab, file) = rest.split_once('/')?;
    if a.len() != 1
        || ab.len() != 2
        || !ab.starts_with(a)
        || !ab.bytes().all(|b| b.is_ascii_hexdigit())
        || file.contains('/')
    {
        return None;
    }
    kind(file)?;
    let poster = preview.and_then(|html| {
        let raw = wiki_attr(html, " poster=").or_else(|| wiki_attr(html, " src="))?;
        let url = link(raw)?;
        let tail = url
            .strip_prefix("https://thumb.wikimedia.org/wikipedia/commons/thumb/")
            .or_else(|| url.strip_prefix("https://upload.wikimedia.org/wikipedia/commons/thumb/"))?
            .strip_prefix(path)?
            .strip_prefix('/')?;
        (!tail.contains('/') && kind(tail) == Some(Kind::Image)).then_some(url)
    });
    let title = wiki_attr(anchor, " title=")
        .unwrap_or(file)
        .replace("&amp;", "&")
        .replace('_', " ");
    Some(Page {
        title: title
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect(),
        poster,
        items: vec![original],
    })
}

fn restricted(v: &Value) -> bool {
    [
        "access-restricted-item",
        "access-restricted",
        "private",
        "is_dark",
        "no-download",
    ]
    .iter()
    .any(|key| {
        let flag = &v[*key];
        !flag.is_null() && flag != false && flag != 0 && flag != "false" && flag != "0"
    })
}

// Archive filenames are raw UTF-8. Encode once, including literal '%',
// while keeping nested album folders and rejecting traversal.
fn archive_link(base: &str, id: &str, name: &str) -> Option<String> {
    if name.len() > 2048
        || name.contains('\\')
        || name.chars().any(char::is_control)
        || name.split('/').any(|s| matches!(s, "" | "." | ".."))
    {
        return None;
    }
    let mut url = format!("https://archive.org/download/{id}/");
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            url.push(b as char);
        } else {
            write!(url, "%{b:02X}").ok()?;
        }
    }
    net::resolve(base, &url).ok()
}

fn archive(base: &str, id: &str, data: &Value) -> Option<Page> {
    let meta = &data["metadata"];
    if meta["identifier"] != id || restricted(data) || restricted(meta) {
        return None;
    }
    let media = match meta["mediatype"].as_str()? {
        "movies" => Kind::Video,
        "audio" | "etree" => Kind::Audio,
        "image" => Kind::Image,
        _ => return None,
    };
    let mut items = Vec::new();
    let mut poster = None;
    for file in data["files"].as_array()? {
        let Some(name) = file["name"].as_str() else {
            continue;
        };
        if restricted(file) {
            continue;
        }
        if name == "__ia_thumb.jpg" {
            poster = archive_link(base, id, name);
        } else if items.len() < 100
            && file["source"] == "original"
            && kind(name) == Some(media)
            && !matches!(
                file["format"].as_str(),
                Some("Item Tile" | "JPEG Thumb" | "Thumbnail")
            )
            && let Some(url) = archive_link(base, id, name)
            && !items.contains(&url)
        {
            items.push(url);
        }
    }
    (!items.is_empty()).then(|| Page {
        title: title(&meta["title"], id),
        poster,
        items,
    })
}

fn peertube(base: &str, id: &str, data: &Value, quality: Quality) -> Option<Page> {
    if (data["shortUUID"] != id && data["uuid"] != id)
        || data["privacy"]["id"] != 1
        || data["downloadEnabled"] != true
        || data["isLive"] != false
        || data["blacklisted"] == true
        || (!data["state"].is_null() && data["state"]["id"] != 1)
    {
        return None;
    }
    let link = |raw: &Value, media| {
        let url = raw.as_str()?;
        if url.len() > 8192 || url.contains(['?', '#']) || kind(url) != Some(media) {
            return None;
        }
        net::resolve(base, url).ok()
    };
    // Streaming manifests may advertise complete, downloadable MP4s.
    // Never combine separate audio/video tracks or use a torrent.
    let video = std::iter::once(data)
        .chain(data["streamingPlaylists"].as_array().into_iter().flatten())
        .flat_map(|group| group["files"].as_array().into_iter().flatten())
        .filter(|f| f["hasAudio"] != false && f["hasVideo"] != false)
        .filter_map(|f| {
            let url = link(&f["fileDownloadUrl"], Kind::Video)?;
            let height = f["resolution"]["id"].as_u64()?;
            let height = u32::try_from(height).ok().filter(|h| *h > 0)?;
            quality
                .rank(Some(height), f["size"].as_u64().unwrap_or(0))
                .map(|rank| (rank, url))
        })
        .max_by_key(|(rank, _)| *rank)?
        .1;
    Some(Page {
        title: title(&data["name"], id),
        poster: link(&data["previewPath"], Kind::Image)
            .or_else(|| link(&data["thumbnailPath"], Kind::Image)),
        items: vec![video],
    })
}

fn nasa(base: &str, id: &str, data: &Value) -> Option<Page> {
    let mut poster = None;
    let mut best = None;
    let mut rank = 0;
    for item in data["collection"]["items"].as_array()? {
        // Some NASA manifests still contain http links to this HTTPS CDN.
        let Some(path) = item["href"].as_str().and_then(|href| {
            href.strip_prefix("https://images-assets.nasa.gov/")
                .or_else(|| href.strip_prefix("http://images-assets.nasa.gov/"))
        }) else {
            continue;
        };
        let Some((folder, rest)) = path.split_once('/') else {
            continue;
        };
        let Some((asset, file)) = rest.split_once('/') else {
            continue;
        };
        if asset != id || file.contains(['/', '?', '#']) {
            continue;
        }
        let Some((size, _)) = file
            .strip_prefix(id)
            .and_then(|v| v.strip_prefix('~'))
            .and_then(|v| v.split_once('.'))
        else {
            continue;
        };
        let Some(media) = kind(file) else { continue };
        let url = || net::resolve(base, &format!("https://images-assets.nasa.gov/{path}")).ok();
        if size == "thumb" && media == Kind::Image {
            poster = url();
            continue;
        }
        if !matches!(
            (folder, media),
            ("image", Kind::Image) | ("video", Kind::Video) | ("audio", Kind::Audio)
        ) {
            continue;
        }
        let score = match size {
            "orig" => 5,
            "large" => 4,
            "medium" => 3,
            "small" => 2,
            "mobile" => 1,
            _ => continue,
        };
        if score > rank
            && let Some(link) = url()
        {
            best = Some(link);
            rank = score;
        }
    }
    Some(Page {
        title: id.into(),
        poster,
        items: vec![best?],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ARCHIVE: &str = "https://archive.org/details/Album_2";
    const PEER: &str = "https://framatube.org/w/kkGMgK9ZtnKfYAgnEtQxbv";
    const NASA: &str = "https://images.nasa.gov/details/as11-40-5874";
    const WIKI: &str = "https://commons.wikimedia.org/wiki/File:Example.jpg";

    #[test]
    fn public_routes_are_precise_and_never_forward_queries() {
        assert_eq!(
            endpoint(&format!("{ARCHIVE}/?view=grid#file")).unwrap(),
            "https://archive.org/metadata/Album_2"
        );
        assert_eq!(
            endpoint(NASA).unwrap(),
            "https://images-api.nasa.gov/asset/as11-40-5874"
        );
        assert_eq!(
            endpoint(PEER).unwrap(),
            "https://framatube.org/api/v1/videos/kkGMgK9ZtnKfYAgnEtQxbv"
        );
        assert_eq!(
            endpoint("https://video.example.org/videos/watch/9c9de5e8-0a1e-484a-b099-e80766180a6d")
                .unwrap(),
            "https://video.example.org/api/v1/videos/9c9de5e8-0a1e-484a-b099-e80766180a6d"
        );
        for bad in [
            WIKI,
            "https://archive.org.example.org/details/album",
            "https://archive.org/details/../other",
            "https://archive.org/details/a%2Fb",
            "https://framatube.org/w/not-a-video",
            "https://127.0.0.1/w/kkGMgK9ZtnKfYAgnEtQxbv",
            "https://someone@framatube.org/w/kkGMgK9ZtnKfYAgnEtQxbv",
            "https://images.nasa.gov/details/thing/video",
        ] {
            assert!(endpoint(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn commons_uses_the_canonical_original_not_the_preview_or_external_links() {
        let body = r#"<meta property="og:image" content="https://example.org/thumbnail.jpg">
        <div class="fullImageLink" id="file"><img src="https://upload.wikimedia.org/wikipedia/commons/thumb/a/a9/Example.jpg/120px-Example.jpg"></div>
        <div class='fullMedia'><bdi dir='ltr'><a class='internal' href='https://upload.wikimedia.org/wikipedia/commons/a/a9/Example.jpg?utm_source=commons&amp;utm_content=original'>Original</a></bdi></div>"#;
        let page = extract(WIKI, body).unwrap();
        assert_eq!(
            page.items,
            ["https://upload.wikimedia.org/wikipedia/commons/a/a9/Example.jpg"]
        );
        assert_eq!(page.title, "Example.jpg");
        assert!(
            page.poster
                .as_deref()
                .is_some_and(|s| s.ends_with("120px-Example.jpg"))
        );
        assert!(extract("https://example.org/wiki/File:Example.jpg", body).is_none());
        assert!(
            extract(
                WIKI,
                &body.replace("upload.wikimedia.org", "other.example.org")
            )
            .is_none()
        );
        assert!(extract(WIKI, &body.replace(".jpg", ".svg")).is_none());
    }

    #[test]
    fn commons_video_preview_must_belong_to_the_original() {
        let body = r#"<div class="fullImageLink"><video poster="https://thumb.wikimedia.org/wikipedia/commons/thumb/8/8f/Example.webm/960px-Example.webm.jpg?_=123"></video></div>
            <div class="fullMedia"><a data-href="https://example.org/fake.mp4" href="//upload.wikimedia.org/wikipedia/commons/8/8f/Example.webm">Original</a></div>"#;
        let base = "https://commons.wikimedia.org/wiki/File%3AExample.webm";
        let page = extract(base, body).unwrap();
        assert_eq!(
            page.items,
            ["https://upload.wikimedia.org/wikipedia/commons/8/8f/Example.webm"]
        );
        assert_eq!(
            page.poster.as_deref(),
            Some(
                "https://thumb.wikimedia.org/wikipedia/commons/thumb/8/8f/Example.webm/960px-Example.webm.jpg"
            )
        );
        assert!(
            extract(base, &body.replace("thumb/8/8f", "thumb/7/70"))
                .unwrap()
                .poster
                .is_none()
        );
    }

    #[test]
    fn nasa_movie_skips_stills_and_other_metadata() {
        let body = json!({"collection":{"items":[
            {"href":"http://images-assets.nasa.gov/video/as11-40-5874/as11-40-5874~orig.jpg"},
            {"href":"https://images-assets.nasa.gov/video/as11-40-5874/as11-40-5874~large.mp4"},
            {"href":"https://images-assets.nasa.gov/video/as11-40-5874/as11-40-5874~orig.mp4?redirect=movie.mp4"}
        ]}}).to_string();
        let page = extract(NASA, &body).unwrap();
        assert_eq!(
            page.items,
            ["https://images-assets.nasa.gov/video/as11-40-5874/as11-40-5874~large.mp4"]
        );
    }

    #[test]
    fn archive_respects_restrictions_and_selects_unique_originals_only() {
        let mut data = json!({"metadata":{"identifier":"Album_2","title":"Album","mediatype":"image"},"files":[
            {"source":"original","name":"__ia_thumb.jpg","format":"Item Tile"},
            {"source":"original","name":"Series/été #1.png"},
            {"source":"original","name":"Series/été #1.png"},
            {"source":"original","name":"a.jpg","private":"true"},
            {"source":"original","name":"b.jpg","access-restricted-item":true},
            {"source":"original","name":"../c.jpg"},
            {"source":"derivative","name":"small.jpg"},
            {"source":"original","name":"script.svg"},
            {"source":"original","name":"fake.jpg.exe"}
        ]});
        let page = extract(&endpoint(ARCHIVE).unwrap(), &data.to_string()).unwrap();
        assert_eq!(
            page.items,
            ["https://archive.org/download/Album_2/Series/%C3%A9t%C3%A9%20%231.png"]
        );
        assert_eq!(
            page.poster.as_deref(),
            Some("https://archive.org/download/Album_2/__ia_thumb.jpg")
        );
        data["metadata"]["access-restricted-item"] = json!("true");
        assert!(extract(ARCHIVE, &data.to_string()).is_none());
    }

    #[test]
    fn archive_bounds_albums_and_checks_the_identifier() {
        let files = (0..120)
            .map(|i| json!({"source":"original","name":format!("{i}.mp3")}))
            .collect::<Vec<_>>();
        let data = json!({"metadata":{"identifier":"Album_2","mediatype":"audio"},"files":files});
        let page = extract(ARCHIVE, &data.to_string()).unwrap();
        assert_eq!(page.items.len(), 100);
        assert!(page.items[99].ends_with("/99.mp3"));
        assert!(extract("https://archive.org/details/other", &data.to_string()).is_none());
    }

    #[test]
    fn peertube_requires_public_download_permission_and_prefers_complete_video() {
        let mut data = json!({"name":"Film","shortUUID":"kkGMgK9ZtnKfYAgnEtQxbv",
        "privacy":{"id":1},"downloadEnabled":true,"isLive":false,"previewPath":"/cover.jpg",
        "files":[{"fileDownloadUrl":"https://framatube.org/download/360.mp4","resolution":{"id":360}}],
        "streamingPlaylists":[{"files":[
            {"hasAudio":true,"hasVideo":true,"resolution":{"id":1080},"fileDownloadUrl":"https://framatube.org/download/1080.mp4"},
            {"hasAudio":false,"resolution":{"id":2160},"fileDownloadUrl":"https://framatube.org/download/2160.mp4"},
            {"resolution":{"id":4320},"fileDownloadUrl":"https://framatube.org/download/bad.exe"}
        ]}]});
        let page = extract(PEER, &data.to_string()).unwrap();
        assert_eq!(page.items, ["https://framatube.org/download/1080.mp4"]);
        assert_eq!(
            extract_with_quality(PEER, &data.to_string(), Quality::Hd)
                .unwrap()
                .items,
            ["https://framatube.org/download/360.mp4"]
        );
        data["streamingPlaylists"][0]["files"][1]["hasAudio"] = json!(true);
        assert_eq!(
            extract_with_quality(PEER, &data.to_string(), Quality::Best)
                .unwrap()
                .items,
            ["https://framatube.org/download/2160.mp4"]
        );
        assert_eq!(
            extract(PEER, &data.to_string()).unwrap().items,
            ["https://framatube.org/download/1080.mp4"]
        );
        assert_eq!(
            page.poster.as_deref(),
            Some("https://framatube.org/cover.jpg")
        );
        for (field, value) in [
            ("downloadEnabled", json!(false)),
            ("downloadEnabled", Value::Null),
            ("privacy", json!({"id":2})),
            ("blacklisted", json!(true)),
            ("isLive", json!(true)),
            ("shortUUID", json!("different")),
        ] {
            let old = data[field].take();
            data[field] = value;
            assert!(extract(PEER, &data.to_string()).is_none(), "{field}");
            data[field] = old;
        }
    }

    #[test]
    fn nasa_manifest_chooses_one_full_asset_and_upgrades_only_the_official_cdn() {
        let body = json!({"collection":{"items":[
            {"href":"http://images-assets.nasa.gov/image/as11-40-5874/as11-40-5874~large.jpg"},
            {"href":"http://images-assets.nasa.gov/image/as11-40-5874/as11-40-5874~orig.jpg"},
            {"href":"http://images-assets.nasa.gov/image/as11-40-5874/as11-40-5874~thumb.jpg"},
            {"href":"https://other.example.org/image/as11-40-5874/as11-40-5874~orig.jpg"}
        ]}})
        .to_string();
        let page = extract(NASA, &body).unwrap();
        assert_eq!(
            page.items,
            ["https://images-assets.nasa.gov/image/as11-40-5874/as11-40-5874~orig.jpg"]
        );
        assert!(page.poster.unwrap().ends_with("~thumb.jpg"));
        assert!(extract(NASA, &body.replace("as11-40-5874", "other")).is_none());
    }
}
