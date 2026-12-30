#![windows_subsystem = "windows"]
//! One invocation, one operation. Replies on the inherited pipe contain
//! only a finite status and a parsed version. No HTTP body is ever relayed.
use barlets::updates::{Check, Reply, Version};
use barlets_delivery::{desktop, files::Error, package, shell, wizard};
use std::io::Write;

fn dispatch(command: &str, value: Version) -> Reply {
    match command {
        "--check" => Reply::State(package::check(value)),
        "--apply" | "--apply-idle" | "--apply-auto" => {
            package::apply(value, command != "--apply").unwrap_or_else(Reply::State)
        }
        _ => Reply::State(Check::Failed),
    }
}
fn remove(id: &str) -> Result<(), Error> {
    let state = shell::tree()?.read()?.ok_or(Error::Invalid)?;
    if state.active.version != Version::current() || id != state.active.id.to_string() {
        return Err(Error::Conflict);
    }
    wizard::show(wizard::Job::Remove(state.active))
}
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [a] if a == "--uninstall" => {
            if package::removal_copy().is_err() {
                barlets::i18n::set_language(barlets::i18n::Language::System);
                desktop::report(barlets::tr!(setup_remove_failed));
                std::process::exit(1)
            }
        }
        [a, id] if a == "--remove" => {
            barlets::i18n::set_language(barlets::i18n::Language::System);
            if let Err(e) = remove(id) {
                desktop::report(barlets_delivery::appearance::failure(e));
                std::process::exit(1)
            }
        }
        [a, v] => {
            let Some(version) = Version::parse(v) else {
                std::process::exit(2)
            };
            let answer = dispatch(a, version);
            let mut pipe = std::io::stdout().lock();
            let _ = serde_json::to_writer(&mut pipe, &answer);
            let _ = pipe.flush();
        }
        _ => std::process::exit(2),
    }
}
