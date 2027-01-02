//! Render only invented content. Exercise actual hit maps before producing local review images.
use super::*;
use crate::{
    brightness as light,
    i18n::{self, Language},
    system_monitor as monitor,
    timers::{Clock, Command as Time, Tab},
    visibility::Mode,
    workspaces::Profile,
};
use std::time::Instant;
const NOW: i64 = 1_798_538_400;

fn displays(ui: &mut Ui) {
    ui.brightness.epoch = 1;
    ui.brightness.displays = ["Studio 27", "UltraWide 34"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| light::Display {
            name: name.into(),
            target: light::Target {
                epoch: 1,
                id: i as u64 + 1,
            },
            screen_id: i as u64 + 1,
            stable: true,
            bounds: light::Bounds {
                x: i as i32 * 2560,
                y: 0,
                width: 2560,
                height: 1440,
            },
            value: Some([72, 44][i]),
            backend: light::Backend::Ddc,
            status: light::Status::Ready,
            ..Default::default()
        })
        .collect();
    ui.displays = (0..2)
        .map(|i| crate::screens::Display {
            id: i + 1,
            x: i as i32 * 2560,
            width: 2560,
            height: 1440,
            dpi: 120,
            taskbar: true,
            ..Default::default()
        })
        .collect();
}

fn history(ui: &mut Ui) {
    let at = Instant::now();
    for i in 0..monitor::HISTORY {
        let n = i as u16;
        ui.system.history.push_back((
            at - monitor::INTERVAL * (monitor::HISTORY - i) as u32,
            monitor::Sample {
                cpu: Some(100 + n * 23 % 120 + if (12..=17).contains(&i) { 230 } else { 0 }),
                memory: Some(495 + (n / 6) * 15),
                gpu: Some(200 + n * 47 % 310 + if (9..=20).contains(&i) { 240 } else { 0 }),
            },
        ));
    }
    let top_cpu: Vec<_> = ["Code", "Browser", "Studio", "Music", "Explorer"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| monitor::Process {
            pid: i as u32 + 10,
            name: name.to_string(),
            cpu: Some([95, 52, 22, 12, 7][i]),
            memory: Some([1124, 2412, 840, 322, 251][i] * 1_048_576_u64),
        })
        .collect();
    let mut top_memory = top_cpu.clone();
    top_memory.swap(0, 1);
    ui.system.apply(monitor::Reading {
        at,
        sample: monitor::Sample {
            cpu: Some(220),
            memory: Some(563),
            gpu: Some(430),
        },
        memory_used: Some(18 << 30),
        memory_total: Some(32 << 30),
        gpu_temperature: Some(52),
        top_cpu,
        top_memory,
        processes_read: true,
        partial: false,
        collection_us: 10,
    });
}
pub(super) fn trend(ui: &mut Ui) {
    for ago in [1800, 900, 0] {
        let mut sample = ui.data.clone();
        for s in &mut sample {
            s.captured -= ago;
            for (i, q) in s.rows.iter_mut().enumerate() {
                if let Some(value) = &mut q.percent {
                    *value += ago as f64 / 900. * if i == 0 { 7. } else { 1. };
                }
            }
        }
        assert!(ui.insights.observe(&sample, NOW - ago, true).is_empty());
    }
}

fn downloads(ui: &mut Ui) {
    use crate::download::{Event, queue::Request};
    let d = &mut ui.download_panel;
    for url in [
        "https://example.org/live/main.m3u8",
        "https://youtu.be/SampleLink1",
        "https://example.org/file.mp4",
        "https://example.org/films/preview.m3u8",
    ] {
        d.queue
            .enqueue(Request {
                url: url.into(),
                ..Default::default()
            })
            .unwrap();
    }
    let active = d.queue.begin().unwrap();
    ui.download.link.replace(&active.request.url);
    ui.download.begin();
    ui.download.accept(
        Event::Item {
            name: "City lights.mp4".into(),
            size: Some(160_000_000),
            index: 1,
            count: 1,
        },
        true,
    );
    ui.download.cover = Some(sample::cover(1));
    ui.download.progress.bytes = 104_000_000;
    ui.download.progress.total = Some(160_000_000);
    ui.download.progress.rate = 4_000_000;
    ui.download.progress.fraction = Some(0.65);
    ui.download_editing = true;
}

