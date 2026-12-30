//! Built-in UI adapters, independently versioned child processes and atomic selection.
use native_runtime::client::Client;
use plugin_api::{PluginManifest, PluginRuntime, PluginStatus, StatusSignal};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Emitter, Manager};
use toolbox_updater::{atomic, Signed};

#[cfg(target_os = "macos")]
pub(crate) mod keyshare;

pub const IDS: [&str; 6] = [
    "proxygo",
    "frameport",
    "codex",
    "health",
    "cache",
    "keyshare",
];
pub fn supported(id: &str) -> bool {
    IDS.contains(&id)
        && manifest(id).supports_current_platform()
        && match id {
            "frameport" => cfg!(feature = "frameport"),
            "codex" => cfg!(feature = "codex"),
            _ => true,
        }
}
pub fn proxy_startup() -> bool {
    let Some(path) = dirs::config_dir().map(|d| d.join("proxygo/config.json")) else {
        return false;
    };
    match fs::read(path) {
        Ok(data) => serde_json::from_slice::<Value>(&data).map_or(true, |v| {
            v["hosts"]
                .as_array()
                .is_none_or(|hosts| hosts.iter().any(|h| h["auto_connect"] == true))
        }),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}
pub fn manifest(id: &str) -> PluginManifest {
    match id {
        "proxygo" => native_runtime::proxygo(env!("BUNDLED_PROXYGO_VERSION")),
        "frameport" => native_runtime::frameport(env!("BUNDLED_FRAMEPORT_VERSION")),
        "codex" => native_runtime::codex(env!("BUNDLED_CODEX_VERSION")),
        "health" => native_runtime::health(env!("BUNDLED_HEALTH_VERSION")),
        "keyshare" => native_runtime::keyshare(env!("BUNDLED_KEYSHARE_VERSION")),
        "cache" => native_runtime::cache(env!("BUNDLED_CACHE_VERSION")),
        _ => unreachable!(),
    }
}
pub fn bundled_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("应用路径无效");
    let parent = exe.parent().unwrap();
    if parent.ends_with("Contents/MacOS")
        || (!cfg!(target_os = "macos")
            && parent
                .join(format!("plugin-health{}", std::env::consts::EXE_SUFFIX))
                .is_file())
    {
        parent.to_path_buf()
    } else {
        PathBuf::from(env!("TOOLBOX_NATIVE_DIR"))
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Selection {
    current: Option<Signed>,
    // A missing current is the bundled copy. A previous version string anchors
    // rollback to the actual bundled version across desktop upgrades.
    previous: Option<Signed>,
    previous_version: Option<String>,
    removed: bool,
    #[serde(default)]
    baseline: Option<String>,
}

pub struct Slot {
    manifest: PluginManifest,
    root: PathBuf,
    bundled: PathBuf,
    key: String,
    selection: Selection,
    client: Option<Client>,
    signal: StatusSignal,
    app: Option<AppHandle>,
    fault: Option<String>,
}
impl Slot {
    fn new(id: &str, root: &Path, bin: &Path, key: &str, app: Option<AppHandle>) -> Self {
        let manifest = manifest(id);
        let root = root.join(id);
        let state = fs::read(root.join("active.json"));
        let mut fault = None;
        let selection = match state {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|_| {
                fault = Some("版本记录损坏，已使用随附版本".into());
                Selection::default()
            }),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    fault = Some(e.to_string())
                }
                Selection::default()
            }
        };
        let signal = app
            .as_ref()
            .map(|app| app.state::<StatusSignal>().inner().clone())
            .unwrap_or_default();
        let mut slot = Self {
            manifest,
            root,
            bundled: bin.join(format!("plugin-{id}{}", std::env::consts::EXE_SUFFIX)),
            key: key.into(),
            selection,
            client: None,
            signal,
            app,
            fault,
        };
        if let Some(signed) = &slot.selection.current {
            if slot.verified_path(signed).is_err() {
                slot.recover();
            } else if !slot.removed()
                && slot.selection.baseline.as_deref() != Some(slot.manifest.version)
            {
                // A newer bundle can supersede a version pinned by an older
                // host. Keep the validated binary as a reversible migration.
                let bundled = semver::Version::parse(slot.manifest.version).expect("Cargo version");
                if slot.checked(signed).is_ok_and(|a| a.version < bundled) {
                    let next = Selection {
                        previous: Some(signed.clone()),
                        previous_version: Some(slot.version()),
                        ..Default::default()
                    };
                    if slot.persist(next).is_err() {
                        slot.fault = Some("无法迁移版本记录，继续使用原插件".into());
                    }
                }
            }
        }
        slot
    }
    fn checked<'a>(&self, signed: &'a Signed) -> Result<&'a toolbox_updater::Artifact, String> {
        signed.check(&self.key, &signed.feed.channel)?;
        let a = signed.feed.get(self.manifest.id).ok_or("插件记录不匹配")?;
        if a.min_host > crate::updates::host_version() {
            return Err("宿主版本过低".into());
        }
        Ok(a)
    }
    fn path(&self, a: &toolbox_updater::Artifact) -> PathBuf {
        self.root.join("versions").join(&a.sha256).join(format!(
            "plugin-{}{}",
            a.id,
            std::env::consts::EXE_SUFFIX
        ))
    }
    pub fn version(&self) -> String {
        self.selection
            .current
            .as_ref()
            .and_then(|s| s.feed.get(self.manifest.id))
            .map(|a| a.version.to_string())
            .unwrap_or_else(|| self.manifest.version.to_owned())
    }
    pub fn removed(&self) -> bool {
        self.selection.removed
    }
    pub fn previous(&self) -> Option<String> {
        self.selection
            .previous_version
            .clone()
            .filter(|v| self.selection.previous.is_some() || v == self.manifest.version)
    }
    pub fn fault(&self) -> Option<String> {
        self.fault.clone()
    }
    fn verified_path(&self, signed: &Signed) -> Result<(PathBuf, String), String> {
        let a = self.checked(signed)?;
        let path = self.path(a);
        a.verify(&self.key, &fs::read(&path).map_err(|_| "插件文件缺失")?)?;
        Ok((path, a.version.to_string()))
    }
    fn spawn(&self, selection: Option<&Signed>, probe: bool) -> Result<Client, String> {
        let (path, version) = if let Some(signed) = selection {
            self.verified_path(signed)?
        } else {
            (self.bundled.clone(), self.manifest.version.to_owned())
        };
        let app = self.app.clone();
        let cache = self.manifest.id == "cache";
        let client = Client::spawn(
            &path,
            &self.manifest,
            &version,
            self.signal.clone(),
            probe,
            move |progress| {
                if let Some(app) = &app {
                    if cache {
                        let _ = app.emit("cache:progress", progress);
                    }
                }
            },
        )?;
        // Probes never connect a tunnel, start a camera or read the account store.
        match self.manifest.id {
            "health" => {
                client.request("health_overview", Value::Null)?.wait()?;
            }
            "proxygo" => {
                client.request("proxygo_overview", Value::Null)?.wait()?;
            }
            "frameport" => {
                client
                    .request("frameport_action", serde_json::json!({"op":"status"}))?
                    .wait()?;
            }
            "codex" => {
                client
                    .request("codex_action", serde_json::json!({"op":"overview"}))?
                    .wait()?;
            }
            _ => {}
        }
        Ok(client)
    }
    fn persist(&mut self, mut next: Selection) -> Result<(), String> {
        next.baseline = Some(self.manifest.version.into());
        atomic(
            &self.root.join("active.json"),
            &serde_json::to_vec(&next).map_err(|e| e.to_string())?,
            false,
        )?;
        let old = std::mem::replace(&mut self.selection, next);
        self.fault = None;
        for signed in [old.current, old.previous].into_iter().flatten() {
            if let Ok(a) = self.checked(&signed) {
                let used = [&self.selection.current, &self.selection.previous]
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.feed.get(self.manifest.id))
                    .any(|b| b.sha256 == a.sha256);
                if !used {
                    let _ = fs::remove_file(self.path(a));
                }
            }
        }
        Ok(())
    }
    fn recover(&mut self) {
        let mut next = Selection::default();
        if let Some(old) = self.selection.previous.as_ref() {
            if self.spawn(Some(old), true).is_ok() {
                next.current = Some(old.clone())
            }
        }
        if self.persist(next).is_err() {
            self.selection = Selection::default()
        }
        self.fault = Some("当前版本校验或启动失败，已回退到可用版本".into());
    }
    fn start(&mut self) -> Result<(), String> {
        if self.removed() {
            return Err("请先安装插件".into());
        }
        if self.client.as_ref().is_some_and(Client::alive) {
            return Ok(());
        }
        let mut result = self.spawn(self.selection.current.as_ref(), false);
        if result.is_err() && self.selection.current.is_some() {
            self.recover();
            result = self.spawn(self.selection.current.as_ref(), false);
        }
        self.client = Some(result?);
        Ok(())
    }
    fn idle(&self) -> Result<(), String> {
        if let Some(client) = &self.client {
            client.idle()?;
            if client.alive() && matches!(self.manifest.id, "proxygo" | "frameport" | "codex") {
                client.request("can_shutdown", Value::Null)?.wait()?;
            }
        }
        Ok(())
    }
    pub fn check_host_change(&self, target: &semver::Version) -> Result<(), String> {
        self.switchable()?;
        if let Some(signed) = &self.selection.current {
            let a = self.checked(signed)?;
            if a.min_host > *target {
                return Err(format!(
                    "请先回滚或卸载{}，当前插件需要 Toolbox {}",
                    self.manifest.name, a.min_host
                ));
            }
        }
        Ok(())
    }
    fn switchable(&self) -> Result<(), String> {
        self.idle()?;
        if self
            .client
            .as_ref()
            .is_some_and(|c| matches!(c.status(), PluginStatus::Running(_)))
        {
            return Err(match self.manifest.id {
                "proxygo" => "请先断开所有隧道再切换版本",
                "frameport" => "请先断开相机再切换版本",
                _ => "请先停止定时监测再切换版本",
            }
            .into());
        }
        Ok(())
    }
    fn switch(&mut self, next: Selection) -> Result<(), String> {
        self.switchable()?;
        // Test the new process before committing. The old process remains alive until the rename succeeds.
        let candidate = if next.removed {
            None
        } else {
            Some(self.spawn(next.current.as_ref(), true)?)
        };
        self.switchable()?;
        self.persist(next)?;
        if self.client.is_some() {
            self.client = candidate
        }
        self.signal.notify();
        Ok(())
    }
    pub fn install(&mut self, signed: Signed, data: &[u8]) -> Result<(), String> {
        self.switchable()?;
        let a = self.checked(&signed)?;
        a.verify(&self.key, data)?;
        let current = self.version();
        if a.version <= current.parse().map_err(|_| "版本号错误")? {
            return Err("只能更新到更高版本".into());
        }
        let path = self.path(a);
        atomic(&path, data, true)?;
        let next = Selection {
            current: Some(signed),
            previous: self.selection.current.clone(),
            previous_version: Some(current),
            removed: false,
            baseline: None,
        };
        let result = self.switch(next);
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    }
    pub fn rollback(&mut self) -> Result<(), String> {
        let expected = self.previous().ok_or("没有可用的回滚版本")?;
        if let Some(p) = &self.selection.previous {
            if self.checked(p)?.version.to_string() != expected {
                return Err("回滚版本不一致".into());
            }
        }
        self.switch(Selection {
            current: self.selection.previous.clone(),
            ..Default::default()
        })
    }
    pub fn remove(&mut self) -> Result<(), String> {
        self.switch(Selection {
            removed: true,
            ..Default::default()
        })
    }
    pub fn restore(&mut self) -> Result<(), String> {
        if !self.removed() {
            return Err("已安装".into());
        }
        self.switch(Selection::default())
    }
}

