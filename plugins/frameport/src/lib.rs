//! Frameport camera engine. Only Rust may choose staging paths and access Keychain.
#![cfg(target_os = "macos")]

mod runtime;
mod transfer;
pub use runtime::{manifest, serve};
mod cache;
mod credentials;
mod legacy;
mod library;
mod pixcake;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdout, Command, Stdio},
    sync::{atomic::AtomicBool, Mutex},
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Photo {
    id: String,
    name: String,
    taken: String,
    size: u64,
}

struct Bridge {
    _directory: tempfile::TempDir,
    child: Child,
    reader: BufReader<ChildStdout>,
    lost: bool,
    identity: String,
    files: std::collections::HashMap<String, Photo>,
}
impl Bridge {
    fn start() -> Result<Self> {
        // Ship the exact bridge in the signed plugin. Never search PATH or
        // trust a neighbouring executable when loading a downloaded worker.
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("frameport-bridge");
        std::fs::write(
            &path,
            include_bytes!(concat!(env!("OUT_DIR"), "/frameport-bridge")),
        )?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
        let mut child = Command::new(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("无法启动相机桥 {}，{e}", path.display()))?;
        let reader = BufReader::new(child.stdout.take().unwrap());
        Ok(Self {
            _directory: directory,
            child,
            reader,
            lost: false,
            identity: "demo".into(),
            files: Default::default(),
        })
    }
    fn list(&mut self, op: &str) -> Result<Value> {
        let result = self.call(json!({"op":op}))?;
        if op != "more" {
            self.files.clear()
        }
        if op != "resume" {
            for row in result
                .as_array()
                .or_else(|| result["items"].as_array())
                .ok_or("相机列表无效")?
            {
                let p: Photo = serde_json::from_value(row.clone())?;
                self.files.insert(p.id.clone(), p);
            }
        }
        Ok(result)
    }

