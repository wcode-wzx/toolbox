//! Codex Account Manager. Keep credential files and restore plans in Rust.
#![cfg(any(target_os = "macos", target_os = "linux"))]
mod auth;
mod cards;
mod catalog;
mod logins;
mod model;
mod native;
mod platform;
mod processes;
mod progress;
mod recovery;
mod runtime;
mod state;
mod task;
#[cfg(test)]
mod tests;
mod workspace;
pub use runtime::{install, invoke_handler, manifest};
