fn main() {
    println!("cargo:rerun-if-changed=barlets.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let path = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("barlets.manifest");
        // A modern compatibility declaration is required for WS_EX_LAYERED on child HWNDs.
        println!("cargo:rustc-link-arg-bin=barlets=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=barlets=/MANIFESTINPUT:{}",
            path.display()
        );
    }
}
