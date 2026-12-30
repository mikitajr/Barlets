//! Pure transformations for the private dashboard.
use super::dashboard::{Count, Data, Day, Release};
use serde::Deserialize;
use std::collections::BTreeMap;

pub fn owner_matches(identity: Option<&str>, owner: Option<&str>) -> bool {
    let (Some(email), Some(owner)) = (identity, owner) else {
        return false;
    };
    let owner = owner.trim();
    owner.contains('@') && owner.is_ascii() && email.eq_ignore_ascii_case(owner)
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    download_count: u64,
}

pub fn github_page(bytes: &[u8]) -> Option<Vec<Release>> {
    let rows: Vec<GitHubRelease> = serde_json::from_slice(bytes).ok()?;
    Some(
        rows.into_iter()
            .filter(|r| !r.draft)
            .filter_map(|row| {
                let mut counts = Release {
                    tag: row.tag_name,
                    ..Default::default()
                };
                let mut found = false;
                for a in row.assets {
                    match a.name.as_str() {
                        "BarletsSetup-x64.exe" => counts.exe = a.download_count,
                        "Barlets-portable-x64.zip" => counts.zip = a.download_count,
                        _ => continue,
                    }
                    found = true;
                }
                found.then_some(counts)
            })
            .collect(),
    )
}

#[derive(Default, Deserialize)]
pub struct Bucket {
    day: i64,
    app_version: String,
    distribution: String,
    reporting: u64,
    active: u64,
    first_seen: u64,
    launches: u64,
    m0: u64,
    m1: u64,
    m2: u64,
    m3: u64,
    m4: u64,
    m5: u64,
    m6: u64,
    m7: u64,
}

fn counts(items: BTreeMap<String, u64>) -> Vec<Count> {
    items
        .into_iter()
        .map(|(label, count)| Count { label, count })
        .collect()
}

pub fn aggregate(today: i64, days: u32, rows: Vec<Bucket>) -> Data {
    let mut daily = BTreeMap::<i64, Day>::new();
    let mut versions = BTreeMap::new();
    let mut packages = BTreeMap::new();
    let mut modules = [
        "Плеер",
        "Устройства",
        "Лимиты AI",
        "Микшер",
        "Микрофон",
        "Скорость сети",
        "Загрузки",
        "Настройки",
    ]
    .map(|s| Count {
        label: s.into(),
        count: 0,
    });
    for row in rows {
        let d = daily.entry(row.day).or_default();
        d.day = row.day;
        d.reporting += row.reporting;
        d.active += row.active;
        d.first_seen += row.first_seen;
        d.launches += row.launches;
        *versions.entry(row.app_version).or_default() += row.reporting;
        let package = match row.distribution.as_str() {
            "installed" => "Установка",
            "portable" => "Portable",
            _ => "Без установки",
        };
        *packages.entry(package.into()).or_default() += row.reporting;
        let values = [
            row.m0, row.m1, row.m2, row.m3, row.m4, row.m5, row.m6, row.m7,
        ];
        for (m, n) in modules.iter_mut().zip(values) {
            m.count += n;
        }
    }
    Data {
        today,
        days,
        daily: daily.into_values().collect(),
        versions: counts(versions),
        packages: counts(packages),
        modules: modules.into(),
        ..Data::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_verified_owner_can_view_statistics() {
        assert!(!owner_matches(None, Some("owner@example.invalid")));
        assert!(!owner_matches(Some("owner@example.invalid"), None));
        assert!(!owner_matches(Some(""), Some("")));
        assert!(!owner_matches(
            Some("other@example.invalid"),
            Some("owner@example.invalid")
        ));
        assert!(!owner_matches(
            Some("owner@example.invalid.test"),
            Some("owner@example.invalid")
        ));
        assert!(owner_matches(
            Some("Owner@EXAMPLE.invalid"),
            Some("owner@example.invalid")
        ));
    }

    #[test]
    fn downloads_only_count_published_packages() {
        let real = json!({"tag_name":"v1.2.3","draft":false,"assets":[
            {"name":"BarletsSetup-x64.exe","download_count":9},
            {"name":"Barlets-portable-x64.zip","download_count":5},
            {"name":"barlets-stable.json","download_count":620},
            {"name":"SHA256SUMS.txt","download_count":42}]});
        let mut hidden = real.clone();
        hidden["draft"] = true.into();
        let data = github_page(serde_json::to_string(&[hidden, real]).unwrap().as_bytes()).unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!((&*data[0].tag, data[0].exe, data[0].zip), ("v1.2.3", 9, 5));
        assert!(github_page(b"{}").is_none());
    }

    #[test]
    fn buckets_across_packages_keep_daily_totals_and_feature_counts() {
        let mut data = aggregate(
            99,
            7,
            vec![
                Bucket {
                    day: 99,
                    reporting: 4,
                    active: 3,
                    first_seen: 2,
                    launches: 9,
                    m0: 2,
                    m3: 1,
                    m5: 1,
                    m6: 2,
                    app_version: "0.1.4".into(),
                    distribution: "installed".into(),
                    ..Default::default()
                },
                Bucket {
                    day: 99,
                    reporting: 1,
                    active: 1,
                    first_seen: 0,
                    launches: 0,
                    m1: 1,
                    m2: 1,
                    m4: 1,
                    m7: 1,
                    app_version: "0.1.4".into(),
                    distribution: "portable".into(),
                    ..Default::default()
                },
                Bucket {
                    day: 94,
                    reporting: 1,
                    active: 0,
                    first_seen: 0,
                    launches: 1,
                    app_version: "0.1.3".into(),
                    distribution: "standalone".into(),
                    ..Default::default()
                },
            ],
        );
        assert_eq!(data.daily.len(), 2);
        let last = data.daily.pop().unwrap();
        assert_eq!(
            (
                last.day,
                last.reporting,
                last.active,
                last.first_seen,
                last.launches
            ),
            (99, 5, 4, 2, 9)
        );
        assert_eq!(
            data.versions
                .iter()
                .find(|r| r.label == "0.1.4")
                .unwrap()
                .count,
            5
        );
        assert_eq!(data.packages.len(), 3);
        assert_eq!(
            data.modules.iter().map(|m| m.count).collect::<Vec<_>>(),
            [2, 1, 1, 1, 1, 1, 2, 1]
        );
    }
}