fn demo() -> Ui {
    let mut ui = Ui::demo(NOW);
    ui.demo = false;
    ui.cfg.system = true;
    ui.cfg.brightness = true;
    ui.cfg.timers = true;
    ui.cfg.mixer = true;
    ui.cfg.microphone = true;
    ui.cfg.motion = false;
    ui.cfg.controls_left = true;
    ui.cfg.fit_title = true;
    ui.cfg.level_colors = true;
    ui.cfg.set_display_mode(Widget::Microphone, Mode::Auto);
    ui.cfg.set_display_mode(Widget::Battery, Mode::Auto);
    ui.cfg.set_display_mode(Widget::Timers, Mode::Auto);
    ui.cfg.set_display_mode(Widget::Player, Mode::Auto);
    displays(&mut ui);
    history(&mut ui);
    trend(&mut ui);
    downloads(&mut ui);
    let stamp = Clock::now();
    ui.timers.command(Time::SetCountdown(900), stamp);
    ui.timers.command(Time::CountdownToggle, stamp);
    ui.timers.alarm.hour = 8;
    ui.timers.alarm.minute = 30;
    ui.timers.alarm.repeat = true;
    ui.timers.stopwatch.elapsed_ms = 169_274;
    ui.timers.stopwatch.laps = vec![51_225, 98_170, 166_200];
    ui
}

fn check(ui: &Ui, page: Page, dpi: u32) -> Hits {
    let (w, h) = ui.size(Some(page));
    let (_, hits) = tests::render(ui, Some(page), dpi);
    assert_eq!(hits.contains(Action::Pin), page.can_pin());
    for (i, &(r, action)) in hits.0.iter().enumerate() {
        assert!(
            r.0 >= 0 && r.1 >= 0 && r.2 > 0 && r.3 > 0 && r.0 + r.2 <= w && r.1 + r.3 <= h,
            "{page:?} {action:?} {r:?} in {w} {h}"
        );
        assert_eq!(
            hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2),
            Some(action),
            "{page:?} {r:?}"
        );
        for &(other, b) in &hits.0[..i] {
            assert!(
                r.0 + r.2 <= other.0
                    || other.0 + other.2 <= r.0
                    || r.1 + r.3 <= other.1
                    || other.1 + other.3 <= r.1,
                "{page:?} {action:?} {r:?} overlaps {b:?} {other:?}"
            );
        }
    }
    hits
}
#[test]
fn every_widget_symbol_changes_its_real_strip_and_preserves_its_hit_area() {
    use crate::storage::{
        BrightnessIcon, DeviceGlyph, DownloadIcon, MixerIcon, PlayerIcon, SpeedIcon, SystemIcon,
        TimerIcon, WidgetChange as W,
    };
    let mut ui = demo();
    ui.download = Default::default();
    // Pending jobs use a clock until the next transfer starts.
    ui.download_panel = Default::default();
    ui.cfg.live_traffic = false;
    ui.cfg.icons.widgets.network_icon = true;
    ui.cfg.icons.widgets.timer_time = false;
    ui.cfg.icons.widgets.timer_progress = false;
    ui.cfg.icons.widgets.metrics = [false; 3];
    ui.loading_audio = false;
    for (light, dpi, scale) in [
        (true, 96, Density::Mini),
        (false, 120, Density::Full),
        (true, 144, Density::Full),
        (false, 192, Density::Mini),
    ] {
        ui.light_bar = light;
        ui.cfg.set_panel_scale(scale);
        let mut gallery = |widget: Widget, choices: &[Action]| {
            let mut seen = std::collections::BTreeSet::new();
            let mut shape = None;
            let page = Some(Page::Strip(widget));
            for &a in choices {
                match a {
                    Action::WidgetStyle(change) => ui.cfg.icons.change(change),
                    Action::MixerIcon(v) => ui.cfg.icons.mixer = v,
                    Action::SpeedIcon(v) => ui.cfg.icons.speed = v,
                    Action::DownloadIcon(v) => ui.cfg.icons.downloads = v,
                    _ => unreachable!(),
                }
                let (s, hits) = tests::render(&ui, page, dpi);
                assert!(s.pixels().iter().any(|&v| v >> 24 > 96), "{a:?}");
                assert!(
                    seen.insert(s.pixels().to_vec()),
                    "duplicate strip {a:?} at {dpi}"
                );
                let signature = (s.size(), hits.0);
                assert_eq!(
                    shape.get_or_insert_with(|| signature.clone()),
                    &signature,
                    "{a:?}"
                );
            }
        };
        let change = Action::WidgetStyle;
        gallery(
            Widget::Brightness,
            &BrightnessIcon::CHOICES.map(|v| change(W::Brightness(v))),
        );
        gallery(
            Widget::Timers,
            &TimerIcon::CHOICES.map(|v| change(W::Timers(v))),
        );
        gallery(
            Widget::System,
            &SystemIcon::CHOICES.map(|v| change(W::System(v))),
        );
        gallery(
            Widget::Player,
            &PlayerIcon::CHOICES.map(|v| change(W::Player(v))),
        );
        gallery(
            Widget::Speaker,
            &DeviceGlyph::ALL.map(|v| change(W::Speaker(v))),
        );
        gallery(
            Widget::Microphone,
            &DeviceGlyph::ALL.map(|v| change(W::Microphone(v))),
        );
        gallery(
            Widget::Downloads,
            &DownloadIcon::CHOICES.map(Action::DownloadIcon),
        );
        gallery(Widget::Mixer, &MixerIcon::CHOICES.map(Action::MixerIcon));
        gallery(Widget::Speed, &SpeedIcon::CHOICES.map(Action::SpeedIcon));
    }
}

