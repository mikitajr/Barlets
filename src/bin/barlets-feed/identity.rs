//! Match public account metadata from the native clients to local quota reports.
//! Keep addresses separate from serialized reports. Never persist home paths,
//! conversations or client login identifiers.
//! The random salt belongs to this local quota cache. It never leaves this process
//! except for its own file, and is independent of the optional daily statistics.
use super::{Profile, Result, Value, storage};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

fn salt_in(root: &Path) -> io::Result<[u8; 32]> {
    fs::create_dir_all(root)?;
    let mut file = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("quota-salt.v1"))?;
    file.lock()?;
    let mut salt = [0; 32];
    match file.metadata()?.len() {
        32 => file.read_exact(&mut salt)?,
        0 => {
            // SAFETY: the preferred system provider takes a null handle. The
            // output slice stays valid and has the exact length passed here.
            let status = unsafe {
                BCryptGenRandom(
                    std::ptr::null_mut(),
                    salt.as_mut_ptr(),
                    salt.len() as u32,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            if status < 0 {
                return Err(io::Error::other("Cannot create a quota salt"));
            }
            file.write_all(&salt)?;
        }
        _ => return Err(io::Error::other("Invalid local quota salt")),
    }
    Ok(salt)
}
pub(super) fn salt() -> Result<[u8; 32]> {
    storage::folder()
        .and_then(|root| salt_in(&root))
        .map_err(|_| "Cannot open local quota cache")
}

fn local_key(salt: &[u8; 32], provider: &str, data: &[u8]) -> Option<Profile> {
    let digest = Sha256::new()
        .chain_update(b"Barlets/local-quota/v1\0")
        .chain_update(salt)
        .chain_update(provider)
        .chain_update([0])
        .chain_update(data)
        .finalize();
    let value = u128::from_be_bytes(digest[..16].try_into().ok()?);
    Profile::new(
        &format!("local-{value:032x}"),
        &format!("#{:04X}", value & 0xffff),
    )
}

fn account(provider: &str, address: &str, salt: &[u8; 32]) -> Option<Profile> {
    if address.len() > 320 || address.contains(|c: char| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (user, domain) = address.split_once('@')?;
    if user.is_empty() || domain.is_empty() || domain.contains('@') {
        return None;
    }
    let mut profile = local_key(salt, provider, address.to_ascii_lowercase().as_bytes())?;
    profile.set_email(Some(address));
    Some(profile)
}

fn field(value: &Value) -> Option<&str> {
    let v = value.as_str()?;
    (!v.trim().is_empty() && v.len() <= 512 && !v.contains(char::is_control)).then_some(v)
}

// The person and the quota owner can differ. The client can expose the same
// email across several workspaces, and several people can share one workspace.
pub(super) fn codex_identity(result: &Value, salt: &[u8; 32]) -> Option<Profile> {
    let who = &result["account"];
    (who["type"] == "chatgpt").then_some(())?;
    let mut profile = match field(&result["userId"]) {
        Some(id) => {
            let mut profile = local_key(salt, "codex-user", id.as_bytes())?;
            profile.set_email(who["email"].as_str());
            profile
        }
        None => account("codex", who["email"].as_str()?, salt)?,
    };
    if let Some(name) = field(&who["workspaceName"]) {
        profile.hint = Some(
            local_key(
                salt,
                "codex-context",
                format!("{}\0{name}", profile.id).as_bytes(),
            )?
            .id,
        );
    }
    Some(profile)
}

/// Consume the opaque owner before passing the response to the quota parser.
/// A workspace rename does not change the durable ID when the owner is known.
pub(super) fn codex_owner(
    raw: &mut Value,
    identity: Option<Profile>,
    salt: &[u8; 32],
) -> Result<Option<Profile>> {
    let owner = raw
        .get_mut("result")
        .and_then(Value::as_object_mut)
        .and_then(|o| o.remove("accountId"));
    let Some(profile) = identity else {
        return Ok(None);
    };
    let hint = profile.hint.as_ref().unwrap_or(&profile.id);
    let mut result = if let Some(owner) = owner.filter(|o| !o.is_null()) {
        let owner = field(&owner).ok_or("Malformed Codex quota owner")?;
        local_key(
            salt,
            "codex-owner",
            format!("{}\0{owner}", profile.id).as_bytes(),
        )
        .ok_or("Cannot name Codex profile")?
    } else {
        Profile::new(hint, &profile.label).ok_or("Cannot name Codex account")?
    };
    result.hint = Some(hint.clone());
    result.set_email(profile.email());
    Ok(Some(result))
}

pub(super) fn agy_identity(bytes: &[u8], salt: &[u8; 32]) -> Option<Profile> {
    let line = std::str::from_utf8(bytes)
        .ok()?
        .trim()
        .strip_prefix("Signed in as ")?;
    if line.contains(['\n', '\r']) || line.matches('@').count() != 1 {
        return None;
    }
    account("antigravity", line.split_ascii_whitespace().next()?, salt)
}

// Claude supplies separate status lines in independently configured homes.
// A session_id identifies a conversation, and must never be treated as an account.
pub(super) fn claude_home(path: &Path, salt: &[u8; 32]) -> Option<Profile> {
    use std::path::Component;
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return None;
    }
    let normalized = path.to_str()?.replace('/', "\\").to_lowercase();
    local_key(salt, "claude", normalized.trim_end_matches('\\').as_bytes())
}

pub(super) fn confirmed(
    mut before: Option<Profile>,
    mut after: Option<Profile>,
) -> Result<Option<Profile>> {
    // Missing optional metadata must not discard an otherwise verified quota.
    if let (Some(a), Some(b)) = (&mut before, &mut after)
        && (a.email().is_none() || b.email().is_none())
    {
        a.set_email(None);
        b.set_email(None);
    }
    if before != after {
        return Err("Client changed accounts during the quota check");
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn confirmed_display_email_follows_the_codex_owner_and_antigravity_profile_only() {
        let salt = [42; 32];
        for id in [Value::Null, json!("same-person")] {
            let codex = |email: Value| {
                codex_identity(
                    &json!({"userId": id, "account":{"type":"chatgpt","email":email,
                    "workspaceName":"Personal"}}),
                    &salt,
                )
            };
            let a = codex(json!("desk+1@work.example")).unwrap();
            let mut raw = json!({"result":{"accountId":"owner"}});
            let owner = codex_owner(&mut raw, Some(a.clone()), &salt)
                .unwrap()
                .unwrap();
            assert_ne!(a.id, owner.id);
            assert_eq!(owner.email(), Some("desk+1@work.example"));
            assert!(!format!("{owner:?}").contains('@'));
            assert!(!serde_json::to_string(&owner).unwrap().contains('@'));
            if !id.is_null() {
                let missing = codex(Value::Null).unwrap();
                assert_eq!(missing.id, a.id);
                assert_eq!(missing.email(), None);
                let partial = confirmed(Some(a.clone()), Some(missing)).unwrap().unwrap();
                assert_eq!(partial.email(), None);
                assert!(confirmed(Some(a), codex(json!("other@home.example"))).is_err());
                for malformed in [
                    "noat",
                    "x@@domain",
                    "me@bad\nname",
                    "a@\u{202e}reversed.example",
                ] {
                    assert_eq!(codex(json!(malformed)).unwrap().email(), None);
                }
            }
        }
        let agy = agy_identity(b"Signed in as me@home.example (Plan).\r\n", &salt).unwrap();
        assert_eq!(agy.email(), Some("me@home.example"));
        assert!(!serde_json::to_string(&agy).unwrap().contains('@'));
    }

    #[test]
    fn only_a_confirmed_client_identity_creates_a_local_key() {
        let salt = [12; 32];
        let codex = |id: &str| {
            codex_identity(
                &json!({"account":{"type":"chatgpt","email":id,"planType":"pro"}}),
                &salt,
            )
        };
        let a = codex("one@example.org").unwrap();
        let same = codex("One@EXAMPLE.org").unwrap();
        let other = codex("two@example.org").unwrap();
        assert_eq!(a, same);
        assert_eq!(same.email(), Some("One@EXAMPLE.org"));
        assert_ne!(a, other);
        assert_ne!(
            a,
            local_key(&[13; 32], "codex", b"one@example.org").unwrap()
        );
        assert_ne!(
            a,
            local_key(&salt, "antigravity", b"one@example.org").unwrap()
        );
        assert!(a.id.starts_with("local-"));
        assert!(!a.id.contains("example"));
        assert!(a.label.starts_with('#') && a.label.len() == 5);
        assert!(codex(" ").is_none());
        assert!(codex("unusable").is_none());
        assert!(
            codex_identity(
                &json!({"account":{"type":"apiKey","email":"a@example.org"}}),
                &salt
            )
            .is_none()
        );
        assert!(codex_identity(&json!({"account":null}), &salt).is_none());
    }
    #[test]
    fn official_status_line_never_uses_conversation_or_unstructured_text() {
        let salt = [1; 32];
        let ok = agy_identity(b"Signed in as me@example.org (Plan X).\r\n", &salt).unwrap();
        assert_eq!(
            agy_identity(b"Signed in as me@example.org\n", &salt),
            Some(ok.clone())
        );
        assert_eq!(
            agy_identity(b"Signed in as ME@EXAMPLE.ORG (New plan).", &salt),
            Some(ok)
        );
        for text in [
            "Logged out",
            "Signed in as",
            "Signed in as @example.org",
            "Signed in as a@@b",
            "Other: me@example.org",
            "Signed in as first@example.org\nSigned in as other@example.org",
            "Signed in as me@example.org and user@example.org",
        ] {
            assert!(agy_identity(text.as_bytes(), &salt).is_none());
        }
    }
    #[test]
    fn a_local_alias_does_not_depend_on_the_manager_or_directory_contents() {
        let root =
            std::env::temp_dir().join(format!("barlets-quota-alias-test-{}", std::process::id()));
        let _ = std::fs::create_dir(&root);
        let a = salt_in(&root).unwrap();
        let b = salt_in(&root).unwrap();
        assert_eq!(a, b);
        assert_ne!([0; 32], a);
        std::fs::remove_file(root.join("quota-salt.v1")).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
}
