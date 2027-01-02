use super::{Error, Quality, net};

#[derive(Debug)]
pub(super) enum Playlist {
    Variant(String),
    Segments {
        extension: &'static str,
        urls: Vec<String>,
    },
}

const MAX_URLS: usize = 10_000;
// A short relative reference can expand to almost the full length of the base URL.
const MAX_URL_BYTES: usize = 4 * 1024 * 1024;
const MAX_LINE: usize = 8192;

pub(super) fn parse(base: &str, body: &str, quality: Quality) -> Result<Playlist, Error> {
    if body.len() > 2 * 1024 * 1024 || base.len() > MAX_LINE {
        return Err(Error::TooLarge);
    }
    let mut lines = body.lines();
    if lines.next() != Some("#EXTM3U") {
        return Err(Error::Invalid);
    }
    let mut master = false;
    let mut version = None;
    let mut independent = false;
    for line in lines.clone() {
        if line.len() > MAX_LINE {
            return Err(Error::TooLarge);
        }
        if line.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        if let Some(value) = line.strip_prefix("#EXT-X-VERSION:")
            && version.replace(positive(value)?).is_some()
        {
            return Err(Error::Invalid);
        }
        if line == "#EXT-X-INDEPENDENT-SEGMENTS" && std::mem::replace(&mut independent, true) {
            return Err(Error::Invalid);
        }
        master |= line.starts_with("#EXT-X-STREAM-INF:") || line.starts_with("#EXT-X-MEDIA:");
    }
    let lines = lines.filter(|s| {
        !s.is_empty()
            && (!s.starts_with('#') || s.starts_with("#EXT"))
            && !s.starts_with("#EXT-X-VERSION:")
            && *s != "#EXT-X-INDEPENDENT-SEGMENTS"
    });
    if master {
        variant(base, lines, quality)
    } else {
        segments(base, lines)
    }
}

fn number(s: &str) -> Result<u64, Error> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Invalid);
    }
    s.parse().map_err(|_| Error::Invalid)
}

fn positive(s: &str) -> Result<u64, Error> {
    match number(s)? {
        0 => Err(Error::Invalid),
        value => Ok(value),
    }
}

// Attribute values may contain commas (notably CODECS and signed URIs).
struct Fields<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Fields<'a> {
    fn parse(mut rest: &'a str) -> Result<Self, Error> {
        let mut fields = Self(Vec::new());
        loop {
            let (key, tail) = rest.split_once('=').ok_or(Error::Invalid)?;
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
                || fields.get(key).is_some()
            {
                return Err(Error::Invalid);
            }
            if fields.0.len() >= 32 {
                return Err(Error::TooLarge);
            }
            let end = if let Some(quoted) = tail.strip_prefix('"') {
                quoted.find('"').ok_or(Error::Invalid)? + 2
            } else {
                let n = tail.find(',').unwrap_or(tail.len());
                if n == 0 || tail[..n].contains(['"', ' ', '=']) {
                    return Err(Error::Invalid);
                }
                n
            };
            fields.0.push((key, &tail[..end]));
            if tail.len() == end {
                return Ok(fields);
            }
            rest = tail[end..].strip_prefix(',').ok_or(Error::Invalid)?;
        }
    }

    fn get(&self, name: &str) -> Option<&'a str> {
        self.0.iter().find(|(k, _)| *k == name).map(|p| p.1)
    }

    fn quoted(&self, name: &str) -> Result<Option<&'a str>, Error> {
        self.get(name)
            .map(|s| {
                s.strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .filter(|v| !v.is_empty())
                    .ok_or(Error::Invalid)
            })
            .transpose()
    }
}

fn check_link(link: &str) -> Result<(), Error> {
    if link.is_empty() || link.starts_with('#') || link.chars().any(char::is_whitespace) {
        return Err(Error::Invalid);
    }
    if link.contains("{$") {
        return Err(Error::Unsupported);
    }
    Ok(())
}

