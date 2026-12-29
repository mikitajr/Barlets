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
