//! The renderer passes only an id, the versions it displayed and an action.
//! No executable path, verification key or URL crosses the WebView boundary.
use crate::{
    marketplace::{curl, download, PACKAGE_JOB},
    native::{self, Hub},
    registry::Shared,
};
use plugin_api::StatusSignal;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;
use toolbox_updater::{atomic, Artifact, Signed};

const KEY: &str = include_str!("../../../updates/public.key");
const HOST: &str = env!("CARGO_PKG_VERSION");
pub fn host_version() -> Version {
    HOST.parse().expect("invalid Cargo version")
}
fn endpoint(channel: &str) -> String {
    format!("https://raw.githubusercontent.com/wcode-wzx/toolbox/main/updates/v1/{channel}.json")
}

/// Set only by the separate native integration executable, never by app arguments or IPC.
pub struct Fixture(pub PathBuf);

struct ManagerState {
    root: PathBuf,
    key: String,
    fixture: Option<PathBuf>,
    job: Mutex<()>,
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app.path().app_data_dir()?;
    let fixture = app.try_state::<Fixture>().map(|f| f.0.clone());
    let key = if let Some(path) = &fixture {
        fs::read_to_string(path.join("public.key"))?
    } else {
        KEY.into()
    };
    app.handle().plugin(
        tauri_plugin_updater::Builder::new()
            .pubkey(key.trim())
            .build(),
    )?;
    app.manage(Hub::new(app.handle(), &dir.join("native-plugins"), &key));
    crate::optional::setup(app, &dir, key.clone(), fixture.clone());
    app.manage(ManagerState {
        root: dir.join("updates"),
        key,
        fixture,
        job: Mutex::new(()),
    });
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Cached {
    checked: u64,
    signed: Signed,
}
impl ManagerState {
    fn installed(&self) -> String {
        // The smoke binary stays running while the test bundle is swapped.
        self.fixture
            .as_ref()
            .and_then(|dir| {
                fs::read_to_string(dir.join("Toolbox.app/Contents/Resources/version")).ok()
            })
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|| HOST.into())
    }
    fn rollback_file(&self) -> PathBuf {
        self.root.join("host-rollback.json")
    }
    fn previous_host(&self) -> Option<Artifact> {
        let signed: Signed = serde_json::from_slice(&fs::read(self.rollback_file()).ok()?).ok()?;
        signed.check(&self.key, &signed.feed.channel).ok()?;
        if signed.feed.get("toolbox")?.version.to_string() != self.installed() {
            return None;
        }
        signed
            .feed
            .previous
            .into_iter()
            .find(|a| a.target == toolbox_updater::platform())
    }
    fn record_upgrade(&self, release: &Signed) -> Result<(), String> {
        // Only expose a rollback to the exact release that this installation ran.
        if release.feed.previous.iter().any(|a| {
            a.target == toolbox_updater::platform() && a.version.to_string() == self.installed()
        }) {
            atomic(
                &self.rollback_file(),
                &serde_json::to_vec(release).map_err(|e| e.to_string())?,
                false,
            )?;
        }
        Ok(())
    }

