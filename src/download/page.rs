//! Public page metadata only. Never run scripts or treat an embedded player,
//! a poster or a single social preview as a downloadable movie.
use super::{Page, Quality, net};
use serde_json::Value;

const MAX_HTML: usize = 2 * 1024 * 1024;
const MAX_URL: usize = 8192;
const MAX_ITEMS: usize = 100;
const MAX_RESOLUTIONS: usize = 1024;

/// Consume a reference once. A missing semicolon must not start another scan
/// of the remaining document for every ampersand in malformed input.
pub(super) fn unescape(mut text: &str) -> String {
    let mut out = String::new();
    while let Some((before, after)) = text.split_once('&') {
        out.push_str(before);
        text = after;
        let end = text.as_bytes().iter().take(16).position(|&b| b == b';');
        let decoded = end.and_then(|n| match &text[..n] {
            "amp" | "AMP" => Some('&'),
            "quot" | "QUOT" => Some('"'),
            "apos" => Some('\''),
            "lt" | "LT" => Some('<'),
            "gt" | "GT" => Some('>'),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            token => {
                let digits = token.strip_prefix('#')?;
                let value = if let Some(hex) = digits.strip_prefix(['x', 'X']) {
                    u32::from_str_radix(hex, 16).ok()?
                } else {
                    digits.parse().ok()?
                };
                char::from_u32(value)
            }
        });
        if let (Some(n), Some(c)) = (end, decoded) {
            out.push(c);
            text = &text[n + 1..];
        } else {
            out.push('&');
        }
    }
    out.push_str(text);
    out
}

/// Read quoted or unquoted attributes. Attribute names are matched as whole
/// words so that data-src and src, or poster and data-poster, stay distinct.
pub(super) fn attr<'a>(mut attrs: &'a str, wanted: &str) -> Option<&'a str> {
    loop {
        attrs = attrs.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if attrs.is_empty() {
            return None;
        }
        let n = attrs
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(attrs.len());
        let name = &attrs[..n];
        attrs = attrs[n..].trim_start();
        let mut value = "";
        if let Some(tail) = attrs.strip_prefix('=') {
            attrs = tail.trim_start();
            if attrs.starts_with(['\'', '"']) {
                let quote = attrs.as_bytes()[0] as char;
                (value, attrs) = attrs[1..].split_once(quote)?;
            } else {
                let end = attrs.find(char::is_whitespace).unwrap_or(attrs.len());
                (value, attrs) = attrs.split_at(end);
                if attrs.is_empty()
                    && let Some(src) = value.strip_suffix('/')
                    && extension(&path(src)).is_some()
                {
                    value = src;
                }
            }
        }
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value.trim());
        }
    }
}

/// Keep every cursor on an ASCII delimiter (a UTF-8 character boundary).
/// Both malformed and ignored tags always advance the input.
pub(super) fn next_tag<'a>(html: &mut &'a str) -> Option<(String, &'a str)> {
    loop {
        *html = html.split_once('<')?.1;
        if let Some(comment) = html.strip_prefix("!--") {
            *html = comment.split_once("-->")?.1;
            continue;
        }
        let mut quote = 0;
        let mut after_equals = false;
        let end = html.bytes().position(|b| {
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if after_equals && (b == b'\'' || b == b'"') {
                quote = b;
                after_equals = false;
            } else if b == b'>' || b == b'<' {
                return true;
            } else if !b.is_ascii_whitespace() {
                // An extra quote after a complete attribute is malformed
                // markup, not the start of a value spanning later elements.
                after_equals = b == b'=';
            }
            false
        })?;
        let (tag, tail) = html.split_at(end);
        let tag = tag.trim();
        *html = tail.strip_prefix('>').unwrap_or(tail);
        if !tail.starts_with('>') || tag.is_empty() {
            continue;
        }
        let name = tag
            .split_ascii_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches('/');
        if name.len() > 16 || name.is_empty() {
            continue;
        }
        return Some((name.to_ascii_lowercase(), &tag[name.len()..]));
    }
}

/// Ignore raw text as markup, including HTML-looking strings inside scripts.
pub(super) fn raw_text<'a>(html: &mut &'a str, name: &str) -> Option<&'a str> {
    let original = *html;
    while let Some((_, tail)) = html.split_once("</") {
        *html = tail;
        if tail
            .get(..name.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
            && tail[name.len()..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace())
        {
            let text = &original[..original.len() - tail.len() - 2];
            *html = tail.split_once('>')?.1;
            return Some(text);
        }
    }
    *html = "";
    None
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Av,
    Image,
}

