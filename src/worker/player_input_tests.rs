//! Drive the real window handlers with a synthetic media channel. No session,
//! desktop action, hardware query or persistent user profile is opened.
use super::*;
use crate::{Action, Host, Mode, Page, Widget};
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

fn transport_pixels(host: &Host, page: Page, action: Action) -> Vec<u32> {
    let (w, h) = host.ui.size(Some(page));
    let mut surface = Surface::new(w, h, 96).unwrap();
    let hits = host.ui.draw(&mut surface, Some(page), crate::now(), None);
    surface.finish();
    let r = hits.0.into_iter().find(|&(_, a)| a == action).unwrap().0;
    surface
        .pixels()
        .chunks_exact(w as usize)
        .skip(r.1 as usize)
        .take(r.3 as usize)
        .flat_map(|line| line[r.0 as usize..(r.0 + r.2) as usize].iter().copied())
        .collect()
}

#[test]
fn transport_responds_in_first_paint_before_the_media_worker_can_reply() {
    let (mut host, rx) = player();
    for command in [Transport::Toggle, Transport::Next, Transport::Previous] {
        host.clear_transport();
        let action = Action::Control(command);
        let strip = Page::Strip(Widget::Player);
        let button = transport_pixels(&host, strip, action);
        let card = transport_pixels(&host, Page::Media, action);
        host.action(action);
        assert!(matches!(rx.try_recv(), Ok(MediaCommand::Control(1, a, _)) if a == command));
        assert!(
            transport_pixels(&host, strip, action) != button,
            "{command:?} strip"
        );
        assert!(
            transport_pixels(&host, Page::Media, action) != card,
            "{command:?} card"
        );
        assert!(!host.ui.track.playing);
    }
}

#[test]
fn prism_starts_on_each_play_even_if_windows_has_not_sent_a_snapshot() {
    let (mut h, rx) = player();
    h.system_motion = true;
    h.ui.reduced = false;
    h.ui.cfg.media = true;
    h.ui.cfg.motion = true;
    h.ui.cfg.effect = barlets::model::Effect::Prism;
    h.motion();
    let strip = Page::Strip(Widget::Player);
    let snapshot = |h: &Host| {
        let (w, height) = h.ui.size(Some(strip));
        let mut s = Surface::new(w, height, 96).unwrap();
        h.ui.draw(&mut s, Some(strip), crate::now(), None);
        s.finish();
        // Exclude the entire control area. A changed pause icon is not enough.
        s.pixels()
            .chunks_exact(w as usize)
            .flat_map(|row| row[..w as usize / 2].iter().copied())
            .collect::<Vec<_>>()
    };
    let baseline = snapshot(&h);
    for _ in 0..3 {
        h.action(Action::Control(Transport::Toggle));
        let MediaCommand::Control(_, Transport::Toggle, issued) = rx.try_recv().unwrap() else {
            panic!("missing play")
        };
        assert!(!h.ui.track.playing);
        let playing = snapshot(&h);
        let changed = playing
            .iter()
            .zip(&baseline)
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 40, "first frame only changed {changed} pixels");
        let old = h.ui.track.clone();
        h.confirm_transport(&[(old, h.ui.timeline)]);
        assert!(snapshot(&h) == playing);
        let deadline = issued + Duration::from_secs(2);
        h.expire_transport(deadline);
        assert!(h.ui.advance_player_effects(deadline + Duration::from_millis(200)));
        assert!(snapshot(&h) == baseline);
        h.ui.track.revision += 1;
    }
}

#[test]
fn delayed_ack_does_not_change_the_cover_effect_or_the_progress_color() {
    let (mut h, rx) = player();
    h.system_motion = true;
    h.ui.reduced = false;
    h.ui.cfg.media = true;
    h.ui.cfg.media_progress = true;
    h.ui.cfg.motion = true;
    let page = Some(Page::Strip(Widget::Player));
    let (width, height) = h.ui.size(page);
    let mut surface = Surface::new(width, height, 96).unwrap();
    // Hold position constant so changes here can only be visual.
    h.ui.timeline.as_mut().unwrap().rate_milli = 0;
    for style in [
        barlets::model::Effect::Prism,
        barlets::model::Effect::Silk,
        barlets::model::Effect::Rhythm,
    ] {
        h.ui.track.playing = false;
        h.ui.track.revision += 1;
        h.ui.cfg.effect = style;
        h.motion();
        h.ui.advance_player_effects(std::time::Instant::now() + Duration::from_secs(2));
        h.action(Action::Control(Transport::Toggle));
        let MediaCommand::Control(_, Transport::Toggle, sent) = rx.try_recv().unwrap() else {
            panic!("missing play")
        };
        h.ui.draw(&mut surface, page, crate::now(), None);
        for i in 1..=31 {
            h.ui.frame += 1;
            h.ui.advance_player_effects(sent + Duration::from_millis(i * 32));
            h.ui.draw_motion(&mut surface, None);
        }
        let before = surface.pixels().to_vec();
        let mut playing = h.ui.track.clone();
        playing.playing = true;
        playing.revision += 1;
        h.confirm_transport(&[(playing.clone(), h.ui.timeline)]);
        h.ui.track = playing;
        h.motion();
        h.ui.draw(&mut surface, page, crate::now(), None);
        let rows: Vec<_> = surface
            .pixels()
            .chunks_exact(width as usize)
            .zip(before.chunks_exact(width as usize))
            .enumerate()
            .filter_map(|(i, (old, new))| (old != new).then_some(i))
            .collect();
        assert!(
            rows.is_empty(),
            "{style:?}: visual changes in rows {rows:?}"
        );
    }
}

