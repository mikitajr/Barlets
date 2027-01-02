//! Public post APIs. Only material attached to the exact pasted post is eligible.
//! No traversal of replies, quoted posts, external cards or account timelines.
use super::{Page, net};
use serde_json::Value;

enum Post<'a> {
    Bluesky {
        actor: String,
        key: &'a str,
    },
    Mastodon {
        host: String,
        account: String,
        id: &'a str,
    },
}

// AT Protocol handles and did:web identifiers are DNS names.
fn domain(name: &str) -> bool {
    name.len() <= 253
        && name
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn post(url: &str) -> Option<Post<'_>> {
    if url.len() > 16 * 1024 || url.contains('\\') || url.chars().any(char::is_control) {
        return None;
    }
    // Drop query parameters and fragments before constructing either API URL.
    let (scheme, address) = url.trim().split(['?', '#']).next()?.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let (host, path) = address.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let path = path.strip_suffix('/').unwrap_or(path);
    match host.as_str() {
        "bsky.app" | "www.bsky.app" => {
            let (actor, key) = path.strip_prefix("profile/")?.split_once("/post/")?;
            // https://atproto.com/specs/tid
            let base32 = |c: u8| matches!(c, b'2'..=b'7' | b'a'..=b'z');
            if key.len() != 13 || !key.bytes().all(base32) || key.as_bytes()[0] > b'j' {
                return None;
            }
            let actor = actor.replace("%3A", ":").replace("%3a", ":");
            let valid = if let Some(plc) = actor.strip_prefix("did:plc:") {
                plc.len() == 24 && plc.bytes().all(base32)
            } else {
                domain(actor.strip_prefix("did:web:").unwrap_or(&actor))
            };
            valid.then(|| Post::Bluesky {
                actor: actor.to_ascii_lowercase(),
                key,
            })
        }
        // Only known Mastodon origins. Other websites use /@name/id too.
        "mastodon.social" | "mastodon.online" | "mastodon.world" | "mstdn.social"
        | "fosstodon.org" | "hachyderm.io" | "mas.to" => {
            let (account, id) = if let Some(name) = path.strip_prefix("users/") {
                name.split_once("/statuses/")?
            } else {
                path.strip_prefix('@')
                    .or_else(|| path.strip_prefix("%40"))?
                    .split_once('/')?
            };
            let account = account.replace("%40", "@");
            let name = match account.split_once('@') {
                Some((name, server)) if domain(server) => name,
                Some(_) => return None,
                None => account.as_str(),
            };
            if name.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                || !(1..=20).contains(&id.len())
                || !id.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            Some(Post::Mastodon { host, account, id })
        }
        _ => None,
    }
}

pub(super) fn endpoint(url: &str) -> Option<String> {
    Some(match post(url)? {
        Post::Bluesky { actor, key } => {
            let actor = actor.replace(':', "%3A");
            format!(
                "https://public.api.bsky.app/xrpc/app.bsky.feed.getPostThread?uri=at%3A%2F%2F{actor}%2Fapp.bsky.feed.post%2F{key}&depth=0&parentHeight=0"
            )
        }
        Post::Mastodon { host, id, .. } => format!("https://{host}/api/v1/statuses/{id}"),
    })
}

pub(super) fn quality_available(url: &str) -> bool {
    matches!(post(url), Some(Post::Bluesky { .. }))
}

pub(super) fn extract(base: &str, html_or_json: &str) -> Option<Page> {
    let source = post(base)?;
    if html_or_json.len() > 2 * 1024 * 1024 {
        return None;
    }
    let data: Value = serde_json::from_str(html_or_json).ok()?;
    if !data["error"].is_null() {
        return None;
    }
    match source {
        Post::Bluesky { actor, key } => bluesky(base, &data["thread"], &actor, key),
        Post::Mastodon { account, id, .. } => mastodon(base, &data, &account, id),
    }
}

enum Kind {
    Image,
    Audio,
    Video,
    Playlist,
}

// Current Bluesky image URLs can end in a bare CID. Only the exact public
// image CDN routes qualify for this exception to the usual suffix check.
fn sky_image(path: &str) -> bool {
    let Some((size, blob)) = path
        .strip_prefix("https://cdn.bsky.app/img/")
        .and_then(|path| path.split_once("/plain/"))
    else {
        return false;
    };
    let Some((did, cid)) = blob.split_once('/') else {
        return false;
    };
    matches!(size, "feed_fullsize" | "feed_thumbnail")
        && (did.starts_with("did:") || did.starts_with("did%3A"))
        && cid.starts_with("baf")
        && cid.len() == 59
        && cid.bytes().all(|c| matches!(c, b'2'..=b'7' | b'a'..=b'z'))
}

