//! Single public picture pages. A social preview alone grants no permission.
//! Never inspect login state, player scripts, recommendations or private feeds.
use super::{
    Page, net,
    page::{attr, next_tag, raw_text, unescape},
};
use serde::Deserialize;

const MET_API: &str = "https://collectionapi.metmuseum.org/public/collection/v1/objects/";
const MAX_ITEMS: usize = 100;

#[derive(Clone, Copy, PartialEq)]
enum Source<'a> {
    Pin(&'a str),
    Imgur(&'a str),
    Met(u32),
}

fn pinterest(host: &str) -> bool {
    matches!(
        host.strip_prefix("www.").unwrap_or(host),
        "pinterest.com"
            | "pinterest.co.uk"
            | "pinterest.ca"
            | "pinterest.com.au"
            | "pinterest.fr"
            | "pinterest.de"
            | "pinterest.es"
            | "pinterest.it"
            | "pinterest.jp"
    ) || host
        .strip_suffix(".pinterest.com")
        .is_some_and(|locale| locale.len() == 2 && locale.bytes().all(|b| b.is_ascii_lowercase()))
}

fn imgur(host: &str) -> bool {
    matches!(host, "imgur.com" | "www.imgur.com" | "m.imgur.com")
}

// Keep unsupported routes on these hosts out of the generic gallery parser.
pub(super) fn recognizes(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default();
    pinterest(host)
        || imgur(host)
        || host == "pin.it"
        || matches!(source(url), Some(Source::Met(_)))
}

fn source(url: &str) -> Option<Source<'_>> {
    if url.len() > 16 * 1024 || url.contains('\\') || url.chars().any(char::is_control) {
        return None;
    }
    let url = url.split(['?', '#']).next()?.strip_prefix("https://")?;
    let (host, path) = url.split_once('/')?;
    let path = path.strip_suffix('/').unwrap_or(path);
    if pinterest(host) {
        let slug = path.strip_prefix("pin/")?;
        let id = slug.rsplit_once("--").map_or(slug, |(_, id)| id);
        return (!slug.contains('/')
            && (1..=20).contains(&id.len())
            && !id.starts_with('0')
            && id.bytes().all(|b| b.is_ascii_digit()))
        .then_some(Source::Pin(id));
    }
    if imgur(host) {
        let slug = path
            .strip_prefix("gallery/")
            .or_else(|| path.strip_prefix("a/"));
        let id = slug.map_or(path, |s| s.rsplit_once('-').map_or(s, |(_, id)| id));
        return (slug.is_none_or(|s| !s.contains('/'))
            && matches!(id.len(), 5 | 7)
            && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then_some(Source::Imgur(id));
    }
    let id = match host {
        "www.metmuseum.org" | "metmuseum.org" => path.strip_prefix("art/collection/search/")?,
        "collectionapi.metmuseum.org" => path.strip_prefix("public/collection/v1/objects/")?,
        _ => return None,
    };
    (!id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()))
        .then_some(Source::Met(id.parse().ok()?))
}

// The Met documents a keyless, object-specific Open Access API at
// https://metmuseum.github.io/ . Never query its search or collection endpoints.
pub(super) fn endpoint(url: &str) -> Option<String> {
    let Source::Met(id) = source(url)? else {
        return None;
    };
    Some(format!("{MET_API}{id}"))
}

fn make_page(title: &str, items: Vec<String>) -> Option<Page> {
    (!items.is_empty()).then(|| Page {
        title: title
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect(),
        poster: None,
        items,
    })
}

fn museum(base: &str, id: u32, json: &str) -> Option<Page> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Object {
        #[serde(rename = "objectID")]
        id: u32,
        is_public_domain: bool,
        title: String,
        primary_image: String,
        #[serde(default)]
        additional_images: Vec<String>,
    }
    let record: Object = serde_json::from_str(json).ok()?;
    if record.id != id || !record.is_public_domain || record.additional_images.len() >= MAX_ITEMS {
        return None;
    }
    let mut items = Vec::new();
    for image in std::iter::once(record.primary_image).chain(record.additional_images) {
        let path = image.strip_prefix("https://images.metmuseum.org/CRDImages/")?;
        let (department, file) = path.split_once("/original/")?;
        if department.is_empty()
            || !department.bytes().all(|b| b.is_ascii_alphanumeric())
            || file.contains(['/', '?', '#'])
            || file.to_ascii_lowercase().contains("%2f")
            || !file.to_ascii_lowercase().ends_with(".jpg")
            || net::resolve(base, &image).ok()? != image
        {
            return None;
        }
        if !items.contains(&image) {
            items.push(image);
        }
    }
    make_page(&record.title, items)
}

