use crate::{platform, state};
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const REGISTRY_VERSION: u8 = 1;
const REGISTRY_FILE: &str = "workspaces.json";

/// A named mapping between the shared Codex home and this machine's SQLite home.
/// Authentication is intentionally not copied into this registry.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub id: String,
    pub name: String,
    pub codex_home: PathBuf,
    pub sqlite_home: PathBuf,
    pub created: String,
    pub last_used: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceRegistry {
    pub version: u8,
    pub active: Option<String>,
    pub entries: Vec<WorkspaceEntry>,
}

impl Default for WorkspaceRegistry {
    fn default() -> Self {
        Self {
            version: REGISTRY_VERSION,
            active: None,
            entries: Vec::new(),
        }
    }
}

impl WorkspaceRegistry {
    pub fn load() -> Result<Self> {
        let path = registry_path()?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let registry: Self = platform::read(&path).context("共享工作区注册表无法读取")?;
        ensure!(
            registry.version == REGISTRY_VERSION,
            "共享工作区注册表版本不支持"
        );
        ensure!(
            registry.entries.iter().all(|e| {
                !e.id.is_empty()
                    && !e.name.trim().is_empty()
                    && e.name.chars().count() <= 64
                    && !e.name.chars().any(char::is_control)
                    && e.codex_home.is_absolute()
                    && e.sqlite_home.is_absolute()
            }),
            "共享工作区注册表包含无效路径或名称"
        );
        let ids: BTreeSet<_> = registry.entries.iter().map(|e| e.id.as_str()).collect();
        ensure!(
            ids.len() == registry.entries.len(),
            "共享工作区注册表含有重复 ID"
        );
        if let Some(active) = &registry.active {
            ensure!(ids.contains(active.as_str()), "注册表的当前工作区不存在");
        }
        Ok(registry)
    }

    pub fn save(&self) -> Result<()> {
        ensure!(
            self.version == REGISTRY_VERSION,
            "共享工作区注册表版本不支持"
        );
        let path = registry_path()?;
        if let Some(parent) = path.parent() {
            platform::private_dir(parent)?;
        }
        platform::save(&path, self)
    }

