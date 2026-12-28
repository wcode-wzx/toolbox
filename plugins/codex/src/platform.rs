use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::{NamedTempFile, TempDir};

pub const JSON: &str = ".codex-global-state.json";
pub const DB: &str = ".codex-global-state.sqlite";

#[derive(Clone)]
pub struct Profile {
    pub home: PathBuf,
    pub sqlite_home: PathBuf,
    pub vault: PathBuf,
    pub legacy: Option<PathBuf>,
    // Last verified local saved-login item and digest. Shared by this profile's workers only.
    pub(crate) confirmed_login: Arc<Mutex<Option<(String, String)>>>,
    // An owned temporary directory is the only way to enable example mode.
    sandbox: Option<Arc<TempDir>>,
}

impl Profile {
    pub fn local_with_sqlite(path: Option<PathBuf>, sqlite_path: Option<PathBuf>) -> Result<Self> {
        let user = PathBuf::from(env::var_os("HOME").context("找不到用户目录")?);
        let home = path
            .or_else(|| {
                env::var_os("CODEX_HOME")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| user.join(".codex"));
        let home = home.canonicalize().unwrap_or(home);
        let sqlite_candidate = sqlite_path.clone().or_else(|| {
            env::var_os("CODEX_SQLITE_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        });
        let sqlite_home = sqlite_candidate
            .clone()
            .unwrap_or_else(|| home.clone())
            .canonicalize()
            .unwrap_or_else(|_| sqlite_candidate.unwrap_or_else(|| home.clone()));
        let vault_key = if home == sqlite_home {
            home.as_os_str().as_encoded_bytes().to_vec()
        } else {
            format!("{}\n{}", home.display(), sqlite_home.display()).into_bytes()
        };
        let vault = app_data_dir()?.join(hash(&vault_key));
        Ok(Self {
            home,
            sqlite_home,
            vault,
            legacy: Some(user.join(".codex-workspace-restore/snapshot.json")),
            confirmed_login: Default::default(),
            sandbox: None,
        })
    }

    pub fn example() -> Result<Self> {
        let temp = Arc::new(tempfile::Builder::new().prefix("cwr-example-").tempdir()?);
        let root = temp.path().canonicalize()?;
        let home = root.join("codex");
        private_dir(&home)?;
        let p = Self {
            home: home.clone(),
            sqlite_home: home,
            vault: root.join("data"),
            legacy: None,
            confirmed_login: Default::default(),
            sandbox: Some(temp),
        };
        crate::state::seed_example(&p)?;
        Ok(p)
    }
    pub fn demo(&self) -> bool {
        self.sandbox.is_some()
    }
    pub fn json(&self) -> PathBuf {
        self.home.join(JSON)
    }
    pub fn db(&self) -> PathBuf {
        self.sqlite_home.join(DB)
    }
    pub fn lock(&self) -> Result<File> {
        private_dir(&self.vault)?;
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(self.vault.join("operation.lock"))?;
        f.try_lock()
            .context("该状态目录有另一个操作正在执行，请稍后刷新")?;
        Ok(f)
    }
    // Always take the local lock first. All cooperating desktop writers share
    // the same lock even when their SQLite and application data are local.
    pub fn write_lock(&self) -> Result<(File, File)> {
        let local = self.lock()?;
        let shared = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.home.join(".cwr-login.lock"))?;
        shared
            .try_lock()
            .context("其他设备正在更新此工作区，请稍后刷新")?;
        Ok((local, shared))
    }
    pub fn check_process(&self) -> Result<()> {
        if self.demo() {
            return Ok(());
        }
        crate::processes::check(&crate::processes::scan()?)
    }
}

pub fn app_data_dir() -> Result<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME").context("找不到用户目录")?);
    #[cfg(target_os = "macos")]
    let root = home.join("Library/Application Support");
    #[cfg(target_os = "windows")]
    let root = PathBuf::from(
        env::var_os("LOCALAPPDATA")
            .or_else(|| env::var_os("APPDATA"))
            .unwrap_or_else(|| home.join("AppData/Local").into_os_string()),
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let root = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    Ok(root.join("Codex Workspace Restore"))
}

pub fn desktop_running(text: &str) -> bool {
    text.lines().map(str::trim).any(|s| {
        let name = s.rsplit('/').next().unwrap_or(s);
        let lower = s.to_ascii_lowercase();
        let background_codex = lower.contains("/app-server-daemon/")
            || lower.contains("/.vscode/extensions/")
            || lower.contains("codexcli.app/contents/macos/codex");
        let cli_codex = cfg!(not(target_os = "macos")) && name == "codex" && !background_codex;
        matches!(name, "ChatGPT" | "Codex" | "codex-desktop")
            || cli_codex
            || s.ends_with("/Contents/MacOS/ChatGPT")
            || s.ends_with("/Contents/MacOS/Codex")
    })
}
pub fn hash(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn now() -> String {
    jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string()
}
pub fn new_id() -> String {
    jiff::Timestamp::now().as_nanosecond().to_string()
}
pub fn private_dir(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    ensure!(fs::symlink_metadata(dir)?.is_dir(), "数据目录异常");
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}
pub fn regular(path: &Path) -> Result<()> {
    if !fs::symlink_metadata(path)
        .with_context(|| format!("找不到或无法打开 {}", path.display()))?
        .is_file()
    {
        bail!("需要普通文件，拒绝链接或特殊文件：{}", path.display());
    }
    Ok(())
}
pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().context("无效保存路径")?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(data)?;
    if path.try_exists()? {
        regular(path)?;
        let mode = fs::metadata(path)?.permissions().mode() & 0o600;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
    }
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    File::open(parent)?.sync_all()?;
    Ok(())
}
pub fn save(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    atomic(path, &serde_json::to_vec_pretty(value)?)
}
pub fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    regular(path)?;
    let data = fs::read(path)?;
    Ok(serde_json::from_slice(
        data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data),
    )?)
}