    fn read(&self, channel: &str, refresh: bool) -> Result<Cached, String> {
        let embedded = match channel {
            "stable" => include_bytes!("../../../updates/v1/stable.json").as_slice(),
            "beta" => include_bytes!("../../../updates/v1/beta.json").as_slice(),
            _ => return Err("未知更新通道".into()),
        };
        let name = format!("{channel}.json");
        let path = self.root.join(&name);
        let old = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Cached>(&bytes).ok())
            .filter(|saved| saved.signed.check(&self.key, channel).is_ok());
        let fallback = if self.fixture.is_none() {
            let signed: Signed =
                serde_json::from_slice(embedded).map_err(|_| "内置更新清单无效")?;
            signed.check(&self.key, channel)?;
            Some(Cached { checked: 0, signed })
        } else {
            None
        };
        let current = old
            .into_iter()
            .chain(fallback)
            .max_by_key(|c| (c.signed.feed.revision, c.checked));
        if !refresh {
            if let Some(cached) = current {
                return Ok(cached);
            }
        }
        let bytes = if let Some(folder) = &self.fixture {
            fs::read(folder.join(name)).map_err(|e| e.to_string())?
        } else {
            let mut cmd = curl(1024 * 1024, 12);
            cmd.arg(endpoint(channel));
            download(
                cmd,
                1024 * 1024,
                15,
                "无法读取更新清单，请检查网络及通道是否已发布",
            )?
        };
        let signed: Signed = serde_json::from_slice(&bytes).map_err(|_| "无法解析更新清单")?;
        signed.check(&self.key, channel)?;
        if current.is_some_and(|old| {
            old.signed.feed.revision > signed.feed.revision
                || (old.signed.feed.revision == signed.feed.revision
                    && old.signed.signature != signed.signature)
        }) {
            return Err("拒绝过期或冲突的更新清单".into());
        }
        let cached = Cached {
            checked: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            signed,
        };
        atomic(
            &path,
            &serde_json::to_vec(&cached).map_err(|e| e.to_string())?,
            false,
        )?;
        Ok(cached)
    }
    fn staged(&self, a: &Artifact) -> PathBuf {
        self.root.join("downloads").join(&a.sha256)
    }
    fn bytes(&self, a: &Artifact) -> Result<Vec<u8>, String> {
        let staged = self.staged(a);
        if let Ok(bytes) = fs::read(&staged) {
            if a.verify(&self.key, &bytes).is_ok() {
                return Ok(bytes);
            }
            let _ = fs::remove_file(staged);
        }
        let data = if let Some(path) = &self.fixture {
            fs::read(path.join(&a.name)).map_err(|e| e.to_string())?
        } else {
            let mut cmd = curl(a.size as usize, 180);
            cmd.args([
                "--location",
                "--proto-redir",
                "=https",
                "--max-redirs",
                "5",
                &a.url(),
            ]);
            download(cmd, a.size as usize, 185, "更新下载失败，当前版本未改变")?
        };
        a.verify(&self.key, &data)?;
        Ok(data)
    }
    fn list(&self, app: &AppHandle, channel: &str, refresh: bool) -> Result<Value, String> {
        let cached = self.read(channel, refresh)?;
        let hub = app.state::<Hub>();
        let mut rows = vec![];
        for id in std::iter::once("toolbox")
            .chain(native::IDS.into_iter().filter(|id| native::supported(id)))
        {
            let (name, version, previous, removed, fault) = if id == "toolbox" {
                (
                    "Toolbox",
                    self.installed(),
                    self.previous_host().map(|a| a.version.to_string()),
                    false,
                    None,
                )
            } else {
                let slot = hub.slot(id);
                (
                    native::manifest(id).name,
                    slot.version(),
                    slot.previous(),
                    slot.removed(),
                    slot.fault(),
                )
            };
            let current = version.parse::<Version>().map_err(|_| "本地版本号无效")?;
            let next = cached.signed.feed.get(id).filter(|a| a.version > current);
            rows.push(json!({"id":id,"name":name,"version":version,"previous":previous,"removed":removed,
                "warning":fault,"target":next.map(|a|&a.version),"notes":next.map(|a|&a.notes),
                "size":next.map(|a|a.size),"downloaded":next.is_some_and(|a|self.staged(a).is_file()),
                "requires":next.filter(|a|a.min_host>host_version()).map(|a|&a.min_host)}));
        }
        Ok(json!({"channel":channel,"checked":cached.checked,"rows":rows}))
    }
}

#[tauri::command]
pub async fn host_updates(app: AppHandle, channel: String, refresh: bool) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ManagerState>();
        let _guard = state.job.try_lock().map_err(|_| "正在处理更新")?;
        state.list(&app, &channel, refresh)
    })
    .await
    .map_err(|_| "检查更新失败")?
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Download,
    Install,
    Rollback,
    Remove,
    Restore,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    action: Action,
    id: String,
    version: String,
    target: Option<String>,
    channel: String,
}

fn install_host(
    app: &AppHandle,
    state: &ManagerState,
    a: &Artifact,
    bytes: &[u8],
) -> Result<(), String> {
    let package = app
        .updater_builder()
        .endpoints(vec![endpoint("stable").parse().unwrap()])
        .map_err(|e| e.to_string())?;
    // apply() has checked the signed history, the current installation and
    // the exact version shown in the confirmation dialog before allowing rollback.
    let expected = a.version.clone();
    let mut package = package.version_comparator(move |_, release| release.version == expected);
    if let Some(dir) = &state.fixture {
        package = package.executable_path(dir.join("Toolbox.app/Contents/MacOS/toolbox-desktop"));
    } else if cfg!(target_os = "macos")
        && !std::env::current_exe()
            .is_ok_and(|p| p.parent().is_some_and(|d| d.ends_with("Contents/MacOS")))
    {
        return Err("请在已安装的 Toolbox.app 中执行更新".into());
    }
    let update = package
        .build()
        .map_err(|e| e.to_string())?
        .restore_update(json!({
            "version":a.version,"url":a.url(),"signature":a.signature,"notes":a.notes
        }))
        .map_err(|e| e.to_string())?
        .ok_or("没有可安装的新版本")?;
    update.verify(bytes).map_err(|e| e.to_string())?;
    let registry = app.state::<Shared>();
    {
        let mut registry = registry.lock().map_err(|_| "状态不可用")?;
        for id in native::IDS {
            app.state::<Hub>().slot(id).check_host_change(&a.version)?;
        }
        registry.begin_install()?;
    }
    let result = update.install(bytes).map_err(|e| e.to_string());
    registry
        .lock()
        .map_err(|_| "状态不可用")?
        .finish_install(result.is_ok() && state.fixture.is_none());
    result
}

