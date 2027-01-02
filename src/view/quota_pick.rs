use super::{Priority, Quota, Snapshot};
use std::cmp::Ordering;

pub(super) fn period_rank(row: &Quota) -> u8 {
    match row.label.as_str() {
        "5 часов" | "gemini-5h" => 0,
        "3p-5h" => 1,
        "Неделя" | "gemini-weekly" => 2,
        "3p-weekly" => 3,
        _ => 4,
    }
}

// Keep the first minimum on ties, matching the popup's stable period order.
// The strip checks capture freshness separately from individual reset times.
pub(super) fn badge(snapshot: &Snapshot, priority: Priority, now: i64) -> Option<&Quota> {
    let available = snapshot
        .rows
        .iter()
        .filter(|row| row.reset.is_none_or(|t| t > now));
    match priority {
        Priority::Short => available.min_by_key(|row| period_rank(row)),
        Priority::Weekly => available.min_by_key(|row| {
            let weekly = row.label.contains("Неделя") || row.label.ends_with("-weekly");
            (!weekly, period_rank(row))
        }),
        Priority::Lowest => available.min_by(|a, b| {
            let value = match (a.percent, b.percent) {
                (Some(a), Some(b)) => a.total_cmp(&b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            };
            value.then_with(|| period_rank(a).cmp(&period_rank(b)))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Priority, Quota, Snapshot, Ui};

    // Keep an independent copy of the previous stable sort as a reference.
    fn sorted_badge(rows: &[Quota], priority: Priority, now: i64) -> Option<&Quota> {
        let mut rows: Vec<_> = rows.iter().collect();
        rows.sort_by_key(|row| match row.label.as_str() {
            "5 часов" | "gemini-5h" => 0,
            "3p-5h" => 1,
            "Неделя" | "gemini-weekly" => 2,
            "3p-weekly" => 3,
            _ => 4,
        });
        let mut available = rows.into_iter().filter(|q| q.reset.is_none_or(|t| t > now));
        let first = available.clone().next();
        match priority {
            Priority::Short => first,
            Priority::Weekly => available
                .find(|q| q.label.contains("Неделя") || q.label.ends_with("-weekly"))
                .or(first),
            Priority::Lowest => available
                .filter(|q| q.percent.is_some())
                .min_by(|a, b| a.percent.unwrap().total_cmp(&b.percent.unwrap()))
                .or(first),
        }
    }

    fn snapshot(id: &str) -> Snapshot {
        Snapshot {
            profile: None,
            provider: id.into(),
            captured: 1,
            rows: Vec::new(),
        }
    }

    #[test]
    fn badge_matches_stable_sort_for_ties_resets_and_fallbacks() {
        const NOW: i64 = 5000;
        let samples = [
            ("5 часов", Some(42.), None),
            ("gemini-5h", None, None),
            ("3p-5h", Some(50.), None),
            ("Неделя", Some(42.), Some(NOW + 1)),
            ("gemini-weekly", Some(0.), Some(NOW)),
            ("3p-weekly", Some(0.), None),
            ("Неделя (расходы)", None, None),
            ("Сутки", Some(0.), Some(NOW - 1)),
            ("Лимит", Some(-0.), None),
            ("Баланс API", None, None),
        ]
        .map(|(label, percent, reset)| Quota {
            label: label.into(),
            percent,
            amount: percent.is_none().then(|| "$8".into()),
            reset,
        });
        let mut ui = Ui::default();
        assert!(ui.badge(0, NOW).is_none());
        ui.data.push(snapshot("codex"));
        assert!(ui.badge(0, NOW).is_none());
        for a in &samples {
            for b in &samples {
                for c in &samples {
                    ui.data[0].rows = vec![a.clone(), b.clone(), c.clone()];
                    let rows = &ui.data[0].rows;
                    for priority in [Priority::Short, Priority::Weekly, Priority::Lowest] {
                        ui.cfg.priority = priority;
                        assert_eq!(
                            ui.badge(0, NOW).map(std::ptr::from_ref),
                            sorted_badge(rows, priority, NOW).map(std::ptr::from_ref),
                            "{priority:?} {rows:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn discovery_and_strip_preserve_catalog_order_and_distinct_visibility_rules() {
        let mut ui = Ui::default();
        assert_eq!(ui.provider_pages(), 1);
        ui.clients = vec!["Kimi Code", "Grok Build", "Cursor", "Codex"];
        assert_eq!(ui.providers(), [0, 3, 4]);
        assert!(ui.visible_providers().next().is_none());
        ui.data = ["zed", "kimi", "unknown", "claude", "kimi"]
            .map(snapshot)
            .into();
        ui.cfg.toggle_provider("claude");
        assert_eq!(ui.providers(), [0, 2, 3, 4, 12]);
        assert_eq!(ui.provider_pages(), 1);
        ui.clients.push("Antigravity");
        assert_eq!(ui.provider_pages(), 2);
        assert_eq!(ui.visible_providers().collect::<Vec<_>>(), [4, 12]);
        assert!(std::ptr::eq(ui.snapshot(4).unwrap(), &ui.data[1]));
    }
}
