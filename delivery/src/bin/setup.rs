#![windows_subsystem = "windows"]
//! Fully offline, per-user install. Only the authenticated update helper uses
//! the update switches. Normal launches always show the interactive wizard.
use barlets::updates::Version;
use barlets_delivery::{
    appearance,
    desktop::{self, Windows},
    embedded::payload,
    files::{Error, Result},
    shell,
    transaction::{self, Request},
    wizard::{self, Job},
};
fn run(args: &[String]) -> Result<()> {
    let b = payload()?;
    match args {
        [] => wizard::show(Job::Install(b)),
        [cmd] if cmd == "--verify-payload" => barlets_delivery::embedded::verify_payload(),
        [cmd, raw] if matches!(cmd.as_str(), "--portable-update" | "--portable-auto") => {
            let current = Version::parse(raw).ok_or(Error::Invalid)?;
            desktop::update_portable(b, current, cmd == "--portable-auto")
        }
        [cmd, raw] if matches!(cmd.as_str(), "--update" | "--update-idle" | "--update-auto") => {
            let current = Version::parse(raw).ok_or(Error::Invalid)?;
            let mut sys = Windows::updater(cmd != "--update");
            transaction::install(&shell::tree()?, &mut sys, b, Request::Update(current)).map(|_| ())
        }
        _ => Err(Error::Invalid),
    }
}
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() {
        barlets::i18n::set_language(barlets::i18n::Language::System);
    }
    if let Err(e) = run(&args) {
        if args.is_empty() {
            desktop::report(appearance::failure(e));
        }
        std::process::exit(match e {
            Error::Cancelled => 2,
            Error::RolledBack => 3,
            _ => 1,
        });
    }
}
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "Local file extraction only. Never starts Barlets or changes shell settings."]
    fn measure_stage() {
        use barlets_delivery::files::{CONTENT, Tree, nonce};
        use std::{mem::size_of, time::Instant};
        use windows_sys::Win32::System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
            Threading::GetCurrentProcess,
        };
        let root = Tree {
            base: std::env::temp_dir().join(format!("Barlets Extract {:016x}", nonce().unwrap())),
        };
        let _guard = root.lock(true).unwrap();
        let mut elapsed = Vec::new();
        let mut total = 0;
        for _ in 0..7 {
            let start = Instant::now();
            let slot = root.stage(super::payload().unwrap()).unwrap();
            let ms = start.elapsed().as_micros() as u64;
            total = CONTENT
                .iter()
                .map(|name| root.dir(slot).join(name).metadata().unwrap().len())
                .sum::<u64>();
            elapsed.push(ms);
            root.delete(slot).unwrap();
        }
        let mut info = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        // The returned struct is sized for this running test process.
        assert_ne!(
            unsafe {
                K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut info).cast(), info.cb)
            },
            0
        );
        let first = elapsed[0];
        elapsed.sort_unstable();
        println!(
            "extract samples=7 bytes={total} first_us={first} median_us={} min_us={} max_us={} peak_working_set_bytes={} peak_commit_bytes={}",
            elapsed[3], elapsed[0], elapsed[6], info.PeakWorkingSetSize, info.PeakPagefileUsage
        );
        root.clear().unwrap();
        drop(_guard);
        assert!(!root.base.exists());
    }
    #[test]
    fn embedded_release_contains_every_component() {
        let bundle = super::payload().unwrap();
        assert_eq!(bundle.parts.len(), barlets_delivery::files::CONTENT.len());
        let root = barlets_delivery::files::Tree {
            base: std::env::temp_dir().join(format!(
                "Barlets Verify {:016x}",
                barlets_delivery::files::nonce().unwrap()
            )),
        };
        let _guard = root.lock(true).unwrap();
        let slot = root.stage(bundle).unwrap();
        for name in barlets_delivery::files::CONTENT {
            let bytes = std::fs::read(root.dir(slot).join(name)).unwrap();
            match name {
                "THIRD-PARTY-NOTICES.txt" => {
                    assert!(std::str::from_utf8(&bytes).unwrap().contains("Onest"));
                }
                executable if executable.ends_with(".exe") => {
                    assert!(bytes.starts_with(b"MZ"), "invalid executable: {name}");
                }
                other => panic!("unexpected package component: {other}"),
            }
        }
        root.delete(slot).unwrap();
        root.clear().unwrap();
    }
}