fn variant<'a>(
    base: &str,
    mut lines: impl Iterator<Item = &'a str>,
    quality: Quality,
) -> Result<Playlist, Error> {
    // A group can be declared after the URI that references it. A rendition
    // without URI signals that its samples are present in the variant itself.
    let mut in_band = Vec::new();
    let mut choices = Vec::new();
    let mut entries = 0;
    while let Some(line) = lines.next() {
        let (tag, value) = line.split_once(':').ok_or(Error::Invalid)?;
        entries += 1;
        if entries > 256 {
            return Err(Error::TooLarge);
        }
        match tag {
            "#EXT-X-MEDIA" => {
                let f = Fields::parse(value)?;
                let ty = f.get("TYPE").ok_or(Error::Invalid)?;
                let group = f.quoted("GROUP-ID")?.ok_or(Error::Invalid)?;
                f.quoted("NAME")?.ok_or(Error::Invalid)?;
                match (ty, f.quoted("URI")?) {
                    ("AUDIO" | "VIDEO", None) => in_band.push((ty, group)),
                    ("AUDIO" | "VIDEO" | "SUBTITLES", Some(_)) | ("CLOSED-CAPTIONS", None) => {}
                    _ => return Err(Error::Invalid),
                }
            }
            "#EXT-X-STREAM-INF" => {
                let f = Fields::parse(value)?;
                let rate = positive(f.get("BANDWIDTH").ok_or(Error::Invalid)?)?;
                if f.get("HDCP-LEVEL").is_some_and(|level| level != "NONE")
                    || f.get("ALLOWED-CPC").is_some()
                {
                    return Err(Error::Unsupported);
                }
                f.quoted("CODECS")?;
                if let Some(average) = f.get("AVERAGE-BANDWIDTH") {
                    positive(average)?;
                }
                let link = lines.next().ok_or(Error::Invalid)?;
                check_link(link)?;
                let height = f
                    .get("RESOLUTION")
                    .map(|resolution| {
                        let (width, height) = resolution.split_once('x').ok_or(Error::Invalid)?;
                        u32::try_from(positive(width)?).map_err(|_| Error::Invalid)?;
                        u32::try_from(positive(height)?).map_err(|_| Error::Invalid)
                    })
                    .transpose()?;
                choices.push((rate, link, f.quoted("AUDIO")?, f.quoted("VIDEO")?, height));
            }
            "#EXT-X-I-FRAME-STREAM-INF" => {
                let f = Fields::parse(value)?;
                positive(f.get("BANDWIDTH").ok_or(Error::Invalid)?)?;
                f.quoted("URI")?.ok_or(Error::Invalid)?;
            }
            "#EXT-X-SESSION-DATA" => {
                let f = Fields::parse(value)?;
                f.quoted("DATA-ID")?.ok_or(Error::Invalid)?;
                if f.quoted("VALUE")?.is_some() == f.quoted("URI")?.is_some() {
                    return Err(Error::Invalid);
                }
            }
            _ => return Err(Error::Unsupported),
        }
    }
    let (_, link) = choices
        .into_iter()
        .filter(|&(_, _, audio, video, _)| {
            audio.is_none_or(|id| in_band.contains(&("AUDIO", id)))
                && video.is_none_or(|id| in_band.contains(&("VIDEO", id)))
        })
        .filter_map(|(rate, link, _, _, height)| {
            quality.rank(height, rate).map(|rank| (rank, link))
        })
        .max_by_key(|c| c.0)
        .ok_or(Error::Unsupported)?;
    net::resolve(base, link).map(Playlist::Variant)
}

