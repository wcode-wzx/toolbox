//! One reader owns child stdout. Replies are matched by sequence so cancellation
//! does not have to wait for the original operation.
use super::*;
use plugin_api::StatusSignal;
use std::{
    collections::HashMap,
    io::BufReader,
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Mutex,
    },
    time::Duration,
};

type Reply = Result<Value, String>;
#[derive(Default)]
struct State {
    pending: HashMap<u64, mpsc::Sender<Reply>>,
    status: Option<PluginStatus>,
    closed: bool,
}

pub struct Client {
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    state: Arc<Mutex<State>>,
    serial: AtomicU64,
}
impl Client {
    pub fn spawn(
        path: &Path,
        manifest: &PluginManifest,
        version: &str,
        signal: StatusSignal,
        probe: bool,
        progress: impl Fn(Value) + Send + 'static,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(path);
        if probe {
            cmd.arg("--probe");
        }
        cmd.env_remove("TOOLBOX_SIGNING_KEY_PATH")
            .env_remove("APPLE_APP_SPECIFIC_PASSWORD");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动 {} 失败，{e}", manifest.name))?;
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let client = Self {
            stdin: Mutex::new(child.stdin.take().unwrap()),
            child: Mutex::new(child),
            state: state.clone(),
            serial: AtomicU64::new(1),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            if let Ok(hello) = receive::<Frame>(&mut reader) {
                let _ = tx.send(hello);
                while let Ok(frame) = receive::<Frame>(&mut reader) {
                    match frame {
                        Frame::Ready { .. } => break,
                        Frame::Progress { progress: value } => progress(value),
                        Frame::Status { status } => {
                            state.lock().unwrap().status = Some(status);
                            signal.notify()
                        }
                        Frame::Reply {
                            seq,
                            result,
                            status,
                        } => {
                            let mut s = state.lock().unwrap();
                            s.status = Some(status);
                            if let Some(tx) = s.pending.remove(&seq) {
                                let _ = tx.send(result);
                            }
                            signal.notify();
                        }
                    }
                }
            }
            let mut s = state.lock().unwrap();
            s.closed = true;
            s.pending.clear();
            signal.notify();
        });
        let hello = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "原生插件启动失败或握手超时")?;
        match hello {
            Frame::Ready {
                id,
                version: v,
                api: API,
                capabilities,
            } if id == manifest.id && v == version && capabilities == manifest.capabilities => (),
            _ => return Err("原生插件身份、版本、协议或权限不匹配".into()),
        }
        client.request("ping", Value::Null)?.wait()?;
        Ok(client)
    }
    pub fn status(&self) -> PluginStatus {
        let state = self.state.lock().unwrap();
        if state.closed {
            PluginStatus::Error("插件进程已退出，请重新打开".into())
        } else {
            state.status.clone().unwrap_or(PluginStatus::Idle)
        }
    }
    pub fn alive(&self) -> bool {
        !self.state.lock().unwrap().closed
    }
    pub fn idle(&self) -> Result<(), String> {
        let s = self.state.lock().unwrap();
        if !s.closed && (!s.pending.is_empty() || matches!(s.status, Some(PluginStatus::Busy(_)))) {
            return Err("插件任务仍在执行，请稍后重试".into());
        }
        Ok(())
    }
    pub fn request(&self, command: &str, args: Value) -> Result<Pending, String> {
        let seq = self.serial.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        {
            let mut state = self.state.lock().unwrap();
            if state.closed {
                return Err("插件进程已退出".into());
            }
            if state.pending.len() >= 16 {
                return Err("插件正在处理过多请求".into());
            }
            state.pending.insert(seq, tx);
        }
        if send(
            &mut *self.stdin.lock().unwrap(),
            &Request {
                seq,
                command: command.into(),
                args,
            },
        )
        .is_err()
        {
            self.state.lock().unwrap().pending.remove(&seq);
            return Err("无法向插件发送命令".into());
        }
        Ok(Pending {
            rx,
            seconds: if !matches!(command, "ping" | "shutdown" | "can_shutdown") {
                900
            } else {
                5
            },
        })
    }
}
pub struct Pending {
    rx: mpsc::Receiver<Reply>,
    seconds: u64,
}
impl Pending {
    pub fn wait(self) -> Reply {
        self.rx
            .recv_timeout(Duration::from_secs(self.seconds))
            .map_err(|_| "原生插件超时或连接中断")?
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if self.alive() {
            let _ = self.request("shutdown", Value::Null);
            for _ in 0..60 {
                if matches!(self.child.get_mut().unwrap().try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let child = self.child.get_mut().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}
