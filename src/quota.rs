pub mod accounts;
use crate::providers::CATALOG;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub const CLIENTS: [(&str, &str); CATALOG.len()] = {
    let mut result = [("", ""); CATALOG.len()];
    let mut i = 0;
    while i < CATALOG.len() {
        result[i] = (CATALOG[i].0, CATALOG[i].1);
        i += 1;
    }
    result
};

/// Preserve the client's spelling for display. Native account matching
/// already treats a change in ASCII capitalization as the same account.
#[derive(Clone, Eq)]
struct DisplayEmail(Box<str>);
impl PartialEq for DisplayEmail {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}
impl std::fmt::Debug for DisplayEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<private>")
    }
}

/// The stable key is independent of the display label. Only the provider's
/// primary file can establish which profile was last active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub label: String,
    /// Salted public account context, only for detecting a client switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip)]
    pub active: bool,
    /// Display only in Profiles. Excluded from quota reports, imports and debug output.
    #[serde(skip)]
    email: Option<DisplayEmail>,
}
impl Profile {
    pub fn new(id: &str, label: &str) -> Option<Self> {
        Self::valid(id, label).then(|| Self {
            id: id.into(),
            label: label.into(),
            hint: None,
            active: false,
            email: None,
        })
    }

    pub fn email(&self) -> Option<&str> {
        self.email.as_ref().map(|email| email.0.as_ref())
    }

    pub fn set_email(&mut self, email: Option<&str>) {
        self.email = email
            .filter(|value| Self::valid_email(value))
            .map(|value| DisplayEmail(value.into()));
    }

