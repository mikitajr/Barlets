//! Drive the real window handlers with a synthetic media channel. No session,
//! desktop action, hardware query or persistent user profile is opened.
use super::*;
use crate::{Action, Host, Mode, Page, Widget, Window, procedure};
use barlets::{canvas::Surface, model::Filter};
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::VK_RIGHT, WindowsAndMessaging::*};

fn player() -> (Host, Rx<MediaCommand>) {
    let mode = Mode {
        class: format!("Barlets.Test.Player.{:?}", std::thread::current().id()),
        demo: true,
        smoke: false,
        updates: false,
        sample: None,
        duration: 0,
        initial: None,
    };
    let mut host = Host::new(mode).unwrap();
    let (cmd, rx) = mpsc::channel();
    host.media = Some(Media {
        cmd,
        binding: MediaBinding::new(Filter::Spotify),
        visible: true,
    });
    host.ui.track.playing = false;
    host.ui.cfg.motion = false;
    host.page = Some(Page::Media);
    let (w, h) = host.ui.size(host.page);
    let mut s = Surface::new(w, h, 96).unwrap();
    host.fly.hits = host.ui.draw(&mut s, host.page, crate::now(), None);
    // Exercise asynchronous commands instead of the demo's synchronous seeks.
    host.mode.demo = false;
    (host, rx)
}

fn pointer(x: i32) -> isize {
    (143 << 16) | x as isize
}

fn at(host: &Host) -> i64 {
    host.ui.preview_time.unwrap_or_else(|| {
        host.ui
            .timeline
            .unwrap()
            .elapsed(host.ui.clock_ms, host.ui.track.playing)
    })
}

fn report(host: &mut Host, ms: i64) {
    let mut line = host.ui.timeline.unwrap();
    line.at_ms = ms;
    line.updated_ms = chrono::Utc::now().timestamp_millis();
    let binding = host.media.as_ref().unwrap().binding;
    host.tx.post(Update::Progress(
        binding,
        host.ui.track.revision,
        Some(line),
    ));
    host.updates();
}

#[test]
fn release_holds_the_selected_position_through_late_windows_samples() {
    let (mut host, _rx) = player();
    assert!(host.scrub_event(WM_LBUTTONDOWN, pointer(20)));
    assert!(host.scrub_event(WM_MOUSEMOVE, pointer(257)));
    assert_eq!(at(&host), 150_000);
    report(&mut host, 107_000);
    assert_eq!(at(&host), 150_000);
    assert!(host.scrub_event(WM_LBUTTONUP, pointer(257)));
    assert_eq!(at(&host), 150_000, "jumped back at mouse-up");
    report(&mut host, 108_000);
    assert_eq!(at(&host), 150_000, "stale sample after the request");
    report(&mut host, 150_000);
    assert_eq!(at(&host), 150_000);
    assert_eq!(host.ui.preview_time, None);
    report(&mut host, 12_000);
    assert_eq!(at(&host), 12_000, "external seek after confirmation");
}

#[test]
fn rapid_keyboard_and_reverse_seeks_keep_the_last_target() {
    let (mut host, _rx) = player();
    host.fly.focus = Some(Action::Seek(host.ui.track.revision));
    for wanted in [111_000, 116_000, 121_000] {
        assert!(host.seek_keys(VK_RIGHT));
        assert_eq!(at(&host), wanted);
    }
    host.scrub_event(WM_LBUTTONDOWN, pointer(99));
    host.scrub_event(WM_LBUTTONUP, pointer(99));
    report(&mut host, 121_000);
    assert_eq!(at(&host), 50_000);
    report(&mut host, 50_000);
    assert_eq!(host.ui.preview_time, None);
}

