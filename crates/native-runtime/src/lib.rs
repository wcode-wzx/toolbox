//! Protocol v1 uses inherited pipes. No listening socket or shared credentials.
use plugin_api::{PluginManifest, PluginRuntime, PluginStatus};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{self, BufRead, Read, Write},
    sync::Arc,
};

pub const API: u32 = 1;
const MAX: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub seq: u64,
    pub command: String,
    pub args: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Frame {
    Ready {
        id: String,
        version: String,
        api: u32,
        capabilities: Vec<String>,
    },
    Status {
        status: PluginStatus,
    },
    Progress {
        progress: Value,
    },
    Reply {
        seq: u64,
        result: Result<Value, String>,
        status: PluginStatus,
    },
}

pub fn receive<T: serde::de::DeserializeOwned>(reader: &mut impl BufRead) -> io::Result<T> {
    let mut data = Vec::new();
    reader.take(MAX as u64 + 1).read_until(b'\n', &mut data)?;
    if data.len() > MAX || data.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "原生插件 IPC 帧无效",
        ));
    }
    Ok(serde_json::from_slice(&data)?)
}
pub fn send(writer: &mut impl Write, frame: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(frame)?;
    line.push(b'\n');
    if line.len() > MAX {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "插件消息过大"));
    }
    writer.write_all(&line)?;
    writer.flush()
}
fn emit(frame: Frame) {
    if send(&mut io::stdout().lock(), &frame).is_err() {
        std::process::exit(1)
    }
}
pub fn progress(value: impl Serialize) {
    emit(Frame::Progress {
        progress: serde_json::json!(value),
    })
}

