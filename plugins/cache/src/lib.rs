//! Local cache discovery and cleanup as an independent Toolbox plugin.
mod cache_cleanup;
mod discovery;
mod safety;
mod task;

use plugin_api::{PluginManifest, PluginRuntime, PluginStatus};
use std::sync::{Arc, Mutex};
use task::Task;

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
        let mut state = self.0.lock().map_err(|_| "垃圾清理状态不可用")?;
        if !state.active {
            return Err("垃圾清理已停用".into());
        }
        if state.task.is_some() {
            return Err("清理任务正在执行，请稍候".into());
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
    native_runtime::cache(env!("CARGO_PKG_VERSION"))
}

impl PluginRuntime for CacheRuntime {
    fn start(&mut self) -> Result<(), String> {
        self.0.lock().map_err(|_| "垃圾清理状态不可用")?.active = true;
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        if self.0.lock().is_ok_and(|s| s.task.is_some()) {
            PluginStatus::Busy("清理任务执行中".into())
        } else {
            PluginStatus::Idle
        }
    }
    fn can_shutdown(&self) -> Result<(), String> {
        if self
            .0
            .lock()
            .map_err(|_| "垃圾清理状态不可用")?
            .task
            .is_some()
        {
            return Err("清理任务执行中，请先取消或等待完成".into());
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

impl native_runtime::Worker for CacheRuntime {
    fn prepare(
        &self,
        command: &str,
        args: &serde_json::Value,
    ) -> Result<Option<native_runtime::Job>, String> {
        match command {
            "cache_scan" => {
                let options = match args.get("options") {
                    Some(value) => {
                        serde_json::from_value(value.clone()).map_err(|_| "扫描范围无效")?
                    }
                    None => discovery::Options::default(),
                };
                let work = self.begin()?;
                Ok(Some(Box::new(move || {
                    let (scan, plan) = cache_cleanup::scan(&work.task, options)?;
                    let mut state = work.runtime.0.lock().map_err(|_| "垃圾清理状态不可用")?;
                    work.task.check()?;
                    state.plan = Some(plan);
                    Ok(serde_json::json!(scan))
                })))
            }
            "cache_clean" => {
                let request: cache_cleanup::CacheCleanRequest =
                    serde_json::from_value(args["request"].clone()).map_err(|_| "清理参数无效")?;
                if request.ids.is_empty() {
                    return Err("请先选择清理项目".into());
                }
                let work = self.begin()?;
                Ok(Some(Box::new(move || {
                    let plan = work.plan.as_ref().ok_or("扫描结果已失效，请重新扫描")?;
                    let result = plan.clean(request, &work.task, native_runtime::progress)?;
                    Ok(serde_json::json!(result))
                })))
            }
            _ => Ok(None),
        }
    }
    fn call(&self, command: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        match command {
            "cache_reveal" => {
                let id = args["id"].as_str().ok_or("无效的项目")?;
                let scan_id = args["scan_id"].as_u64().ok_or("扫描记录已失效")?;
                let state = self.0.lock().map_err(|_| "清理状态不可用")?;
                state
                    .plan
                    .as_ref()
                    .ok_or("请重新扫描")?
                    .reveal(scan_id, id)?;
                Ok(serde_json::Value::Null)
            }
            "cache_cancel" => {
                let state = self.0.lock().map_err(|_| "垃圾清理状态不可用")?;
                state
                    .task
                    .as_ref()
                    .ok_or("任务尚未开始或已经结束")?
                    .cancel();
                Ok(serde_json::Value::Null)
            }
            _ => Err("未知清理命令".into()),
        }
    }
}

pub fn serve() -> Result<(), String> {
    let (signal, rx) = plugin_api::StatusSignal::channel();
    native_runtime::serve(CacheRuntime(Default::default(), signal), manifest(), rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_before_scan_thread_starts() {
        use native_runtime::Worker;
        let mut runtime = CacheRuntime::default();
        runtime.start().unwrap();
        let job = runtime
            .prepare("cache_scan", &serde_json::Value::Null)
            .unwrap()
            .unwrap();
        assert!(runtime
            .prepare("cache_scan", &serde_json::Value::Null)
            .is_err());
        runtime
            .call("cache_cancel", serde_json::Value::Null)
            .unwrap();
        assert!(job().unwrap_err().contains("取消"));
        runtime.can_shutdown().unwrap();
    }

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
