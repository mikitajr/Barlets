//! Source picker shares the same settings pane as the charge editor.
use super::*;
use crate::music::{
    Player, Source, Sources,
    web::{Link, PORT},
};
const ROWS: usize = 6;
fn player_mark(player: Player) -> Mark {
    match player {
        Player::Spotify => Mark::PlayerSpotify,
        Player::Yandex => Mark::PlayerYandex,
        Player::Apple => Mark::PlayerApple,
        Player::Youtube => Mark::PlayerYoutube,
        Player::Soundcloud => Mark::PlayerSoundcloud,
        Player::Aimp => Mark::PlayerAimp,
        Player::Vk => Mark::PlayerVk,
        Player::Deezer => Mark::PlayerDeezer,
        Player::Tidal => Mark::PlayerTidal,
        Player::Vlc => Mark::PlayerVlc,
        Player::Foobar => Mark::PlayerFoobar,
        Player::MediaPlayer => Mark::PlayerMediaPlayer,
        Player::Screenbox => Mark::PlayerScreenbox,
        Player::Amazon => Mark::PlayerAmazon,
        Player::MusicBee => Mark::PlayerMusicBee,
        Player::Winamp => Mark::PlayerWinamp,
        Player::Bandcamp => Mark::PlayerBandcamp,
    }
}
impl Ui {
    pub fn music_sources(&self) -> Sources {
        let seen = self.inventory.installed.merge(self.sessions);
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
            || self.track.source == Some(Kind::Spotify)
    }
    pub(in crate::view) fn music_picker(&self, p: &mut Paint, r: R) {
        let enabled = self.music_sources();
        let music = self.cfg.music();
        let selected = enabled.iter().filter(|s| music.allows(*s)).count();
        let solo = music.only(Source::app(Player::Spotify));
        let show_spotify = self.spotify_installed();
        let quick = if show_spotify {
            (r.2 - 149).clamp(150, 205)
        } else {
            0
        };
        if show_spotify {
            p.choices(
                R(r.0, r.1, quick, r.3),
                &[
                    ("Все", Action::SetFilter(Filter::All)),
                    ("Spotify", Action::SetFilter(Filter::Spotify)),
                ],
                if solo {
                    Some(Action::SetFilter(Filter::Spotify))
                } else if self.cfg.filter == Filter::All && self.cfg.music_selection.is_none() {
                    Some(Action::SetFilter(Filter::All))
                } else {
                    None
                },
            );
        }
        let gap = if show_spotify { quick + 8 } else { 0 };
        let caption = if enabled.is_empty() || r.2 - gap < 181 {
            "Источники".to_owned()
        } else {
            format!("Источники   {selected} из {}", enabled.count())
        };
        p.link(
            R(r.0 + gap, r.1, r.2 - gap, r.3),
            Action::Detail(Detail::Music),
            &caption,
            Mark::Right,
        );
    }
    pub(super) fn music_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let sources = self.music_sources();
        let settings = self.cfg.music();
        let count = sources.count();
        let active = sources.iter().filter(|s| settings.allows(*s)).count();
        let pages = self.music_pages();
        let page = self.music_page.min(pages - 1);
        p.s.left(
            R(b.x, b.y + 80, b.w - 132, 30),
            &format!("Включено  {active} из {count}"),
            13,
            600,
            t.muted,
        );
        if pages > 1 {
            let turn = R(b.x + b.w - 125, b.y + 80, 83, 30);
            p.text_button(
                turn,
                Action::MusicPage((page + 1) % pages),
                &format!("{} / {}  ›", page + 1, pages),
            );
        }
        p.head_icon(
            R(b.x + b.w - 33, b.y + 78, 33, 33),
            Action::RefreshMusic,
            Mark::Refresh,
            17,
        );
        if count == 0 {
            p.s.center(
                R(b.x, b.y + 176, b.w, 36),
                "Нет музыкальных источников",
                16,
                650,
                t.ink,
            );
            p.s.center(
                R(b.x, b.y + 216, b.w, 27),
                "Откройте плеер и обновите список",
                13,
                500,
                t.muted,
            );
        }
        for (i, s) in sources.iter().skip(ROWS * page).take(ROWS).enumerate() {
            let y = b.y + 118 + i as i32 * 47;
            let on = settings.allows(s);
            let ink = if on { t.ink } else { t.dim };
            let current = self.track.name == s.player.name()
                && self.track.source.is_some()
                && s.web == (self.track.source == Some(Kind::Browser));
            let x = b.x;
            let end = x + b.w;
            p.s.mark(R(x + 1, y + 11, 23, 23), player_mark(s.player), ink);
            let area = b.w - 169;
            p.s.left(
                R(x + 36, y + 2, area, 23),
                s.player.name(),
                if b.w < 360 { 13 } else { 14 },
                640,
                ink,
            );
            let tag = match (current && self.track.playing, s.web) {
                (true, true) => "Играет в браузере",
                (true, false) => "Сейчас играет",
                (false, true) => "Браузер",
                _ => "Приложение",
            };
            p.s.left(
                R(x + 36, y + 23, area, 19),
                tag,
                11,
                500,
                if current { ink } else { t.dim },
            );
            let button = R(end - 127, y + 7, 77, 30);
            if settings.only(s) {
                p.s.center(button, "Выбран", 12, 620, t.dim);
            } else {
                p.text_button(button, Action::Solo(s), "Только");
            }
            p.switch(R(end - 43, y + 4, 43, 36), Action::Source(s), on);
            if page * ROWS + i + 1 < count && i + 1 < ROWS {
                p.rule(x + 35, y + 46, b.w - 35);
            }
        }
        if self.inventory.browser || self.cfg.web_music {
            p.rule(b.x, b.y + 407, b.w);
            p.check(
                b,
                417,
                "Музыка из браузера",
                Action::WebMusic,
                self.cfg.web_music,
            );
            let status = match self.web_link {
                Link::Off if self.cfg.web_music && !self.cfg.media => "Плеер выключен",
                Link::Off if self.cfg.web_music => "Подключение…",
                Link::Off => "WebNowPlaying",
                Link::Connected => "Расширение подключено",
                Link::Listening => "Ожидание расширения",
                Link::Busy => "Порт занят",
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
                "Настроить",
                Mark::Right,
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
        p.check(
            b,
            80,
            "Музыка из браузера",
            Action::WebMusic,
            self.cfg.web_music,
        );
        let title = |p: &mut Paint, y, text: &str| {
            p.s.left(R(b.x, b.y + y, b.w, 30), text, 15, 650, t.ink);
        };
        title(p, 135, "1   Установите WebNowPlaying");
        line(p, 166, "Подходит для Brave, Chrome и Edge.");
        p.link(
            b.row(197),
            Action::OpenWebExtension,
            "Открыть в Chrome Web Store",
            Mark::Open,
        );
        title(p, 252, "2   Добавьте Barlets в расширение");
        line(p, 284, "Adapters → Add custom adapter");
        let port = R(b.x, b.y + 316, b.w, 46);
        p.s.fill(port, 16, t.surface);
        p.s.left(
            R(b.x + 16, port.1, b.w - 153, 46),
            &format!("Порт   {PORT}"),
            14,
            640,
            t.ink,
        );
        p.text_button(
            R(b.x + b.w - 127, port.1 + 7, 118, 32),
            Action::CopyPort,
            "Копировать",
        );
        title(p, 382, "3   Включите музыку");
        line(p, 413, "Выберите в расширении музыкальные сайты.");
        line(p, 438, "Они появятся в списке при воспроизведении.");
        if self.status.is_empty() {
            let caption = match self.web_link {
                Link::Connected => "Расширение подключено",
                Link::Busy => "Локальный порт недоступен",
                Link::Listening => "Ожидание расширения",
                Link::Off if !self.cfg.media => "Сначала включите плеер",
                Link::Off => "Подключение выключено",
            };
            p.small(b, 485, caption);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn music_sources_keep_distinct_readable_marks_at_taskbar_scale() {
        let mut distinct = HashSet::new();
        for player in [
            Player::Spotify,
            Player::Yandex,
            Player::Apple,
            Player::Youtube,
            Player::Soundcloud,
            Player::Vk,
            Player::Deezer,
            Player::Tidal,
            Player::Aimp,
            Player::Vlc,
            Player::Foobar,
            Player::MediaPlayer,
            Player::Screenbox,
            Player::Amazon,
            Player::MusicBee,
            Player::Winamp,
            Player::Bandcamp,
        ] {
            let mut tile = Surface::new(25, 25, 96).unwrap();
            tile.clear(0);
            tile.mark(R(2, 2, 21, 21), player_mark(player), 0xffffffff);
            tile.finish();
            let ink = tile.pixels().iter().filter(|px| **px >> 24 > 96).count();
            assert!((42..=250).contains(&ink), "{player:?} {ink}");
            assert!(distinct.insert(tile.pixels().to_vec()), "{player:?}");
        }
    }
}
