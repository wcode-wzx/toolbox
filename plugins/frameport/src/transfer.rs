//! A camera transaction cannot be interrupted. Apply pause/cancel at file
//! boundaries, including the boundary before launching the external editor.
use crate::{library, App, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::atomic::Ordering};

#[derive(Deserialize)]
struct Selection {
    ids: Vec<String>,
    project: Option<String>,
    local: bool,
    send: bool,
}

#[derive(Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Running,
    Paused,
    Cancelling,
    Cancelled,
    Failed,
    Sending,
    Done,
}

#[derive(Serialize)]
pub(super) struct Job {
    #[serde(skip)]
    project: Option<String>,
    #[serde(skip)]
    files: Vec<(String, String)>,
    #[serde(skip)]
    saved: Vec<String>,
    local: bool,
    send: bool,
    total: usize,
    completed: usize,
    current: String,
    phase: Phase,
    error: String,
}

impl Job {
    pub fn active(&self) -> bool {
        !matches!(self.phase, Phase::Done | Phase::Cancelled)
    }

    pub fn label(&self) -> String {
        let label = match self.phase {
            Phase::Failed => "等待重试",
            Phase::Paused => "已暂停",
            Phase::Cancelling => "正在取消",
            Phase::Sending => "正在导入",
            _ => "正在传输",
        };
        format!("{label} {}/{}", self.completed, self.total)
    }
    fn control(&mut self, op: &str) -> Result<()> {
        self.phase = match (&self.phase, op) {
            (Phase::Running, "pause") => Phase::Paused,
            (Phase::Paused | Phase::Failed, "continue") => Phase::Running,
            (Phase::Running | Phase::Paused | Phase::Failed, "cancel") => Phase::Cancelling,
            _ => return Err("传输状态已变化，请刷新后重试".into()),
        };
        self.error.clear();
        Ok(())
    }
}

impl App {
    pub(super) fn has_job(&self) -> bool {
        self.job.lock().unwrap().as_ref().is_some_and(Job::active)
    }

    fn enqueue(&self, selection: Selection) -> Result<()> {
        let Selection {
            ids,
            local,
            send,
            project,
        } = selection;
        if let Some(name) = &project {
            crate::pixcake::validate(name)?;
            if !send || !self.status.lock().unwrap().pixcake.project.is_empty() {
                return Err("项目状态已变化，请重新选择".into());
            }
        }
        if ids.is_empty()
            || ids.iter().collect::<HashSet<_>>().len() != ids.len()
            || (local && !send)
        {
            return Err("请选择有效且不重复的照片".into());
        }
        let mut files = Vec::with_capacity(ids.len());
        if local {
            let folder = self.folder()?;
            for id in ids {
                let path = library::local(&folder, &id)?;
                let name = path
                    .file_name()
                    .ok_or("本地文件无效")?
                    .to_string_lossy()
                    .into_owned();
                files.push((id, name));
            }
        } else {
            self.remote(|camera| {
                for id in ids {
                    let photo = camera.files.get(&id).ok_or("相机照片已变化，请刷新")?;
                    files.push((id, photo.name.clone()));
                }
                Ok(())
            })?;
        }
        *self.job.lock().unwrap() = Some(Job {
            project,
            total: files.len(),
            completed: 0,
            local,
            send,
            files,
            saved: Vec::new(),
            current: String::new(),
            phase: Phase::Running,
            error: String::new(),
        });
        Ok(())
    }

