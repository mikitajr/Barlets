//! Validate the source catalogs and compile templates at build time.
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    fs,
    path::PathBuf,
};

pub const LANGUAGES: [&str; 14] = [
    "en", "ru", "uk", "be", "pl", "es", "de", "fr", "pt", "it", "tr", "zh", "ja", "ko",
];

type Messages = BTreeMap<String, Message>;

#[derive(Default)]
struct Message {
    text: String,
    slots: Vec<(usize, String)>,
}

fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !matches!(s, "crate" | "self" | "super")
}

impl Message {
    fn parse(value: &str) -> Result<Self, String> {
        if value.trim().is_empty() || value.chars().any(char::is_control) {
            return Err("expected one nonempty text field".into());
        }
        let mut result = Self::default();
        let mut chars = value.chars();
        while let Some(c) = chars.next() {
            match c {
                '{' => {
                    let Some((name, tail)) = chars.as_str().split_once('}') else {
                        return Err("unclosed placeholder".into());
                    };
                    if !identifier(name) {
                        return Err(format!("invalid placeholder {name:?}"));
                    }
                    result.slots.push((result.text.len(), name.to_owned()));
                    chars = tail.chars();
                }
                '}' => return Err("unexpected closing brace".into()),
                '\\' => match chars.next() {
                    Some('n') => result.text.push('\n'),
                    Some(c @ ('\\' | '{' | '}')) => result.text.push(c),
                    _ => return Err("unknown escape".into()),
                },
                other => result.text.push(other),
            }
        }
        Ok(result)
    }

    fn names(&self) -> BTreeSet<&str> {
        self.slots.iter().map(|(_, name)| name.as_str()).collect()
    }
}

fn parse(input: &str) -> Result<Messages, String> {
    let mut result = Messages::new();
    for (i, row) in input.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = i + 1;
        if row.is_empty() || row.starts_with('#') {
            continue;
        }
        let (key, value) = row
            .split_once('\t')
            .ok_or_else(|| format!("{line}: missing tab"))?;
        if !identifier(key) {
            return Err(format!("{line}: invalid key {key:?}"));
        }
        let message = Message::parse(value).map_err(|why| format!("{line}: {key}: {why}"))?;
        if result.insert(key.to_owned(), message).is_some() {
            return Err(format!("{line}: duplicate key {key}"));
        }
    }
    Ok(result)
}

fn validate(source: &Messages, translated: &Messages) -> Result<(), String> {
    for (key, message) in translated {
        let original = source
            .get(key)
            .ok_or_else(|| format!("unknown key {key}"))?;
        let expected = original.names();
        let actual = message.names();
        if actual != expected {
            return Err(format!("{key}: expected {expected:?}, found {actual:?}"));
        }
    }
    if let Some(key) = source.keys().find(|k| !translated.contains_key(*k)) {
        return Err(format!("missing key {key}"));
    }
    Ok(())
}

fn read(tag: &str) -> Messages {
    let path = format!("locales/{tag}.tsv");
    let input = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    parse(&input).unwrap_or_else(|e| panic!("{path}:{e}"))
}

