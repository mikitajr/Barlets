//! Local AI client discovery and parsing quota snapshots.
//! No external commands, HTTP, credentials or session files. Everything except quotas is discarded.
mod extra;
use serde_json::{Value as Json, json};
use std::{env, path::PathBuf};

type Result<T> = std::result::Result<T, &'static str>;
const MAX_ROWS: usize = 64;

const CLIENTS: &[(&str, &[&str])] = &[
    ("Codex", &["codex"]),
    ("Antigravity", &["agy", "antigravity"]),
    ("Claude Code", &["claude"]),
    ("Grok Build", &["grok"]),
    ("DeepSeek", &["deepseek"]),
    ("Kimi Code", &["kimi", "kimi-code"]),
    ("Gemini CLI", &["gemini"]),
    ("GitHub Copilot", &["copilot"]),
    ("Cursor", &["cursor", "cursor-agent"]),
    ("OpenCode", &["opencode"]),
    ("Qwen Code", &["qwen"]),
    ("Windsurf", &["windsurf"]),
    ("Ollama", &["ollama"]),
    ("LM Studio", &["lms"]),
    ("Zed", &["zed"]),
    ("Aider", &["aider"]),
];

fn found(dirs: &[PathBuf], names: &[&str]) -> bool {
    names.iter().any(|name| {
        dirs.iter().any(|dir| {
            ["exe", "cmd", "bat", "ps1"]
                .iter()
                .any(|ext| dir.join(format!("{name}.{ext}")).is_file())
        })
    })
}

// An orchestration host puts its own versioned agents on the child process PATH.
// Those binaries are not evidence of a separate client or a connected account.
fn standalone_dir(path: &std::path::Path) -> bool {
    if !path.is_absolute() || path.as_os_str().to_string_lossy().starts_with(r"\\") {
        return false;
    }
    let mut previous_is_host = false;
    for name in path.iter() {
        let name = name.to_string_lossy();
        if previous_is_host && name.eq_ignore_ascii_case("agent-runtimes") {
            return false;
        }
        previous_is_host = name.eq_ignore_ascii_case("orca");
    }
    true
}

/// Discovery may report a shortcut name. Launches require a known executable
/// in a conventional local install directory. No executable is selected from PATH.
pub fn executable(provider: &str) -> Option<PathBuf> {
    let mut paths = Vec::new();
    let mut candidate = |var: &str, tail: &str| {
        if let Some(base) = env::var_os(var) {
            let path = PathBuf::from(base).join(tail);
            if standalone_dir(&path) {
                paths.push(path);
            }
        }
    };
    match provider {
        "codex" => {
            let vendor = "npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc";
            for sub in ["bin", "codex"] {
                candidate("APPDATA", &format!("{vendor}/{sub}/codex.exe"));
            }
            candidate("USERPROFILE", ".local/bin/codex.exe");
            candidate("LOCALAPPDATA", "Programs/OpenAI/Codex/bin/codex.exe");
        }
        "antigravity" => candidate("LOCALAPPDATA", "agy/bin/agy.exe"),
        _ => return None,
    }
    paths.into_iter().find(|p| p.is_file())
}
/// The first-party client chooses its own current profile. If Windows also
/// has its standard local home, allow a second independent read there. No
/// directory traversal, credential-file checks or client settings changes.
pub fn alternate_codex_home() -> Option<PathBuf> {
    let current = PathBuf::from(env::var_os("CODEX_HOME")?);
    let default = PathBuf::from(env::var_os("USERPROFILE")?).join(".codex");
    secondary_home(&current, default)
}

fn secondary_home(current: &std::path::Path, default: PathBuf) -> Option<PathBuf> {
    let same = current
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
        == default.to_string_lossy().to_lowercase();
    if !current.is_absolute() || same || !crate::download::folder::local_directory(&default) {
        return None;
    }
    ["config.toml", "version.json"]
        .iter()
        .any(|marker| {
            default
                .join(marker)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
        })
        .then_some(default)
}

#[test]
fn only_an_existing_and_distinct_default_is_an_automatic_second_source() {
    use std::path::Path;
    let parent = std::env::temp_dir().join(format!("barlets-alt-{}", std::process::id()));
    let default = parent.join(".codex");
    let selected = parent.join("current");
    assert_eq!(secondary_home(&selected, default.clone()), None);
    std::fs::create_dir_all(&default).unwrap();
    assert_eq!(secondary_home(&selected, default.clone()), None);
    let marker = default.join("version.json");
    std::fs::write(&marker, []).unwrap();
    for path in [
        Path::new(""),
        Path::new("relative"),
        &default,
        &parent.join(".CODEX/"),
    ] {
        assert_eq!(secondary_home(path, default.clone()), None);
    }
    assert_eq!(
        secondary_home(&selected, default.clone()),
        Some(default.clone())
    );
    std::fs::remove_file(marker).unwrap();
    std::fs::remove_dir(default).unwrap();
    std::fs::remove_dir(parent).unwrap();
}

