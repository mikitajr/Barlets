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
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};
use windows_sys::Win32::{System::Threading::CREATE_NO_WINDOW, UI::WindowsAndMessaging::*};
type Result<T> = std::result::Result<T, &'static str>;

fn request_codex(mut input: impl Write, output: impl Read) -> Result<Value> {
    let hello = json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"barlets","version":env!("CARGO_PKG_VERSION")}}});
    writeln!(input, "{hello}").map_err(|_| "Cannot initialize Codex")?;
    let mut reader = BufReader::new(output).take(storage::LIMIT);
    for _ in 0..64 {
        let mut line = Vec::new();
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
        if v["id"] == 1 && v["result"].is_object() {
            writeln!(input, "{}", json!({"method":"initialized"}))
                .map_err(|_| "Cannot finish initialization")?;
            writeln!(
                input,
                "{}",
                json!({"method":"account/rateLimits/read","id":2})
            )
            .map_err(|_| "Cannot request limits")?;
        } else if v["id"] == 2 {
            return Ok(v);
        } else if v["id"] == 1 {
            return Err("Codex initialization failed");
        }
    }
    Err("Codex did not return rate limits")
}
fn refresh(provider: &str, profile: bool) -> Result<Value> {
    let mut cmd = match provider {
        "codex" => {
            let mut paths = Vec::new();
            if let Some(base) = std::env::var_os("APPDATA") {
                let npm=std::path::PathBuf::from(base).join("npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc");
                paths.push(npm.join("bin/codex.exe"));
                paths.push(npm.join("codex/codex.exe"));
            }
            if let Some(base) = std::env::var_os("USERPROFILE") {
                paths.push(std::path::PathBuf::from(base).join(".local/bin/codex.exe"));
            }
            let mut c = Command::new(
                paths
                    .into_iter()
                    .find(|p| p.is_absolute() && p.is_file())
                    .ok_or("Codex not found in supported install locations")?,
            );
            c.args(["app-server", "--listen", "stdio://"]);
            c
        }
        "antigravity" => {
            let path = storage::folder()
                .map_err(|_| "LOCALAPPDATA missing")?
                .with_file_name("agy")
                .join("bin/agy.exe");
            if !path.is_file() {
                return Err("Antigravity CLI not found");
            }
            let mut c = Command::new(path);
            c.args(["usage", "--json"]);
            c
        }
        _ => return Err("On-demand refresh is supported for codex and antigravity"),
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
    std::thread::spawn(move || {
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
    let deadline = std::time::Instant::now() + Duration::from_secs(25);
    let outcome = loop {
        let mut timeout = deadline.saturating_duration_since(std::time::Instant::now());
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
    // The stdin pipe closes when the reader completes. Only reap the short-lived child we own.
    for _ in 0..15 {
        if let Some(stats) = watch.as_mut() {
            stats.sample(&child);
        }
        if let Ok(Some(exit)) = child.try_wait() {
            if !codex && !exit.success() {
                return Err("Client exited unsuccessfully");
            }
            return outcome;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let _ = child.kill();
    let _ = child.wait();
    outcome
}
fn print_line(snapshot: &Snapshot, now: i64) {
    // Avoid terminal control sequences or additional client data in custom status lines.
    let mut line = barlets::quota::title(&snapshot.provider).to_string();
    for q in snapshot.rows.iter().take(6) {
        let period = match q.label.as_str() {
            "5 часов" => "5 ч",
            "Неделя" => "7 д",
            "Расходы" => "Расходы",
            "gemini-5h" => "Gemini 5 ч",
            "gemini-weekly" => "Gemini 7 д",
            "3p-weekly" => "Claude/GPT 7 д",
            _ => "Лимит",
        };
        line.push_str(&format!(" · {period} {}", q.value(now)));
    }
    println!("{line}");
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
            println!("{}: {sample:?}", item.label());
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
            "barlets-feed --devices | --detect | --stdin PROVIDER | --refresh codex|antigravity | --profile codex|antigravity | --statusline claude|antigravity",
        );
    };
    let status = mode == "--statusline";
    if status && !matches!(provider.as_str(), "claude" | "antigravity") {
        return Err("Expected claude or antigravity for --statusline");
    }
    let raw = match mode.as_str() {
        "--stdin" | "--statusline" => serde_json::from_slice(
            &storage::bounded(io::stdin().lock()).map_err(|_| "Invalid input size")?,
        )
        .map_err(|_| "Invalid JSON")?,
        "--refresh" | "--profile" => refresh(provider, mode == "--profile")?,
        _ => return Err("Expected --refresh or --stdin"),
    };
    let now = chrono::Utc::now().timestamp();
    let snapshot = match Snapshot::from_json(provider, &raw, now) {
        Ok(value) => value,
        // Missing quotas at startup are normal for a custom status line.
        Err("No usable quota or balance in this snapshot") if status => return Ok(()),
        Err(e) => return Err(e),
    };
    if mode == "--profile" {
        return Ok(());
    }
    if status {
        print_line(&snapshot, now);
        // Clients may request redraws several times per second. Publish only new data or
        // a single heartbeat each minute, without keeping the bridge resident.
        if storage::snapshot(provider).is_some_and(|s| {
            s.rows == snapshot.rows && (0..60).contains(&now.saturating_sub(s.captured))
        }) {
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
