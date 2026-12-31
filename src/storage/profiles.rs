mod emails;
use super::{CLIENTS, Snapshot, bounded, folder, valid_snapshot, write_atomic};
use crate::quota::Profile;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

const MAX_PROFILES: usize = 16;
const MAX_ENTRIES: usize = 2 * CLIENTS.len() * MAX_PROFILES;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    Import,
    StatusLine,
    Refresh,
}

fn load(path: &Path, provider: &str, key: Option<&str>) -> io::Result<Option<Snapshot>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let Ok(mut snapshot) = serde_json::from_slice::<Snapshot>(&bounded(file)?) else {
        return Ok(None);
    };
    if snapshot.provider != provider || (key.is_some() && snapshot.profile_id() != key) {
        return Err(io::Error::other("Snapshot key mismatch"));
    }
    if !valid_snapshot(provider, &snapshot) {
        return Ok(None);
    }
    if let Some(profile) = &mut snapshot.profile {
        profile.active = key.is_none();
    }
    Ok(Some(snapshot))
}

pub fn snapshot(provider: &str) -> Option<Snapshot> {
    if !CLIENTS.iter().any(|c| c.0 == provider) {
        return None;
    }
    load(&super::file(provider).ok()?, provider, None).ok()?
}

fn index(dir: &Path) -> io::Result<BTreeMap<&'static str, BTreeSet<String>>> {
    let mut keys = BTreeMap::new();
    for entry in fs::read_dir(dir)?.take(MAX_ENTRIES).flatten() {
        let name = entry.file_name();
        let Some((provider, id)) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .and_then(|s| s.split_once('.'))
        else {
            continue;
        };
        let Some(&(provider, _)) = CLIENTS.iter().find(|c| c.0 == provider) else {
            continue;
        };
        if Profile::valid_id(id) && entry.file_type().is_ok_and(|t| t.is_file()) {
            keys.entry(provider)
                .or_insert_with(BTreeSet::new)
                .insert(id.to_owned());
        }
    }
    Ok(keys)
}

pub fn snapshots() -> Vec<Snapshot> {
    folder().map_or_else(|_| Vec::new(), |root| snapshots_in(&root))
}

/// Read quotas and local display labels from the same data directory.
pub fn snapshots_in(root: &Path) -> Vec<Snapshot> {
    let dir = root.join("profiles");
    let mut index = index(&dir).unwrap_or_default();
    let mut result = Vec::new();
    for (provider, _) in CLIENTS {
        let mut primary = load(&root.join(format!("{provider}.json")), provider, None)
            .ok()
            .flatten();
        let mut others = Vec::new();
        for id in index
            .remove(provider)
            .into_iter()
            .flatten()
            .take(MAX_PROFILES)
        {
            let path = dir.join(format!("{provider}.{id}.json"));
            let Ok(Some(mut named)) = load(&path, provider, Some(&id)) else {
                continue;
            };
            if let Some(main) = &mut primary
                && main.profile_id() == Some(id.as_str())
            {
                // A later pipe import can change the label in the same second.
                if named.captured >= main.captured {
                    if let Some(p) = &mut named.profile {
                        p.active = true;
                    }
                    *main = named;
                }
            } else {
                others.push(named);
            }
        }
        result.extend(primary);
        result.extend(others);
    }
    emails::attach(root, &mut result);
    result
}

/// Returns false when a status-line redraw would republish the same data.
pub fn publish_snapshot(snapshot: &Snapshot, mode: Publication) -> io::Result<bool> {
    publish(&folder()?, snapshot, mode)
}

// Assigned only on first sight, under the same lock as publication. Do not
// derive user-visible ordinals from a hash, file enumeration or last use.
fn available_number(root: &Path, provider: &str) -> io::Result<usize> {
    let dir = root.join("profiles");
    if !dir.try_exists()? {
        return Ok(1);
    }
    let mut occupied = [false; MAX_PROFILES];
    for key in index(&dir)?
        .remove(provider)
        .into_iter()
        .flatten()
        .take(MAX_PROFILES)
    {
        let path = dir.join(format!("{provider}.{key}.json"));
        if let Ok(Some(report)) = load(&path, provider, Some(&key))
            && let Some(n) = report.profile.as_ref().and_then(Profile::local_number)
        {
            occupied[n - 1] = true;
        }
    }
    occupied
        .iter()
        .position(|v| !*v)
        .map(|i| i + 1)
        .ok_or_else(|| io::Error::other("Profile limit reached"))
}

