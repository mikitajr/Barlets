//! One-shot quota bridge. The UI never runs a shell or passes sensitive fields in arguments.
#[path = "barlets-feed/profile.rs"]
mod profile;
use barlets::{
    quota::Snapshot,
    sources,
    storage::{self, wide},
};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
    UI::WindowsAndMessaging::*,
};
type Result<T> = std::result::Result<T, &'static str>;

fn request_codex(mut input: impl Write, output: impl Read) -> Result<Value> {
    let hello = json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"barlets","version":env!("CARGO_PKG_VERSION")}}});
    writeln!(input, "{hello}").map_err(|_| "Cannot initialize Codex")?;
    let mut reader = BufReader::new(output).take(storage::LIMIT);
    let mut line = Vec::new();
    let mut initialized = false;
    for _ in 0..64 {
        line.clear();
        if reader
            .read_until(b'\n', &mut line)
            .map_err(|_| "Cannot read Codex response")?
            == 0
        {
            break;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        // Server requests use their own IDs. Ignore them and notifications
        // even when an ID coincides with our pending client request.
        if v.get("method").is_some() || v["id"] != if initialized { 2 } else { 1 } {
            continue;
        }
        if !v["error"].is_null() || !v["result"].is_object() {
            return Err(if initialized {
                "Codex rate limit request failed"
            } else {
                "Codex initialization failed"
            });
        }
        if initialized {
            return Ok(v);
        }
        writeln!(input, "{}", json!({"method":"initialized"}))
            .map_err(|_| "Cannot finish initialization")?;
        writeln!(
            input,
            "{}",
            json!({"method":"account/rateLimits/read","id":2})
        )
        .map_err(|_| "Cannot request limits")?;
        initialized = true;
    }
    Err("Codex did not return rate limits")
}
fn refresh(provider: &str, profile: bool) -> Result<Value> {
    let mut cmd = Command::new(
        sources::executable(provider).ok_or("Supported local client executable not found")?,
    );
    match provider {
        "codex" => cmd.args(["app-server", "--listen", "stdio://"]),
        "antigravity" => cmd.args(["usage", "--json"]),
        _ => return Err("Only codex and antigravity have a supported command"),
    };
    let mut watch = profile.then(profile::Profile::new);
    let mut child = cmd
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Client did not start")?;
    let input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let codex = provider == "codex";
    let (send, recv) = mpsc::channel();
    let reader = std::thread::Builder::new().spawn(move || {
        let reply = if codex {
            request_codex(input, output)
        } else {
            drop(input);
            storage::bounded(output)
                .map_err(|_| "Invalid usage output")
                .and_then(|b| serde_json::from_slice(&b).map_err(|_| "Invalid quota JSON"))
        };
        let _ = send.send(reply);
    });
    if reader.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Cannot start response reader");
    }
    let deadline = Instant::now() + Duration::from_secs(25);
    let outcome = loop {
        let mut timeout = deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            break Err("Client timed out");
        }
        if let Some(stats) = watch.as_mut() {
            stats.sample(&child);
            timeout = timeout.min(Duration::from_millis(12));
        }
        match recv.recv_timeout(timeout) {
            Ok(reply) => break reply,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break Err("Client closed the response pipe");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
        }
    };
    // Closing stdin lets the server exit. Block on our child once during
    // ordinary refreshes. Only explicit profiling needs periodic samples.
    let end = deadline.min(Instant::now() + Duration::from_millis(600));
    let success = loop {
        let mut ms = end.saturating_duration_since(Instant::now()).as_millis() as u32;
        if let Some(stats) = watch.as_mut() {
            stats.sample(&child);
            ms = ms.min(12);
        }
        // SAFETY: child owns this process handle for the entire wait.
        match unsafe { WaitForSingleObject(child.as_raw_handle(), ms) } {
            WAIT_OBJECT_0 => break child.wait().ok().map(|status| status.success()),
            WAIT_TIMEOUT if watch.is_some() && ms > 0 => continue,
            _ => {
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
                break None;
            }
        }
    };
    checked_outcome(codex, success, outcome)
}

fn checked_outcome(codex: bool, success: Option<bool>, outcome: Result<Value>) -> Result<Value> {
    // An app-server response completes the RPC. The one-shot usage command
    // can still report failure after writing JSON, or hang during shutdown.
    let value = outcome?;
    match success {
        _ if codex => Ok(value),
        Some(true) => Ok(value),
        Some(false) => Err("Client exited unsuccessfully"),
        None => Err("Client did not exit"),
    }
}

