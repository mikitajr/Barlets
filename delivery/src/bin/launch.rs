#![windows_subsystem = "windows"]
use barlets_delivery::{desktop, files::Error};
fn main() {
    match desktop::launch() {
        Ok(()) | Err(Error::Busy) => {}
        Err(_) => {
            desktop::report(
                "Barlets не удалось запустить. Откройте установщик ещё раз, чтобы восстановить приложение.",
            );
            std::process::exit(1);
        }
    }
}
