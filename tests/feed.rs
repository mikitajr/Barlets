use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
fn feed(dir: &Path, provider: &str, data: &[u8]) -> bool {
    pipe(dir, &["--stdin", provider], data)
}
fn pipe(dir: &Path, args: &[&str], data: &[u8]) -> bool {
    let mut child = Command::new(env!("CARGO_BIN_EXE_barlets-feed"))
        .args(args)
        .env("LOCALAPPDATA", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(data);
    child.wait().unwrap().success()
}
#[test]
fn named_pipe_imports_never_replace_another_profile_or_the_primary_file() {
    let dir = std::env::temp_dir().join(format!("barlets-profiles-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let data = br#"{"profile":{"id":"spoof","active":true},"rate_limits":{"five_hour":{"used_percentage":15}}}"#;
    assert!(feed(&dir, "claude", data));
    let root = dir.join(barlets::storage::PROFILE);
    let main = fs::read_to_string(root.join("claude.json")).unwrap();
    assert!(!main.contains("profile"));
    let home = root.join("profiles/claude.home.json");
    let work = root.join("profiles/claude.work.json");
    assert!(pipe(
        &dir,
        &["--stdin", "claude", "--profile-id", "home"],
        data
    ));
    let first = fs::read_to_string(&home).unwrap();
    assert!(!first.contains("spoof"));
    // Identical usage in another profile must not suppress the status-line write.
    assert!(pipe(
        &dir,
        &[
            "--statusline",
            "claude",
            "--profile-id",
            "work",
            "--profile-label",
            "Работа"
        ],
        data
    ));
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&work).unwrap()).unwrap();
    assert_eq!(
        saved["profile"],
        serde_json::json!({"id":"work","label":"Работа"})
    );
    let older =
        br#"{"capturedAt":1700000000,"windows":[{"period":"weekly","remainingPercent":63}]}"#;
    assert!(!pipe(
        &dir,
        &["--snapshot", "claude", "--profile-id", "home"],
        older
    ));
    assert!(pipe(
        &dir,
        &["--snapshot", "claude", "--profile-id", "lab"],
        older
    ));
    assert!(root.join("profiles/claude.lab.json").is_file());
    assert!(!pipe(
        &dir,
        &["--stdin", "claude", "--profile-id", "home"],
        b"{}"
    ));
    for id in ["../escape", "HOME"] {
        assert!(!pipe(
            &dir,
            &["--stdin", "claude", "--profile-id", id],
            data
        ));
    }
    assert_eq!(fs::read_to_string(&home).unwrap(), first);
    assert_eq!(fs::read_to_string(root.join("claude.json")).unwrap(), main);
    assert!(!root.join("profiles/claude.spoof.json").exists());
    fs::remove_dir_all(&dir).unwrap();
}
#[test]
fn rejected_input_cannot_replace_the_last_success_or_escape_provider_folder() {
    let root = std::env::temp_dir().join(format!("barlets-test-{}-cache", std::process::id()));
    fs::create_dir(&root).unwrap();
    let valid = br#"{"user":"secret-example","rate_limits":{"five_hour":{"used_percentage":15}}}"#;
    assert!(feed(&root, "claude", valid));
    let path = root.join(barlets::storage::PROFILE).join("claude.json");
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
    let file = root.join(barlets::storage::PROFILE).join("claude.json");
    assert!(!file.exists());
    let data=br#"{"model":{"id":"do-not-log"},"rate_limits":{"five_hour":{"used_percentage":70},"seven_day":{"used_percentage":2}}}"#;
    let text = statusline(&root, "claude", data);
    assert_eq!(text, "Claude Code  5 ч 30%  7 д 98%");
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
        "Antigravity  Gemini 5 ч 55%  Gemini 7 д 88%"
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
    let file = dir.join(barlets::storage::PROFILE).join("cursor.json");
    let first = fs::read_to_string(&file).unwrap();
    assert!(!first.contains("discard-this"));
    assert!(!send(
        br#"{"capturedAt":1700000000,"windows":[{"period":"weekly","remainingPercent":63}]}"#
    ));
    assert_eq!(first, fs::read_to_string(file).unwrap());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "compiles an offline client fixture with rustc and runs it in a temporary profile"]
fn native_clients_discover_switches_and_independent_defaults_without_saved_paths() {
    use serde_json::Value;
    let base = std::env::temp_dir().join(format!("barlets-source-{}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let codex = base.join(".local/bin/codex.exe");
    let agy = base.join("agy/bin/agy.exe");
    for path in [&codex, &agy] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
    }
    assert!(
        Command::new("rustc")
            .args(["--edition", "2024", "tests/fixtures/quota-client.rs", "-o"])
            .arg(&codex)
            .status()
            .unwrap()
            .success()
    );
    fs::copy(&codex, &agy).unwrap();
    let root = base.join(barlets::storage::PROFILE);
    let run = |mode: &str, id: &str, case: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_barlets-feed"));
        cmd.args([mode, id])
            .env("LOCALAPPDATA", &base)
            .env("APPDATA", &base)
            .env("USERPROFILE", &base)
            .env_remove("CODEX_HOME")
            .env("BARLETS_QUOTA_FIXTURE", case)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if case == "pair" {
            cmd.env("CODEX_HOME", base.join("selected"));
        }
        cmd.status().unwrap().success()
    };
    let read = |file: &Path| -> Value {
        let text = fs::read_to_string(file).unwrap();
        for marker in [
            "@example.org",
            "fixture-person",
            "fixture-Home",
            "fixture-Studio",
            "workspaceName",
            "CODEX_HOME",
            "selected",
            "accountId",
        ] {
            assert!(!text.contains(marker));
        }
        serde_json::from_str(&text).unwrap()
    };
    let count = |id: &str| {
        fs::read_dir(root.join("profiles"))
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with(id))
            .count()
    };
    for (provider, full) in [("codex", "--sync"), ("antigravity", "--refresh")] {
        let main = root.join(format!("{provider}.json"));
        // A recent single-account cache from an earlier release must not
        // postpone initial identification until the next 10-minute poll.
        assert!(pipe(
            &base,
            &["--snapshot", provider],
            br#"{"windows":[{"period":"5h","remainingPercent":11}]}"#
        ));
        assert!(read(&main)["profile"].is_null());
        assert!(run("--check-switch", provider, "first"));
        assert_eq!(read(&main)["profile"]["label"], "#1");
        assert!(run(full, provider, "first"));
        assert_eq!(count(provider), 1);
        let first = read(&main);
        assert_eq!(first["profile"]["label"], "#1");
        assert!(run("--check-switch", provider, "unchanged"));
        assert_eq!(read(&main), first);
        assert!(run("--check-switch", provider, "second"));
        assert_eq!(count(provider), 2);
        let second = read(&main);
        assert_ne!(first["profile"]["id"], second["profile"]["id"]);
        assert_eq!(second["profile"]["label"], "#2");
        assert_ne!(first["rows"], second["rows"]);
        assert!(run("--check-switch", provider, "first"));
        assert_eq!(read(&main)["profile"], first["profile"]);
        if provider == "codex" {
            let previous = read(&main);
            assert!(!run(full, provider, "race"));
            assert_eq!(read(&main), previous);
            let dir = base.join(".codex");
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("version.json"), "{}").unwrap();
            fs::create_dir(base.join("selected")).unwrap();
            let key = second["profile"]["id"].as_str().unwrap();
            let copy = root.join(format!("profiles/codex.{key}.json"));
            fs::remove_file(&copy).unwrap();
            assert!(run(full, provider, "pair"));
            assert_eq!(read(&copy)["rows"], second["rows"]);
            assert_eq!(read(&main)["profile"], first["profile"]);
        }
        assert_eq!(count(provider), 2);
        // The helper keeps verified display addresses in a local cache only.
        // Two Codex workspaces may share one address and still stay distinct.
        let sealed = fs::read(root.join("profile-emails.dpapi")).unwrap();
        assert!(!root.join("profile-emails.json").exists());
        assert!(!sealed.windows(12).any(|s| s == b"@example.org"));
        let accounts: Vec<_> = barlets::storage::snapshots_in(&root)
            .into_iter()
            .filter(|s| s.provider == provider)
            .filter_map(|s| s.profile)
            .collect();
        assert_eq!(accounts.len(), 2);
        for (report, name) in [(&first, "Home"), (&second, "Studio")] {
            let entry = accounts
                .iter()
                .find(|e| report["profile"]["id"] == e.id)
                .unwrap();
            let mailbox = if provider == "codex" { "same" } else { name };
            assert_eq!(
                entry.email(),
                Some(format!("{mailbox}@example.org").as_str())
            );
        }
    }
    assert!(!root.join("settings.json").exists());
    fs::remove_dir_all(&base).unwrap();
}
