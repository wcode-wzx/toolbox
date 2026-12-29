//! GitHub index transport and cache. All filesystem and network work runs off the UI thread.
use crate::registry::Shared;
use plugin_store::{packages::Library, Asset, Registry, BUNDLED, LIMIT, REPOSITORY};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, State};

#[derive(Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Local,
    Public,
    Private,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    source: &'static str,
    checked_at: Option<u64>,
    warning: Option<String>,
    entries: Vec<serde_json::Value>,
}

fn read_limited(file: File, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = vec![];
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "文件读取失败")?;
    if data.len() > limit {
        return Err("文件超出声明大小".into());
    }
    Ok(data)
}

pub(crate) fn gh() -> Command {
    let path = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .unwrap_or("gh");
    let mut cmd = Command::new(path);
    cmd.env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1");
    cmd
}
pub(crate) fn curl(limit: usize, seconds: u64) -> Command {
    let mut cmd = Command::new(if cfg!(target_os = "macos") {
        "/usr/bin/curl"
    } else {
        "curl"
    });
    cmd.args([
        "-q",
        "-fsS",
        "--proto",
        "=https",
        "--max-time",
        &seconds.to_string(),
        "--max-filesize",
        &limit.to_string(),
    ]);
    cmd
}
fn fetch(mode: Mode) -> Result<Vec<u8>, String> {
    if mode == Mode::Private {
        let mut cmd = gh();
        cmd.args([
            "api",
            "--hostname",
            "github.com",
            "-H",
            "Accept: application/vnd.github.raw+json",
            &format!("repos/{REPOSITORY}/contents/registry/registry.json?ref=main"),
        ]);
        download(
            cmd,
            LIMIT,
            15,
            "无法读取私有索引，请确认 GitHub CLI 已登录、有仓库权限且 main 已发布索引。",
        )
    } else {
        let mut cmd = curl(LIMIT, 12);
        cmd.arg(format!(
            "https://raw.githubusercontent.com/{REPOSITORY}/main/registry/registry.json"
        ));
        download(
            cmd,
            LIMIT,
            15,
            "无法读取公开索引，请检查网络和 main 分支。私有仓库请使用 GitHub CLI 检查。",
        )
    }
}

pub(crate) fn fetch_asset(
    repo: &str,
    tag: &str,
    asset: &Asset,
    private: bool,
) -> Result<Vec<u8>, String> {
    let limit = asset.size as usize;
    if private {
        let mut cmd = gh();
        cmd.args([
            "release",
            "download",
            tag,
            "--repo",
            &format!("github.com/{repo}"),
            "--pattern",
            &asset.name,
            "--output",
            "-",
        ]);
        download(
            cmd,
            limit,
            60,
            "GitHub CLI 下载失败，请检查仓库权限和发布包。",
        )
    } else {
        let mut cmd = curl(limit, 55);
        cmd.args([
            "--location",
            "--proto-redir",
            "=https",
            "--max-redirs",
            "5",
            &format!(
                "https://github.com/{repo}/releases/download/{tag}/{}",
                asset.name
            ),
        ]);
        download(
            cmd,
            limit,
            60,
            "下载失败，请检查网络和发布包。私有仓库请选用 GitHub CLI。",
        )
    }
}

pub(crate) fn download(
    mut cmd: Command,
    limit: usize,
    seconds: u64,
    fail: &str,
) -> Result<Vec<u8>, String> {
    let file = tempfile::tempfile().map_err(|_| "无法创建索引临时文件")?;
    let sink = file.try_clone().map_err(|_| "无法写入索引")?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(sink)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| fail)?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(fail.into()),
            Ok(None)
                if start.elapsed() < Duration::from_secs(seconds)
                    && file.metadata().is_ok_and(|m| m.len() <= limit as u64) =>
            {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("请求超时或文件过大".into());
            }
        }
    }
    use std::io::Seek;
    let mut file = file;
    file.rewind().map_err(|_| fail)?;
    read_limited(file, limit)
}

fn save(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap();
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.persist(path)?;
    Ok(())
}

struct Snapshot {
    source: &'static str,
    checked_at: Option<u64>,
    warning: Option<String>,
    index: Registry,
}

