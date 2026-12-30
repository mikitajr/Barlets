//! Parsers for user-supplied quota responses. Never contact either service.
use super::{Json, MAX_ROWS, json, label, percentage, reset, valid};

fn valid_model(id: &str) -> bool {
    id.starts_with("gemini-")
        && (8..=60).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn count(v: &Json) -> Option<u64> {
    v.as_u64().or_else(|| {
        let s = v.as_str()?;
        (!s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    })
}

pub(super) fn gemini(root: &Json, rows: &mut Vec<Json>) {
    let Some(buckets) = root.get("buckets").and_then(Json::as_array) else {
        return;
    };
    if buckets.len() > MAX_ROWS || rows.len() >= MAX_ROWS {
        return;
    }
    for item in buckets {
        if rows.len() >= MAX_ROWS {
            break;
        }
        if item.get("disabled").and_then(Json::as_bool) == Some(true) {
            continue;
        }
        let Some(model) = item
            .get("modelId")
            .and_then(label)
            .filter(|id| valid_model(id))
        else {
            continue;
        };
        let suffix = match item.get("tokenType") {
            None => "",
            Some(v) => match v.as_str() {
                Some("REQUESTS") => "",
                Some("INPUT_TOKENS") => " (вход)",
                Some("OUTPUT_TOKENS") => " (выход)",
                _ => continue,
            },
        };
        let tag = format!("{model}{suffix}");
        let when = item.get("resetTime").unwrap_or(&Json::Null);
        match item.get("remainingFraction") {
            Some(v) if !v.is_null() => {
                if let Some(left) = valid(v, 1.0) {
                    rows.extend(percentage(&tag, left * 100., when));
                }
            }
            _ => {
                if let Some(n) = item.get("remainingAmount").and_then(count)
                    && let Some(reset) = reset(when)
                {
                    rows.push(json!({"bucket": tag, "remainingCount": n, "reset": reset}));
                }
            }
        }
    }
}

pub(super) fn openrouter(root: &Json, rows: &mut Vec<Json>) {
    if rows.len() >= MAX_ROWS {
        return;
    }
    let Some(data) = root.get("data").and_then(Json::as_object) else {
        return;
    };
    let Some(limit) = data
        .get("limit")
        .and_then(Json::as_f64)
        .filter(|n| n.is_finite() && *n > 0.0)
    else {
        return;
    };
    let Some(left) = data.get("limit_remaining").and_then(|v| valid(v, limit)) else {
        return;
    };
    let tag = match data.get("limit_reset") {
        None | Some(Json::Null) => "key_total",
        Some(v) => match v.as_str() {
            Some("daily") => "daily",
            Some("weekly") => "weekly",
            Some("monthly") => "monthly",
            _ => return,
        },
    };
    let ratio = left / limit;
    if (0.0..=1.0).contains(&ratio) {
        rows.extend(percentage(tag, ratio * 100., &Json::Null));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gemini_parses_and_rejects() {
        let mut rows = Vec::new();
        let long = format!("gemini-{}", "a".repeat(54));
        gemini(
            &json!({"buckets":[
                {"modelId":"gemini-2.5-flash","remainingFraction":1},
                {"modelId":"gemini-2.5-lite","remainingFraction":0.5,"remainingAmount":"99","tokenType":"REQUESTS"},
                {"modelId":"gemini-2.5-pro","remainingAmount":"42","tokenType":"INPUT_TOKENS","resetTime":"2026-03-01T04:05:06Z"},
                {"modelId":"gemini-2.5-pro","remainingAmount":0,"tokenType":"OUTPUT_TOKENS"},
                {"modelId":"gemini-2.5-pro","remainingFraction":1.2,"remainingAmount":"10"},
                {"modelId":"gemini-2.5-pro","remainingFraction":-0.1},
                {"modelId":"gemini-2.5-pro","remainingFraction":"0.5","remainingAmount":"10"},
                {"modelId":"gemini-2.5-pro","remainingFraction":0.5,"tokenType":"OTHER"},
                {"modelId":"gemini-2.5-pro","remainingFraction":0.5,"disabled":true},
                {"modelId":"other-model","remainingFraction":0.5},{"modelId":"gemini-","remainingFraction":0.5},
                {"modelId":long,"remainingFraction":0.5},{"modelId":"gemini-2.5-pro","remainingAmount":"-3"}
            ]}),
            &mut rows,
        );
        gemini(
            &json!({"buckets": vec![json!({"modelId":"gemini-2.5-flash","remainingFraction":1}); 65]}),
            &mut rows,
        );
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0],
            percentage("gemini-2.5-flash", 100.0, &Json::Null).unwrap()
        );
        assert_eq!(
            rows[1],
            percentage("gemini-2.5-lite", 50.0, &Json::Null).unwrap()
        );
        assert_eq!(
            rows[2],
            json!({"bucket":"gemini-2.5-pro (вход)","remainingCount":42,"reset":"2026-03-01T04:05:06Z"})
        );
        assert_eq!(rows[2].as_object().unwrap().len(), 3);
        assert_eq!(
            rows[3],
            json!({"bucket":"gemini-2.5-pro (выход)","remainingCount":0,"reset":null})
        );
    }
    #[test]
    fn openrouter_parses_and_rejects() {
        let mut rows = Vec::new();
        for g in [
            json!({"data":{"limit":10.0,"limit_remaining":2.5,"usage":99.0,"limit_reset":"daily","label":"x"}}),
            json!({"data":{"limit":10.0,"limit_remaining":0.0,"limit_reset":"weekly"}}),
            json!({"data":{"limit":10.0,"limit_remaining":5.0,"limit_reset":"monthly"}}),
            json!({"data":{"limit":10.0,"limit_remaining":5.0,"limit_reset":null,"usage":1.0}}),
        ] {
            openrouter(&g, &mut rows);
        }
        for b in [
            json!({"data":{"limit":0.0,"limit_remaining":0.0}}),
            json!({"data":{"limit":10.0,"limit_remaining":10.5}}),
            json!({"data":{"limit":10.0,"limit_remaining":-1.0}}),
            json!({"data":{"limit":10.0,"usage":2.0}}),
            json!({"data":{"limit":10.0,"limit_remaining":5.0,"limit_reset":"hourly"}}),
        ] {
            openrouter(&b, &mut rows);
        }
        assert_eq!(
            rows,
            vec![
                percentage("daily", 25., &Json::Null).unwrap(),
                percentage("weekly", 0.0, &Json::Null).unwrap(),
                percentage("monthly", 50., &Json::Null).unwrap(),
                percentage("key_total", 50., &Json::Null).unwrap()
            ]
        );
    }
}
