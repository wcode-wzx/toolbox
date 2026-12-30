use native_runtime::Worker;
use plugin_api::{PluginRuntime, PluginStatus, StatusSignal};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

#[cfg(target_os = "macos")]
mod mac;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Edge {
    Left,
    Right,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    destination: String,
    edge: Edge,
    #[serde(default = "share_by_default")]
    clipboard: bool,
}

fn share_by_default() -> bool {
    true
}

impl Target {
    fn validate(&self) -> Result<(), String> {
        let dest = &self.destination;
        // Accept SSH aliases or user@host. Ports and identities belong in SSH config.
        if dest.len() > 255
            || dest.matches('@').count() > 1
            || dest.split('@').any(|s| {
                s.is_empty()
                    || s.starts_with('-')
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            })
        {
            return Err("请输入 SSH 别名或 用户名@主机，端口请在 SSH 配置中设置".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Idle,
    Connecting,
    Local,
    Remote,
    Permission,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Clipboard {
    #[default]
    Off,
    Starting,
    On,
    Unavailable,
    Failed,
}

struct Snapshot {
    phase: Phase,
    target: Option<Target>,
    error: Option<&'static str>,
    // Last direct Quartz check, together with the AX state at the time.
    // Discard it when the system setting changes.
    verified: Option<(bool, bool)>,
    switch_requested: bool,
    bidirectional: bool,
    clipboard: Clipboard,
    clipboard_generation: u64,
}

impl Snapshot {
    fn available(&self, trusted: bool) -> bool {
        if matches!(self.phase, Phase::Local | Phase::Remote) {
            return true;
        }
        match self.verified {
            Some((previous, allowed)) if previous == trusted => allowed,
            _ => trusted,
        }
    }
}

#[derive(Clone)]
struct State {
    current: Arc<Mutex<Snapshot>>,
    signal: StatusSignal,
}
impl State {
    fn update(&self, phase: Phase, error: Option<&'static str>) {
        let mut status = self.current.lock().unwrap();
        // Start exactly once after the keyboard session is established. A
        // pointer crossing or a later status refresh must not undo a stop.
        if status.phase == Phase::Connecting
            && matches!(phase, Phase::Local | Phase::Remote)
            && status.target.as_ref().is_some_and(|t| t.clipboard)
        {
            status.clipboard_generation += 1;
            status.clipboard = Clipboard::Starting;
        }
        status.phase = phase;
        status.switch_requested = false;
        if !matches!(phase, Phase::Local | Phase::Remote) {
            status.bidirectional = false;
            status.clipboard = Clipboard::Off;
            status.clipboard_generation += 1;
        }
        status.error = error;
        self.signal.notify();
    }
}

struct Task {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}
struct Service {
    state: State,
    task: Mutex<Option<Task>>,
}

impl Service {
    fn new(signal: StatusSignal) -> Self {
        Self {
            state: State {
                current: Arc::new(Mutex::new(Snapshot {
                    phase: Phase::Idle,
                    target: None,
                    error: None,
                    verified: None,
                    switch_requested: false,
                    bidirectional: false,
                    clipboard: Clipboard::Off,
                    clipboard_generation: 0,
                })),
                signal,
            },
            task: Mutex::default(),
        }
    }
    fn connect(&self, target: Target) -> Result<(), String> {
        target.validate()?;
        let mut task = self.task.lock().unwrap();
        if let Some(t) = task.as_ref() {
            if !t.handle.is_finished() {
                return Err("已有连接，请先断开".into());
            }
        }
        if let Some(old) = task.take() {
            let _ = old.handle.join();
        }
        // Don't use a stale UI snapshot or AX trust as a proxy for the actual
        // operation. macOS must allow both active taps before we start SSH.
        if !self.verify_access() {
            access(true);
            self.state.update(
                Phase::Permission,
                Some("Mac 未允许当前进程接管键鼠，尚未连接 Ubuntu。请检查下方的授权路径。"),
            );
            return Ok(());
        }
        let state = self.state.clone();
        {
            let mut current = state.current.lock().unwrap();
            current.phase = Phase::Connecting;
            current.target = Some(target.clone());
            current.error = None;
        }
        state.signal.notify();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let handle = thread::Builder::new()
            .name("keyshare".into())
            .spawn(move || {
                let result = session(target, &state, &cancel);
                if let Err(message) = result {
                    state.update(Phase::Error, Some(message));
                } else {
                    state.update(Phase::Idle, None);
                }
            })
            .map_err(|_| {
                self.state.update(Phase::Error, Some("无法创建共享线程"));
                "无法创建共享线程"
            })?;
        *task = Some(Task { stop, handle });
        Ok(())
    }
    fn verify_access(&self) -> bool {
        let trusted = access(false);
        let allowed = can_capture();
        let mut current = self.state.current.lock().unwrap();
        current.verified = Some((trusted, allowed));
        allowed
    }
    fn disconnect(&self) {
        let mut task = self.task.lock().unwrap();
        if let Some(t) = task.take() {
            t.stop.store(true, Ordering::Release);
            let _ = t.handle.join();
        }
        self.state.update(Phase::Idle, None);
    }
}

#[cfg(target_os = "macos")]
use mac::{access, can_capture, session};
#[cfg(not(target_os = "macos"))]
fn can_capture() -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
fn access(_: bool) -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
fn session(_: Target, _: &State, _: &AtomicBool) -> Result<(), &'static str> {
    Err("仅支持 macOS")
}

impl PluginRuntime for Service {
    fn start(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        match self.state.current.lock().unwrap().phase {
            Phase::Idle => PluginStatus::Idle,
            Phase::Connecting => PluginStatus::Running("正在连接 Ubuntu".into()),
            Phase::Local => native_runtime::keyshare_local_status(),
            Phase::Remote => native_runtime::keyshare_remote_status(),
            Phase::Permission => PluginStatus::Error("请检查 Mac 键鼠权限".into()),
            Phase::Error => PluginStatus::Error("共享已停止，请检查连接".into()),
        }
    }
    fn shutdown(&mut self) {
        self.disconnect()
    }
}
impl Worker for Service {
    fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        match command {
            "keyshare_connect" => {
                self.connect(serde_json::from_value(args).map_err(|_| "连接参数无效")?)?
            }
            "keyshare_switch" => {
                let mut current = self.state.current.lock().unwrap();
                if current.phase != Phase::Local {
                    return Err("请在已连接且控制 Mac 时切换".into());
                }
                current.switch_requested = true;
            }
            "keyshare_disconnect" => self.disconnect(),
            "keyshare_clipboard" => {
                let enabled = args
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("请选择是否共享剪贴板")?;
                let mut current = self.state.current.lock().unwrap();
                if !matches!(current.phase, Phase::Local | Phase::Remote) {
                    return Err("请先连接 Ubuntu".into());
                }
                if !enabled || !matches!(current.clipboard, Clipboard::Starting | Clipboard::On) {
                    current.clipboard_generation += 1;
                    current.clipboard = if enabled {
                        Clipboard::Starting
                    } else {
                        Clipboard::Off
                    };
                }
            }
            "keyshare_access" => {
                if !self.verify_access() {
                    access(true);
                }
            }
            "keyshare_status" if args.get("verify") == Some(&Value::Bool(true)) => {
                self.verify_access();
            }
            "keyshare_status" => (),
            _ => return Err("未知命令".into()),
        }
        let trusted = access(false);
        let mut current = self.state.current.lock().unwrap();
        if current
            .verified
            .is_some_and(|(was_trusted, _)| was_trusted != trusted)
        {
            current.verified = None;
        }
        let available = current.available(trusted);
        if available && current.phase == Phase::Permission {
            current.phase = Phase::Idle;
            current.error = None;
            self.state.signal.notify();
        }
        Ok(
            json!({"phase":current.phase,"target":current.target,"error":current.error,"access":available,
                "bidirectional":current.bidirectional,
                "clipboard":current.clipboard,
                "workerPath": if available {None} else {std::env::current_exe().ok()}}),
        )
    }
}

fn main() -> Result<(), String> {
    let (signal, rx) = StatusSignal::channel();
    native_runtime::serve(
        Service::new(signal),
        native_runtime::keyshare(env!("CARGO_PKG_VERSION")),
        rx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_ssh_destinations() {
        let valid = |destination: &str| {
            Target {
                destination: destination.into(),
                edge: Edge::Right,
                clipboard: true,
            }
            .validate()
            .is_ok()
        };
        for good in ["dev-box", "alice@ubuntu.local", "user_1@192.168.1.20"] {
            assert!(valid(good))
        }
        for bad in [
            "",
            "@host",
            "me@",
            "a@b@c",
            "-p",
            "a@-t",
            "u@host:22",
            "a b",
            "a\nb",
            "x;pwd",
            "$(id)",
        ] {
            assert!(!valid(bad));
        }
        assert!(!valid(&"a".repeat(256)));
    }

    #[test]
    fn direct_permission_check_overrides_ax_until_settings_change() {
        let mut snap = Snapshot {
            phase: Phase::Idle,
            target: None,
            error: None,
            verified: None,
            switch_requested: false,
            bidirectional: false,
            clipboard: Clipboard::Off,
            clipboard_generation: 0,
        };
        assert!(!snap.available(false));
        snap.verified = Some((false, true));
        assert!(snap.available(false));
        snap.verified = Some((true, false));
        assert!(!snap.available(true));
        snap.verified = Some((false, false));
        assert!(snap.available(true));
    }

    #[test]
    fn clipboard_defaults_on_only_after_connect_and_respects_opt_out() {
        let service = Service::new(StatusSignal::default());
        let toggle = |enabled| service.call("keyshare_clipboard", json!({"enabled":enabled}));
        let status = || service.call("keyshare_status", Value::Null).unwrap()["clipboard"].clone();
        let connect = |args| {
            let mut current = service.state.current.lock().unwrap();
            current.target = Some(serde_json::from_value(args).unwrap());
            current.phase = Phase::Connecting;
        };
        assert!(toggle(true).is_err());
        connect(json!({"destination":"test","edge":"right"}));
        assert_eq!(status(), "off");
        service.state.update(Phase::Local, None);
        assert_eq!(status(), "starting");
        assert!(service
            .call("keyshare_clipboard", json!({"enabled":"yes"}))
            .is_err());
        service.state.update(Phase::Remote, None);
        assert_eq!(status(), "starting");
        assert_eq!(toggle(false).unwrap()["clipboard"], "off");
        service.state.update(Phase::Local, None);
        assert_eq!(status(), "off");
        service.disconnect();
        connect(json!({"destination":"test","edge":"left","clipboard":false}));
        service.state.update(Phase::Local, None);
        assert_eq!(status(), "off");
        assert_eq!(toggle(true).unwrap()["clipboard"], "starting");
        service.state.update(Phase::Error, Some("disconnected"));
        assert_eq!(status(), "off");
        connect(json!({"destination":"test","edge":"right"}));
        service.state.update(Phase::Error, Some("unreachable"));
        assert_eq!(status(), "off");
    }

    #[test]
    fn manual_switch_is_scoped_to_one_connected_session() {
        let service = Service::new(StatusSignal::default());
        assert!(service.call("keyshare_switch", Value::Null).is_err());
        service.state.update(Phase::Local, None);
        service.call("keyshare_switch", Value::Null).unwrap();
        assert!(service.state.current.lock().unwrap().switch_requested);
        // A requested transfer must not announce success before the input loop confirms it.
        assert_eq!(service.status(), native_runtime::keyshare_local_status());
        service.disconnect();
        service.state.update(Phase::Local, None);
        assert!(!service.state.current.lock().unwrap().switch_requested);
        service.state.update(Phase::Remote, None);
        assert_eq!(service.status(), native_runtime::keyshare_remote_status());
        assert!(service.call("keyshare_switch", Value::Null).is_err());
    }

    #[test]
    fn lifecycle_and_private_status() {
        let mut service = Service::new(StatusSignal::default());
        service.start().unwrap();
        service.start().unwrap();
        assert_eq!(service.status(), PluginStatus::Idle);
        service.state.current.lock().unwrap().target = Some(Target {
            destination: "alice@desktop".into(),
            edge: Edge::Left,
            clipboard: true,
        });
        for phase in [Phase::Connecting, Phase::Local, Phase::Remote, Phase::Error] {
            service.state.update(phase, Some("private failure"));
            let summary = serde_json::to_string(&service.status()).unwrap();
            assert!(!summary.contains("alice") && !summary.contains("private"));
        }
        assert!(service
            .call(
                "keyshare_connect",
                json!({"destination":"-t","edge":"left"})
            )
            .is_err());
        assert!(service
            .call(
                "keyshare_connect",
                json!({"destination":"box","edge":"left","cmd":"ignored"})
            )
            .is_err());
        service.shutdown();
        service.start().unwrap();
        assert_eq!(service.status(), PluginStatus::Idle);
        assert!(service.state.current.lock().unwrap().error.is_none());
    }

    #[test]
    fn cancel_joins_and_blocks_duplicate_session() {
        let service = Service::new(StatusSignal::default());
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let handle = thread::spawn(move || {
            while !cancel.load(Ordering::Acquire) {
                thread::park_timeout(std::time::Duration::from_millis(5))
            }
        });
        *service.task.lock().unwrap() = Some(Task {
            stop: stop.clone(),
            handle,
        });
        let result = service.connect(Target {
            destination: "host".into(),
            edge: Edge::Left,
            clipboard: true,
        });
        assert_eq!(result.unwrap_err(), "已有连接，请先断开");
        service.disconnect();
        assert!(stop.load(Ordering::Acquire));
        assert!(service.task.lock().unwrap().is_none());
    }
}