// API responses provide absolute URLs. Resolve through the shared downloader
// checks even for hosted thumbnails. Never synthesize a file URL from an ID.
fn link(base: &str, value: &Value, kind: Kind) -> Option<String> {
    let url = value.as_str()?;
    if !url.starts_with("https://") {
        return None;
    }
    let url = net::resolve(base, url).ok()?;
    let path = url.split('?').next()?;
    if matches!(kind, Kind::Image) && sky_image(path) {
        return Some(url);
    }
    // Older Bluesky image URLs use @jpeg instead of a dot.
    let name = path.rsplit('/').next()?;
    let suffix = name.rsplit_once(['.', '@'])?.1.to_ascii_lowercase();
    let supported = match kind {
        Kind::Image => matches!(
            suffix.as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif" | "heic" | "heif"
        ),
        Kind::Audio => matches!(
            suffix.as_str(),
            "mp3" | "ogg" | "oga" | "flac" | "m4a" | "aac" | "opus" | "wav" | "webm"
        ),
        Kind::Video => matches!(
            suffix.as_str(),
            "mp4" | "webm" | "mov" | "m4v" | "ogv" | "mkv"
        ),
        Kind::Playlist => suffix == "m3u8",
    };
    supported.then_some(url)
}

fn gallery<'a>(
    base: &str,
    title: &str,
    attachments: impl Iterator<Item = (Kind, &'a Value, &'a Value)>,
) -> Option<Page> {
    let mut items = Vec::new();
    let mut poster = None;
    for (kind, full, preview) in attachments.take(100) {
        if let Some(item) = link(base, full, kind)
            && !items.contains(&item)
        {
            if items.is_empty() {
                poster = link(base, preview, Kind::Image);
            }
            items.push(item);
        }
    }
    if items.is_empty() {
        return None;
    }
    let title: String = title
        .chars()
        .take(120)
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(Page {
        title,
        poster,
        items,
    })
}

// https://atproto.com/guides/labels
// A logged-out downloader cannot display label warnings or request consent.
// The bot label is informational. Decline other labeled content.
fn clear(labels: &Value) -> bool {
    labels.is_null()
        || labels
            .as_array()
            .is_some_and(|v| v.iter().all(|l| l["val"] == "bot"))
}

