//! Synthetic data used only by the explicit preview modes and renderer tests.
use super::blend;
use std::sync::{Arc, OnceLock};
pub fn cover(index: usize) -> Arc<Vec<u8>> {
    static COVERS: [OnceLock<Arc<Vec<u8>>>; 3] = [const { OnceLock::new() }; 3];
    let i = index % 3;
    COVERS[i].get_or_init(|| draw(i)).clone()
}
fn draw(index: usize) -> Arc<Vec<u8>> {
    let (a, b, c, sky) = match index {
        0 => (0x432358, 0xf15f73, 0xffd490, 0x211c36),
        1 => (0x273b71, 0x4feac6, 0xc0feea, 0x0c2249),
        _ => (0x391767, 0xc984f8, 0xeee7ff, 0x311e59),
    };
    let mut tile = Vec::with_capacity(80 * 80 * 4);
    let cx = [48., 22., 44.][index];
    // Integrate the edges instead of rounding ridge heights to whole pixels.
    // These samples are immutable, shared by every synthetic preview frame.
    for y in 0..80 {
        let v = y as f32 + 0.5;
        let base = blend(a, b, y as f32 / 79.);
        for x in 0..80 {
            let u = x as f32 + 0.5;
            let sun = ((u - cx).powi(2) + (v - 29.).powi(2)).sqrt();
            let mut ink = blend(base, c, 14.55 - sun);
            let wet = 36. + 8. * (u * 0.07 + index as f32 * 1.6).sin();
            for j in 0..4 {
                let h = wet + j as f32 * 10. + (u * 0.1 + j as f32 * 1.5).sin() * 6.;
                ink = blend(
                    ink,
                    blend(b, sky, 0.3 + j as f32 * 0.23),
                    0.5 + (v - h) * 0.82,
                );
            }
            tile.extend_from_slice(&(ink | 0xff000000).to_le_bytes());
        }
    }
    Arc::new(tile)
}

pub fn download_history(now: i64) -> crate::download::history::Listing {
    let mut list = crate::download::history::Listing::sample(now);
    list.records[0].preview = Some(cover(1).as_ref().clone());
    list
}

/// Two locally simulated version updates, never passed to an installer.
pub fn download_offers(ui: &mut super::Ui) {
    use crate::download::install::{ReleaseSpec, ToolOffer};
    if !ui.demo {
        return;
    }
    ui.download_panel.tools = Some([true; 2]);
    ui.download_panel.offers =
        [("2026.10.26", "2026.12.12"), ("1.32.14", "1.32.23")].map(|(from, to)| {
            Some(ToolOffer {
                current: Some(from.into()),
                latest: ReleaseSpec {
                    version: to.into(),
                    download_url: String::new(),
                    sha256: String::new(),
                },
            })
        });
}

/// Exercise the same grouped renderer without requiring real players on a QA desktop.
pub fn players(ui: &mut super::Ui, count: usize) {
    use crate::{model::Kind, music::Player};
    if !ui.demo {
        return;
    }
    let count = count.clamp(1, 3);
    if let Some((track, timeline)) = ui.players.first() {
        ui.track = track.clone();
        ui.timeline = *timeline;
    }
    ui.cfg.multiple_players = count > 1;
    ui.players.clear();
    if count == 1 {
        return;
    }
    ui.players.push((ui.track.clone(), ui.timeline));
    for (i, (brand, kind, title, artist, at)) in [
        (Player::Apple, Kind::App, "Aurora", "Nova Bay", 49_000),
        (Player::Browser, Kind::Browser, "Lumen", "Halcyon", 151_000),
    ]
    .into_iter()
    .enumerate()
    .take(count - 1)
    {
        let mut track = ui.track.clone();
        track.name = brand.name();
        track.title = title.into();
        track.artist = artist.into();
        track.cover = Some(cover(i + 1));
        track.session_id = (i + 2) as u64;
        track.revision = (i + 2) as u64;
        track.source = Some(kind);
        track.audio_app = Some(match brand {
            Player::Browser => crate::mixer::App::Browser("Brave"),
            player => crate::mixer::App::Native(player),
        });
        let mut time = ui.timeline;
        if let Some(t) = &mut time {
            t.at_ms = at;
        }
        ui.players.push((track, time));
    }
}
