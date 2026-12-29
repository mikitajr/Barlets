//! Embedded Explorer metadata for every user-facing executable.
//! Helper binaries have no windows or tray icons at runtime.
pub fn component(name: &str, description: &str) {
    let dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    winresource::WindowsResource::new()
        .set_output_directory(dir.to_str().unwrap())
        .set("FileDescription", description)
        .set("ProductName", "Barlets")
        .set("OriginalFilename", &format!("{name}.exe"))
        .compile_for(name)
        .unwrap();
}