#[test]
fn star_click_queues_exactly_one_check_for_the_visible_track() {
    let (mut host, rx) = player();
    host.page = None;
    host.ui.cfg.locked = true;
    let page = Some(Page::Strip(Widget::Player));
    let w = host.ui.size(page).0;
    let mut s = Surface::new(w, 40, 96).unwrap();
    let mut windows = barlets::layout::ALL
        .map(|part| Window::slot(format!("{}.{part:?}", host.mode.class), Some(procedure)));
    let strip = &mut windows[Widget::Player as usize];
    *strip = Window::new(&format!("{}.Strip", host.mode.class), Some(procedure), true).unwrap();
    let hwnd = strip.raw;
    strip.hits = host.ui.draw(&mut s, page, crate::now(), None);
    host.slots.push(windows);
    let pos = (20 << 16) | (w - 1) as isize;
    host.handle(hwnd, WM_LBUTTONDOWN, 1, pos);
    host.handle(hwnd, WM_LBUTTONUP, 0, pos);
    assert!(matches!(rx.try_recv(), Ok(MediaCommand::ConfirmSpotify(1))));
    assert!(rx.try_recv().is_err());
    assert!(host.ui.saving);
    assert!(host.page.is_none());
}

#[test]
fn a_previous_song_cannot_swallow_the_next_favorite_click() {
    let (mut host, rx) = player();
    host.page = None;
    host.request_favorite();
    assert!(matches!(rx.try_recv(), Ok(MediaCommand::ConfirmSpotify(1))));
    host.invalidate_favorite();
    host.ui.track.revision = 2;
    host.request_favorite();
    assert!(matches!(rx.try_recv(), Ok(MediaCommand::ConfirmSpotify(2))));
    // A reply to a retired click must not consume the new pending check.
    host.mode.demo = true;
    host.mode.smoke = true;
    host.confirm_favorite(1, false);
    assert!(host.ui.saving && host.shortcut.is_some());
    assert!(host.page.is_none());
}

#[test]
fn a_completed_save_on_another_song_does_not_debounce_the_next_click() {
    use crate::spotify::local::{Outcome, Reply, Task};
    let (mut host, rx) = player();
    host.page = None;
    host.apply_liked(Reply {
        id: host.liked.advance(),
        revision: 1,
        task: Task::Set(true),
        outcome: Outcome::Changed(true),
    });
    host.ui.track.revision = 2;
    host.invalidate_favorite();
    host.request_favorite();
    assert!(matches!(rx.try_recv(), Ok(MediaCommand::ConfirmSpotify(2))));
}

#[test]
fn failed_favorite_confirmation_does_not_open_a_player_window() {
    let (mut host, rx) = player();
    host.page = None;
    host.request_favorite();
    assert!(matches!(rx.try_recv(), Ok(MediaCommand::ConfirmSpotify(1))));
    host.mode.demo = true;
    host.mode.smoke = true;
    host.confirm_favorite(1, false);
    assert!(!host.ui.saving);
    assert!(host.ui.favorite_issue.is_some());
    assert!(host.page.is_none());
}

#[test]
fn a_late_seek_error_does_not_cancel_a_second_request() {
    let (mut host, rx) = player();
    let binding = host.media.as_ref().unwrap().binding;
    let mut seek = |x| {
        host.scrub_event(WM_LBUTTONDOWN, pointer(x));
        host.scrub_event(WM_LBUTTONUP, pointer(x));
        let MediaCommand::Control(1, barlets::media::Transport::Seek(..), stamp) =
            rx.try_recv().unwrap()
        else {
            panic!("expected seek")
        };
        stamp
    };
    let a = seek(257);
    let b = seek(99);
    host.tx.post(Update::SeekFailed(binding, 1, a));
    host.updates();
    assert_eq!(at(&host), 50_000);
    host.tx.post(Update::SeekFailed(binding, 1, b));
    host.updates();
    assert_eq!(at(&host), 106_000);
    assert!(host.pending_seek.is_none());
}

#[test]
fn wheel_is_bound_to_the_painted_session_including_compact_controls() {
    let (mut host, _rx) = player();
    let page = Some(Page::Strip(Widget::Player));
    for n in 1..=3 {
        barlets::view::sample::players(&mut host.ui, n);
        for dpi in [96, 120, 144, 192, 240] {
            for w in [
                host.ui.size(page).0,
                if n == 1 {
                    host.ui.size(page).0
                } else {
                    n as i32 * 55 + 1
                },
            ] {
                let mut canvas = Surface::new(w, 40, dpi).unwrap();
                let hits = host.ui.draw(&mut canvas, page, crate::now(), None);
                for k in 0..n as i32 {
                    let sid = k as u64 + 1;
                    let actual = host.ui.player_by_id(sid).unwrap().0;
                    assert!(actual.audio_app.is_some());
                    for x in [w * k / n as i32, w * (k + 1) / n as i32 - 1] {
                        assert_eq!(
                            hits.wheel_player(x),
                            Some(sid),
                            "n={n} x={x} w={w} dpi={dpi}"
                        );
                    }
                }
                let before = hits.wheel_player(0);
                if n > 1 {
                    host.ui.players.reverse();
                    assert_eq!(hits.wheel_player(0), before);
                    host.ui.players.reverse();
                }
            }
        }
    }
}

