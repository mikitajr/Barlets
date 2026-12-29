//! Maintainer-only, never shipped. The signing key stays in this user's DPAPI store.
use barlets::updates::Version;
use barlets_delivery::manifest::{
    self, Envelope, INSTALLER_NAME, MANIFEST_NAME, MAX_BINARY, MAX_MANIFEST, Release, hex,
};
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};
use zeroize::{Zeroize, Zeroizing};
type Result<T> = std::result::Result<T, &'static str>;
const MAX_KEY: usize = 16 * 1024;
fn protect(input: &[u8], seal: bool) -> Result<Zeroizing<Vec<u8>>> {
    if input.is_empty() || input.len() > MAX_KEY {
        return Err("Не удалось обратиться к DPAPI текущего пользователя");
    }
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI reads our input during this call. The default scope is the current Windows user.
    // The returned allocation is owned by us until LocalFree, including on decryption.
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &data,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &data,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err("Не удалось обратиться к DPAPI текущего пользователя");
        }
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let value = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(output.pbData.cast());
        Ok(value)
    }
}
fn new_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| "Файл уже существует или недоступен")?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|_| "Ошибка записи")
}
fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(max as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| "Файл недоступен")?;
    if bytes.is_empty() || bytes.len() > max {
        return Err("Неожиданный размер файла");
    }
    Ok(bytes)
}
fn init(private: &Path, public: &Path) -> Result<()> {
    if public.try_exists().unwrap_or(true) || private.try_exists().unwrap_or(true) {
        return Err("Ключ уже существует. Замена по умолчанию запрещена");
    }
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut()).map_err(|_| "Генератор Windows недоступен")?;
    let key = SigningKey::from_bytes(&bytes);
    let sealed = protect(bytes.as_slice(), true)?;
    new_file(private, &sealed)?;
    if load(private)?.verifying_key() != key.verifying_key() {
        return Err("Сохранённый ключ не прошёл проверку");
    }
    new_file(
        public,
        format!("{}\n", hex(key.verifying_key().as_bytes())).as_bytes(),
    )
}
fn load(path: &Path) -> Result<SigningKey> {
    let bytes = protect(&read(path, MAX_KEY)?, false)?;
    let seed: &[u8; 32] = bytes.as_slice().try_into().map_err(|_| "Ключ недоступен")?;
    Ok(SigningKey::from_bytes(seed))
}
fn sign(key: &SigningKey, installer: &[u8]) -> Result<Vec<u8>> {
    let item = Release::new(Version::current(), manifest::now(), installer)
        .map_err(|_| "Некорректный установщик")?;
    let payload = serde_json::to_string(&item).map_err(|_| "Ошибка JSON")?;
    let signature = hex(&key.sign(payload.as_bytes()).to_bytes());
    serde_json::to_vec(&Envelope { payload, signature }).map_err(|_| "Ошибка JSON")
}
fn verify_package(data: &[u8], key: &VerifyingKey, installer: &[u8]) -> Result<()> {
    let item = manifest::verify(data, key, manifest::now(), Version::current())
        .map_err(|_| "Ошибка проверки подписи или версии")?;
    if item.version != Version::current() || !item.matches(installer) {
        return Err("Неверная версия или содержимое установщика");
    }
    Ok(())
}
fn run() -> Result<()> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cmd = env::args().nth(1).ok_or("init | sign | verify")?;
    let secret = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("LOCALAPPDATA")?
        .join("BarletsPublisher");
    let private = secret.join("release-key.dpapi");
    if cmd == "init" {
        fs::create_dir_all(&secret).map_err(|_| "Папка издателя недоступна")?;
        return init(&private, &project.join("release.pub"));
    }
    let dir = project.join("../dist");
    let installer = read(&dir.join(INSTALLER_NAME), MAX_BINARY)?;
    let public = manifest::pinned().map_err(|_| "Публичный ключ недоступен")?;
    let output = dir.join(MANIFEST_NAME);
    if cmd == "sign" {
        let key = load(&private)?;
        if key.verifying_key() != public {
            return Err("Публичный ключ и ключ издателя не совпадают");
        }
        let doc = sign(&key, &installer)?;
        verify_package(&doc, &public, &installer)?;
        fs::write(&output, doc).map_err(|_| "Запись манифеста не удалась")?;
    } else if cmd != "verify" {
        return Err("init | sign | verify");
    }
    verify_package(&read(&output, MAX_MANIFEST)?, &public, &installer)
}
fn main() {
    match run() {
        Ok(()) => println!("Выпуск Barlets {} готов", Version::current()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_keys_are_user_bound_and_never_overwritten() {
        let mut rnd = [0u8; 16];
        getrandom::fill(&mut rnd).unwrap();
        let base = std::env::temp_dir().join(format!("barlets-sign-{}", hex(&rnd)));
        fs::create_dir(&base).unwrap();
        let public = base.join("release.pub");
        let private = base.join("signing.dpapi");
        init(&private, &public).unwrap();
        let key = load(&private).unwrap();
        assert_ne!(fs::read(&private).unwrap(), key.as_bytes());
        assert_eq!(
            fs::read_to_string(&public).unwrap().trim(),
            hex(key.verifying_key().as_bytes())
        );
        assert!(init(&private, &public).is_err());
        let signed = sign(&key, b"synthetic").unwrap();
        verify_package(&signed, &key.verifying_key(), b"synthetic").unwrap();
        assert!(verify_package(&signed, &key.verifying_key(), b"synthetiC").is_err());
        fs::remove_file(private).unwrap();
        fs::remove_file(public).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
