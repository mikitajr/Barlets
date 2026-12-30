//! Only fixed fields and locally released versions may reach D1.
use serde::Deserialize;

pub const MAX_BYTES: usize = 320;
pub const RETAIN_DAYS: i64 = 7;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub v: u8,
    pub day: i64,
    pub id: String,
    pub revision: u8,
    pub app_version: String,
    pub distribution: String,
    pub first_run: u8,
    pub starts: u8,
    pub modules: u8,
}

impl Report {
    pub fn parse(bytes: &[u8], today: i64) -> Option<Self> {
        if bytes.len() > MAX_BYTES {
            return None;
        }
        let r: Self = serde_json::from_slice(bytes).ok()?;
        (r.v == 1
            && (today - RETAIN_DAYS + 1..=today).contains(&r.day)
            && matches!(r.revision, 1 | 2)
            && r.first_run <= 1
            && matches!(
                r.distribution.as_str(),
                "installed" | "portable" | "standalone"
            )
            && r.id.len() == 32
            && r.id.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
            && include_str!("../versions.txt")
                .lines()
                .any(|v| v == r.app_version && !v.is_empty()))
        .then_some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> serde_json::Value {
        json!({"v":1,"day":21001,"id":"8b17d70192c649a942795a08a30b3cfa","revision":1,
            "app_version":"0.1.4","distribution":"installed","first_run":1,"starts":0,"modules":0})
    }

    #[test]
    fn bounded_utc_window_and_final_revision() {
        let mut data = sample();
        let decode = |row: &serde_json::Value| Report::parse(row.to_string().as_bytes(), 21001);
        let r = decode(&data).unwrap();
        assert_eq!(
            (
                r.v,
                r.day,
                r.id.len(),
                r.revision,
                r.app_version.as_str(),
                r.distribution.as_str(),
                r.first_run,
                r.starts,
                r.modules
            ),
            (1, 21001, 32, 1, "0.1.4", "installed", 1, 0, 0)
        );
        for n in 0..=6 {
            data["day"] = json!(21001 - n);
            data["starts"] = json!(255);
            data["modules"] = json!(255);
            data["revision"] = json!(2);
            assert!(decode(&data).is_some());
        }
    }

    #[test]
    fn refuses_unknown_fields_free_form_strings_and_replays_beyond_retention() {
        for (field, value) in [
            ("id", json!("normal device name")),
            ("id", json!("AB17D70192C649A942795A08A30B3CFA")),
            ("email", json!("unexpected")),
            ("v", json!(2)),
            ("day", json!(21002)),
            ("day", json!(20994)),
            ("app_version", json!("0.1.4-beta")),
            ("app_version", json!("4.2.9")),
            ("distribution", json!("someone's PC")),
            ("first_run", json!(2)),
            ("revision", json!(0)),
            ("revision", json!(3)),
            ("starts", json!(-1)),
            ("modules", json!(256)),
        ] {
            let mut item = sample();
            item[field] = value;
            assert!(
                Report::parse(item.to_string().as_bytes(), 21001).is_none(),
                "{field}"
            );
        }
        let mut padded = sample().to_string();
        padded.push_str(&" ".repeat(MAX_BYTES));
        assert!(Report::parse(padded.as_bytes(), 21001).is_none());
    }
}
