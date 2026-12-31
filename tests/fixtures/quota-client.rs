//! Minimal, offline first-party protocol fixtures for tests/feed.rs.
use std::{
    env,
    io::{self, BufRead, Write},
    path::PathBuf,
};

fn main() {
    let case = env::var("BARLETS_QUOTA_FIXTURE").expect("test only");
    let other = case == "second"
        || (case == "pair"
            && env::var_os("CODEX_HOME").is_some_and(|p| PathBuf::from(p).ends_with(".codex")));
    let name = if other { "Studio" } else { "Home" };
    match env::args().nth(1).as_deref() {
        Some("login") => println!("Signed in as {name}@example.org"),
        Some("usage") => {
            assert_ne!(case, "unchanged");
            let value = if other { 26 } else { 77 };
            println!("{{\"quota\":{{\"day\":{{\"remaining_amount\":{value}}}}}}}");
        }
        Some("app-server") => {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                if line.contains("\"initialize\"") {
                    println!("{{\"id\":1,\"result\":{{}}}}");
                } else if line.contains("\"account/read\"") {
                    let end = line.contains("\"id\":4");
                    let id = if end { 4 } else { 2 };
                    let selected = if end && case == "race" {
                        "Switched"
                    } else {
                        name
                    };
                    println!(
                        "{{\"id\":{id},\"result\":{{\"account\":{{\"type\":\"chatgpt\",\"email\":\"same@example.org\",\"workspaceName\":\"{selected}\"}},\"userId\":\"fixture-person\"}}}}"
                    );
                } else if line.contains("\"account/rateLimits/read\"") {
                    assert_ne!(case, "unchanged");
                    let used = if other { 74 } else { 23 };
                    println!(
                        "{{\"id\":3,\"result\":{{\"accountId\":\"fixture-{name}\",\"rateLimits\":{{\"primary\":{{\"usedPercent\":{used},\"windowDurationMins\":300}}}}}}}}"
                    );
                }
                io::stdout().flush().unwrap();
            }
        }
        _ => panic!("unexpected command"),
    }
}
