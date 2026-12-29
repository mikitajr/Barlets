use std::path::{Path, PathBuf};
pub fn application_icon(svg: &str) -> PathBuf {
    use resvg::{tiny_skia, usvg};
    println!("cargo:rerun-if-changed={svg}");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let source = std::fs::read_to_string(svg).unwrap();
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
    path
}

pub fn resource(icon: &Path, binary: &str, description: &str, filename: &str) {
    let out = icon.parent().unwrap().join(binary);
    std::fs::create_dir_all(&out).unwrap();
    winresource::WindowsResource::new()
        .set_output_directory(out.to_str().unwrap())
        .set_icon(icon.to_str().unwrap())
        .set("FileDescription", description)
        .set("ProductName", "Barlets")
        .set("OriginalFilename", filename)
        .compile_for(binary)
        .unwrap();
}
