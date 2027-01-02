//! First-party clients supply the detected profiles. Names and visibility are optional.
use super::*;
use crate::{canvas::Color, devices::NameEdit, quota::title};
use AccountAction as A;
pub const ACCOUNT_ROWS: usize = 6;
const ROWS: usize = ACCOUNT_ROWS;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AccountAction {
    Edit(usize),
    Toggle(usize),
    Save,
    Cancel,
    Next,
}

#[derive(Default)]
pub struct AccountPanel {
    pub page: usize,
    pub edit: Option<AccountEdit>,
}
pub struct AccountEdit {
    provider: String,
    key: String,
    original: String,
    pub name: NameEdit,
}
impl AccountEdit {
    pub fn new(ui: &Ui, index: usize) -> Option<Self> {
        let s = ui.data.get(index)?;
        let key = s.profile_id()?.to_string();
        let name = NameEdit::new(&ui.account_name(s));
        Some(Self {
            provider: s.provider.clone(),
            key,
            original: name.finish(),
            name,
        })
    }
    pub fn changed_name(&self) -> Option<String> {
        let current = self.name.finish();
        (current != self.original).then_some(current)
    }
    pub fn matches(&self, s: &Snapshot) -> bool {
        self.provider == s.provider && s.profile_id() == Some(self.key.as_str())
    }
}

fn draw_email(s: &mut Surface, area: R, email: &str, ink: Color) {
    let R(x, y, width, height) = area;
    // Keep the domain legible if a long local part would otherwise push
    // it out of the row. Each half has native end ellipsis.
    if s.text_width(email, 12, 500) >= width
        && let Some(at) = email.find('@')
    {
        let (local, domain) = email.split_at(at);
        let tail = (s.text_width(domain, 12, 500) + 1).min(2 * width / 3);
        let head = (width - tail).min(s.text_width(local, 12, 500) + 1);
        s.left(R(x, y, head, height), local, 12, 500, ink);
        s.left(R(x + head, y, width - head, height), domain, 12, 500, ink);
    } else {
        s.left(area, email, 12, 500, ink);
    }
}

impl Ui {
    fn account_source(&self, s: &Snapshot) -> String {
        let service = title(&s.provider);
        match self.profile_number(s) {
            Some(n) => format!("{service} {n}"),
            None => service.into(),
        }
    }

    fn account_name(&self, s: &Snapshot) -> String {
        if self.cfg.private_view() {
            return self.account_source(s);
        }
        self.profile_label(s)
            .map_or_else(|| self.account_source(s), str::to_owned)
    }

    pub fn account_pages(&self) -> usize {
        self.data
            .iter()
            .filter(|s| s.profile.is_some())
            .count()
            .div_ceil(ROWS)
            .max(1)
    }
    pub(super) fn offers_accounts(&self) -> bool {
        self.cfg.ai && self.data.iter().any(|s| s.profile.is_some())
    }