fn extension(path: &str) -> Option<Kind> {
    match path.rsplit_once('.')?.1 {
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "mpeg" | "mpg" | "ogv" | "m3u8"
        | "3gp" | "flv" | "wmv" | "ts" | "m2ts" | "m4b" | "alac" | "aif" | "aiff" | "wma"
        | "mp3" | "m4a" | "aac" | "wav" | "flac" | "opus" | "ogg" | "oga" | "weba" => {
            Some(Kind::Av)
        }
        "jpg" | "jpeg" | "jxl" | "apng" | "png" | "webp" | "gif" | "avif" | "heic" | "heif"
        | "bmp" | "tif" | "tiff" => Some(Kind::Image),
        _ => None,
    }
}

fn mime_kind(mime: &str) -> Option<Kind> {
    if mime.starts_with("video/")
        || mime.starts_with("audio/")
        || matches!(
            mime,
            "application/vnd.apple.mpegurl" | "application/x-mpegurl" | "application/ogg"
        )
    {
        Some(Kind::Av)
    } else if mime.starts_with("image/") {
        Some(Kind::Image)
    } else {
        None
    }
}

fn compatible(name: &str, kind: Kind, allow_endpoint: bool) -> bool {
    if let Some(actual) = extension(name) {
        return actual == kind;
    }
    // src and contentUrl may legitimately refer to an endpoint without a
    // suffix. Never promote arbitrary non-media files or embed pages.
    let file = name.rsplit('/').next().unwrap_or_default();
    allow_endpoint
        && !file.is_empty()
        && (!file.contains('.')
            || matches!(
                file.rsplit('.').next(),
                Some("php" | "ashx" | "aspx" | "cgi")
            ))
        && !name
            .split('/')
            .any(|s| matches!(s, "embed" | "player" | "watch" | "iframe"))
}

fn path(link: &str) -> String {
    link.split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn decorative(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric()).any(|p| {
        matches!(
            p.trim_end_matches(|c: char| c.is_ascii_digit()),
            "icon"
                | "icons"
                | "favicon"
                | "siteicon"
                | "opengraph"
                | "logo"
                | "logos"
                | "sprite"
                | "badge"
                | "avatar"
                | "avatars"
                | "placeholder"
                | "thumb"
                | "thumbs"
                | "thumbnail"
                | "thumbnails"
                | "poster"
                | "preview"
        )
    })
}

fn push_unique(list: &mut Vec<String>, url: String) {
    if list.len() < MAX_ITEMS && !list.contains(&url) {
        list.push(url);
    }
}

#[derive(Default)]
struct Found {
    quality: Quality,
    title: (u8, String),
    poster: (u8, Option<String>),
    stream: (u8, Option<String>),
    stream_height: Option<u32>,
    expects_stream: bool,
    restricted: bool,
    image_page: bool,
    resolutions: [usize; 2],
    photos: Vec<String>,
    social: Vec<String>,
    figures: Vec<String>,
}
impl Found {
    fn public_url(&mut self, base: &str, raw: &str, kind: Kind) -> Option<String> {
        // Bound repeated expansion of a long base against many tiny links.
        // Image previews must not consume the audio/video budget.
        let count = &mut self.resolutions[kind as usize];
        if raw.is_empty()
            || raw.len() > MAX_URL
            || raw.starts_with('#')
            || *count >= MAX_RESOLUTIONS
        {
            return None;
        }
        *count += 1;
        let link = unescape(raw);
        if link.chars().any(char::is_control) {
            return None;
        }
        let url = net::resolve(base, link.trim()).ok()?;
        (url.len() <= MAX_URL && url != base).then_some(url)
    }

    fn title(&mut self, priority: u8, text: &str) {
        if priority <= self.title.0 || text.trim().is_empty() {
            return;
        }
        let text = text.trim();
        let end = text.char_indices().nth(4096).map_or(text.len(), |(i, _)| i);
        let text = unescape(&text[..end]);
        let clean: String = text
            .split_whitespace()
            .take(240)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .filter(|c| !c.is_control())
            .take(240)
            .collect();
        if !clean.is_empty() {
            self.title = (priority, clean);
        }
    }

    fn poster(&mut self, base: &str, raw: &str, priority: u8) {
        if priority > self.poster.0
            && let Some(url) = self.public_url(base, raw, Kind::Image)
            && compatible(&path(&url), Kind::Image, true)
        {
            self.poster = (priority, Some(url));
        }
    }

    fn stream(&mut self, base: &str, raw: &str, mime: &str, priority: u8) {
        self.stream_at_height(base, raw, mime, priority, None);
    }