fn segments<'a>(base: &str, lines: impl Iterator<Item = &'a str>) -> Result<Playlist, Error> {
    let mut urls = Vec::new();
    let mut bytes = 0;
    let mut target = None;
    let mut sequence = None;
    let mut kind = None;
    let mut mp4 = false;
    let mut pending = false;
    let mut ended = false;
    for line in lines {
        if ended {
            return Err(Error::Invalid);
        }
        let (tag, value) = line.split_once(':').unwrap_or((line, ""));
        let link = match tag {
            "#EXT-X-ENDLIST" if tag == line => {
                ended = true;
                continue;
            }
            "#EXT-X-TARGETDURATION" => {
                if target.replace(positive(value)?).is_some() {
                    return Err(Error::Invalid);
                }
                continue;
            }
            "#EXT-X-PLAYLIST-TYPE" => {
                if kind.replace(value).is_some() || !matches!(value, "VOD" | "EVENT") {
                    return Err(Error::Invalid);
                }
                continue;
            }
            "#EXT-X-MEDIA-SEQUENCE" => {
                if sequence.replace(number(value)?).is_some() || urls.len() > usize::from(mp4) {
                    return Err(Error::Invalid);
                }
                continue;
            }
            "#EXTINF" => {
                let (seconds, _) = value.split_once(',').ok_or(Error::Invalid)?;
                let duration: f64 = seconds.parse().map_err(|_| Error::Invalid)?;
                if pending
                    || !seconds.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                    || duration <= 0.0
                    || duration.round() > target.ok_or(Error::Invalid)? as f64
                {
                    return Err(Error::Invalid);
                }
                pending = true;
                continue;
            }
            "#EXT-X-MAP" => {
                let f = Fields::parse(value)?;
                if !urls.is_empty() || f.0.len() != 1 {
                    return Err(Error::Unsupported);
                }
                mp4 = true;
                f.quoted("URI")?.ok_or(Error::Invalid)?
            }
            "#EXT-X-KEY" if value == "METHOD=NONE" => continue,
            "#EXT-X-ALLOW-CACHE" if matches!(value, "YES" | "NO") => continue,
            "#EXT-X-PROGRAM-DATE-TIME" if !value.is_empty() => continue,
            // Any other key, byte range, discontinuity, gap or partial segment
            // needs processing that plain file concatenation cannot provide.
            _ if line.starts_with('#') => return Err(Error::Unsupported),
            _ if !pending => return Err(Error::Invalid),
            _ => {
                pending = false;
                line
            }
        };
        check_link(link)?;
        let path = link.split(['?', '#']).next().unwrap_or_default();
        let suffixes: &[&str] = if mp4 {
            &["mp4", "m4s", "cmfv", "cmfa"]
        } else {
            &["ts"]
        };
        if !path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| suffixes.iter().any(|s| ext.eq_ignore_ascii_case(s)))
        {
            return Err(Error::Unsupported);
        }
        if urls.len() >= MAX_URLS {
            return Err(Error::TooLarge);
        }
        let url = net::resolve(base, link)?;
        bytes += url.len();
        if bytes > MAX_URL_BYTES {
            return Err(Error::TooLarge);
        }
        urls.push(url);
    }
    if !ended {
        return Err(Error::Unsupported);
    }
    if pending || urls.len() <= usize::from(mp4) {
        return Err(Error::Invalid);
    }
    Ok(Playlist::Segments {
        extension: if mp4 { "mp4" } else { "ts" },
        urls,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(base: &str, body: &str) -> Result<Playlist, Error> {
        super::parse(base, body, Quality::default())
    }

    const BASE: &str = "https://example.com/v/index.m3u8";
    const MEDIA: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:5\n";

    #[test]
    fn resolution_precedes_bandwidth_and_lower_sources_remain_eligible() {
        let body = concat!(
            "#EXTM3U\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=999999,RESOLUTION=3840x2160\nuhd.m3u8\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=100,RESOLUTION=1920x1080\nfull.m3u8\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=9000,RESOLUTION=1280x720\nhd.m3u8\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=10,RESOLUTION=426x240\nlow.m3u8\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=9999999\nunknown.m3u8\n"
        );
        for (quality, suffix) in [
            (Quality::Hd, "hd"),
            (Quality::FullHd, "full"),
            (Quality::Qhd, "full"),
            (Quality::Uhd, "uhd"),
            (Quality::Best, "uhd"),
        ] {
            let Ok(Playlist::Variant(uri)) = super::parse(BASE, body, quality) else {
                panic!()
            };
            assert!(uri.ends_with(&format!("/{suffix}.m3u8")));
        }
        let low = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=10,RESOLUTION=426x240\nlow.m3u8";
        assert!(matches!(
            super::parse(BASE, low, Quality::Uhd),
            Ok(Playlist::Variant(_))
        ));
        let high = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=10,RESOLUTION=3840x2160\nuhd.m3u8";
        assert!(matches!(
            super::parse(BASE, high, Quality::Hd),
            Err(Error::Unsupported)
        ));
        for resolution in ["0x720", "1280x0", "720", "1280xNaN", "1280x720x2"] {
            let body =
                format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=10,RESOLUTION={resolution}\na.m3u8");
            assert!(super::parse(BASE, &body, Quality::Best).is_err());
        }
    }

    #[test]
    fn selects_highest_self_contained_rendition_even_with_quoted_commas() {
        let body = concat!(
            "#EXTM3U\n#EXT-X-VERSION:4\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=400\nlow.m3u8\n",
            "#EXT-X-STREAM-INF:CODECS=\"avc1.4d001f,mp4a.40.2\",BANDWIDTH=500\nhigh.m3u8\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=900,AUDIO=\"ext\"\nsilent.m3u8\n",
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"ext\",NAME=\"Main\",URI=\"audio.m3u8\"\n",
            "#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=2000,URI=\"seek.m3u8\"\n",
        );
        let Ok(Playlist::Variant(uri)) = parse(BASE, body) else {
            panic!()
        };
        assert_eq!(uri, "https://example.com/v/high.m3u8");
    }

    #[test]
    fn in_band_group_can_follow_variant_but_external_tracks_cannot_be_dropped() {
        let body = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=44,AUDIO=\"a\"\nmain.m3u8\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Main\"";
        assert!(matches!(parse(BASE, body), Ok(Playlist::Variant(_))));
        assert!(matches!(
            parse(BASE, &format!("{body},URI=\"audio.m3u8\"")),
            Err(Error::Unsupported)
        ));
    }

    #[test]
    fn finite_transport_stream_keeps_order_query_and_relative_paths() {
        let body = concat!(
            "#EXTM3U\r\n#EXT-X-TARGETDURATION:5\r\n#EXT-X-MEDIA-SEQUENCE:33\r\n",
            "#EXT-X-KEY:METHOD=NONE\r\n#EXTINF:4.5,Part one\r\n# comment\r\nfirst.ts?x=3\r\n",
            "#EXTINF:1,\r\n/next.TS\r\n#EXT-X-ENDLIST\r\n",
        );
        let Ok(Playlist::Segments { extension, urls }) = parse(BASE, body) else {
            panic!()
        };
        assert_eq!(extension, "ts");
        assert_eq!(
            urls,
            [
                "https://example.com/v/first.ts?x=3",
                "https://example.com/next.TS"
            ]
        );
    }

    #[test]
    fn fragmented_mp4_prepends_one_init_segment() {
        let body = format!(
            "{MEDIA}#EXT-X-MAP:URI=\"init.mp4?x=1,2\"\n#EXTINF:2,\npart.m4s\n#EXT-X-ENDLIST"
        );
        let Ok(Playlist::Segments { extension, urls }) = parse(BASE, &body) else {
            panic!()
        };
        assert_eq!(extension, "mp4");
        assert_eq!(
            urls,
            [
                "https://example.com/v/init.mp4?x=1,2",
                "https://example.com/v/part.m4s"
            ]
        );
    }

    #[test]
    fn refuses_encryption_ranges_gaps_and_segment_transformations() {
        for tag in [
            "#EXT-X-KEY:METHOD=AES-128,URI=\"key\"",
            "#EXT-X-KEY:METHOD=SAMPLE-AES",
            "#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES",
            "#EXT-X-KEY:METHOD=NONE,URI=\"key\"",
            "#EXT-X-BYTERANGE:10@0",
            "#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"32@0\"",
            "#EXT-X-DISCONTINUITY",
            "#EXT-X-GAP",
            "#EXT-X-I-FRAMES-ONLY",
            "#EXT-X-PART:DURATION=1,URI=\"p.m4s\"",
        ] {
            let body = format!("{MEDIA}{tag}\n#EXTINF:2,\npart.ts\n#EXT-X-ENDLIST");
            assert!(
                matches!(parse(BASE, &body), Err(Error::Unsupported)),
                "{tag}"
            );
        }
        for field in ["HDCP-LEVEL=TYPE-0", "ALLOWED-CPC=\"example:Profile\""] {
            let body = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=123,{field}\nm.m3u8");
            assert!(matches!(parse(BASE, &body), Err(Error::Unsupported)));
        }
    }

    #[test]
    fn rejects_live_mixed_or_malformed_playlists() {
        for lines in [
            "#EXTINF:1,\npart.ts",
            "#EXT-X-ENDLIST",
            "part.ts\n#EXT-X-ENDLIST",
            "#EXTINF:NaN,\npart.ts\n#EXT-X-ENDLIST",
            "#EXTINF:6.1,\npart.ts\n#EXT-X-ENDLIST",
            "#EXT-X-TARGETDURATION:5\n#EXTINF:1,\npart.ts\n#EXT-X-ENDLIST",
            "#EXTINF:1,\n#EXTINF:1,\npart.ts\n#EXT-X-ENDLIST",
            "#EXTINF:1,\npart.ts\n#EXTINF:1,\n#EXT-X-ENDLIST",
            "#EXTINF:1,\npart.ts\n#EXT-X-ENDLIST\nextra.ts",
            "#EXTINF:1,\npart.m4s\n#EXT-X-ENDLIST",
            "#EXTINF:1,\npart.aac\n#EXT-X-ENDLIST",
            "#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1,\npart.ts\n#EXT-X-ENDLIST",
            "#EXT-X-MAP:URI=\"a.mp4\"\n#EXT-X-MAP:URI=\"b.mp4\"\n#EXTINF:1,\na.m4s\n#EXT-X-ENDLIST",
            "#EXT-X-STREAM-INF:BANDWIDTH=9\nm.m3u8\n#EXTINF:1,\npart.ts\n#EXT-X-ENDLIST",
        ] {
            assert!(parse(BASE, &format!("{MEDIA}{lines}")).is_err(), "{lines}");
        }
        for lines in [
            "#EXT-X-STREAM-INF:BANDWIDTH=1",
            "#EXT-X-STREAM-INF:BANDWIDTH=123,BANDWIDTH=9\nm.m3u8",
            "#EXT-X-STREAM-INF:BANDWIDTH=123,CODECS=\"broken\nm.m3u8",
            "#EXT-X-STREAM-INF:BANDWIDTH=123,CODECS=bad\nm.m3u8",
            "#EXT-X-STREAM-INF:BANDWIDTH=123,AVERAGE-BANDWIDTH=oops\nm.m3u8",
            "#EXT-X-MEDIA:TYPE=BAD,GROUP-ID=\"id\",NAME=\"A\"\n#EXT-X-STREAM-INF:BANDWIDTH=9\nm.m3u8",
            "#EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=123\nm.m3u8",
            "#EXT-X-SESSION-KEY:METHOD=AES-128\n#EXT-X-STREAM-INF:BANDWIDTH=9\nm.m3u8",
        ] {
            assert!(
                parse(BASE, &format!("#EXTM3U\n{lines}")).is_err(),
                "{lines}"
            );
        }
        assert!(parse(BASE, "part.ts\n#EXT-X-ENDLIST").is_err());
    }

    #[test]
    fn delegates_all_fetched_urls_to_the_network_policy() {
        for body in [
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=123\nfile:///local.m3u8".to_owned(),
            format!(
                "{MEDIA}#EXT-X-MAP:URI=\"file:///init.mp4\"\n#EXTINF:2,\na.m4s\n#EXT-X-ENDLIST"
            ),
            format!("{MEDIA}#EXTINF:2,\na.ts\n#EXTINF:3,\nfile:///local.ts\n#EXT-X-ENDLIST"),
        ] {
            assert!(parse(BASE, &body).is_err());
        }
    }

    #[test]
    fn bounds_master_variants_and_expanded_relative_urls() {
        let variants = "#EXT-X-STREAM-INF:BANDWIDTH=1\na.m3u8\n".repeat(257);
        assert!(matches!(
            parse(BASE, &format!("#EXTM3U\n{variants}")),
            Err(Error::TooLarge)
        ));
        let base = format!("https://example.com/{}/index.m3u8", "a".repeat(700));
        let segments = "#EXTINF:1,\na.ts\n".repeat(6200);
        assert!(matches!(
            parse(&base, &format!("{MEDIA}{segments}#EXT-X-ENDLIST")),
            Err(Error::TooLarge)
        ));
    }

    #[test]
    fn limits_url_count() {
        let segments = "#EXTINF:1,\na.ts\n".repeat(MAX_URLS + 1);
        assert!(matches!(
            parse(BASE, &format!("{MEDIA}{segments}#EXT-X-ENDLIST")),
            Err(Error::TooLarge)
        ));
    }
}
