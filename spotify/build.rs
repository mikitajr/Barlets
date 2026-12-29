#[path = "../build_version.rs"]
mod build_version;

fn main() {
    println!("cargo:rerun-if-changed=../build_version.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build_version::component("barlets-spotify", "Barlets Spotify");
    }
}
