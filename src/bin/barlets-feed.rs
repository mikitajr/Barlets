//! One-shot quota bridge. The UI never runs a shell or passes sensitive fields in arguments.
#[path = "barlets-feed/identity.rs"]
mod identity;
#[path = "barlets-feed/profile.rs"]
mod profile;
use barlets::{
    quota::{Profile, Snapshot},
    sources,
    storage::{self, Publication, wide},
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

type Reading = (Value, Option<Profile>);
#[cfg(test)]
fn request_codex(input: impl Write, output: impl Read, salt: &[u8; 32]) -> Result<Reading> {
    query_codex(input, output, salt, None)?.ok_or("Missing Codex reading")
}

fn query_codex(
    mut input: impl Write,
    output: impl Read,
    salt: &[u8; 32],
    hint: Option<&str>,
) -> Result<Option<Reading>> {
    let hello = json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"barlets","version":env!("CARGO_PKG_VERSION")}}});
    writeln!(input, "{hello}").map_err(|_| "Cannot initialize Codex")?;
    let mut reader = BufReader::new(output).take(storage::LIMIT);
    let mut line = Vec::new();
    let mut expected = 1;
    let mut legacy_params = false;
    let mut before = None;
    let mut usage = None;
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
        // Requests and notifications have separate IDs, even on the same connection.
        if v.get("method").is_some() || v["id"] != expected {
            continue;
        }
        if expected == 3 && !legacy_params && v["error"]["code"] == -32602 {
            // Earlier clients did not accept optional background-poll flags.
            writeln!(
                input,
                "{}",
                json!({"id":3,"method":"account/rateLimits/read"})
            )
            .map_err(|_| "Cannot request limits")?;
            legacy_params = true;
            continue;
        }
        // Older versions with no account/read can still return an anonymous reading.
        let unsupported = matches!(expected, 2 | 4) && v["error"]["code"] == -32601;
        if !unsupported && (!v["error"].is_null() || !v["result"].is_object()) {
            return Err("Codex did not return the requested account or limits");
        }
        let msg = match expected {
            1 => {
                writeln!(input, "{}", json!({"method":"initialized"}))
                    .map_err(|_| "Cannot finish initialization")?;
                json!({"id":2,"method":"account/read","params":{"refreshToken":false}})
            }
            2 => {
                before = identity::codex_identity(&v["result"], salt);
                if let Some(last) = hint {
                    let current = before.as_ref().map(|p| p.hint.as_deref().unwrap_or(&p.id));
                    if current.is_none_or(|id| id == last) {
                        return Ok(None);
                    }
                }
                json!({"id":3,"method":"account/rateLimits/read","params":{"excludeResetCreditDetails":true}})
            }
            3 => {
                usage = Some(v);
                json!({"id":4,"method":"account/read","params":{"refreshToken":false}})
            }
            _ => {
                let after = identity::codex_identity(&v["result"], salt);
                let mut raw = usage.ok_or("Missing quota data")?;
                let account = identity::confirmed(before, after)?;
                let key = identity::codex_owner(&mut raw, account, salt)?;
                return Ok(Some((raw, key)));
            }
        };
        writeln!(input, "{msg}").map_err(|_| "Cannot request limits")?;
        expected += 1;
    }
    Err("Codex did not return rate limits")
}

