#[path = "src/content.rs"]
mod content;
#[path = "../build_icon.rs"]
mod icon;
use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=release.pub");
    println!("cargo:rerun-if-changed=../barlets.manifest");
    println!("cargo:rerun-if-changed=../assets/barlets.svg");
    let file = fs::read_to_string("release.pub").unwrap_or_default();
    let key = file.trim();
    let bundle = env::var_os("CARGO_FEATURE_BUNDLE").is_some();
    if bundle {
        embed();
    }
    if bundle || !key.is_empty() {
        assert!(
            key.len() == 64
                && key
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "missing or invalid release.pub"
        );
    }
    println!("cargo:rustc-env=BARLETS_RELEASE_PUBLIC_KEY={key}");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let icon = icon::application_icon("../assets/barlets.svg");
        let manifest =
            PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../barlets.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        icon::resource(&icon, "barlets-launch", "Barlets", "Barlets.exe");
        icon::resource(
            &icon,
            "barlets-update",
            "Barlets Update",
            "barlets-update.exe",
        );
        if bundle {
            icon::resource(
                &icon,
                "barlets-setup",
                "Barlets Setup",
                "BarletsSetup-x64.exe",
            );
        }
    }
}

fn embed() {
    use sha2::{Digest, Sha256};
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("target/payload");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let count = content::CONTENT.len();
    let mut list = format!("static PARTS:[&[u8];{count}]=[\n");
    let mut hashes = format!("static HASHES:[[u8;32];{count}]=[\n");
    let mut lengths = Vec::new();
    for name in content::CONTENT {
        let file = root.join(name);
        println!("cargo:rerun-if-changed={}", file.display());
        let data = fs::read(&file)
            .unwrap_or_else(|_| panic!("missing {name}. Run tools/package.ps1 first"));
        assert!(!data.is_empty() && data.len() <= 64 * 1024 * 1024);
        lengths.push(data.len());
        if name.ends_with(".exe") {
            assert!(
                data.starts_with(b"MZ"),
                "{name} must be a Windows executable"
            );
        }
        let hash: [u8; 32] = Sha256::digest(&data).into();
        hashes.push_str(&format!("{hash:?},\n"));
        use std::io::Write;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(&data).unwrap();
        let blob = out.join(format!("{name}.deflate"));
        fs::write(&blob, encoder.finish().unwrap()).unwrap();
        list.push_str(&format!("include_bytes!({blob:?}),\n"));
    }
    fs::write(
        out.join("payload.rs"),
        format!("{list}];\n{hashes}];\nstatic LENGTHS:[usize;{count}]={lengths:?};\n"),
    )
    .unwrap();
}
