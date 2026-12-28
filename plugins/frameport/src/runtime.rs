use crate::{App, Status};
use plugin_api::{Platform, PluginManifest, PluginRuntime, PluginStatus};
use serde_json::Value;
use std::{
    sync::{atomic::Ordering, Arc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, State};

pub fn manifest() -> PluginManifest {
    PluginManifest {
        id: "frameport",
        name: "Frameport",
        version: env!("CARGO_PKG_VERSION"),
        description: "索尼 α6700 无线照片同步、选片与导入",
        entry: Some("frameport"),
        platforms: vec![Platform::Macos],
        capabilities: vec!["camera", "credentials", "background-sync"],
        background: true,
    }
}

struct Frameport {
    state: Arc<App>,
    worker: Option<JoinHandle<()>>,
}

pub fn install(app: &AppHandle) -> Box<dyn PluginRuntime> {
    let state = Arc::new(App::default());
    app.manage(state.clone());
    Box::new(Frameport {
        state,
        worker: None,
    })
}

impl PluginRuntime for Frameport {
    fn start(&mut self) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        let state = self.state.clone();
        state.active.store(true, Ordering::Release);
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
                                Ok(true) => 40,
                                Ok(false) => 850,
                                Err(e) => {
                                    let mut s = state.status.lock().unwrap();
                                    s.busy = false;
                                    s.auto = false;
                                    if s.info.is_some() {
                                        s.error = format!("同步已暂停，请核对存储卡并补下载。{e}");
                                    }
                                    1000
                                }
                            };
                            next_capture = Instant::now() + Duration::from_millis(delay);
                        }
                        if state.has_job() {
                            work = state.advance();
                            // A legacy camera cannot shoot during card access.
                            // A hidden WebView may never poll for completion.
                            if !state.has_job() && state.status.lock().unwrap().browsing {
                                if let Err(e) = state.dispatch("resume", Value::Null) {
                                    state.status.lock().unwrap().error = e.to_string();
                                }
                            }
                        }
                    }
                    thread::park_timeout(Duration::from_millis(if work { 10 } else { 180 }));
                }
            })
            .map_err(|e| e.to_string())?;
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
            worker.thread().unpark();
            let _ = worker.join();
        }
        let _guard = self.state.operations.lock().unwrap();
        self.state.camera.lock().unwrap().take();
        self.state.job.lock().unwrap().take();
        *self.state.status.lock().unwrap() = Status::default();
    }
}

#[tauri::command(rename = "frameport_action")]
async fn action(state: State<'_, Arc<App>>, op: String, data: Value) -> Result<Value, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        state.request(&op, data).map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "相机任务异常中断".to_owned())?
}

#[tauri::command(rename = "frameport_fullscreen")]
fn fullscreen(window: tauri::WebviewWindow, enabled: bool) -> Result<(), String> {
    window
        .set_simple_fullscreen(enabled)
        .map_err(|e| e.to_string())
}

pub fn invoke_handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![action, fullscreen]
}
