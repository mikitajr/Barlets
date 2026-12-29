use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
fn feed(dir: &Path, provider: &str, data: &[u8]) -> bool {
    let mut child = Command::new(env!("CARGO_BIN_EXE_barlets-feed"))
        .args(["--stdin", provider])
        .env("LOCALAPPDATA", dir)
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(data);
    child.wait().unwrap().success()
}
#[test]
fn rejected_input_cannot_replace_the_last_success_or_escape_provider_folder() {
    let root = std::env::temp_dir().join(format!("barlets-test-{}-cache", std::process::id()));
    fs::create_dir(&root).unwrap();
    let valid = br#"{"user":"secret-example","rate_limits":{"five_hour":{"used_percentage":15}}}"#;
    assert!(feed(&root, "claude", valid));
    let path = root.join("Barlets/claude.json");
    let first = fs::read_to_string(&path).expect("a successful import must create a snapshot");
    assert!(!first.contains("secret-example"));
    assert!(first.contains("85.0"));
    assert!(!feed(&root, "../claude", valid));
    assert!(!root.join("claude.json").exists());
    assert!(!feed(&root, "claude", br#"{}"#));
    let mut long = valid.to_vec();
    long.resize(262145, b' ');
    assert!(!feed(&root, "claude", &long));
    assert_eq!(first, fs::read_to_string(&path).unwrap());
    assert!(feed(
        &root,
        "claude",
        br#"{"rate_limits":{"five_hour":{"used_percentage":100}}}"#
    ));
    assert_ne!(first, fs::read_to_string(&path).unwrap());
    fs::remove_dir_all(&root).unwrap();
}

fn statusline(dir: &Path, provider: &str, data: &[u8]) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_barlets-feed"))
        .args(["--statusline", provider])
        .env("LOCALAPPDATA", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim().to_string()
}
#[test]
fn statusline_can_supply_live_quotas_without_exposing_other_client_fields() {
    let root = std::env::temp_dir().join(format!("barlets-status-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    assert_eq!(
        statusline(
            &root,
            "claude",
            br#"{"context_window":{"used_percentage":42}}"#
        ),
        ""
    );
    let file = root.join("Barlets/claude.json");
    assert!(!file.exists());
    let data=br#"{"model":{"id":"do-not-log"},"rate_limits":{"five_hour":{"used_percentage":70},"seven_day":{"used_percentage":2}}}"#;
    let text = statusline(&root, "claude", data);
    assert_eq!(text, "Claude Code · 5 ч 30% · 7 д 98%");
    let stored = fs::read_to_string(&file).unwrap();
    assert!(!stored.contains("do-not-log"));
    let first = fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(32));
    assert_eq!(statusline(&root, "claude", data), text);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), first);
    assert_eq!(statusline(&root, "claude", b"{}"), "");
    assert_eq!(fs::read_to_string(&file).unwrap(), stored);
    let agy=br#"{"quota":{"gemini-5h":{"remaining_fraction":0.55},"gemini-weekly":{"remaining_fraction":0.88}}}"#;
    assert_eq!(
        statusline(&root, "antigravity", agy),
        "Antigravity · Gemini 5 ч 55% · Gemini 7 д 88%"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn official_install_detection_is_independent_of_path_shims() {
    let dir = std::env::temp_dir().join(format!("barlets-discovery-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    // Inert empty markers. --detect must not run anything.
    let bin = dir.join("agy/bin");
    let npm=dir.join("npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin");
    let host = dir.join("Orca/agent-runtimes/claude/1.0");
    for (folder, file) in [
        (&bin, "agy.exe"),
        (&npm, "codex.exe"),
        (&host, "claude.exe"),
    ] {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join(file), []).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_barlets-feed"))
        .arg("--detect")
        .env("USERPROFILE", &dir)
        .env("APPDATA", &dir)
        .env("LOCALAPPDATA", &dir)
        .env("PATH", &host)
        .output()
        .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .collect::<Vec<_>>(),
        ["Codex", "Antigravity"]
    );
}
#[test]
fn a_newer_snapshot_survives_an_older_external_update() {
    let dir = std::env::temp_dir().join(format!("barlets-import-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let send = |data: &[u8]| {
        let mut job = Command::new(env!("CARGO_BIN_EXE_barlets-feed"))
            .args(["--snapshot", "cursor"])
            .env("LOCALAPPDATA", &dir)
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        job.stdin.take().unwrap().write_all(data).unwrap();
        job.wait().unwrap().success()
    };
    assert!(send(
        br#"{"windows":[{"period":"monthly","remainingPercent":33.25}],"account":"discard-this"}"#
    ));
    let file = dir.join("Barlets/cursor.json");
    let first = fs::read_to_string(&file).unwrap();
    assert!(!first.contains("discard-this"));
    assert!(!send(
        br#"{"capturedAt":1700000000,"windows":[{"period":"weekly","remainingPercent":63}]}"#
    ));
    assert_eq!(first, fs::read_to_string(file).unwrap());
    fs::remove_dir_all(&dir).unwrap();
}
