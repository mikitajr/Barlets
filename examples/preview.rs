//! Synthetic, deterministic video proof of the actual native renderer.
//! No desktop access. Run from the repo root with ffmpeg available on PATH.
use barlets::{
    canvas::{R, Surface, blend},
    layout::Widget,
    model::{BatteryStyle, Effect},
    view::{Page, Ui},
};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::Arc,
};

const WIDTH: usize = 1280;
const HEIGHT: usize = 760;
const NOW: i64 = 1_800_000_000;
pub fn cover(index: usize) -> Arc<Vec<u8>> {
    let mut tile = Surface::new(80, 80, 96).unwrap();
    let (a, b, c, sky) = match index {
        0 => (0x432358, 0xf15f73, 0xffd490, 0x211c36),
        1 => (0x273b71, 0x4feac6, 0xc0feea, 0x0c2249),
        _ => (0x391767, 0xc984f8, 0xeee7ff, 0x311e59),
    };
    for y in 0..80 {
        tile.fill(R(0, y, 80, 1), 0, blend(a, b, y as f32 / 79.));
    }
    let cx = [48, 22, 44][index];
    tile.fill(R(cx - 14, 15, 28, 28), 14, c);
    for x in 0..80 {
        let wet = 36. + 8. * (x as f32 * 0.07 + index as f32 * 1.6).sin();
        for j in 0..4 {
            let h = (wet + j as f32 * 10. + (x as f32 * 0.1 + j as f32 * 1.5).sin() * 6.) as i32;
            tile.fill(R(x, h, 1, 80 - h), 0, blend(b, sky, 0.3 + j as f32 * 0.23));
        }
    }
    Arc::new(tile.pixels().iter().flat_map(|p| p.to_le_bytes()).collect())
}
fn paste(dst: &mut [u32], s: &Surface, x: usize, y: usize) {
    let (w, h) = s.size();
    assert!(x + w <= WIDTH && y + h <= HEIGHT);
    for j in 0..h {
        let pos = (j + y) * WIDTH + x;
        for (target, &fg) in dst[pos..pos + w].iter_mut().zip(&s.pixels()[j * w..][..w]) {
            let inv = 255 - (fg >> 24);
            *target =
                0xff000000 | ((fg & 0xffffff) + blend(0, *target & 0xffffff, inv as f32 / 255.));
        }
    }
}
fn encode(label: &str, mut frame: impl FnMut(usize) -> Vec<u32>) {
    std::fs::create_dir_all("target/previews").unwrap();
    let mut video = Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-s",
            "1280x760",
            "-r",
            "30",
            "-i",
            "pipe:0",
            "-an",
            "-c:v",
            "libx264",
            "-threads",
            "3",
            "-preset",
            "veryfast",
            "-crf",
            "15",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(format!("target/previews/{label}.mp4"))
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let mut stream = video.stdin.take().unwrap();
    for tick in 0..240 {
        let pixels = frame(tick);
        assert_eq!(pixels.len(), WIDTH * HEIGHT);
        // A Windows BGRA surface is a contiguous byte array in native little-endian order.
        let bytes =
            unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), pixels.len() * 4) };
        stream.write_all(bytes).unwrap();
    }
    drop(stream);
    assert!(video.wait().unwrap().success());
}
fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("battery") => battery(),
        Some("player") => player(),
        _ => {
            player();
            battery();
        }
    }
}
fn header(subtitle: &str) -> Surface {
    let mut board = Surface::new(640, 380, 192).unwrap();
    board.clear(0xff17181b);
    for (i, (size, col)) in [(13, 0xc6a0ff), (24, 0x80caf8), (18, 0x57dfb4)]
        .into_iter()
        .enumerate()
    {
        board.fill(R(25 + i as i32 * 8, 34 - size / 2, 6, size), 3, col);
    }
    board.left(R(60, 12, 215, 42), "Barlets", 22, 650, 0xfafafa);
    board.right(R(320, 12, 294, 42), subtitle, 14, 500, 0xb7bdca);
    board
}
fn player() {
    let mut board = header("Плеер  /  Горизонтальные эффекты");
    let mut rows = Vec::new();
    for (i, (title, mode, song, artist)) in [
        ("Линия", Effect::Line, "After the Rain", "Luna Arcade"),
        ("Штрихи", Effect::Dashes, "Ocean Drive", "Neon Coast"),
        ("Блик", Effect::Sweep, "Sweet Surrender", "Soft Universe"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 68 + 97 * i as i32;
        let mut ui = Ui::demo(NOW);
        ui.cfg.fit_title = true;
        ui.cfg.control_gap = 0;
        ui.cfg.effect = mode;
        ui.track.cover = Some(cover(i));
        ui.track.title = song.into();
        ui.track.artist = artist.into();
        let page = Some(Page::Strip(Widget::Player));
        let (w, h) = ui.size(page);
        let mut tile = Surface::new(w, h, 340).unwrap();
        ui.draw(&mut tile, page, NOW, None);
        board.fill(R(20, y, 600, 86), 14, 0x25272c);
        board.left(R(38, y + 15, 116, 26), title, 16, 600, 0xf4f5f8);
        board.left(
            R(38, y + 42, 145, 22),
            ["Прогресс трека", "Прогресс трека", "Без таймлайна"][i],
            13,
            500,
            0xabb2c1,
        );
        rows.push((ui, tile, y as usize));
    }
    board.finish();
    encode("barlets-player", move |tick| {
        let mut pixels = board.pixels().to_vec();
        for (ui, s, y) in &mut rows {
            ui.frame = tick as u32;
            ui.clock_ms = NOW * 1000 + tick as i64 * 1000 / 30;
            ui.draw_motion(s, None);
            paste(&mut pixels, s, 350, *y * 2 + 86 - s.size().1 / 2);
        }
        pixels
    });
}

fn render(ui: &Ui, page: Page, dpi: u32) -> Surface {
    let size = ui.size(Some(page));
    let mut tile = Surface::new(size.0, size.1, dpi).unwrap();
    ui.draw(&mut tile, Some(page), NOW, None);
    tile
}
fn battery() {
    let variants = [
        (BatteryStyle::Under, "Линия"),
        (BatteryStyle::Cells, "Деления"),
        (BatteryStyle::Number, "Число"),
        (BatteryStyle::Bar, "Шкала"),
        (BatteryStyle::Ring, "Кольцо"),
    ];
    let mut board = header("Заряд  /  Пять вариантов");
    let mut tiles = Vec::new();
    for (i, &(style, title)) in variants.iter().enumerate() {
        let y = 66 + 58 * i as i32;
        let mut ui = Ui::demo(NOW);
        ui.cfg.style = style;
        board.fill(R(20, y, 284, 50), 11, 0x24262b);
        board.left(R(36, y + 8, 78, 34), title, 14, 500, 0xd1d4de);
        let strip = render(&ui, Page::Strip(Widget::Battery), 215);
        let card = render(&ui, Page::Battery, 160);
        tiles.push((strip, card));
    }
    board.center(
        R(15, 349, 610, 26),
        "Демонстрационные данные   ·   USB видны только в списке устройств",
        12,
        500,
        0x9ea5b6,
    );
    board.finish();
    let mut marker = Surface::new(4, 22, 192).unwrap();
    marker.fill(R(0, 0, 4, 22), 2, 0x80caf8);
    encode("barlets-battery", move |tick| {
        let mut frame = board.pixels().to_vec();
        let selected = tick / 48;
        for (i, (s, panel)) in tiles.iter_mut().enumerate() {
            s.shimmer((tick / 2) as u32);
            paste(
                &mut frame,
                s,
                410 - s.size().0 / 2,
                182 + i * 116 - s.size().1 / 2,
            );
            if i == selected {
                paste(&mut frame, panel, 646, 120);
                paste(&mut frame, &marker, 40, 160 + i * 116);
            }
        }
        frame
    });
}