fn image_url(base: &str, source: Source<'_>, raw: &str) -> Option<String> {
    if raw.len() > 8192 {
        return None;
    }
    let url = unescape(raw);
    let path = url.split('?').next()?;
    let (name, ext) = path.rsplit_once('.')?;
    if !matches!(ext, "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif") {
        return None;
    }
    match source {
        Source::Pin(_) => {
            let hash = name.strip_prefix("https://i.pinimg.com/originals/")?;
            let (folders, key) = hash.rsplit_once('/')?;
            if key.len() != 32
                || !key.bytes().all(|b| b.is_ascii_hexdigit())
                || folders != format!("{}/{}/{}", &key[..2], &key[2..4], &key[4..6])
            {
                return None;
            }
        }
        Source::Imgur(_) => {
            let key = name.strip_prefix("https://i.imgur.com/")?;
            if !matches!(key.len(), 5 | 7) || !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
        }
        Source::Met(_) => return None,
    }
    (net::resolve(base, &url).ok()? == url).then_some(url)
}

fn canonical(post: Source<'_>, raw: &str) -> bool {
    let url = unescape(raw);
    // An Imgur link can also point to a hidden post. Only accept a public
    // gallery permalink, even when the pasted address was the short form.
    source(&url) == Some(post)
        && (!matches!(post, Source::Imgur(_))
            || url
                .strip_prefix("https://")
                .and_then(|s| s.split_once('/'))
                .is_some_and(|(_, path)| path.starts_with("gallery/")))
}

fn blocked(attrs: &str) -> bool {
    [
        "data-protected",
        "data-private",
        "data-download-disabled",
        "data-login-required",
        "data-promoted",
        "data-ad",
    ]
    .iter()
    .any(|key| attr(attrs, key).is_some_and(|v| !v.eq_ignore_ascii_case("false")))
}

fn restricted(key: &str, value: &str) -> bool {
    match key {
        "twitter:card" => value.eq_ignore_ascii_case("player"),
        "pin:media" | "pin:media_type" => value.eq_ignore_ascii_case("video"),
        "robots" => value
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .any(|token| {
                matches!(
                    token.to_ascii_lowercase().as_str(),
                    "noindex" | "noimageindex" | "none"
                )
            }),
        _ => [
            "og:video",
            "og:audio",
            "twitter:player",
            "og:restrictions",
            "video:",
        ]
        .iter()
        .any(|prefix| key.starts_with(prefix)),
    }
}

fn disabled(attrs: &str) -> bool {
    ["disabled", "hidden", "inert"]
        .iter()
        .any(|k| attr(attrs, k).is_some())
        || ["aria-disabled", "aria-hidden", "data-disabled"]
            .iter()
            .any(|k| attr(attrs, k).is_some_and(|s| !s.eq_ignore_ascii_case("false")))
        || attr(attrs, "rel").is_some_and(|s| {
            s.split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("sponsored"))
        })
        || attr(attrs, "style").is_some_and(|s| {
            let css = s
                .split_ascii_whitespace()
                .collect::<String>()
                .to_ascii_lowercase();
            css.contains("display:none") || css.contains("visibility:hidden")
        })
}

