use crate::files::{Bundle, Error, Result};
use barlets::updates::Version;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
include!(concat!(env!("OUT_DIR"), "/payload.rs"));

fn extract(index: usize, data: &[u8], output: &mut impl std::io::Write) -> Result<()> {
    use std::io::Read;
    let size = LENGTHS[index];
    if size == 0 || size > crate::manifest::MAX_BINARY {
        return Err(Error::Invalid);
    }
    let mut decoder = flate2::bufread::ZlibDecoder::new(data);
    let mut buffer = [0u8; 32 * 1024];
    let mut remaining = size;
    let mut hash = Sha256::new();
    loop {
        let n = decoder.read(&mut buffer).map_err(|_| Error::Invalid)?;
        if n == 0 {
            break;
        }
        remaining = remaining.checked_sub(n).ok_or(Error::Invalid)?;
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    let digest: [u8; 32] = hash.finalize().into();
    if remaining != 0 || decoder.total_in() != data.len() as u64 || digest != HASHES[index] {
        return Err(Error::Invalid);
    }
    Ok(())
}

/// Exercise the final setup executable without opening a window, creating an
/// installation tree, or writing to the shell. Only checks internal consistency.
pub fn verify_payload() -> Result<()> {
    for (index, bytes) in payload()?.parts.iter().enumerate() {
        extract(index, bytes, &mut std::io::sink())?;
    }
    Ok(())
}

pub fn payload() -> Result<&'static Bundle<'static>> {
    static DATA: OnceLock<Bundle<'static>> = OnceLock::new();
    if env!("CARGO_PKG_VERSION") != Version::current().to_string() {
        return Err(Error::Invalid);
    }
    Ok(DATA.get_or_init(|| Bundle {
        version: Version::current(),
        parts: PARTS,
        extract,
    }))
}
#[cfg(test)]
mod tests {
    #[test]
    fn embedded_streams_are_compressed_and_reject_truncation_or_changed_bytes() {
        for (index, data) in super::PARTS.iter().enumerate() {
            assert!(data.len() < super::LENGTHS[index], "{index}");
            let mut output = Vec::new();
            super::extract(index, data, &mut output).unwrap();
            assert_eq!(output.len(), super::LENGTHS[index]);
            let truncated = &data[..data.len() / 2];
            assert!(super::extract(index, truncated, &mut std::io::sink()).is_err());
            let mut altered = data.to_vec();
            altered[data.len() / 2] ^= 1;
            assert!(super::extract(index, &altered, &mut std::io::sink()).is_err());
        }
    }
}