fn snapshot(
    path: Option<PathBuf>,
    request: Option<impl FnOnce() -> Result<Vec<u8>, String>>,
) -> Result<Snapshot, String> {
    let bundled = Registry::parse(BUNDLED)?;
    let parse = |data: &[u8]| {
        let index = Registry::parse(data)?;
        index.validate_against(&bundled)?;
        Ok::<_, String>(index)
    };
    let mut warning = None;
    if let Some(request) = request {
        match request().and_then(|bytes| parse(&bytes).map(|index| (bytes, index))) {
            Ok((bytes, index)) => {
                if !path.as_ref().is_some_and(|p| save(p, &bytes).is_ok()) {
                    warning = Some("检查完成，但无法保存本地索引。".into());
                }
                return Ok(Snapshot {
                    source: "github",
                    checked_at: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .ok()
                        .map(|t| t.as_secs()),
                    warning,
                    index,
                });
            }
            Err(e) => warning = Some(e),
        }
    }
    if let Some(file) = path.and_then(|p| File::open(p).ok()) {
        let checked_at = file
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map(|t| t.as_secs());
        match read_limited(file, LIMIT).and_then(|data| parse(&data)) {
            Ok(index) => {
                return Ok(Snapshot {
                    source: "cache",
                    checked_at,
                    warning,
                    index,
                })
            }
            Err(_) => {
                warning.get_or_insert_with(|| "缓存索引无效，已使用内置索引。".into());
            }
        }
    }
    Ok(Snapshot {
        source: "bundled",
        checked_at: None,
        warning,
        index: bundled,
    })
}

#[tauri::command]
pub async fn host_store_catalog(
    app: AppHandle,
    registry: State<'_, Shared>,
    mode: Mode,
) -> Result<Catalog, String> {
    let installed = registry.lock().map_err(|_| "插件状态不可用")?.installed();
    let path = cache_path(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = snapshot(path, (mode != Mode::Local).then_some(|| fetch(mode)))?;
        let library = library(&app)?;
        let addon = app.state::<crate::optional::Addon>();
        let mut warning = snapshot.warning;
        let signed = addon.catalog(mode).unwrap_or_else(|error| {
            warning.get_or_insert(error);
            addon.catalog(Mode::Local).ok().flatten()
        });
        let mut entries = library
            .listings(snapshot.index, &installed)
            .into_iter()
            .map(|p| serde_json::json!(p))
            .filter(|p| p["id"] != crate::optional::ID)
            .collect::<Vec<_>>();
        if let Some(row) = addon.listing(signed) {
            entries.push(row)
        }
        Ok(Catalog {
            source: snapshot.source,
            checked_at: snapshot.checked_at,
            warning,
            entries,
        })
    })
    .await
    .map_err(|_| "索引任务失败")?
}

fn cache_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_cache_dir()
        .ok()
        .map(|p| p.join(format!("registry-v1-{}.json", env!("CARGO_PKG_VERSION"))))
}
pub(crate) fn library(app: &AppHandle) -> Result<Library, String> {
    let root = app
        .path()
        .app_data_dir()
        .map_err(|_| "无法访问插件数据目录")?
        .join("web-plugins");
    Library::load(root, env!("CARGO_PKG_VERSION"))
}

// Serialize state changes without holding the built-in registry lock while downloading.
pub(crate) static PACKAGE_JOB: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Install,
    Update,
    Rollback,
    Uninstall,
    Enable,
    Disable,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub(crate) purge: bool,
    pub(crate) startup: Option<bool>,
    pub(crate) action: Operation,
    pub(crate) id: String,
    pub(crate) installed_version: Option<String>,
    pub(crate) target_version: Option<String>,
    pub(crate) hash: Option<String>,
    #[serde(default)]
    pub(crate) private: bool,
}

#[tauri::command]
pub async fn host_manage_package(app: AppHandle, request: Request) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _job = PACKAGE_JOB
            .try_lock()
            .map_err(|_| "其他插件操作正在进行，请稍后重试")?;
        if request.id == crate::optional::ID {
            return app.state::<crate::optional::Addon>().manage(&app, request);
        }
        let mut library = library(&app)?;
        let id = &request.id;
        let current = library.record(id).map(|r| r.current.version.to_string());
        if current != request.installed_version {
            return Err("已安装版本发生变化，请刷新商店".into());
        }
        match request.action {
            Operation::Install | Operation::Update => {
                if current.is_some() != matches!(request.action, Operation::Update) {
                    return Err("安装状态已改变".into());
                }
                let index =
                    snapshot(cache_path(&app), None::<fn() -> Result<Vec<u8>, String>>)?.index;
                let p = index
                    .plugins
                    .iter()
                    .find(|p| &p.id == id)
                    .ok_or("当前索引中没有此插件，请重新检查更新")?;
                if Some(p.version.to_string()) != request.target_version {
                    return Err("索引版本已变化，请刷新商店".into());
                }
                let release = p.release.as_ref().ok_or("内置插件随 Toolbox 更新")?;
                library.install(
                    p,
                    request.hash.as_deref().ok_or("缺少安装包校验值")?,
                    |asset| fetch_asset(&p.repository, &release.tag, asset, request.private),
                )
            }
            Operation::Rollback => library.rollback(id),
            Operation::Uninstall => library.uninstall(id),
            Operation::Enable => library.configure(id, true),
            Operation::Disable => library.configure(id, false),
        }
    })
    .await
    .map_err(|_| "插件操作未完成")?
}

