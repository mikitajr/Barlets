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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub provider: String,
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
        "spend_limit" => "Расходы",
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
fn timestamp(v: &Value) -> Option<i64> {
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
    /// Minimal import contract for a user-configured client. Only the data
    /// types understood by the UI are copied to disk. A half-valid upload must
    /// never erase windows from a previously good snapshot.
    pub fn from_windows(provider: &str, root: &Value, now: i64) -> Result<Self, &'static str> {
        if provider == "deepseek" || !CLIENTS.iter().any(|entry| entry.0 == provider) {
            return Err("Unknown or balance-only provider");
        }
        let windows = root["windows"]
            .as_array()
            .filter(|v| (1..=16).contains(&v.len()))
            .ok_or("Expected 1 to 16 windows")?;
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
            captured,
            rows,
        })
    }
    pub fn from_json(provider: &str, input: &Value, now: i64) -> Result<Self, &'static str> {
        let parsed = crate::sources::parse(provider, input)?;
        if parsed.len() > 64 {
            return Err("Too many rate limits");
        }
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
        "Сброс прошёл".into()
    } else if seconds < 60 {
        "< 1 мин".into()
    } else if minutes < 60 {
        format!("{minutes} мин")
    } else if minutes < 1440 {
        if minutes % 60 == 0 {
            format!("{} ч", minutes / 60)
        } else {
            format!("{} ч {} мин", minutes / 60, minutes % 60)
        }
    } else if minutes % 1440 < 60 {
        format!("{} д", minutes / 1440)
    } else {
        format!("{} д {} ч", minutes / 1440, minutes / 60 % 24)
    }
}
impl Quota {
    pub fn value(&self, now: i64) -> String {
        if self.reset.is_some_and(|t| t <= now) {
            return "—".into();
        }
        match self.percent {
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