fn apply(app: &AppHandle, req: Request) -> Result<Value, String> {
    let state = app.state::<ManagerState>();
    let _guard = state.job.try_lock().map_err(|_| "已有更新正在进行")?;
    let hub = app.state::<Hub>();
    let id = req.id.as_str();
    if id != "toolbox" && !native::supported(id) {
        return Err("不支持此组件".into());
    }
    let cached = state.read(&req.channel, false)?;
    let notify = |phase: &str| {
        let _ = app.emit("host:update-progress", json!({"id":id,"phase":phase}));
    };
    let rollback = if id == "toolbox" && req.action == Action::Rollback {
        let old = state.previous_host().ok_or("没有已验证的主程序回滚版本")?;
        if Some(old.version.to_string()) != req.target || old.min_host > host_version() {
            return Err("回滚版本已变化或不兼容".into());
        }
        Some(old)
    } else {
        None
    };
    let incoming = if let Some(old) = rollback.as_ref() {
        notify("下载并验证上一版");
        Some((old, state.bytes(old)?))
    } else if matches!(req.action, Action::Download | Action::Install) {
        let a = cached.signed.feed.get(id).ok_or("未找到更新")?;
        if Some(a.version.to_string()) != req.target
            || a.version <= req.version.parse::<Version>().map_err(|_| "当前版本无效")?
            || a.min_host > host_version()
        {
            return Err("版本已变化或当前宿主不兼容".into());
        }
        notify("下载并验证签名");
        let data = state.bytes(a)?;
        if req.action == Action::Download {
            atomic(&state.staged(a), &data, false)?;
            return state.list(app, &req.channel, false);
        }
        Some((a, data))
    } else {
        None
    };
    let _job = PACKAGE_JOB.try_lock().map_err(|_| "正在处理其他插件任务")?;
    notify("检查任务并切换版本");
    if id == "toolbox" {
        if req.version != state.installed() {
            return Err("宿主版本不匹配".into());
        }
        let (a, data) = incoming.as_ref().ok_or("主程序不支持此操作")?;
        let history = state.rollback_file();
        let saved = fs::read(&history).ok();
        if req.action == Action::Install {
            state.record_upgrade(&cached.signed)?;
        }
        if let Err(e) = install_host(app, &state, a, data) {
            if let Some(bytes) = saved {
                atomic(&history, &bytes, false)?;
            } else {
                let _ = fs::remove_file(history);
            }
            return Err(e);
        }
        if req.action == Action::Rollback {
            let _ = fs::remove_file(history);
        }
    } else {
        let registry = app.state::<Shared>();
        let mut registry = registry.lock().map_err(|_| "插件状态不可用")?;
        if registry.is_exiting() {
            return Err("正在退出".into());
        }
        let mut slot = hub.slot(id);
        if slot.version() != req.version {
            return Err("插件版本已变化，请刷新".into());
        }
        match req.action {
            Action::Install => {
                let (_, data) = incoming.as_ref().ok_or("未下载插件")?;
                slot.install(cached.signed.clone(), data)?;
            }
            Action::Rollback => {
                if slot.previous() != req.target {
                    return Err("回滚版本已变化".into());
                }
                slot.rollback()?
            }
            Action::Remove => slot.remove()?,
            Action::Restore => slot.restore()?,
            Action::Download => unreachable!(),
        }
        let installed = !slot.removed();
        drop(slot);
        registry.native_presence(id, installed);
        app.state::<StatusSignal>().notify();
    }
    if let Some((a, _)) = incoming {
        let _ = fs::remove_file(state.staged(a));
    }
    if id == "toolbox" && state.fixture.is_none() {
        app.request_restart();
    }
    state.list(app, &req.channel, false)
}
#[tauri::command]
pub async fn host_apply_update(app: AppHandle, request: Request) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || apply(&app, request))
        .await
        .map_err(|_| "更新任务异常")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn production_channels_are_signed_and_consistent() {
        let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["version"], HOST);
        assert_eq!(config["plugins"]["updater"]["pubkey"], KEY.trim());
        let dir = tempfile::tempdir().unwrap();
        let state = ManagerState {
            root: dir.path().into(),
            key: KEY.into(),
            fixture: None,
            job: Mutex::new(()),
        };
        for channel in ["stable", "beta"] {
            assert_eq!(
                state.read(channel, false).unwrap().signed.feed.channel,
                channel
            );
        }
        assert!(state.read("../stable", false).is_err());
    }
    #[test]
    fn failed_refresh_preserves_verified_cache() {
        let dir = tempfile::tempdir().unwrap();
        let state = ManagerState {
            root: dir.path().join("cache"),
            key: KEY.into(),
            fixture: Some(dir.path().into()),
            job: Mutex::new(()),
        };
        let path = dir.path().join("stable.json");
        fs::write(&path, include_bytes!("../../../updates/v1/stable.json")).unwrap();
        let mut saved = state.read("stable", true).unwrap().signed;
        let revision = saved.feed.revision;
        saved.feed.revision += 1;
        fs::write(path, serde_json::to_vec(&saved).unwrap()).unwrap();
        assert!(state.read("stable", true).is_err());
        assert_eq!(
            state.read("stable", false).unwrap().signed.feed.revision,
            revision
        );
    }
}