fn publish(root: &Path, snapshot: &Snapshot, mode: Publication) -> io::Result<bool> {
    let provider = snapshot.provider.as_str();
    if !valid_snapshot(provider, snapshot) {
        return Err(io::Error::other("Invalid snapshot or profile"));
    }
    // Serialize the read/compare/replace across short-lived bridge processes.
    // The lock file stays put because atomic replacement changes the file handle.
    fs::create_dir_all(root)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("profiles.lock"))?;
    lock.lock()?;
    let main = root.join(format!("{provider}.json"));
    let key = snapshot.profile_id();
    let named = if let Some(id) = key {
        let dir = root.join("profiles");
        let path = dir.join(format!("{provider}.{id}.json"));
        if !path.try_exists()?
            && dir.try_exists()?
            && index(&dir)?
                .get(provider)
                .is_some_and(|ids| ids.len() >= MAX_PROFILES)
        {
            return Err(io::Error::other("Profile limit reached"));
        }
        Some(path)
    } else {
        None
    };
    let update_main = named.is_none() || mode == Publication::Refresh;
    let previous = if let Some(path) = &named {
        load(path, provider, key)?
    } else {
        None
    };
    let mut numbered;
    let snapshot = if let Some(p) = snapshot.profile.as_ref()
        && Profile::local_id(&p.id)
        && p.label.starts_with('#')
    {
        let n = match previous
            .as_ref()
            .and_then(|s| s.profile.as_ref()?.local_number())
        {
            Some(n) => n,
            None => available_number(root, provider)?,
        };
        numbered = snapshot.clone();
        if let Some(p) = numbered.profile.as_mut() {
            p.label = format!("#{n}");
        }
        &numbered
    } else {
        snapshot
    };
    // A named import is independent of every other key, including an unrelated
    // primary. Its own primary copy can still be newer than its named file.
    let primary = load(&main, provider, None);
    let primary = if update_main {
        primary?
    } else {
        primary.ok().flatten().filter(|s| s.profile_id() == key)
    };
    if mode == Publication::StatusLine
        && key.is_none()
        && primary.as_ref().and_then(|s| s.profile_id()).is_some()
    {
        // A redraw without an account key cannot prove it belongs to the CLI.
        return Ok(false);
    }
    if let Some(previous) = primary
        .into_iter()
        .chain(previous)
        .max_by_key(|s| s.captured)
    {
        if previous.captured > snapshot.captured {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "A more recent snapshot is already available",
            ));
        }
        if mode == Publication::StatusLine
            && previous.profile == snapshot.profile
            && recent_unchanged(&previous, snapshot)
        {
            return Ok(false);
        }
    }
    let bytes = serde_json::to_vec(snapshot)?;
    if bytes.len() as u64 > super::LIMIT {
        return Err(io::Error::other("Snapshot too large"));
    }
    // Persist the named copy before switching the primary pointer. An interrupted
    // refresh can leave a newer copy, which snapshots_in coalesces by key.
    if let Some(path) = named {
        write_atomic(&path, &bytes)?;
    }
    if update_main {
        write_atomic(&main, &bytes)?;
    }
    // Optional display metadata must never block a valid quota update.
    // Keep this inside the publication lock to serialize concurrent clients.
    let _ = emails::record(root, snapshot);
    Ok(true)
}

