//! Source picker shares the same settings pane as the charge editor.
use super::*;
use crate::music::{
    Player, Source, Sources,
    web::{Link, PORT, is_web},
};
const ROWS: usize = 6;
#[derive(Clone, Copy)]
enum Check {
    Off,
    Mixed,
    On,
}
impl Paint<'_> {
    fn source_check(&mut self, row: R, action: Action, state: Check, base: Color) {
        self.target(row, action);
        let t = self.t;
        let hover = self.hover == Some(action);
        let bg = if hover {
            blend(base, t.ink, 0.075)
        } else {
            base
        };
        if bg != t.bg {
            self.s.fill(row, 11, bg);
        }
        let box_rect = R(row.0 + 10, row.1 + (row.3 - 19) / 2, 19, 19);
        let edge = match state {
            Check::Off if hover => t.ink,
            Check::Off => t.dim,
            _ => t.accent,
        };
        self.s.fill(box_rect, 5, edge);
        match state {
            Check::On => self.s.mark(box_rect.inset(2), Mark::Check, t.contrast),
            Check::Mixed => self
                .s
                .fill(R(box_rect.0 + 4, box_rect.1 + 8, 11, 3), 1, t.contrast),
            Check::Off => self.s.fill(box_rect.inset(1), 4, bg),
        }
    }
}
impl Ui {
    pub fn music_sources(&self) -> Sources {
        let mut seen = self.inventory.installed.merge(self.sessions);
        // The last session snapshot can outlive a change of settings.
        if !self.cfg.multiple_players {
            seen = seen.without(Source::app(Player::Browser));
        }
        if self.cfg.web_music {
            seen
        } else {
            seen.apps()
        }
    }
    pub fn music_pages(&self) -> usize {
        self.music_sources().count().div_ceil(ROWS).max(1)
    }
    pub(in crate::view) fn spotify_installed(&self) -> bool {
        self.music_sources().has(Source::app(Player::Spotify))
            || self
                .player_tracks()
                .any(|t| t.source == Some(Kind::Spotify))
    }
    fn source_playing(&self, source: Source) -> Option<bool> {
        // Windows identifies the browser, while WebNowPlaying identifies a site.
        // If a source has several sessions, a playing one takes precedence.
        self.player_tracks()
            .filter(|t| match t.source {
                None => false,
                Some(Kind::Browser) if !is_web(t.revision) => {
                    source == Source::app(Player::Browser)
                }
                Some(kind) => {
                    source.web == (kind == Kind::Browser) && t.name == source.player.name()
                }
            })
            .map(|t| t.playing)
            .max()
    }
    fn music_summary(&self) -> String {
        if self.cfg.all_sources() {
            return crate::tr!(music_all_players).into();
        }
        let sources = self.music_sources();
        let music = self.cfg.music();
        let mut selected = sources.iter().filter(|s| music.allows(*s));
        let Some(first) = selected.next() else {
            return if self.cfg.music_selection.is_some_and(Sources::is_empty) {
                crate::tr!(music_none_selected).into()
            } else {
                crate::tr!(music_none_available).into()
            };
        };
        let count = 1 + selected.count();
        if count > 1 {
            crate::tr!(music_selected_count, count = count, total = sources.count())
        } else if first.web {
            crate::tr!(music_site_name, name = first.player.caption())
        } else {
            first.player.caption().into()
        }
    }
    pub(in crate::view) fn music_picker(&self, p: &mut Paint, r: R) {
        let t = p.t;
        let mid = r.1 + r.3 / 2;
        p.button(r, Action::Detail(Detail::Music), t.surface, r.3 / 2);
        p.s.mark(R(r.0 + 13, mid - 9, 18, 18), Mark::Music, t.ink);
        p.s.left(
            R(r.0 + 39, r.1, 86, r.3),
            crate::tr!(music_sources),
            13,
            600,
            t.ink,
        );
        p.s.right(
            R(r.0 + 127, r.1, r.2 - 161, r.3),
            &self.music_summary(),
            13,
            530,
            t.muted,
        );
        p.s.mark(R(r.0 + r.2 - 26, mid - 8, 16, 16), Mark::Right, t.muted);
    }
    pub(super) fn music_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let sources = self.music_sources();
        let settings = self.cfg.music();
        let count = sources.count();
        let active = sources.iter().filter(|s| settings.allows(*s)).count();
        let pages = self.music_pages();
        let page = self.music_page.min(pages - 1);
        let end = b.x + b.w;
        let top = b.y + 78;
        let master = R(b.x, top, b.w - if pages > 1 { 110 } else { 0 }, 38);
        let state = if self.cfg.all_sources() {
            Check::On
        } else if active == 0 {
            Check::Off
        } else {
            // A hand-picked list stays explicit even if it happens to contain
            // every currently visible player. It excludes future discoveries.
            Check::Mixed
        };
        p.source_check(master, Action::AllSources, state, t.surface);
        let all = crate::tr!(music_all_players);
        p.s.left(
            R(b.x + 40, top, master.2 - 111, 38),
            if p.s.text_width(all, 14, 640) > master.2 - 111 {
                crate::tr!(music_all)
            } else {
                all
            },
            14,
            640,
            t.ink,
        );
        if count != 0 {
            p.s.right(
                R(b.x + master.2 - 73, top, 60, 38),
                &crate::tr!(music_count, active = active, count = count),
                12,
                580,
                t.muted,
            );
        }
        if pages > 1 {
            p.s.center(
                R(end - 73, top, 37, 38),
                &format!("{} / {}", page + 1, pages),
                12,
                580,
                t.muted,
            );
            for (x, icon, to) in [
                (end - 104, Mark::Back, page.checked_sub(1)),
                (
                    end - 35,
                    Mark::Right,
                    (page + 1 < pages).then_some(page + 1),
                ),
            ] {
                let r = R(x, top + 3, 30, 32);
                if let Some(to) = to {
                    p.head_icon(r, Action::MusicPage(to), icon, 16);
                } else {
                    p.s.mark(R(x + 7, top + 11, 16, 16), icon, blend(t.bg, t.muted, 0.35));
                }
            }
        }
        if count == 0 {
            p.s.mark(R(b.x + b.w / 2 - 15, b.y + 196, 30, 30), Mark::Music, t.dim);
            p.s.center(
                R(b.x, b.y + 235, b.w, 32),
                crate::tr!(music_no_players),
                16,
                650,
                t.ink,
            );
            p.s.center(
                R(b.x, b.y + 268, b.w, 24),
                crate::tr!(music_refresh_hint),
                13,
                500,
                t.muted,
            );
        }
        for (i, source) in sources.iter().skip(ROWS * page).take(ROWS).enumerate() {
            let y = b.y + 122 + i as i32 * 47;
            let on = settings.allows(source);
            let current = if on {
                self.source_playing(source)
            } else {
                None
            };
            let row = R(b.x, y, b.w, 45);
            p.source_check(
                row,
                Action::Source(source),
                if on { Check::On } else { Check::Off },
                t.bg,
            );
            p.s.player_brand(R(b.x + 42, y + 9, 27, 27), source.player, self.cfg.light);
            let text = b.x + 81;
            let width = b.w - if current.is_some() { 173 } else { 91 };
            p.s.left(
                R(text, y + 2, width, 23),
                source.player.caption(),
                b.text(),
                630,
                if on { t.ink } else { t.muted },
            );
            p.s.left(
                R(text, y + 23, width, 19),
                if source.web {
                    crate::tr!(music_source_web)
                } else {
                    crate::tr!(music_source_app)
                },
                12,
                490,
                t.dim,
            );
            if let Some(playing) = current {
                let signal = if self.cfg.light { 0x007451 } else { 0x48deac };
                let label = if playing {
                    crate::tr!(music_playing)
                } else {
                    crate::tr!(music_paused)
                };
                if playing && p.s.text_width(label, 12, 600) <= 53 {
                    for (i, h) in [6, 12, 8].into_iter().enumerate() {
                        p.s.fill(R(end - 79 + i as i32 * 4, y + 22 - h / 2, 2, h), 1, signal);
                    }
                }
                p.s.right(
                    R(end - 86, y, 74, 45),
                    label,
                    12,
                    600,
                    if playing { signal } else { t.dim },
                );
            }
            if page * ROWS + i + 1 < count && i + 1 < ROWS {
                p.s.fill(
                    R(b.x + 41, y + 45, b.w - 51, 1),
                    0,
                    blend(t.bg, t.edge, 0.64),
                );
            }
        }
        if self.inventory.browser || self.cfg.web_music {
            p.rule(b.x, b.y + 407, b.w);
            p.check(
                b,
                417,
                crate::tr!(music_browser_music),
                Action::WebMusic,
                self.cfg.web_music,
            );
            let status = match self.web_link {
                Link::Off if self.cfg.web_music && !self.cfg.media => crate::tr!(music_player_off),
                Link::Off if self.cfg.web_music => crate::tr!(music_connecting),
                Link::Off => "WebNowPlaying",
                Link::Connected if sources.sites().is_empty() => crate::tr!(music_play_site),
                Link::Connected => crate::tr!(music_connected),
                Link::Listening => crate::tr!(music_waiting),
                Link::Busy => crate::tr!(music_port_busy),
            };
            p.s.left(
                R(b.x, b.y + 461, b.w - 126, 34),
                status,
                if b.w < 370 { 12 } else { 13 },
                500,
                t.dim,
            );
            p.link(
                b.end(460, 121),
                Action::Detail(Detail::Sites),
                crate::tr!(music_configure),
                Mark::Right,
            );
        }
    }
    pub(super) fn player_line_choices(&self, p: &mut Paint, r: R) {
        let t = p.t;
        let width = (r.2 - 6) / 2;
        // Keep a consistent treatment across the pair, even in narrow translations.
        let checks = [crate::tr!(panel_artist), crate::tr!(panel_title)]
            .into_iter()
            .all(|s| p.s.text_width(s, 12, 600) + 23 <= width);
        for (i, (a, name, selected)) in [
            (
                Action::PlayerArtist,
                crate::tr!(panel_artist),
                self.cfg.player_artist(),
            ),
            (
                Action::PlayerTitle,
                crate::tr!(panel_title),
                self.cfg.player_title(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let slot = R(
                r.0 + i as i32 * (width + 6),
                r.1 + (r.3 - 32) / 2,
                width,
                32,
            );
            let fill = if selected { t.accent } else { t.surface };
            let text = if selected { t.contrast } else { t.dim };
            let tick = selected && checks;
            let pad = if tick { 15 } else { 0 };
            p.button(slot, a, fill, 16);
            let font =
                indicators::caption_size(p.s, name, slot.2 - if checks { 23 } else { 8 }, 13, 600);
            if tick {
                let x = slot.0 + (slot.2 - p.s.text_width(name, font, 600) - 15) / 2;
                p.s.mark(R(x, slot.1 + 10, 12, 12), Mark::Check, text);
            }
            p.s.center(
                R(slot.0 + pad, slot.1, slot.2 - pad, slot.3),
                name,
                font,
                600,
                text,
            );
        }
    }
    pub(super) fn site_help(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let small = b.w < 380;
        let line = |p: &mut Paint, y, text: &str| {
            p.s.left(
                R(b.x + 1, b.y + y, b.w - 2, 24),
                text,
                if small { 12 } else { 13 },
                510,
                t.muted,
            );
        };
        let title = |p: &mut Paint, y, text: &str| {
            p.s.left(R(b.x, b.y + y, b.w, 30), text, 15, 650, t.ink);
        };
        title(p, 96, crate::tr!(music_get_extension));
        line(p, 127, crate::tr!(music_browsers));
        p.link(
            b.row(158),
            Action::OpenWebExtension,
            crate::tr!(music_open_store),
            Mark::Open,
        );
        title(p, 213, crate::tr!(music_add_adapter));
        line(p, 245, "Adapters → Add custom adapter");
        let port = R(b.x, b.y + 277, b.w, 46);
        p.s.fill(port, 16, t.surface);
        p.s.left(
            R(b.x + 16, port.1, b.w - 153, 46),
            &crate::tr!(music_port, port = PORT),
            14,
            640,
            t.ink,
        );
        p.text_button(
            R(b.x + b.w - 127, port.1 + 7, 118, 32),
            Action::CopyPort,
            crate::tr!(music_copy),
        );
        title(p, 343, crate::tr!(music_play_step));
        line(p, 374, crate::tr!(music_choose_sites));
        line(
            p,
            399,
            if self.cfg.all_sources() {
                crate::tr!(music_automatic_sites)
            } else {
                crate::tr!(music_manual_sites)
            },
        );
        if self.status.is_empty() {
            let caption = match self.web_link {
                Link::Connected => crate::tr!(music_connected),
                Link::Busy => crate::tr!(music_port_unavailable),
                Link::Listening => crate::tr!(music_waiting),
                Link::Off if !self.cfg.media => crate::tr!(music_enable_player),
                Link::Off => crate::tr!(music_connection_off),
            };
            p.small(b, 469, caption);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn browser_sessions_and_named_sites_have_separate_rows_and_playback_state() {
        let mut ui = Ui::demo(0);
        ui.section = Section::Player;
        ui.detail = Detail::Music;
        ui.cfg.multiple_players = true;
        ui.inventory.installed = Sources::default();
        let browser = Source::app(Player::Browser);
        let site = Source::site(Player::Spotify);
        assert!(!ui.music_sources().has(browser));
        ui.sessions.include(browser);
        ui.sessions.include(site);
        assert!(ui.music_sources().has(browser));
        assert!(!ui.music_sources().has(site));
        ui.cfg.web_music = true;
        let hits = crate::view::tests::disjoint_controls(&ui, 96);
        assert!(hits.contains(Action::Source(browser)));
        assert!(hits.contains(Action::Source(site)));
        assert!(hits.contains(Action::WebMusic));
        ui.track.source = Some(Kind::Browser);
        ui.track.name = "Brave";
        assert_eq!(ui.source_playing(browser), Some(true));
        assert_eq!(ui.source_playing(site), None);
        let native = ui.track.clone();
        ui.track.name = Player::Spotify.name();
        ui.track.revision = 1 << 63;
        ui.track.session_id = ui.track.revision + 1;
        ui.track.playing = false;
        assert_eq!(ui.source_playing(browser), None);
        assert_eq!(ui.source_playing(site), Some(false));
        ui.players = vec![(native, None), (ui.track.clone(), None)];
        assert_eq!(ui.source_playing(browser), Some(true));
        assert_eq!(ui.source_playing(site), Some(false));
        ui.cfg.toggle_available_source(browser, ui.music_sources());
        assert!(!ui.cfg.music().allows(browser));
        assert!(ui.cfg.music().allows(site));
        ui.cfg.multiple_players = false;
        assert!(!ui.music_sources().has(browser));
        assert!(ui.music_sources().has(site));
    }

    #[test]
    fn picker_summary_names_lone_apps_and_sites_and_counts_multiple_selections() {
        let mut ui = Ui::demo(0);
        ui.cfg.web_music = true;
        let app = Source::app(Player::Spotify);
        let site = Source::site(Player::Spotify);
        ui.inventory.installed = Sources::default();
        ui.inventory.installed.include(app);
        ui.sessions = Sources::default();
        ui.sessions.include(site);
        assert_eq!(ui.music_summary(), "Все плееры");
        ui.cfg.toggle_all_sources();
        assert_eq!(ui.music_summary(), "Не выбраны");
        let available = ui.music_sources();
        ui.cfg.toggle_available_source(app, available);
        assert_eq!(ui.music_summary(), "Spotify");
        ui.cfg.toggle_available_source(site, available);
        assert_eq!(ui.music_summary(), "Выбрано 2 из 2");
        ui.cfg.toggle_available_source(app, available);
        assert_eq!(ui.music_summary(), "Spotify (сайт)");
        ui.cfg.web_music = false;
        assert_eq!(ui.music_summary(), "Нет доступных");
        assert!(!ui.cfg.music().allows(app));
        ui.cfg.web_music = true;
        assert_eq!(ui.music_summary(), "Spotify (сайт)");
    }

    #[test]
    fn both_entry_points_and_every_player_use_one_full_row_per_action() {
        let mut ui = Ui::demo(0);
        ui.section = Section::Player;
        ui.inventory.installed = Sources::example().apps();
        ui.sessions = Sources::example().sites();
        ui.cfg.web_music = true;
        for (width, dpi, light) in [(404, 96, false), (624, 144, true), (706, 192, false)] {
            ui.max_width = width;
            ui.cfg.light = light;
            for (page, detail) in [
                (Page::Media, Detail::Main),
                (Page::Settings, Detail::Main),
                (Page::Settings, Detail::Music),
            ] {
                ui.detail = detail;
                let (w, h) = ui.size(Some(page));
                let mut s = Surface::new(w, h, dpi).unwrap();
                let hits = ui.draw(&mut s, Some(page), 0, None);
                let actions = if detail == Detail::Main {
                    vec![Action::Detail(Detail::Music)]
                } else {
                    ui.music_sources().iter().map(Action::Source).collect()
                };
                for action in actions {
                    let mut matches = hits.0.iter().filter(|(_, a)| *a == action);
                    let &(r, _) = matches.next().unwrap();
                    assert!(matches.next().is_none());
                    assert!(r.2 >= 300 && r.3 >= 36, "{action:?} {r:?}");
                    for x in [r.0 + 10, r.0 + 90, r.0 + r.2 - 10] {
                        assert_eq!(hits.hit(x, r.1 + r.3 / 2), Some(action));
                    }
                }
            }
        }
    }

    #[test]
    fn paging_keeps_the_other_pages_checkboxes_and_all_can_clear_every_page() {
        let mut ui = Ui::demo(0);
        ui.section = Section::Player;
        ui.detail = Detail::Music;
        ui.max_width = 404;
        ui.cfg.web_music = true;
        ui.sessions = Sources::example().sites();
        ui.inventory.installed = Sources::example().apps();
        ui.inventory.installed.include(Source::app(Player::Vlc));
        let available = ui.music_sources();
        assert_eq!(ui.music_pages(), 2);
        let (w, h) = ui.size(Some(Page::Settings));
        let mut s = Surface::new(w, h, 120).unwrap();
        let selected = Source::app(Player::Spotify);
        ui.cfg.toggle_all_sources();
        ui.cfg.toggle_available_source(selected, available);
        for n in 0..2 {
            ui.music_page = n;
            let hits = ui.draw(&mut s, Some(Page::Settings), 0, None);
            assert!(hits.0.iter().any(|e| e.1 == Action::AllSources));
            assert!(hits.0.iter().any(|e| e.1 == Action::MusicPage(1 - n)));
        }
        let last = available.iter().last().unwrap();
        ui.cfg.toggle_available_source(last, available);
        assert!(ui.cfg.music().allows(selected));
        assert!(ui.cfg.music().allows(last));
        ui.cfg.toggle_all_sources();
        assert!(available.iter().all(|s| ui.cfg.music().allows(s)));
        ui.cfg.toggle_all_sources();
        assert!(available.iter().all(|s| !ui.cfg.music().allows(s)));
    }

    // Sample several opaque pixels. A gradient only approaches the reference
    // color on a few scanlines, particularly on a 16-pixel tile.
    fn has_color(pixels: &[u32], rgb: u32) -> bool {
        pixels
            .iter()
            .filter(|&&p| {
                p >> 24 == 255
                    && [0, 8, 16]
                        .iter()
                        .all(|shift| ((p >> shift) & 255).abs_diff((rgb >> shift) & 255) <= 15)
            })
            .count()
            >= 4
    }

    #[test]
    fn music_sources_keep_distinct_readable_marks_at_taskbar_scale() {
        for dpi in [96, 120, 144, 192] {
            for light in [false, true] {
                for size in [16, 23] {
                    check_tiles(dpi, light, size);
                }
            }
        }
    }

    fn check_tiles(dpi: u32, light: bool, size: i32) {
        use Player::*;
        let mut distinct = HashSet::new();
        let mut tile = Surface::new(size + 6, size + 6, dpi).unwrap();
        let rect = R(3, 3, size, size);
        let bounds = rect.scaled(dpi);
        let width = tile.size().0;
        let ink = if light { 0x1b1b1b } else { 0xf5f5f5 };
        for (player, rgb, detail) in [
            (Spotify, 0x1ed760, Some(0x000000)),
            (Yandex, 0xffcc00, Some(0x111111)),
            (Apple, 0xfa2d48, Some(0xffffff)),
            (Youtube, 0xff0033, Some(0xffffff)),
            (Soundcloud, 0xff5500, None),
            (Vk, 0x0077ff, Some(0xffffff)),
            (Deezer, 0xa238ff, None),
            (Tidal, ink, None),
            (Aimp, 0xff9500, Some(0x29252b)),
            (Vlc, 0xff8000, Some(0xffffff)),
            (Foobar, ink, None),
            (MediaPlayer, 0xff603a, Some(0xffffff)),
            (Screenbox, 0x407cff, Some(0xffffff)),
            (Amazon, 0x25d1f6, None),
            (MusicBee, 0xffc539, Some(0xffffff)),
            (Winamp, 0xffab1a, Some(0x262428)),
            (Bandcamp, 0x1da0c3, None),
            (Browser, 0x218ae8, Some(0xffffff)),
        ] {
            tile.clear(0);
            tile.player_brand(rect, player, light);
            let pixels = tile.pixels();
            let mut edges = 0;
            for (i, &pixel) in pixels.iter().enumerate() {
                let a = pixel >> 24;
                assert!([0, 8, 16].iter().all(|shift| (pixel >> shift) & 255 <= a));
                if a == 0 {
                    continue;
                }
                assert!((bounds.left..bounds.right).contains(&((i % width) as i32)));
                assert!((bounds.top..bounds.bottom).contains(&((i / width) as i32)));
                if a < 255 {
                    edges += 1;
                }
            }
            assert!(edges >= 12, "aliased {player:?} {dpi} {size}");
            for color in [Some(rgb), detail].into_iter().flatten() {
                assert!(
                    has_color(pixels, color),
                    "missing #{color:06x} in {player:?} {dpi} {size}"
                );
            }
            assert!(distinct.insert(pixels.to_vec()), "{player:?}");
        }
    }
}
