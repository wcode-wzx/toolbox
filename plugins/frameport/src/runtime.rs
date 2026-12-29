use crate::{App, Status};
use plugin_api::{PluginRuntime, PluginStatus};
use serde_json::Value;
use std::{
    sync::{atomic::Ordering, Arc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub fn manifest() -> plugin_api::PluginManifest {
    native_runtime::frameport(env!("CARGO_PKG_VERSION"))
}

struct Frameport {
    state: Arc<App>,
    worker: Option<JoinHandle<()>>,
}

impl App {
    fn wake_worker(&self) {
        if let Some(tx) = self.wake.lock().unwrap().as_ref() {
            let _ = tx.try_send(());
        }
        self.signal.notify();
    }
}

pub fn serve() -> Result<(), String> {
    let (signal, rx) = plugin_api::StatusSignal::channel();
    let state = Arc::new(App {
        signal,
        ..Default::default()
    });
    native_runtime::serve(
        Frameport {
            state,
            worker: None,
        },
        manifest(),
        rx,
    )
}

impl PluginRuntime for Frameport {
    fn start(&mut self) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        let state = self.state.clone();
        state.resume_requested.store(false, Ordering::Release);
        state.active.store(true, Ordering::Release);
        let (wake, rx) = std::sync::mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("frameport-camera".into())
            .spawn(move || {
                let mut next_capture = Instant::now();
                while state.active.load(Ordering::Acquire) {
                    let mut work = false;
                    {
                        let _operation = state.operations.lock().unwrap();
                        if !state.active.load(Ordering::Acquire) {
                            break;
                        }
                        if Instant::now() >= next_capture {
                            let delay = match state.tick() {
                                Ok(true) => {
                                    state.signal.notify();
                                    40
                                }
                                Ok(false) => 850,
                                Err(e) => {
                                    let mut s = state.status.lock().unwrap();
                                    s.busy = false;
                                    s.auto = false;
                                    s.pixcake.live = false;
                                    state.signal.notify();
                                    if s.info.is_some() {
                                        s.error = format!("同步已暂停，请核对存储卡并补下载。{e}");
                                    }
                                    1000
                                }
                            };
                            next_capture = Instant::now() + Duration::from_millis(delay);
                        }
                        let had_job = state.has_job();
                        if had_job {
                            work = state.advance();
                            state.signal.notify();
                        }
                        let hidden = state.resume_requested.swap(false, Ordering::AcqRel);
                        if (had_job || hidden)
                            && !state.has_job()
                            && state.status.lock().unwrap().browsing
                        {
                            state.signal.notify();
                            if let Err(e) = state.dispatch("resume", Value::Null) {
                                state.status.lock().unwrap().error = e.to_string();
                            }
                        }
                    }
                    let syncing = {
                        let s = state.status.lock().unwrap();
                        s.auto && !s.browsing
                    };
                    if work || syncing {
                        let delay = if work {
                            Duration::from_millis(10)
                        } else {
                            next_capture.saturating_duration_since(Instant::now())
                        };
                        if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) =
                            rx.recv_timeout(delay)
                        {
                            break;
                        }
                    } else if rx.recv().is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        *self.state.wake.lock().unwrap() = Some(wake);
        self.worker = Some(worker);
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        if let Some(j) = self
            .state
            .job
            .lock()
            .unwrap()
            .as_ref()
            .filter(|j| j.active())
        {
            return PluginStatus::Busy(j.label());
        }
        let s = self.state.status.lock().unwrap();
        if !s.error.is_empty() {
            PluginStatus::Error("请检查相机连接".into())
        } else if s.busy {
            PluginStatus::Busy("正在接收照片".into())
        } else if s.browsing {
            PluginStatus::Running("正在读卡".into())
        } else if let Some(info) = &s.info {
            PluginStatus::Running(info["model"].as_str().unwrap_or("相机已连接").to_owned())
        } else {
            PluginStatus::Idle
        }
    }
    fn can_shutdown(&self) -> Result<(), String> {
        let _guard = self
            .state
            .operations
            .try_lock()
            .map_err(|_| "Frameport 正在与相机通信，请稍后再试".to_owned())?;
        if self.state.has_job() {
            return Err("Frameport 有未完成的传输，请先完成或取消任务".into());
        }
        Ok(())
    }
    fn shutdown(&mut self) {
        self.state.active.store(false, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            self.state.wake.lock().unwrap().take();
            let _ = worker.join();
        }
        let _guard = self.state.operations.lock().unwrap();
        self.state.camera.lock().unwrap().take();
        self.state.job.lock().unwrap().take();
        *self.state.status.lock().unwrap() = Status::default();
    }
}

impl native_runtime::Worker for Frameport {
    fn prepare(&self, command: &str, args: &Value) -> Result<Option<native_runtime::Job>, String> {
        if command != "frameport_action" {
            return Ok(None);
        }
        let op = args["op"].as_str().ok_or("缺少相机操作")?.to_owned();
        let data = args["data"].clone();
        let state = self.state.clone();
        Ok(Some(Box::new(move || {
            let result = state.request(&op, data).map_err(|e| e.to_string());
            if matches!(
                op.as_str(),
                "demo"
                    | "connect"
                    | "disconnect"
                    | "sync"
                    | "pixcakeLive"
                    | "list"
                    | "more"
                    | "resume"
                    | "enqueue"
                    | "pause"
                    | "continue"
                    | "cancel"
                    | "simulate"
            ) || (result.is_err() && op != "status")
            {
                state.wake_worker();
            }
            result
        })))
    }
    fn call(&self, command: &str, _: Value) -> Result<Value, String> {
        if command != "frameport_hidden" {
            return Err("未知相机命令".into());
        }
        self.state.resume_requested.store(true, Ordering::Release);
        self.state.wake_worker();
        Ok(Value::Null)
    }
}
