//! Local Mihomo and Clash health checks as an independent Toolbox plugin.
mod local_health;

use plugin_api::{PluginManifest, PluginRuntime, PluginStatus};
use std::{
    process::Command,
    thread::{self, JoinHandle},
};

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
    native_runtime::health(env!("CARGO_PKG_VERSION"))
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

impl native_runtime::Worker for HealthRuntime {
    fn call(&self, command: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        match command {
            "health_action" => {
                let request =
                    serde_json::from_value(args["request"].clone()).map_err(|_| "体检参数无效")?;
                Ok(serde_json::json!(local_health::local_health(
                    request,
                    &self.monitor
                )?))
            }
            "health_overview" => Ok(serde_json::json!(local_health::overview(&self.monitor)?)),
            _ => Err("未知体检命令".into()),
        }
    }
}

pub fn serve() -> Result<(), String> {
    let (signal, rx) = plugin_api::StatusSignal::channel();
    let mut monitor = local_health::Monitor::default();
    monitor.signal = signal;
    native_runtime::serve(
        HealthRuntime {
            monitor,
            worker: None,
        },
        manifest(),
        rx,
    )
}