#[derive(Clone)]
pub struct Runtime(Arc<Mutex<Slot>>);
impl PluginRuntime for Runtime {
    fn start(&mut self) -> Result<(), String> {
        self.0.lock().unwrap().start()
    }
    fn status(&self) -> PluginStatus {
        self.0
            .lock()
            .unwrap()
            .client
            .as_ref()
            .map(Client::status)
            .unwrap_or(PluginStatus::Idle)
    }
    fn can_shutdown(&self) -> Result<(), String> {
        self.0.lock().unwrap().idle()
    }
    fn shutdown(&mut self) {
        self.0.lock().unwrap().client = None;
    }
}

pub struct Hub([Runtime; IDS.len()]);
impl Hub {
    pub fn new(app: &AppHandle, root: &Path, key: &str) -> Self {
        let dir = bundled_dir();
        Self(IDS.map(|id| {
            Runtime(Arc::new(Mutex::new(Slot::new(
                id,
                root,
                &dir,
                key,
                Some(app.clone()),
            ))))
        }))
    }
    fn runtime(&self, id: &str) -> &Runtime {
        &self.0[IDS.iter().position(|&key| key == id).unwrap()]
    }
    pub fn slot(&self, id: &str) -> std::sync::MutexGuard<'_, Slot> {
        self.runtime(id).0.lock().unwrap()
    }
}
pub fn health(app: &AppHandle) -> Box<dyn PluginRuntime> {
    Box::new(app.state::<Hub>().runtime("health").clone())
}
pub fn keyshare(app: &AppHandle) -> Box<dyn PluginRuntime> {
    let runtime = app.state::<Hub>().runtime("keyshare").clone();
    #[cfg(target_os = "macos")]
    keyshare::setup(&runtime);
    Box::new(runtime)
}
pub fn cache(app: &AppHandle) -> Box<dyn PluginRuntime> {
    Box::new(app.state::<Hub>().runtime("cache").clone())
}

