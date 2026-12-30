//! Official optional workers. Only a signed archive can supply executable code.
//! Shell IPC is explicitly scoped by view, and never accepts a path or raw command.
mod package;
pub mod panel;
use crate::marketplace::{self, Mode, Operation, Request};
use native_runtime::client::Client;
pub use package::ID;
use plugin_api::{PluginStatus, StatusSignal};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use toolbox_updater::{atomic, Signed};

#[derive(Serialize, Deserialize, Clone)]
struct Record {
    current: Signed,
    previous: Option<Signed>,
    enabled: bool,
    startup: bool,
    shortcut: String,
    fresh: bool,
}
impl Record {
    fn version(&self) -> String {
        self.current.feed.get(ID).unwrap().version.to_string()
    }
}
#[derive(Default)]
struct State {
    record: Option<Record>,
    client: Option<Client>,
    failure: Option<String>,
}
pub struct Addon {
    root: PathBuf,
    key: String,
    fixture: Option<PathBuf>,
    inbox: PathBuf,
    state: Mutex<State>,
    index: Mutex<()>,
    ui: Mutex<Option<(String, Vec<u8>)>>,
    panel: Mutex<panel::Preferences>,
}
pub fn setup(app: &mut tauri::App, base: &Path, key: String, fixture: Option<PathBuf>) {
    let root = base.join("optional-plugins").join(ID);
    let inbox = fixture.as_ref().unwrap_or(&root).join("inbox");
    let record = fs::read(root.join("installed.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
        .filter(|r| {
            package::artifact(&r.current, &key).is_ok()
                && r.previous
                    .as_ref()
                    .is_none_or(|s| package::artifact(s, &key).is_ok())
        });
    let start = record.as_ref().is_some_and(|r| r.enabled && r.startup);
    app.manage(Addon {
        panel: Mutex::new(panel::Preferences::load(&root)),
        root,
        key,
        fixture,
        inbox,
        state: Mutex::new(State {
            record,
            ..Default::default()
        }),
        index: Mutex::new(()),
        ui: Mutex::default(),
    });
    panel::setup(app);
    if start {
        let app = app.handle().clone();
        std::thread::spawn(move || {
            let _ = app.state::<Addon>().open(&app);
        });
    }
}
impl Addon {
    fn save(&self, r: &Record) -> Result<(), String> {
        atomic(
            &self.root.join("installed.json"),
            &serde_json::to_vec(r).map_err(|_| "无法保存安装记录")?,
            false,
        )
    }
    fn load(
        &self,
        app: &AppHandle,
        record: &Record,
        probe: bool,
    ) -> Result<(Client, Vec<u8>), String> {
        let a = package::artifact(&record.current, &self.key)?;
        let archive = self.archive(a);
        if !archive.metadata().is_ok_and(|m| m.len() == a.size) {
            return Err("插件包缺失或损坏，请重新安装".into());
        }
        let data = fs::read(archive).map_err(|_| "读取已安装插件失败")?;
        let content = package::unpack(a, &self.key, &data)?;
        let path = self.root.join(format!("worker-{}", a.sha256));
        // Reuse only byte-identical executable material from a verified archive.
        if !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == content.worker.len() as u64)
            || !fs::read(&path).is_ok_and(|bytes| bytes == content.worker)
        {
            atomic(&path, &content.worker, true)?;
        }
        let handle = app.clone();
        let client = Client::spawn(
            &path,
            &native_runtime::clipboard(""),
            &record.version(),
            app.state::<StatusSignal>().inner().clone(),
            probe,
            move |value| {
                if value == "changed" {
                    let _ = handle.emit("optional:changed", ID);
                }
            },
        )?;
        if !probe {
            client
                .request(
                    "clipboard_action",
                    json!({"op":"init","root":self.root.join("data"),"fresh":record.fresh}),
                )?
                .wait()?;
        }
        Ok((client, content.ui))
    }
    fn start(&self, app: &AppHandle, s: &mut State) -> Result<(), String> {
        let r = s
            .record
            .as_mut()
            .filter(|r| r.enabled)
            .ok_or("插件未安装或已停用")?;
        if s.client.as_ref().is_some_and(Client::alive) {
            return Ok(());
        }
        let (client, ui) = self.load(app, r, false)?;
        if r.fresh {
            let mut initialized = r.clone();
            initialized.fresh = false;
            self.save(&initialized)?;
            *r = initialized;
        }
        *self.ui.lock().unwrap() = Some((r.version(), ui));
        s.client = Some(client);
        panel::bind(app, r.shortcut.clone());
        s.failure = None;
        Ok(())
    }
    pub fn open(&self, app: &AppHandle) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        let result = self.start(app, &mut s);
        s.failure = result.as_ref().err().cloned();
        result
    }
    fn stop(&self, app: &AppHandle, s: &mut State) {
        *self.ui.lock().unwrap() = None;
        panel::bind(app, "off".into());
        s.client = None;
        s.failure = None;
    }
    pub fn shutdown(&self) {
        *self.ui.lock().unwrap() = None;
        self.state.lock().unwrap().client = None;
    }
    pub fn plugin(&self) -> Option<Value> {
        let s = self.state.lock().unwrap();
        let r = s.record.as_ref()?;
        let mut row = json!(native_runtime::clipboard(""));
        row["version"] = json!(r.version());
        row["external"] = json!(true);
        row["optional"] = json!(true);
        row["available"] = json!(true);
        row["enabled"] = json!(r.enabled);
        row["started"] = json!(s.client.as_ref().is_some_and(Client::alive));
        row["startup"] = json!(r.startup);
        row["error"] = json!(s.failure);
        row["status"] = json!(s.client.as_ref().map(Client::status));
        Some(row)
    }
    pub fn status(&self) -> Option<PluginStatus> {
        self.state
            .try_lock()
            .ok()?
            .client
            .as_ref()
            .map(Client::status)
    }
    fn cleanup(&self, record: Option<&Record>) {
        let keep = record
            .into_iter()
            .flat_map(|r| std::iter::once(&r.current).chain(&r.previous))
            .filter_map(|s| s.feed.get(ID))
            .map(|a| &a.sha256)
            .collect::<Vec<_>>();
        if let Ok(items) = fs::read_dir(&self.root) {
            for f in items.flatten() {
                let name = f.file_name();
                let name = name.to_string_lossy();
                if let Some(hash) = name
                    .strip_prefix("worker-")
                    .or_else(|| name.strip_suffix(".zip"))
                {
                    if hash.len() == 64
                        && hash.bytes().all(|c| c.is_ascii_hexdigit())
                        && !keep.iter().any(|h| **h == hash)
                    {
                        let _ = fs::remove_file(f.path());
                    }
                }
            }
        }
    }
    pub fn manage(&self, app: &AppHandle, req: Request) -> Result<(), String> {
        let mut next = self.state.lock().unwrap().record.clone();
        if next.as_ref().map(Record::version) != req.installed_version {
            return Err("本机版本已变化，请刷新商店".into());
        }
        let replacing = matches!(
            req.action,
            Operation::Install | Operation::Update | Operation::Rollback
        );
        match req.action {
            Operation::Install | Operation::Update => {
                if next.is_some() != matches!(req.action, Operation::Update) {
                    return Err("插件安装状态不匹配".into());
                }
                let signed = self.catalog(Mode::Local)?.ok_or("请先检查插件商店更新")?;
                let a = package::artifact(&signed, &self.key)?;
                if Some(a.version.to_string()) != req.target_version
                    || Some(&a.sha256) != req.hash.as_ref()
                    || next
                        .as_ref()
                        .is_some_and(|r| r.current.feed.get(ID).unwrap().version >= a.version)
                    || a.min_host > crate::updates::host_version()
                {
                    return Err("包信息已改变或版本不兼容".into());
                }
                atomic(&self.archive(a), &self.fetch(a, req.private)?, false)?;
                if let Some(r) = &mut next {
                    r.previous = Some(std::mem::replace(&mut r.current, signed));
                } else {
                    next = Some(Record {
                        current: signed,
                        previous: None,
                        enabled: true,
                        startup: true,
                        shortcut: "shift-v".into(),
                        fresh: true,
                    });
                }
            }
            Operation::Uninstall => {
                if next.take().is_none() {
                    return Err("尚未安装".into());
                }
            }
            Operation::Rollback => {
                let r = next.as_mut().ok_or("尚未安装")?;
                r.current = r.previous.take().ok_or("没有可回滚的版本")?;
            }
            Operation::Disable | Operation::Enable => {
                let r = next.as_mut().ok_or("尚未安装")?;
                r.enabled = matches!(req.action, Operation::Enable);
                if let Some(v) = req.startup {
                    r.startup = v
                }
            }
        }
        if let Some(r) = next.as_ref().filter(|_| replacing) {
            // Check the candidate's identity on inert pipes before touching the current worker.
            if let Err(e) = self.load(app, r, true) {
                self.cleanup(self.state.lock().unwrap().record.as_ref());
                return Err(e);
            }
        }
        let mut s = self.state.lock().unwrap();
        if let Some(c) = &s.client {
            c.idle()?
        }
        let old = s.record.clone();
        let running = s.client.is_some();
        if let Some(mut r) = next {
            if let Some(o) = &old {
                r.shortcut = o.shortcut.clone();
                r.fresh = o.fresh;
            }
            if !replacing && r.enabled && old.as_ref().is_some_and(|o| o.enabled) {
                self.save(&r)?;
                s.record = Some(r);
                return Ok(());
            }
            self.stop(app, &mut s);
            let run = r.enabled && (running || r.startup);
            s.record = Some(r);
            let result = (|| {
                if run {
                    self.start(app, &mut s)?
                }
                self.save(s.record.as_ref().unwrap())
            })();
            if let Err(error) = result {
                self.stop(app, &mut s);
                s.record = old;
                if running {
                    let _ = self.start(app, &mut s);
                }
                self.cleanup(s.record.as_ref());
                return Err(error);
            }
        } else {
            self.stop(app, &mut s);
            let data = self.root.join("data");
            if req.purge {
                *self.panel.lock().unwrap() = panel::Preferences::default();
            }
            if req.purge && data.exists() {
                fs::remove_dir_all(data).map_err(|_| "删除插件本地数据失败，请重试")?;
            }
            fs::remove_file(self.root.join("installed.json")).map_err(|_| "无法移除安装记录")?;
            s.record = None;
        }
        self.cleanup(s.record.as_ref());
        app.state::<StatusSignal>().notify();
        Ok(())
    }
}