pub fn automatic() -> [bool; 2] {
    ["codex", "antigravity"].map(|id| executable(id).is_some())
}

pub fn detect() -> Vec<&'static str> {
    let mut found_apps = Vec::new();
    // Ignore relative paths, the current directory and network shares. A matching name is a
    // hint for the user, never authority to run an executable.
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|path| standalone_dir(path))
        .collect();
    if let Some(home) = env::var_os("USERPROFILE") {
        let bin = PathBuf::from(home).join(".local/bin");
        if standalone_dir(&bin) {
            dirs.push(bin)
        }
    }
    dirs.sort_unstable();
    dirs.dedup();
    let supported = automatic();
    for (i, &(client, bins)) in CLIENTS.iter().enumerate() {
        if supported.get(i) == Some(&true) || found(&dirs, bins) {
            found_apps.push(client);
        }
    }
    found_apps
}

// Limit free-form display text to short labels. Reject control characters.
fn label(value: &Json) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
}

// Missing reset times are legitimate. An invalid one must never produce a
// reading that stays active after the real window has expired.
fn reset(value: &Json) -> Option<Json> {
    if !value.is_null() {
        if value.as_str().is_some_and(|s| s.len() > 40) {
            return None;
        }
        crate::quota::timestamp(value)?;
    }
    Some(value.clone())
}

fn valid(value: &Json, maximum: f64) -> Option<f64> {
    value.as_f64().filter(|v| (0.0..=maximum).contains(v))
}

fn percentage(tag: &str, left: f64, when: &Json) -> Option<Json> {
    // Let the display format the raw reading. Rounding here can fabricate
    // zero or full quota at the ends of the scale.
    Some(json!({"bucket":tag,"remainingPercent":left,"reset":reset(when)?}))
}

fn codex(root: &Json, rows: &mut Vec<Json>) {
    if !root["error"].is_null() {
        return;
    }
    let source = root
        .get("result")
        .or_else(|| root.get("params"))
        .unwrap_or(root);
    let mut add = |id: &str, limits: &Json| {
        for key in ["primary", "secondary"] {
            if rows.len() > MAX_ROWS {
                return;
            }
            let item = &limits[key];
            if let Some(used) = valid(&item["usedPercent"], 100.0)
                && let Some(mut row) =
                    percentage(&format!("{id}/{key}"), 100.0 - used, &item["resetsAt"])
            {
                if let Some(minutes) = item["windowDurationMins"].as_u64().filter(|n| *n > 0) {
                    row["minutes"] = json!(minutes);
                }
                rows.push(row);
            }
        }
    };
    if let Some(map) = source["rateLimitsByLimitId"]
        .as_object()
        .filter(|m| !m.is_empty())
    {
        for (id, limits) in map {
            if id.len() <= 96 && !id.is_empty() && !id.chars().any(char::is_control) {
                add(id, limits);
            }
        }
    } else {
        let limits = &source["rateLimits"];
        add(label(&limits["limitId"]).unwrap_or("codex"), limits);
    }
}

fn agy_bucket(id: &str, b: &Json, now: i64) -> Option<Json> {
    if b["disabled"] == true || id.is_empty() || id.len() > 128 || id.chars().any(char::is_control)
    {
        return None;
    }
    // The absolute instant wins even if a rounded countdown also arrived.
    let relative;
    let mut when = &b["reset_time"];
    if when.is_null() && !b["reset_in_seconds"].is_null() {
        let seconds = b["reset_in_seconds"].as_i64().filter(|n| *n >= 0)?;
        let end = now.checked_add(seconds)?;
        if !(1..253402300800).contains(&end) {
            return None;
        }
        relative = json!(end);
        when = &relative;
    }
    if let Some(left) = valid(&b["remaining_fraction"], 1.0) {
        percentage(id, left * 100.0, when)
    } else {
        let n = b["remaining_amount"].as_u64()?;
        Some(json!({"bucket":id,"remainingCount":n,"reset":reset(when)?}))
    }
}

fn antigravity(root: &Json, rows: &mut Vec<Json>, now: i64) {
    // Either an existing statusLine hook or a one-shot 'agy usage --json' response.
    let ok = root["status"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("success") || s.eq_ignore_ascii_case("ok"));
    if (ok || root["status"].is_null())
        && let Some(map) = root["quota"].as_object()
    {
        rows.extend(
            map.iter()
                .filter_map(|(id, b)| agy_bucket(id, b, now))
                .take(MAX_ROWS + 1),
        );
    } else if ok && let Some(groups) = root["command"]["data"]["groups"].as_array() {
        for group in groups {
            if let Some(buckets) = group["buckets"].as_array() {
                for b in buckets {
                    if let Some(id) = label(&b["id"])
                        && let Some(row) = agy_bucket(id, b, now)
                    {
                        rows.push(row);
                        if rows.len() > MAX_ROWS {
                            return;
                        }
                    }
                }
            }
        }
    }
}

