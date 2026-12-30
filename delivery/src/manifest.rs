//! The shell never consumes URLs, commands or destination paths from GitHub.
use barlets::updates::{REPOSITORY, Version};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

pub const INSTALLER_NAME: &str = "BarletsSetup-x64.exe";
pub const MANIFEST_NAME: &str = "barlets-stable.json";
pub const MAX_BINARY: usize = 64 * 1024 * 1024;
pub const MAX_MANIFEST: usize = 16 * 1024;
const LIFETIME: u64 = 180 * 86400;
const PLATFORM: &str = "windows-x86_64";
const CHANNEL: &str = "stable";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyError {
    Invalid,
    BelowFloor(Version),
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub payload: String,
    pub signature: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    schema: u8,
    repository: String,
    channel: String,
    platform: String,
    pub version: Version,
    issued: u64,
    expires: u64,
    asset: String,
    pub size: usize,
    sha256: String,
}
impl Release {
    pub fn new(version: Version, now: u64, installer: &[u8]) -> Result<Self, Invalid> {
        if installer.is_empty() || installer.len() > MAX_BINARY {
            return Err(Invalid);
        }
        Ok(Self {
            schema: 1,
            repository: REPOSITORY.into(),
            channel: CHANNEL.into(),
            platform: PLATFORM.into(),
            version,
            issued: now,
            expires: now.checked_add(LIFETIME).ok_or(Invalid)?,
            asset: INSTALLER_NAME.into(),
            size: installer.len(),
            sha256: hex(&Sha256::digest(installer)),
        })
    }
    pub fn matches(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.size && self.sha256 == hex(&Sha256::digest(bytes))
    }
    /// Called through a read-only handle that denies writers and renames
    /// until CreateProcess has opened the exact same executable.
    pub fn matches_reader(&self, mut reader: impl std::io::Read) -> bool {
        let mut bytes = [0u8; 32 * 1024];
        let mut remaining = self.size;
        let mut hash = Sha256::new();
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => return remaining == 0 && self.sha256 == hex(&hash.finalize()),
                Ok(n) if n <= remaining => {
                    remaining -= n;
                    hash.update(&bytes[..n]);
                }
                _ => return false,
            }
        }
    }
    fn valid(&self, now: u64) -> bool {
        self.schema == 1
            && self.repository == REPOSITORY
            && self.channel == CHANNEL
            && self.platform == PLATFORM
            && self.issued > 0
            && self.issued <= now.saturating_add(300)
            && self.expires > now
            && self.expires > self.issued
            && self.expires - self.issued <= LIFETIME
            && self.asset == INSTALLER_NAME
            && (1..=MAX_BINARY).contains(&self.size)
            && decode::<32>(&self.sha256).is_some()
    }
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(out, "{b:02x}").expect("String write");
    }
    out
}
pub fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    fn nibble(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        }
    }
    if text.len() != N * 2 {
        return None;
    }
    let mut out = [0; N];
    for (n, pair) in text.as_bytes().chunks_exact(2).enumerate() {
        out[n] = nibble(pair[0])? * 16 + nibble(pair[1])?;
    }
    Some(out)
}
pub fn pinned() -> Result<VerifyingKey, Invalid> {
    let bytes = decode::<32>(env!("BARLETS_RELEASE_PUBLIC_KEY")).ok_or(Invalid)?;
    VerifyingKey::from_bytes(&bytes).map_err(|_| Invalid)
}
pub fn verify(
    document: &[u8],
    key: &VerifyingKey,
    now: u64,
    floor: Version,
) -> Result<Release, VerifyError> {
    use VerifyError::Invalid;
    if document.len() > MAX_MANIFEST {
        return Err(Invalid);
    }
    let envelope: Envelope = serde_json::from_slice(document).map_err(|_| Invalid)?;
    let signature = Signature::from_bytes(&decode(&envelope.signature).ok_or(Invalid)?);
    let bytes = envelope.payload.as_bytes();
    key.verify_strict(bytes, &signature).map_err(|_| Invalid)?;
    let release: Release = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
    if !release.valid(now) {
        return Err(Invalid);
    }
    // Only a fully authenticated, unexpired release can identify an older tag.
    // A below-floor document never yields a usable Release.
    if release.version < floor {
        return Err(VerifyError::BelowFloor(release.version));
    }
    Ok(release)
}
#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    const NOW: u64 = 1_900_000_000;
    const INSTALLER: &[u8] = b"installer";
    pub(crate) fn key() -> SigningKey {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).unwrap();
        SigningKey::from_bytes(&bytes)
    }
    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }
    fn release() -> Release {
        Release::new(version("1.2.3"), NOW, INSTALLER).unwrap()
    }
    fn signed(item: &Release, k: &SigningKey) -> Vec<u8> {
        let payload = serde_json::to_string(item).unwrap();
        let signature = hex(&k.sign(payload.as_bytes()).to_bytes());
        serde_json::to_vec(&Envelope { payload, signature }).unwrap()
    }
    #[test]
    fn older_release_must_be_authentic_current_and_below_only_the_running_version() {
        use crate::network::verify_offer;
        use barlets::updates::Check;
        let k = key();
        let public = k.verifying_key();
        let current = Version::current();
        let older = version("0.1.3");
        let mut item = Release::new(older, NOW, INSTALLER).unwrap();
        let bytes = signed(&item, &k);
        assert!(verify(&bytes, &public, NOW, current).is_err());
        assert_eq!(
            verify_offer(&bytes, &public, NOW, current).unwrap_err(),
            Check::Ahead(older)
        );
        assert_eq!(
            verify_offer(&bytes, &public, NOW, version("999.0.0")).unwrap_err(),
            Check::Invalid
        );
        assert_eq!(
            verify_offer(&bytes, &public, NOW + LIFETIME, current).unwrap_err(),
            Check::Invalid
        );
        assert_eq!(
            verify_offer(&bytes, &public, NOW - 3600, current).unwrap_err(),
            Check::Invalid
        );
        assert_eq!(
            verify_offer(&bytes, &key().verifying_key(), NOW, current).unwrap_err(),
            Check::Invalid
        );
        item.repository = "other/repository".into();
        assert_eq!(
            verify_offer(&signed(&item, &k), &public, NOW, current).unwrap_err(),
            Check::Invalid
        );
    }
    #[test]
    fn one_signed_version_only_and_exact_bytes() {
        let k = key();
        let sig = signed(&release(), &k);
        let got = verify(&sig, &k.verifying_key(), NOW, version("1.2.3")).unwrap();
        assert_eq!(got.version, version("1.2.3"));
        assert!(got.matches(INSTALLER));
        assert!(!got.matches(b"installeR"));
        assert!(!got.matches(b"install"));
        assert!(verify(&sig, &key().verifying_key(), NOW, version("1.2.3")).is_err());
        assert!(verify(&sig, &k.verifying_key(), NOW, version("1.2.4")).is_err());
        let mut env: Envelope = serde_json::from_slice(&sig).unwrap();
        env.payload.push(' ');
        assert!(
            verify(
                &serde_json::to_vec(&env).unwrap(),
                &k.verifying_key(),
                NOW,
                version("1.2.3")
            )
            .is_err()
        );
        assert!(verify(&sig, &k.verifying_key(), NOW - 3600, version("1.2.2")).is_err());
        assert!(verify(&sig, &k.verifying_key(), NOW + LIFETIME, version("1.2.2")).is_err());
    }
    #[test]
    fn reject_invalid_release_metadata_even_when_signed() {
        let mut all = vec![release(); 11];
        all[0].repository = "someone/other".into();
        all[1].platform = "linux".into();
        all[2].asset = "../sample.exe".into();
        all[3].size = MAX_BINARY + 1;
        all[4].size = 0;
        all[5].schema = 2;
        all[6].expires = u64::MAX;
        all[7].issued = u64::MAX;
        all[8].sha256 = "not a digest".into();
        all[9].channel = "nightly".into();
        all[10].expires = NOW;
        let k = key();
        for r in all {
            assert!(verify(&signed(&r, &k), &k.verifying_key(), NOW, version("1.2.2")).is_err());
        }
        assert!(
            verify(
                &vec![0; MAX_MANIFEST + 1],
                &k.verifying_key(),
                NOW,
                version("1.2.3")
            )
            .is_err()
        );
        assert!(Release::new(version("1.2.3"), NOW, &[]).is_err());
    }
    #[test]
    fn strict_lowercase_hex() {
        let data = [0, 255, 1, 16, 128, 171];
        assert_eq!(decode::<6>(&hex(&data)), Some(data));
        for s in ["00", "aß", "AaAa", "0g0g", "１0"] {
            assert!(decode::<2>(s).is_none());
        }
    }
}
