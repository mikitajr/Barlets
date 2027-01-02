use super::*;
use crate::model::QuotaStyle;
mod looks;
pub(super) use looks::short_label;
#[cfg(test)]
mod tests;
use crate::quota::countdown;
use chrono::{DateTime, Local};

pub(super) fn local(t: i64) -> String {
    DateTime::from_timestamp(t, 0)
        .map(|d| {
            d.with_timezone(&Local)
                .format(crate::tr!(quota_reset_date))
                .to_string()
        })
        .unwrap_or_default()
}

#[test]
fn each_catalog_has_a_valid_local_reset_date() {
    use crate::i18n::{Language, set_language};
    for language in Language::ALL {
        set_language(language);
        let reset = local(1_700_000_000);
        assert!(reset.contains(':'), "{language:?} {reset}");
    }
    set_language(Language::Ru);
}
const FOOT: i32 = 8;
#[derive(Clone, Copy)]
struct Group<'a> {
    provider: usize,
    snapshot: Option<&'a Snapshot>,
    can_refresh: bool,
    start: usize,
    count: usize,
}
impl Group<'_> {
    fn height(self, style: QuotaStyle) -> i32 {
        style.height(self.count)
    }
}
impl QuotaStyle {
    fn header(self) -> i32 {
        match self {
            Self::Grid => 46,
            _ => 50,
        }
    }
    fn height(self, n: usize) -> i32 {
        match self {
            Self::Ink => 53 + 27 * n as i32,
            Self::Slate => 46 + 41 * n as i32,
            Self::Grid => 42 + 25 * n as i32,
            Self::Pairs => 45 + 77 * n.div_ceil(2) as i32,
            Self::Paper => 53 + 28 * n as i32,
        }
    }
    pub(super) fn width(self) -> i32 {
        match self {
            Self::Slate => 358,
            Self::Grid => 380,
            _ => 390,
        }
    }
}
impl Ui {
    // One page normally fits every installed provider. Only paginate on small displays
    // or when a provider reports many independent model pools.
    fn pages(&self) -> Vec<Vec<Group<'_>>> {
        let mut pages = vec![Vec::new()];
        let limit = if self.max_height < 220 {
            670
        } else {
            self.max_height.min(1200)
        };
        let style = self.cfg.quota_style;
        let body = limit - style.header() - FOOT - 32;
        let mut used = 0;
        for provider in self.provider_ids() {
            let mut profiles = self.provider_snapshots(provider);
            // A discovered client without any data still has a header and can
            // request its first reading. An imported profile has its own rows.
            let mut refresh_assigned = false;
            for snapshot in std::iter::once(profiles.next()).chain(profiles.map(Some)) {
                let can_refresh = !refresh_assigned && self.profile_can_refresh(provider, snapshot);
                refresh_assigned |= can_refresh;
                let n = snapshot.map_or(0, |s| s.rows.len());
                // Trends are drawn inside each existing meter. The page layout
                // is independent of evidence, refreshes and pointer position.
                let mut start = 0;
                loop {
                    let mut count = n - start;
                    if used > 0 && style.height(count) + used > body {
                        pages.push(Vec::new());
                        used = 0;
                    }
                    while count > 1 && style.height(count) > body {
                        count -= 1;
                    }
                    pages.last_mut().unwrap().push(Group {
                        provider,
                        snapshot,
                        can_refresh,
                        start,
                        count,
                    });
                    used += style.height(count);
                    start += count;
                    if start == n {
                        break;
                    }
                }
            }
        }
        pages
    }
    pub(super) fn limit_height(&self) -> i32 {
        let pages = self.pages();
        if pages[0].is_empty() {
            return 118;
        }
        self.cfg.quota_style.header()
            + FOOT
            + pages[self.group % pages.len()]
                .iter()
                .map(|g| g.height(self.cfg.quota_style))
                .sum::<i32>()
            + if pages.len() > 1 || !self.status.is_empty() || self.demo {
                32
            } else {
                0
            }
    }
    pub(super) fn limits(&self, p: &mut Paint) {
        let pages = self.pages();
        let index = self.group % pages.len();
        self.styled_limits(p, &pages[index], index, pages.len());
    }
}
