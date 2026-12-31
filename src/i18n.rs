//! Catalogs are compiled into static UTF-8 strings and byte offsets.
//! Each UI or worker thread selects its display language once on startup.
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    fmt::{Display, Write},
};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Language {
    #[default]
    System,
    En,
    Ru,
    Uk,
    Be,
    Pl,
    Es,
    De,
    Fr,
    Pt,
    It,
    Tr,
    Zh,
    Ja,
    Ko,
}

impl Language {
    pub const ALL: [Self; 15] = [
        Self::System,
        Self::En,
        Self::Ru,
        Self::Uk,
        Self::Be,
        Self::Pl,
        Self::Es,
        Self::De,
        Self::Fr,
        Self::Pt,
        Self::It,
        Self::Tr,
        Self::Zh,
        Self::Ja,
        Self::Ko,
    ];

    pub fn native_name(self) -> &'static str {
        match self {
            Self::System => text(Key::system_language),
            Self::En => "English",
            Self::Ru => "Русский",
            Self::Uk => "Українська",
            Self::Be => "Беларуская",
            Self::Pl => "Polski",
            Self::Es => "Español",
            Self::De => "Deutsch",
            Self::Fr => "Français",
            Self::Pt => "Português",
            Self::It => "Italiano",
            Self::Tr => "Türkçe",
            Self::Zh => "简体中文",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
        }
    }

    pub fn resolve(self) -> Self {
        match self {
            // This Win32 query takes no pointers and returns a LANGID by value.
            Self::System => Self::from_ui_language(unsafe { GetUserDefaultUILanguage() }),
            explicit => explicit,
        }
    }

    fn from_ui_language(id: u16) -> Self {
        // PRIMARYLANGID from winnt.h. Regional variants share one UI catalog.
        match id & 0x03ff {
            0x19 => Self::Ru,
            0x22 => Self::Uk,
            0x23 => Self::Be,
            0x15 => Self::Pl,
            0x0a => Self::Es,
            0x07 => Self::De,
            0x0c => Self::Fr,
            0x16 => Self::Pt,
            0x10 => Self::It,
            0x1f => Self::Tr,
            0x04 => Self::Zh,
            0x11 => Self::Ja,
            0x12 => Self::Ko,
            _ => Self::En,
        }
    }
}

thread_local! {
    static ACTIVE: Cell<Language> = const { Cell::new(Language::Ru) };
}

pub fn set_language(preference: Language) {
    ACTIVE.set(preference.resolve());
}

pub fn language() -> Language {
    ACTIVE.get()
}

pub fn decimal_separator() -> char {
    match language() {
        Language::Ru
        | Language::Uk
        | Language::Be
        | Language::Pl
        | Language::Es
        | Language::De
        | Language::Fr
        | Language::Pt
        | Language::It
        | Language::Tr => ',',
        _ => '.',
    }
}

/// Localize an already formatted decimal, including a leading sign or inequality.
pub fn decimal(value: impl Into<String>) -> String {
    let mut value = value.into();
    if decimal_separator() == ','
        && let Some(i) = value.find('.')
    {
        value.replace_range(i..i + 1, ",");
    }
    value
}

pub fn number(value: f64, precision: usize) -> String {
    decimal(format!("{value:.precision$}"))
}

struct Catalog {
    text: &'static str,
    offsets: &'static [Offset],
    // Each template starts at (byte offset, first slot). A sentinel ends the last one.
    ranges: &'static [(Offset, Offset)],
    slots: &'static [(Offset, u8)],
}

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

#[inline]
fn active() -> &'static Catalog {
    // System is resolved before storing the thread-local selection.
    &CATALOGS[language() as usize - 1]
}

#[inline]
pub fn text(key: Key) -> &'static str {
    let catalog = active();
    let i = key as usize;
    &catalog.text[catalog.offsets[i] as usize..catalog.offsets[i + 1] as usize]
}

impl Catalog {
    fn render(&self, index: usize, args: &[&dyn Display]) -> String {
        let (start, first) = self.ranges[index];
        let (end, last) = self.ranges[index + 1];
        let slots = &self.slots[first as usize..last as usize];
        let mut result = String::with_capacity((end - start) as usize + slots.len() * 8);
        let mut pos = start as usize;
        for &(at, arg) in slots {
            result.push_str(&self.text[pos..at as usize]);
            write!(result, "{}", args[arg as usize]).expect("write to string");
            pos = at as usize;
        }
        result.push_str(&self.text[pos..end as usize]);
        result
    }
}

