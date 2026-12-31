//! Optional local display metadata, separate from portable quota reports.
use super::{MAX_PROFILES, Profile, Snapshot, bounded, fs, io, write_atomic};
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "profile-emails.dpapi";
const RETENTION: i64 = 30 * 86_400;

#[derive(Serialize, Deserialize)]
struct Entry {
    provider: String,
    id: String,
    captured: i64,
    email: String,
}

/// Scope display metadata to this Windows account. Failure leaves quota
/// readings usable, and there is no fallback to a plain-text copy.
fn protect_display_data(bytes: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };

    let blob = |v: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: v.len() as u32,
        pbData: v.as_ptr().cast_mut(),
    };
    if bytes.is_empty() || bytes.len() as u64 > super::super::LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let input = blob(bytes);
    let context = blob(b"Barlets/ProfileDisplay/1");
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI reads both counted byte buffers for this call only and
    // returns a LocalAlloc-owned buffer that we copy before releasing it.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                &context,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &context,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if out.pbData.is_null() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let result = if (1..=super::super::LIMIT).contains(&u64::from(out.cbData)) {
            Ok(std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec())
        } else {
            Err(io::ErrorKind::InvalidData.into())
        };
        LocalFree(out.pbData.cast());
        result
    }
}

fn supported(provider: &str) -> bool {
    matches!(provider, "codex" | "antigravity")
}

fn recent(captured: i64, now: i64) -> bool {
    (-60..RETENTION).contains(&now.saturating_sub(captured))
}

fn read(root: &Path, now: i64) -> Vec<Entry> {
    let Ok(data) = fs::File::open(root.join(FILE)).and_then(bounded) else {
        return Vec::new();
    };
    let Ok(clear) = protect_display_data(&data, false) else {
        return Vec::new();
    };
    let mut entries = serde_json::from_slice::<Vec<Entry>>(&clear).unwrap_or_default();
    entries.retain(|e| {
        supported(&e.provider)
            && Profile::valid_id(&e.id)
            && Profile::valid_email(&e.email)
            && recent(e.captured, now)
    });
    entries.truncate(2 * MAX_PROFILES);
    entries
}

pub(super) fn attach(root: &Path, reports: &mut [Snapshot]) {
    for entry in read(root, chrono::Utc::now().timestamp()) {
        if let Some(report) = reports.iter_mut().find(|s| {
            entry.provider == s.provider
                && entry.captured == s.captured
                && s.profile_id() == Some(&entry.id)
        }) && let Some(p) = &mut report.profile
        {
            p.set_email(Some(&entry.email));
        }
    }
}

pub(super) fn record(root: &Path, report: &Snapshot) -> io::Result<()> {
    if !supported(&report.provider) {
        return Ok(());
    }
    let now = chrono::Utc::now().timestamp();
    let mut entries = read(root, now);
    let profiles = root.join("profiles");
    entries.retain(|e| {
        (e.provider != report.provider || report.profile_id() != Some(&e.id))
            && profiles
                .join(format!("{}.{}.json", e.provider, e.id))
                .is_file()
    });
    if recent(report.captured, now)
        && let Some(p) = &report.profile
        && let Some(email) = p.email()
    {
        entries.truncate(2 * MAX_PROFILES - 1);
        entries.push(Entry {
            provider: report.provider.clone(),
            id: p.id.clone(),
            captured: report.captured,
            email: email.to_owned(),
        });
    }
    let path = root.join(FILE);
    if entries.is_empty() {
        if path.try_exists()? {
            fs::remove_file(path)?;
        }
    } else {
        let sealed = protect_display_data(&serde_json::to_vec(&entries)?, true)?;
        write_atomic(&path, &sealed)?;
    }
    Ok(())
}