fn decode(bytes: &[u8], status: bool) -> Result<Value> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if !status {
        return serde_json::from_slice(bytes).map_err(|_| "Invalid JSON");
    }
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return Err("Expected status line JSON object");
    }
    // Serde skips unrelated session fields without allocating a Value tree
    // for them on every redraw.
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct StatusLine {
        rate_limits: Value,
        quota: Value,
        status: Value,
        command: Value,
    }
    let fields: StatusLine = serde_json::from_slice(bytes).map_err(|_| "Invalid JSON")?;
    let mut root = Value::Object(Default::default());
    for (name, value) in [
        ("rate_limits", fields.rate_limits),
        ("quota", fields.quota),
        ("status", fields.status),
        ("command", fields.command),
    ] {
        if !value.is_null() {
            root[name] = value;
        }
    }
    Ok(root)
}
fn print_line(snapshot: &Snapshot, now: i64) {
    // Avoid terminal control sequences or additional client data in custom status lines.
    let mut line = barlets::quota::title(&snapshot.provider).to_string();
    for q in snapshot.rows.iter().take(6) {
        let period = match q.label.as_str() {
            "5 часов" => "5 ч",
            "Неделя" => "7 д",
            "Расходы" => "Расходы",
            "Сутки (расходы)" => "Расходы 1 д",
            "Неделя (расходы)" => "Расходы 7 д",
            "Месяц (расходы)" => "Расходы за месяц",
            "gemini-5h" => "Gemini 5 ч",
            "gemini-weekly" => "Gemini 7 д",
            "3p-weekly" => "Claude/GPT 7 д",
            _ => "Лимит",
        };
        line.push_str(&format!("  {period} {}", q.value(now)));
    }
    println!("{line}");
}
fn recent_unchanged(previous: &Snapshot, current: &Snapshot) -> bool {
    (0..60).contains(&current.captured.saturating_sub(previous.captured))
        && previous.rows.len() == current.rows.len()
        && previous.rows.iter().zip(&current.rows).all(|(old, new)| {
            old.label == new.label
                && old.amount == new.amount
                && old.reset == new.reset
                && match (old.percent, new.percent) {
                    // JSON decoding can shift the least significant bit of a
                    // fraction. Keep empty and full readings exact.
                    (Some(a), Some(b)) if a > 0. && b > 0. && a < 100. && b < 100. => {
                        a.to_bits().abs_diff(b.to_bits()) <= 1
                    }
                    (a, b) => a == b,
                }
        })
}
fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--devices"] {
        use barlets::devices::{Peripheral, poll_devices};
        let now = chrono::Utc::now().timestamp();
        let mut book = storage::devices(now);
        let samples = poll_devices([true; 3]);
        book.observe(samples, now);
        storage::save("devices", &book.history()).map_err(|_| "Cannot save device status")?;
        for (item, sample) in Peripheral::ALL.iter().zip(samples) {
            if book.0[*item as usize].present() {
                println!("{}: {sample:?}", sample.label(*item));
            }
        }
        return Ok(());
    }
    if args == ["--detect"] {
        for client in sources::detect() {
            println!("{client}")
        }
        return Ok(());
    }
    let [mode, provider] = args.as_slice() else {
        return Err(
            "barlets-feed --devices | --detect | --stdin PROVIDER | --snapshot PROVIDER | --refresh codex|antigravity | --profile codex|antigravity | --statusline claude|antigravity",
        );
    };
    let status = mode == "--statusline";
    if status && !matches!(provider.as_str(), "claude" | "antigravity") {
        return Err("Expected claude or antigravity for --statusline");
    }
    let raw = match mode.as_str() {
        "--stdin" | "--snapshot" | "--statusline" => decode(
            &storage::bounded(io::stdin().lock()).map_err(|_| "Invalid input size")?,
            status,
        )?,
        "--refresh" | "--profile" => refresh(provider, mode == "--profile")?,
        _ => return Err("Expected --refresh, --profile, --statusline, --stdin or --snapshot"),
    };
    let now = chrono::Utc::now().timestamp();
    let import = if mode == "--snapshot" {
        Snapshot::from_windows(provider, &raw, now)
    } else {
        Snapshot::from_json(provider, &raw, now)
    };
    let snapshot = match import {
        Ok(value) => value,
        // Missing quotas at startup are normal for a custom status line.
        Err("No usable quota or balance in this snapshot") if status => return Ok(()),
        Err(e) => return Err(e),
    };
    if mode == "--profile" {
        return Ok(());
    }
    if mode == "--snapshot"
        && storage::snapshot(provider).is_some_and(|s| s.captured > snapshot.captured)
    {
        return Err("A more recent snapshot is already available");
    }
    if status {
        print_line(&snapshot, now);
        // Clients may request redraws several times per second. Publish only new data or
        // a single heartbeat each minute, without keeping the bridge resident.
        if storage::snapshot(provider).is_some_and(|s| recent_unchanged(&s, &snapshot)) {
            return Ok(());
        }
    }
    storage::save(provider, &snapshot).map_err(|_| "Cannot save snapshot")?;
    // Notification carries no user data. The UI reopens only known, bounded cache files.
    unsafe {
        let hwnd = FindWindowW(wide(storage::CLASS).as_ptr(), std::ptr::null());
        let id = RegisterWindowMessageW(wide(storage::CHANGE).as_ptr());
        if !hwnd.is_null() && id != 0 {
            PostMessageW(hwnd, id, 0, 0);
        }
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redraw_dedup_survives_json_float_roundtrip_but_keeps_real_changes() {
        let data = json!({"quota":{"daily":{"remaining_fraction":0.0014}}});
        let mut current = Snapshot::from_json("antigravity", &data, 200).unwrap();
        let bytes = serde_json::to_vec(&current).unwrap();
        let mut previous: Snapshot = serde_json::from_slice(&bytes).unwrap();
        current.captured = 259;
        assert!(recent_unchanged(&previous, &current));
        current.captured = 260;
        assert!(!recent_unchanged(&previous, &current));
        current.captured = 259;
        current.rows[0].reset = Some(280);
        assert!(!recent_unchanged(&previous, &current));
        current.rows[0].reset = None;
        for (old, new) in [
            (0., f64::from_bits(1)),
            (100., f64::from_bits(100f64.to_bits() - 1)),
            (2., 2.001),
        ] {
            previous.rows[0].percent = Some(old);
            current.rows[0].percent = Some(new);
            assert!(!recent_unchanged(&previous, &current));
        }
    }

    #[test]
    fn one_shot_reply_requires_clean_exit_but_codex_only_requires_rpc_success() {
        let reply = Ok(json!({"status":"ok"}));
        assert_eq!(checked_outcome(false, Some(true), reply.clone()), reply);
        assert!(checked_outcome(false, Some(false), reply.clone()).is_err());
        assert!(checked_outcome(false, None, reply.clone()).is_err());
        assert_eq!(checked_outcome(true, None, reply.clone()), reply);
        assert_eq!(checked_outcome(true, None, Err("Timeout")), Err("Timeout"));
    }

    #[test]
    fn status_redraw_skips_unrelated_json_before_building_the_snapshot() {
        // Deserializing a Rust struct from a JSON array would interpret
        // positional items as if the client had named them rate_limits.
        assert!(decode(br#"[{"five_hour":{"used_percentage":35}}]"#, true).is_err());
        for data in [
            json!({"quota":{"daily":{"remaining_amount":20}}}),
            json!({"rate_limits":{"seven_day":{"used_percentage":35}}}),
            json!({"status":"error","quota":{"daily":{"remaining_amount":20}}}),
        ] {
            let mut input = data.clone();
            input["other"] = json!(vec!["discard"; 32]);
            let bytes = serde_json::to_vec(&input).unwrap();
            assert_eq!(decode(&bytes, true).unwrap(), data);
            assert_eq!(decode(&bytes, false).unwrap(), input);
        }
    }

    #[test]
    fn accepts_utf8_bom_in_windows_json_pipes() {
        for status in [true, false] {
            let data = decode(b"\xef\xbb\xbf{\"quota\":{}}", status).unwrap();
            assert_eq!(data, json!({"quota":{}}));
            assert!(decode(b"\xef\xbb\xbf{", status).is_err());
        }
    }

    #[test]
    fn codex_ignores_out_of_order_responses_duplicate_hello_and_unrelated_requests() {
        let replies = br#"{"id":2,"result":{"ignored":true}}
{"id":1,"result":{}}
{"id":1,"result":{}}
{"id":2,"method":"unrelated","params":{}}
{"method":"account/rateLimits/updated","params":{}}
{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":3}}}}
"#;
        let mut sent = Vec::new();
        let reply = request_codex(&mut sent, &replies[..]).unwrap();
        assert_eq!(reply["result"]["rateLimits"]["primary"]["usedPercent"], 3);
        let messages: Vec<Value> = serde_json::Deserializer::from_slice(&sent)
            .into_iter()
            .map(|v| v.unwrap())
            .collect();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["method"], "initialize");
        assert_eq!(messages[1]["method"], "initialized");
        assert_eq!(
            messages[2],
            json!({"id":2,"method":"account/rateLimits/read"})
        );
    }

    #[test]
    fn codex_rejects_error_and_malformed_replies() {
        for reply in [
            r#"{"id":2,"error":{"code":-1}}"#,
            r#"{"id":2,"result":null}"#,
            r#"{"id":2,"result":{},"error":{"code":-1}}"#,
        ] {
            let replies = format!("{{\"id\":1,\"result\":{{}}}}\n{reply}\n");
            assert!(request_codex(Vec::new(), replies.as_bytes()).is_err());
        }
    }
}