fn allowed(view: &str, op: &str) -> bool {
    match view {
        "widget" => matches!(op, "stats" | "pause"),
        "panel" => matches!(
            op,
            "list"
                | "preview"
                | "copy"
                | "stats"
                | "close"
                | "panelLayout"
                | "panelAppearance"
                | "panelDrag"
        ),
        "workspace" => matches!(
            op,
            "list"
                | "preview"
                | "copy"
                | "stats"
                | "settings"
                | "record"
                | "configure"
                | "delete"
                | "clear"
                | "star"
                | "shortcut"
                | "show"
        ),
        _ => false,
    }
}
#[tauri::command]
pub async fn host_optional(
    window: WebviewWindow,
    view: String,
    version: String,
    mut action: Value,
) -> Result<Value, String> {
    let label = window.label();
    if !matches!(
        (label, view.as_str()),
        ("main", "widget" | "workspace") | ("optional-panel", "panel")
    ) {
        return Err("窗口无权访问此操作".into());
    }
    let op = action["op"].as_str().ok_or("缺少操作")?.to_owned();
    if !allowed(&view, &op) {
        return Err("界面未授权此操作".into());
    }
    let app = window.app_handle().clone();
    if op == "close" {
        panel::close(&app, true);
        return Ok(Value::Null);
    }

    tauri::async_runtime::spawn_blocking(move || {
        let addon = app.state::<Addon>();
        let s = addon.state.lock().unwrap();
        if !s
            .record
            .as_ref()
            .is_some_and(|r| r.enabled && r.version() == version)
        {
            return Err("插件版本或状态已变化".into());
        }
        if op == "panelAppearance" {
            panel::configure(&addon, &action)?;
            return Ok(Value::Null);
        }
        if op == "panelLayout" || op == "panelDrag" {
            drop(s);
            if op == "panelLayout" {
                panel::resize(&window, &action)?;
            } else {
                window.start_dragging().map_err(|_| "无法移动面板")?;
            }
            return Ok(Value::Null);
        }
        if op == "show" {
            drop(s);
            panel::show(&app)?;
            return Ok(Value::Null);
        }
        if op == "shortcut" {
            let key = action["key"].as_str().ok_or("快捷键无效")?.to_string();
            let mut r = s.record.clone().unwrap();
            let _job = marketplace::PACKAGE_JOB
                .try_lock()
                .map_err(|_| "插件正在更新")?;
            drop(s);
            panel::change(&app, key.clone())?;
            let old = std::mem::replace(&mut r.shortcut, key);
            if let Err(e) = addon.save(&r) {
                panel::bind(&app, old);
                return Err(e);
            }
            addon.state.lock().unwrap().record = Some(r);
            return Ok(Value::Null);
        }
        if op == "pause" {
            action = json!({"op":"record","enabled":false,"minutes":0})
        }
        let pending = s
            .client
            .as_ref()
            .ok_or("请先启动插件")?
            .request("clipboard_action", action)?;
        let shortcut = s.record.as_ref().unwrap().shortcut.clone();
        drop(s);
        let mut result = pending.wait()?;
        if op == "settings" {
            result["shortcut"] = json!(shortcut);
        }
        if op == "stats" {
            result["shortcutError"] = json!(panel::conflict());
        }
        if matches!(
            op.as_str(),
            "record" | "configure" | "pause" | "clear" | "delete" | "star" | "shortcut"
        ) {
            let _ = app.emit("optional:changed", ID);
        }
        Ok(result)
    })
    .await
    .map_err(|_| "插件任务未完成")?
}