    fn stream_at_height(
        &mut self,
        base: &str,
        raw: &str,
        mime: &str,
        priority: u8,
        height: Option<u32>,
    ) {
        self.expects_stream = true;
        let Some(rank) = self.quality.rank(height, 0) else {
            return;
        };
        if self.stream.0 > priority
            || raw.len() > MAX_URL
            || self.stream.0 == priority
                && self.stream.1.is_some()
                && self
                    .quality
                    .rank(self.stream_height, 0)
                    .is_some_and(|old| old >= rank)
        {
            return;
        }
        let mime = mime
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if !matches!(mime.as_str(), "" | "application/octet-stream")
            && mime_kind(&mime) != Some(Kind::Av)
        {
            return;
        }
        let Some(url) = self.public_url(base, raw, Kind::Av) else {
            return;
        };
        let name = path(&url);
        // Open Graph video and Twitter player often point at an HTML iframe.
        // On untyped social metadata require evidence of a direct media file.
        if !compatible(
            &name,
            Kind::Av,
            priority > 2 || mime_kind(&mime) == Some(Kind::Av),
        ) {
            return;
        }
        self.stream = (priority, Some(url));
        self.stream_height = height;
    }

    fn photo(&mut self, base: &str, raw: &str, explicit: bool) -> bool {
        if self.expects_stream || self.photos.len() == MAX_ITEMS {
            return false;
        }
        let Some(url) = self.public_url(base, raw, Kind::Image) else {
            return false;
        };
        let name = path(&url);
        if decorative(&name) || !compatible(&name, Kind::Image, explicit) {
            return false;
        }
        push_unique(
            if explicit {
                &mut self.photos
            } else {
                &mut self.figures
            },
            url,
        );
        true
    }

    fn finish(self) -> Option<Page> {
        if self.restricted {
            return None;
        }
        let items = if let Some(url) = self.stream.1 {
            vec![url]
        } else if self.expects_stream {
            return None;
        } else if !self.photos.is_empty() {
            self.photos
        } else if self.figures.len() >= 2 {
            self.figures
        } else if self.social.len() >= 2 || self.image_page {
            self.social
        } else {
            return None;
        };
        if items.is_empty() {
            return None;
        }
        Some(Page {
            title: self.title.1,
            poster: self.poster.1,
            items,
        })
    }
}
/// Structured Open Graph properties following one URL describe that URL.
/// Prefer its secure variant without treating it as another gallery item.
#[derive(Default)]
struct Meta<'a> {
    kind: Option<Kind>,
    url: &'a str,
    secure: &'a str,
    mime: &'a str,
    small: bool,
    twitter: bool,
    video: bool,
    height: Option<u32>,
}

impl<'a> Meta<'a> {
    fn flush(&mut self, found: &mut Found, base: &str) {
        let item = std::mem::take(self);
        let Some(kind) = item.kind else {
            return;
        };
        let raw = if item.secure.is_empty() {
            item.url
        } else {
            item.secure
        };
        if kind == Kind::Av {
            let priority = if item.twitter {
                3
            } else if item.secure.is_empty() {
                1
            } else {
                2
            };
            found.stream_at_height(
                base,
                raw,
                item.mime,
                priority,
                item.video.then_some(item.height).flatten(),
            );
        } else if let Some(url) = found.public_url(base, raw, Kind::Image)
            && compatible(&path(&url), Kind::Image, true)
        {
            let priority = if item.twitter { 1 } else { 2 };
            if priority > found.poster.0 {
                found.poster = (priority, Some(url.clone()));
            }
            // Twitter and Open Graph often reuse just one link-card preview.
            if !item.twitter && !item.small && !found.expects_stream && !decorative(&path(&url)) {
                push_unique(&mut found.social, url);
            }
        }
    }

