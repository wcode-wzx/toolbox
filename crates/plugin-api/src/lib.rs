//! Shared types between the Toolbox host and its built-in plugins.
//!
//! A built-in plugin is a Rust crate plus a web page. It exposes a
//! [`PluginManifest`] so the host can render navigation, check platform
//! support and show what the plugin is allowed to do, without knowing
//! anything about the plugin's internals. Tauri commands are registered
//! explicitly by the host app, because `generate_handler!` needs the
//! concrete function list at compile time.

use serde::Serialize;

/// Operating systems a plugin can declare support for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Macos,
    Windows,
    Linux,
}

impl Platform {
    /// The platform this binary was compiled for.
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Platform::Macos
        }
        #[cfg(target_os = "windows")]
        {
            Platform::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Platform::Linux
        }
    }
}

/// Static description of one built-in plugin.
///
/// `capabilities` is intentionally a list of short strings (`"ssh"`,
/// `"camera"`, `"cache-cleanup"`, ...) so new tools can declare what they
/// need without changing this crate first. The host uses them for display
/// and, later, for permission prompts.
#[derive(Debug, Clone, Serialize)]
pub struct PluginManifest {
    /// Stable id, also used as the web folder name: `web/plugins/<id>/`.
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    /// Key of a lazy frontend module, absent for headless plugins.
    pub entry: Option<&'static str>,
    pub platforms: Vec<Platform>,
    pub capabilities: Vec<&'static str>,
    /// True when the plugin keeps working while the main window is hidden
    /// (tunnels, photo sync, monitors). The host keeps the tray alive for
    /// these instead of quitting on window close.
    pub background: bool,
}

impl PluginManifest {
    pub fn supports_current_platform(&self) -> bool {
        self.platforms.contains(&Platform::current())
    }
}

/// The host serializes lifecycle changes. A plugin owns its workers, data and cleanup.
pub trait PluginRuntime: Send {
    fn start(&mut self) -> Result<(), String>;
    fn status(&self) -> PluginStatus;
    fn can_shutdown(&self) -> Result<(), String> {
        Ok(())
    }
    fn shutdown(&mut self);
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase", tag = "state", content = "detail")]
pub enum PluginStatus {
    Idle,
    Running(String),
    Busy(String),
    Error(String),
}

/// Coalesce bursts without ever blocking a plugin or calling the host under a lock.
#[derive(Clone, Default)]
pub struct StatusSignal(Option<std::sync::mpsc::SyncSender<()>>);

impl StatusSignal {
    pub fn channel() -> (Self, std::sync::mpsc::Receiver<()>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        (Self(Some(tx)), rx)
    }
    pub fn notify(&self) {
        if let Some(tx) = &self.0 {
            let _ = tx.try_send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_wakes_coalesce_and_survive_disconnect() {
        let (signal, rx) = StatusSignal::channel();
        for _ in 0..1000 {
            signal.notify();
        }
        assert_eq!(rx.try_iter().count(), 1);
        signal.clone().notify();
        assert!(rx.try_recv().is_ok());
        drop(rx);
        signal.notify();
    }

    #[test]
    fn manifest_serializes_for_the_host_ui() {
        let manifest = PluginManifest {
            id: "demo",
            name: "Demo",
            version: "0.1.0",
            description: "demo",
            entry: Some("demo"),
            platforms: vec![Platform::Macos],
            capabilities: vec!["network"],
            background: false,
        };
        let json = serde_json::to_value(&manifest).unwrap();
        assert_eq!(json["id"], "demo");
        assert_eq!(json["platforms"][0], "macos");
        assert_eq!(json["background"], false);
    }
}
