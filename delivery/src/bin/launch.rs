#![windows_subsystem = "windows"]
use barlets_delivery::{desktop, files::Error};
fn main() {
    match desktop::launch() {
        Ok(()) | Err(Error::Busy) => {}
        Err(_) => {
            desktop::report("Barlets couldn’t start. Run setup again to repair the app.");
            std::process::exit(1);
        }
    }
}
