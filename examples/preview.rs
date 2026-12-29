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
};

const WIDTH: usize = 1280;
const HEIGHT: usize = 760;
const NOW: i64 = 1_800_000_000;
use barlets::view::sample::cover;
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
        Some("sound") => sound(),
        _ => {
            player();
            battery();
            sound();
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

fn ease(t: usize, base: usize, len: usize) -> f32 {
    let f = (t.saturating_sub(base) as f32 / len as f32).min(1.0);
    f * f * (3. - 2. * f)
}
fn sound() {
    let mut board = header("Звук  /  Перемотка и микшер");
    board.fill(R(30, 300, 267, 52), 12, 0x24262b);
    board.finish();
    let mut ui = Ui::demo(NOW);
    ui.cfg.fit_title = true;
    ui.cfg.control_gap = 0;
    ui.cfg.filter = barlets::model::Filter::Spotify;
    let mut strip = render(&ui, Page::Strip(Widget::Player), 188);
    let mut media = render(&ui, Page::Media, 144);
    let mut mixer = render(&ui, Page::Mixer, 123);
    encode("barlets-sound", move |t| {
        let mut frame = board.pixels().to_vec();
        let seek = ease(t, 21, 37);
        let at = 106000 + t as i64 * 1000 / 30 + (52000. * seek).round() as i64;
        ui.clock_ms = NOW * 1000 + t as i64 * 1000 / 30;
        ui.preview_time = (21..=58).contains(&t).then_some(at);
        if t >= 59 {
            ui.timeline.as_mut().unwrap().at_ms = 158000;
        }
        ui.frame = t as u32;
        ui.audio.sessions[0].volume =
            (74. - 44. * ease(t, 86, 33) + 27. * ease(t, 193, 25)).round() as u8;
        ui.audio.sessions[1].volume = (58. + 27. * ease(t, 133, 33)).round() as u8;
        ui.audio.sessions[2].muted = t < 176;
        ui.draw_motion(&mut strip, None);
        ui.draw(&mut media, Some(Page::Media), NOW, None);
        ui.draw(&mut mixer, Some(Page::Mixer), NOW, None);
        paste(&mut frame, &media, 60, 116);
        paste(&mut frame, &mixer, 682, 116);
        paste(
            &mut frame,
            &strip,
            327 - strip.size().0 / 2,
            652 - strip.size().1 / 2,
        );
        frame
    });
}