pub fn protocol(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder.register_uri_scheme_protocol("toolbox-ui",|ctx,req|{
        let app=ctx.app_handle();
        let addon=app.state::<Addon>();
        let ui=addon.ui.lock().unwrap();
        let bytes=ui.as_ref().filter(|(v,_)|req.uri().host()==Some("localhost") && req.uri().path()==format!("/{ID}/{v}/index.html")
            && matches!(ctx.webview_label(),"main"|"optional-panel")).map(|(_,ui)|ui.clone());
        tauri::http::Response::builder().status(if bytes.is_some(){200}else{404})
            .header("Content-Type","text/html; charset=utf-8").header("Cache-Control","no-store")
            .header("Content-Security-Policy","default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; object-src 'none'")
            .body(bytes.unwrap_or_default()).unwrap()
    })
}

#[cfg(target_os = "macos")]
fn choose_manifest() -> Option<PathBuf> {
    use std::{
        ffi::{c_char, CStr, OsString},
        os::unix::ffi::OsStringExt,
    };
    unsafe extern "C" {
        fn toolbox_optional_manifest() -> *mut c_char;
        fn toolbox_optional_free(s: *mut c_char);
    }
    unsafe {
        let raw = toolbox_optional_manifest();
        if raw.is_null() {
            return None;
        }
        let file = OsString::from_vec(CStr::from_ptr(raw).to_bytes().to_vec());
        toolbox_optional_free(raw);
        Some(file.into())
    }
}
#[cfg(not(target_os = "macos"))]
fn choose_manifest() -> Option<PathBuf> {
    None
}

#[tauri::command]
pub async fn host_import_optional(app: AppHandle) -> Result<bool, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(choose_manifest());
    })
    .map_err(|_| "无法选择签名清单")?;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = rx.recv().map_err(|_| "选择文件失败")? else {
            return Ok(false);
        };
        let _job = marketplace::PACKAGE_JOB
            .try_lock()
            .map_err(|_| "插件操作进行中")?;
        app.state::<Addon>().import(&path)?;
        Ok(true)
    })
    .await
    .map_err(|_| "读取离线包失败")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_views() {
        assert!(allowed("widget", "stats"));
        assert!(allowed("panel", "copy"));
        for op in ["panelAppearance", "panelLayout", "panelDrag"] {
            assert!(allowed("panel", op));
            assert!(!allowed("widget", op));
            assert!(!allowed("workspace", op));
        }
        for op in [
            "preview",
            "list",
            "copy",
            "record",
            "init",
            "configure",
            "clear",
            "shortcut",
        ] {
            assert!(!allowed("widget", op))
        }
        for op in ["delete", "clear", "record", "init", "configure", "shortcut"] {
            assert!(!allowed("panel", op))
        }
        assert!(!allowed("workspace", "init"));
        assert!(!allowed("unknown", "stats"));
    }
}
