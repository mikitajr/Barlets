//! Release dates refer to published tags, never to the user's install date.
//! This catalog travels with the binary and does not participate in update selection.
use super::{REPOSITORY, Version};
use chrono::NaiveDate;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Release {
    V0110,
    V019,
    V018,
    V017,
    V016,
    V015,
    V014,
    V013,
}
impl Release {
    pub const ALL: [Self; 8] = [
        Self::V0110,
        Self::V019,
        Self::V018,
        Self::V017,
        Self::V016,
        Self::V015,
        Self::V014,
        Self::V013,
    ];
    pub fn current() -> Option<Self> {
        let version = Version::current();
        Self::ALL.into_iter().find(|r| r.version() == version)
    }
    pub fn version(self) -> Version {
        match self {
            Self::V0110 => Version([0, 1, 10]),
            Self::V019 => Version([0, 1, 9]),
            Self::V018 => Version([0, 1, 8]),
            Self::V017 => Version([0, 1, 7]),
            Self::V016 => Version([0, 1, 6]),
            Self::V015 => Version([0, 1, 5]),
            Self::V014 => Version([0, 1, 4]),
            Self::V013 => Version([0, 1, 3]),
        }
    }

    pub fn published(self) -> Option<NaiveDate> {
        match self {
            Self::V0110 | Self::V019 | Self::V018 => NaiveDate::from_ymd_opt(2027, 1, 2),
            Self::V017 => NaiveDate::from_ymd_opt(2027, 1, 1),
            Self::V016 | Self::V015 | Self::V014 => NaiveDate::from_ymd_opt(2026, 12, 31),
            Self::V013 => NaiveDate::from_ymd_opt(2026, 12, 29),
        }
    }

    pub fn url(self) -> Option<String> {
        self.published()?;
        Some(format!(
            "https://github.com/{REPOSITORY}/releases/tag/v{}",
            self.version()
        ))
    }

    pub fn newer(self) -> Option<Self> {
        Self::ALL
            .windows(2)
            .find(|pair| pair[1] == self)
            .map(|p| p[0])
    }
    pub fn older(self) -> Option<Self> {
        Self::ALL
            .windows(2)
            .find(|pair| pair[0] == self)
            .map(|p| p[1])
    }
}