    pub(super) fn request(&self, op: &str, data: Value) -> Result<Value> {
        if !self.active.load(Ordering::Acquire) {
            return Err("Frameport 已停用".into());
        }
        match op {
            "status" => {
                let mut snapshot = serde_json::to_value(self.status.lock().unwrap().clone())?;
                snapshot["job"] = serde_json::to_value(&*self.job.lock().unwrap())?;
                return Ok(snapshot);
            }
            "pause" | "continue" | "cancel" => {
                self.job
                    .lock()
                    .unwrap()
                    .as_mut()
                    .ok_or("没有传输任务")?
                    .control(op)?;
                return Ok(Value::Null);
            }
            // File downloads and editor handoff go through the job queue only.
            "download" | "pixcake" => return Err("请通过传输任务操作".into()),
            _ => {}
        }
        let _guard = self.operations.lock().unwrap();
        if !self.active.load(Ordering::Acquire) {
            return Err("Frameport 已停用".into());
        }
        let stopping_link = op == "pixcakeLive" && data["enabled"] == false;
        if self.has_job()
            && !stopping_link
            && !matches!(op, "library" | "reveal" | "cacheSize" | "sync")
        {
            return Err("请先完成或取消当前传输".into());
        }
        if op == "enqueue" {
            self.enqueue(serde_json::from_value(data)?)?;
            return Ok(Value::Null);
        }
        self.dispatch(op, data)
    }

    // Only called on the worker under the operations lock. Don't hold the
    // progress lock across disk, PTP or macOS calls.
    pub(super) fn advance(&self) -> bool {
        let mut guard = self.job.lock().unwrap();
        let Some(job) = guard.as_mut() else {
            return false;
        };
        if job.phase == Phase::Cancelling {
            job.phase = Phase::Cancelled;
            return false;
        }
        if job.phase != Phase::Running {
            return false;
        }
        if job.completed == job.total {
            if !job.send {
                job.phase = Phase::Done;
                return false;
            }
            job.phase = Phase::Sending;
            job.current.clear();
            let ids = job.saved.clone();
            let project = job.project.clone();
            drop(guard);
            let result = self.send_photos(&ids, project.as_deref(), false);
            let mut guard = self.job.lock().unwrap();
            let job = guard.as_mut().unwrap();
            if let Err(e) = result {
                job.phase = Phase::Failed;
                job.error = e.to_string();
            } else {
                job.phase = Phase::Done;
            }
            return false;
        }
        let (id, name) = job.files[job.completed].clone();
        job.current = name;
        let local = job.local;
        drop(guard);
        let result = if local {
            Ok(id)
        } else {
            self.dispatch("download", json!({"id":id}))
                .and_then(|value| Ok(value.as_str().ok_or("未返回保存路径")?.to_owned()))
        };
        let mut guard = self.job.lock().unwrap();
        let job = guard.as_mut().unwrap();
        match result {
            Ok(id) => {
                job.completed += 1;
                job.saved.push(id);
            }
            Err(e) if job.phase != Phase::Cancelling => {
                job.error = e.to_string();
                job.phase = if self.status.lock().unwrap().info.is_none() && !local {
                    Phase::Cancelled
                } else {
                    Phase::Failed
                };
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paused_or_cancelled_queue_never_runs_handoff() -> Result<()> {
        let state = App::default();
        state.active.store(true, Ordering::Release);
        *state.job.lock().unwrap() = Some(Job {
            project: None,
            files: vec![("id".into(), "photo.jpg".into())],
            saved: vec![],
            local: true,
            send: true,
            total: 1,
            completed: 0,
            current: String::new(),
            phase: Phase::Running,
            error: String::new(),
        });
        assert!(state.advance());
        state.request("pause", json!({}))?;
        assert!(!state.advance());
        assert!(state.request("disconnect", json!({})).is_err());
        state.request("continue", json!({}))?;
        state.request("cancel", json!({}))?;
        assert!(!state.advance());
        assert!(!state.has_job());
        assert_eq!(
            state.request("status", json!({}))?["job"]["phase"],
            "cancelled"
        );
        Ok(())
    }
    #[test]
    fn invalid_selection_does_not_create_task() {
        let app = App::default();
        app.active.store(true, Ordering::Release);
        for ids in [vec![], vec!["expired"], vec!["1", "1"]] {
            assert!(app
                .request("enqueue", json!({"ids":ids,"local":false,"send":false}))
                .is_err());
            assert!(!app.has_job());
        }
    }
}