#[test]
fn system_strip_shows_either_metrics_or_the_saved_icon() {
    use crate::storage::SystemIcon;
    let mut ui = demo();
    let page = Some(Page::Strip(Widget::System));
    for (scale, dpi, light) in [(Density::Full, 96, false), (Density::Mini, 144, true)] {
        ui.cfg.set_panel_scale(scale);
        ui.light_bar = light;
        for numbers in [true, false] {
            ui.cfg.icons.widgets.system_numbers = numbers;
            let cell = match (scale, numbers) {
                (Density::Mini, true) => 44,
                (Density::Mini, false) => 36,
                (_, true) => 50,
                (_, false) => 42,
            };
            for mask in 0u8..8 {
                ui.cfg.icons.widgets.metrics = std::array::from_fn(|i| mask & (1 << i) != 0);
                let width = if mask == 0 {
                    ui.icon_strip_width(Widget::System)
                } else {
                    cell * mask.count_ones() as i32
                };
                assert_eq!(ui.size(page), (width, 40), "metrics {mask:03b}");
                ui.cfg.icons.widgets.system = SystemIcon::Monitor;
                let (s, hits) = tests::render(&ui, page, dpi);
                assert_eq!(
                    hits.glance_bounds(&Glance::System),
                    Some(R(0, 0, width, 40))
                );
                for x in [0, width - 1] {
                    assert_eq!(hits.hit(x, 20), Some(Action::Open(Page::System)));
                }
                assert_eq!(hits.hit(width, 20), None);
                ui.cfg.icons.widgets.system = SystemIcon::Pulse;
                let other = tests::render(&ui, page, dpi).0;
                assert_eq!(
                    s.pixels() == other.pixels(),
                    mask != 0,
                    "metrics {mask:03b}"
                );
            }
        }
    }
}

#[test]
fn system_metric_switches_stay_in_place_and_only_offer_relevant_controls() {
    use crate::storage::{SystemIcon, WidgetChange as W};
    let mut ui = demo();
    ui.section = Section::Appearance;
    ui.detail = Detail::Widget(Widget::System);
    ui.cfg.icons.widgets.system = SystemIcon::Bars;
    for (width, dpi) in [(404, 96), (706, 192)] {
        ui.max_width = width;
        let mut positions = None;
        ui.cfg.icons.widgets.metrics = [false; 3];
        for i in [0, 1, 0, 2, 1, 2] {
            ui.cfg.icons.change(W::SystemMetric(i));
            let hits = tests::disjoint_controls(&ui, dpi);
            let active = ui.cfg.icons.widgets.metrics.contains(&true);
            assert_eq!(hits.contains(Action::WidgetStyle(W::SystemNumbers)), active);
            for icon in SystemIcon::CHOICES {
                assert_eq!(hits.contains(Action::WidgetStyle(W::System(icon))), !active);
            }
            let buttons = [0, 1, 2].map(|i| {
                let action = Action::WidgetStyle(W::SystemMetric(i));
                hits.0.iter().find(|(_, a)| *a == action).unwrap().0
            });
            assert_eq!(*positions.get_or_insert(buttons), buttons);
        }
        assert_eq!(ui.cfg.icons.widgets.system, SystemIcon::Bars);
        assert_eq!(ui.cfg.icons.widgets.metrics, [false; 3]);
    }
}

