//! Local cache discovery and cleanup as an independent Toolbox plugin.
mod cache_cleanup;

use plugin_api::{PluginManifest, PluginRuntime, PluginStatus};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{ipc::Invoke, AppHandle, Emitter, Manager, Wry};

#[derive(Default, Clone)]
struct CacheRuntime {
    active: Arc<Mutex<bool>>,
}

impl CacheRuntime {
    // Hold the guard in the blocking worker, even if the IPC future is dropped.
    fn begin_clean(&self) -> Result<MutexGuard<'_, bool>, String> {
        let active = self.active.try_lock().map_err(|_| "正在清理缓存，请稍候")?;
        if !*active {
            return Err("缓存清理已停用".into());
        }
        Ok(active)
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
    let runtime = CacheRuntime::default();
    app.manage(runtime.clone());
    Box::new(runtime)
}

impl PluginRuntime for CacheRuntime {
    fn start(&mut self) -> Result<(), String> {
        *self.active.lock().map_err(|_| "缓存清理状态不可用")? = true;
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        if self.active.try_lock().is_err() {
            PluginStatus::Busy("正在清理缓存".into())
        } else {
            PluginStatus::Idle
        }
    }
    fn can_shutdown(&self) -> Result<(), String> {
        self.active
            .try_lock()
            .map(|_| ())
            .map_err(|_| "正在清理缓存，请等本次操作完成后再试".into())
    }
    fn shutdown(&mut self) {
        if let Ok(mut active) = self.active.lock() {
            *active = false;
        }
    }
}

#[tauri::command(rename = "cache_scan")]
async fn scan() -> Result<cache_cleanup::CacheScan, String> {
    tauri::async_runtime::spawn_blocking(cache_cleanup::scan)
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command(rename = "cache_clean")]
async fn clean(
    request: cache_cleanup::CacheCleanRequest,
    app: AppHandle,
) -> Result<cache_cleanup::CacheCleanResult, String> {
    if request.ids.is_empty() {
        return Err("请先选择缓存项目".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = app.state::<CacheRuntime>();
        let _guard = runtime.begin_clean()?;
        Ok(cache_cleanup::clean_with_progress(request, |progress| {
            let _ = app.emit("cache:progress", progress);
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn invoke_handler() -> impl Fn(Invoke<Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![scan, clean]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_requires_active_plugin_and_blocks_shutdown_and_overlap() {
        let mut runtime = CacheRuntime::default();
        assert!(runtime.begin_clean().is_err());
        runtime.start().unwrap();
        let guard = runtime.begin_clean().unwrap();
        assert!(runtime.begin_clean().is_err());
        assert!(runtime.can_shutdown().is_err());
        assert!(matches!(runtime.status(), PluginStatus::Busy(_)));
        drop(guard);
        runtime.can_shutdown().unwrap();
        runtime.shutdown();
        assert!(runtime.begin_clean().is_err());
        runtime.start().unwrap();
        assert!(runtime.begin_clean().is_ok());
    }
}