// Only ask the installed first-party client for its current public display identity.
// Never run a login flow, change profiles, or use a conversation ID as an account.
fn agy_current(exe: &std::path::Path, salt: &[u8; 32]) -> Result<Option<Profile>> {
    let mut child = Command::new(exe)
        .args(["login", "--status"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot check current Antigravity account")?;
    // The status output is one line, well within an anonymous pipe. A hung
    // process or unexpectedly verbose build cannot hold up the periodic worker.
    // SAFETY: child owns this handle until wait() below.
    if unsafe { WaitForSingleObject(child.as_raw_handle(), 3500) } != WAIT_OBJECT_0 {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Antigravity account check timed out");
    }
    if !child.wait().is_ok_and(|s| s.success()) {
        return Ok(None);
    }
    let mut line = Vec::new();
    child
        .stdout
        .take()
        .ok_or("Missing status pipe")?
        .take(1025)
        .read_to_end(&mut line)
        .map_err(|_| "Cannot read account status")?;
    if line.len() > 1024 {
        return Err("Unexpected account response");
    }
    Ok(identity::agy_identity(&line, salt))
}

fn read_client(
    provider: &str,
    profile: bool,
    salt: [u8; 32],
    codex_home: Option<&std::path::Path>,
) -> Result<Reading> {
    query_client(provider, profile, salt, codex_home, None)?.ok_or("Missing quota report")
}

// Card-open checks are identity-only until the first-party client reports
// an actual switch. No data from a different account may refresh the old age.
fn query_client(
    provider: &str,
    profile: bool,
    salt: [u8; 32],
    codex_home: Option<&std::path::Path>,
    hint: Option<String>,
) -> Result<Option<Reading>> {
    let mut watch = profile.then(profile::Profile::new);
    let exe = sources::executable(provider).ok_or("Supported local client executable not found")?;
    let mut cmd = Command::new(&exe);
    if let Some(home) = codex_home {
        if provider != "codex" {
            return Err("Only Codex supports a separate home");
        }
        cmd.env("CODEX_HOME", home);
    }
    let before = if provider == "antigravity" {
        let current = agy_current(&exe, &salt)?;
        if let Some(last) = &hint
            && current.as_ref().is_none_or(|p| p.id == *last)
        {
            return Ok(None);
        }
        current
    } else {
        None
    };
    match provider {
        "codex" => cmd.args(["app-server", "--listen", "stdio://"]),
        "antigravity" => cmd.args(["usage", "--json"]),
        _ => return Err("Only codex and antigravity have a supported command"),
    };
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
            query_codex(input, output, &salt, hint.as_deref())
        } else {
            drop(input);
            storage::bounded(output)
                .map_err(|_| "Invalid usage output")
                .and_then(|b| serde_json::from_slice(&b).map_err(|_| "Invalid quota JSON"))
                .map(|v| Some((v, None)))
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
    let Some((reply, key)) = checked_outcome(codex, success, outcome)? else {
        return Ok(None);
    };
    if codex {
        return Ok(Some((reply, key)));
    }
    let key = identity::confirmed(before, agy_current(&exe, &salt)?)?;
    Ok(Some((reply, key)))
}

fn checked_outcome<T>(codex: bool, success: Option<bool>, outcome: Result<T>) -> Result<T> {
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
            "3p-5h" => "Claude/GPT 5 ч",
            "3p-weekly" => "Claude/GPT 7 д",
            _ => "Лимит",
        };
        line.push_str(&format!("  {period} {}", q.value(now)));
    }
    println!("{line}");
}
fn import_profile(mode: &str, args: &[String]) -> Result<Option<Profile>> {
    if args.is_empty() {
        return Ok(None);
    }
    if !matches!(
        mode,
        "--stdin" | "--statusline" | "--snapshot" | "--refresh"
    ) {
        return Err("Profile labels are only supported on quota imports and refreshes");
    }
    let (mut id, mut label) = (None, None);
    for pair in args.chunks(2) {
        let [flag, value] = pair else {
            return Err("Missing profile option value");
        };
        match flag.as_str() {
            "--profile-id" if id.is_none() => id = Some(value.as_str()),
            "--profile-label" if label.is_none() => label = Some(value.as_str()),
            _ => return Err("Unknown or duplicate profile option"),
        }
    }
    let id = id.ok_or("Expected --profile-id")?;
    Profile::new(id, label.unwrap_or(id))
        .map(Some)
        .ok_or("Invalid profile ID or label")
}

// Read the active client first and any independent first-party default second.
// Never let a signed-out second client take over or fail a successful primary.
fn collect_homes(
    homes: &[std::path::PathBuf],
    mut read: impl FnMut(Option<&std::path::Path>) -> Result<Snapshot>,
    mut publish: impl FnMut(&Snapshot, Publication) -> Result<()>,
) -> Result<()> {
    let mut seen = Vec::new();
    let mut error = None;
    for home in std::iter::once(None).chain(homes.iter().map(|p| Some(p.as_path()))) {
        let snapshot = match read(home) {
            Ok(s) => s,
            Err(e) => {
                if home.is_none() {
                    error = Some(e);
                }
                continue;
            }
        };
        if let Some(key) = snapshot.profile_id() {
            if seen.iter().any(|existing| existing == key) {
                continue;
            }
        } else if home.is_some() {
            continue;
        }
        let mode = if home.is_some() {
            Publication::Import
        } else {
            Publication::Refresh
        };
        if let Err(e) = publish(&snapshot, mode) {
            error = Some(e);
        } else if let Some(profile) = snapshot.profile {
            seen.push(profile.id);
        }
    }
    error.map_or(Ok(()), Err)
}

