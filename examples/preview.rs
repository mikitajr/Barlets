//! Synthetic, deterministic video proof of the actual native renderer.
//! No desktop access. Run from the repo root with ffmpeg available on PATH.
use barlets::{
    canvas::{R, Surface, blend},
    layout::Widget,
    model::{BatteryStyle, Effect},
    view::{Page, Section, Ui},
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
    for tick in 0..if label == "barlets-overview" {
        CHAPTER * CHAPTERS.len()
    } else {
        240
    } {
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
        Some("overview") => overview(),
        _ => {
            player();
            battery();
            sound();
            overview();
        }
    }
}
fn header(subtitle: &str) -> Surface {
    let mut board = Surface::new(640, 380, 192).unwrap();
    board.clear(0xff17181b);
    board.fill(R(25, 24, 26, 8), 4, 0xf9f9f9);
    board.fill(R(25, 36, 17, 8), 4, 0xb5b6be);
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
    marker.fill(R(0, 0, 4, 22), 2, 0xf9f9f9);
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

const CHAPTER: usize = 105;
const CHAPTERS: [(Section, Page, &str); 8] = [
    (
        Section::General,
        Page::Limits,
        "Расположение на панели задач",
    ),
    (Section::Player, Page::Media, "Плеер и перемотка"),
    (
        Section::Devices,
        Page::Battery,
        "Заряд беспроводных устройств",
    ),
    (Section::Limits, Page::Limits, "Лимиты и время сброса"),
    (Section::Sound, Page::Mixer, "Микшер и микрофон"),
    (Section::Network, Page::Speed, "Тест сети по кнопке"),
    (Section::Alerts, Page::Notice, "Оповещения о низком заряде"),
    (
        Section::App,
        Page::Notice,
        "Проверка обновлений каждые 30 минут",
    ),
];

fn overview_backdrop(index: usize) -> Surface {
    let mut board = Surface::new(WIDTH as i32, HEIGHT as i32, 96).unwrap();
    board.clear(0xff202024);
    board.fill(R(40, 35, 29, 9), 5, 0xf9f9f9);
    board.fill(R(40, 48, 19, 9), 5, 0xb5b6be);
    board.left(R(81, 20, 180, 51), "Barlets", 29, 740, 0xfafafa);
    board.left(R(205, 20, 520, 51), CHAPTERS[index].2, 23, 620, 0xd8d8dd);
    board.right(
        R(731, 20, 310, 51),
        "Демонстрационные данные",
        15,
        520,
        0xc5c5ce,
    );
    for n in 0..CHAPTERS.len() {
        let c = if n <= index { 0xfafafa } else { 0x53535b };
        board.fill(R(1066 + 23 * n as i32, 44, 16, 5), 3, c);
    }
    board.fill(R(0, 665, WIDTH as i32, 95), 0, 0x141416);
    board.fill(R(0, 665, WIDTH as i32, 1), 0, 0x35353a);
    board.finish();
    board
}

fn overview() {
    use barlets::{
        layout::ALL,
        model::Filter,
        notice::{Corner, Notice},
        updates::{Check, Version},
    };
    let mut ui = Ui::demo(NOW);
    ui.cfg.fit_title = true;
    ui.cfg.control_gap = 0;
    ui.cfg.mixer = true;
    ui.cfg.microphone = true;
    ui.cfg.speed = true;
    ui.cfg.filter = Filter::Spotify;
    ui.audio.mic.as_mut().unwrap().muted = false;
    ui.program
        .record
        .complete(Check::Release(Version::parse("0.2.0").unwrap()));
    let mut tiles = ALL.map(|w| render(&ui, Page::Strip(w), 144));
    let mut settings = render(&ui, Page::Settings, 96);
    let mut card = render(&ui, Page::Limits, 112);
    let mut back = overview_backdrop(0);
    let mut old = Vec::<u32>::new();
    encode("barlets-overview", move |tick| {
        let index = tick / CHAPTER;
        let t = tick % CHAPTER;
        let (section, page, _) = CHAPTERS[index];
        ui.section = section;
        ui.clock_ms = NOW * 1000 + tick as i64 * 1000 / 30;
        ui.frame = tick as u32;
        ui.ambient_frame = (tick / 2) as u32;
        let mut refresh = t == 0;
        if t == 0 {
            back = overview_backdrop(index);
            ui.notice = match section {
                Section::Alerts => Some(Notice::sample()),
                Section::App => Some(Notice::Update {
                    version: "0.2.0".into(),
                }),
                _ => None,
            };
        }
        let mut animate_card = false;
        match section {
            Section::Player => {
                let seek = ease(t, 22, 38);
                let at = 106000 + tick as i64 * 1000 / 30 + (52000. * seek).round() as i64;
                ui.preview_time = (22..=60).contains(&t).then_some(at);
                if t >= 61 {
                    ui.timeline.as_mut().unwrap().at_ms = 158000;
                }
                animate_card = true;
            }
            Section::Devices if [23, 45, 70, 93].contains(&t) => {
                ui.cfg.style = match t {
                    23 => BatteryStyle::Cells,
                    45 => BatteryStyle::Number,
                    70 => BatteryStyle::Bar,
                    _ => BatteryStyle::Under,
                };
                tiles[Widget::Battery as usize] = render(&ui, Page::Strip(Widget::Battery), 144);
                refresh = true;
            }
            Section::Limits if t == 46 => {
                ui.cfg.clock = true;
                refresh = true;
            }
            Section::Sound => {
                ui.audio.sessions[0].volume = (74. - 38. * ease(t, 12, 30)).round() as u8;
                if t == 62 {
                    ui.audio.mic.as_mut().unwrap().muted = true;
                    tiles[Widget::Microphone as usize] =
                        render(&ui, Page::Strip(Widget::Microphone), 144);
                    refresh = true;
                }
                animate_card = true;
            }
            Section::Alerts if [38, 73].contains(&t) => {
                ui.cfg.corner = if t == 38 {
                    Corner::TopRight
                } else {
                    Corner::BottomRight
                };
                refresh = true;
            }
            Section::App if t == 60 => {
                ui.cfg.auto_install = true;
                refresh = true;
            }
            _ => {}
        }
        if refresh {
            settings = render(&ui, Page::Settings, 96);
            card = render(&ui, page, if page == Page::Notice { 133 } else { 112 });
        } else if animate_card {
            ui.draw(&mut card, Some(page), NOW, None);
        }
        let mut pixels = back.pixels().to_vec();
        paste(&mut pixels, &settings, 40, 92);
        let y = if page == Page::Notice {
            if ui.cfg.corner.bottom() {
                642 - card.size().1
            } else {
                92
            }
        } else {
            360 - card.size().1 / 2
        };
        paste(&mut pixels, &card, 1240 - card.size().0, y);
        if t < 7 && !old.is_empty() {
            let frac = ease(t + 1, 0, 7);
            for (p, from) in pixels[..WIDTH * 664].iter_mut().zip(&old) {
                if *p != *from {
                    *p = 0xff000000 | blend(*from & 0xffffff, *p & 0xffffff, frac);
                }
            }
        }
        if t == CHAPTER - 1 {
            old = pixels[..WIDTH * 664].to_vec();
        }
        let mut left = 40;
        let mut right = 1240;
        for w in ALL {
            let tile = &mut tiles[w as usize];
            if w == Widget::Player {
                ui.draw_motion(tile, None);
            } else if matches!(w, Widget::Limits | Widget::Battery) {
                tile.shimmer(ui.ambient_frame);
            }
            let (width, height) = tile.size();
            let x = if matches!(w, Widget::Player | Widget::Limits) {
                let at = left;
                left += width + 15;
                at
            } else {
                right -= width + 12;
                right + 12
            };
            paste(&mut pixels, tile, x, 712 - height / 2);
        }
        assert!(right >= left);
        pixels
    });
}