#[test]
fn brightness_geometry_and_readouts_follow_the_selected_screen_and_level() {
    use crate::storage::{Gauge, WidgetChange as W};
    let mut ui = demo();
    let w = Widget::Brightness;
    let page = Some(Page::Strip(w));
    for (scale, dpi) in [
        (Density::Full, 96),
        (Density::Mini, 144),
        (Density::Full, 192),
    ] {
        ui.cfg.set_panel_scale(scale);
        for percent in [true, false] {
            ui.cfg.icons.widgets.light_level.percent = percent;
            let size = ui.size(page);
            let mut rendered = std::collections::BTreeSet::new();
            for gauge in [Gauge::Off, Gauge::Line, Gauge::Ring] {
                ui.cfg.icons.change(W::Gauge(w, gauge));
                assert_eq!(ui.size(page), size);
                ui.brightness_display = 0;
                let (s, h) = tests::render(&ui, page, dpi);
                assert!(h.contains(Action::Open(Page::Brightness)));
                assert!(rendered.insert(s.pixels().to_vec()));
                ui.brightness_display = 1;
                let other = tests::render(&ui, page, dpi).0;
                assert_eq!(s.pixels() != other.pixels(), percent || gauge != Gauge::Off);
            }
        }
        let narrow = ui.size(page);
        ui.cfg.icons.change(W::Percent(w));
        assert!(ui.size(page).0 > narrow.0);
    }
}

#[test]
fn schedule_handles_many_displays_without_overlaps_or_a_live_write() {
    use crate::brightness::schedule::{Edit, Editor};
    let mut ui = demo();
    ui.section = Section::Appearance;
    ui.detail = Detail::Daylight;
    ui.can_back = true;
    let first = ui.brightness.displays[0].clone();
    for index in 3..=32 {
        let mut d = first.clone();
        d.screen_id = index;
        d.target.id = index;
        d.name = format!("Sample {index}");
        ui.brightness.displays.push(d);
    }
    let mut draft = Editor::new(&ui.cfg.daylight);
    draft.edit(Edit::Toggle, &ui.brightness);
    ui.daylight = Some(Box::new(draft));
    for (width, dpi) in [(404, 96), (624, 120), (706, 192)] {
        ui.max_width = width;
        for page in 0..8 {
            let ed = ui.daylight.as_mut().unwrap();
            ed.edit(Edit::Page(page), &ui.brightness);
            let hits = tests::disjoint_controls(&ui, dpi);
            for index in page * 4 + 1..=page * 4 + 4 {
                assert!(hits.contains(Action::Daylight(Edit::Screen(index as u64))));
            }
            assert!(hits.contains(Action::Daylight(Edit::Apply)));
            assert!(!ui.cfg.daylight.enabled);
            assert!(ui.brightness.displays.iter().all(|d| d.pending.is_none()));
        }
    }
    ui.daylight.as_mut().unwrap().draft.points[1].minute = 480;
    let hits = tests::disjoint_controls(&ui, 144);
    assert!(!hits.contains(Action::Daylight(Edit::Apply)));
    assert!(hits.contains(Action::Daylight(Edit::Reset)));
}