    pub(super) fn account_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let pages = self.account_pages();
        let page = self.accounts.page % pages;
        if pages > 1 {
            p.text_button(
                R(b.x, b.y + 80, 84, 30),
                Action::Account(A::Next),
                &format!("{} / {pages}  ›", page + 1),
            );
        } else {
            let count = self.data.iter().filter(|s| s.profile.is_some()).count();
            p.s.left(
                R(b.x + 12, b.y + 80, b.w / 2 - 12, 30),
                &crate::tr!(quota_detected, n = count),
                12,
                550,
                t.dim,
            );
        }
        let choices = &self.cfg.accounts;
        p.s.right(
            R(b.x + 94, b.y + 80, b.w - 106, 30),
            crate::tr!(cfg_taskbar),
            12,
            550,
            t.dim,
        );
        let mut count = 0;
        for (row, (index, s)) in self
            .data
            .iter()
            .enumerate()
            .filter(|(_, s)| s.profile.is_some())
            .skip(page * ROWS)
            .take(ROWS)
            .enumerate()
        {
            count += 1;
            let y = b.y + 116 + row as i32 * 62;
            let r = R(b.x, y, b.w, 56);
            let visible = choices.visible(s);
            let name = self.account_name(s);
            let name = name.as_str();
            let right = b.x + b.w;
            if row > 0 {
                p.s.fill(
                    R(b.x + 43, y - 3, b.w - 49, 1),
                    0,
                    blend(t.bg, t.edge, 0.65),
                );
            }
            if self.accounts.edit.as_ref().is_some_and(|e| e.matches(s))
                || matches!(p.hover, Some(Action::Account(A::Edit(n) | A::Toggle(n))) if n == index)
            {
                p.s.fill(r, 13, t.surface);
            }
            p.s.brand(R(b.x + 13, y + 18, 20, 20), &s.provider, self.cfg.light);
            let x = b.x + 45;
            if let Some(edit) = self
                .accounts
                .edit
                .as_ref()
                .filter(|e| e.matches(s) && !self.cfg.private_view())
            {
                let field = R(x - 3, y + 10, b.w - 124, 36);
                p.s.fill(field, 12, t.edge);
                p.s.fill(field.inset(1), 11, t.bg);
                let mut shown = edit.name.text();
                while !shown.is_empty() && p.s.text_width(shown, 13, 550) > field.2 - 22 {
                    shown = &shown[shown.chars().next().unwrap().len_utf8()..];
                }
                let length = p.s.text_width(shown, 13, 550);
                let left = field.0 + 10;
                if edit.name.selected() {
                    p.s.fill(R(left - 3, y + 17, length + 6, 22), 4, t.accent);
                } else {
                    p.s.fill(R(left + length + 1, y + 20, 1, 16), 0, t.ink);
                }
                p.s.left(
                    R(left, y + 10, field.2 - 18, 36),
                    shown,
                    13,
                    550,
                    if edit.name.selected() {
                        t.contrast
                    } else {
                        t.ink
                    },
                );
                p.head_icon(
                    R(right - 74, y + 12, 32, 32),
                    Action::Account(A::Cancel),
                    Mark::Close,
                    16,
                );
                p.head_icon(
                    R(right - 40, y + 12, 32, 32),
                    Action::Account(A::Save),
                    Mark::Check,
                    18,
                );
                continue;
            }
            let width = b.w - 142;
            let ink = if visible { t.ink } else { t.dim };
            let current = s.fresh(p.now) && s.profile.as_ref().is_some_and(|p| p.active);
            let age = Self::reading_age(s, p.now);
            let status = if current {
                crate::tr!(quota_active)
            } else {
                &age
            };
            let stamp_w = (p.s.text_width(status, 12, 550) + 3).min(width / 2);
            let name_w = width - stamp_w - 8;
            let name_pt = indicators::caption_size(p.s, name, name_w, 14, 640).max(12);
            let top = R(x, y + 5, name_w, 24);
            p.s.left(top, name, name_pt, 640, ink);
            let source = self.account_source(s);
            let email = s
                .profile
                .as_ref()
                .and_then(|p| p.email())
                .filter(|_| !self.cfg.private_view());
            if let Some(email) = email {
                let name_len = p.s.text_width(name, name_pt, 640) + 10;
                if self.profile_label(s).is_some()
                    && p.s.text_width(&source, 12, 520) + 2 < name_w - name_len
                {
                    p.s.left(
                        R(x + name_len, y + 6, name_w - name_len, 23),
                        &source,
                        12,
                        520,
                        t.dim,
                    );
                }
                draw_email(
                    p.s,
                    R(x, y + 29, width, 21),
                    email,
                    if visible { t.muted } else { t.dim },
                );
            } else {
                let sub = if self.profile_label(s).is_some() && !self.cfg.private_view() {
                    &source
                } else if current {
                    &age
                } else {
                    title(&s.provider)
                };
                p.s.left(R(x, y + 29, width, 21), sub, 12, 500, t.muted);
            }
            let font = indicators::caption_size(p.s, status, stamp_w, 12, 550);
            p.s.right(
                R(x + width - stamp_w, y + 5, stamp_w, 24),
                status,
                font,
                550,
                if current && visible { t.ink } else { t.dim },
            );
            if !self.cfg.private_view() {
                p.head_icon(
                    R(right - 91, y + 12, 32, 32),
                    Action::Account(A::Edit(index)),
                    Mark::Edit,
                    15,
                );
            }
            p.switch(
                R(right - 53, y + 10, 40, 36),
                Action::Account(A::Toggle(index)),
                visible,
            );
        }
        if count == 0 {
            p.s.center(
                R(b.x, b.y + 177, b.w, 42),
                crate::tr!(cfg_no_data),
                14,
                500,
                t.muted,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{quota::Profile, view::tests::render};
    const NOW: i64 = 1_798_538_400;
    fn ui() -> Ui {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Limits;
        ui.data.truncate(1);
        for n in 0..8 {
            let mut s = ui.data[0].clone();
            s.profile = Profile::new(&format!("work-{n}"), &format!("Studio {n}"));
            ui.data.push(s);
        }
        ui
    }

    #[test]
    fn client_email_is_visible_only_inside_profiles_and_never_edited_as_a_name() {
        let mut ui = ui();
        ui.data.truncate(2);
        ui.detail = Detail::Accounts;
        let set = |ui: &mut Ui, email| ui.data[1].profile.as_mut().unwrap().set_email(email);
        let email = "studio@designer.example";
        assert!(ui.cfg.accounts.rename(&ui.data[1], "Office"));
        set(&mut ui, Some(email));
        assert_eq!(ui.account_name(&ui.data[1]), "Office");
        assert_eq!(AccountEdit::new(&ui, 1).unwrap().name.text(), "Office");
        assert!(!serde_json::to_string(&ui.cfg).unwrap().contains(email));
        for page in [Page::Strip(Widget::Limits), Page::Limits, Page::Settings] {
            ui.detail = Detail::Main;
            set(&mut ui, None);
            let before = render(&ui, Some(page), 96).0;
            set(&mut ui, Some(email));
            assert!(before.pixels() == render(&ui, Some(page), 96).0.pixels());
        }
        ui.detail = Detail::Accounts;
        let long = format!("{}@mail.organization.example", "long".repeat(16));
        for (width, dpi, light) in [
            (404, 96, false),
            (404, 192, true),
            (706, 120, true),
            (706, 96, false),
        ] {
            ui.max_width = width;
            ui.cfg.light = light;
            set(&mut ui, Some(email));
            let (before, hits) = render(&ui, Some(Page::Settings), dpi);
            set(&mut ui, Some(&long));
            let (after, other) = render(&ui, Some(Page::Settings), dpi);
            assert_eq!(hits.0, other.0);
            assert!(before.pixels() != after.pixels());
            let edit = hits
                .0
                .iter()
                .find(|h| h.1 == Action::Account(A::Edit(1)))
                .unwrap()
                .0;
            let bar = crate::canvas::px(edit.0, dpi) as usize;
            let stride = before.size().0;
            assert!(
                before
                    .pixels()
                    .iter()
                    .zip(after.pixels())
                    .enumerate()
                    .all(|(i, (a, b))| a == b || i % stride < bar)
            );
        }
        ui.cfg.accounts.toggle(&ui.data[1]);
        ui.data[1].captured = NOW - 7200;
        ui.data[1].profile.as_mut().unwrap().active = true;
        let stale = render(&ui, Some(Page::Settings), 96).0;
        ui.data[1].profile.as_mut().unwrap().active = false;
        assert!(stale.pixels() == render(&ui, Some(Page::Settings), 96).0.pixels());
        set(&mut ui, None);
        assert!(stale.pixels() != render(&ui, Some(Page::Settings), 96).0.pixels());
    }

    #[test]
    fn the_client_itself_is_not_a_profile_and_no_setup_is_needed() {
        let mut ui = ui();
        ui.commands[0] = true;
        assert!(ui.offers_accounts());
        ui.data.truncate(1);
        assert!(!ui.offers_accounts());
        ui.data[0].profile = Profile::new("local-a", "#1");
        assert!(ui.offers_accounts());
        ui.commands[0] = false;
        assert!(ui.offers_accounts());
    }

    #[test]
    fn auto_names_include_the_service_and_an_unchanged_edit_saves_no_alias() {
        let mut ui = ui();
        ui.data.truncate(1);
        ui.data[0].profile = Profile::new("local-00000000000000000000000000000009", "#1");
        assert_eq!(ui.account_name(&ui.data[0]), "Codex");
        let mut other = ui.data[0].clone();
        other.profile = Profile::new("local-00000000000000000000000000000001", "#2");
        ui.data.push(other);
        assert_eq!(ui.account_name(&ui.data[0]), "Codex 1");
        assert_eq!(ui.account_name(&ui.data[1]), "Codex 2");
        let mut draft = AccountEdit::new(&ui, 1).unwrap();
        assert_eq!(draft.changed_name(), None);
        draft.name.replace("Studio");
        assert_eq!(draft.changed_name().as_deref(), Some("Studio"));
        ui.data.swap(0, 1);
        assert_eq!(ui.account_name(&ui.data[0]), "Codex 2");
        assert!(ui.cfg.accounts.rename(&ui.data[0], "Studio"));
        assert_eq!(ui.account_name(&ui.data[0]), "Studio");
        assert!(ui.cfg.accounts.rename(&ui.data[0], ""));
        assert_eq!(ui.account_name(&ui.data[0]), "Codex 2");
    }

    #[test]
    fn accounts_work_in_both_widths_with_independent_switches_and_no_overlapping_actions() {
        let mut ui = ui();
        for width in [404, 706] {
            ui.max_width = width;
            ui.detail = Detail::Main;
            let controls = render(&ui, Some(Page::Settings), 120).1;
            assert!(
                controls
                    .0
                    .iter()
                    .any(|e| e.1 == Action::Detail(Detail::Accounts))
            );
            ui.detail = Detail::Accounts;
            let mut seen = Vec::new();
            for page in 0..ui.account_pages() {
                ui.accounts.page = page;
                let controls = render(&ui, Some(Page::Settings), 120).1;
                for (i, (r, a)) in controls.0.iter().enumerate() {
                    if let Action::Account(A::Toggle(n)) = a {
                        seen.push(*n);
                    }
                    for (o, b) in controls.0.iter().skip(i + 1) {
                        assert!(
                            r.0 + r.2 <= o.0
                                || o.0 + o.2 <= r.0
                                || r.1 + r.3 <= o.1
                                || o.1 + o.3 <= r.1,
                            "{a:?} {r:?} vs {b:?} {o:?}"
                        );
                    }
                }
            }
            assert_eq!(seen, (1..=8).collect::<Vec<_>>());
        }
    }

    #[test]
    fn draft_stays_with_its_profile_and_hiding_it_preserves_the_report() {
        let mut ui = ui();
        let mut draft = AccountEdit::new(&ui, 1).unwrap();
        draft.name.replace("Desk");
        ui.data.swap(1, 2);
        assert!(draft.matches(&ui.data[2]));
        assert!(!draft.matches(&ui.data[1]));
        let before = ui.visible_snapshots().count();
        ui.cfg.accounts.toggle(&ui.data[2]);
        assert_eq!(ui.visible_snapshots().count() + 1, before);
        assert_eq!(ui.provider_snapshots(0).count(), before);
        ui.data.remove(2);
        assert!(!ui.data.iter().any(|s| draft.matches(s)));
    }
}