pub fn proxygo(app: &AppHandle) -> Box<dyn PluginRuntime> {
    Box::new(app.state::<Hub>().runtime("proxygo").clone())
}
pub fn frameport(app: &AppHandle) -> Box<dyn PluginRuntime> {
    Box::new(app.state::<Hub>().runtime("frameport").clone())
}
pub fn codex(app: &AppHandle) -> Box<dyn PluginRuntime> {
    Box::new(app.state::<Hub>().runtime("codex").clone())
}

pub fn hidden(app: &AppHandle) {
    let runtime = app.state::<Hub>().runtime("frameport").clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(client) = &runtime.0.lock().unwrap().client {
            let _ = client.request("frameport_hidden", Value::Null);
        }
    });
}

#[cfg(target_os = "macos")]
fn keyshare_permissions(result: &mut Value, open_settings: bool) -> Result<(), String> {
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
    }
    if result["access"] != false {
        return Ok(());
    }
    // A preview and an installed release can have the same display name.
    // Report the running bundle, never a guessed /Applications location.
    if let Ok(exe) = std::env::current_exe() {
        let path = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .unwrap_or(&exe);
        result["appPath"] = serde_json::json!(path);
    }
    result["hostAccess"] = Value::Bool(unsafe { AXIsProcessTrusted() });
    if open_settings
        && !std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .status()
            .is_ok_and(|s| s.success())
    {
        return Err("请手动打开「系统设置 → 隐私与安全性 → 辅助功能」".into());
    }
    Ok(())
}