    pub(crate) fn valid_email(address: &str) -> bool {
        // Only a single plain address can reach the renderer, never an
        // unstructured status line, display name or direction override.
        let Some((name, domain)) = address.split_once('@') else {
            return false;
        };
        address.len() <= 320
            && !name.is_empty()
            && !name.starts_with('.')
            && !name.ends_with('.')
            && !name.contains("..")
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || ".!#$%&'*+-/=?^_`{|}~".contains(c))
            && domain.split('.').all(|part| {
                !part.is_empty()
                    && !part.starts_with('-')
                    && !part.ends_with('-')
                    && part.chars().all(|c| c.is_alphanumeric() || c == '-')
            })
    }

    pub fn local_id(id: &str) -> bool {
        id.strip_prefix("local-").is_some_and(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
    }

    pub(crate) fn local_number(&self) -> Option<usize> {
        if !Self::local_id(&self.id) {
            return None;
        }
        let digits = self.label.strip_prefix('#')?;
        // A 4-digit bridge placeholder is not a user-facing ordinal.
        if digits.len() > 2 {
            return None;
        }
        digits
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=16).contains(n))
    }

    pub(crate) fn valid_id(id: &str) -> bool {
        // A single lowercase ASCII spelling prevents Windows filename aliases.
        let alnum = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
        (1..=80).contains(&id.len())
            && alnum(id.as_bytes()[0])
            && alnum(id.as_bytes()[id.len() - 1])
            && id.bytes().all(|c| alnum(c) || matches!(c, b'-' | b'_'))
    }

    pub(crate) fn valid(id: &str, label: &str) -> bool {
        Self::valid_id(id)
            && (1..=32).contains(&label.chars().count())
            && label.trim() == label
            && label.chars().any(char::is_alphanumeric)
            && label.chars().all(|c| {
                c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '(' | ')' | '#')
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
    pub captured: i64,
    pub rows: Vec<Quota>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quota {
    pub label: String,
    pub percent: Option<f64>,
    pub amount: Option<String>,
    pub reset: Option<i64>,
}
pub fn title(provider: &str) -> &'static str {
    CLIENTS
        .iter()
        .find(|c| c.0 == provider)
        .map_or("AI", |c| c.1)
}
/// Translate the stable labels used by the local bridge and older snapshots.
/// Unknown labels are model or bucket names supplied by the provider.
pub fn caption(label: &str) -> &str {
    match label {
        "5 часов" => crate::tr!(quota_five_hours),
        "Сутки" => crate::tr!(quota_day),
        "Неделя" => crate::tr!(quota_week),
        "Месяц" => crate::tr!(quota_month),
        "Лимит" => crate::tr!(quota_total),
        "Лимит ключа" => crate::tr!(quota_key),
        "Код за месяц" => crate::tr!(quota_month_code),
        "Расходы" => crate::tr!(quota_spend),
        "Сутки (расходы)" => crate::tr!(quota_day_spend),
        "Неделя (расходы)" => crate::tr!(quota_week_spend),
        "Месяц (расходы)" => crate::tr!(quota_month_spend),
        "Баланс API" => crate::tr!(quota_balance),
        "codex/primary" => crate::tr!(quota_primary),
        "codex/secondary" => crate::tr!(quota_secondary),
        "plan" => crate::tr!(quota_plan),
        "gemini-5h" => crate::tr!(quota_gemini_five),
        "gemini-weekly" => crate::tr!(quota_gemini_week),
        "3p-5h" => crate::tr!(quota_other_five),
        "3p-weekly" => crate::tr!(quota_other_week),
        _ => label,
    }
}
// These strings are persisted and used for sorting and selection. Localize
// them only when presenting the row, never while importing provider data.
fn period(row: &Value) -> String {
    let key = row["bucket"].as_str().unwrap_or("");
    let text = match key {
        "five_hour" | "limit5h" => "5 часов",
        "seven_day" | "limit7d" | "weekly" => "Неделя",
        "monthTotal" | "monthly" => "Месяц",
        "total" => "Лимит",
        "key_total" => "Лимит ключа",
        "monthCode" => "Код за месяц",
        "daily" => "Сутки",
        "spend_limit" => match row["period"].as_str() {
            Some("daily") => "Сутки (расходы)",
            Some("weekly") => "Неделя (расходы)",
            Some("monthly") => "Месяц (расходы)",
            _ => "Расходы",
        },
        "" => "Баланс API",
        _ => key,
    };
    if let Some(minutes) = row["minutes"].as_u64() {
        let duration = match minutes {
            300 => "5 часов".into(),
            10080 => "Неделя".into(),
            1440 => "Сутки".into(),
            n if n % 60 == 0 => format!("{} ч", n / 60),
            n => format!("{n} мин"),
        };
        return match key.split_once('/') {
            Some((name, _)) if name != "codex" => format!("{name}  {duration}"),
            _ => duration,
        };
    }
    // Older locally imported quota rows used a decorative separator.
    text.replace(['\u{b7}', '\u{2022}'], " ")
}
pub(crate) fn timestamp(v: &Value) -> Option<i64> {
    let s = v
        .as_i64()
        .map(|t| if t >= 1_000_000_000_000 { t / 1000 } else { t })
        .or_else(|| {
            DateTime::parse_from_rfc3339(v.as_str()?)
                .ok()
                .map(|dt| dt.timestamp())
        })?;
    (s > 0 && s < 253402300800).then_some(s)
}
impl Snapshot {
    pub fn profile_id(&self) -> Option<&str> {
        self.profile.as_ref().map(|p| p.id.as_str())
    }

    /// Minimal import contract for a user-configured client. Only the data
    /// types understood by the UI are copied to disk. A half-valid upload must
    /// never erase windows from a previously good snapshot.
    pub fn from_windows(provider: &str, root: &Value, now: i64) -> Result<Self, &'static str> {
        if provider == "deepseek" || !CLIENTS.iter().any(|entry| entry.0 == provider) {
            return Err("Unknown or balance-only provider");
        }
        let windows = root["windows"]
            .as_array()
            .filter(|v| (1..=5).contains(&v.len()))
            .ok_or("Expected 1 to 5 windows")?;
        let captured = if root["capturedAt"].is_null() {
            now
        } else {
            timestamp(&root["capturedAt"])
                .filter(|&t| t <= now.saturating_add(60))
                .ok_or("Invalid capture time")?
        };
        let mut rows: Vec<Quota> = Vec::with_capacity(windows.len());
        for v in windows {
            let tag = match v["period"].as_str() {
                Some("5h") => "five_hour",
                Some("weekly") => "weekly",
                Some("daily") => "daily",
                Some("monthly") => "monthly",
                Some("total") => "total",
                _ => return Err("Expected period 5h, daily, weekly, monthly or total"),
            };
            let label = period(&serde_json::json!({"bucket":tag}));
            if rows.iter().any(|q| q.label == label) {
                return Err("Duplicate period");
            }
            let (percent, amount) = match (v.get("remainingPercent"), v.get("remainingCount")) {
                (Some(a), None) => (
                    Some(
                        a.as_f64()
                            .filter(|n| (0.0..=100.0).contains(n))
                            .ok_or("Invalid percentage")?,
                    ),
                    None,
                ),
                (None, Some(a)) => (None, Some(a.as_u64().ok_or("Invalid count")?.to_string())),
                _ => return Err("Expected remainingPercent or remainingCount"),
            };
            let reset = if v["resetsAt"].is_null() {
                None
            } else {
                Some(timestamp(&v["resetsAt"]).ok_or("Invalid reset time")?)
            };
            rows.push(Quota {
                label,
                percent,
                amount,
                reset,
            });
        }
        Ok(Self {
            provider: provider.into(),
            profile: None,
            captured,
            rows,
        })
    }
    pub fn from_json(provider: &str, input: &Value, now: i64) -> Result<Self, &'static str> {
        let parsed = crate::sources::parse_at(provider, input, now)?;
        let rows = parsed
            .iter()
            .map(|r| Quota {
                label: period(r),
                percent: r["remainingPercent"].as_f64(),
                amount: r["remainingCount"]
                    .as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| {
                        Some(format!(
                            "{} {}",
                            r["balance"].as_str()?,
                            r["currency"].as_str()?
                        ))
                    }),
                reset: timestamp(&r["reset"]),
            })
            .collect();
        Ok(Self {
            provider: provider.into(),
            profile: None,
            captured: now,
            rows,
        })
    }
    pub fn fresh(&self, now: i64) -> bool {
        (-60..=3600).contains(&now.saturating_sub(self.captured))
    }
    pub fn latest(&self, now: i64) -> Option<&Quota> {
        if !self.fresh(now) {
            return None;
        }
        self.rows.iter().find(|q| q.reset.is_none_or(|t| t > now))
    }
}
pub fn countdown(seconds: i64) -> String {
    let minutes = seconds.saturating_add(59) / 60;
    if seconds <= 0 {
        crate::tr!(quota_reset_passed).into()
    } else if seconds < 60 {
        crate::tr!(quota_under_minute).into()
    } else if minutes < 60 {
        crate::tr!(quota_minutes, minutes = minutes)
    } else if minutes < 1440 {
        if minutes % 60 == 0 {
            crate::tr!(quota_hours, hours = minutes / 60)
        } else {
            crate::tr!(
                quota_hours_minutes,
                hours = minutes / 60,
                minutes = minutes % 60
            )
        }
    } else if minutes % 1440 < 60 {
        crate::tr!(quota_days, days = minutes / 1440)
    } else {
        crate::tr!(
            quota_days_hours,
            days = minutes / 1440,
            hours = minutes / 60 % 24
        )
    }
}
/// Only multi-day (weekly/monthly) windows should warn in their final 24 hours.
/// Rolling 5-hour or daily windows are always within 24 hours of reset.
fn has_final_day_reminder(label: &str) -> bool {
    let window = label.rsplit_once("  ").map_or(label, |(_, w)| w);
    if matches!(
        window,
        "Неделя"
            | "weekly"
            | "seven_day"
            | "limit7d"
            | "Неделя (расходы)"
            | "Месяц"
            | "monthly"
            | "monthTotal"
            | "Месяц (расходы)"
            | "Код за месяц"
            | "monthCode"
            | "gemini-weekly"
            | "3p-weekly"
            | "codex/secondary"
    ) || window.ends_with("-weekly")
    {
        return true;
    }
    if let Some(hours) = window
        .strip_suffix(" ч")
        .and_then(|h| h.parse::<u64>().ok())
    {
        return hours >= 48;
    }
    false
}