    fn image(
        &mut self,
        mut cache: Option<&mut cache::Cache>,
        id: &str,
        op: &str,
        folder: &std::path::Path,
    ) -> Result<Value> {
        let p = self.files.get(id).ok_or("照片列表已变化，请刷新")?.clone();
        if op == "small" {
            let key = cache::key(&self.identity, &p, op)?;
            if let Some(url) = cache
                .as_mut()
                .and_then(|c| c.get(&key, None))
                .and_then(|p| std::fs::read_to_string(p).ok())
            {
                return Ok(json!(url));
            }
            let b = self.call(json!({"op":"thumb","id":id}))?;
            let url = library::camera_preview(b.as_str().ok_or("此照片没有预览")?, false)?;
            if let (Some(c), Ok(mut tmp)) = (cache, tempfile::NamedTempFile::new()) {
                if tmp.write_all(url.as_bytes()).is_ok() {
                    let _ = c.put(&key, tmp.path());
                }
            }
            return Ok(json!(url));
        }
        let key = cache::key(&self.identity, &p, "original")?;
        let tmp;
        let path = if let Some(hit) = cache.as_mut().and_then(|c| c.get(&key, Some(p.size))) {
            hit
        } else {
            tmp = tempfile::tempdir()?;
            let file = library::stage(tmp.path())?;
            let received: Photo = serde_json::from_value(
                self.call(json!({"op":"download","id":id,"target":file.path()}))?,
            )?;
            if received != p {
                return Err("相机照片已变化，请刷新".into());
            }
            let source = library::original_path(tmp.path(), file, &p)?;
            if let Some(c) = cache {
                let _ = c.put(&key, &source);
            }
            source
        };
        match op {
            "download" => Ok(json!(library::archive(folder, &path, &p)?)),
            "prefetch" => Ok(Value::Null),
            _ => Ok(json!(library::preview(&path, true)?)),
        }
    }
    fn call(&mut self, request: Value) -> Result<Value> {
        self.lost = true;
        let stdin = self.child.stdin.as_mut().ok_or("相机连接已关闭")?;
        serde_json::to_writer(&mut *stdin, &request)?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err("相机通信进程已退出".into());
        }
        let mut response: Value = serde_json::from_str(&line)?;
        self.lost = response["lost"] == true;
        if let Some(msg) = response["error"].as_str() {
            return Err(msg.to_owned().into());
        }
        Ok(response["data"].take())
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        for _ in 0..25 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default, Serialize, Clone)]
struct Status {
    pixcake: pixcake::PixCake,
    info: Option<Value>,
    demo: bool,
    auto: bool,
    revision: u64,
    last: String,
    error: String,
    busy: bool,
    browsing: bool,
}
#[derive(Default)]
struct App {
    active: AtomicBool,
    resume_requested: AtomicBool,
    wake: Mutex<Option<std::sync::mpsc::SyncSender<()>>>,
    signal: plugin_api::StatusSignal,
    operations: Mutex<()>,
    job: Mutex<Option<transfer::Job>>,
    camera: Mutex<Option<Bridge>>,
    status: Mutex<Status>,
    cache: std::sync::OnceLock<Mutex<Option<cache::Cache>>>,
}
fn root(demo: bool) -> Result<PathBuf> {
    Ok(dirs::picture_dir()
        .ok_or("无法定位 Mac 图片目录")?
        .join(if demo { "Frameport-Demo" } else { "Frameport" }))
}
fn transfer(c: &mut Bridge, folder: &std::path::Path, id: Option<&str>) -> Result<String> {
    let tmp = library::stage(folder)?;
    let data = c.call(
        json!({"op":if id.is_some(){"download"}else{"capture"},"id":id,"target":tmp.path()}),
    )?;
    library::finish(folder, tmp, &serde_json::from_value(data)?)
}
impl App {
    fn cache(&self) -> std::sync::MutexGuard<'_, Option<cache::Cache>> {
        self.cache
            .get_or_init(|| Mutex::new(cache::open().ok()))
            .lock()
            .unwrap()
    }
    fn remote<T>(&self, operation: impl FnOnce(&mut Bridge) -> Result<T>) -> Result<T> {
        let mut guard = self.camera.lock().unwrap();
        let camera = guard.as_mut().ok_or("请先连接相机")?;
        let result = operation(camera);
        if camera.lost {
            let mut status = self.status.lock().unwrap();
            status.info = None;
            status.browsing = false;
            status.auto = false;
            status.pixcake = Default::default();
            status.error = "与相机的连接已断开，请检查 Wi-Fi 或唤醒相机后重连".into();
            drop(status);
            guard.take();
        }
        result
    }
    fn folder(&self) -> Result<PathBuf> {
        root(self.status.lock().unwrap().demo)
    }
    fn tick(&self) -> Result<bool> {
        let syncing = {
            let status = self.status.lock().unwrap();
            status.auto && !status.browsing
        };
        if !syncing {
            return Ok(false);
        }
        let saved = self.remote(|c| {
            if !self.status.lock().unwrap().auto || c.call(json!({"op":"pending"}))? != true {
                return Ok(None);
            }
            self.status.lock().unwrap().busy = true;
            self.signal.notify();
            let id = transfer(c, &self.folder()?, None)?;
            let mut status = self.status.lock().unwrap();
            status.busy = false;
            status.revision += 1;
            status.last = id.clone();
            Ok(Some(id))
        })?;
        let Some(id) = saved else { return Ok(false) };
        if let Err(e) = self.send_photos(&[id], None, true) {
            let mut s = self.status.lock().unwrap();
            s.pixcake.live = false;
            s.pixcake.error = format!("像素蛋糕联动已暂停，照片已保存到本地，可手动导入。{e}");
        }
        Ok(true)
    }
    fn dispatch(&self, op: &str, mut data: Value) -> Result<Value> {
        let id = data["id"].as_str().unwrap_or_default();
        let large = data["large"] == true;
        match op {
            "profile" => credentials::profile(),
            "legacyReviews" => legacy::reviews(),
            "forget" => credentials::forget(),

            "discover" => Bridge::start()?.call(json!({"op":"discover"})),
            "demo" | "connect" => {
                let mut guard = self.camera.lock().unwrap();
                if guard.is_some() {
                    return Err("请先断开当前相机".into());
                }
                let mut camera = Bridge::start()?;
                if !data.is_object() {
                    return Err("无效的相机参数".into());
                }
                let info = if op == "demo" {
                    camera.call(json!({"op":"demo"}))?
                } else {
                    let remember = data["remember"] == true;
                    let paused = data["pauseSync"] == true;
                    let mut login = credentials::Login::parse(data)?;
                    login.resolve()?;
                    camera.identity = login.public()["fingerprint"].as_str().unwrap().to_string();
                    let mut response = camera.call(login.for_bridge())?;
                    use sha2::Digest;
                    response["source"] = json!(library::hex(&sha2::Sha256::digest(
                        camera.identity.as_bytes()
                    )));
                    response["pauseSync"] = json!(paused);
                    if remember {
                        match login.save() {
                            Ok(()) => response["saved"] = login.public(),
                            Err(err) => response["saveError"] = json!(err.to_string()),
                        }
                    }
                    response
                };
                *guard = Some(camera);
                let mut status = self.status.lock().unwrap();
                *status = Status {
                    info: Some(info.clone()),
                    demo: op == "demo",
                    auto: info["dual"] == true && info["pauseSync"] != true,
                    ..Default::default()
                };
                Ok(info)
            }
            "disconnect" => {
                let mut guard = self.camera.lock().unwrap();
                *self.status.lock().unwrap() = Status::default();
                guard.take();
                Ok(Value::Null)
            }
            "pixcakeLive" => {
                self.set_link(
                    data["enabled"].as_bool().ok_or("缺少联动开关")?,
                    data["project"].as_str().unwrap_or_default(),
                )?;
                Ok(Value::Null)
            }
            "sync" => {
                let mut status = self.status.lock().unwrap();
                if !status.info.as_ref().is_some_and(|i| i["dual"] == true) {
                    return Err("请在相机中选择「目的地+拍摄装置」并重连".into());
                }
                status.auto = data["enabled"] == true;
                if !status.auto {
                    status.pixcake.live = false;
                }
                status.error.clear();
                Ok(json!(status.auto))
            }
            "list" | "more" | "resume" => {
                let result = self.remote(|c| c.list(op));
                let mut status = self.status.lock().unwrap();
                if result.is_ok() {
                    status.browsing =
                        op != "resume" && status.info.as_ref().is_some_and(|i| i["legacy"] == true);
                }
                result
            }
            "simulate" | "health" => self.remote(|c| c.call(json!({"op":op}))),
            "delete" if data["confirmed"] == true => {
                let ids: Vec<String> = serde_json::from_value(data["ids"].take())?;
                self.remote(|c| {
                    c.files.clear();
                    c.call(json!({"op":"delete","ids":ids,"confirmed":true}))
                })
            }
            "cacheSize" | "clearCache" => {
                let mut guard = self.cache();
                let c = guard.as_mut().ok_or("本机缓存不可用")?;
                if op == "clearCache" {
                    c.trim(0)?
                }
                Ok(json!(c.size()))
            }
            "library" => Ok(serde_json::to_value(library::list(&self.folder()?)?)?),
            "thumb" if data["local"] == true => Ok(json!(library::preview(
                &library::local(&self.folder()?, id)?,
                large
            )?)),
            "download" | "thumb" | "prefetch" => self.remote(|c| {
                let mut guard = self.cache();
                if op == "prefetch" && guard.is_none() {
                    return Ok(Value::Null);
                }
                let kind = if op == "thumb" && !large { "small" } else { op };
                c.image(guard.as_mut(), id, kind, &self.folder()?)
            }),
            "reveal" => {
                library::reveal(&self.folder()?)?;
                Ok(Value::Null)
            }
            _ => Err("未知请求".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_preview_and_download_need_no_second_transfer() -> Result<()> {
        let mut c = Bridge::start()?;
        c.call(json!({"op":"demo"}))?;
        let rows = c.list("list")?;
        let id = rows[0]["id"].as_str().unwrap();
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut cache = cache::Cache::new(root.join("cache"), 10_000_000)?;
        let small = c.image(Some(&mut cache), id, "small", root)?;
        let large = c.image(Some(&mut cache), id, "thumb", root)?;
        // Closing the input pipe makes a second camera transfer impossible.
        drop(c.child.stdin.take());
        assert_eq!(small, c.image(Some(&mut cache), id, "small", root)?);
        assert_eq!(large, c.image(Some(&mut cache), id, "thumb", root)?);
        let local = c.image(Some(&mut cache), id, "download", root)?;
        let path = library::local(root, local.as_str().unwrap())?;
        assert_eq!(large, library::preview(&path, true)?);
        cache.trim(0)?;
        assert!(path.is_file());
        assert!(c.image(Some(&mut cache), id, "thumb", root).is_err());
        Ok(())
    }
    #[test]
    fn demo_roundtrip() -> Result<()> {
        let mut c = Bridge::start()?;
        c.call(json!({"op":"demo"}))?;
        let rows = c.call(json!({"op":"list"}))?;
        let id = rows[0]["id"].as_str().unwrap();
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let first = transfer(&mut c, root, Some(id))?;
        assert_eq!(first, transfer(&mut c, root, Some(id))?);
        assert_eq!(c.call(json!({"op":"pending"}))?, false);
        c.call(json!({"op":"simulate"}))?;
        assert_eq!(c.call(json!({"op":"pending"}))?, true);
        let last = transfer(&mut c, root, None)?;
        assert_ne!(first, last);
        assert_eq!(c.call(json!({"op":"pending"}))?, false);
        assert_eq!(library::list(root)?.len(), 2);
        let p = library::local(root, &last)?;
        assert!(library::preview(&p, false)?.starts_with("data:image/jpeg;base64,/9j/"));
        assert!(transfer(&mut c, root, Some("invalid")).is_err());
        Ok(())
    }
}
