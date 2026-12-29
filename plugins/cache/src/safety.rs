//! Only a worker-created snapshot can be sent to the system trash.
use crate::task::Task;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const CHANGED: &str = "清理目标已变化，请重新扫描并确认";
const UNSAFE: &str = "包含受保护的路径、跨卷目录或特殊文件，已跳过";
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub bytes: u64,
    pub modified: u64,
    pub directory: bool,
    digest: [u8; 32],
}

pub fn timestamp(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

pub fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    m.is_symlink()
}

pub fn same_device(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev()
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        true
    }
}

// Reject redirects in any component, including links pointing back inside the home.
pub fn direct(home: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(home) else {
        return false;
    };
    let mut prefix = home.to_owned();
    let Ok(base) = home.symlink_metadata() else {
        return false;
    };
    if linked(&base) || !base.is_dir() || relative.as_os_str().is_empty() {
        return false;
    }
    for part in relative.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return false;
        }
        prefix.push(part);
        if !prefix
            .symlink_metadata()
            .is_ok_and(|m| !linked(&m) && same_device(&base, &m))
        {
            return false;
        }
    }
    true
}

fn sensitive(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".svn"
            | ".hg"
            | ".ssh"
            | ".gnupg"
            | ".aws"
            | ".env"
            | ".npmrc"
            | ".netrc"
            | ".kube"
            | ".codex"
            | "credentials.json"
            | "auth.json"
            | "id_rsa"
            | "id_ed25519"
            | "cookies"
            | "login data"
            | "history"
            | "bookmarks"
            | "local storage"
            | "indexeddb"
            | "session storage"
            | "keychains"
            | "msg"
            | "filestorage"
    ) || name.starts_with(".env.")
        || name.ends_with(".keychain-db")
        || name.ends_with(".app")
        || name.ends_with(".photoslibrary")
        || name.ends_with(".p12")
        || name.ends_with(".pem")
}

struct Walk<'a> {
    task: &'a Task,
    root: &'a fs::Metadata,
    hash: Sha256,
    remaining: usize,
}
impl Walk<'_> {
    fn visit(&mut self, path: &Path, depth: usize) -> Result<u64, String> {
        self.task.check()?;
        if depth > 96 || self.remaining == 0 {
            return Err("目录过大，已跳过".into());
        }
        self.remaining -= 1;
        let m = path.symlink_metadata().map_err(|_| CHANGED)?;
        let name = path.file_name().and_then(|s| s.to_str()).ok_or(UNSAFE)?;
        if !same_device(self.root, &m)
            || sensitive(&name.to_lowercase())
            || name.chars().any(char::is_control)
        {
            return Err(UNSAFE.into());
        }
        self.hash.update((name.len() as u64).to_le_bytes());
        self.hash.update(name.as_bytes());
        self.hash
            .update([m.is_dir() as u8, m.is_file() as u8, linked(&m) as u8]);
        self.hash.update(m.len().to_le_bytes());
        let time = m
            .modified()
            .map_err(|_| CHANGED)?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| CHANGED)?;
        self.hash.update(time.as_nanos().to_le_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            for n in [
                m.dev(),
                m.ino(),
                m.ctime() as u64,
                m.ctime_nsec() as u64,
                m.nlink(),
            ] {
                self.hash.update(n.to_le_bytes());
            }
            if depth == 0 && m.is_file() && m.nlink() != 1 {
                return Err(UNSAFE.into());
            }
        }
        // A dependency's nested link moves with the tree. Never visit its target.
        if linked(&m) {
            if depth == 0 || cfg!(windows) {
                return Err(UNSAFE.into());
            }
            return Ok(0);
        }
        if m.is_file() {
            return Ok(m.len());
        }
        if !m.is_dir() {
            return Err(UNSAFE.into());
        }
        let mut children = Vec::new();
        for child in fs::read_dir(path).map_err(|_| UNSAFE)? {
            self.task.check()?;
            if children.len() >= self.remaining {
                return Err("目录过大，已跳过".into());
            }
            children.push(child.map_err(|_| CHANGED)?.file_name());
        }
        children.sort_unstable();
        self.hash.update((children.len() as u64).to_le_bytes());
        let mut bytes = 0u64;
        for child in children {
            bytes = bytes.saturating_add(self.visit(&path.join(child), depth + 1)?);
        }
        Ok(bytes)
    }
}

impl Snapshot {
    pub fn read(task: &Task, home: &Path, path: &Path) -> Result<Self, String> {
        if !direct(home, path) || path.to_str().is_none() {
            return Err(UNSAFE.into());
        }
        let m = path.symlink_metadata().map_err(|_| CHANGED)?;
        let mut walk = Walk {
            task,
            root: &m,
            hash: Sha256::new(),
            remaining: 500_000,
        };
        let bytes = walk.visit(path, 0)?;
        if !direct(home, path)
            || path.symlink_metadata().and_then(|x| x.modified()).ok() != m.modified().ok()
        {
            return Err(CHANGED.into());
        }
        Ok(Self {
            path: path.into(),
            bytes,
            directory: m.is_dir(),
            modified: timestamp(m.modified().map_err(|_| CHANGED)?),
            digest: walk.hash.finalize().into(),
        })
    }
    pub fn verify(&self, task: &Task, home: &Path) -> Result<(), String> {
        let same = Self::read(task, home, &self.path).as_ref() == Ok(self);
        task.check()?;
        if !same {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub fn trash(&self) -> Result<(), String> {
        trash(&self.path, self.directory)
    }
}

#[cfg(target_os = "macos")]
fn trash(path: &Path, directory: bool) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = if directory {
        NSURL::from_directory_path(path)
    } else {
        NSURL::from_file_path(path)
    }
    .ok_or(CHANGED)?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|_| "无法移入废纸篓，请关闭相关应用并检查权限".to_owned())
}

#[cfg(not(target_os = "macos"))]
fn trash(path: &Path, directory: bool) -> Result<(), String> {
    use std::process::Command;
    #[cfg(windows)]
    let result=Command::new("powershell.exe").env("TOOLBOX_ITEM",path)
        .args(["-NoProfile","-NonInteractive","-Command",if directory {
          "$ErrorActionPreference='Stop'; Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($env:TOOLBOX_ITEM,'OnlyErrorDialogs','SendToRecycleBin','ThrowException')"
        }else{
          "$ErrorActionPreference='Stop'; Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($env:TOOLBOX_ITEM,'OnlyErrorDialogs','SendToRecycleBin','ThrowException')"
        }]).output();
    #[cfg(not(windows))]
    let result = {
        let _ = directory;
        Command::new("/usr/bin/gio")
            .args(["trash", "--"])
            .arg(path)
            .output()
    };
    if result.is_ok_and(|r| r.status.success()) {
        Ok(())
    } else {
        Err("系统回收站不可用，已停止清理".into())
    }
}
