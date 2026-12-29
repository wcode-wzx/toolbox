//! Fixed scan scopes. Paths from preferences can only narrow the search.
use crate::{
    cache_cleanup::{now_seconds, CacheTarget, CleanOperation, InternalTarget},
    safety::{direct, linked, same_device, timestamp, Snapshot},
    task::Task,
};
use serde::Deserialize;
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub projects: bool,
    pub downloads: bool,
    pub documents: bool,
    pub messengers: bool,
    pub containers: bool,
    pub exclude: Vec<String>,
}
const DEV: &str = "开发缓存";
pub const BUILD: &str = "构建产物";
const APP: &str = "应用缓存";
const SYSTEM: &str = "系统垃圾";
const LARGE: &str = "大文件";
const SETUP: &str = "安装包";
const LIMIT: usize = 600;
const MIB: u64 = 1024 * 1024;

pub struct Discovery<'a> {
    home: &'a Path,
    task: &'a Task,
    excluded: Vec<PathBuf>,
    seen: HashSet<PathBuf>,
    budget: usize,
    base: fs::Metadata,
    pub targets: Vec<InternalTarget>,
    pub skipped: usize,
    pub truncated: bool,
}

fn normalized(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}
impl<'a> Discovery<'a> {
    pub fn new(home: &'a Path, task: &'a Task, options: &Options) -> Result<Self, String> {
        if options.exclude.len() > 100 {
            return Err("保护路径不能超过 100 条".into());
        }
        let mut excluded = Vec::new();
        for line in &options.exclude {
            let line = line.trim();
            let rel = Path::new(line.strip_prefix("~/").ok_or("保护路径须以 ~/ 开头")?);
            if rel.as_os_str().is_empty()
                || rel.components().any(|p| !matches!(p, Component::Normal(_)))
                || line.contains(['*', '?', '\0'])
                || line.len() > 1024
            {
                return Err("请输入明确的保护路径，不支持通配符或上级目录".into());
            }
            let path = home.join(rel);
            excluded.push(normalized(&path));
            if let Ok(actual) = path.canonicalize() {
                excluded.push(normalized(&actual));
            }
        }
        Ok(Self {
            home,
            task,
            excluded,
            seen: HashSet::new(),
            budget: 60_000,
            base: home.metadata().map_err(|_| "用户目录不可用")?,
            targets: vec![],
            skipped: 0,
            truncated: false,
        })
    }
    fn blocked(&self, path: &Path, whole: bool) -> bool {
        let p = normalized(path);
        self.excluded
            .iter()
            .any(|e| p.starts_with(e) || (whole && e.starts_with(&p)))
    }
    fn add(
        &mut self,
        path: PathBuf,
        category: &str,
        title: &str,
        desc: &str,
        dir: bool,
    ) -> Result<(), String> {
        self.task.check()?;
        if self.targets.len() >= LIMIT {
            self.truncated = true;
            return Ok(());
        }
        if self.blocked(&path, true)
            || path.as_os_str().len() > 1500
            || !self.seen.insert(normalized(&path))
        {
            return Ok(());
        }
        let Ok(meta) = path.symlink_metadata() else {
            return Ok(());
        };
        if linked(&meta) || meta.is_dir() != dir {
            return Ok(());
        }
        let snap = match Snapshot::read(self.task, self.home, &path) {
            Ok(s) if s.bytes > 0 => s,
            Ok(_) => return Ok(()),
            Err(_) => {
                self.task.check()?;
                self.skipped += 1;
                return Ok(());
            }
        };
        let cleanable = category != LARGE;
        let public = CacheTarget {
            id: format!("item-{}", self.targets.len()),
            name: title.into(),
            category: category.into(),
            description: desc.into(),
            path: Some(format!(
                "~/{}",
                path.strip_prefix(self.home)
                    .map_err(|_| "目录越界")?
                    .display()
            )),
            size_bytes: snap.bytes,
            available: true,
            cleanable,
            detail: None,
            modified: snap.modified,
            method: if cleanable { "trash" } else { "inspect" },
            review: category != DEV,
        };
        self.targets.push(InternalTarget {
            public,
            operation: Some(CleanOperation::Local(snap)),
        });
        Ok(())
    }
    pub fn collect(&mut self, options: &Options) -> Result<(), String> {
        for (name, paths) in [
            (
                "Python · pip",
                &[
                    "Library/Caches/pip",
                    ".cache/pip",
                    "AppData/Local/pip/Cache",
                ][..],
            ),
            (
                "Python · uv",
                &["Library/Caches/uv", ".cache/uv", "AppData/Local/uv/cache"],
            ),
            (
                "Node.js · npm",
                &[
                    ".npm/_cacache",
                    "Library/Caches/npm/_cacache",
                    "AppData/Local/npm-cache/_cacache",
                ],
            ),
            (
                "Node.js · pnpm",
                &[
                    "Library/Caches/pnpm",
                    ".cache/pnpm",
                    "AppData/Local/pnpm-cache",
                ],
            ),
            ("Rust · Cargo", &[".cargo/registry/cache"]),
            (
                "Go · 编译缓存",
                &[
                    "Library/Caches/go-build",
                    ".cache/go-build",
                    "AppData/Local/go-build",
                ],
            ),
            (
                "Homebrew · 下载缓存",
                &["Library/Caches/Homebrew/downloads"],
            ),
        ] {
            for path in paths {
                self.add(
                    self.home.join(path),
                    DEV,
                    name,
                    "可重新下载或构建，离线开发时请保留。",
                    true,
                )?;
            }
        }
        for (name, path) in [
            ("Safari", "Library/Caches/com.apple.Safari/WebKitCache"),
            ("VS Code", "Library/Application Support/Code/Cache"),
            (
                "VS Code · 代码缓存",
                "Library/Application Support/Code/Code Cache",
            ),
            (
                "VS Code · 图形缓存",
                "Library/Application Support/Code/GPUCache",
            ),
            ("Chrome", ".cache/google-chrome/Default/Cache"),
            ("VS Code", ".config/Code/Cache"),
            (
                "Chrome",
                "AppData/Local/Google/Chrome/User Data/Default/Cache",
            ),
            ("VS Code", "AppData/Roaming/Code/Cache"),
        ] {
            self.add(
                self.home.join(path),
                APP,
                name,
                "仅程序缓存，请先关闭应用。",
                true,
            )?;
        }
        for (name, base) in [
            ("Chrome", "Library/Caches/Google/Chrome"),
            ("Edge", "Library/Caches/Microsoft Edge"),
            ("Firefox", "Library/Caches/Firefox/Profiles"),
        ] {
            for profile in self.entries(&self.home.join(base))? {
                let id = profile.file_name().unwrap_or_default().to_string_lossy();
                let leaf = if name == "Firefox" {
                    "cache2"
                } else if id == "Default" || id.starts_with("Profile ") {
                    "Cache"
                } else {
                    continue;
                };
                self.add(
                    profile.join(leaf),
                    APP,
                    name,
                    "仅网页缓存，清理前请退出浏览器。",
                    true,
                )?;
            }
        }
        if options.messengers {
            for (name,base) in [
                ("微信","Library/Containers/com.tencent.xinWeChat/Data/Library/Caches/com.tencent.xinWeChat"),
                ("微信","Library/Containers/com.tencent.xinWeChat/Data/Library/Caches/com.tencent.WeChat"),
                ("飞书","Library/Application Support/LarkShell"),
                ("飞书","Library/Application Support/LarkShell/Default"),
                ("飞书","Library/Caches/com.electron.lark"),
            ]{
                for child in ["Cache","GPUCache","Code Cache","WebKitCache","fsCachedData"]{
                    self.add(self.home.join(base).join(child),APP,name,"仅程序渲染缓存，跳过聊天记录、附件和账号目录。",true)?;
                }
            }
        }
        for (base, kind) in [
            ("Library/Logs", "log"),
            ("Library/Logs/DiagnosticReports", "log"),
            ("Library/Logs/CrashReporter", "log"),
            ("Library/Caches/TemporaryItems", "tmp"),
            (".cache/tmp", "tmp"),
            ("AppData/Local/Temp", "tmp"),
        ] {
            for path in self.entries(&self.home.join(base))? {
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with('.')
                    || !(name.ends_with(&format!(".{kind}"))
                        || kind == "log" && name.ends_with(".ips"))
                {
                    continue;
                }
                let Some(when) = path.symlink_metadata().ok().and_then(|m| m.modified().ok())
                else {
                    continue;
                };
                if now_seconds().saturating_sub(timestamp(when)) < 7 * 86400 {
                    continue;
                }
                self.add(
                    path.clone(),
                    SYSTEM,
                    name,
                    "超过 7 天未修改的用户日志或临时文件。",
                    false,
                )?;
            }
        }
        if options.downloads {
            self.walk(&self.home.join("Downloads"), Scope::Downloads, 0)?
        }
        if options.documents {
            for dir in ["Desktop", "Documents"] {
                self.walk(&self.home.join(dir), Scope::Personal, 0)?
            }
        }
        if options.projects {
            for dir in [
                "Developer",
                "Projects",
                "Code",
                "workspace",
                "src",
                "dev",
                "alg",
                "Documents/Projects",
            ] {
                self.walk(&self.home.join(dir), Scope::Projects, 0)?;
            }
        }
        Ok(())
    }
    fn entries(&mut self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        self.task.check()?;
        let mut paths = vec![];
        if self.blocked(dir, false) || !direct(self.home, dir) {
            return Ok(paths);
        }
        let Ok(entries) = fs::read_dir(dir) else {
            self.skipped += 1;
            return Ok(paths);
        };
        for entry in entries {
            self.task.check()?;
            if self.budget == 0 || self.targets.len() >= LIMIT {
                self.truncated = true;
                break;
            }
            self.budget -= 1;
            if let Ok(entry) = entry {
                paths.push(entry.path())
            } else {
                self.skipped += 1
            }
        }
        paths.sort_unstable();
        Ok(paths)
    }
    fn walk(&mut self, dir: &Path, scope: Scope, depth: usize) -> Result<(), String> {
        if depth > 6 || self.budget == 0 {
            return Ok(());
        }
        let entries = self.entries(dir)?;
        for path in entries {
            self.task.check()?;
            if self.targets.len() >= LIMIT {
                self.truncated = true;
                break;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.')
                || name.chars().any(char::is_control)
                || self.blocked(&path, false)
            {
                continue;
            }
            let Ok(m) = path.symlink_metadata() else {
                continue;
            };
            if linked(&m) || !same_device(&self.base, &m) {
                continue;
            }
            let lower = name.to_lowercase();
            if m.is_dir() {
                if ["node_modules", "target", "dist", "build"].contains(&name) {
                    if !matches!(scope, Scope::Projects) {
                        continue;
                    }
                    if known_build(self.home, &path) {
                        let project = dir.file_name().unwrap_or_default().to_string_lossy();
                        self.add(
                            path.clone(),
                            BUILD,
                            &format!("{project} / {name}"),
                            "请确认可重新构建，且目录内没有手工保存的文件。",
                            true,
                        )?;
                    }
                    continue;
                }
                if [
                    "vendor",
                    "Library",
                    "Pictures",
                    "Music",
                    "Movies",
                    "iCloud Drive",
                    "Backups",
                ]
                .contains(&name)
                    || [
                        ".app",
                        ".bundle",
                        ".framework",
                        ".photoslibrary",
                        ".git",
                        ".xcodeproj",
                        ".pkg",
                        ".sparsebundle",
                        ".backupbundle",
                        ".icloud",
                    ]
                    .iter()
                    .any(|s| lower.ends_with(s))
                {
                    continue;
                }
                self.walk(&path, scope, depth + 1)?;
            } else if m.is_file() && !matches!(scope, Scope::Projects) {
                if matches!(scope, Scope::Downloads)
                    && (lower.ends_with(".pkg") || lower.ends_with(".dmg"))
                {
                    self.add(
                        path.clone(),
                        SETUP,
                        name,
                        "仅下载的安装包，请确认无需保留或重新安装。",
                        false,
                    )?;
                } else if m.len() >= 10 * MIB
                    && ![".icloud", ".download", ".part", ".crdownload"]
                        .iter()
                        .any(|s| lower.ends_with(s))
                {
                    self.add(
                        path.clone(),
                        LARGE,
                        name,
                        "个人文件仅供定位，不能在此清理。",
                        false,
                    )?;
                }
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
enum Scope {
    Downloads,
    Personal,
    Projects,
}

pub fn known_build(home: &Path, path: &Path) -> bool {
    let Some(dir) = path.parent() else {
        return false;
    };
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if !direct(home, path) {
        return false;
    }
    let marker = |name: &str| {
        dir.join(name)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !linked(&m))
    };
    let node = marker("package.json");
    match name {
        "node_modules" => {
            node && [".bin", ".pnpm", ".package-lock.json", ".yarn-integrity"]
                .iter()
                .any(|p| direct(home, &path.join(p)))
        }
        "target" => {
            marker("Cargo.toml")
                && [".rustc_info.json", "CACHEDIR.TAG"]
                    .iter()
                    .any(|p| direct(home, &path.join(p)))
        }
        "dist" | "build" => {
            node && ["index.html", "assets", "static", "manifest.json"]
                .iter()
                .any(|p| direct(home, &path.join(p)))
                || name == "build"
                    && (marker("build.gradle") || marker("build.gradle.kts"))
                    && direct(home, &path.join("intermediates"))
        }
        _ => false,
    }
}