#[test]
fn active_cards_have_distinct_actions_and_exactly_one_pin() {
    let mut ui = demo();
    for dpi in [96, 120, 144, 192] {
        for pinned in [false, true] {
            ui.pinned = pinned;
            ui.cfg.light = pinned;
            for page in [
                Page::Brightness,
                Page::System,
                Page::Downloads,
                Page::Mixer,
                Page::Media,
                Page::Battery,
                Page::Speed,
            ] {
                check(&ui, page, dpi);
            }
            for tab in [Tab::Countdown, Tab::Alarm, Tab::Stopwatch] {
                ui.timers.tab = tab;
                check(&ui, Page::Timers, dpi);
                if tab != Tab::Stopwatch {
                    let mut clock = crate::timers::State {
                        tab,
                        ..Default::default()
                    };
                    clock.command(Time::SetCountdown(300), Clock::now());
                    ui.time_entry = crate::timers::Entry::from_state(&clock, Clock::now());
                    let targets = check(&ui, Page::Timers, dpi);
                    assert!(targets.contains(Action::SubmitClock(true)));
                    assert!(targets.contains(Action::SubmitClock(false)));
                    ui.time_entry = None;
                }
            }
            for style in crate::model::QuotaStyle::ALL {
                ui.cfg.quota_style = style;
                ui.cfg.reset_alerts = pinned;
                let hits = check(&ui, Page::Limits, dpi);
                assert!(hits.0.iter().any(|e| matches!(
                    e.1,
                    Action::Insight(crate::insights::Command::Evidence(_))
                )));
            }
        }
    }
}
#[test]
fn an_empty_stopwatch_has_only_a_full_width_start_button() {
    let mut ui = demo();
    ui.timers.tab = Tab::Stopwatch;
    let reset = Action::Time(Time::StopwatchReset);
    let primary = Action::Time(Time::StopwatchToggle);
    for dpi in [96, 144, 192] {
        let start = Clock::now();
        ui.timers.command(Time::StopwatchReset, start);
        let empty = check(&ui, Page::Timers, dpi);
        assert!(!empty.contains(reset));
        assert!(!empty.contains(Action::Time(Time::Lap)));
        let &(r, _) = empty.0.iter().find(|e| e.1 == primary).unwrap();
        assert_eq!((r.0, r.2), (20, 316));
        ui.timers.command(Time::StopwatchToggle, start);
        let running = check(&ui, Page::Timers, dpi);
        assert!(running.contains(reset) && running.contains(Action::Time(Time::Lap)));
        let later = Clock {
            steady_ms: start.steady_ms + 1_000,
            ..start
        };
        ui.timers.command(Time::StopwatchToggle, later);
        let paused = check(&ui, Page::Timers, dpi);
        assert!(paused.contains(reset) && !paused.contains(Action::Time(Time::Lap)));
        ui.timers.command(Time::StopwatchReset, later);
        assert_eq!(empty.0, check(&ui, Page::Timers, dpi).0);
    }
}

#[test]
fn the_stopwatch_can_reach_every_lap_without_changing_the_clock() {
    let mut ui = demo();
    ui.timers.tab = Tab::Stopwatch;
    ui.timers.stopwatch.laps = (1..=50).map(|id| id * 1_000).collect();
    let saved = ui.timers.clone();
    for page in 0..17 {
        assert_eq!(ui.lap_page, page);
        let hits = check(&ui, Page::Timers, 144);
        assert_eq!(hits.contains(Action::LapPage(-1)), page != 0);
        assert_eq!(hits.contains(Action::LapPage(1)), page != 16);
        assert_eq!(ui.browse_laps(1), page != 16);
    }
    assert!(ui.browse_laps(i32::MIN));
    assert_eq!(ui.lap_page, 0);
    assert!(!ui.browse_laps(-1));
    assert_eq!(ui.timers, saved);
}

