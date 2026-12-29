#[path = "src/providers.rs"]
mod providers;
fn main() {
    println!("cargo:rerun-if-changed=src/providers.rs");
    generate_marks();
    generate_controls();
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

/// Turn Lucide's stroke-only paths into small resolution-independent command
/// streams. One signed coordinate unit = 1/256 of a logical SVG unit.
fn generate_controls() {
    use resvg::{tiny_skia::PathSegment, usvg};
    use std::{fmt::Write as _, fs, path::PathBuf};
    let icons = [
        ("Mic", "mic"),
        ("MicOff", "mic-off"),
        ("Silent", "volume"),
        ("Quiet", "volume-1"),
        ("Speaker", "volume-2"),
        ("Muted", "volume-x"),
        ("Mix", "sliders-vertical"),
        ("Layout", "panel-bottom"),
        ("Headphones", "headphones"),
        ("Music", "eighth-notes"),
        ("Power", "battery-charging"),
        ("Clock", "clock-3"),
        ("Dial", "gauge"),
        ("Open", "arrow-up-right"),
        ("Back", "arrow-left"),
        ("Settings", "settings"),
        ("Close", "x"),
        ("Refresh", "refresh-cw"),
        ("Calendar", "calendar-days"),
        ("Sun", "sun"),
        ("Moon", "moon"),
        ("Exit", "log-out"),
        ("Up", "chevron-up"),
        ("Down", "chevron-down"),
        ("Right", "chevron-right"),
        ("Left", "chevron-left"),
        ("Mouse", "mouse"),
        ("Keyboard", "keyboard"),
        ("Edit", "pencil"),
        ("Limits", "sparkles"),
        ("Check", "check"),
        ("Grip", "grip-vertical"),
        ("Star", "star"),
        ("Bell", "bell"),
        ("Chat", "messages-square"),
        ("Globe", "globe"),
        ("Game", "gamepad-2"),
        ("App", "app-window"),
        ("Low", "battery-low"),
        ("Bluetooth", "bluetooth"),
        ("Download", "download"),
        ("Shield", "shield-check"),
        ("Folder", "folder-open"),
        ("Trash", "trash"),
        ("Drive", "hard-drive"),
        ("Package", "package"),
        ("Forward", "arrow-right"),
        ("Done", "circle-check"),
    ];
    let mut defs = String::from("#[derive(Clone, Copy, PartialEq, Eq, Debug)]\npub enum Mark {\n");
    let mut branches = String::from("impl Mark {fn data(self) -> &'static [i16] {match self {\n");
    for (name, file) in icons {
        let path = format!("assets/lucide/{file}.svg");
        println!("cargo:rerun-if-changed={path}");
        let xml = fs::read_to_string(path)
            .unwrap()
            .replace("currentColor", "#000");
        let tree = usvg::Tree::from_str(&xml, &usvg::Options::default()).unwrap();
        assert_eq!((tree.size().width(), tree.size().height()), (24., 24.));
        let mut data = Vec::new();
        let q = |x: f32| {
            assert!((-2.0..=26.).contains(&x));
            (x * 256.).round() as i16
        };
        for node in tree.root().children() {
            let usvg::Node::Path(item) = node else {
                panic!("unexpected Lucide node in {file}")
            };
            assert!(
                item.stroke().is_some()
                    && item.fill().is_none()
                    && item.abs_transform().is_identity()
            );
            for op in item.data().segments() {
                match op {
                    PathSegment::MoveTo(p) => data.extend([0, q(p.x), q(p.y)]),
                    PathSegment::LineTo(p) => data.extend([1, q(p.x), q(p.y)]),
                    PathSegment::QuadTo(a, b) => data.extend([2, q(a.x), q(a.y), q(b.x), q(b.y)]),
                    PathSegment::CubicTo(a, b, c) => {
                        data.extend([3, q(a.x), q(a.y), q(b.x), q(b.y), q(c.x), q(c.y)])
                    }
                    PathSegment::Close => data.push(4),
                }
            }
        }
        assert!(!data.is_empty());
        writeln!(defs, "{name},").unwrap();
        writeln!(branches, "Self::{name} => &{data:?},").unwrap();
    }
    defs.push_str("}\n");
    defs.push_str(&branches);
    defs.push_str("}}}\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("controls.rs"), defs).unwrap();
}

/// Rasterize source SVGs once, never parse SVG or link a scene renderer into the resident app.
/// Four samples per axis keep small circular strokes and the multicolor mark smooth.
fn generate_marks() {
    use resvg::{tiny_skia, usvg};
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut atlas = Vec::new();
    for (_, _, file) in providers::CATALOG {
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
