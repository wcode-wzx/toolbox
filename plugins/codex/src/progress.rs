use anyhow::Result;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Step {
    #[default]
    Workspace,
    Client,
    Stop,
    Switch,
    Start,
    Verify,
    Refresh,
}
use Step::*;

const STEPS: [(Step, &str); 7] = [
    (Workspace, "检查本机副本与工作区"),
    (Client, "检查客户端路径与进程"),
    (Stop, "退出已确认的桌面进程"),
    (Switch, "核验登录并同步工作区"),
    (Start, "请求启动桌面客户端"),
    (Verify, "确认桌面进程已出现"),
    (Refresh, "刷新工作区状态"),
];

#[derive(Clone, Copy, Default)]
struct State {
    step: Step,
    skipped: [bool; STEPS.len()],
    cancelled: bool,
}

#[derive(Default, Clone)]
pub(super) struct Progress(Arc<Mutex<State>>);

impl Progress {
    // Cancellation and entry into the first side-effecting step are serialized.
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        if state.step < Stop {
            state.cancelled = true;
        }
    }
    pub(super) fn enter(&self, step: Step) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        anyhow::ensure!(!state.cancelled, "已取消，未退出客户端。");
        let start = state.step as usize + 1;
        if start < step as usize {
            state.skipped[start..step as usize].fill(true);
        }
        state.step = step;
        Ok(())
    }

    pub fn view(&self) -> serde_json::Value {
        let s = *self.0.lock().unwrap();
        serde_json::json!({"step":s.step as usize,"labels":STEPS.map(|(_,label)|label),
            "skipped":s.skipped,"canCancel":s.step<Stop && !s.cancelled})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancel_only_before_first_side_effect_and_show_skips() {
        let progress = Progress::default();
        progress.enter(Client).unwrap();
        progress.cancel();
        assert!(progress.enter(Stop).is_err());
        assert!(progress.enter(Switch).is_err());
        let progress = Progress::default();
        progress.enter(Client).unwrap();
        progress.enter(Switch).unwrap();
        progress.cancel();
        progress.enter(Refresh).unwrap();
        let state = *progress.0.lock().unwrap();
        assert!(!state.cancelled);
        assert_eq!(
            state.skipped,
            [false, false, true, false, true, true, false]
        );
    }
}
