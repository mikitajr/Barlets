fn main() {
    generate_marks();
    println!("cargo:rerun-if-changed=barlets.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        application_resources();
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

/// Rasterize source SVGs once, never parse SVG or link a scene renderer into the resident app.
/// Four samples per axis keep small circular strokes and the multicolor mark smooth.
fn generate_marks() {
    use resvg::{tiny_skia, usvg};
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut atlas = Vec::new();
    for file in [
        "openai",
        "antigravity-color",
        "claude-color",
        "grok",
        "deepseek-color",
        "kimi-color",
    ] {
        let path = format!("assets/providers/{file}.svg");
        println!("cargo:rerun-if-changed={path}");
        let xml = std::fs::read_to_string(path).unwrap().replace("1em", "24");
        for fg in ["#F5F5F5", "#202020"] {
            let svg = xml.replace("currentColor", fg);
            let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
            for side in [16usize, 20, 24, 28, 32, 40, 48] {
                let n = side * 4;
                let scale = n as f32 / tree.size().width();
                let mut bitmap = tiny_skia::Pixmap::new(n as u32, n as u32).unwrap();
                resvg::render(
                    &tree,
                    tiny_skia::Transform::from_scale(scale, scale),
                    &mut bitmap.as_mut(),
                );
                let bytes = bitmap.data();
                for y in 0..side {
                    for x in 0..side {
                        for i in [2, 1, 0, 3] {
                            let mut sum = 0u32;
                            for row in 0..4 {
                                for col in 0..4 {
                                    sum +=
                                        u32::from(bytes[((y * 4 + row) * n + x * 4 + col) * 4 + i]);
                                }
                            }
                            atlas.push(((sum + 8) / 16) as u8);
                        }
                    }
                }
            }
        }
    }
    std::fs::write(out.join("marks.bgra"), atlas).unwrap();
}

/// A single SVG source feeds both small notification icons and Explorer. Windows selects
/// the closest raster without decoding any vector data in the resident application.
fn application_resources() {
    use resvg::{tiny_skia, usvg};
    println!("cargo:rerun-if-changed=assets/barlets.svg");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let source = std::fs::read_to_string("assets/barlets.svg").unwrap();
    let tree = usvg::Tree::from_str(&source, &usvg::Options::default()).unwrap();
    let sizes = [16u32, 20, 24, 28, 32, 40, 48, 64, 96, 128, 256];
    let mut directory = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut payload = Vec::new();
    for size in sizes {
        let mut raster = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut raster.as_mut(),
        );
        let bytes = raster.encode_png().unwrap();
        if size == 128 {
            std::fs::write(out.join("barlets.png"), &bytes).unwrap();
        }
        // In the ICO directory a 256-pixel dimension is represented by a zero byte.
        directory.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        directory.extend((bytes.len() as u32).to_le_bytes());
        directory.extend(((6 + 16 * sizes.len() + payload.len()) as u32).to_le_bytes());
        payload.extend(bytes);
    }
    directory.extend(payload);
    let path = out.join("barlets.ico");
    std::fs::write(&path, directory).unwrap();
    winresource::WindowsResource::new()
        .set_icon(path.to_str().unwrap())
        .set("FileDescription", "Barlets")
        .set("ProductName", "Barlets")
        .set("OriginalFilename", "barlets.exe")
        .compile_for("barlets")
        .unwrap();
}