    fn read(&mut self, attrs: &'a str, base: &str, found: &mut Found) {
        let Some(key) = attr(attrs, "property")
            .or_else(|| attr(attrs, "name"))
            .or_else(|| attr(attrs, "itemprop"))
        else {
            return;
        };
        let Some(value) = attr(attrs, "content") else {
            return;
        };
        let key = key.to_ascii_lowercase();
        match key.as_str() {
            "og:title" => return found.title(4, value),
            "twitter:title" => return found.title(3, value),
            "og:type" => {
                let t = value.to_ascii_lowercase();
                found.expects_stream |= matches!(
                    t.split('.').next(),
                    Some("video" | "music" | "audio" | "movie" | "song")
                );
                found.image_page |= matches!(
                    t.as_str(),
                    "image" | "photo" | "gallery" | "image.gallery" | "photograph"
                );
                return;
            }
            "twitter:card" => {
                found.expects_stream |= value.eq_ignore_ascii_case("player");
                return;
            }
            "twitter:player" => return found.stream(base, value, "", 1),
            "contenturl" => {
                match extension(&path(value)) {
                    Some(Kind::Av) => found.stream(base, value, "", 3),
                    Some(Kind::Image) => {
                        found.photo(base, value, true);
                    }
                    _ => {}
                }
                return;
            }
            _ => {}
        }
        let twitter = key.starts_with("twitter:");
        let Some(rest) = key
            .strip_prefix("og:")
            .or_else(|| key.strip_prefix("twitter:"))
        else {
            return;
        };
        let rest = rest.strip_prefix("player:").unwrap_or(rest);
        let (root, suffix) = rest.split_once(':').unwrap_or((rest, ""));
        let kind = match root {
            "video" | "audio" | "stream" => Kind::Av,
            "image" => Kind::Image,
            _ => return,
        };
        if !matches!(
            suffix,
            "" | "url" | "src" | "secure_url" | "type" | "content_type" | "height" | "width"
        ) {
            return;
        }
        if self.kind != Some(kind)
            || self.twitter != twitter
            || (matches!(suffix, "" | "url" | "src") && !self.url.is_empty())
            || (suffix.is_empty() && !self.secure.is_empty())
            || (suffix == "secure_url" && !self.secure.is_empty())
        {
            self.flush(found, base);
        }
        self.kind = Some(kind);
        self.twitter = twitter;
        self.video = root == "video" || root == "stream";
        match suffix {
            "" | "url" | "src" => self.url = value,
            "secure_url" => self.secure = value,
            "type" | "content_type" => self.mime = value,
            "height" if kind == Kind::Av => self.height = value.parse().ok().filter(|h| *h > 0),
            _ => self.small |= value.parse::<u32>().is_ok_and(|n| n < 160),
        }
    }
}

fn first_link(value: &Value) -> Option<&str> {
    match value {
        Value::Array(values) => values.iter().find_map(first_link),
        Value::Object(_) => value
            .get("contentUrl")
            .or_else(|| value.get("url"))
            .or_else(|| value.get("@id"))
            .and_then(Value::as_str),
        _ => value.as_str(),
    }
}

fn schema_type(value: &Value, name: &str) -> bool {
    match value {
        Value::Array(types) => types.iter().any(|v| schema_type(v, name)),
        Value::String(t) => t
            .rsplit(['/', ':', '#'])
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(name)),
        _ => false,
    }
}

/// Follow media-bearing schema relationships, never publisher logos, author
/// portraits, embedUrl, thumbnailUrl or arbitrary URLs from page scripts.
fn schema(found: &mut Found, base: &str, node: &Value, gallery: bool) {
    if let Some(array) = node.as_array() {
        for value in array {
            schema(found, base, value, gallery);
        }
        return;
    }
    if let Some(link) = node.as_str() {
        if gallery {
            found.photo(base, link, true);
        }
        return;
    }
    let Some(obj) = node.as_object() else {
        return;
    };
    if obj
        .get("isAccessibleForFree")
        .is_some_and(|v| v == false || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("false")))
        || obj.get("requiresSubscription").is_some_and(|v| {
            v == true || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true"))
        })
    {
        found.restricted = true;
        return;
    }
    let typed = |t| obj.get("@type").is_some_and(|v| schema_type(v, t));
    let av = typed("VideoObject")
        || typed("AudioObject")
        || typed("MusicRecording")
        || typed("VideoGallery");
    let image = typed("ImageObject") || typed("Photograph");
    let gallery = gallery || typed("ImageGallery") || typed("PhotoGallery");
    found.expects_stream |= av;
    if let Some(name) = obj
        .get("name")
        .or_else(|| obj.get("headline"))
        .and_then(Value::as_str)
    {
        found.title(if av || gallery || image { 2 } else { 1 }, name);
    }
    if let Some(poster) = obj
        .get("thumbnailUrl")
        .or_else(|| obj.get("image"))
        .and_then(first_link)
    {
        found.poster(base, poster, 3);
    }
    let mime = obj
        .get("encodingFormat")
        .and_then(Value::as_str)
        .unwrap_or("");
    if let Some(link) = obj.get("contentUrl").and_then(first_link) {
        if av
            || extension(&path(link)) == Some(Kind::Av)
            || mime_kind(&mime.to_ascii_lowercase()) == Some(Kind::Av)
        {
            found.stream(base, link, mime, 4);
        } else if image || gallery {
            found.photo(base, link, true);
        }
    } else if (image || gallery)
        && let Some(link) = obj.get("url").and_then(first_link)
        && (image || extension(&path(link)) == Some(Kind::Image))
    {
        found.photo(base, link, true);
    }
    for key in [
        "@graph",
        "mainEntity",
        "itemListElement",
        "item",
        "hasPart",
        "associatedMedia",
        "encoding",
        "video",
        "audio",
        "image",
    ] {
        if key == "image" && !gallery {
            continue;
        }
        if let Some(v) = obj.get(key) {
            schema(found, base, v, gallery);
        }
    }
}