fn sync_codex() -> Result<()> {
    let salt = identity::salt()?;
    let secondary = sources::alternate_codex_home();
    collect_homes(
        secondary.as_slice(),
        |home| {
            let (raw, profile) = read_client("codex", false, salt, home)?;
            let mut snapshot = Snapshot::from_json("codex", &raw, chrono::Utc::now().timestamp())?;
            snapshot.profile = profile;
            Ok(snapshot)
        },
        publish,
    )
}

fn check_switch(provider: &str) -> Result<()> {
    if !matches!(provider, "codex" | "antigravity") {
        return Err("Unsupported account check");
    }
    let Some(active) = storage::snapshot(provider) else {
        return Ok(());
    };
    let hint = match active.profile {
        // An older cache has no account identity yet. An empty hint can
        // match no native account, and a signed-out client still does nothing.
        None => String::new(),
        Some(p) if Profile::local_id(&p.id) => p.hint.unwrap_or(p.id),
        Some(_) => return Ok(()),
    };
    let Some((raw, Some(profile))) =
        query_client(provider, false, identity::salt()?, None, Some(hint))?
    else {
        return Ok(());
    };
    let mut report = Snapshot::from_json(provider, &raw, chrono::Utc::now().timestamp())?;
    report.profile = Some(profile);
    publish(&report, Publication::Refresh)
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--devices"] {
        use barlets::devices::{Peripheral, discover_all};
        let now = chrono::Utc::now().timestamp();
        let mut book = storage::devices(now);
        let report = discover_all([true; 3], [false; 3], true, &[]);
        book.observe_report(report, now);
        storage::save("devices", &book.history()).map_err(|_| "Cannot save device status")?;
        for item in Peripheral::ALL {
            let state = book.0[item as usize];
            if state.present() {
                println!("{}: {:?}", state.sample.label(item), state.sample);
            }
        }
        for extra in &book.1 {
            if extra.state.present() {
                println!(
                    "{}: {:?}",
                    extra.state.sample.kind_label(extra.kind),
                    extra.state.sample
                );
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
    let [mode, provider, options @ ..] = args.as_slice() else {
        return Err(
            "barlets-feed --devices | --detect | --profile codex|antigravity | (--stdin PROVIDER | --snapshot PROVIDER | --refresh codex|antigravity | --statusline claude|antigravity) [--profile-id ID [--profile-label LABEL]]",
        );
    };
    if mode == "--check-switch" && options.is_empty() {
        return check_switch(provider);
    }
    if mode == "--sync" && provider == "codex" && options.is_empty() {
        return sync_codex();
    }
    let profile = import_profile(mode, options)?;
    let status = mode == "--statusline";
    if status && !matches!(provider.as_str(), "claude" | "antigravity") {
        return Err("Expected claude or antigravity for --statusline");
    }
    let (raw, automatic) = match mode.as_str() {
        "--stdin" | "--snapshot" | "--statusline" => (
            decode(
                &storage::bounded(io::stdin().lock()).map_err(|_| "Invalid input size")?,
                status,
            )?,
            None,
        ),
        "--refresh" | "--profile" => read_client(
            provider,
            mode == "--profile",
            if mode == "--profile" {
                [0; 32]
            } else {
                identity::salt()?
            },
            None,
        )?,
        _ => return Err("Expected --refresh, --profile, --statusline, --stdin or --snapshot"),
    };
    let now = chrono::Utc::now().timestamp();
    let import = if mode == "--snapshot" {
        Snapshot::from_windows(provider, &raw, now)
    } else {
        Snapshot::from_json(provider, &raw, now)
    };
    let mut snapshot = match import {
        Ok(value) => value,
        // Missing quotas at startup are normal for a custom status line.
        Err("No usable quota or balance in this snapshot") if status => return Ok(()),
        Err(e) => return Err(e),
    };
    if mode == "--profile" {
        return Ok(());
    }
    // An explicit name wins. An imported JSON field cannot select a profile.
    snapshot.profile = if let Some(mut named) = profile {
        // An explicitly named native refresh still belongs to the confirmed
        // login. Piped reports cannot supply a display address.
        named.set_email(automatic.as_ref().and_then(Profile::email));
        Some(named)
    } else {
        automatic
    };
    if snapshot.profile.is_none()
        && status
        && provider == "claude"
        && let Some(home) = std::env::var_os("CLAUDE_CONFIG_DIR")
    {
        snapshot.profile = identity::claude_home(std::path::Path::new(&home), &identity::salt()?);
    }
    let publication = if status {
        print_line(&snapshot, now);
        Publication::StatusLine
    } else if mode == "--refresh" {
        Publication::Refresh
    } else {
        Publication::Import
    };
    publish(&snapshot, publication)
}
fn publish(snapshot: &Snapshot, publication: Publication) -> Result<()> {
    if !storage::publish_snapshot(snapshot, publication).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            "A more recent snapshot is already available"
        } else {
            "Cannot save snapshot"
        }
    })? {
        return Ok(());
    }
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
    #[ignore = "read-only check of the signed-in clients, no profile cache writes"]
    fn installed_clients_return_confirmed_quota_reports() {
        let mut passed = 0;
        for id in ["codex", "antigravity"] {
            if sources::executable(id).is_none() {
                continue;
            }
            let result = read_client(id, true, [77; 32], None);
            match result {
                Ok((payload, who)) => {
                    let read = Snapshot::from_json(id, &payload, chrono::Utc::now().timestamp());
                    let valid = read.as_ref().is_ok_and(|s| !s.rows.is_empty());
                    eprintln!(
                        "provider={id} valid_limits={valid} has_local_alias={}",
                        who.is_some()
                    );
                    if let Some(p) = who.filter(|_| valid) {
                        let stamp = p.hint.unwrap_or(p.id);
                        let start = Instant::now();
                        let result = query_client(id, true, [77; 32], None, Some(stamp));
                        eprintln!(
                            "provider={id} unchanged={} check_ms={}",
                            matches!(result, Ok(None)),
                            start.elapsed().as_millis()
                        );
                        assert!(matches!(result, Ok(None)), "expected an unchanged client");
                        passed += 1;
                    }
                }
                Err(reason) => eprintln!("{id}: {reason}"),
            }
        }
        assert_eq!(
            passed,
            sources::automatic().into_iter().filter(|v| *v).count()
        );
    }

    #[test]
    fn native_homes_are_independent_and_never_switch_the_primary_account() {
        let homes =
            ["alias", "secondary", "missing", "anonymous", "third"].map(std::path::PathBuf::from);
        let mut writes = Vec::new();
        let mut reads = 0;
        let result = collect_homes(
            &homes,
            |home| {
                reads += 1;
                let name = match home.and_then(std::path::Path::to_str) {
                    Some("alias") | None => "default",
                    Some("missing") => return Err("offline"),
                    Some("anonymous") => "",
                    Some(s) => s,
                };
                let mut s = Snapshot::from_windows(
                    "codex",
                    &json!({"windows":[{"period":"weekly","remainingPercent":50}]}),
                    100,
                )
                .unwrap();
                s.profile = Profile::new(name, "Account");
                Ok(s)
            },
            |s, kind| {
                writes.push((
                    s.profile_id().unwrap().to_string(),
                    kind == Publication::Refresh,
                ));
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(reads, 6);
        assert_eq!(
            writes,
            [
                ("default".into(), true),
                ("secondary".into(), false),
                ("third".into(), false)
            ]
        );
    }

    #[test]
    fn claude_homes_are_stable_across_chats_without_storing_the_path() {
        let a = identity::claude_home(std::path::Path::new(r"C:\Users\Demo\Claude Work"), &[1; 32])
            .unwrap();
        let b = identity::claude_home(std::path::Path::new("c:/users/demo/claude work/"), &[1; 32])
            .unwrap();
        assert_eq!(a, b);
        assert_ne!(
            Some(a.clone()),
            identity::claude_home(std::path::Path::new("C:/Claude"), &[1; 32])
        );
        assert!(
            !serde_json::to_string(&a)
                .unwrap()
                .to_lowercase()
                .contains("demo")
        );
        assert!(identity::claude_home(std::path::Path::new("../relative"), &[1; 32]).is_none());
    }

    #[test]
    fn profile_arguments_are_unique_and_only_accepted_for_imports_and_refresh() {
        let parse = |mode: &str, args: &[&str]| {
            import_profile(
                mode,
                &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            )
        };
        assert_eq!(parse("--profile", &[]), Ok(None));
        for mode in ["--profile", "--detect", "--devices"] {
            assert!(parse(mode, &["--profile-id", "work"]).is_err());
        }
        for mode in ["--stdin", "--snapshot", "--statusline", "--refresh"] {
            assert_eq!(
                parse(mode, &["--profile-id", "test"]),
                Ok(Profile::new("test", "test"))
            );
            assert_eq!(
                parse(
                    mode,
                    &[
                        "--profile-label",
                        "Мой профиль",
                        "--profile-id",
                        "my-profile"
                    ]
                ),
                Ok(Profile::new("my-profile", "Мой профиль"))
            );
            for args in [
                &["--profile-id"][..],
                &["--profile-label", "work"],
                &["--profile-id", "../work"],
                &["--profile-id", "home", "--profile-id", "work"],
                &["--profile-id", "a", "--profile-label", "user@example.com"],
                &[
                    "--profile-id",
                    "a",
                    "--profile-label",
                    "B",
                    "--profile-label",
                    "C",
                ],
            ] {
                assert!(parse(mode, args).is_err());
            }
        }
    }

    #[test]
    fn one_shot_reply_requires_clean_exit_but_codex_only_requires_rpc_success() {
        let reply = Ok(json!({"status":"ok"}));
        assert_eq!(checked_outcome(false, Some(true), reply.clone()), reply);
        assert!(checked_outcome(false, Some(false), reply.clone()).is_err());
        assert!(checked_outcome(false, None, reply.clone()).is_err());
        assert_eq!(checked_outcome(true, None, reply.clone()), reply);
        assert_eq!(
            checked_outcome::<Value>(true, None, Err("Timeout")),
            Err("Timeout")
        );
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
    fn opening_the_card_with_an_unchanged_account_stops_before_requesting_limits() {
        let salt = [13; 32];
        let first = json!({"userId":"one","account":{"type":"chatgpt","workspaceName":"Personal"}});
        let key = identity::codex_identity(&first, &salt)
            .unwrap()
            .hint
            .unwrap();
        let reply = |account: &Value| {
            format!(
                "{}\n{}\n{}\n{}\n",
                json!({"id":1,"result":{}}),
                json!({"id":2,"result":account}),
                json!({"id":3,"result":{"accountId":"other","rateLimits":{}}}),
                json!({"id":4,"result":account})
            )
        };
        let mut sent = Vec::new();
        assert_eq!(
            query_codex(&mut sent, reply(&first).as_bytes(), &salt, Some(&key)),
            Ok(None)
        );
        assert!(!String::from_utf8(sent).unwrap().contains("rateLimits"));
        let second =
            json!({"userId":"two","account":{"type":"chatgpt","workspaceName":"Personal"}});
        let mut sent = Vec::new();
        let (_, new) = query_codex(&mut sent, reply(&second).as_bytes(), &salt, Some(&key))
            .unwrap()
            .unwrap();
        assert_ne!(new.unwrap().hint, Some(key));
        assert_eq!(
            String::from_utf8(sent)
                .unwrap()
                .matches("account/rateLimits/read")
                .count(),
            1
        );
    }

    #[test]
    fn legacy_clients_retry_only_an_unsupported_optional_quota_parameter() {
        let replies = br#"{"id":1,"result":{}}
{"id":2,"error":{"code":-32601}}
{"id":3,"error":{"code":-32602}}
{"id":3,"result":{"rateLimits":{}}}
{"id":4,"error":{"code":-32601}}
"#;
        let mut sent = Vec::new();
        assert!(
            request_codex(&mut sent, &replies[..], &[0; 32])
                .unwrap()
                .1
                .is_none()
        );
        let request = String::from_utf8(sent).unwrap();
        assert_eq!(request.matches("excludeResetCreditDetails").count(), 1);
        assert_eq!(request.matches("account/rateLimits/read").count(), 2);
    }

    #[test]
    fn workspace_identity_comes_from_the_quota_owner_without_leaking_it() {
        let read = |user: &str, first: &str, second: &str, owner: &str| {
            let who = |id, workspace| {
                json!({"id":id, "result":{"userId":user,
                "account":{"type":"chatgpt","email":"a@example.org","workspaceName":workspace}}})
            };
            let body = format!(
                "{}\n{}\n{}\n{}\n",
                json!({"id":1,"result":{}}),
                who(2, first),
                json!({"id":3,"result":{"accountId":owner,"rateLimits":{"primary":{"usedPercent":10}}}}),
                who(4, second)
            );
            request_codex(Vec::new(), body.as_bytes(), &[11; 32])
        };
        let report = read("first", "Office", "Office", "opaque-workspace-1").unwrap();
        let other = read("first", "Office", "Office", "opaque-workspace-2").unwrap();
        assert!(report.1.is_some());
        assert_ne!(report.1, other.1);
        assert_ne!(
            report.1,
            read("second", "Office", "Office", "opaque-workspace-1")
                .unwrap()
                .1
        );
        assert!(read("first", "Office", "Home", "opaque-workspace-1").is_err());
        let serialized = serde_json::to_string(&report).unwrap();
        for private in [
            "first",
            "Office",
            "example.org",
            "opaque-workspace",
            "accountId",
        ] {
            assert!(!serialized.contains(private));
        }
    }

    #[test]
    fn codex_ignores_out_of_order_responses_duplicate_hello_and_unrelated_requests() {
        let replies = br#"{"id":2,"result":{"ignored":true}}
{"id":1,"result":{}}
{"id":1,"result":{}}
{"id":2,"method":"unrelated","params":{}}
{"id":2,"result":{"account":{"type":"chatgpt","email":"test@example.org"}}}
{"method":"account/rateLimits/updated","params":{}}
{"id":3,"result":{"rateLimits":{"primary":{"usedPercent":3}}}}
{"id":4,"result":{"account":{"type":"chatgpt","email":"test@example.org"}}}
"#;
        let mut sent = Vec::new();
        let (reply, key) = request_codex(&mut sent, &replies[..], &[11; 32]).unwrap();
        assert_eq!(reply["result"]["rateLimits"]["primary"]["usedPercent"], 3);
        let messages: Vec<Value> = serde_json::Deserializer::from_slice(&sent)
            .into_iter()
            .map(|v| v.unwrap())
            .collect();
        assert!(key.is_some());
        assert!(
            !serde_json::to_string(&(reply, key))
                .unwrap()
                .contains("example.org")
        );
        assert_eq!(messages.len(), 5);
        assert_eq!(messages[0]["method"], "initialize");
        assert_eq!(messages[1]["method"], "initialized");
        assert_eq!(
            messages[2],
            json!({"id":2,"method":"account/read","params":{"refreshToken":false}})
        );
        assert_eq!(
            messages[3],
            json!({"id":3,"method":"account/rateLimits/read","params":{"excludeResetCreditDetails":true}})
        );
        assert_eq!(
            messages[4],
            json!({"id":4,"method":"account/read","params":{"refreshToken":false}})
        );
    }

    #[test]
    fn no_mixed_accounts_during_refresh_or_unrelated_import() {
        let mut replies = String::new();
        for v in [
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"account":{"type":"chatgpt","email":"home@example.org"}}}),
            json!({"id":3,"result":{"rateLimits":{"primary":{"usedPercent":3}}}}),
            json!({"id":4,"result":{"account":{"type":"chatgpt","email":"work@example.org"}}}),
        ] {
            replies.push_str(&format!("{v}\n"));
        }
        assert!(request_codex(Vec::new(), replies.as_bytes(), &[1; 32]).is_err());
    }

    #[test]
    fn codex_rejects_error_and_malformed_replies() {
        for reply in [
            r#"{"id":2,"error":{"code":-1}}"#,
            r#"{"id":2,"result":null}"#,
            r#"{"id":2,"result":{},"error":{"code":-1}}"#,
        ] {
            let replies = format!("{{\"id\":1,\"result\":{{}}}}\n{reply}\n");
            assert!(request_codex(Vec::new(), replies.as_bytes(), &[1; 32]).is_err());
        }
    }
}