pub fn parse(provider: &str, root: &Json) -> Result<Vec<Json>> {
    parse_at(provider, root, chrono::Utc::now().timestamp())
}

pub(crate) fn parse_at(provider: &str, root: &Json, now: i64) -> Result<Vec<Json>> {
    let mut rows = Vec::new();
    match provider {
        "codex" => codex(root, &mut rows),
        "antigravity" => antigravity(root, &mut rows, now),
        "claude" => {
            for tag in ["five_hour", "seven_day"] {
                let v = &root["rate_limits"][tag];
                if let Some(used) = valid(&v["used_percentage"], 100.0) {
                    rows.extend(percentage(tag, 100.0 - used, &v["resets_at"]));
                }
            }
            // Claude gateway reports overages above 100%. The optional USD
            // figures are estimates refreshed independently of this percentage.
            let spend = &root["rate_limits"]["spend_limit"];
            if let Some(used) = valid(&spend["used_percentage"], f64::MAX)
                && let Some(mut row) =
                    percentage("spend_limit", (100. - used).max(0.), &spend["resets_at"])
            {
                if let Some(period @ ("daily" | "weekly" | "monthly")) = spend["period"].as_str() {
                    row["period"] = json!(period);
                }
                rows.push(row);
            }
        }
        "grok" => {
            if root["status"] == "ok"
                && let Some(used) = valid(&root["usedPercent"], 100.0)
            {
                rows.extend(percentage(
                    label(&root["period"]).unwrap_or("plan"),
                    100.0 - used,
                    &root["resetsAt"],
                ));
            }
        }
        "kimi" => {
            if root["code"] == 0 && root["data"]["kind"] == "ok" {
                let usages = &root["data"]["quota"]["usages"];
                for tag in ["limit5h", "limit7d", "monthTotal", "monthCode"] {
                    if let Some(used) = valid(&usages[tag]["usedRatio"], 1.0) {
                        rows.extend(percentage(
                            tag,
                            100.0 - 100.0 * used,
                            &usages[tag]["resetAt"],
                        ));
                    }
                }
            }
        }
        "deepseek" => {
            if let Some(balances) = root["balance_infos"].as_array() {
                for entry in balances {
                    let Some(currency @ ("CNY" | "USD")) = label(&entry["currency"]) else {
                        continue;
                    };
                    let Some(total) = label(&entry["total_balance"]) else {
                        continue;
                    };
                    if total.len() <= 32 && total.parse::<f64>().is_ok_and(f64::is_finite) {
                        // This is a currency balance, not a subscription percentage.
                        rows.push(json!({"currency":currency,"balance":total}));
                        if rows.len() > MAX_ROWS {
                            break;
                        }
                    }
                }
            }
        }
        "gemini" => extra::gemini(root, &mut rows),
        "openrouter" => extra::openrouter(root, &mut rows),
        _ => {
            return Err(
                "Expected codex, antigravity, claude, grok, kimi, deepseek, gemini or openrouter for --stdin",
            );
        }
    }
    if rows.len() > MAX_ROWS {
        return Err("Too many rate limits");
    }
    if rows.is_empty() {
        return Err("No usable quota or balance in this snapshot");
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn too_many_readings_are_rejected_before_publication() {
        let bucket = json!({"id":"model","remaining_fraction":0.5});
        let agy =
            json!({"status":"ok","command":{"data":{"groups":[{"buckets":vec![bucket;65]}]}}});
        assert!(parse("antigravity", &agy).is_err());
        let balance = json!({"currency":"USD","total_balance":"0.00"});
        assert!(parse("deepseek", &json!({"balance_infos":vec![balance;65]})).is_err());
        let limits = (0..65)
            .map(|i| (format!("model-{i}"), json!({"primary":{"usedPercent":55}})))
            .collect::<serde_json::Map<_, _>>();
        assert!(parse("codex", &json!({"rateLimitsByLimitId":limits})).is_err());
    }

    #[test]
    fn failed_replies_do_not_publish_embedded_quota_fields() {
        assert!(
            parse(
                "antigravity",
                &json!({"status":"error","quota":{"daily":{"remaining_fraction":1.0}}})
            )
            .is_err()
        );
        assert!(
            parse(
                "codex",
                &json!({"error":{"code":-1},"result":{"rateLimits":{"primary":{"usedPercent":12}}}})
            )
            .is_err()
        );
    }

    #[test]
    fn codex_uses_dynamic_windows_without_double_counting() {
        let one = json!({"primary":{"usedPercent":35,"resetsAt":1700000000,"windowDurationMins":10080},"secondary":null});
        let rows = parse(
            "codex",
            &json!({"result":{"rateLimits":one,"rateLimitsByLimitId":{"codex":one}}}),
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["remainingPercent"], 65.0);
        assert_eq!(rows[0]["minutes"], 10080);
        let notice = json!({"params":{"rateLimits":{"secondary":{"usedPercent":100}}}});
        assert_eq!(parse("codex", &notice).unwrap()[0]["remainingPercent"], 0.0);
    }
    #[test]
    fn agy_164_reports_uppercase_status_and_may_disable_buckets() {
        let snapshot = json!({"status":"SUCCESS","command":{"data":{"groups":[{"buckets":[
            {"id":"model-1","remaining_fraction":0.0,"reset_time":"2026-12-30T00:00:00Z"},
            {"id":"model-2","remaining_fraction":0.75,"disabled":true}
        ]}]}}});
        let rows = parse("antigravity", &snapshot).unwrap();
        assert_eq!(
            rows,
            vec![json!({"bucket":"model-1","remainingPercent":0.0,"reset":"2026-12-30T00:00:00Z"})]
        );
    }

    #[test]
    fn agy_distinguishes_fraction_and_count() {
        let j = json!({"quota":{"daily":{"remaining_fraction":0.82},"bonus":{"remaining_amount":33},"off":{"disabled":true,"remaining_fraction":1.0}}});
        let rows = parse("antigravity", &j).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|r| r["remainingPercent"] == 82.0));
        assert!(rows.iter().any(|r| r["remainingCount"] == 33));
        let j = json!({"status":"success","command":{"data":{"groups":[{"buckets":[{"id":"a","remaining_fraction":0.215}]}]}}});
        assert_eq!(
            parse("antigravity", &j).unwrap()[0]["remainingPercent"],
            21.5
        );
    }
    #[test]
    fn claude_ignores_context_and_other_private_fields() {
        let j = json!({"session_id":"discard","context_window":{"used_percentage":45},"rate_limits":{"seven_day":{"used_percentage":25.5,"resets_at":1700000000}}});
        assert_eq!(
            parse("claude", &j).unwrap(),
            vec![json!({"bucket":"seven_day","remainingPercent":74.5,"reset":1700000000})]
        );
        assert!(parse("claude", &json!({"context_window":{"used_percentage":99}})).is_err());
    }
    #[test]
    fn grok_must_report_success() {
        assert!(parse("grok", &json!({"status":"error","usedPercent":0})).is_err());
        let j = json!({"status":"ok","period":"weekly","usedPercent":42.5,"resetsAt":"2026-12-31T12:00:00Z"});
        assert_eq!(parse("grok", &j).unwrap()[0]["remainingPercent"], 57.5);
    }
    #[test]
    fn kimi_distinguishes_monthly_and_rolling() {
        let j = json!({"code":0,"data":{"kind":"ok","quota":{"usages":{"limit5h":{"usedRatio":0.6},"monthTotal":{"usedRatio":0.87}}}}});
        let rows = parse("kimi", &j).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["remainingPercent"], 40.0);
        assert_eq!(rows[1]["remainingPercent"], 13.0);
    }
    #[test]
    fn deepseek_has_currency_and_no_percentage() {
        let j = json!({"is_available":false,"balance_infos":[{"currency":"CNY","total_balance":"0.00"}]});
        assert_eq!(
            parse("deepseek", &j).unwrap(),
            vec![json!({"currency":"CNY","balance":"0.00"})]
        );
    }
    #[test]
    fn unknown_and_invalid_are_never_zero() {
        for p in [
            "claude",
            "antigravity",
            "grok",
            "kimi",
            "deepseek",
            "codex",
            "unknown",
        ] {
            assert!(parse(p, &json!({})).is_err());
        }
        assert!(parse("grok", &json!({"status":"ok","usedPercent":-1})).is_err());
        assert!(
            parse(
                "antigravity",
                &json!({"quota":{"bad":{"remaining_fraction":80}}})
            )
            .is_err()
        );
    }
}

#[test]
fn discovery_ignores_runtimes_bundled_in_a_host_application() {
    assert!(!standalone_dir(std::path::Path::new(
        r"C:\Apps\Orca\agent-runtimes\claude\2.1.358"
    )));
    assert!(!standalone_dir(std::path::Path::new(
        r"C:\Users\demo\AppData\Roaming\orca\agent-runtimes\codex\6"
    )));
    assert!(standalone_dir(std::path::Path::new(
        r"C:\Users\demo\.local\bin"
    )));
    assert!(standalone_dir(std::path::Path::new(
        r"C:\Tools\OrcaTools\bin"
    )));
    assert!(!standalone_dir(std::path::Path::new(r"\\nas\share\bin")));
    assert!(!standalone_dir(std::path::Path::new("tools")));
}
