//! Local cache discovery and cleanup as an independent Toolbox plugin.
mod cache_cleanup;
mod task;

use plugin_api::{PluginManifest, PluginRuntime, PluginStatus};
use std::sync::{Arc, Mutex};
use task::Task;
use tauri::{ipc::Invoke, AppHandle, Emitter, Manager, Wry};

#[derive(Default)]
struct State {
    active: bool,
    task: Option<Arc<Task>>,
    plan: Option<cache_cleanup::Plan>,
}
#[derive(Default, Clone)]
struct CacheRuntime(Arc<Mutex<State>>, plugin_api::StatusSignal);

struct Work {
    runtime: CacheRuntime,
    task: Arc<Task>,
    plan: Option<cache_cleanup::Plan>,
}
impl Drop for Work {
    fn drop(&mut self) {
        if let Ok(mut state) = self.runtime.0.lock() {
            state.task = None;
            self.runtime.1.notify();
        }
    }
}

impl CacheRuntime {
    // Reserve the slot until the blocking worker exits, even if the WebView disappears.
    fn begin(&self) -> Result<Work, String> {
        let mut state = self.0.lock().map_err(|_| "缓存清理状态不可用")?;
        if !state.active {
            return Err("缓存清理已停用".into());
        }
        if state.task.is_some() {
            return Err("缓存任务正在执行，请稍候".into());
        }
        let task = Arc::new(Task::default());
        state.task = Some(task.clone());
        self.1.notify();
        Ok(Work {
            runtime: self.clone(),
            task,
            plan: state.plan.take(),
        })
    }
}

pub fn manifest() -> PluginManifest {
    PluginManifest {
        id: "cache",
        name: "缓存清理",
        version: env!("CARGO_PKG_VERSION"),
        description: "扫描和清理本机开发工具缓存",
        entry: Some("cache"),
        platforms: vec![
            plugin_api::Platform::Macos,
            plugin_api::Platform::Windows,
            plugin_api::Platform::Linux,
        ],
        capabilities: vec!["cache-cleanup", "filesystem"],
        background: false,
    }
}

pub fn install(app: &AppHandle) -> Box<dyn PluginRuntime> {
    let runtime = CacheRuntime(
        Default::default(),
        app.state::<plugin_api::StatusSignal>().inner().clone(),
    );
    app.manage(runtime.clone());
    Box::new(runtime)
}

impl PluginRuntime for CacheRuntime {
    fn start(&mut self) -> Result<(), String> {
        self.0.lock().map_err(|_| "缓存清理状态不可用")?.active = true;
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        if self.0.lock().is_ok_and(|s| s.task.is_some()) {
            PluginStatus::Busy("缓存任务执行中".into())
        } else {
            PluginStatus::Idle
        }
    }
    fn can_shutdown(&self) -> Result<(), String> {
        if self
            .0
            .lock()
            .map_err(|_| "缓存清理状态不可用")?
            .task
            .is_some()
        {
            return Err("缓存任务执行中，请先取消或等待完成".into());
        }
        Ok(())
    }
    fn shutdown(&mut self) {
        if let Ok(mut state) = self.0.lock() {
            state.active = false;
            state.plan = None;
            if let Some(task) = &state.task {
                task.cancel();
            }
        }
    }
}

#[tauri::command(rename = "cache_scan")]
async fn scan(app: AppHandle) -> Result<cache_cleanup::CacheScan, String> {
    let work = app.state::<CacheRuntime>().begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let (scan, plan) = cache_cleanup::scan(&work.task)?;
        let mut state = work.runtime.0.lock().map_err(|_| "缓存清理状态不可用")?;
        work.task.check()?;
        state.plan = Some(plan);
        Ok(scan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename = "cache_cancel")]
fn cancel(runtime: tauri::State<'_, CacheRuntime>) -> Result<(), String> {
    let state = runtime.0.lock().map_err(|_| "缓存清理状态不可用")?;
    state
        .task
        .as_ref()
        .ok_or("任务尚未开始或已经结束")?
        .cancel();
    Ok(())
}

#[tauri::command(rename = "cache_clean")]
async fn clean(
    request: cache_cleanup::CacheCleanRequest,
    app: AppHandle,
) -> Result<cache_cleanup::CacheCleanResult, String> {
    if request.ids.is_empty() {
        return Err("请先选择缓存项目".into());
    }
    let work = app.state::<CacheRuntime>().begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let plan = work.plan.as_ref().ok_or("扫描结果已失效，请重新扫描")?;
        plan.clean(request, &work.task, |progress| {
            let _ = app.emit("cache:progress", progress);
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn invoke_handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![scan, clean, cancel]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_requires_active_plugin_and_blocks_shutdown_and_overlap() {
        let mut runtime = CacheRuntime::default();
        assert!(runtime.begin().is_err());
        runtime.start().unwrap();
        let guard = runtime.begin().unwrap();
        assert!(runtime.begin().is_err());
        assert!(runtime.can_shutdown().is_err());
        assert!(matches!(runtime.status(), PluginStatus::Busy(_)));
        guard.task.cancel();
        assert!(guard.task.check().is_err());
        assert!(runtime.can_shutdown().is_err());
        drop(guard);
        assert!(runtime.begin().unwrap().task.check().is_ok());
        runtime.can_shutdown().unwrap();
        runtime.shutdown();
        assert!(runtime.begin().is_err());
        runtime.start().unwrap();
        assert!(runtime.begin().is_ok());
    }
}