pub type Job = Box<dyn FnOnce() -> Result<Value, String> + Send>;
pub trait Worker: PluginRuntime + Sync + 'static {
    // Reserve long-running work before reading another command so an immediate
    // cancellation can always see the task it belongs to.
    fn prepare(&self, _command: &str, _args: &Value) -> Result<Option<Job>, String> {
        Ok(None)
    }
    fn call(&self, command: &str, args: Value) -> Result<Value, String>;
}
pub fn serve(
    mut worker: impl Worker,
    manifest: plugin_api::PluginManifest,
    signals: std::sync::mpsc::Receiver<()>,
) -> Result<(), String> {
    worker.start()?;
    let worker = Arc::new(worker);
    emit(Frame::Ready {
        id: manifest.id.into(),
        version: manifest.version.into(),
        api: API,
        capabilities: manifest
            .capabilities
            .iter()
            .map(|s| s.to_string())
            .collect(),
    });
    let observer = Arc::downgrade(&worker);
    std::thread::spawn(move || {
        while signals.recv().is_ok() {
            let Some(observer) = observer.upgrade() else {
                break;
            };
            emit(Frame::Status {
                status: observer.status(),
            })
        }
    });
    let mut input = io::stdin().lock();

    while let Ok(req) = receive::<Request>(&mut input) {
        let reply = |result| {
            emit(Frame::Reply {
                seq: req.seq,
                result,
                status: worker.status(),
            })
        };
        if req.command == "ping" {
            reply(Ok(Value::Null));
            continue;
        }
        if req.command == "can_shutdown" {
            reply(worker.can_shutdown().map(|_| Value::Null));
            continue;
        }
        if req.command == "shutdown" {
            let result = worker.can_shutdown();
            let ok = result.is_ok();
            reply(result.map(|_| Value::Null));
            if ok {
                break;
            }
            continue;
        }
        if !(plugin_api::permissions::allows(&manifest, &req.command)
            || manifest.id == "frameport" && req.command == "frameport_hidden")
        {
            reply(Err("命令未授权".into()));
            continue;
        }
        match worker.prepare(&req.command, &req.args) {
            Err(e) => reply(Err(e)),
            Ok(None) => reply(worker.call(&req.command, req.args)),
            Ok(Some(job)) => {
                let worker = worker.clone();
                std::thread::spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                        .unwrap_or_else(|_| Err("插件任务异常".into()));
                    emit(Frame::Reply {
                        seq: req.seq,
                        result,
                        status: worker.status(),
                    })
                });
            }
        }
    }
    // EOF also tears down tunnels and camera helpers after a host crash.
    // A just-completed reply or status notification can still hold an Arc.
    // Wait for it to leave before closing SSH sessions and the camera bridge.
    let mut worker = worker;
    for _ in 0..100 {
        match Arc::try_unwrap(worker) {
            Ok(mut runtime) => {
                runtime.shutdown();
                break;
            }
            Err(shared) => worker = shared,
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Ok(())
}

pub mod client;
pub fn health(version: &'static str) -> PluginManifest {
    PluginManifest {
        id: "health",
        name: "本机体检",
        version,
        description: "Clash/Mihomo 本机网络、DNS 和分流体检",
        entry: Some("health"),
        platforms: vec![
            plugin_api::Platform::Macos,
            plugin_api::Platform::Windows,
            plugin_api::Platform::Linux,
        ],
        capabilities: vec!["local-network", "diagnostics"],
        background: true,
    }
}

pub fn cache(version: &'static str) -> PluginManifest {
    PluginManifest {
        id: "cache",
        name: "垃圾清理",
        version,
        description: "清理缓存与构建产物，查找大文件",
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

pub fn proxygo(version: &'static str) -> PluginManifest {
    PluginManifest {
        id: "proxygo",
        name: "ProxyGo",
        version,
        description: "SSH 反向代理隧道、远程镜像源体检与 Docker 配置",
        entry: Some("proxygo"),
        platforms: vec![plugin_api::Platform::Macos, plugin_api::Platform::Windows],
        capabilities: vec!["ssh", "network"],
        background: true,
    }
}

pub fn codex(version: &'static str) -> PluginManifest {
    PluginManifest {
        id: "codex",
        name: "Codex 账号管家",
        version,
        description: "多账号切换、额度查看、工作区快照与恢复",
        entry: Some("codex"),
        platforms: vec![plugin_api::Platform::Macos, plugin_api::Platform::Linux],
        capabilities: vec!["credentials", "workspace", "processes"],
        background: false,
    }
}

pub fn frameport(version: &'static str) -> PluginManifest {
    PluginManifest {
        id: "frameport",
        name: "Frameport",
        version,
        description: "索尼 α6700 无线照片同步、选片与导入",
        entry: Some("frameport"),
        platforms: vec![plugin_api::Platform::Macos],
        capabilities: vec!["camera", "credentials", "background-sync"],
        background: true,
    }
}

// Policy only. Neither the worker nor its UI is linked into the desktop app.
pub fn clipboard(version: &'static str) -> PluginManifest {
    PluginManifest {
        id: "clipboard",
        name: "剪贴板",
        version,
        description: "ClipFlow · 搜索、收藏和快速复制本机文本与链接，默认关闭记录",
        entry: None,
        platforms: vec![plugin_api::Platform::Macos],
        capabilities: vec!["clipboard", "local-history", "global-hotkey"],
        background: true,
    }
}

// The host binds Fn+Tab only in this state. The worker owns it while remote.
pub fn keyshare_local_status() -> PluginStatus {
    PluginStatus::Running("已连接 · 控制 Mac".into())
}

pub fn keyshare_remote_status() -> PluginStatus {
    PluginStatus::Running("正在控制 Ubuntu".into())
}

pub fn keyshare(version: &'static str) -> PluginManifest {
    PluginManifest {
        id: "keyshare",
        name: "键鼠共享",
        version,
        description: "用 Mac 键鼠控制局域网内的 Ubuntu 桌面，可双向共享剪贴板",
        entry: Some("keyshare"),
        platforms: vec![plugin_api::Platform::Macos],
        capabilities: vec!["ssh", "input-sharing", "global-hotkey", "clipboard-sharing"],
        background: true,
    }
}