#[test]
fn player_wheel_never_moves_the_mixer_and_keeps_each_apps_amount() {
    let (mut host, _rx) = player();
    host.mode.demo = true;
    host.page = None;
    host.ui.cfg.audio_step = 2;
    barlets::view::sample::players(&mut host.ui, 3);
    let output = host.ui.audio.output.clone();
    for (id, delta, expected) in [
        (1, 120, 52),
        (1, 120, 54),
        (2, -120, 48),
        (3, 240, 54),
        (1, -120, 52),
        (2, 12000, 100),
        (2, -120, 98),
        (3, -12000, 0),
    ] {
        host.turn_player(0, id, delta);
        let feedback = host.player_audio.feedback(0).expect("a scoped meter");
        assert_eq!((feedback.session, feedback.level), (id, Some(expected)));
        assert!(host.page.is_none());
        assert_eq!(host.ui.track.session_id, 1);
        assert!(host.master.level(0).is_none());
        assert_eq!(host.ui.audio.output, output);
    }
    host.turn_player(0, 100, 120);
    assert_eq!(host.player_audio.feedback(0).unwrap().session, 3);
    assert!(host.player_audio.feedback(1).is_none());
}

#[test]
fn one_missing_timeline_cannot_collapse_a_drag_or_pending_seek() {
    let (mut h, _rx) = player();
    let binding = h.media.as_ref().unwrap().binding;
    let empty = |h: &mut Host| {
        h.tx.post(Update::Progress(binding, 1, None));
        h.updates();
    };
    assert!(h.scrub_event(WM_LBUTTONDOWN, pointer(99)));
    empty(&mut h);
    assert_eq!(h.ui.preview_time, Some(50_000));
    assert!(h.scrub_event(WM_LBUTTONUP, pointer(99)));
    empty(&mut h);
    assert_eq!(h.ui.preview_time, Some(50_000));
    report(&mut h, 50_000);
    empty(&mut h);
    assert!(h.ui.timeline.is_none());
}

#[test]
fn a_passive_spotify_read_cannot_turn_a_save_click_into_removal() {
    use crate::spotify::local::{Outcome, Reply, Task};
    let (mut h, _rx) = player();
    h.mode.demo = true;
    h.ui.favorite = crate::Favorite::Unknown;
    h.ui.checking_liked = true;
    let passive = Reply {
        id: h.liked.advance(),
        revision: h.ui.track.revision,
        task: Task::Read,
        outcome: Outcome::Observed(true),
    };
    h.down = Some((h.fly.raw, Action::Star));
    h.apply_liked(passive);
    assert_eq!(h.ui.favorite, crate::Favorite::Unknown);
    assert!(!h.ui.checking_liked);
    h.down = None;
    let proof = Reply {
        id: h.liked.advance(),
        revision: h.ui.track.revision,
        task: Task::Read,
        outcome: Outcome::Observed(true),
    };
    h.apply_liked(proof);
    assert_eq!(h.ui.favorite, crate::Favorite::Saved);
}

fn web_player(id: u32, name: &str, title: &str, vol: u8, can_vol: bool, active: u32) -> String {
    let flag = u8::from(can_vol);
    format!(
        "0 {id} {id}|{name}|{title}|Aria|Dawn||0|12.5|180|{vol}|0|1|0|1|3|1|1|1|1|{flag}|0|0|0|55|62|{active}|"
    )
}

fn web_change(id: u32, key: usize, text: &str) -> String {
    let mut fields = [""; 26];
    fields[key] = text;
    format!("1 {id} {}|", fields.join("|"))
}

