//! A source selection limit, never a request to resize or upscale a recording.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Hd,
    #[default]
    FullHd,
    Qhd,
    Uhd,
    Best,
}

impl Quality {
    pub const ALL: [Self; 5] = [Self::Hd, Self::FullHd, Self::Qhd, Self::Uhd, Self::Best];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hd => "720p",
            Self::FullHd => "1080p",
            Self::Qhd => "1440p",
            Self::Uhd => "2160p",
            Self::Best => crate::tr!(quality_best),
        }
    }

    /// Only advertise routes where the backend can actually select video variants.
    pub fn available(url: &str) -> bool {
        let Ok(url) = super::validate(url) else {
            return false;
        };
        Self::for_normalized(&url)
    }

    pub(super) fn for_normalized(url: &str) -> bool {
        let path = url.split(['?', '#']).next().unwrap_or_default();
        path.get(path.len().saturating_sub(5)..)
            .is_some_and(|s| s.eq_ignore_ascii_case(".m3u8"))
            || super::platforms::quality_available(url)
            || super::sites::quality_available(url)
            || super::social::quality_available(url)
    }

    pub(super) const fn cap(self) -> Option<u32> {
        match self {
            Self::Hd => Some(720),
            Self::FullHd => Some(1080),
            Self::Qhd => Some(1440),
            Self::Uhd => Some(2160),
            Self::Best => None,
        }
    }

    /// Known resolutions always outrank unspecified ones. Unknown metadata stays
    /// usable only as a last resort; it cannot establish that a cap was exceeded.
    pub(super) fn rank(self, height: Option<u32>, rate: u64) -> Option<(u32, u64)> {
        let height = height.filter(|h| *h > 0).unwrap_or(0);
        if self.cap().is_some_and(|cap| height > cap) {
            None
        } else {
            Some((height, rate))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_keep_every_lower_resolution_without_upscaling() {
        for quality in Quality::ALL {
            let heights = [144, 240, 360, 480, 720, 1080, 1440, 2160, 4320];
            let selected = heights
                .into_iter()
                .filter_map(|h| quality.rank(Some(h), 1).map(|rank| (rank, h)))
                .max()
                .unwrap()
                .1;
            assert_eq!(selected, quality.cap().unwrap_or(4320));
            assert!(quality.rank(Some(144), 0).is_some());
        }
        assert_eq!(Quality::default(), Quality::FullHd);
        assert!(Quality::Hd.rank(Some(1080), 0).is_none());
        assert!(Quality::Hd.rank(None, 0) < Quality::Hd.rank(Some(240), 0));
        for quality in Quality::ALL {
            let text = serde_json::to_string(&quality).unwrap();
            assert_eq!(serde_json::from_str::<Quality>(&text).unwrap(), quality);
        }
    }

    #[test]
    fn only_supported_video_routes_offer_the_control() {
        for url in [
            "https://www.youtube.com/watch?v=BaW_jenozKc",
            "https://example.org/a.m3u8?x=1",
        ] {
            assert!(Quality::available(url), "{url}");
        }
        for url in [
            "",
            "file:///movie.m3u8",
            "https://example.org/a.mp4",
            "https://soundcloud.com/artist/title",
            "https://imgur.com/a/TcBmP",
            "https://example.org/a.jpg",
        ] {
            assert!(!Quality::available(url), "{url}");
        }
    }
}
