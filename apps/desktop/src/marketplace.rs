//! GitHub index transport and cache. All filesystem and network work runs off the UI thread.
use crate::registry::Shared;
use plugin_store::{Listing, Registry, BUNDLED, LIMIT, REPOSITORY};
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
    entries: Vec<Listing>,
}

fn read_limited(file: File) -> Result<Vec<u8>, String> {
    let mut data = vec![];
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "索引读取失败")?;
    if data.len() > LIMIT {
        return Err("插件索引过大".into());
    }
    Ok(data)
}

fn fetch(mode: Mode) -> Result<Vec<u8>, String> {
    let (mut cmd, fail) = if mode == Mode::Private {
        let gh = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
            .into_iter()
            .find(|path| Path::new(path).is_file())
            .unwrap_or("gh");
        let mut cmd = Command::new(gh);
        cmd.env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .args([
                "api",
                "--hostname",
                "github.com",
                "-H",
                "Accept: application/vnd.github.raw+json",
                &format!("repos/{REPOSITORY}/contents/registry/registry.json?ref=main"),
            ]);
        (
            cmd,
            "无法读取私有索引，请确认 GitHub CLI 已登录、有仓库权限且 main 已发布索引。",
        )
    } else {
        let mut cmd = Command::new(if cfg!(target_os = "macos") {
            "/usr/bin/curl"
        } else {
            "curl"
        });
        cmd.args([
            "-q",
            "-fsS",
            "--max-time",
            "12",
            "--max-filesize",
            &LIMIT.to_string(),
            &format!("https://raw.githubusercontent.com/{REPOSITORY}/main/registry/registry.json"),
        ]);
        (
            cmd,
            "无法读取公开索引，请检查网络和 main 分支。私有仓库请使用 GitHub CLI 检查。",
        )
    };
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
                if start.elapsed() < Duration::from_secs(15)
                    && file.metadata().is_ok_and(|m| m.len() <= LIMIT as u64) =>
            {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("索引请求超时或文件过大".into());
            }
        }
    }
    use std::io::Seek;
    let mut file = file;
    file.rewind().map_err(|_| fail)?;
    read_limited(file)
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
        match read_limited(file).and_then(|data| parse(&data)) {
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
    let path = app
        .path()
        .app_cache_dir()
        .ok()
        .map(|p| p.join(format!("registry-v1-{}.json", env!("CARGO_PKG_VERSION"))));
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = snapshot(path, (mode != Mode::Local).then_some(|| fetch(mode)))?;
        let host = env!("CARGO_PKG_VERSION")
            .parse()
            .map_err(|_| "宿主版本无效")?;
        Ok(Catalog {
            source: snapshot.source,
            checked_at: snapshot.checked_at,
            warning: snapshot.warning,
            entries: snapshot
                .index
                .plugins
                .into_iter()
                .map(|p| p.listing(&installed, &host))
                .collect(),
        })
    })
    .await
    .map_err(|_| "索引任务失败")?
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
