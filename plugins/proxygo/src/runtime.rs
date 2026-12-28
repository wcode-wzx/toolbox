//! ProxyGo owns SSH and health workers. No window or tray code lives here.
use crate::{config_path, local_health::Monitor, AppState, Status};
use plugin_api::{PluginRuntime, PluginStatus};
use serde::Serialize;
use std::{
    sync::{mpsc, Arc, RwLockReadGuard},
    thread::{self, JoinHandle},
    time::Duration,
};
use tauri::Manager;

struct ProxyGo {
    state: Arc<AppState>,
    health: Monitor,
    worker: Option<(mpsc::Sender<()>, JoinHandle<()>)>,
}

/// Respect existing auto-connect profiles on first launch. An explicit host
/// preference overrides this check. A corrupt configuration is surfaced at startup.
pub fn default_startup() -> bool {
    let state = AppState::new(config_path());
    state
        .lock_config()
        .map_or(true, |c| c.hosts.iter().any(|host| host.auto_connect))
}

pub fn install(app: &tauri::AppHandle) -> Box<dyn PluginRuntime> {
    let state = Arc::new(AppState::new(config_path()));
    let health = Monitor::default();
    app.manage(state.clone());
    app.manage(health.clone());
    Box::new(ProxyGo {
        state,
        health,
        worker: None,
    })
}

impl AppState {
    // Also check inside the blocking job: it may be scheduled just before disable.
    pub(crate) fn operation(&self) -> Result<RwLockReadGuard<'_, bool>, String> {
        let guard = self.active.read().map_err(|_| "插件状态不可用")?;
        if !*guard {
            return Err("ProxyGo 已停用".into());
        }
        Ok(guard)
    }
}

impl PluginRuntime for ProxyGo {
    fn start(&mut self) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        let mut active = self.state.active.write().map_err(|_| "插件状态不可用")?;
        self.state.restore_tunnels()?;
        let state = self.state.clone();
        let health = self.health.clone();
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("proxygo-monitor".into())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    rx.recv_timeout(Duration::from_millis(500))
                {
                    health.tick();
                    state.monitor_tunnels();
                }
            })
            .map_err(|error| {
                self.state.stop_all_tunnels();
                error.to_string()
            })?;
        self.worker = Some((stop, worker));
        *active = true;
        Ok(())
    }

    fn can_shutdown(&self) -> Result<(), String> {
        if self.state.active.try_write().is_err() || self.health.running() {
            return Err("ProxyGo 正在执行任务，请等本次操作完成后再试".into());
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        if let Ok(mut active) = self.state.active.write() {
            *active = false;
        }
        if let Some((stop, worker)) = self.worker.take() {
            let _ = stop.send(());
            let _ = worker.join();
        }
        self.health.reset();
        self.state.stop_all_tunnels();
    }

    fn status(&self) -> PluginStatus {
        if self.state.active.try_write().is_err() {
            return PluginStatus::Busy("正在执行操作".into());
        }
        if self.health.running() {
            return PluginStatus::Busy("正在体检".into());
        }
        let Ok(tunnels) = self.state.tunnels.lock() else {
            return PluginStatus::Error("隧道状态不可用".into());
        };
        let connected = tunnels
            .values()
            .filter(|t| t.status == Status::Connected)
            .count();
        let pending = tunnels
            .values()
            .filter(|t| matches!(t.status, Status::Connecting | Status::Reconnecting))
            .count();
        if connected + pending > 0 {
            PluginStatus::Running(format!("已连接 {connected} · 连接中 {pending}"))
        } else if tunnels.values().any(|t| t.error.is_some()) {
            PluginStatus::Error("有隧道连接失败".into())
        } else {
            PluginStatus::Idle
        }
    }
}

// Widgets never need SSH host names, credentials, or remote configuration.
#[derive(Default, Serialize)]
pub(crate) struct Overview {
    hosts: usize,
    connected: usize,
    pending: usize,
    up: u64,
    down: u64,
}

#[tauri::command(rename = "proxygo_overview")]
pub(crate) fn overview(state: tauri::State<'_, Arc<AppState>>) -> Result<Overview, String> {
    let mut summary = Overview {
        hosts: state.lock_config()?.hosts.len(),
        ..Default::default()
    };
    for t in state.tunnels.lock().map_err(|_| "隧道状态不可用")?.values() {
        match t.status {
            Status::Connected => {
                summary.connected += 1;
                let sample = t.traffic.snapshot();
                summary.up += sample.up_rate;
                summary.down += sample.down_rate;
            }
            Status::Connecting | Status::Reconnecting => summary.pending += 1,
            _ => {}
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_restarts_and_writes_prevent_disable() {
        let state = Arc::new(AppState::new(
            std::env::temp_dir().join(crate::now_id("absent")),
        ));
        let mut plugin = ProxyGo {
            state: state.clone(),
            health: Monitor::default(),
            worker: None,
        };
        assert!(state.operation().is_err());
        for _ in 0..2 {
            plugin.start().unwrap();
            plugin.start().unwrap();
            let busy = state.operation().unwrap();
            assert!(plugin.can_shutdown().is_err());
            drop(busy);
            assert!(plugin.can_shutdown().is_ok());
            plugin.shutdown();
            assert!(plugin.worker.is_none());
            assert!(state.operation().is_err());
        }
    }
}
