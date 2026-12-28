//! Local Mihomo and Clash health checks as an independent Toolbox plugin.
mod local_health;

use plugin_api::{PluginManifest, PluginRuntime, PluginStatus};
use std::{
    process::Command,
    thread::{self, JoinHandle},
};
use tauri::{ipc::Invoke, AppHandle, Manager, Wry};

fn desktop_command(program: &str) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    {
        command
    }
}

struct HealthRuntime {
    monitor: local_health::Monitor,
    worker: Option<JoinHandle<()>>,
}

pub fn manifest() -> PluginManifest {
    PluginManifest {
        id: "health",
        name: "本机体检",
        version: env!("CARGO_PKG_VERSION"),
        description: "Clash/Mihomo 本机网络、DNS 和分流体检",
        entry: Some("health"),
        platforms: vec![
            plugin_api::Platform::Macos,
            plugin_api::Platform::Windows,
            plugin_api::Platform::Linux,
        ],
        capabilities: vec!["local-network", "diagnostics"],
        background: true,
    }
}

pub fn install(app: &AppHandle) -> Box<dyn PluginRuntime> {
    let mut monitor = local_health::Monitor::default();
    monitor.signal = app.state::<plugin_api::StatusSignal>().inner().clone();
    app.manage(monitor.clone());
    Box::new(HealthRuntime {
        monitor,
        worker: None,
    })
}

impl PluginRuntime for HealthRuntime {
    fn start(&mut self) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        let monitor = self.monitor.clone();
        monitor.activate()?;
        let worker = thread::Builder::new()
            .name("health-monitor".into())
            .spawn(move || monitor.run_schedule())
            .map_err(|e| {
                self.monitor.reset();
                e.to_string()
            })?;
        self.worker = Some(worker);
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        if self.monitor.running() {
            PluginStatus::Busy("正在体检".into())
        } else if let minutes @ 1.. = self.monitor.interval() {
            PluginStatus::Running(format!("每 {minutes} 分钟监测"))
        } else {
            PluginStatus::Idle
        }
    }
    fn can_shutdown(&self) -> Result<(), String> {
        if self.monitor.running() {
            Err("本机体检正在执行，请等本轮完成后再试".into())
        } else {
            Ok(())
        }
    }
    fn shutdown(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.monitor.reset();
            let _ = worker.join();
        }
    }
}

impl Drop for HealthRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn invoke_handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![local_health::local_health, local_health::overview]
}