#[test]
fn panel_controls_for_transport_follow_the_selection_and_effective_size() {
    let mut ui = demo();
    ui.section = Section::Player;
    for left in [true, false] {
        ui.cfg.controls_left = left;
        let (s, hits) = tests::render(&ui, Some(Page::Settings), 120);
        for side in [true, false] {
            assert!(hits.contains(Action::ControlsLeft(side)));
        }
        ui.cfg.controls_left = !left;
        let (other, after) = tests::render(&ui, Some(Page::Settings), 120);
        assert!(s.pixels() != other.pixels());
        assert_eq!(after.0, hits.0);
    }
    ui.cfg.set_player_artist(false);
    ui.cfg.set_player_title(false);
    let no_text = tests::render(&ui, Some(Page::Settings), 96).1;
    assert!(no_text.contains(Action::ControlsLeft(false)));
    let buttons = ui.cfg.player_buttons_mut();
    buttons.play = false;
    buttons.next = false;
    buttons.previous = false;
    let hits = tests::render(&ui, Some(Page::Settings), 96).1;
    assert!(!hits.contains(Action::ControlsLeft(true)));
    assert!(!hits.contains(Action::ControlsLeft(false)));
}
#[test]
fn recording_excludes_application_names_and_account_details() {
    let mut ui = demo();
    ui.cfg.switch_profile(Profile::Recording);
    let private = |ui: &Ui, page| tests::render(ui, Some(page), 96).0.pixels().to_vec();
    let system = private(&ui, Page::System);
    ui.system.reading.as_mut().unwrap().top_cpu[0].name = "Private.exe".into();
    ui.data[0].profile = crate::quota::Profile::new("work", "Work");
    assert!(system == private(&ui, Page::System));
    let profile = ui.data[0].profile.as_mut().unwrap();
    profile.label = "Studio".into();
    profile.set_email(Some("user@example.test"));
    assert!(profile.email().is_some());
    ui.section = Section::Limits;
    ui.detail = Detail::Accounts;
    let alternate = private(&ui, Page::Limits);
    let list = private(&ui, Page::Settings);
    let profile = ui.data[0].profile.as_mut().unwrap();
    profile.set_email(Some("alternate@example.test"));
    profile.label = "Office".into();
    assert!(alternate == private(&ui, Page::Limits));
    assert!(list == private(&ui, Page::Settings));
}

#[test]
fn recording_protects_manual_media_and_device_views() {
    fn same(ui: &mut Ui, pages: &[Page], update: impl FnOnce(&mut Ui)) {
        let draw = |ui: &Ui, page| tests::render(ui, Some(page), 120).0.pixels().to_vec();
        let pixels: Vec<_> = pages.iter().map(|&page| draw(ui, page)).collect();
        update(ui);
        for (&page, before) in pages.iter().zip(pixels) {
            assert!(
                before == draw(ui, page),
                "exposed a private label in {page:?}"
            );
        }
    }
    let mut ui = demo();
    ui.cfg.switch_profile(Profile::Recording);
    ui.cfg.media = true;
    ui.cfg.motion = true;
    ui.cfg.artwork_colors = true;
    ui.cfg.bluetooth = true;
    ui.section = Section::Player;
    ui.sync_player_effects(Instant::now());
    assert!(ui.track_credit(ui.track.revision).is_none());
    same(
        &mut ui,
        &[Page::Media, Page::Strip(Widget::Player), Page::Settings],
        |ui| {
            ui.track.artist = "Person".into();
            ui.track.title = "A private family video".into();
            ui.track.cover = None;
            ui.sync_player_effects(Instant::now());
            assert!(!ui.track_fading());
        },
    );
    sample::players(&mut ui, 3);
    same(
        &mut ui,
        &[Page::Strip(Widget::Player), Page::Settings],
        |ui| {
            for (t, _) in &mut ui.players {
                t.title = "A private video".into();
                t.artist = "Person".into();
                t.cover = None;
            }
        },
    );
    same(&mut ui, &[Page::Brightness], |ui| {
        ui.brightness.displays[0].name = "Secret".into()
    });
    ui.section = Section::Sound;
    same(&mut ui, &[Page::Mixer, Page::Settings], |ui| {
        for entry in ui
            .audio
            .sessions
            .iter_mut()
            .chain(&mut ui.audio.mic)
            .chain(&mut ui.audio.output)
        {
            entry.name = "Private name".into();
        }
    });
    ui.outputs = Some(OutputMenu::example());
    same(&mut ui, &[Page::Mixer], |ui| {
        ui.outputs.as_mut().unwrap().data.entries[0].name = "Private headset".into()
    });
    ui.section = Section::Devices;
    ui.detail = Detail::Bluetooth;
    ui.accessories = vec![crate::devices::bluetooth::Accessory {
        key: 23,
        name: "First watch".into(),
        percent: 80,
    }];
    same(&mut ui, &[Page::Settings], |ui| {
        ui.accessories[0].name = "Second watch".into()
    });
}