fn publish_web(host: &mut Host, session: &music::web::Session, policy: Policy) {
    // Match the headless host's empty slot list, without inspecting Explorer.
    host.desktop.bars.clear();
    let binding = host.media.as_ref().unwrap().binding;
    host.tx
        .post(Update::Music(binding, session.selections(policy)));
    host.updates();
}

#[test]
fn site_wheel_burst_composes_reversals_ignores_late_echoes_and_clamps_once() {
    let (mut host, rx) = player();
    host.page = None;
    host.ui.cfg.audio_step = 4;
    barlets::view::sample::players(&mut host.ui, 2);
    let mut policy = Policy::from(Filter::All);
    policy.browser = true;
    policy.multiple = true;
    host.media.as_mut().unwrap().binding = MediaBinding::new(policy);
    host.media.as_mut().unwrap().visible = false;

    let mut web = music::web::Session::default();
    assert!(web.ingest(&web_player(1, "YouTube Music", "First", 70, true, 90), 0));
    assert!(web.ingest(&web_player(2, "SoundCloud", "MutedCap", 80, false, 50), 1));
    publish_web(&mut host, &web, policy);

    let songs = web.selections(policy);
    let (yt, sc) = (&songs[0].0, &songs[1].0);
    assert!(yt.audio_app.is_none() && sc.audio_app.is_none());
    assert_eq!((yt.site_volume, sc.site_volume), (Some(70), None));
    let output = host.ui.audio.output.clone();

    let expect_vol = |rev: u64, wanted: u8| {
        let Ok(MediaCommand::Control(r, Transport::Volume(v), _)) = rx.try_recv() else {
            panic!("expected site volume command {wanted}");
        };
        assert_eq!((r, v), (rev, wanted));
    };

    host.turn_player(0, yt.session_id, 120);
    expect_vol(yt.revision, 74);
    host.turn_player(0, yt.session_id, 240);
    expect_vol(yt.revision, 82);

    // A late intermediate site echo arrives mid-burst; neither the next forward
    // step nor a direction reversal back to the echoed level may lose steps.
    assert!(web.ingest(&web_change(1, 9, "74"), 10));
    publish_web(&mut host, &web, policy);
    host.turn_player(0, yt.session_id, 120);
    expect_vol(yt.revision, 86);
    assert_eq!(host.player_audio.feedback(0).unwrap().level, Some(86));

    host.turn_player(0, yt.session_id, -360);
    expect_vol(yt.revision, 74);
    assert_eq!(host.player_audio.feedback(0).unwrap().level, Some(74));

    // Saturation at 100% sends one boundary update and absorbs extra notches.
    host.turn_player(0, yt.session_id, 1200);
    expect_vol(yt.revision, 100);
    host.turn_player(0, yt.session_id, 120);
    assert!(rx.try_recv().is_err(), "duplicate clamped volume command");
    assert_eq!(host.player_audio.feedback(0).unwrap().level, Some(100));

    // An incapable site shows brief unavailable feedback without browser/master fallback.
    host.turn_player(0, sc.session_id, -120);
    assert!(rx.try_recv().is_err());
    let muted = host.player_audio.feedback(0).unwrap();
    assert_eq!((muted.session, muted.level), (sc.session_id, None));
    assert!(host.master.level(0).is_none());
    assert_eq!(host.ui.audio.output, output);
}