fn recent_unchanged(previous: &Snapshot, current: &Snapshot) -> bool {
    (0..60).contains(&current.captured.saturating_sub(previous.captured))
        && previous.rows.len() == current.rows.len()
        && previous.rows.iter().zip(&current.rows).all(|(old, new)| {
            old.label == new.label
                && old.amount == new.amount
                && old.reset == new.reset
                && match (old.percent, new.percent) {
                    // JSON decoding can shift the least significant bit of a
                    // fraction. Keep empty and full readings exact.
                    (Some(a), Some(b)) if a > 0. && b > 0. && a < 100. && b < 100. => {
                        a.to_bits().abs_diff(b.to_bits()) <= 1
                    }
                    (a, b) => a == b,
                }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    #[test]
    fn redraw_dedup_survives_json_float_roundtrip_but_keeps_real_changes() {
        let data = json!({"quota":{"daily":{"remaining_fraction":0.0014}}});
        let mut current = Snapshot::from_json("antigravity", &data, 200).unwrap();
        let bytes = serde_json::to_vec(&current).unwrap();
        let mut previous: Snapshot = serde_json::from_slice(&bytes).unwrap();
        current.captured = 259;
        assert!(recent_unchanged(&previous, &current));
        current.captured = 260;
        assert!(!recent_unchanged(&previous, &current));
        current.captured = 259;
        current.rows[0].reset = Some(280);
        assert!(!recent_unchanged(&previous, &current));
        current.rows[0].reset = None;
        for (old, new) in [
            (0., f64::from_bits(1)),
            (100., f64::from_bits(100f64.to_bits() - 1)),
            (2., 2.001),
        ] {
            previous.rows[0].percent = Some(old);
            current.rows[0].percent = Some(new);
            assert!(!recent_unchanged(&previous, &current));
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("barlets-quotas-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn sample(id: &str, captured: i64) -> Snapshot {
        let data = json!({"windows":[{"period":"weekly","remainingPercent":33}]});
        let mut s = Snapshot::from_windows("codex", &data, captured).unwrap();
        if !id.is_empty() {
            s.profile = Some(Profile::new(id, "Test").unwrap());
        }
        s
    }

    fn keys(root: &Path) -> Vec<(String, bool, i64)> {
        snapshots_in(root)
            .into_iter()
            .map(|s| {
                let (id, active) = s
                    .profile
                    .map_or((String::new(), false), |p| (p.id, p.active));
                (id, active, s.captured)
            })
            .collect()
    }

    #[test]
    fn display_emails_match_only_their_own_saved_reading_and_do_not_change_old_reports() {
        let root = temp("display-account");
        let now = chrono::Utc::now().timestamp();
        let id = "local-00000000000000000000000000000001";
        let mut a = sample(id, now - 7_200);
        a.profile.as_mut().unwrap().label = "#1".into();
        publish(&root, &a, Publication::Refresh).unwrap();
        let old = fs::read(root.join("codex.json")).unwrap();
        let first = || snapshots_in(&root).remove(0).profile.unwrap();
        assert_eq!(first().email(), None);
        a.profile
            .as_mut()
            .unwrap()
            .set_email(Some("one@work.example"));
        publish(&root, &a, Publication::Refresh).unwrap();
        assert_eq!(first().email(), Some("one@work.example"));
        let private = fs::read(root.join("profile-emails.dpapi")).unwrap();
        assert!(!root.join("profile-emails.json").exists());
        assert!(!private.windows(8).any(|s| s == b"one@work"));
        assert_eq!(fs::read(root.join("codex.json")).unwrap(), old);
        let named = root.join(format!("profiles/codex.{id}.json"));
        assert_eq!(fs::read(&named).unwrap(), old);

        let mut b = sample("local-00000000000000000000000000000002", now);
        b.profile
            .as_mut()
            .unwrap()
            .set_email(Some("two@home.example"));
        publish(&root, &b, Publication::Refresh).unwrap();
        assert_eq!(first().email(), Some("two@home.example"));
        let inactive = snapshots_in(&root).remove(1);
        assert!(!inactive.fresh(now));
        assert_eq!(
            inactive.profile.as_ref().unwrap().email(),
            Some("one@work.example")
        );
        assert!(!inactive.profile.unwrap().active);

        // Imports may replace a reading, never select an address from JSON.
        let mut replacement = serde_json::to_value(&a).unwrap();
        replacement["profile"]["email"] = json!("foreign@wrong.example");
        let replacement: Snapshot = serde_json::from_value(replacement).unwrap();
        assert_eq!(replacement.profile.as_ref().unwrap().email(), None);
        publish(&root, &replacement, Publication::Import).unwrap();
        assert_eq!(
            snapshots_in(&root)[1].profile.as_ref().unwrap().email(),
            None
        );
        b.profile.as_mut().unwrap().set_email(None);
        publish(&root, &b, Publication::Refresh).unwrap();
        assert_eq!(first().email(), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn broken_expired_and_removed_profile_emails_do_not_follow_another_report() {
        let root = temp("old-emails");
        let cache = root.join("profile-emails.dpapi");
        let now = chrono::Utc::now().timestamp();
        let mut a = sample("office", now - 60);
        a.profile
            .as_mut()
            .unwrap()
            .set_email(Some("one@work.example"));
        publish(&root, &a, Publication::Refresh).unwrap();
        let first = || snapshots_in(&root).remove(0).profile.unwrap();
        let same_id_elsewhere = Snapshot {
            provider: "antigravity".into(),
            ..sample("office", now)
        };
        publish(&root, &same_id_elsewhere, Publication::Refresh).unwrap();
        assert_eq!(
            snapshots_in(&root)[1].profile.as_ref().unwrap().email(),
            None
        );
        let mut newer = a.clone();
        newer.captured = now;
        fs::write(root.join("codex.json"), serde_json::to_vec(&newer).unwrap()).unwrap();
        assert_eq!(first().email(), None);
        fs::write(&cache, b"{").unwrap();
        assert_eq!(first().email(), None);
        publish(&root, &newer, Publication::Refresh).unwrap();
        assert_eq!(first().email(), Some("one@work.example"));
        fs::remove_file(root.join("profiles/codex.office.json")).unwrap();
        publish(&root, &same_id_elsewhere, Publication::Refresh).unwrap();
        assert!(!cache.exists());
        // An older cached address is pruned even if its reading is retained.
        let mut expired = sample("old", now - 31 * 86400);
        expired
            .profile
            .as_mut()
            .unwrap()
            .set_email(Some("gone@old.example"));
        publish(&root, &expired, Publication::Import).unwrap();
        assert!(!cache.exists());
        assert!(
            snapshots_in(&root)
                .iter()
                .all(|s| s.profile.as_ref().unwrap().email().is_none())
        );
        publish(&root, &same_id_elsewhere, Publication::Refresh).unwrap();
        assert!(!cache.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn detected_profiles_get_stable_numbers_in_order_seen_even_after_a_switch_back() {
        let root = temp("switching");
        let account = |id: u8, timestamp| {
            let mut s = sample(&format!("local-{id:032x}"), timestamp);
            s.profile.as_mut().unwrap().label = "#ABCD".into();
            s
        };
        let row = |s: Snapshot| {
            let p = s.profile.unwrap();
            (p.label, p.active, s.captured)
        };
        publish(&root, &account(9, 100), Publication::Refresh).unwrap();
        publish(&root, &account(4, 105), Publication::Refresh).unwrap();
        assert_eq!(
            snapshots_in(&root).into_iter().map(row).collect::<Vec<_>>(),
            [("#2".into(), true, 105), ("#1".into(), false, 100)]
        );
        publish(&root, &account(9, 110), Publication::Refresh).unwrap();
        assert_eq!(
            snapshots_in(&root).into_iter().map(row).collect::<Vec<_>>(),
            [("#1".into(), true, 110), ("#2".into(), false, 105)]
        );
        let mut malformed = account(1, 111);
        malformed.profile.as_mut().unwrap().hint = Some("example@example.org".into());
        assert!(publish(&root, &malformed, Publication::Refresh).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn anonymous_status_redraw_does_not_replace_a_confirmed_primary() {
        let root = temp("named-status");
        publish(&root, &sample("local-cafe", 100), Publication::Refresh).unwrap();
        assert!(!publish(&root, &sample("", 130), Publication::StatusLine).unwrap());
        assert_eq!(keys(&root), [("local-cafe".to_string(), true, 100)]);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn explicit_refresh_keeps_previous_profiles_and_deduplicates_both_copies() {
        let root = temp("switch");
        publish(&root, &sample("alpha", 100), Publication::Refresh).unwrap();
        publish(&root, &sample("work", 88), Publication::Import).unwrap();
        publish(&root, &sample("beta", 110), Publication::Refresh).unwrap();
        let main = root.join("codex.json");
        let copy = root.join("profiles/codex.beta.json");
        assert_eq!(fs::read(&main).unwrap(), fs::read(&copy).unwrap());
        assert!(publish(&root, &sample("beta", 109), Publication::Refresh).is_err());
        assert!(publish(&root, &sample("alpha", 101), Publication::Refresh).is_err());
        // A crash between the two atomic replaces can leave a newer named copy.
        fs::write(&copy, serde_json::to_vec(&sample("beta", 120)).unwrap()).unwrap();
        assert_eq!(
            keys(&root),
            [
                ("beta".into(), true, 120),
                ("alpha".into(), false, 100),
                ("work".into(), false, 88)
            ]
        );
        publish(&root, &sample("", 130), Publication::Refresh).unwrap();
        assert_eq!(
            keys(&root),
            [
                ("".into(), false, 130),
                ("alpha".into(), false, 100),
                ("beta".into(), false, 120),
                ("work".into(), false, 88)
            ]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn named_files_must_match_their_keys_and_never_grant_active_status() {
        let root = temp("invalid");
        let dir = root.join("profiles");
        fs::create_dir(&dir).unwrap();
        let mut data = serde_json::to_value(sample("home", 101)).unwrap();
        data["profile"]["active"] = json!(true);
        for file in [
            "codex.work.json",
            "codex.home.json",
            "cursor.home.json",
            "unknown.home.json",
        ] {
            fs::write(dir.join(file), serde_json::to_vec(&data).unwrap()).unwrap();
        }
        fs::write(dir.join("codex.invalid.json"), b"{").unwrap();
        fs::write(
            dir.join("codex.big.json"),
            vec![b' '; super::super::LIMIT as usize + 1],
        )
        .unwrap();
        data["profile"] = json!({"id":"bad","label":"someone@example.org"});
        fs::write(
            dir.join("codex.bad.json"),
            serde_json::to_vec(&data).unwrap(),
        )
        .unwrap();
        assert_eq!(keys(&root), [("home".into(), false, 101)]);
        assert!(publish(&root, &sample("work", 200), Publication::Refresh).is_err());
        assert!(publish(&root, &sample("work", 200), Publication::Import).is_err());
        let mut bad = sample("home", 102);
        bad.rows.clear();
        assert!(publish(&root, &bad, Publication::Import).is_err());
        assert_eq!(keys(&root), [("home".into(), false, 101)]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_label_change_in_the_same_second_is_visible_and_keeps_the_active_key() {
        let root = temp("rename");
        let mut current = sample("home", 120);
        publish(&root, &current, Publication::Refresh).unwrap();
        assert!(!publish(&root, &current, Publication::StatusLine).unwrap());
        current.profile = Profile::new("home", "New label");
        assert!(publish(&root, &current, Publication::StatusLine).unwrap());
        assert!(!publish(&root, &current, Publication::StatusLine).unwrap());
        let all = snapshots_in(&root);
        fs::remove_dir_all(root).unwrap();
        current.profile.as_mut().unwrap().active = true;
        assert_eq!(all, [current]);
    }

    #[test]
    fn stale_imports_cannot_regress_a_newer_primary_even_if_the_copy_was_lost() {
        let root = temp("missing-copy");
        publish(&root, &sample("home", 120), Publication::Refresh).unwrap();
        fs::remove_file(root.join("profiles/codex.home.json")).unwrap();
        assert!(publish(&root, &sample("home", 110), Publication::Import).is_err());
        publish(&root, &sample("work", 100), Publication::Import).unwrap();
        let mut other = sample("home", 80);
        other.provider = "cursor".into();
        publish(&root, &other, Publication::Import).unwrap();
        assert_eq!(
            keys(&root),
            [
                ("home".into(), true, 120),
                ("work".into(), false, 100),
                ("home".into(), false, 80)
            ]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concurrent_publications_leave_the_newest_valid_copy() {
        let root = temp("concurrent");
        std::thread::scope(|scope| {
            for captured in [103, 105, 102, 107, 101, 106] {
                let path = &root;
                scope.spawn(move || {
                    if let Err(e) = publish(path, &sample("home", captured), Publication::Import) {
                        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
                    }
                });
            }
        });
        assert_eq!(keys(&root), [("home".into(), false, 107)]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn profile_cap_keeps_existing_keys_writable_and_sorted() {
        let root = temp("cap");
        for n in (0..MAX_PROFILES).rev() {
            publish(&root, &sample(&format!("p{n:02}"), 99), Publication::Import).unwrap();
        }
        assert!(publish(&root, &sample("overflow", 100), Publication::Import).is_err());
        publish(&root, &sample("p00", 120), Publication::Import).unwrap();
        let all = keys(&root);
        assert_eq!(all.len(), MAX_PROFILES);
        assert_eq!(all[0], ("p00".into(), false, 120));
        assert!(all.windows(2).all(|pair| pair[0].0 < pair[1].0));
        fs::remove_dir_all(root).unwrap();
    }
}