pub fn generate() {
    println!("cargo:rerun-if-changed=locales");
    let catalogs = LANGUAGES.map(read);
    let source = &catalogs[LANGUAGES.iter().position(|&tag| tag == "ru").unwrap()];
    assert!(
        source
            .get("system_language")
            .is_some_and(|m| m.slots.is_empty()),
        "expected the plain label system_language in ru.tsv"
    );
    let (plain, templates): (Vec<_>, Vec<_>) =
        source.keys().partition(|key| source[*key].slots.is_empty());
    let mut code = String::from(
        "#[allow(non_camel_case_types)]\n#[derive(Clone, Copy, Debug, Eq, PartialEq)] pub enum Key {\n",
    );
    for key in &plain {
        writeln!(code, "r#{key},").unwrap();
    }
    code.push_str("}\n#[doc(hidden)] #[allow(non_camel_case_types)] pub mod templates {\n");
    // Rust checks names, duplicates and missing arguments in each struct literal.
    // A caller can supply fields in any order. Keep the actual formatter shared.
    for (index, key) in templates.iter().enumerate() {
        let names = source[*key].names();
        assert!(names.len() <= 256, "too many placeholders in {key}");
        writeln!(code, "pub struct r#{key}<'a> {{").unwrap();
        for name in &names {
            writeln!(code, "pub r#{name}: &'a dyn ::std::fmt::Display,").unwrap();
        }
        writeln!(code, "}} impl r#{key}<'_> {{ #[inline] pub fn render(self) -> String {{ super::render({index}, &[").unwrap();
        for name in names {
            writeln!(code, "self.r#{name},").unwrap();
        }
        code.push_str("]) } }\n");
    }
    code.push_str("}\nstatic CATALOGS: [Catalog; Language::ALL.len() - 1] = [\n");
    let mut largest = 0;
    for (tag, translated) in LANGUAGES.into_iter().zip(&catalogs) {
        validate(source, translated).unwrap_or_else(|e| panic!("locales/{tag}.tsv: {e}"));
        let mut text = String::new();
        let mut offsets = Vec::new();
        let mut ranges = Vec::new();
        let mut slots = Vec::new();
        for key in &plain {
            offsets.push(text.len());
            text.push_str(&translated[*key].text);
        }
        offsets.push(text.len());
        for key in &templates {
            let message = &translated[*key];
            let names = source[*key].names();
            ranges.push((text.len(), slots.len()));
            for (position, name) in &message.slots {
                let argument = names.iter().position(|&n| n == name).unwrap();
                slots.push((text.len() + position, argument));
            }
            text.push_str(&message.text);
        }
        ranges.push((text.len(), slots.len()));
        largest = largest.max(text.len()).max(slots.len());
        writeln!(code, "Catalog {{ text: {text:?}, offsets: &{offsets:?}, ranges: &{ranges:?}, slots: &{slots:?} }},").unwrap();
    }
    let offset = if largest <= u16::MAX as usize {
        "u16"
    } else {
        "u32"
    };
    writeln!(code, "];\ntype Offset = {offset};").unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("catalog.rs"), code).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_requires_unique_named_keys_and_valid_templates() {
        for bad in [
            "title",
            "key\t ",
            "key\tOne\tTwo",
            "bad-key\tWord",
            "key\tA\nkey\tB",
            "key\t{missing",
            "key\t}",
            "key\t{}",
            "key\t{x:y}",
            "key\t{nested{x}}",
            "key\tbad\0data",
            "1st\tWord",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn no_catalog_can_inherit_missing_labels() {
        let source = parse("name\t{name}\nother\tText").unwrap();
        for incomplete in ["", "name\t{name}"] {
            let translated = parse(incomplete).unwrap();
            assert!(validate(&source, &translated).is_err());
        }
    }

    #[test]
    fn catalog_checks_names_without_imposing_russian_word_order() {
        let source = parse("name\t{name} – {count}\nother\tText").unwrap();
        let good = parse("other\t文\nname\t{count}件 {name}").unwrap();
        assert!(validate(&source, &good).is_ok());
        for bad in [
            "name\t{name}\nother\tText",
            "name\t{name} – {total}\nother\tText",
            "name\t{name} – {count}\nother\tText\nextra\tMore",
            "name\t{name} – {count}",
        ] {
            assert!(validate(&source, &parse(bad).unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn catalog_offsets_point_to_utf8_boundaries() {
        let messages = parse("\u{feff}row\t日本語{n}\\n{name}！\r\n").unwrap();
        let row = &messages["row"];
        assert_eq!(row.text, "日本語\n！");
        assert_eq!(row.slots, [(9, "n".to_owned()), (10, "name".to_owned())]);
    }
}