#[test]
fn capability_change_before_ack_never_flashes_pause_or_orphans_a_failure() {
    let (mut h, rx) = player();
    let click = Action::Control(Transport::Toggle);
    for failure in [true, false] {
        h.action(click);
        let MediaCommand::Control(original, Transport::Toggle, issued) = rx.try_recv().unwrap()
        else {
            panic!("missing play")
        };
        let mut update = h.ui.track.clone();
        update.revision += 1;
        update.seekable = !update.seekable;
        h.confirm_transport(&[(update.clone(), h.ui.timeline)]);
        h.ui.track = update;
        assert!(h.ui.visual_playing(&h.ui.track));
        assert!(rx.try_recv().is_err());
        if failure {
            h.reject_transport(original, issued);
            assert!(!h.ui.visual_playing(&h.ui.track));
            assert!(h.ui.transport_feedback.is_empty());
        } else {
            h.action(click);
            assert!(!h.ui.visual_playing(&h.ui.track));
            assert!(rx.try_recv().is_err());
            let mut playing = h.ui.track.clone();
            playing.revision += 1;
            playing.playing = true;
            h.confirm_transport(&[(playing.clone(), h.ui.timeline)]);
            h.ui.track = playing;
            assert!(
                matches!(rx.try_recv(), Ok(MediaCommand::Control(rev,Transport::Toggle,_)) if rev == h.ui.track.revision)
            );
            h.reject_transport(original, issued);
            assert!(!h.ui.visual_playing(&h.ui.track));
            assert!(rx.try_recv().is_err());
        }
    }
}

#[test]
fn play_then_pause_while_waiting_uses_the_confirmed_revision() {
    let (mut h, rx) = player();
    let click = Action::Control(Transport::Toggle);
    h.action(click);
    let MediaCommand::Control(1, Transport::Toggle, first) = rx.try_recv().unwrap() else {
        panic!("missing play")
    };
    let old = h.ui.track.clone();
    h.confirm_transport(&[(old.clone(), h.ui.timeline)]);
    assert!(h.ui.transport_feedback[0].playing);
    h.action(click);
    assert!(!h.ui.transport_feedback[0].playing);
    assert!(rx.try_recv().is_err());
    let mut playing = old;
    playing.revision = 42;
    playing.playing = true;
    h.confirm_transport(&[(playing.clone(), h.ui.timeline)]);
    let MediaCommand::Control(42, Transport::Toggle, _) = rx.try_recv().unwrap() else {
        panic!("pause was not tied to the new revision")
    };
    h.ui.track = playing;
    h.reject_transport(1, first);
    assert_eq!(h.ui.transport_feedback[0].revision, 42);
    let mut paused = h.ui.track.clone();
    paused.playing = false;
    paused.revision = 43;
    h.confirm_transport(&[(paused, h.ui.timeline)]);
    assert!(h.ui.transport_feedback.is_empty());
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_new_song_or_session_never_receives_a_followup_toggle() {
    let (mut h, rx) = player();
    for different in ["song", "session", "same display name"] {
        h.action(Action::Control(Transport::Toggle));
        h.action(Action::Control(Transport::Toggle));
        assert!(rx.try_recv().is_ok());
        let mut next = h.ui.track.clone();
        next.revision = 900;
        next.playing = true;
        match different {
            "song" => next.title.push_str(" remix"),
            "session" => next.session_id += 1,
            _ => next.item_id += 1,
        }
        h.confirm_transport(&[(next, h.ui.timeline)]);
        assert!(h.ui.transport_feedback.is_empty());
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn skip_feedback_cannot_undo_an_unconfirmed_play_icon() {
    let (mut h, rx) = player();
    let strip = Page::Strip(Widget::Player);
    let toggle = Action::Control(Transport::Toggle);
    h.action(toggle);
    let expected = transport_pixels(&h, strip, toggle);
    let sent = match rx.try_recv().unwrap() {
        MediaCommand::Control(_, Transport::Toggle, sent) => sent,
        _ => panic!("missing play"),
    };
    for action in [Transport::Next, Transport::Previous] {
        h.action(Action::Control(action));
        assert_eq!(h.ui.transport_feedback.len(), 2);
        assert!(transport_pixels(&h, strip, toggle) == expected);
    }
    h.expire_transport(sent + Duration::from_millis(500));
    assert_eq!(h.ui.transport_feedback.len(), 1);
    assert!(transport_pixels(&h, strip, toggle) == expected);
}

#[test]
fn grouped_buttons_respond_individually_and_revert_on_error_or_timeout() {
    let (mut h, rx) = player();
    barlets::view::sample::players(&mut h.ui, 2);
    let strip = Page::Strip(Widget::Player);
    let a = Action::PlayerControl(1, Transport::Toggle);
    let b = Action::PlayerControl(2, Transport::Toggle);
    let before_a = transport_pixels(&h, strip, a);
    let before_b = transport_pixels(&h, strip, b);
    h.action(b);
    assert!(transport_pixels(&h, strip, b) != before_b);
    assert!(transport_pixels(&h, strip, a) == before_a);
    let MediaCommand::Control(2, Transport::Toggle, sent) = rx.try_recv().unwrap() else {
        panic!("wrong transport target")
    };
    let binding = h.media.as_ref().unwrap().binding;
    h.tx.post(Update::ControlFailed(binding, 2, sent));
    h.updates();
    assert!(transport_pixels(&h, strip, b) == before_b);
    h.action(a);
    h.action(b);
    assert_eq!(h.ui.transport_feedback.len(), 2);
    h.expire_transport(std::time::Instant::now() + Duration::from_secs(3));
    assert!(h.ui.transport_feedback.is_empty());
    assert!(transport_pixels(&h, strip, a) == before_a);
    assert!(transport_pixels(&h, strip, b) == before_b);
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
