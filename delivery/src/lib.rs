//! Per-user installer, updater and publisher. No resident services.

pub mod appearance;
mod content;
pub mod desktop;
#[cfg(feature = "bundle")]
pub mod embedded;
pub mod files;
pub mod form;
pub mod manifest;
pub mod network;
pub mod package;
pub mod shell;
pub mod transaction;
pub mod wizard;