    pub fn register(
        &mut self,
        name: &str,
        codex_home: &Path,
        sqlite_home: &Path,
    ) -> Result<String> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 64,
            "工作区名称应为 1 到 64 个字符"
        );
        ensure!(
            !name.chars().any(char::is_control),
            "工作区名称含有控制字符"
        );
        ensure!(
            codex_home.is_absolute() && sqlite_home.is_absolute(),
            "工作区路径必须是绝对路径"
        );
        let id = platform::hash(
            format!("{}\n{}", codex_home.display(), sqlite_home.display()).as_bytes(),
        )[..12]
            .to_owned();
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.name = name.to_owned();
            entry.codex_home = codex_home.to_owned();
            entry.sqlite_home = sqlite_home.to_owned();
            entry.last_used = Some(platform::now());
        } else {
            self.entries.push(WorkspaceEntry {
                id: id.clone(),
                name: name.to_owned(),
                codex_home: codex_home.to_owned(),
                sqlite_home: sqlite_home.to_owned(),
                created: platform::now(),
                last_used: Some(platform::now()),
            });
        }
        self.active = Some(id.clone());
        self.save()?;
        Ok(id)
    }

    pub fn touch(&mut self, id: &str) -> Result<()> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .context("找不到工作区")?;
        entry.last_used = Some(platform::now());
        self.active = Some(id.to_owned());
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> Result<WorkspaceEntry> {
        let index = self
            .entries
            .iter()
            .position(|e| e.id == id)
            .context("找不到工作区")?;
        let removed = self.entries.remove(index);
        if self.active.as_deref() == Some(id) {
            self.active = self.entries.first().map(|e| e.id.clone());
        }
        self.save()?;
        Ok(removed)
    }

    pub fn entry(&self, id: &str) -> Option<&WorkspaceEntry> {
        self.entries.iter().find(|e| e.id == id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountInfo {
    pub owner: String,
    pub json_current: bool,
    pub sqlite_current: bool,
    pub json_roots: Option<usize>,
    pub sqlite_roots: Option<usize>,
}

// Desktop observations may disagree. Only state::load can authorize a restore.
pub fn desktop_accounts(
    json: Option<&state::Mirror>,
    sqlite: Option<&state::Mirror>,
) -> Vec<AccountInfo> {
    let mut ids = BTreeSet::new();
    for mirror in [json, sqlite].into_iter().flatten() {
        ids.insert(mirror.owner.clone());
        ids.extend(mirror.roots.keys().cloned());
    }
    ids.remove(state::OUT);
    ids.into_iter()
        .map(|owner| AccountInfo {
            json_current: json.is_some_and(|m| m.owner == owner),
            sqlite_current: sqlite.is_some_and(|m| m.owner == owner),
            json_roots: json.and_then(|m| m.roots.get(&owner)).map(Vec::len),
            sqlite_roots: sqlite.and_then(|m| m.roots.get(&owner)).map(Vec::len),
            owner,
        })
        .collect()
}

#[cfg(test)]
pub fn accounts(profile: &platform::Profile) -> Result<Vec<AccountInfo>> {
    let json = platform::read(&profile.json()).and_then(|doc| state::json(&doc));
    let db = state::open(&profile.db(), false).and_then(|db| state::database(&db));
    ensure!(json.is_ok() || db.is_ok(), "没有可读取的桌面记录");
    Ok(desktop_accounts(json.as_ref().ok(), db.as_ref().ok()))
}
pub fn registry_path() -> Result<PathBuf> {
    Ok(platform::app_data_dir()?.join(REGISTRY_FILE))
}
impl AccountInfo {
    pub fn marker(&self) -> &'static str {
        match (self.json_current, self.sqlite_current) {
            (true, true) => "两份均标为当前",
            (true, false) => "JSON 标为当前",
            (false, true) => "SQLite 标为当前",
            _ => "历史记录",
        }
    }
    pub fn counts(&self) -> String {
        let n = |v: Option<usize>| v.map_or_else(|| "—".to_string(), |x| x.to_string());
        format!(
            "目录数  JSON {} · SQLite {}",
            n(self.json_roots),
            n(self.sqlite_roots)
        )
    }
}
pub fn account_label(info: &AccountInfo) -> String {
    format!(
        "{} · {} · {}",
        state::short(&info.owner),
        info.marker(),
        info.counts()
    )
}

pub fn ensure_paths(codex_home: &Path, sqlite_home: &Path) -> Result<()> {
    ensure!(
        codex_home.is_absolute() && sqlite_home.is_absolute(),
        "路径必须是绝对路径"
    );
    ensure!(
        fs::symlink_metadata(codex_home)
            .map(|m| m.is_dir())
            .unwrap_or(false),
        "共享 CODEX_HOME 不存在或不是目录"
    );
    if !sqlite_home.exists() {
        platform::private_dir(sqlite_home)?;
    }
    ensure!(sqlite_home.is_dir(), "本机 CODEX_SQLITE_HOME 不是目录");
    Ok(())
}

/// Copies an existing SQLite state from the shared home once. The destination
/// is never overwritten, and rusqlite's backup API handles WAL correctly.
pub fn prepare_sqlite(profile: &platform::Profile) -> Result<bool> {
    if profile.home == profile.sqlite_home {
        return Ok(false);
    }
    let source_path = profile.home.join(platform::DB);
    let destination = profile.db();
    if !source_path.try_exists()? || destination.try_exists()? {
        return Ok(false);
    }
    let _lock = profile.write_lock()?;
    ensure_paths(&profile.home, &profile.sqlite_home)?;
    let source = state::open(&source_path, false)?;
    // Publish only a verified database. A failed copy must not leave an
    // empty destination that would prevent a later initialization attempt.
    let temp = tempfile::NamedTempFile::new_in(&profile.sqlite_home)?;
    source.backup(rusqlite::MAIN_DB, temp.path(), None)?;
    let copy = Connection::open(temp.path())?;
    copy.pragma_update(None, "journal_mode", "DELETE")?;
    ensure!(
        copy.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? == "ok",
        "本机 SQLite 初始化校验失败"
    );
    state::database(&copy)?;
    drop(copy);
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&destination)
        .context("无法发布本机 SQLite，未覆盖已有文件")?;
    fs::File::open(&profile.sqlite_home)?.sync_all()?;
    Ok(true)
}

// Finder launches may not inherit a login shell's PATH. Include local
// installations and the directory of Node version managers' codex shims.
pub(crate) fn codex_binary() -> Result<PathBuf> {
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    dirs.extend(
        [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS",
        ]
        .map(PathBuf::from),
    );
    dirs.into_iter()
        .map(|p| p.join("codex"))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .context("找不到 Codex CLI，请检查安装位置和 PATH")
}

pub(crate) fn cli_path(binary: &Path) -> Result<std::ffi::OsString> {
    let mut dirs = Vec::new();
    if let Ok(real) = binary.canonicalize()
        && let Some(root) = real.ancestors().find(|p| p.ends_with("lib/node_modules"))
        && let Some(prefix) = root.parent()
    {
        dirs.push(prefix.join("bin"));
    }
    dirs.extend(
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).filter(|d| d.is_absolute()),
    );
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    Ok(env::join_paths(dirs)?)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientSettings {
    pub path: Option<PathBuf>,
    pub auto_start: bool,
    pub offer_quit: bool,
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            path: None,
            auto_start: true,
            offer_quit: true,
        }
    }
}
impl ClientSettings {
    pub fn load(p: &platform::Profile) -> Result<Self> {
        let path = p.vault.join("client.json");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        platform::read(&path).context("无法读取客户端设置")
    }
    pub fn save(&self, p: &platform::Profile) -> Result<()> {
        if self.path.is_some() {
            self.binary()?;
        }
        let _lock = p.lock()?;
        platform::save(&p.vault.join("client.json"), self)
    }
    pub fn binary(&self) -> Result<PathBuf> {
        if let Some(path) = &self.path {
            return client_at(path).context("所选客户端不可用，请修改路径或恢复默认");
        }
        #[cfg(target_os = "macos")]
        let candidates = {
            let mut roots = vec![PathBuf::from("/Applications")];
            if let Some(home) = env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            {
                roots.push(home.join("Applications"));
            }
            ["Codex.app", "ChatGPT.app"]
                .into_iter()
                .flat_map(|app| roots.iter().map(move |root| root.join(app)))
                .collect::<Vec<_>>()
        };
        #[cfg(target_os = "linux")]
        let candidates = [
            "/opt/Codex/Codex",
            "/usr/lib/codex/Codex",
            "/usr/bin/codex-desktop",
        ]
        .map(PathBuf::from);
        candidates
            .iter()
            .find_map(|path| client_at(path).ok())
            .context("未找到桌面客户端，请在「设置」选择启动路径")
    }
}

