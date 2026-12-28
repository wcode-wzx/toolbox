//! ProxyGo owns SSH tunnel workers. No window or tray code lives here.
use crate::{config_path, AppState, Status};
use plugin_api::{PluginRuntime, PluginStatus};
use serde::Serialize;
use std::{
    sync::{mpsc, Arc, RwLockReadGuard},
    thread::{self, JoinHandle},
    time::Duration,
};

struct ProxyGo {
    state: Arc<AppState>,
    worker: Option<JoinHandle<()>>,
}

pub fn serve() -> Result<(), String> {
    let (signal, rx) = plugin_api::StatusSignal::channel();
    let mut state = AppState::new(config_path());
    state.signal = signal;
    native_runtime::serve(
        ProxyGo {
            state: Arc::new(state),
            worker: None,
        },
        crate::manifest(),
        rx,
    )
}
impl native_runtime::Worker for ProxyGo {
    fn prepare(
        &self,
        command: &str,
        args: &serde_json::Value,
    ) -> Result<Option<native_runtime::Job>, String> {
        let state = self.state.clone();
        let command = command.to_owned();
        let args = args.clone();
        Ok(Some(Box::new(move || {
            crate::executor().block_on(crate::dispatch(state, &command, args))
        })))
    }
    fn call(&self, _: &str, _: serde_json::Value) -> Result<serde_json::Value, String> {
        Err("未知命令".into())
    }
}

pub(crate) struct Operation<'a>(RwLockReadGuard<'a, bool>, &'a plugin_api::StatusSignal);
impl Drop for Operation<'_> {
    fn drop(&mut self) {
        if *self.0 {
            self.1.notify();
        }
    }
}

impl AppState {
    pub(crate) fn wake_monitor(&self) {
        if let Some(tx) = self.wake.lock().unwrap().as_ref() {
            let _ = tx.try_send(());
        }
        self.signal.notify();
    }
    // Also check inside the blocking job: it may be scheduled just before disable.
    pub(crate) fn operation(&self) -> Result<Operation<'_>, String> {
        let guard = self.active.read().map_err(|_| "插件状态不可用")?;
        if !*guard {
            return Err("ProxyGo 已停用".into());
        }
        self.signal.notify();
        Ok(Operation(guard, &self.signal))
    }
}

impl PluginRuntime for ProxyGo {
    fn start(&mut self) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        let mut active = self.state.active.write().map_err(|_| "插件状态不可用")?;
        if std::env::args().nth(1).as_deref() != Some("--probe") {
            self.state.restore_tunnels()?;
        } else {
            drop(self.state.lock_config()?);
        }
        let state = self.state.clone();
        let (wake, rx) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("proxygo-monitor".into())
            .spawn(move || {
                let mut previous = (0, 0);
                loop {
                    let counts = state.monitor_tunnels();
                    if counts != previous {
                        state.signal.notify();
                        previous = counts;
                    }
                    if counts == (0, 0) {
                        if rx.recv().is_err() {
                            break;
                        }
                    } else if let Err(mpsc::RecvTimeoutError::Disconnected) =
                        rx.recv_timeout(Duration::from_millis(500))
                    {
                        break;
                    }
                }
            })
            .map_err(|error| {
                self.state.stop_all_tunnels();
                error.to_string()
            })?;
        *self.state.wake.lock().unwrap() = Some(wake);
        self.worker = Some(worker);
        *active = true;
        Ok(())
    }

    fn can_shutdown(&self) -> Result<(), String> {
        if self.state.active.try_write().is_err() {
            return Err("ProxyGo 正在执行任务，请等本次操作完成后再试".into());
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        if let Ok(mut active) = self.state.active.write() {
            *active = false;
        }
        if let Some(worker) = self.worker.take() {
            self.state.wake.lock().unwrap().take();
            let _ = worker.join();
        }
        self.state.stop_all_tunnels();
    }

    fn status(&self) -> PluginStatus {
        if self.state.active.try_write().is_err() {
            return PluginStatus::Busy("正在执行操作".into());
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

pub(crate) fn overview(state: Arc<AppState>) -> Result<Overview, String> {
    let mut summary = Overview {
        hosts: state.lock_config()?.hosts.len(),
        ..Default::default()
    };
    for t in state.tunnels.lock().map_err(|_| "隧道状态不可用")?.values() {
        match t.status {
            Status::Connected => {
                summary.connected += 1;
                let (up, down) = t.traffic.rates();
                summary.up += up;
                summary.down += down;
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