#[test]
fn site_timer_reconciliation_waits_out_bursts_and_tracks_revision_or_quantized_replies() {
    let (mut host, rx) = player();
    host.page = None;
    host.ui.cfg.audio_step = 2;
    let mut policy = Policy::from(Filter::All);
    policy.browser = true;
    host.media.as_mut().unwrap().binding = MediaBinding::new(policy);
    host.media.as_mut().unwrap().visible = false;

    let mut web = music::web::Session::default();
    assert!(web.ingest(&web_player(7, "YouTube Music", "Alpha", 60, true, 10), 0));
    publish_web(&mut host, &web, policy);
    let sid = web.selections(policy)[0].0.session_id;

    let take_vol = || match rx.try_recv() {
        Ok(MediaCommand::Control(rev, Transport::Volume(v), _)) => (rev, v),
        _ => panic!("expected site volume command"),
    };

    host.turn_player(0, sid, 120);
    host.turn_player(0, sid, 120);
    assert_eq!(take_vol().1, 62);
    assert_eq!(take_vol().1, 64);

    // Early timer wake during an active burst preserves the burst target over stale echoes.
    assert!(web.ingest(&web_change(7, 9, "62"), 20));
    publish_web(&mut host, &web, policy);
    host.player_audio.age_site(sid, 250);
    host.reconcile_site_level();
    assert_eq!(host.player_audio.feedback(0).unwrap().level, Some(64));

    // A song transition rotates track.revision on the same tab session; continuing
    // the burst and reconciling after ACK_MS must not drop steps or flash unavailable.
    assert!(web.ingest(&web_change(7, 2, "Beta"), 30));
    publish_web(&mut host, &web, policy);
    let next_rev = web.selections(policy)[0].0.revision;
    host.turn_player(0, sid, 120);
    assert_eq!(take_vol(), (next_rev, 66));

    assert!(web.ingest(&web_change(7, 9, "66"), 40));
    assert!(web.ingest(&web_change(7, 2, "Gamma"), 50));
    publish_web(&mut host, &web, policy);
    host.player_audio.age_site(sid, 700);
    host.reconcile_site_level();
    assert_eq!(host.player_audio.feedback(0).unwrap().level, Some(66));

    // Quantized site volume is reflected once the acknowledgment window elapses.
    host.turn_player(0, sid, 120);
    assert_eq!(take_vol().1, 68);
    assert!(web.ingest(&web_change(7, 9, "65"), 60));
    publish_web(&mut host, &web, policy);
    host.player_audio.age_site(sid, 700);
    host.reconcile_site_level();
    assert_eq!(host.player_audio.feedback(0).unwrap().level, Some(65));

    // Losing volume capability reconciles to brief unavailable feedback without repeats.
    host.turn_player(0, sid, 120);
    assert_eq!(take_vol().1, 67);
    assert!(web.ingest(&web_change(7, 19, "0"), 70));
    publish_web(&mut host, &web, policy);
    host.player_audio.age_site(sid, 700);
    host.reconcile_site_level();
    assert_eq!(host.player_audio.feedback(0).unwrap().level, None);
}

#[test]
fn stale_session_replies_and_reordered_strip_keep_open_card_and_active_lane_intact() {
    let (mut host, _rx) = player();
    barlets::view::sample::players(&mut host.ui, 2);
    host.page = Some(Page::Media);
    let app1 = host.ui.player_by_id(1).unwrap().0.audio_app;
    let app2 = host.ui.player_by_id(2).unwrap().0.audio_app;

    // Paint the strip, reorder players in memory before repaint, and verify
    // scrolling over the second cell's compact button still targets session 2.
    let strip_page = Some(Page::Strip(Widget::Player));
    let strip_w = host.ui.size(strip_page).0;
    let mut canvas = Surface::new(strip_w, 40, 96).unwrap();
    let hits = host.ui.draw(&mut canvas, strip_page, crate::now(), None);
    host.ui.players.reverse();
    let target = hits.wheel_player(strip_w - 2).unwrap();
    assert_eq!(target, 2);

    host.player_audio.stage_request(0, 1, app1, 1, 2);
    host.player_audio.stage_request(0, target, app2, 1, -4);

    // Late reply from session 1 is retired without replacing session 2's meter.
    host.player_result(target, 1, Some(46), false);
    host.player_result(1, 1, Some(80), true);
    let shown = host.player_audio.feedback(0).unwrap();
    assert_eq!((shown.session, shown.level), (2, Some(46)));
    assert_eq!(host.page, Some(Page::Media));
    assert_eq!(host.ui.track.session_id, 1);
    assert!(host.master.level(0).is_none());

    // Settled readback reports the real session gain when clamped externally.
    host.player_result(2, 1, Some(44), true);
    assert_eq!(host.player_audio.feedback(0).unwrap().level, Some(44));

    // Removing session 2 drops its lane and suppresses any trailing reply.
    host.ui.players.retain(|(t, _)| t.session_id == 1);
    host.player_audio.retain(&host.ui);
    host.player_result(2, 1, Some(40), true);
    host.tick_player_level();
    assert!(host.player_audio.feedback(0).is_none());
}