fn client_at(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "请选择绝对路径");
    #[cfg(target_os = "macos")]
    let binary = {
        ensure!(
            path.extension().is_some_and(|s| s == "app"),
            "请选择 Codex.app 或集成 Codex 的 ChatGPT.app"
        );
        let contents = path.join("Contents");
        let codex = contents.join("MacOS/Codex");
        if codex.is_file() {
            codex
        } else {
            ensure!(
                contents.join("Resources/codex-cli").is_dir(),
                "此应用未集成 Codex"
            );
            contents.join("MacOS/ChatGPT")
        }
    };
    #[cfg(target_os = "linux")]
    let binary = {
        ensure!(
            matches!(
                path.file_name().and_then(|s| s.to_str()),
                Some("Codex" | "codex-desktop")
            ),
            "请选择桌面端可执行文件"
        );
        path.to_owned()
    };
    let meta = binary.metadata()?;
    ensure!(
        meta.is_file() && meta.permissions().mode() & 0o111 != 0,
        "客户端不可执行"
    );
    Ok(binary)
}

fn client_command(binary: &Path, p: &platform::Profile) -> Command {
    let mut cmd = Command::new(binary);
    cmd.env("CODEX_HOME", &p.home)
        .env("CODEX_SQLITE_HOME", &p.sqlite_home)
        .current_dir(&p.home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

pub fn launch_client(p: &platform::Profile, settings: &ClientSettings) -> Result<()> {
    ensure_paths(&p.home, &p.sqlite_home)?;
    let binary = settings.binary()?;
    p.check_process()?;
    let mut child = client_command(&binary, p)
        .spawn()
        .with_context(|| format!("无法启动桌面客户端 {}", binary.display()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn logout_with_binary(entry: &WorkspaceEntry, binary: &Path) -> Result<()> {
    let action = "logout";
    ensure_paths(&entry.codex_home, &entry.sqlite_home)?;
    let mut child = Command::new(binary)
        .arg(action)
        .env("PATH", cli_path(binary)?)
        .env("CODEX_HOME", &entry.codex_home)
        .env("CODEX_SQLITE_HOME", &entry.sqlite_home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("无法启动 Codex（{}）", binary.display()))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.success(),
                "codex {action} 未完成（{status}），请在终端检查 CLI 登录状态"
            );
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("codex {action} 超时，请在终端检查 CLI 登录状态");
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
}

pub fn logout(entry: &WorkspaceEntry) -> Result<()> {
    logout_with_binary(entry, &codex_binary()?)
}

#[cfg(test)]
mod client_tests {
    use super::*;
    #[test]
    fn custom_client_settings_reopen_and_pass_distinct_workspace_paths() {
        let mut profile = platform::Profile::example().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        profile.sqlite_home = root.clone();
        let bin = root.join("Test Codex.app/Contents/MacOS/Codex");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(
            &bin,
            r#"#!/bin/sh
printf '%s|%s' "$CODEX_HOME" "$CODEX_SQLITE_HOME"
"#,
        )
        .unwrap();
        #[cfg(target_os = "macos")]
        let path = root.join("Test Codex.app");
        #[cfg(target_os = "linux")]
        let path = bin.clone();
        assert!(client_at(&path).is_err());
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        let settings = ClientSettings {
            path: Some(path),
            auto_start: false,
            offer_quit: false,
        };
        settings.save(&profile).unwrap();
        let loaded = ClientSettings::load(&profile).unwrap();
        assert_eq!(settings, loaded);
        let command = loaded.binary().unwrap();
        assert_eq!(command, bin);
        let output = client_command(&command, &profile)
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{}|{}", profile.home.display(), root.display())
        );
        ClientSettings::default().save(&profile).unwrap();
        let defaults = ClientSettings::load(&profile).unwrap();
        assert!(defaults.auto_start && defaults.offer_quit && defaults.path.is_none());
    }
    #[test]
    fn refuses_cli_relative_and_missing_paths_without_overwriting_preferences() {
        let p = platform::Profile::example().unwrap();
        let cli = p.home.join("codex");
        fs::write(&cli, "").unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        for path in [cli, PathBuf::from("Codex.app"), p.home.join("missing.app")] {
            let settings = ClientSettings {
                path: Some(path),
                ..Default::default()
            };
            assert!(settings.save(&p).is_err());
        }
        assert_eq!(ClientSettings::load(&p).unwrap(), ClientSettings::default());
    }
}