impl Quota {
    /// Start at the first whole second strictly inside the final 24 hours.
    /// No warning is inferred for short/5-hour windows, amounts, unknown denominators or stale reports.
    pub fn reminder_at(&self) -> Option<i64> {
        (has_final_day_reminder(&self.label)
            && self.amount.is_none()
            && self.percent.is_some_and(|p| p > 50. && p <= 100.))
        .then_some(())?;
        Some(self.reset?.saturating_sub(86_399))
    }

    pub fn reset_soon(&self, now: i64) -> bool {
        self.reminder_at().is_some_and(|start| start <= now)
            && self.reset.is_some_and(|reset| now < reset)
    }

    pub fn display_value(&self, now: i64) -> String {
        let value = self.value(now);
        if self.amount.is_some() {
            crate::i18n::decimal(value)
        } else {
            value
        }
    }

    pub fn value(&self, now: i64) -> String {
        if self.reset.is_some_and(|t| t <= now) {
            return "—".into();
        }
        match self.percent {
            Some(0.0) => "0%".into(),
            Some(v) if v > 0.0 && v < 1.0 => "<1%".into(),
            Some(v) if v > 99.0 && v < 100.0 => ">99%".into(),
            Some(v) => format!("{v:.0}%"),
            _ => self.amount.clone().unwrap_or_else(|| "—".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_real_remaining_majority_in_the_final_day_has_a_marker() {
        let now = 1_798_538_400;
        let mut q = Quota {
            label: "weekly".into(),
            percent: Some(50.01),
            amount: None,
            reset: Some(now + 86_400),
        };
        assert_eq!(q.reminder_at(), Some(now + 1));
        for (delta, expected) in [
            (-1, false),
            (0, false),
            (1, true),
            (86_399, true),
            (86_400, false),
            (86_401, false),
        ] {
            q.reset = Some(now + delta);
            assert_eq!(q.reset_soon(now), expected);
        }
        q.reset = Some(now + 100);
        for p in [f64::NAN, f64::INFINITY, 100.01, 50., 49.99, 0.] {
            q.percent = Some(p);
            assert!(!q.reset_soon(now));
            assert_eq!(q.reminder_at(), None);
        }
        q.percent = Some(100.);
        assert!(q.reset_soon(now));
        q.amount = Some("10".into());
        assert!(!q.reset_soon(now));
        q.amount = None;
        q.reset = None;
        assert!(!q.reset_soon(now));

        // Short 5-hour and daily windows never trigger the final-day clock marker.
        q.reset = Some(now + 3600);
        for short in [
            "5 часов",
            "gemini-5h",
            "3p-5h",
            "codex/primary",
            "Сутки",
            "12 ч",
            "15 мин",
        ] {
            q.label = short.into();
            assert_eq!(q.reminder_at(), None, "unexpected reminder for {short}");
            assert!(!q.reset_soon(now), "unexpected reset_soon for {short}");
        }
        for long in [
            "Неделя",
            "gemini-weekly",
            "3p-weekly",
            "Месяц",
            "codex_other  Неделя",
        ] {
            q.label = long.into();
            assert!(q.reset_soon(now), "expected reset_soon for {long}");
        }

        let prev = crate::i18n::language();
        crate::i18n::set_language(crate::i18n::Language::En);
        assert_eq!(caption("3p-5h"), "Claude/GPT  5 h");
        crate::i18n::set_language(crate::i18n::Language::Ru);
        assert_eq!(caption("3p-5h"), "Claude/GPT  5 ч");
        crate::i18n::set_language(prev);
    }
    #[test]
    fn legacy_snapshots_stay_unnamed_and_active_is_never_imported_or_persisted() {
        let legacy = json!({"provider":"codex","captured":123,"rows":[]});
        let mut item: Snapshot = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(item.profile, None);
        assert_eq!(serde_json::to_value(&item).unwrap(), legacy);
        let mut profile = Profile::new("office-2", "Работа 2").unwrap();
        profile.active = true;
        item.profile = Some(profile);
        let mut saved = serde_json::to_value(item).unwrap();
        assert!(saved["profile"].get("active").is_none());
        saved["profile"]["active"] = true.into();
        let loaded: Snapshot = serde_json::from_value(saved).unwrap();
        assert!(!loaded.profile.unwrap().active);
    }

    #[test]
    fn profile_keys_and_display_labels_have_separate_bounds() {
        for id in [
            "",
            ".",
            "../other",
            "a/b",
            "a\\b",
            "a:b",
            "USER",
            "a.b",
            "-test",
            "профиль",
            &"a".repeat(81),
        ] {
            assert!(Profile::new(id, "Test").is_none(), "{id}");
        }
        for label in [
            "",
            " ",
            "name\nother",
            "x\u{202e}exe",
            "a@b",
            &"я".repeat(33),
        ] {
            assert!(Profile::new("foo", label).is_none());
        }
        assert!(Profile::new("client-work_2", "Личный (2)").is_some());
    }

    #[test]
    fn language_changes_only_the_display_of_a_saved_quota() {
        use crate::i18n::{Language, set_language};
        let data = json!({"windows":[{"period":"weekly","remainingPercent":33}]});
        let snapshot = Snapshot::from_windows("cursor", &data, 1).unwrap();
        let balance = Snapshot::from_json(
            "deepseek",
            &json!({"balance_infos":[{"currency":"USD","total_balance":"0.05"}]}),
            1,
        )
        .unwrap();
        set_language(Language::En);
        assert_eq!(caption(&snapshot.rows[0].label), "Weekly");
        assert_eq!(caption("3p-weekly"), "Claude/GPT  Weekly");
        assert_eq!(caption("custom.bucket.2"), "custom.bucket.2");
        assert_eq!(countdown(7380), "2 h 3 min");
        assert_eq!(countdown(90000), "1 d 1 h");
        assert_eq!(balance.rows[0].display_value(2), "0.05 USD");
        assert_eq!(
            snapshot,
            Snapshot::from_windows("cursor", &data, 1).unwrap()
        );
        set_language(Language::Ru);
        assert_eq!(caption(&snapshot.rows[0].label), "Неделя");
        assert_eq!(balance.rows[0].display_value(2), "0,05 USD");
        assert_eq!(balance.rows[0].value(2), "0.05 USD");
    }

    #[test]
    fn provider_neutral_import_is_bounded_and_only_stores_supported_fields() {
        let v = json!({"windows":[{"period":"5h","remainingPercent":45.7,"resetsAt":"2030-01-01T00:00:00Z","user":"drop-me"},{"period":"weekly","remainingPercent":0}]});
        for name in [
            "gemini",
            "cursor",
            "copilot",
            "windsurf",
            "opencode",
            "zed",
            "qwen",
            "zai",
            "mistral",
            "perplexity",
            "openrouter",
            "kimi",
            "grok",
        ] {
            let item = Snapshot::from_windows(name, &v, 1700000000).unwrap();
            assert_eq!(item.rows.len(), 2);
            assert_eq!(item.rows[0].reset, Some(1893456000));
            assert_eq!(item.rows[0].label, "5 часов");
            assert_eq!(item.rows[1].percent, Some(0.));
            assert_eq!(item.rows[1].label, "Неделя");
            assert!(!serde_json::to_string(&item).unwrap().contains("drop-me"));
        }
        assert!(Snapshot::from_windows("../external", &v, 1).is_err());
        assert!(Snapshot::from_windows("deepseek", &v, 1).is_err());
        for bad in [
            json!({"period":"invalid","remainingPercent":40}),
            json!({"period":"weekly","remainingPercent":-1}),
            json!({"period":"daily","remainingPercent":300}),
            json!({"period":"daily","remainingPercent":30,"resetsAt":"2026-99-99"}),
            json!({"period":"daily","remainingPercent":40,"remainingCount":1}),
        ] {
            assert!(Snapshot::from_windows("cursor", &json!({"windows":[bad]}), 1).is_err());
        }
    }
    #[test]
    fn gemini_uses_fraction_and_openrouter_uses_explicit_remaining_per_key() {
        let snap=Snapshot::from_json("gemini",&json!({"buckets":[{"modelId":"gemini-2.5-flash","remainingFraction":1.0,"resetTime":"2030-01-01T00:00:00Z"},{"modelId":"gemini-pro","remainingAmount":"3"}]}),1).unwrap();
        assert_eq!(snap.rows[0].percent, Some(100.));
        assert_eq!(snap.rows[0].reset, Some(1893456000));
        assert_eq!(snap.rows[1].amount.as_deref(), Some("3"));
        let cap = Snapshot::from_json(
            "openrouter",
            &json!({"data":{"limit":5,"limit_remaining":2,"usage":99,"limit_reset":"weekly"}}),
            1,
        )
        .unwrap();
        assert_eq!(cap.rows[0].label, "Неделя");
        assert_eq!(cap.rows[0].percent, Some(40.));
        assert!(
            Snapshot::from_json(
                "openrouter",
                &json!({"data":{"limit":null,"limit_remaining":null}}),
                1
            )
            .is_err()
        );
    }
    #[test]
    fn codex_uses_actual_window_and_elapsed_reset_does_not_refill() {
        let snapshot=Snapshot::from_json("codex",&json!({"rateLimits":{"primary":{"usedPercent":35,"resetsAt":1700000000,"windowDurationMins":10080},"secondary":{"usedPercent":100,"windowDurationMins":300,"resetsAt":1699999990}}}),1699999980).unwrap();
        assert_eq!(snapshot.rows.len(), 2);
        assert_eq!(snapshot.rows[0].label, "Неделя");
        assert_eq!(snapshot.rows[1].label, "5 часов");
        assert_eq!(snapshot.rows[1].value(1699999989), "0%");
        assert_eq!(snapshot.rows[1].value(1699999990), "—");
        assert_eq!(
            snapshot.latest(1699999990).unwrap().value(1699999990),
            "65%"
        );
        assert!(snapshot.latest(1700000000).is_none());
    }
    #[test]
    fn claude_windows_keep_epoch_seconds_and_only_sanitized_data() {
        let snapshot=Snapshot::from_json("claude",&json!({"prompt":"discard","rate_limits":{"five_hour":{"used_percentage":28,"resets_at":1700000000}, "seven_day":{"used_percentage":40.5}}}),1699999999).unwrap();
        assert_eq!(snapshot.rows[0].reset, Some(1700000000));
        assert_eq!(snapshot.rows[0].label, "5 часов");
        assert_eq!(snapshot.rows[0].value(1699999999), "72%");
        assert_eq!(snapshot.rows[1].label, "Неделя");
        assert!(
            !serde_json::to_string(&snapshot)
                .unwrap()
                .contains("discard")
        );
        assert!(snapshot.latest(1700008000).is_none());
    }
    #[test]
    fn agent_timestamps_may_have_offsets() {
        let s=Snapshot::from_json("antigravity",&json!({"quota":{"daily":{"remaining_amount":33,"reset_time":"2023-11-15T01:13:20+03:00"}}}),1699999980).unwrap();
        assert_eq!(s.rows[0].reset, Some(1700000000));
        assert_eq!(s.rows[0].value(1699999990), "33");
        assert_eq!(s.rows[0].percent, None);
    }
    #[test]
    fn balance_never_gets_a_progress_bar() {
        let s = Snapshot::from_json(
            "deepseek",
            &json!({"balance_infos":[{"currency":"CNY","total_balance":"0.00"}]}),
            1699999980,
        )
        .unwrap();
        assert_eq!(s.rows[0].value(1699999990), "0.00 CNY");
        assert_eq!(s.rows[0].percent, None);
    }
    #[test]
    fn positive_fraction_cannot_turn_into_false_zero() {
        let s = Snapshot::from_json(
            "claude",
            &json!({"rate_limits":{"five_hour":{"used_percentage":99.9}}}),
            200,
        )
        .unwrap();
        assert_eq!(s.rows[0].value(210), "<1%");
    }
    #[test]
    fn near_endpoints_stay_distinct_from_empty_and_full() {
        for (used, expected) in [(99.999, "<1%"), (0.001, ">99%"), (100., "0%"), (0., "100%")] {
            let data = json!({"rate_limits":{"five_hour":{"used_percentage":used}}});
            let s = Snapshot::from_json("claude", &data, 200).unwrap();
            assert_eq!(s.rows[0].value(200), expected);
        }
        let data = json!({"windows":[{"period":"total","remainingPercent":-0.0}]});
        assert_eq!(
            Snapshot::from_windows("cursor", &data, 200).unwrap().rows[0].value(200),
            "0%"
        );
    }

    #[test]
    fn claude_gateway_can_exceed_spend_cap_and_reports_period_separately() {
        for (period, label) in [
            ("daily", "Сутки (расходы)"),
            ("weekly", "Неделя (расходы)"),
            ("monthly", "Месяц (расходы)"),
            ("other", "Расходы"),
        ] {
            let data = json!({"rate_limits":{
                "five_hour":{"used_percentage":101},
                "spend_limit":{"period":period,"used_percentage":104.5,"resets_at":201,"used_usd":0,"limit_usd":500}
            }});
            let s = Snapshot::from_json("claude", &data, 200).unwrap();
            assert_eq!(s.rows.len(), 1);
            assert_eq!(s.rows[0].label, label);
            assert_eq!(s.rows[0].percent, Some(0.));
            assert_eq!(s.rows[0].value(201), "—");
            assert!(!serde_json::to_string(&s).unwrap().contains("500"));
        }
    }

    #[test]
    fn antigravity_prefers_absolute_reset_then_uses_reported_countdown() {
        let data = json!({"quota":{
            "a":{"remaining_amount":0, "reset_in_seconds":90},
            "b":{"remaining_fraction":0.001, "reset_in_seconds":0},
            "c":{"remaining_fraction":0.9, "reset_time":245, "reset_in_seconds":900}
        }});
        let s = Snapshot::from_json("antigravity", &data, 200).unwrap();
        assert_eq!(s.rows[0].reset, Some(290));
        assert_eq!(s.rows[0].value(289), "0");
        assert_eq!(s.rows[0].value(290), "—");
        assert_eq!(s.rows[1].value(200), "—");
        assert_eq!(s.rows[2].reset, Some(245));
        assert!(s.latest(290).is_none());
        for bad in [json!(-1), json!("2"), json!(i64::MAX)] {
            assert!(
                Snapshot::from_json(
                    "antigravity",
                    &json!({"quota":{"daily":{"remaining_amount":10,"reset_in_seconds":bad}}}),
                    200
                )
                .is_err()
            );
        }
    }

    #[test]
    fn invalid_explicit_reset_never_becomes_a_timeless_reading() {
        for bad in [
            json!("2026-02-31T11:00:00Z"),
            json!("bad"),
            json!(-1),
            json!(i64::MAX),
        ] {
            let data = json!({"rate_limits":{
                "five_hour":{"used_percentage":5,"resets_at":bad},
                "seven_day":{"used_percentage":45}
            }});
            let s = Snapshot::from_json("claude", &data, 200).unwrap();
            assert_eq!(s.rows.len(), 1);
            assert_eq!(s.rows[0].label, "Неделя");
            let bad_count =
                json!({"buckets":[{"modelId":"gemini-pro","remainingAmount":42,"resetTime":bad}]});
            assert!(Snapshot::from_json("gemini", &bad_count, 200).is_err());
        }
    }
    #[test]
    fn ceil_to_next_minute_and_roll_days() {
        for (t, label) in [
            (0, "Сброс прошёл"),
            (1, "< 1 мин"),
            (60, "1 мин"),
            (61, "2 мин"),
            (3600, "1 ч"),
            (7380, "2 ч 3 мин"),
            (90000, "1 д 1 ч"),
        ] {
            assert_eq!(countdown(t), label);
        }
    }
}
