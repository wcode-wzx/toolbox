use crate::{
    auth,
    model::{Model, Overview},
    native,
    progress::Progress,
};
use anyhow::{Context, Result, ensure};
use plugin_api::{Platform, PluginManifest, PluginRuntime, PluginStatus};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};

pub fn manifest() -> PluginManifest {
    PluginManifest {
        id: "codex",
        name: "Codex 账号管家",
        version: env!("CARGO_PKG_VERSION"),
        description: "多账号切换、额度查看、工作区快照与恢复",
        entry: Some("codex"),
        platforms: vec![Platform::Macos, Platform::Linux],
        capabilities: vec!["credentials", "workspace", "processes"],
        background: false,
    }
}

#[derive(Default)]
struct Service {
    signal: plugin_api::StatusSignal,
    model: Mutex<Option<Model>>,
    state: Mutex<StateInfo>,
}
#[derive(Default)]
struct StateInfo {
    active: bool,
    running: Option<Run>,
    summary: Option<Overview>,
}
#[derive(Clone)]
pub(crate) struct Run {
    op: String,
    pub login: auth::Control,
    pub switch: Progress,
}
impl Run {
    pub fn new(op: &str) -> Self {
        Self {
            op: op.into(),
            login: auth::Control::interactive(),
            switch: Progress::default(),
        }
    }
    fn view(&self) -> Value {
        json!({"op":self.op,"browser":self.login.url().is_some(),"switch":(self.op=="switch").then(||self.switch.view())})
    }
}
struct Running<'a>(&'a Service);
impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().running = None;
        self.0.signal.notify();
    }
}
impl Service {
    fn request(&self, op: &str, data: Value) -> Result<Value> {
        let run = Run::new(op);
        {
            let mut state = self.state.lock().unwrap();
            ensure!(state.active, "账号管家未启动");
            match op {
                "overview" => {
                    return Ok(state.summary.as_ref().map_or(Value::Null, |summary| {
                        summary.view(jiff::Timestamp::now().as_second())
                    }));
                }
                "progress" => return Ok(state.running.as_ref().map(Run::view).unwrap_or_default()),
                "cancel" | "browser" => {
                    let current = state.running.clone().context("操作已结束")?;
                    drop(state);
                    if op == "browser" {
                        native::browser(current.login.url().context("请等待登录地址")?)?;
                    } else {
                        current.login.cancel();
                        current.switch.cancel();
                    }
                    return Ok(Value::Null);
                }
                _ => {}
            }
            ensure!(state.running.is_none(), "请等待当前操作完成");
            state.running = Some(run.clone());
        }
        let _running = Running(self);
        self.signal.notify();
        let mut guard = self
            .model
            .lock()
            .map_err(|_| anyhow::anyhow!("请重新打开账号管家"))?;
        if guard.is_none() {
            ensure!(matches!(op, "scan" | "demo"), "请先刷新账号列表");
            *guard = Some(Model::new(op == "demo")?);
            if op == "demo" {
                let model = guard.as_ref().unwrap();
                self.state.lock().unwrap().summary = Some(model.summary());
                return Ok(model.view());
            }
        }
        let model = guard.as_mut().unwrap();
        let result = model.request(op, data, &run);
        self.state.lock().unwrap().summary = Some(model.summary());
        result
    }
}

struct Runtime(Arc<Service>);
impl PluginRuntime for Runtime {
    fn start(&mut self) -> Result<(), String> {
        self.0.state.lock().unwrap().active = true;
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        if self.0.state.lock().unwrap().running.is_some() {
            PluginStatus::Busy("正在处理".into())
        } else {
            PluginStatus::Idle
        }
    }
    fn can_shutdown(&self) -> Result<(), String> {
        if self.0.state.lock().unwrap().running.is_some() {
            return Err("账号管家正在处理任务，请完成或取消后再退出".into());
        }
        Ok(())
    }
    fn shutdown(&mut self) {
        self.0.state.lock().unwrap().active = false;
        self.0
            .model
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        *self.0.state.lock().unwrap() = StateInfo::default();
    }
}
pub fn install(app: &AppHandle) -> Box<dyn PluginRuntime> {
    let service = Arc::new(Service {
        signal: app.state::<plugin_api::StatusSignal>().inner().clone(),
        ..Service::default()
    });
    app.manage(service.clone());
    Box::new(Runtime(service))
}
#[tauri::command(rename = "codex_action")]
async fn action(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Service>>,
    op: String,
    data: Value,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("仅主窗口可以使用账号管家".into());
    }
    let service = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.request(&op, data).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|_| "账号管家操作中断".to_string())?
}
pub fn invoke_handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![action]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_runtime_discards_demo_and_never_exposes_its_accounts_in_summary() {
        let service = Arc::new(Service::default());
        let mut runtime = Runtime(service.clone());
        assert!(service.request("scan", json!({})).is_err());
        runtime.start().unwrap();
        assert_eq!(service.request("overview", json!({})).unwrap(), Value::Null);
        let model = service.request("demo", json!({})).unwrap();
        assert!(model["demo"].as_bool().unwrap());
        let summary = service.request("overview", json!({})).unwrap();
        assert_eq!(summary["total"], 4);
        assert_eq!(summary["weeklyRemaining"], 221);
        assert_eq!(summary["fiveHourRemaining"], 237);
        assert!(summary.get("windows").is_none());
        assert!(!summary.to_string().contains("example"));
        service.state.lock().unwrap().running = Some(Run::new("switch"));
        assert!(runtime.can_shutdown().is_err());
        assert!(service.request("scan", json!({})).is_err());
        service.request("cancel", json!({})).unwrap();
        assert_eq!(
            service.request("progress", json!({})).unwrap()["switch"]["canCancel"],
            false
        );
        service.state.lock().unwrap().running = None;
        runtime.shutdown();
        assert!(service.model.lock().unwrap().is_none());
        assert!(service.request("overview", json!({})).is_err());
        runtime.start().unwrap();
        assert_eq!(service.request("overview", json!({})).unwrap(), Value::Null);
    }
}