fn full_size(attrs: &str) -> Option<&str> {
    for name in ["data-full", "data-original", "data-large", "data-src"] {
        if let Some(link) = attr(attrs, name).filter(|s| !s.is_empty()) {
            return Some(link);
        }
    }
    if let Some(set) = attr(attrs, "srcset")
        && !set.contains("data:")
    {
        let largest = set
            .split(',')
            .filter_map(|src| {
                let mut words = src.split_whitespace();
                let url = words.next()?;
                let width = words
                    .next()
                    .and_then(|n| n.trim_end_matches(['w', 'x']).parse::<u32>().ok())
                    .unwrap_or(1);
                Some((width, url))
            })
            .max_by_key(|v| v.0);
        if let Some((_, url)) = largest {
            return Some(url);
        }
    }
    attr(attrs, "src")
}

fn gallery_tag(attrs: &str) -> bool {
    attr(attrs, "data-gallery").is_some()
        || attr(attrs, "data-lightbox").is_some()
        || ["class", "id", "itemtype"]
            .iter()
            .filter_map(|k| attr(attrs, k))
            .any(|s| {
                s.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| {
                    part.eq_ignore_ascii_case("gallery")
                        || part.eq_ignore_ascii_case("imagegallery")
                        || part.eq_ignore_ascii_case("photogallery")
                })
            })
}

#[derive(Clone, Copy, Default)]
struct Scope {
    gallery: bool,
    figure: bool,
    linked: bool,
    media: bool,
    video: bool,
    picture: bool,
}

#[cfg(test)]
pub(super) fn extract(base: &str, html: &str) -> Option<Page> {
    extract_with_quality(base, html, Quality::default())
}

fn source_height(attrs: &str) -> Option<u32> {
    ["height", "data-height", "res", "data-res", "label"]
        .into_iter()
        .filter_map(|key| attr(attrs, key))
        .find_map(|value| {
            value
                .strip_suffix('p')
                .unwrap_or(value)
                .parse()
                .ok()
                .filter(|height| *height > 0)
        })
}