// Match a publisher-provided <a download> to the post's own Open Graph image.
// Reject ambiguous or incomplete albums, including extra download buttons,
// covers without actions, and video posters. Never promote resized CDN paths.
pub(super) fn extract(url: &str, mut html: &str) -> Option<Page> {
    if html.len() > 2 * 1024 * 1024 {
        return None;
    }
    let post = source(url)?;
    if let Source::Met(id) = post {
        return museum(url, id, html);
    }
    let mut matched = false;
    let mut classified = false;
    let mut metadata_images = 0;
    let mut title = String::new();
    let mut declared = Vec::new();
    let mut downloads = Vec::new();
    while let Some((tag, attrs)) = next_tag(&mut html) {
        if matches!(
            tag.as_str(),
            "script" | "style" | "template" | "title" | "textarea" | "noscript"
        ) {
            raw_text(&mut html, &tag)?;
            continue;
        }
        if blocked(attrs) {
            return None;
        }
        match tag.as_str() {
            "video" | "audio" | "iframe" | "embed" | "object" => return None,
            "input" if attr(attrs, "type").is_some_and(|s| s.eq_ignore_ascii_case("password")) => {
                return None;
            }
            "link" if attr(attrs, "rel").is_some_and(|s| s.eq_ignore_ascii_case("canonical")) => {
                if !canonical(post, attr(attrs, "href")?) {
                    return None;
                }
                matched = true;
            }
            "meta" => {
                let key = attr(attrs, "property")
                    .or_else(|| attr(attrs, "name"))
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let value = attr(attrs, "content").unwrap_or("");
                match key.as_str() {
                    "og:url" => {
                        if !canonical(post, value) {
                            return None;
                        }
                        matched = true;
                    }
                    "og:type" => {
                        classified = matches!(
                            (post, value),
                            (Source::Pin(_), "pinterestapp:pin" | "pinterest:pin")
                                | (Source::Imgur(_), "article" | "image" | "image.gallery")
                        );
                        if !classified {
                            return None;
                        }
                    }
                    "og:title" => title = unescape(value),
                    "og:image" | "og:image:url" | "og:image:secure_url" => {
                        // A single photo can have all three aliases. Bound the work
                        // even when a malformed document repeats one URL.
                        metadata_images += 1;
                        if metadata_images > 3 * MAX_ITEMS {
                            return None;
                        }
                        let image = image_url(url, post, value)?;
                        if !declared.contains(&image) {
                            if declared.len() == MAX_ITEMS {
                                return None;
                            }
                            declared.push(image);
                        }
                    }
                    _ if restricted(&key, value) => return None,
                    _ => {}
                }
            }
            "a" if attr(attrs, "download").is_some() => {
                if downloads.len() == MAX_ITEMS || disabled(attrs) {
                    return None;
                }
                downloads.push(image_url(url, post, attr(attrs, "href")?)?);
            }
            _ => {}
        }
    }
    if !matched
        || !classified
        || downloads != declared
        || (matches!(post, Source::Pin(_)) && downloads.len() != 1)
    {
        return None;
    }
    make_page(&title, downloads)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "https://www.pinterest.com/pin/1234567890/";
    const IMAGE: &str =
        "https://i.pinimg.com/originals/ab/cd/ef/abcdef0123456789abcdef0123456789.jpg?x=1&amp;y=2";
    const GALLERY: &str = "https://imgur.com/gallery/a-picture-Pqrs123";
    const ART: &str = "https://www.metmuseum.org/art/collection/search/45434";
    const FULL: &str = "https://images.metmuseum.org/CRDImages/as/original/photo.jpg";

    fn markup(url: &str, images: &[&str]) -> String {
        let kind = if url == PIN {
            "pinterestapp:pin"
        } else {
            "article"
        };
        let mut html = format!(
            "<meta property='og:type' content='{kind}'><meta property='og:url' content='{url}'>
             <meta content=' Print &amp; paper ' property='og:title'>"
        );
        for image in images {
            html.push_str(&format!("<meta property='og:image' content='{image}'>"));
        }
        for image in images {
            html.push_str(&format!("<a download href='{image}'>Download</a>"));
        }
        html
    }

    #[test]
    fn exact_pin_action_handles_entities_and_rejects_another_pin() {
        let html = markup(PIN, &[IMAGE]);
        let page = extract(
            "https://pinterest.com/pin/a-print--1234567890/?from=feed",
            &html,
        )
        .unwrap();
        assert_eq!(page.items, [IMAGE.replace("&amp;", "&")]);
        assert_eq!(page.title, "Print & paper");
        assert!(page.poster.is_none());
        for url in [
            "https://pinterest.com/pin/123456789/",
            "https://pinterest.com/pin/1234567890/related/",
            "https://pinterest.com.evil.example/pin/1234567890/",
            "https://pinterest.com/board/1234567890/",
            "https://pinterest.com/pin/x/--1234567890/",
            "http://pinterest.com/pin/1234567890/",
        ] {
            assert!(extract(url, &html).is_none());
        }
    }

    #[test]
    fn pin_preview_is_never_permission_and_video_never_substitutes_a_poster() {
        let html = markup(PIN, &[IMAGE]);
        for bad in [
            html.replace(" download ", " "),
            html.replace(" download ", " data-download "),
            html.replace(" download ", " download disabled "),
            html.replace(" download ", " download aria-disabled=true "),
            html.replace(" download ", " download hidden "),
            html.replace(" download ", " download data-protected "),
            html.replace(" download ", " download data-login-required "),
            html.replace(" download ", " download style='display: none' "),
            html.replace(" download ", " download rel=sponsored "),
            html.replace(" download ", " download data-ad "),
            html.clone() + "<meta name=twitter:card content=player>",
            html.clone() + "<meta property=pin:media content=video>",
            html.replace("<a ", "<script>'<a ") + "'</script>",
            html.replace("<a ", "<template><a ") + "</template>",
            html.replace("i.pinimg.com/", "i.pinimg.com.evil.example/"),
            html.replace("originals/", "videos/"),
            html.replace(".jpg", ".mp4"),
            html.replace("pinterestapp:pin", "video.other"),
            html.replace("pinterestapp:pin", "article"),
            html.replacen("0123456789.jpg", "0123456788.jpg", 1),
            html.clone() + "<meta property=og:video:url content='https://example.org/post'>",
            html.clone() + "<video poster='https://example.org/thumb.jpg'>",
            html.clone() + "<meta name=robots content='noindex,nofollow'>",
            html.clone() + "<input type=password>",
            html.clone() + "<link rel=canonical href='https://pinterest.com/login/'>",
            markup(PIN, &[IMAGE, &IMAGE.replace(".jpg", ".png")]),
        ] {
            assert!(extract(PIN, &bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn imgur_links_require_public_gallery_and_the_complete_declared_set() {
        let a = "https://i.imgur.com/Abcd123.png";
        let b = "https://i.imgur.com/xyz90.jpg";
        let one = markup(GALLERY, &[a]);
        assert_eq!(
            extract("https://imgur.com/Pqrs123", &one).unwrap().items,
            [a]
        );
        let album = markup(GALLERY, &[b, a]);
        assert_eq!(
            extract("https://imgur.com/a/Pqrs123", &album)
                .unwrap()
                .items,
            [b, a]
        );
        for bad in [
            album.replace("gallery/a-picture-", "a/"),
            album.replace("Pqrs123", "Pqrs321"),
            album.replace("i.imgur.com", "i.pinimg.com"),
            album.replace(".png", ".html"),
            album.replacen(" download ", " ", 1),
            album.clone() + "<a download href='https://i.imgur.com/ad123.jpg'>extra</a>",
            album.clone() + "<main data-private=true>",
        ] {
            assert!(extract(GALLERY, &bad).is_none(), "{bad}");
        }
        assert!(recognizes("https://imgur.com/user/a"));
        assert!(recognizes("https://pinterest.com/board/"));
        assert!(!recognizes("https://imgur.com.example.org/Abcd123"));
        assert!(!recognizes("https://example.org/pin/1234567890/"));
    }

    #[test]
    fn museum_uses_only_open_access_originals_for_this_object() {
        let endpoint_url = "https://collectionapi.metmuseum.org/public/collection/v1/objects/45434";
        let other = FULL.replace("photo", "detail");
        assert_eq!(
            endpoint(&format!("{ART}?locale=en#view")).as_deref(),
            Some(endpoint_url)
        );
        assert!(endpoint("https://metmuseum.org/art/collection/search/45434/other").is_none());
        assert!(endpoint("https://metmuseum.org/art/collection/search/045434").is_none());
        assert!(endpoint(PIN).is_none());
        let record = serde_json::json!({
            "objectID": 45434, "isPublicDomain": true, "title":" Print ",
            "primaryImage":FULL,"primaryImageSmall":"https://example.org/small.jpg",
            "additionalImages":[other,FULL],
        })
        .to_string();
        for url in [ART, endpoint_url] {
            let page = extract(url, &record).unwrap();
            assert_eq!(page.items, [FULL, &other]);
            assert_eq!(page.title, "Print");
        }
        for bad in [
            record.replace("45434", "45435"),
            record.replace("true", "false"),
            record.replace("isPublicDomain", "public"),
            record.replace("original/", "web-large/"),
            record.replace("images.metmuseum.org", "images.metmuseum.org.example.org"),
            record.replace("detail.jpg", "../detail.jpg"),
            record.replace(".jpg", ".exe"),
            record.replace(FULL, ""),
        ] {
            assert!(extract(ART, &bad).is_none());
        }
    }

    #[test]
    fn malformed_or_oversized_input_is_rejected() {
        let mut html = markup(PIN, &[IMAGE]);
        html.push_str(&"🌘".repeat(512 * 1024));
        assert!(extract(PIN, &html).is_none());
        let many = markup(PIN, &[IMAGE])
            + &format!("<meta property=og:image content='{IMAGE}'>").repeat(300);
        assert!(extract(PIN, &many).is_none());
        assert!(extract(PIN, "<script>🍎").is_none());
        assert!(extract(PIN, "<meta name=💬 content='&#xx;🙃").is_none());
        assert!(extract(ART, "[{🌅").is_none());
        let images: Vec<_> = (0..101)
            .map(|id| format!("https://i.imgur.com/{id:05}.jpg"))
            .collect();
        let refs: Vec<_> = images.iter().map(String::as_str).collect();
        assert!(extract(GALLERY, &markup(GALLERY, &refs)).is_none());
    }
}