#[tauri::command]
pub async fn host_run_web_plugin(
    app: AppHandle,
    id: String,
    version: String,
    input: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _job = PACKAGE_JOB
            .try_lock()
            .map_err(|_| "有插件任务正在进行，请稍后重试")?;
        library(&app)?.run(&id, &version, &input)
    })
    .await
    .map_err(|_| "插件执行异常")?
}

fn github_url(repository: &str, plugin: Option<&str>, tag: Option<&str>) -> Result<String, String> {
    if !plugin_store::repository_valid(repository) {
        return Err("无效的 GitHub 仓库".into());
    }
    let mut url = format!("https://github.com/{repository}");
    let safe = |s: &str| {
        !matches!(s, "" | "." | "..")
            && s.len() <= 192
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    };
    if let Some(tag) = tag {
        if !safe(tag) || !tag.contains("-v") {
            return Err("无效的发布标签".into());
        }
        url.push_str(&format!("/releases/tag/{tag}"));
    } else if let Some(id) = plugin {
        if repository != REPOSITORY || !safe(id) {
            return Err("插件路径无效".into());
        }
        url.push_str(&format!("/tree/main/plugins/{id}"));
    }
    Ok(url)
}

#[tauri::command]
pub async fn host_open_github(
    repository: String,
    plugin: Option<String>,
    tag: Option<String>,
) -> Result<(), String> {
    let url = github_url(&repository, plugin.as_deref(), tag.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let mut command = Command::new("/usr/bin/open");
        #[cfg(windows)]
        let mut command = {
            let mut c = Command::new("rundll32.exe");
            c.arg("url.dll,FileProtocolHandler");
            c
        };
        #[cfg(not(any(target_os = "macos", windows)))]
        let mut command = Command::new("xdg-open");
        if command.arg(url).status().is_ok_and(|s| s.success()) {
            Ok(())
        } else {
            Err("无法打开浏览器".into())
        }
    })
    .await
    .map_err(|_| "无法打开 GitHub")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Read a real release using the desktop transport in an isolated directory"]
    fn live_distribution() {
        let mode = match std::env::var("TOOLBOX_TEST_SOURCE").as_deref() {
            Ok("private") => Mode::Private,
            Ok("public") => Mode::Public,
            _ => panic!("请显式选择 public 或 private"),
        };
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("index.json");
        let snap = snapshot(Some(path.clone()), Some(|| fetch(mode))).unwrap();
        assert_eq!(snap.source, "github", "{:?}", snap.warning);
        assert_eq!(std::fs::read(path).unwrap(), BUNDLED, "远端索引与本地不同");
        let p = snap.index.plugins.iter().find(|p| p.id == "dedup").unwrap();
        let release = p.release.as_ref().unwrap();
        let root = temp.path().join("web-plugins");
        let open = || Library::load(root.clone(), env!("CARGO_PKG_VERSION")).unwrap();
        let mut lib = open();
        let asset = release
            .assets
            .iter()
            .find(|a| {
                a.platform == plugin_api::Platform::current() && a.arch == std::env::consts::ARCH
            })
            .unwrap();
        lib.install(p, &asset.sha256, |a| {
            fetch_asset(&p.repository, &release.tag, a, mode == Mode::Private)
        })
        .unwrap();
        let mut reopened = open();
        let version = p.version.to_string();
        let cases: Vec<(String, String)> =
            serde_json::from_str(include_str!("../../../plugins/dedup/cases.json")).unwrap();
        for (input, expected) in &cases {
            assert_eq!(&reopened.run(&p.id, &version, input).unwrap(), expected)
        }
        reopened.uninstall(&p.id).unwrap();
        assert!(open().record(&p.id).is_none());
        println!(
            "{} · {} bytes · {} cases · uninstall OK",
            asset.name,
            asset.size,
            cases.len()
        );
    }

    #[test]
    fn bad_remote_preserves_valid_cache_and_bad_cache_uses_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index");
        let get = |data: Vec<u8>| snapshot(Some(path.clone()), Some(|| Ok(data))).unwrap();
        assert_eq!(get(BUNDLED.to_vec()).source, "github");
        let stale = get(b"invalid".to_vec());
        assert_eq!(stale.source, "cache");
        assert!(stale.warning.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), BUNDLED);
        std::fs::write(&path, b"bad").unwrap();
        assert_eq!(get(vec![]).source, "bundled");
    }
    #[test]
    fn github_links_are_constrained() {
        assert!(github_url("file:///tmp", None, None).is_err());
        assert!(github_url(REPOSITORY, Some(".."), None).is_err());
        assert!(github_url(REPOSITORY, None, Some("a-v1/../../")).is_err());
        assert!(github_url(REPOSITORY, Some("cache"), None)
            .unwrap()
            .ends_with("/tree/main/plugins/cache"));
        assert!(github_url("sample/tool", None, Some("sample.tool-v1.2.0"))
            .unwrap()
            .ends_with("/releases/tag/sample.tool-v1.2.0"));
    }
}