fn each_page(ui: &mut Ui, mut visit: impl FnMut(&Ui, Page, &str)) {
    for (name, section, detail) in [
        ("panel", Section::Panel, Detail::Main),
        ("appearance", Section::Appearance, Detail::Main),
        ("profiles", Section::Panel, Detail::Profiles),
        ("visibility", Section::Panel, Detail::Visibility),
        ("screens", Section::Panel, Detail::Screens),
        ("shortcuts", Section::Hotkeys, Detail::Main),
        ("music", Section::Player, Detail::Main),
        ("ai", Section::Limits, Detail::Main),
    ] {
        ui.section = section;
        ui.detail = detail;
        ui.scroll = 0;
        visit(ui, Page::Settings, name);
        ui.scroll = ui.max_scroll();
        if ui.scroll > 0 {
            visit(ui, Page::Settings, &format!("{name}-end"));
        }
        ui.scroll = 0;
    }
    ui.section = Section::Appearance;
    for (name, widget) in [
        ("bright", Widget::Brightness),
        ("clock", Widget::Timers),
        ("system", Widget::System),
        ("player", Widget::Player),
        ("download", Widget::Downloads),
        ("speed", Widget::Speed),
        ("mixer", Widget::Mixer),
        ("speaker", Widget::Speaker),
        ("mic", Widget::Microphone),
    ] {
        ui.detail = Detail::Widget(widget);
        visit(ui, Page::Settings, &format!("look-{name}"));
        if widget == Widget::System {
            let saved = ui.cfg.icons.widgets.metrics;
            ui.cfg.icons.widgets.metrics = [false, false, true];
            visit(ui, Page::Settings, "look-system-one");
            ui.cfg.icons.widgets.metrics = [false; 3];
            visit(ui, Page::Settings, "look-system-icon");
            ui.cfg.icons.widgets.metrics = saved;
        }
    }
    ui.detail = Detail::Daylight;
    let mut edit = light::schedule::Editor::new(&ui.cfg.daylight);
    edit.edit(light::schedule::Edit::Toggle, &ui.brightness);
    ui.daylight = Some(Box::new(edit));
    visit(ui, Page::Settings, "schedule");
    if let Some(editor) = ui.daylight.as_mut() {
        editor.edit(
            light::schedule::Edit::Clock(1, crate::timers::Field::Hours),
            &ui.brightness,
        );
    }
    visit(ui, Page::Settings, "schedule-time");
    ui.daylight = None;
    let original = ui.displays.clone();
    ui.displays = (1..=4)
        .map(|id| crate::screens::Display {
            id,
            x: (id as i32 - 1) * 1920,
            width: 1920,
            height: 1080,
            dpi: 96,
            taskbar: true,
            ..Default::default()
        })
        .collect();
    ui.section = Section::Panel;
    ui.detail = Detail::Screens;
    ui.scroll = ui.max_scroll();
    visit(ui, Page::Settings, "four-screens");
    ui.scroll = 0;
    ui.displays = original;
    ui.detail = Detail::Main;
    for (name, page) in [
        ("brightness", Page::Brightness),
        ("system", Page::System),
        ("limits", Page::Limits),
        ("queue", Page::Downloads),
        ("player", Page::Media),
        ("bar", Page::Strip(Widget::Player)),
        ("cpu", Page::Strip(Widget::System)),
    ] {
        // A slow DPI or locale sweep can take longer than the freshness
        // window. Exercise the populated view on every display.
        if matches!(page, Page::System | Page::Strip(Widget::System)) {
            ui.system = Default::default();
            history(ui);
        }
        visit(ui, page, name);
    }
    ui.max_height = 480;
    visit(ui, Page::Downloads, "queue-small");
    ui.max_height = 0;
    ui.download_panel
        .composer
        .replace("https://youtu.be/SampleLink2");
    visit(ui, Page::Downloads, "quality");
    ui.cfg.controls_left = false;
    visit(ui, Page::Strip(Widget::Player), "bar-right");
    ui.cfg.controls_left = true;
    ui.pinned = true;
    for (tab, name) in [
        (Tab::Countdown, "timer"),
        (Tab::Alarm, "alarm"),
        (Tab::Stopwatch, "stopwatch"),
    ] {
        ui.timers.tab = tab;
        visit(ui, Page::Timers, name);
    }
    ui.timers.stopwatch.laps = (1..=50).map(|id| id * 3_120).collect();
    ui.browse_laps(1);
    visit(ui, Page::Timers, "laps");
    ui.timers.command(Time::StopwatchReset, Clock::now());
    visit(ui, Page::Timers, "stopwatch-empty");
    ui.brightness.displays[1].status = light::Status::Unconfirmed(29);
    visit(ui, Page::Brightness, "brightness-confirm");
    ui.timers.command(Time::CountdownReset, Clock::now());
    for (tab, name) in [(Tab::Countdown, "timer-entry"), (Tab::Alarm, "alarm-entry")] {
        ui.timers.tab = tab;
        ui.time_entry = crate::timers::Entry::from_state(&ui.timers, Clock::now());
        visit(ui, Page::Timers, name);
        ui.time_entry = None;
    }
}