fn bluesky(base: &str, thread: &Value, actor: &str, key: &str) -> Option<Page> {
    let post = &thread["post"];
    let author = &post["author"];
    let did = author["did"].as_str()?;
    let handle = author["handle"].as_str()?;
    let record = &post["record"];
    if thread["$type"] != "app.bsky.feed.defs#threadViewPost"
        || !(actor == did || actor.eq_ignore_ascii_case(handle))
        || post["uri"].as_str()? != format!("at://{did}/app.bsky.feed.post/{key}")
        || !clear(&author["labels"])
        || !clear(&post["labels"])
        || !clear(&record["labels"]["values"])
    {
        return None;
    }
    let mut media = &post["embed"];
    if media["$type"] == "app.bsky.embed.recordWithMedia#view" {
        media = &media["media"];
    }
    let title = record["text"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(handle);
    match media["$type"].as_str()? {
        "app.bsky.embed.images#view" => {
            let images = media["images"].as_array()?;
            gallery(
                base,
                title,
                images
                    .iter()
                    .map(|img| (Kind::Image, &img["fullsize"], &img["thumb"])),
            )
        }
        "app.bsky.embed.video#view" => gallery(
            base,
            title,
            std::iter::once((Kind::Playlist, &media["playlist"], &media["thumbnail"])),
        ),
        _ => None,
    }
}

// https://docs.joinmastodon.org/methods/statuses/#get
fn mastodon(base: &str, status: &Value, account: &str, id: &str) -> Option<Page> {
    if status["id"] != id
        || !status["account"]["acct"]
            .as_str()?
            .eq_ignore_ascii_case(account)
        || status["visibility"] != "public"
        || status["sensitive"] != false
        || status["spoiler_text"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        || !status["reblog"].is_null()
    {
        return None;
    }
    let media = status["media_attachments"].as_array()?;
    // The status body is HTML. Prefer the attachment's plain-text description.
    let title = media.first()?["description"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(account);
    gallery(
        base,
        title,
        media.iter().filter_map(|m| {
            let kind = match m["type"].as_str()? {
                "image" => Kind::Image,
                "video" | "gifv" => Kind::Video,
                "audio" => Kind::Audio,
                _ => return None,
            };
            Some((kind, &m["url"], &m["preview_url"]))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SKY: &str = "https://bsky.app/profile/example.org/post/3k5nobkf2w72g";
    const TOOT: &str = "https://mastodon.social/@gallery/123";
    const JPEG: &str = "https://cdn.bsky.app/img/feed_fullsize/plain/first@jpeg";
    const THUMB: &str = "https://cdn.bsky.app/img/feed_thumbnail/plain/first@jpeg";
    const VIDEO: &str = "https://video.bsky.app/watch/did%3Aweb%3Aexample.org/video/playlist.m3u8";

    fn sky(embed: Value) -> Value {
        json!({"thread": {
            "$type": "app.bsky.feed.defs#threadViewPost",
            "post": {
                "uri":"at://did:web:example.org/app.bsky.feed.post/3k5nobkf2w72g",
                "author":{"handle":"example.org","did":"did:web:example.org"},
                "record":{"text":"  First\n  photo  "},
                "embed":embed
            },
            "replies":[{"post":{"embed":{"images":[{"fullsize":JPEG}]}}}]
        }})
    }

    fn toot() -> Value {
        json!({"id":"123", "visibility":"public", "sensitive":false, "spoiler_text":"",
        "account":{"acct":"gallery"}, "content":"<p>Not a filename</p>",
        "media_attachments":[
            {"type":"image","url":"https://files.mastodon.social/photo.jpg",
             "description":"Still life","preview_url":"https://files.mastodon.social/small.jpg"},
            {"type":"gifv","url":"https://files.mastodon.social/motion.mp4"},
            {"type":"audio","url":"https://files.mastodon.social/clip.mp3"},
            {"type":"video","url":null,"remote_url":"https://outside.example/test.mp4"}
        ]})
    }

    #[test]
    fn only_known_public_post_urls_map_to_apis() {
        let api = endpoint(&format!("{SKY}/?ref=discard#fragment")).unwrap();
        assert_eq!(
            api,
            "https://public.api.bsky.app/xrpc/app.bsky.feed.getPostThread?uri=at%3A%2F%2Fexample.org%2Fapp.bsky.feed.post%2F3k5nobkf2w72g&depth=0&parentHeight=0"
        );
        assert!(
            endpoint(&SKY.replace("example.org", "did:plc:ewvi7nxzyoun6zhxrhs64oiz"))
                .unwrap()
                .contains("did%3Aplc%3A")
        );
        for page in [
            TOOT,
            "https://mastodon.social/%40gallery/123?ref=unused",
            "https://mastodon.social/users/gallery/statuses/123",
        ] {
            assert_eq!(
                endpoint(page).unwrap(),
                "https://mastodon.social/api/v1/statuses/123"
            );
        }
        for bad in [
            "https://bsky.app/profile/example.org",
            "https://bsky.app.evil.test/profile/example.org/post/3k5nobkf2w72g",
            "https://bsky.app/profile/foo%3Fbar/post/3k5nobkf2w72g",
            "https://bsky.app/profile/example.org/post/3k5nobkf2w72g/extra",
            "https://bsky.app/profile/example.org/post/3k5nobkf2w72g&depth=5",
            "https://user@mastodon.social/@gallery/123",
            "https://unknown.example/@gallery/123",
            "https://mastodon.social/@gallery/abc",
            "https://mastodon.social/@gallery/123/boosts",
        ] {
            assert!(endpoint(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn sky_keeps_only_the_selected_posts_own_gallery_in_order() {
        let other = "https://cdn.bsky.app/img/feed_fullsize/plain/second@jpeg";
        let value = sky(json!({"$type":"app.bsky.embed.recordWithMedia#view",
            "record":{"embed":{"playlist":VIDEO}},
            "media":{"$type":"app.bsky.embed.images#view",
            "images":[{"thumb":THUMB, "fullsize":JPEG},{"fullsize":other},{"fullsize":JPEG}]}}));
        let page = extract(SKY, &value.to_string()).unwrap();
        assert_eq!(page.items, [JPEG, other]);
        assert_eq!(page.poster.as_deref(), Some(THUMB));
        assert_eq!(page.title, "First photo");
        let quote = sky(json!({"$type":"app.bsky.embed.record#view","images":[{"fullsize":JPEG}]}));
        assert!(extract(SKY, &quote.to_string()).is_none());
    }

    #[test]
    fn sky_cdn_can_return_a_bare_content_id_for_both_image_sizes() {
        let full = format!(
            "https://cdn.bsky.app/img/feed_fullsize/plain/did:web:example.org/baf{}",
            "a".repeat(56)
        );
        let thumb = full.replace("feed_fullsize", "feed_thumbnail");
        let data = sky(json!({"$type":"app.bsky.embed.images#view",
            "images":[{"fullsize":full, "thumb":thumb}]}));
        let page = extract(SKY, &data.to_string()).unwrap();
        assert_eq!(page.items, [full]);
        assert_eq!(page.poster, Some(thumb));
        assert!(
            extract(
                SKY,
                &data
                    .to_string()
                    .replace("cdn.bsky.app", "elsewhere.example")
            )
            .is_none()
        );
    }

    #[test]
    fn sky_video_respects_identity_and_labels() {
        let value = sky(json!({"$type":"app.bsky.embed.video#view","playlist":VIDEO,
            "thumbnail":"https://video.bsky.app/watch/post/thumbnail.jpg"}));
        let did = SKY.replace("example.org", "did%3Aweb%3Aexample.org");
        let page = extract(&did, &value.to_string()).unwrap();
        assert_eq!(page.items, [VIDEO]);
        assert!(page.poster.unwrap().ends_with("thumbnail.jpg"));
        assert!(extract(&SKY.replace("example.org", "other.org"), &value.to_string()).is_none());
        assert!(extract(&SKY.replace("72g", "72h"), &value.to_string()).is_none());
        for path in ["/thread/post/author", "/thread/post"] {
            let mut hidden = value.clone();
            hidden.pointer_mut(path).unwrap()["labels"] = json!([{"val":"!no-unauthenticated"}]);
            assert!(extract(SKY, &hidden.to_string()).is_none());
        }
        let mut hidden = value;
        hidden["thread"]["post"]["record"]["labels"] = json!({"values":[{"val":"!hide"}]});
        assert!(extract(SKY, &hidden.to_string()).is_none());
    }

    #[test]
    fn mastodon_uses_ready_public_attachments_only() {
        let value = toot();
        let page = extract(TOOT, &value.to_string()).unwrap();
        assert_eq!(page.title, "Still life");
        assert_eq!(
            page.items,
            [
                "https://files.mastodon.social/photo.jpg",
                "https://files.mastodon.social/motion.mp4",
                "https://files.mastodon.social/clip.mp3"
            ]
        );
        assert!(page.poster.unwrap().ends_with("/small.jpg"));
        for (k, v) in [
            ("id", json!("456")),
            ("account", json!({"acct":"unrelated"})),
            ("sensitive", json!(true)),
            ("spoiler_text", json!("warning")),
            ("visibility", json!("private")),
            ("visibility", json!("direct")),
            ("visibility", json!("unlisted")),
            ("visibility", Value::Null),
            ("media_attachments", json!([])),
            (
                "media_attachments",
                json!([{"type":"image","url":"file:///local.jpg"}]),
            ),
            (
                "media_attachments",
                json!([{"type":"image","url":"https://example.org@bad.example/file"}]),
            ),
        ] {
            let mut changed = value.clone();
            changed[k] = v;
            assert!(extract(TOOT, &changed.to_string()).is_none(), "{k}");
        }
    }

    #[test]
    fn attachments_must_match_their_declared_media_type() {
        let mut data = toot();
        for bad in [
            "https://files.mastodon.social/image.jpg.exe",
            "https://files.mastodon.social/image.svg",
            "https://files.mastodon.social/image.mp3",
            "https://files.mastodon.social/page?as=.jpg",
        ] {
            data["media_attachments"] = json!([{"type":"image","url":bad}]);
            assert!(extract(TOOT, &data.to_string()).is_none(), "{bad}");
        }
        data["media_attachments"] = json!([{"type":"video",
            "url":"https://files.mastodon.social/clip.mp4?quality=hd",
            "preview_url":"https://files.mastodon.social/track.mp3"}]);
        let page = extract(TOOT, &data.to_string()).unwrap();
        assert!(page.poster.is_none());
        assert!(page.items[0].ends_with(".mp4?quality=hd"));
    }

    #[test]
    fn responses_and_collections_are_bounded() {
        let mut data = toot();
        data["media_attachments"]=Value::Array((0..110).map(|i|
            json!({"type":"image","url":format!("https://files.mastodon.social/{i}.jpg")})
        ).collect());
        let page = extract(TOOT, &data.to_string()).unwrap();
        assert_eq!(page.items.len(), 100);
        assert!(page.items[99].ends_with("99.jpg"));
        data["error"] = json!("blocked");
        assert!(extract(TOOT, &data.to_string()).is_none());
        let large = format!("{}{}", toot(), " ".repeat(2 * 1024 * 1024));
        assert!(extract(TOOT, &large).is_none());
    }

    #[test]
    fn malformed_responses_are_never_a_gallery() {
        for text in [
            "",
            "not json",
            "[]",
            "{}",
            r#"{"thread":{"$type":"app.bsky.feed.defs#blockedPost"}}"#,
        ] {
            assert!(extract(SKY, text).is_none());
            assert!(extract(TOOT, text).is_none());
        }
    }
}
