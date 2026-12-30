//! Public single-post widgets. Use only actual photo or media elements
//! attached to the post the user linked. Never expand a chat, a bot, a
//! forward, a login prompt, or an invitation.
use super::{
    Page, net,
    page::{attr, next_tag, raw_text, unescape},
};

fn link(input: &str) -> Option<(&str, &str)> {
    let (host, path) = input.strip_prefix("https://")?.split_once('/')?;
    if !matches!(host, "t.me" | "telegram.me" | "www.t.me") {
        return None;
    }
    let path = path
        .strip_prefix("s/")
        .unwrap_or(path)
        .split(['?', '#'])
        .next()?
        .trim_end_matches('/');
    let (channel, id) = path.split_once('/')?;
    if !(5..=32).contains(&channel.len())
        || !channel.as_bytes()[0].is_ascii_alphabetic()
        || !channel
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || id.is_empty()
        || id.len() > 10
        || !id.bytes().all(|b| b.is_ascii_digit())
        || id.starts_with('0')
    {
        return None;
    }
    Some((channel, id))
}
pub(super) fn endpoint(input: &str) -> Option<String> {
    let (channel, id) = link(input)?;
    Some(format!("https://t.me/{channel}/{id}?embed=1&mode=tme"))
}
fn cdn(raw: &str) -> Option<String> {
    let raw = unescape(raw);
    let (host, tail) = raw.strip_prefix("https://")?.split_once('/')?;
    let number = host
        .strip_prefix("cdn")?
        .strip_suffix(".telesco.pe")
        .or_else(|| host.strip_prefix("cdn")?.strip_suffix(".telegram-cdn.org"))?;
    if number.is_empty()
        || number.len() > 3
        || !number.bytes().all(|x| x.is_ascii_digit())
        || tail.is_empty()
    {
        return None;
    }
    net::normalize(&raw).ok()
}
fn background(attrs: &str) -> Option<String> {
    let style = attr(attrs, "style")?;
    let url = style
        .split_once("background-image:")?
        .1
        .trim_start()
        .strip_prefix("url(")?
        .split_once(')')?
        .0;
    cdn(url.trim().trim_matches(['\'', '"']))
}
pub(super) fn extract(input: &str, mut html: &str) -> Option<Page> {
    let (channel, id) = link(input)?;
    let wanted = format!("{channel}/{id}");
    let mut matched = false;
    let mut poster = None;
    let mut items = Vec::new();
    while let Some((tag, attrs)) = next_tag(&mut html) {
        if matches!(tag.as_str(), "script" | "style" | "template") {
            raw_text(&mut html, &tag)?;
            continue;
        }
        let classes = attr(attrs, "class").unwrap_or("");
        let has = |target| classes.split_ascii_whitespace().any(|c| c == target);
        if has("tgme_widget_message") {
            if matched || !attr(attrs, "data-post")?.eq_ignore_ascii_case(&wanted) {
                return None;
            }
            matched = true;
        }
        if !matched {
            continue;
        }
        if classes.contains("protected")
            || has("no_forwards")
            || has("tgme_widget_message_forwarded_from")
            || attr(attrs, "data-protected").is_some()
            || attr(attrs, "controlslist")
                .is_some_and(|s| s.to_ascii_lowercase().contains("nodownload"))
        {
            return None;
        }
        let item = match tag.as_str() {
            "a" if has("tgme_widget_message_photo_wrap") => background(attrs),
            "video" if has("tgme_widget_message_video") => attr(attrs, "src").and_then(cdn),
            "audio" if has("tgme_widget_message_voice") || has("tgme_widget_message_audio") => {
                attr(attrs, "src").and_then(cdn)
            }
            "i" if has("tgme_widget_message_video_thumb") => {
                poster = background(attrs);
                None
            }
            _ => None,
        };
        if let Some(item) = item
            && !items.contains(&item)
        {
            if items.len() == 100 {
                return None;
            }
            items.push(item);
        }
    }
    (!items.is_empty()).then(|| Page {
        title: format!("{channel} {id}"),
        poster,
        items,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://t.me/example/224?single";
    const OPEN: &str =
        r#"<div class="tgme_widget_message js-widget_message" data-post="example/224">"#;
    const IMAGE: &str = r#"<a class="tgme_widget_message_photo_wrap" style="background-image:url('https://cdn1.telesco.pe/file/XX.jpg')"></a>"#;
    #[test]
    fn public_one_post_only() {
        assert_eq!(
            endpoint(URL).as_deref(),
            Some("https://t.me/example/224?embed=1&mode=tme")
        );
        for bad in [
            "https://t.me/c/45612345/1",
            "https://t.me/+abcdef",
            "https://example.net/example/224",
            "https://t.me/example/3/45",
            "https://t.me/example/000",
            "https://t.me/joinchat/x",
        ] {
            assert!(endpoint(bad).is_none());
        }
        for content in [
            IMAGE.to_owned(),
            format!("{OPEN}{IMAGE}{OPEN}"),
            format!("{OPEN}<div class='is_protected'>{IMAGE}"),
            format!("{OPEN}<script>{IMAGE}</script>"),
            format!(
                "{OPEN}{}",
                IMAGE.replace("cdn1.telesco.pe", "cdn1.telesco.pe.invalid")
            ),
        ] {
            assert!(extract(URL, &content).is_none());
        }
        let item = extract(URL, &format!("{OPEN}{IMAGE}{IMAGE}")).unwrap();
        assert_eq!(item.items, vec!["https://cdn1.telesco.pe/file/XX.jpg"]);
        assert!(extract("https://t.me/another/2", &format!("{OPEN}{IMAGE}")).is_none());
    }
    #[test]
    fn a_preview_does_not_replace_video() {
        let preview = r#"<i class="tgme_widget_message_video_thumb" style="background-image:url(https://cdn1.telesco.pe/cover.jpg)"></i>"#;
        let video = r#"<video class="tgme_widget_message_video" src="https://cdn2.telesco.pe/file/clip.mp4"></video>"#;
        assert!(extract(URL, &format!("{OPEN}{preview}")).is_none());
        let item = extract(URL, &format!("{OPEN}{preview}{video}")).unwrap();
        assert_eq!(
            item.poster.as_deref(),
            Some("https://cdn1.telesco.pe/cover.jpg")
        );
        assert_eq!(item.items, vec!["https://cdn2.telesco.pe/file/clip.mp4"]);
    }
}