// The registry already checked the command against the manifest and current
// enablement. No arbitrary command names or target paths come from arguments.
pub fn dispatch(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let view = invoke.message.webview();
    if view.label() != "main" {
        invoke.resolver.reject("仅主窗口可调用原生插件");
        return true;
    }
    let command = invoke.message.command().to_owned();
    let tauri::ipc::InvokeBody::Json(args) = invoke.message.payload() else {
        invoke.resolver.reject("插件参数必须为 JSON");
        return true;
    };
    #[cfg(target_os = "macos")]
    if command == "frameport_fullscreen" {
        let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool =
            tauri::generate_handler![frameport_fullscreen];
        return handler(invoke);
    }
    let Some((id, _)) = command.split_once('_') else {
        invoke.resolver.reject("无效命令");
        return true;
    };
    let runtime = view.state::<Hub>().runtime(id).clone();
    let args = args.clone();
    invoke.resolver.respond_async(async move {
        let result = tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
            let pending = {
                let mut slot = runtime.0.lock().map_err(|_| "插件状态不可用")?;
                if slot.client.is_none() {
                    return Err("插件未启动".into());
                }
                slot.start()?;
                slot.client.as_ref().unwrap().request(&command, args)?
            };
            #[cfg(target_os = "macos")]
            if command.starts_with("keyshare_") {
                let mut result = pending.wait()?;
                result["shortcutConflict"] = Value::Bool(keyshare::conflict());
                keyshare_permissions(&mut result, command == "keyshare_access")?;
                return Ok(result);
            }
            pending.wait()
        })
        .await
        .map_err(|_| tauri::ipc::InvokeError::from("插件任务中断"))?;
        result.map_err(Into::into)
    });
    true
}
#[cfg(target_os = "macos")]
#[tauri::command]
fn frameport_fullscreen(window: tauri::WebviewWindow, enabled: bool) -> Result<(), String> {
    window
        .set_simple_fullscreen(enabled)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lost_selection_recovers_and_removed_state_survives_restart() {
        let root = tempfile::tempdir().unwrap();
        let open = || {
            Slot::new(
                "health",
                root.path(),
                Path::new(env!("TOOLBOX_NATIVE_DIR")),
                "invalid",
                None,
            )
        };
        let mut slot = open();
        let signed: Signed =
            serde_json::from_slice(include_bytes!("../../../updates/stable.json")).unwrap();
        slot.persist(Selection {
            current: Some(signed),
            ..Default::default()
        })
        .unwrap();
        let mut slot = open();
        assert!(slot.fault().is_some());
        assert!(slot.selection.current.is_none());
        slot.start().unwrap();
        slot.remove().unwrap();
        let mut slot = open();
        assert!(slot.start().is_err());
        slot.restore().unwrap();
        assert!(!open().removed());
        assert!(slot.rollback().is_err());
    }
}