fn render(index: usize, args: &[&dyn Display]) -> String {
    active().render(index, args)
}

/// A plain key yields a static label. Named arguments yield a formatted String.
#[macro_export]
macro_rules! tr {
    ($key:ident $(,)?) => {
        $crate::i18n::text($crate::i18n::Key::$key)
    };
    ($key:ident, $($field:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::templates::$key { $($field: &$value,)+ }.render()
    };
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../build_i18n.rs"]
mod compiler;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_display_language_includes_regional_variants() {
        for (id, expected) in [
            (0x0419, Language::Ru),
            (0x080a, Language::Es),
            (0x0807, Language::De),
            (0x0c0c, Language::Fr),
            (0x0416, Language::Pt),
            (0x0816, Language::Pt),
            (0x0410, Language::It),
            (0x041f, Language::Tr),
            (0x0804, Language::Zh),
            (0x0404, Language::Zh),
            (0x0411, Language::Ja),
            (0x0412, Language::Ko),
            (0x0409, Language::En),
            (0x0422, Language::Uk),
            (0x0423, Language::Be),
            (0x0415, Language::Pl),
            (0x0413, Language::En),
            (0, Language::En),
        ] {
            assert_eq!(Language::from_ui_language(id), expected);
        }
    }

    #[test]
    fn new_windows_languages_keep_native_names_and_decimal_commas() {
        let saved = language();
        for (id, tag, native) in [
            (0x0422, "uk", "Українська"),
            (0x0423, "be", "Беларуская"),
            (0x0415, "pl", "Polski"),
        ] {
            let item = Language::from_ui_language(id);
            assert_eq!(item.native_name(), native);
            assert_eq!(serde_json::to_value(item).unwrap(), tag);
            assert!(Language::ALL.contains(&item));
            set_language(item);
            assert_eq!(number(3.75, 2), "3,75");
        }
        set_language(saved);
    }

    #[test]
    fn catalog_order_and_preference_codes_agree() {
        assert_eq!(Language::default(), Language::System);
        for (index, item) in Language::ALL.into_iter().enumerate() {
            let tag = if index == 0 {
                "system"
            } else {
                compiler::LANGUAGES[index - 1]
            };
            assert_eq!(item as usize, index);
            assert_eq!(serde_json::to_value(item).unwrap(), tag);
            assert_eq!(
                serde_json::from_str::<Language>(&format!("\"{tag}\"")).unwrap(),
                item
            );
            assert!(!item.native_name().is_empty());
        }
    }

    #[test]
    fn selection_is_thread_local_and_number_formatting_follows_it() {
        set_language(Language::Ja);
        std::thread::spawn(|| {
            assert_eq!(language(), Language::Ru);
            assert_eq!(decimal("<0.01"), "<0,01");
            set_language(Language::Pt);
            assert_eq!(number(-0.25, 2), "-0,25");
        })
        .join()
        .unwrap();
        assert_eq!(language(), Language::Ja);
        assert_eq!(number(-0.25, 2), "-0.25");
        let label: &'static str = tr!(system_language);
        assert_eq!(label, Language::System.native_name());
        set_language(Language::Ru);
    }

    #[test]
    fn named_arguments_are_checked_in_any_order_and_evaluated_once() {
        for &lang in &Language::ALL[1..] {
            set_language(lang);
            let total = String::from("{count}");
            let mut calls = 0;
            let label = tr!(
                music_selected_count,
                total = total,
                count = {
                    calls += 1;
                    42
                },
            );
            assert_eq!(calls, 1);
            assert!(
                label.contains(&total) && label.contains("42"),
                "{lang:?}: {label}"
            );
        }
        set_language(Language::Ru);
    }

    #[test]
    fn template_arguments_are_never_reinterpreted_as_placeholders() {
        let message = Catalog {
            text: "名 と 。",
            offsets: &[0],
            ranges: &[(0, 0), (11, 3)],
            slots: &[(3, 1), (8, 0), (8, 0)],
        };
        assert_eq!(message.render(0, &[&3, &"{count}"]), "名{count} と 33。");
    }
}