#[test]
#[ignore = "DirectWrite audit for tools and panel preferences in all locales"]
fn translated_tool_cards() {
    let previous = i18n::language();
    let mut violations = std::collections::BTreeSet::new();
    let mut draws = 0;
    for language in Language::ALL {
        if language == Language::System {
            continue;
        }
        i18n::set_language(language);
        for (width, dpi) in [(404, 96), (706, 144)] {
            let mut ui = demo();
            ui.max_width = width;
            each_page(&mut ui, |ui, page, name| {
                let (w, h) = ui.size(Some(page));
                let mut s = Surface::new(w, h, dpi).unwrap();
                s.overflow = Some(Vec::new());
                ui.draw(&mut s, Some(page), NOW, None);
                draws += 1;
                for (rect, label, actual) in s.overflow.take().unwrap() {
                    violations.insert(format!(
                        "{name} {language:?} at {width}, {:?} {actual}/{} {label}",
                        (rect.0, rect.1),
                        rect.2
                    ));
                }
            });
        }
    }
    i18n::set_language(previous);
    let count = violations.len();
    eprintln!(
        "{draws} layouts. {count} lines wider than their slots.\n{}",
        violations.into_iter().collect::<Vec<_>>().join("\n")
    );
    assert_eq!(count, 0);
}

#[test]
#[ignore = "offscreen test-only rendering of invented tool data"]
fn render_panel_tools() {
    let prev = i18n::language();
    for (language, light, dpi, name) in [
        (Language::Ru, false, 96, "ru"),
        (Language::En, true, 144, "en"),
        (Language::En, false, 120, "wide"),
    ] {
        i18n::set_language(language);
        let mut ui = demo();
        ui.cfg.light = light;
        ui.light_bar = light;
        let dst = std::path::Path::new("target/Review/Tools").join(name);
        std::fs::create_dir_all(&dst).unwrap();
        each_page(&mut ui, |ui, page, label| {
            let (mut s, hits) = tests::render(ui, Some(page), dpi);
            viewport_tests::save_preview(&s, light, &dst.join(format!("{label}.png")));
            if page == Page::Limits {
                let &(_, forecast) = hits
                    .0
                    .iter()
                    .find(|e| matches!(e.1, Action::Insight(crate::insights::Command::Evidence(_))))
                    .unwrap();
                ui.draw(&mut s, Some(page), NOW, Some(forecast));
                viewport_tests::save_preview(&s, light, &dst.join("limits-hover.png"));
            }
        });
    }
    i18n::set_language(prev);
}

#[test]
#[ignore = "offscreen frames for checking an actual cover and text transition"]
fn render_track_transition() {
    let dst = std::path::Path::new("target/Review/Tools/motion");
    std::fs::create_dir_all(dst).unwrap();
    let mut ui = demo();
    ui.cfg.motion = true;
    ui.cfg.fit_title = false;
    ui.cfg.title_limit = 160;
    ui.cfg.light = false;
    ui.light_bar = false;
    ui.track.playing = false;
    let start = Instant::now();
    ui.sync_player_effects(start);
    ui.track.title = "End of Summer".into();
    ui.track.artist = "Midnight Station".into();
    ui.track.cover = Some(sample::cover(1));
    ui.track.item_id += 1;
    ui.track.revision += 1;
    ui.sync_player_effects(start);
    assert!(ui.track_fading());
    for i in 0..=12 {
        ui.advance_track_fades(start + std::time::Duration::from_millis(i * 15));
        for (page, label) in [
            (Page::Media, "card"),
            (Page::Strip(Widget::Player), "strip"),
        ] {
            let (s, _) = tests::render(&ui, Some(page), 192);
            viewport_tests::save_preview(&s, false, &dst.join(format!("{label}-{i:02}.png")));
        }
    }
    assert!(!ui.track_fading());
}
