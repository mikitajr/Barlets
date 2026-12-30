//! Same embedded Onest, antialiased curves and monochrome controls as Barlets.
use crate::{
    files::{Error, Slot},
    form::{Control, Form, Phase, WizardMode},
};
use Control::*;
use WizardMode::*;
use barlets::{
    canvas::{Color, EffectSpec, Mark, R, Surface},
    model::Effect,
    updates::Version,
    view::sample,
};
pub const W: i32 = 504;
pub const H: i32 = 458;
const BG: Color = 0x101013;
const INK: Color = 0xf8f8f7;
const DIM: Color = 0xb3b4be;
const PANEL: Color = 0x1b1b20;
const HAIR: Color = 0x2d2d34;
const ALERT: Color = 0xff9481;
#[derive(Clone, Copy)]
pub struct Screen {
    pub form: Form,
    pub hover: Option<Control>,
    pub error: Option<Error>,
    pub current: Option<Slot>,
    pub portable_pid: Option<u32>,
    pub frame: u32,
}
impl Screen {
    pub fn new(form: Form, current: Option<Slot>) -> Self {
        Self {
            form,
            hover: None,
            error: None,
            current,
            portable_pid: None,
            frame: 0,
        }
    }
    pub fn height(&self) -> i32 {
        // Keep the frame still across install, failure, retry and completion.
        H + if self.form.reports.is_some() { 84 } else { 0 }
    }
    fn upgrading(&self) -> bool {
        self.current
            .is_some_and(|slot| slot.version < Version::current())
    }
    fn label(&self) -> (&'static str, &'static str, &'static str) {
        match (self.form.phase, self.form.mode) {
            (Phase::Working, Remove) => (
                barlets::tr!(setup_removing),
                barlets::tr!(setup_removing_detail),
                "",
            ),
            (Phase::Working, _) => (
                barlets::tr!(setup_installing),
                barlets::tr!(setup_installing_detail),
                "",
            ),
            (Phase::Done, Remove) => (
                barlets::tr!(setup_removed),
                barlets::tr!(setup_removed_detail),
                barlets::tr!(setup_done),
            ),
            (Phase::Done, _) => (
                barlets::tr!(setup_ready),
                barlets::tr!(setup_ready_detail),
                barlets::tr!(setup_customize),
            ),
            (_, Remove) => (
                barlets::tr!(setup_remove_title),
                barlets::tr!(setup_remove_detail),
                barlets::tr!(setup_remove),
            ),
            (_, Repair) if self.upgrading() => (
                barlets::tr!(setup_update_title),
                barlets::tr!(setup_update_detail),
                barlets::tr!(setup_update),
            ),
            (_, Repair) => (
                barlets::tr!(setup_repair_title),
                barlets::tr!(setup_repair_detail),
                barlets::tr!(setup_repair),
            ),
            (_, Install) if self.portable_pid.is_some() => (
                barlets::tr!(setup_install_title),
                barlets::tr!(setup_restart_detail),
                barlets::tr!(setup_install),
            ),
            (_, Install) => (
                barlets::tr!(setup_install_title),
                barlets::tr!(setup_install_detail),
                barlets::tr!(setup_install),
            ),
        }
    }
    fn rect(&self, c: Control) -> R {
        match c {
            Close => R(W - 54, 13, 36, 36),
            Startup => R(22, 239, W - 44, 42),
            Desktop => R(22, 284, W - 44, 42),
            Reports => R(22, 402, W - 44, 42),
            Cancel => R(22, self.height() - 65, 108, 42),
            Primary => R(W - 220, self.height() - 65, 190, 42),
        }
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<Control> {
        [Close, Startup, Desktop, Reports, Primary, Cancel]
            .into_iter()
            .find(|&c| self.form.available(c) && self.rect(c).hit(x, y))
    }
    fn brand(&self, s: &mut Surface) {
        s.fill(R(30, 23, 24, 7), 4, INK);
        s.fill(R(30, 34, 16, 7), 4, DIM);
        s.left(R(64, 10, 89, 44), "Barlets", 21, 780, INK);
        s.left(
            R(153, 12, 134, 42),
            &format!("v{}", Version::current()),
            13,
            560,
            DIM,
        );
        if self.form.available(Close) {
            let r = self.rect(Close);
            if self.hover == Some(Close) {
                s.fill(r, 18, 0x2b2b32);
            }
            s.mark(r.inset(9), Mark::Close, INK);
        }
    }
    fn preview(&self, s: &mut Surface) {
        s.fill(R(30, 68, W - 60, 78), 17, PANEL);
        let art = R(48, 89, 36, 36);
        let image = sample::cover(0);
        s.glow(art, &image, 0xfdb78a, false);
        s.art(art, &image);
        s.left(R(95, 87, 99, 21), "Peach Skies", 14, 690, INK);
        s.left(R(95, 106, 99, 20), "Luna Arcade", 12, 540, DIM);
        for x in [201, 208] {
            s.fill(R(x, 99, 4, 16), 2, INK);
        }
        s.prepare_effect(
            EffectSpec {
                art,
                style: Effect::Light,
                accent: 0xff9a81,
                light: false,
            },
            Some(&image),
        );
        s.play_effect(11);
        for x in [232, 373] {
            s.fill(R(x, 92, 1, 30), 0, 0x39393f);
        }
        for (x, id, label) in [(247, "codex", "72%"), (310, "antigravity", "64%")] {
            s.brand(R(x - 1, 97, 20, 20), id, false);
            s.left(R(x + 23, 89, 38, 36), label, 13, 640, INK);
        }
        for (x, glyph, width) in [(393, Mark::Mouse, 20), (431, Mark::Headphones, 14)] {
            s.mark(R(x, 91, 23, 23), glyph, INK);
            s.fill(R(x, 119, 23, 3), 2, 0x48484e);
            s.fill(R(x, 119, width, 3), 2, INK);
        }
    }
    fn choice(&self, s: &mut Surface, c: Control, label: &str, on: bool) {
        let R(x, y, w, h) = self.rect(c);
        if self.hover == Some(c) {
            s.fill(R(x, y, w, h), 12, PANEL);
        }
        s.left(R(x + 8, y, w - 75, h), label, 15, 575, INK);
        let x = x + w - 46;
        s.fill(R(x, y + 10, 38, 22), 11, if on { INK } else { 0x3e3e45 });
        s.fill(
            R(x + if on { 19 } else { 3 }, y + 13, 16, 16),
            8,
            if on { BG } else { INK },
        );
    }
    fn privacy(&self, s: &mut Surface, checked: bool) {
        s.fill(R(30, 371, W - 60, 1), 0, HAIR);
        s.mark(R(30, 382, 18, 18), Mark::Shield, DIM);
        s.left(
            R(55, 377, W - 90, 27),
            barlets::tr!(setup_privacy),
            13,
            610,
            DIM,
        );
        let R(x, y, w, h) = self.rect(Reports);
        if self.hover == Some(Reports) {
            s.fill(self.rect(Reports), 12, PANEL);
        }
        s.left(
            R(x + 8, y, w - 61, h),
            barlets::tr!(setup_usage),
            15,
            575,
            INK,
        );
        let box_rect = R(x + w - 37, y + 10, 22, 22);
        if checked {
            s.fill(box_rect, 7, INK);
            s.mark(box_rect.inset(3), Mark::Check, BG);
        } else {
            s.fill(box_rect, 7, DIM);
            s.fill(
                box_rect.inset(2),
                5,
                if self.hover == Some(Reports) {
                    PANEL
                } else {
                    BG
                },
            );
        }
    }

    fn info(&self, s: &mut Surface) {
        let working = self.form.phase == Phase::Working;
        let done = self.form.phase == Phase::Done;
        if working || done || self.form.mode == Remove {
            let offset = (self.height() - H) / 2;
            s.fill(R(30, 246 + offset, W - 60, 94), 16, PANEL);
            let (icon, text, sub) = match (self.form.mode, working, done) {
                (Remove, true, _) => (
                    Mark::Trash,
                    barlets::tr!(setup_finishing_removal),
                    barlets::tr!(setup_stay_open),
                ),
                (_, true, _) => (
                    Mark::Package,
                    barlets::tr!(setup_checking),
                    barlets::tr!(setup_first_launch),
                ),
                (Remove, _, true) => (
                    Mark::Done,
                    barlets::tr!(setup_settings_kept),
                    barlets::tr!(setup_appearance_kept),
                ),
                (_, _, true) => (
                    Mark::Done,
                    barlets::tr!(setup_tip),
                    barlets::tr!(setup_open_settings),
                ),
                _ => (
                    Mark::Folder,
                    barlets::tr!(setup_keep_settings),
                    barlets::tr!(setup_keep_styles),
                ),
            };
            s.mark(R(50, 278 + offset, 30, 30), icon, INK);
            s.left(R(99, 262 + offset, 362, 28), text, 15, 660, INK);
            s.left(R(99, 290 + offset, 362, 28), sub, 13, 510, DIM);
            if working {
                let x = (self.frame % 100) as i32;
                s.fill(R(30, 364 + offset, W - 60, 3), 2, HAIR);
                s.fill(R(30 + 7 * x.min(100 - x), 364 + offset, 94, 3), 2, INK);
            }
        } else {
            if let Some(checked) = self.form.reports {
                self.privacy(s, checked);
            }
            self.choice(s, Startup, barlets::tr!(setup_startup), self.form.startup);
            self.choice(s, Desktop, barlets::tr!(setup_desktop), self.form.desktop);
            s.mark(R(30, 341, 18, 18), Mark::Folder, DIM);
            s.left(
                R(58, 333, W - 95, 34),
                r"%LOCALAPPDATA%\Programs\Barlets",
                13,
                520,
                DIM,
            );
        }
    }
    fn actions(&self, s: &mut Surface, primary: &str) {
        s.fill(R(30, self.height() - 86, W - 60, 1), 0, HAIR);
        if self.form.available(Cancel) {
            let r = self.rect(Cancel);
            let destructive = self.form.mode == Remove;
            if destructive || self.hover == Some(Cancel) {
                s.fill(r, 21, if destructive { INK } else { PANEL });
            }
            s.center(
                r,
                barlets::tr!(setup_cancel),
                15,
                620,
                if destructive { BG } else { DIM },
            );
        }
        if self.form.available(Primary) {
            let R(x, y, w, h) = self.rect(Primary);
            let danger = self.form.mode == Remove && self.form.phase != Phase::Done;
            let over = self.hover == Some(Primary);
            let col = match (danger, over) {
                (true, true) => 0x402827,
                (true, false) => PANEL,
                (false, true) => 0xdddee2,
                (false, false) => INK,
            };
            let text = if danger { ALERT } else { BG };
            s.fill(self.rect(Primary), 21, col);
            let label = if self.form.phase == Phase::Failed {
                barlets::tr!(setup_retry)
            } else {
                primary
            };
            if self.form.mode == Remove && self.form.phase == Phase::Done {
                s.center(self.rect(Primary), label, 15, 670, text);
            } else {
                let left = x + (w - s.text_width(label, 15, 660) - 27) / 2;
                s.left(R(left, y, w - 35, h), label, 15, 660, text);
                s.mark(
                    R(x + w - (left - x) - 18, y + 12, 18, 18),
                    if danger { Mark::Trash } else { Mark::Forward },
                    text,
                );
            }
        }
    }
    pub fn draw(&self, dpi: u32) -> Option<Surface> {
        let height = self.height();
        let mut s = Surface::new(W, height, dpi)?;
        s.clear(0);
        s.fill(R(0, 0, W, height), 20, 0x3c3c44);
        s.fill(R(1, 1, W - 2, height - 2), 19, BG);
        if let Some(selected) = self.form.focus.filter(|c| self.form.available(*c)) {
            let rect = self.rect(selected);
            let rad = if matches!(selected, Startup | Desktop | Reports) {
                12
            } else {
                21
            };
            s.fill(rect.inset(-3), rad + 3, 0xb6b8bf);
            s.fill(rect.inset(-1), rad + 1, BG);
        }
        self.brand(&mut s);
        self.preview(&mut s);
        let (title, details, primary) = self.label();
        s.left(R(30, 162, W - 60, 39), title, 25, 740, INK);
        if self.form.phase == Phase::Failed {
            let error = self.error.unwrap_or(Error::Io);
            s.left(R(30, 201, W - 60, 29), failure(error), 13, 575, ALERT);
        } else {
            s.left(R(30, 201, W - 60, 29), details, 14, 500, DIM);
        }
        self.info(&mut s);
        if self.form.phase != Phase::Working {
            self.actions(&mut s, primary);
        }
        s.finish();
        Some(s)
    }
}
pub fn failure(error: Error) -> &'static str {
    match error {
        Error::Busy => barlets::tr!(setup_busy),
        Error::Foreign => barlets::tr!(setup_foreign),
        Error::Conflict => barlets::tr!(setup_conflict),
        Error::Launch => barlets::tr!(setup_launch_failed),
        Error::Invalid => barlets::tr!(setup_invalid),
        Error::Shell => barlets::tr!(setup_shell_failed),
        Error::Cancelled => barlets::tr!(setup_paused),
        Error::RolledBack | Error::Blocked => barlets::tr!(setup_rolled_back),
        Error::Recovery => barlets::tr!(setup_recovery_failed),
        Error::Older => barlets::tr!(setup_older),
        Error::Io => barlets::tr!(setup_write_failed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(mode: WizardMode, phase: Phase) -> Screen {
        let mut f = Form::new(mode, mode == Repair, false).with_reports(true, false);
        f.phase = phase;
        let mut page = Screen::new(f, None);
        if phase == Phase::Failed {
            page.error = Some(Error::Conflict);
        }
        page
    }
    #[test]
    fn wizard_discloses_the_restart_before_the_user_installs() {
        let mut s = sample(Install, Phase::Ready);
        assert!(s.portable_pid.is_none());
        let normal = s.label();
        s.portable_pid = Some(42);
        let installing = s.label();
        assert_ne!(normal.1, installing.1);
        assert!(installing.1.contains("перезапуст"));
        assert_eq!(normal.2, installing.2);
    }

    #[test]
    fn layout_is_keyboard_equivalent_and_has_no_clipped_errors() {
        use barlets::i18n::{Language, language, set_language};
        let previous = language();
        for dpi in [96, 120, 144, 192] {
            let surface = Surface::new(W, H, dpi).unwrap();
            for &lang in &Language::ALL[1..] {
                set_language(lang);
                check_layout(&surface, dpi);
            }
        }
        set_language(previous);
    }
    fn check_layout(s: &Surface, dpi: u32) {
        let fits = |label: &str, size, weight, available| {
            let width = s.text_width(label, size, weight);
            assert!(
                width <= available,
                "{:?} at {dpi} DPI, {label:?} needs {width} DIP, available {available}",
                barlets::i18n::language()
            );
        };
        let old = Version::parse("0.0.1").unwrap();
        for (m, current, portable_pid) in [
            (Install, None, None),
            (Install, None, Some(42)),
            (Repair, None, None),
            (Repair, Some(old), None),
            (Remove, None, None),
        ] {
            for p in [Phase::Ready, Phase::Working, Phase::Failed, Phase::Done] {
                let mut page = sample(m, p);
                page.current = current.map(|version| Slot { version, id: 0 });
                page.portable_pid = portable_pid;
                for c in [Startup, Desktop, Reports, Close, Primary, Cancel] {
                    let R(x, y, w, h) = page.rect(c);
                    assert_eq!(
                        page.hit(x + w / 2, y + h / 2),
                        page.form.available(c).then_some(c)
                    );
                }
                let (title, details, primary) = page.label();
                fits(title, 25, 740, W - 60);
                if p != Phase::Failed {
                    fits(details, 14, 500, W - 60);
                }
                if page.form.available(Primary) {
                    let width = page.rect(Primary).2;
                    if p == Phase::Failed {
                        fits(barlets::tr!(setup_retry), 15, 660, width - 35);
                    } else if m == Remove && p == Phase::Done {
                        fits(primary, 15, 670, width);
                    } else {
                        fits(primary, 15, 660, width - 35);
                    }
                }
            }
        }
        let page = sample(Install, Phase::Ready);
        fits(barlets::tr!(setup_cancel), 15, 620, page.rect(Cancel).2);
        fits(barlets::tr!(setup_privacy), 13, 610, W - 90);
        fits(
            barlets::tr!(setup_usage),
            15,
            575,
            page.rect(Reports).2 - 61,
        );
        fits(
            barlets::tr!(setup_startup),
            15,
            575,
            page.rect(Startup).2 - 75,
        );
        fits(
            barlets::tr!(setup_desktop),
            15,
            575,
            page.rect(Desktop).2 - 75,
        );
        for (text, sub) in [
            (
                barlets::tr!(setup_finishing_removal),
                barlets::tr!(setup_stay_open),
            ),
            (
                barlets::tr!(setup_checking),
                barlets::tr!(setup_first_launch),
            ),
            (
                barlets::tr!(setup_settings_kept),
                barlets::tr!(setup_appearance_kept),
            ),
            (barlets::tr!(setup_tip), barlets::tr!(setup_open_settings)),
            (
                barlets::tr!(setup_keep_settings),
                barlets::tr!(setup_keep_styles),
            ),
        ] {
            fits(text, 15, 660, 362);
            fits(sub, 13, 510, 362);
        }
        use Error::*;
        for e in [
            Busy, Conflict, Foreign, Invalid, Io, Cancelled, Recovery, Older, RolledBack, Launch,
            Blocked, Shell,
        ] {
            fits(failure(e), 13, 575, W - 60);
        }
    }
    #[test]
    #[ignore = "Writes the synthetic setup UI to target/previews"]
    fn export_setup() {
        use barlets::canvas::blend;
        use barlets::i18n::{Language, language, set_language};
        let previous = language();
        let language = std::env::var("BARLETS_PREVIEW_LANGUAGE")
            .ok()
            .and_then(|code| serde_json::from_value(serde_json::Value::String(code)).ok())
            .unwrap_or(Language::En);
        set_language(language);
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/previews");
        std::fs::create_dir_all(&out).unwrap();
        for dpi in [96, 120, 144, 192] {
            for (file, m, p) in [
                ("setup", Install, Phase::Ready),
                ("setup-private", Install, Phase::Ready),
                ("migrate", Install, Phase::Ready),
                ("repair", Repair, Phase::Ready),
                ("installed", Install, Phase::Done),
                ("uninstall", Remove, Phase::Ready),
                ("setup-failed", Install, Phase::Failed),
                ("setup-busy", Install, Phase::Working),
            ] {
                let mut screen = sample(m, p);
                if file == "setup-private" {
                    screen.form.activate(Reports);
                }
                if file == "migrate" {
                    screen.portable_pid = Some(42);
                }
                let s = screen.draw(dpi).unwrap();
                let (w, h) = s.size();
                let file =
                    std::fs::File::create(out.join(format!("{file}-dark-{dpi}.png"))).unwrap();
                let mut png = png::Encoder::new(file, w as u32, h as u32);
                png.set_color(png::ColorType::Rgb);
                png.set_depth(png::BitDepth::Eight);
                let bytes = s
                    .pixels()
                    .iter()
                    .map(|&p| (p & 0xffffff) + blend(0, 0x202020, (255 - (p >> 24)) as f32 / 255.))
                    .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
                    .collect::<Vec<_>>();
                png.write_header()
                    .unwrap()
                    .write_image_data(&bytes)
                    .unwrap();
            }
        }
        set_language(previous);
    }
}
