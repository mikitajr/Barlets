mod build_i18n;
mod build_icon;
mod build_version;
#[path = "src/providers.rs"]
mod providers;
fn main() {
    build_i18n::generate();
    println!("cargo:rerun-if-changed=src/providers.rs");
    generate_marks();
    generate_controls();
    println!("cargo:rerun-if-changed=barlets.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build_version::component("barlets-feed", "Barlets AI Usage");
        build_version::component("barlets-speed", "Barlets Speed Test");
        let icon = build_icon::application_icon("assets/barlets.svg");
        build_icon::resource(&icon, "barlets", "Barlets", "barlets.exe");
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

use resvg::usvg;
use std::fmt::Write as _;

fn icon(file: &str) -> usvg::Tree {
    let path = if file.contains('/') {
        format!("assets/{file}.svg")
    } else {
        format!("assets/lucide/{file}.svg")
    };
    println!("cargo:rerun-if-changed={path}");
    let xml = std::fs::read_to_string(path)
        .unwrap()
        .replace("currentColor", "#000");
    let tree = usvg::Tree::from_str(&xml, &usvg::Options::default()).unwrap();
    assert_eq!((tree.size().width(), tree.size().height()), (24., 24.));

    tree
}

/// Controls and player logos share a resolution-independent command stream.
/// One signed coordinate unit = 1/256 of a logical SVG unit.
fn encode_path(item: &usvg::Path, data: &mut Vec<i16>) {
    assert!(item.abs_transform().is_identity());
    encode_local_path(item, data);
}

fn encode_local_path(item: &usvg::Path, data: &mut Vec<i16>) {
    use resvg::tiny_skia::PathSegment;
    let q = |x: f32| {
        assert!((-2.0..=26.).contains(&x));
        (x * 256.).round() as i16
    };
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

fn generate_controls() {
    use std::{fs, path::PathBuf};
    let icons = [
        ("Mic", "mic"),
        ("MicOff", "mic-off"),
        ("Silent", "volume"),
        ("Quiet", "volume-1"),
        ("Speaker", "volume-2"),
        ("Muted", "volume-x"),
        ("Mix", "sliders-vertical"),
        ("Appearance", "ui/appearance"),
        ("Profiles", "ui/profiles"),
        ("CloudDown", "ui/cloud-down"),
        ("DownLine", "ui/down-line"),
        ("DownCircle", "ui/down-circle"),
        ("Wave", "ui/wave"),
        ("Faders", "ui/faders"),
        ("Signal", "ui/signal"),
        ("Transfer", "ui/transfer"),
        ("Layout", "panel-bottom"),
        ("Headphones", "headphones"),
        ("Music", "eighth-notes"),
        ("Power", "battery-charging"),
        ("Clock", "clock-3"),
        ("Dial", "gauge"),
        ("Open", "arrow-up-right"),
        ("Back", "arrow-left"),
        ("Settings", "settings"),
        ("Lock", "ui/lock"),
        ("Unlock", "ui/unlock"),
        ("Close", "x"),
        ("Refresh", "refresh-cw"),
        ("Calendar", "calendar-days"),
        ("Sun", "sun"),
        ("Dawn", "ui/daybreak"),
        ("Contrast", "ui/contrast"),
        ("LightPanel", "ui/light-panel"),
        ("Bulb", "ui/bulb"),
        ("Iris", "ui/iris"),
        ("Hourglass", "ui/hourglass"),
        ("Alarm", "ui/alarm"),
        ("Processor", "ui/processor"),
        ("Pulse", "ui/pulse"),
        ("Histogram", "ui/histogram"),
        ("Record", "ui/record"),
        ("Picture", "ui/picture"),
        ("Pin", "ui/pin"),
        ("Pinned", "ui/pinned"),
        ("Monitor", "ui/monitor"),
        ("Timer", "ui/timer"),
        ("Import", "ui/import"),
        ("Export", "ui/export"),
        ("Eye", "ui/eye"),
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
        ("Copy", "ui/copy"),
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
        let tree = icon(file);
        let mut data = Vec::new();
        for node in tree.root().children() {
            let usvg::Node::Path(item) = node else {
                panic!("unexpected icon node in {file}")
            };
            assert!(item.stroke().is_some() && item.fill().is_none());
            encode_path(item, &mut data);
        }
        assert!(!data.is_empty());
        writeln!(defs, "{name},").unwrap();
        writeln!(branches, "Self::{name} => &{data:?},").unwrap();
    }
    defs.push_str("Device(crate::storage::DeviceFamily,crate::storage::DeviceGlyph),\n}\n");
    defs.push_str(&branches);
    defs.push_str("Self::Device(family, glyph) => device_symbol(family, glyph).1,}}}\n");
    generate_device_symbols(&mut defs);
    generate_players(&mut defs);
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("controls.rs"), defs).unwrap();
}

/// These are editable contact sheets, not runtime bitmaps. Reject any transform
/// other than the cell's translation so the native renderer sees 24-unit paths.
fn generate_device_symbols(out: &mut String) {
    out.push_str("fn device_symbol(family: crate::storage::DeviceFamily, glyph: crate::storage::DeviceGlyph) -> (&'static str, &'static [i16]) {\n");
    out.push_str("let sheet: &[(&str, &[i16]); 12] = match family {\n");
    for family in [
        "Mouse",
        "Keyboard",
        "Headset",
        "Controller",
        "Bluetooth",
        "Microphone",
        "Speaker",
    ] {
        let file = format!("assets/devices/catalog/{}.svg", family.to_ascii_lowercase());
        println!("cargo:rerun-if-changed={file}");
        let source = std::fs::read_to_string(&file).unwrap();
        let tree = usvg::Tree::from_str(&source, &usvg::Options::default()).unwrap();
        assert_eq!((tree.size().width(), tree.size().height()), (128., 96.));
        let cells = tree.root().children();
        assert_eq!(cells.len(), 12, "{file}");
        writeln!(out, "crate::storage::DeviceFamily::{family} => &[").unwrap();
        for (i, cell) in cells.iter().enumerate() {
            let usvg::Node::Group(group) = cell else {
                panic!("{file} cell {i}")
            };
            let [usvg::Node::Path(item)] = group.children() else {
                panic!("{file} cell {i}")
            };
            let (x, y) = (4 + 32 * (i % 4), 4 + 32 * (i / 4));
            assert_eq!(
                item.abs_transform(),
                usvg::Transform::from_translate(x as f32, y as f32)
            );
            assert!(item.stroke().is_some() && item.fill().is_none());
            assert!(!item.id().is_empty());
            let mut data = Vec::new();
            encode_local_path(item, &mut data);
            writeln!(out, "({:?}, &{data:?}),", item.id()).unwrap();
        }
        out.push_str("],\n");
    }
    out.push_str("}; sheet[glyph as usize] }\n");
}

/// Keep each service's paint order, separating brand colors from themed ink.
/// Only opaque fills, round strokes and two-stop vertical gradients are used.
fn generate_players(defs: &mut String) {
    let players = [
        ("Spotify", "music/spotify"),
        ("Yandex", "music/yandex"),
        ("Apple", "music/apple"),
        ("Youtube", "music/youtube"),
        ("Soundcloud", "music/soundcloud"),
        ("Aimp", "music/aimp"),
        ("Vk", "music/vk"),
        ("Deezer", "music/deezer"),
        ("Tidal", "music/tidal"),
        ("Vlc", "music/vlc"),
        ("Foobar", "music/foobar"),
        ("MediaPlayer", "music/media-player"),
        ("Screenbox", "music/screenbox"),
        ("Amazon", "music/amazon"),
        ("MusicBee", "music/music-bee"),
        ("Winamp", "music/winamp"),
        ("Bandcamp", "music/bandcamp"),
        ("Browser", "music/browser"),
    ];
    defs.push_str("fn player_layers(player: Player) -> &'static [PlayerLayer] { match player {\n");
    let rgb = |c: usvg::Color| u32::from_be_bytes([0, c.red, c.green, c.blue]);
    for (name, file) in players {
        writeln!(defs, "Player::{name} => &[").unwrap();
        let tree = icon(file);
        assert!(!tree.root().children().is_empty());
        for node in tree.root().children() {
            let usvg::Node::Path(item) = node else {
                panic!("unexpected logo node in {file}")
            };
            let (paint, width) = match (item.fill(), item.stroke()) {
                (Some(fill), None) => {
                    assert_eq!(fill.rule(), usvg::FillRule::NonZero);
                    assert_eq!(fill.opacity().get(), 1.);
                    (fill.paint(), 0.)
                }
                (None, Some(stroke)) => {
                    assert_eq!(stroke.opacity().get(), 1.);
                    assert_eq!(stroke.linecap(), usvg::LineCap::Round);
                    assert_eq!(stroke.linejoin(), usvg::LineJoin::Round);
                    assert!(stroke.dasharray().is_none());
                    (stroke.paint(), stroke.width().get())
                }
                _ => panic!("expected a single fill or stroke in {file}"),
            };
            let ink = match paint {
                usvg::Paint::Color(_) if item.id() == "ink" => "Theme".to_owned(),
                usvg::Paint::Color(c) => format!("Solid({})", rgb(*c)),
                usvg::Paint::LinearGradient(g) => {
                    assert_eq!((g.x1(), g.y1(), g.x2(), g.y2()), (0., 0., 0., 24.));
                    assert!(g.transform().is_identity());
                    let [a, b] = g.stops() else {
                        panic!("expected two gradient stops in {file}")
                    };
                    assert_eq!((a.offset().get(), b.offset().get()), (0., 1.));
                    assert_eq!((a.opacity().get(), b.opacity().get()), (1., 1.));
                    format!("Vertical({},{})", rgb(a.color()), rgb(b.color()))
                }
                _ => panic!("unsupported logo paint in {file}"),
            };
            let mut data = Vec::new();
            encode_path(item, &mut data);
            writeln!(defs, "(PlayerInk::{ink},{width:?},&{data:?}),").unwrap();
        }
        defs.push_str("],\n");
    }
    defs.push_str("}}\n");
}

/// Rasterize source SVGs once, never parse SVG or link a scene renderer into the resident app.
/// Theme-aware inks for single-color source marks. Keep pre-colored paths as supplied.
fn provider_svg(xml: &str, id: &str, light: bool) -> String {
    let (dark, paper) = match id {
        "codex" => (["#88E7FB", "#578DFF"], ["#008AC8", "#3153D5"]),
        "copilot" => (["#D5B6FF", "#9180FA"], ["#9760CC", "#5B42D6"]),
        "grok" => (["#E4F6FF", "#92B5DD"], ["#466485", "#192D46"]),
        "cursor" => (["#DDE9FF", "#A49AE4"], ["#565C9B", "#262346"]),
        "opencode" => (["#C9DCFF", "#97ABCA"], ["#5A7094", "#293655"]),
        "windsurf" => (["#63EDDF", "#34C0C9"], ["#078A84", "#046079"]),
        "zed" => (["#80C5FF", "#628FFC"], ["#2279D9", "#314CA6"]),
        "openrouter" => (["#BFCBFF", "#8695FF"], ["#757CE3", "#394EA6"]),
        "zai" => (["#B3F5EC", "#72BEF6"], ["#17888D", "#265292"]),
        _ => return xml.replace("currentColor", if light { "#202020" } else { "#F5F5F5" }),
    };
    let [a, b] = if light { paper } else { dark };
    let grad = format!(
        r#"<defs><linearGradient id="barlets-ink" x1="20%" y1="0%" x2="75%" y2="100%"><stop stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient></defs>"#
    );
    xml.replacen('>', &format!(">{grad}"), 1)
        .replace("currentColor", "url(#barlets-ink)")
}

/// Four samples per axis keep small circular strokes and the multicolor mark smooth.
fn generate_marks() {
    use resvg::{tiny_skia, usvg};
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut atlas = Vec::new();
    let mut offsets = [[0usize; 2]; providers::CATALOG.len()];
    for (index, (id, _, file)) in providers::CATALOG.into_iter().enumerate() {
        let path = format!("assets/providers/{file}.svg");
        println!("cargo:rerun-if-changed={path}");
        let xml = std::fs::read_to_string(path).unwrap().replace("1em", "24");
        for light in [false, true] {
            if light && !xml.contains("currentColor") {
                offsets[index][1] = offsets[index][0];
                continue;
            }
            offsets[index][usize::from(light)] = atlas.len() / 4;
            let svg = provider_svg(&xml, id, light);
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
    std::fs::write(out.join("marks_index.rs"), format!("{offsets:?}")).unwrap();
}