pub(super) fn extract_with_quality(base: &str, mut html: &str, quality: Quality) -> Option<Page> {
    if html.len() > MAX_HTML || base.len() > MAX_URL {
        return None;
    }
    let mut found = Found {
        quality,
        ..Default::default()
    };
    let mut meta = Meta::default();
    let mut stack = Vec::new();
    let mut scope = Scope::default();
    while let Some((tag, attrs)) = next_tag(&mut html) {
        if let Some(end) = tag.strip_prefix('/') {
            if let Some((name, prev)) = stack.last()
                && end == name
            {
                scope = *prev;
                stack.pop();
            }
            continue;
        }
        let tag = tag.as_str();
        match tag {
            "script" | "style" | "title" | "textarea" | "template" => {
                let Some(body) = raw_text(&mut html, tag) else {
                    break;
                };
                if tag == "title" {
                    found.title(1, body);
                }
                if tag == "script"
                    && attr(attrs, "type")
                        .and_then(|s| s.split(';').next())
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/ld+json"))
                    && let Ok(json) = serde_json::from_str::<Value>(body)
                {
                    schema(&mut found, base, &json, false);
                }
            }
            "meta" => meta.read(attrs, base, &mut found),
            "video" | "audio" | "div" | "figure" | "section" | "article" | "ul" | "ol" | "a"
            | "picture" | "main" => {
                let prev = scope;
                scope.gallery |= gallery_tag(attrs);
                scope.figure |= tag == "figure";
                scope.picture |= tag == "picture";
                if matches!(tag, "video" | "audio") {
                    scope.media = true;
                    scope.video = tag == "video";
                    found.restricted |= attr(attrs, "controlslist").is_some_and(|tokens| {
                        tokens
                            .split_ascii_whitespace()
                            .any(|t| t.eq_ignore_ascii_case("nodownload"))
                    });
                    let src = attr(attrs, "src")
                        .or_else(|| attr(attrs, "data-src"))
                        .unwrap_or("");
                    found.stream_at_height(
                        base,
                        src,
                        attr(attrs, "type").unwrap_or(""),
                        5,
                        scope.video.then(|| source_height(attrs)).flatten(),
                    );
                    if let Some(poster) = attr(attrs, "poster") {
                        found.poster(base, poster, 4);
                    }
                } else if tag == "a"
                    && let Some(href) = attr(attrs, "href")
                {
                    let download = attr(attrs, "download").is_some();
                    if download || scope.gallery || scope.figure {
                        match extension(&path(href)) {
                            Some(Kind::Image) => {
                                scope.linked = found.photo(base, href, download || scope.gallery);
                            }
                            Some(Kind::Av) if download => {
                                found.stream(base, href, attr(attrs, "type").unwrap_or(""), 6);
                            }
                            _ => {}
                        }
                    }
                }
                if !attrs.trim_end().ends_with('/') {
                    if stack.len() >= 128 {
                        return None;
                    }
                    stack.push((tag.to_owned(), prev));
                } else {
                    scope = prev;
                }
            }
            "source" if !scope.picture => {
                if let Some(src) = attr(attrs, "src").or_else(|| attr(attrs, "data-src")) {
                    let mime = attr(attrs, "type").unwrap_or("");
                    if scope.media
                        || extension(&path(src)) == Some(Kind::Av)
                        || mime_kind(&mime.to_ascii_lowercase()) == Some(Kind::Av)
                    {
                        found.stream_at_height(
                            base,
                            src,
                            mime,
                            5,
                            (scope.video || mime.starts_with("video/"))
                                .then(|| source_height(attrs))
                                .flatten(),
                        );
                    }
                }
            }
            "img" if !scope.linked => {
                let gallery = scope.gallery || gallery_tag(attrs);
                if (gallery || scope.figure)
                    && !["width", "height"]
                        .iter()
                        .filter_map(|k| attr(attrs, k))
                        .any(|n| n.parse::<u32>().is_ok_and(|v| v < 120))
                    && let Some(src) = full_size(attrs)
                {
                    found.photo(base, src, gallery);
                }
            }
            _ => {}
        }
    }
    meta.flush(&mut found, base);
    found.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_video_sources_choose_exact_then_lower_without_changing_audio() {
        let html = "<video><source src='/uhd.mp4' type='video/mp4' height='2160'><source src='/low.mp4' type='video/mp4' height='240'><source src='/full.mp4' type='video/mp4' label='1080p'></video>";
        for (quality, suffix) in [
            (Quality::Hd, "low"),
            (Quality::FullHd, "full"),
            (Quality::Uhd, "uhd"),
            (Quality::Best, "uhd"),
        ] {
            let page = extract_with_quality(BASE, html, quality).unwrap();
            assert!(page.items[0].ends_with(&format!("/{suffix}.mp4")));
        }
        assert!(
            extract_with_quality(
                BASE,
                "<video src='/only.mp4' height='2160'></video>",
                Quality::Hd
            )
            .is_none()
        );
        let unknown =
            extract_with_quality(BASE, "<video src='/only.mp4'></video>", Quality::Hd).unwrap();
        assert!(unknown.items[0].ends_with("/only.mp4"));
        let audio = "<audio src='/music.mp3' height='2160'></audio>";
        for quality in Quality::ALL {
            assert_eq!(
                extract_with_quality(BASE, audio, quality),
                extract(BASE, audio)
            );
        }
    }

    #[test]
    fn open_graph_video_dimensions_do_not_hide_lower_versions() {
        let html = "<meta property='og:video' content='/high.mp4'><meta property='og:video:height' content='2160'><meta property='og:video' content='/small.mp4'><meta property='og:video:height' content='360'>";
        assert!(
            extract_with_quality(BASE, html, Quality::FullHd)
                .unwrap()
                .items[0]
                .ends_with("/small.mp4")
        );
        assert!(
            extract_with_quality(BASE, html, Quality::Best)
                .unwrap()
                .items[0]
                .ends_with("/high.mp4")
        );
    }
    const BASE: &str = "https://example.org/post/page";

    #[test]
    fn social_fields_keep_signed_queries_and_prefer_secure_variants() {
        let page=extract(BASE,r#"
         <title>fallback</title>
         <meta property='og:image' content='http://cdn.example.org/poster.jpg'>
         <meta property='og:image:secure_url' content='//cdn.example.org/poster.jpg'>
         <META CONTENT="L&#39;été &amp; 서울 &#x1F3B6; > 2" PROPERTY=og:title>
         <meta content='http://cdn.example.org/low.mp4' property='og:video'>
         <meta property=og:video:secure_url content='//cdn.example.org/high.MP4?b=a%2Bb&amp;x=2&#38;y=3'>
         <meta property=og:video:type content='video/mp4'>
        "#).unwrap();
        assert_eq!(page.title, "L'été & 서울 🎶 > 2");
        assert_eq!(
            page.items,
            ["https://cdn.example.org/high.MP4?b=a%2Bb&x=2&y=3"]
        );
        assert_eq!(
            page.poster.as_deref(),
            Some("https://cdn.example.org/poster.jpg")
        );
    }

    #[test]
    fn twitter_streams_and_open_graph_audio_are_not_embeds() {
        let page = extract(
            BASE,
            r#"
         <meta name=twitter:card content=player>
         <meta name="twitter:player" content="/embed/3">
         <meta name=twitter:player:stream content="/play?id=3">
         <meta name=twitter:player:stream:content_type content="audio/mpeg; codecs=mp3">
         <meta name=twitter:image:src content="/album.jpg">
        "#,
        )
        .unwrap();
        assert_eq!(page.items, ["https://example.org/play?id=3"]);
        assert_eq!(
            page.poster.as_deref(),
            Some("https://example.org/album.jpg")
        );
        let audio = extract(BASE, "<meta property=og:audio:url content=music.flac>").unwrap();
        assert_eq!(audio.items, ["https://example.org/post/music.flac"]);
    }

    #[test]
    fn html5_source_beats_card_and_chooses_one_alternative() {
        let page = extract(
            BASE,
            r#"
          <title>   Медиа
          &nbsp; &amp;  audio </title>
          <meta property=og:video content=/clip.mp4>
          <video controls poster="image.webp">
            <source type="application/dash+xml" src="/private.mpd">
            <source type="application/vnd.apple.mpegurl" src="/feed.m3u8">
            <source src="/other.webm">
          </video>"#,
        )
        .unwrap();
        assert_eq!(page.title, "Медиа & audio");
        assert_eq!(page.items, ["https://example.org/feed.m3u8"]);
        assert_eq!(
            page.poster.as_deref(),
            Some("https://example.org/post/image.webp")
        );
        let page = extract(BASE, "<AUDIO data-src='wrong.mp3' SRC='live.ogg'></audio>").unwrap();
        assert_eq!(page.items, ["https://example.org/post/live.ogg"]);
    }

    #[test]
    fn no_script_literals_icons_embeds_or_unavailable_movie_posters() {
        let cards = r#"<meta property="og:image" content="a.jpg"><meta property="og:image" content="b.jpg">"#;
        for missing in [
            "<meta property=og:type content=video.movie>",
            "<meta name=twitter:player content='/embed/1'>",
            "<video poster='a.jpg' src='blob:https://example.org/abc'></video>",
            "<audio src='data:audio/mp3;base64,xxx'>",
            "<video><source src='page.html' type='text/html'></video>",
            "<video src='unsafe.exe'>",
            "<video controlsList='nofullscreen nodownload' src='restricted.mp4'>",
            r#"<script type="application/ld+json">{"@type":"VideoObject","embedUrl":"https://example.org/watch","thumbnailUrl":"poster.jpg"}</script>"#,
            r#"<script type="application/ld+json">{"@type":"VideoObject","isAccessibleForFree":false,"contentUrl":"restricted.mp4"}</script>"#,
        ] {
            assert!(
                extract(BASE, &format!("{cards}{missing}")).is_none(),
                "{missing}"
            );
        }
        let noise = r#"
         <!-- <video src="comment.mp4"> -->
         <script>const text='<video src="js.mp4">';</script>
         <picture><source src='thumb.jpg'></picture>
         <img src='product.jpg'>
         <meta property=og:image content='article.jpg'>
         <meta property=og:image content='/icons/logo.png'>
         <meta property=og:image content='/thumb.jpg'>
         <meta property=og:image content='small.png'><meta property=og:image:width content='96'>
         <meta name=twitter:image content='twitter.jpg'>
         <script type="application/ld+json">{"@type":"Organization","logo":{"@type":"ImageObject","contentUrl":"company.png"}}</script>
        "#;
        assert!(extract(BASE, noise).is_none());
    }

    #[test]
    fn json_ld_media_graph_prefers_content_url_over_poster_and_embed() {
        let page=extract(BASE,r#"<script type="Application/LD+JSON; charset=utf-8">
        {"@graph":[{"@type":"WebPage","mainEntity":{"@type":["CreativeWork","https://schema.org/VideoObject"],
          "name":"봄 🌿","thumbnailUrl":["/cover.jpg"],"embedUrl":"/embed",
          "contentUrl":"https:\/\/cdn.example.org\/show.mp4?a=1\u0026b=2"}}]}
        </script>"#).unwrap();
        assert_eq!(page.items, ["https://cdn.example.org/show.mp4?a=1&b=2"]);
        assert_eq!(page.title, "봄 🌿");
        assert_eq!(
            page.poster.as_deref(),
            Some("https://example.org/cover.jpg")
        );
    }

    #[test]
    fn photo_metadata_and_figures_keep_full_size_in_order() {
        for gallery in [
            r#"<meta property=og:image content='/a.jpg'><meta property=og:image content='/a.jpg'>
               <meta property=og:image content='//cdn.example.org/b.webp'>"#,
            r#"<script type="application/ld+json">{"@type":"ImageGallery","image":[
               {"@type":"ImageObject","contentUrl":"/a.jpg","thumbnailUrl":"/thumb.png"},"//cdn.example.org/b.webp"]}</script>"#,
            r#"<section class="photo-gallery"><a href="/a.jpg"><img src="small.jpg"></a>
               <img src="fallback.jpg" srcset="old.webp 320w, //cdn.example.org/b.webp 1280w"></section>"#,
            r#"<figure><img data-original="/a.jpg"></figure>
              <figure><img src="//cdn.example.org/b.webp"></figure>"#,
        ] {
            let page = extract(BASE, gallery).unwrap();
            assert_eq!(
                page.items,
                [
                    "https://example.org/a.jpg",
                    "https://cdn.example.org/b.webp"
                ]
            );
        }
        let html = r#"<script type="application/ld+json">{"@type":"ImageObject","contentUrl":"/solo.png"}</script>"#;
        assert_eq!(
            extract(BASE, html).unwrap().items,
            ["https://example.org/solo.png"]
        );
    }

    #[test]
    fn bounds_gallery_size_and_a_later_video_still_wins() {
        let mut gallery = String::from("<div id=gallery>");
        for i in 0..250 {
            gallery.push_str(&format!("<img src='{i}.jpg'>"));
        }
        gallery.push_str("</div>");
        let page = extract(BASE, &gallery).unwrap();
        assert_eq!(page.items.len(), 100);
        assert!(page.items[99].ends_with("/99.jpg"));
        gallery.push_str(
            &"<meta property=og:image content='preview.jpg'>".repeat(MAX_RESOLUTIONS + 1),
        );
        gallery.push_str("<video src='/movie.mp4'></video>");
        assert_eq!(
            extract(BASE, &gallery).unwrap().items,
            ["https://example.org/movie.mp4"]
        );
        let html = format!("{}<audio src='a.mp3'>", "界".repeat(MAX_HTML / 3));
        assert!(extract(BASE, &html).is_none());
    }

    #[test]
    fn download_links_prefer_explicit_media_over_posters_and_teasers() {
        let base = "https://images.example.org/album";
        let photos = extract(base,r#"<a download href="/first.jpg"><img src="/thumb.jpg"></a><a href="/second.webp" download="two.webp">Save</a><a href="other.jpg">navigation</a>"#).unwrap();
        assert_eq!(
            photos.items,
            [
                "https://images.example.org/first.jpg",
                "https://images.example.org/second.webp"
            ]
        );
        let video = extract(
            base,
            r#"<video src="/teaser.mp4"></video><a download href="/full.mp4">Full</a>"#,
        )
        .unwrap();
        assert_eq!(video.items, ["https://images.example.org/full.mp4"]);
        assert!(extract(base, r#"<a href="/program.exe" download>Install</a>"#).is_none());
        assert!(extract(base,r#"<video src="/teaser.mp4" controlslist="nodownload"></video><a download href="/full.mp4">Full</a>"#).is_none());
    }

    #[test]
    fn closes_malformed_tags_but_keeps_angles_in_quoted_values() {
        let mut html = r#"<div class='track''><a title= "a>b" href='/a.mp3' download>Audio</a>"#;
        assert_eq!(next_tag(&mut html).unwrap().0, "div");
        let (tag, attrs) = next_tag(&mut html).unwrap();
        assert_eq!(tag, "a");
        assert_eq!(attr(attrs, "title"), Some("a>b"));
        assert_eq!(attr(attrs, "href"), Some("/a.mp3"));
    }
    #[test]
    fn malformed_input_does_not_rescan_or_split_utf8() {
        assert_eq!(
            unescape("&#xD800; &oops; &#xZA; &amp; &#65;"),
            "&#xD800; &oops; &#xZA; & A"
        );
        let body = format!(
            "<title>{}한</title><video src='/clip.mp4'>",
            "&".repeat(90_000)
        );
        assert_eq!(extract(BASE, &body).unwrap().title.chars().count(), 240);
        let source = r#"<<中😄<script type='application/ld+json'>["한"]</SCRIPT>
          <meta property="og:title" content="a>b カフェ &amp;&#39;">
          <div class='gallery'><figure><img src="/a.png"></figure></div><!--"#;
        for (i, _) in source.char_indices() {
            let _ = extract(BASE, &source[..i]);
        }
        assert!(extract(BASE, &"<div>".repeat(1000)).is_none());
        let near_limit = format!(
            "<title>{}</title><audio src=track.mp3/>",
            "&".repeat(MAX_HTML - 64)
        );
        assert_eq!(
            extract(BASE, &near_limit).unwrap().items,
            ["https://example.org/post/track.mp3"]
        );
    }
}
