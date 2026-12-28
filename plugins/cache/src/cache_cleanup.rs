use crate::task::Task;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Serialize)]
pub struct CacheTarget {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub path: Option<String>,
    pub size_bytes: u64,
    pub available: bool,
    pub cleanable: bool,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheScan {
    pub scan_id: u64,
    pub targets: Vec<CacheTarget>,
    pub total_bytes: u64,
    pub scanned_at: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CacheCleanRequest {
    pub scan_id: u64,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheCleanItem {
    pub id: String,
    pub name: String,
    pub success: bool,
    pub bytes_removed: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheCleanResult {
    pub items: Vec<CacheCleanItem>,
    pub cancelled: bool,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheProgress {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub percent: u8,
    pub target_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CleanOperation {
    Directory {
        path: PathBuf,
        identity: DirectoryId,
    },
    DockerBuilder {
        program: PathBuf,
        context: String,
        engine: String,
    },
    KiriBuilder {
        program: PathBuf,
    },
    KiriForge {
        program: PathBuf,
    },
}

#[derive(Debug, Clone)]
struct InternalTarget {
    public: CacheTarget,
    operation: Option<CleanOperation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DirectoryId {
    canonical: PathBuf,
    #[cfg(unix)]
    device_inode: (u64, u64),
    #[cfg(not(unix))]
    created: SystemTime,
}

fn directory_id(path: &Path) -> Result<DirectoryId, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_dir() {
        return Err("缓存目录已变化，请重新扫描".into());
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(DirectoryId {
        canonical: path.canonicalize().map_err(|e| e.to_string())?,
        #[cfg(unix)]
        device_inode: (metadata.dev(), metadata.ino()),
        #[cfg(not(unix))]
        created: metadata.created().map_err(|e| e.to_string())?,
    })
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn home_dir() -> Option<PathBuf> {
    dirs::home_dir()
}

fn display_path(path: &Path) -> String {
    if let Some(home) = home_dir() {
        if let Ok(relative) = path.strip_prefix(home) {
            return format!("~/{}", relative.display());
        }
    }
    path.display().to_string()
}

fn find_program(name: &str) -> Option<PathBuf> {
    let candidate = Path::new(name);
    if candidate.components().count() > 1 && candidate.is_file() {
        return Some(candidate.to_path_buf());
    }
    if let Some(path) = env::var_os("PATH") {
        for directory in env::split_paths(&path) {
            let path = directory.join(name);
            if path.is_file() {
                return Some(path);
            }
            #[cfg(windows)]
            for extension in [".exe", ".cmd", ".bat"] {
                let path = directory.join(format!("{name}{extension}"));
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    if name == "docker" {
        for directory in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
            let path = Path::new(directory).join(name);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    if name == "kiri" {
        if let Some(home) = home_dir() {
            let path = home.join(".kiri/bin/kiri");
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn run_docker(task: &Task, program: &Path, context: &str, args: &[&str]) -> Result<String, String> {
    let mut full_args = vec!["--context", context];
    full_args.extend_from_slice(args);
    task.run(program, &full_args)
}

fn parse_bytes(value: &str) -> Option<u64> {
    let value = value.trim().split('(').next().unwrap_or_default().trim();
    if value.is_empty() || value == "-" {
        return None;
    }
    let split_at = value.find(|character: char| !character.is_ascii_digit() && character != '.')?;
    let number = value[..split_at].parse::<f64>().ok()?;
    let unit = value[split_at..].trim().to_ascii_lowercase();
    let multiplier = match unit.as_str() {
        "b" => 1.0,
        "kb" | "kib" => 1024.0,
        "mb" | "mib" => 1024.0 * 1024.0,
        "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((number * multiplier).round() as u64)
}

fn directory_size(task: &Task, path: &Path) -> Result<u64, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
    if metadata.file_type().is_symlink() {
        return Ok(0);
    }
    if metadata.is_file() {
        return Ok(metadata.len());
    }
    if !metadata.is_dir() {
        return Ok(0);
    }
    let mut total: u64 = 0;
    for entry in
        fs::read_dir(path).map_err(|error| format!("读取 {} 失败：{error}", path.display()))?
    {
        task.check()?;
        let entry = entry.map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
        let child = entry.path();
        let metadata = fs::symlink_metadata(&child)
            .map_err(|error| format!("读取 {} 失败：{error}", child.display()))?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        total = total.saturating_add(if metadata.is_dir() {
            directory_size(task, &child)?
        } else {
            metadata.len()
        });
    }
    Ok(total)
}

fn clean_directory(task: &Task, path: &Path, identity: &DirectoryId) -> Result<u64, String> {
    let before = directory_size(task, path)?;
    if &directory_id(path)? != identity {
        return Err("缓存目录已变化，请重新扫描".into());
    }
    for entry in
        fs::read_dir(path).map_err(|error| format!("读取 {} 失败：{error}", path.display()))?
    {
        task.check()?;
        let entry = entry.map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
        let child = entry.path();
        let metadata = fs::symlink_metadata(&child)
            .map_err(|error| format!("读取 {} 失败：{error}", child.display()))?;
        if metadata.file_type().is_symlink() || metadata.is_file() {
            fs::remove_file(&child)
                .map_err(|error| format!("删除 {} 失败：{error}", child.display()))?;
        } else if metadata.is_dir() {
            fs::remove_dir_all(&child)
                .map_err(|error| format!("删除 {} 失败：{error}", child.display()))?;
        }
    }
    let after = directory_size(task, path)?;
    Ok(before.saturating_sub(after))
}

fn directory_target(
    task: &Task,
    id: &str,
    name: &str,
    category: &str,
    description: &str,
    path: PathBuf,
) -> InternalTarget {
    let result = directory_id(&path).and_then(|identity| {
        let size = directory_size(task, &path)?;
        Ok((
            size,
            CleanOperation::Directory {
                path: path.clone(),
                identity,
            },
        ))
    });
    let (size_bytes, operation, detail) = match result {
        Ok((size, op)) => (size, Some(op), None),
        Err(e) => (
            0,
            None,
            Some(if path.exists() {
                e
            } else {
                "未找到缓存目录".into()
            }),
        ),
    };
    let available = operation.is_some();
    InternalTarget {
        public: CacheTarget {
            id: id.into(),
            name: name.into(),
            category: category.into(),
            description: description.into(),
            path: Some(display_path(&path)),
            size_bytes,
            available,
            cleanable: available,
            detail,
        },
        operation,
    }
}

fn unavailable_target(
    id: &str,
    name: &str,
    category: &str,
    description: &str,
    detail: String,
    operation: Option<CleanOperation>,
) -> InternalTarget {
    InternalTarget {
        public: CacheTarget {
            id: id.into(),
            name: name.into(),
            category: category.into(),
            description: description.into(),
            path: None,
            size_bytes: 0,
            available: false,
            cleanable: false,
            detail: Some(detail),
        },
        operation,
    }
}

fn cache_directory_candidates() -> Vec<(String, String, String, String, Vec<PathBuf>)> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let cache = dirs::cache_dir().unwrap_or_else(|| home.join(".cache"));
    let pip_paths = if cfg!(windows) {
        vec![
            cache.join("pip/Cache"),
            cache.join("pip"),
            home.join(".cache/pip"),
        ]
    } else {
        vec![cache.join("pip"), home.join(".cache/pip")]
    };
    let uv_paths = if cfg!(windows) {
        vec![
            cache.join("uv/cache"),
            cache.join("uv"),
            home.join(".cache/uv"),
        ]
    } else {
        vec![cache.join("uv"), home.join(".cache/uv")]
    };
    let npm_paths = if cfg!(windows) {
        vec![
            cache.join("npm-cache/_cacache"),
            cache.join("npm/_cacache"),
            home.join(".npm/_cacache"),
        ]
    } else {
        vec![home.join(".npm/_cacache"), cache.join("npm/_cacache")]
    };
    vec![
        (
            "python-pip".into(),
            "Python · pip".into(),
            "Python".into(),
            "pip 下载的 wheel 和源码包缓存，可安全重新下载。".into(),
            pip_paths,
        ),
        (
            "python-uv".into(),
            "Python · uv".into(),
            "Python".into(),
            "uv 的包和构建缓存，可安全重新生成。".into(),
            uv_paths,
        ),
        (
            "node-npm".into(),
            "Node.js · npm".into(),
            "开发工具".into(),
            "npm 的内容寻址缓存，不会删除项目或全局安装的包。".into(),
            npm_paths,
        ),
        (
            "rust-cargo".into(),
            "Rust · Cargo registry".into(),
            "开发工具".into(),
            "Cargo 下载的 crate 压缩包缓存，构建时会按需重新下载。".into(),
            vec![home.join(".cargo/registry/cache")],
        ),
        (
            "homebrew".into(),
            "Homebrew".into(),
            "开发工具".into(),
            "Homebrew 下载的安装包缓存，不会卸载已安装的软件。".into(),
            vec![cache.join("Homebrew"), home.join("Library/Caches/Homebrew")],
        ),
    ]
}

fn docker_identity(task: &Task, program: &Path) -> Result<CleanOperation, String> {
    let context = task.run(program, &["context", "show"])?.trim().to_owned();
    if context.is_empty() || context.eq_ignore_ascii_case("kiri") {
        return Err("当前没有可用的独立 Docker 环境".into());
    }
    let engine = run_docker(task, program, &context, &["info", "--format", "{{.ID}}"])?
        .trim()
        .to_owned();
    if engine.is_empty() || engine == "<no value>" {
        return Err("无法确认 Docker 引擎身份".into());
    }
    Ok(CleanOperation::DockerBuilder {
        program: program.to_owned(),
        context,
        engine,
    })
}

fn docker_build_cache(task: &Task, program: &Path, context: &str) -> Result<(u64, String), String> {
    let output = run_docker(
        task,
        program,
        context,
        &["system", "df", "--format", "{{json .}}"],
    )?;
    for line in output.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value["Type"]
            .as_str()
            .is_some_and(|value| value.eq_ignore_ascii_case("Build Cache"))
        {
            let size = value["Size"].as_str().unwrap_or("0B");
            let reclaimable = value["Reclaimable"].as_str().unwrap_or("0B");
            return Ok((
                parse_bytes(reclaimable).unwrap_or(0),
                format!("总大小 {size}，可回收 {reclaimable}"),
            ));
        }
    }
    Err("Docker 没有返回构建缓存信息".into())
}

fn docker_target(task: &Task, program: Option<&Path>) -> InternalTarget {
    let mut target = unavailable_target(
        "docker-build",
        "Docker · BuildKit 构建缓存",
        "容器工具",
        "只清理当前 Docker 环境的构建缓存，不会删除镜像、容器或卷。",
        "未找到 docker 命令".into(),
        None,
    );
    let Some(program) = program else {
        return target;
    };
    match docker_identity(task, program).and_then(|op| {
        let CleanOperation::DockerBuilder { context, .. } = &op else {
            unreachable!()
        };
        let (size, detail) = docker_build_cache(task, program, context)?;
        target.public.path = Some(format!("Docker context: {context}"));
        target.public.size_bytes = size;
        target.public.detail = Some(detail);
        Ok(op)
    }) {
        Ok(op) => {
            target.public.available = true;
            target.public.cleanable = true;
            target.operation = Some(op);
        }
        Err(e) => target.public.detail = Some(e),
    }
    target
}

fn kiri_targets(task: &Task, program: Option<&Path>) -> Vec<InternalTarget> {
    let Some(program) = program else {
        return vec![unavailable_target(
            "kiri-build",
            "Kiri · BuildKit 构建缓存",
            "容器工具",
            "只清理 Kiri 的 BuildKit 构建缓存，不会删除镜像、容器或卷。",
            "未找到 kiri 命令".into(),
            None,
        )];
    };
    let mut targets = Vec::new();
    match task.run(program, &["system", "df", "--format", "{{json .}}"]) {
        Ok(output) => {
            let mut size = None;
            let mut detail = None;
            for line in output.lines() {
                let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                    continue;
                };
                if value["Type"]
                    .as_str()
                    .is_some_and(|value| value.eq_ignore_ascii_case("Build Cache"))
                {
                    let total = value["Size"].as_str().unwrap_or("0B");
                    let reclaimable = value["Reclaimable"].as_str().unwrap_or("0B");
                    size = Some(parse_bytes(reclaimable).unwrap_or(0));
                    detail = Some(format!("总大小 {total}，可回收 {reclaimable}"));
                }
            }
            if let Some(size) = size {
                targets.push(InternalTarget {
                    public: CacheTarget {
                        id: "kiri-build".into(),
                        name: "Kiri · BuildKit 构建缓存".into(),
                        category: "容器工具".into(),
                        description: "只清理 Kiri 的 BuildKit 构建缓存，不会删除镜像、容器或卷。"
                            .into(),
                        path: Some("Kiri Docker engine".into()),
                        size_bytes: size,
                        available: true,
                        cleanable: true,
                        detail,
                    },
                    operation: Some(CleanOperation::KiriBuilder {
                        program: program.to_path_buf(),
                    }),
                });
            }
        }
        Err(error) => targets.push(unavailable_target(
            "kiri-build",
            "Kiri · BuildKit 构建缓存",
            "容器工具",
            "只清理 Kiri 的 BuildKit 构建缓存，不会删除镜像、容器或卷。",
            format!("Kiri 引擎不可用：{error}"),
            None,
        )),
    }
    match task.run(program, &["forge", "du", "--json"]) {
        Ok(output) => {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(output.trim()) else {
                targets.push(unavailable_target(
                    "kiri-forge",
                    "Kiri · Forge 构建缓存",
                    "容器工具",
                    "清理 Kiri Forge 的构建、层和临时缓存。",
                    "Kiri Forge 返回了无法识别的大小信息".into(),
                    None,
                ));
                return targets;
            };
            let size = value["reclaimable_bytes"].as_u64().unwrap_or(0);
            let total = value["total_bytes"].as_u64().unwrap_or(0);
            targets.push(InternalTarget {
                public: CacheTarget {
                    id: "kiri-forge".into(),
                    name: "Kiri · Forge 构建缓存".into(),
                    category: "容器工具".into(),
                    description: "清理 Kiri Forge 的构建、层和临时缓存。".into(),
                    path: value["state_root"].as_str().map(str::to_owned),
                    size_bytes: size,
                    available: true,
                    cleanable: true,
                    detail: Some(format!(
                        "总大小 {}，可回收 {}",
                        format_bytes(total),
                        format_bytes(size)
                    )),
                },
                operation: Some(CleanOperation::KiriForge {
                    program: program.to_path_buf(),
                }),
            });
        }
        Err(error) => targets.push(unavailable_target(
            "kiri-forge",
            "Kiri · Forge 构建缓存",
            "容器工具",
            "清理 Kiri Forge 的构建、层和临时缓存。",
            format!("Kiri Forge 不可用：{error}"),
            None,
        )),
    }
    targets
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn progress_percent(current: usize, total: usize, maximum: u8) -> u8 {
    if total == 0 {
        return if current == 0 { 0 } else { maximum };
    }
    current
        .checked_mul(100)
        .and_then(|value| value.checked_div(total))
        .unwrap_or(100)
        .min(usize::from(maximum)) as u8
}

fn candidate(paths: &[PathBuf]) -> PathBuf {
    paths
        .iter()
        .find(|p| p.is_dir())
        .unwrap_or(&paths[0])
        .clone()
}

pub(crate) struct Plan {
    scan_id: u64,
    targets: Vec<InternalTarget>,
}

pub fn scan(task: &Task) -> Result<(CacheScan, Plan), String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut targets = Vec::new();
    for (id, name, category, description, candidates) in cache_directory_candidates() {
        task.check()?;
        targets.push(directory_target(
            task,
            &id,
            &name,
            &category,
            &description,
            candidate(&candidates),
        ));
    }
    targets.push(docker_target(task, find_program("docker").as_deref()));
    task.check()?;
    targets.extend(kiri_targets(task, find_program("kiri").as_deref()));
    task.check()?;
    // Keep scan tokens distinct across worker replacements and safe for JavaScript.
    let scan_id = (u64::from(std::process::id()) << 20) | NEXT.fetch_add(1, Ordering::Relaxed);
    let scan = CacheScan {
        scan_id,
        total_bytes: targets.iter().map(|t| t.public.size_bytes).sum(),
        targets: targets.iter().map(|t| t.public.clone()).collect(),
        scanned_at: now_seconds(),
    };
    Ok((scan, Plan { scan_id, targets }))
}

const CHANGED: &str = "清理目标已变化，请重新扫描并确认";

fn verify(task: &Task, target: &InternalTarget) -> Result<(), String> {
    task.check()?;
    let operation = target.operation.as_ref().ok_or(CHANGED)?;
    let same = match operation {
        CleanOperation::Directory { path, identity } => {
            let paths = cache_directory_candidates()
                .into_iter()
                .find(|t| t.0 == target.public.id)
                .ok_or(CHANGED)?
                .4;
            candidate(&paths) == *path && directory_id(path).as_ref() == Ok(identity)
        }
        CleanOperation::DockerBuilder { program, .. } => {
            find_program("docker").as_ref() == Some(program)
                && docker_identity(task, program)? == *operation
        }
        CleanOperation::KiriBuilder { program } | CleanOperation::KiriForge { program } => {
            find_program("kiri").as_ref() == Some(program)
                && kiri_targets(task, Some(program)).iter().any(|t| {
                    t.public.available
                        && t.public.id == target.public.id
                        && t.operation == target.operation
                        && t.public.path == target.public.path
                })
        }
    };
    if !same {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn clean_operation(task: &Task, operation: &CleanOperation) -> Result<(u64, String), String> {
    match operation {
        CleanOperation::Directory { path, identity } => {
            let bytes = clean_directory(task, path, identity)?;
            Ok((bytes, format!("已清理 {}", display_path(path))))
        }
        CleanOperation::DockerBuilder {
            program, context, ..
        } => {
            let output = run_docker(
                task,
                program,
                context,
                &["builder", "prune", "--all", "--force"],
            )?;
            let bytes = output
                .lines()
                .rev()
                .find_map(|line| {
                    line.split_once(':')
                        .and_then(|(_, value)| parse_bytes(value))
                })
                .unwrap_or(0);
            Ok((bytes, format!("Docker context {context} 已清理")))
        }
        CleanOperation::KiriBuilder { program } => {
            let output = task.run(program, &["builder", "prune", "--all", "--force"])?;
            let bytes = output
                .lines()
                .rev()
                .find_map(|line| {
                    line.split_once(':')
                        .and_then(|(_, value)| parse_bytes(value))
                })
                .unwrap_or(0);
            Ok((bytes, "Kiri BuildKit 已清理".into()))
        }
        CleanOperation::KiriForge { program } => {
            let output = task.run(program, &["forge", "prune", "--all", "--force"])?;
            let bytes = output
                .lines()
                .find_map(|line| {
                    line.split_once(':')
                        .and_then(|(_, value)| parse_bytes(value))
                })
                .unwrap_or(0);
            Ok((bytes, "Kiri Forge 已清理".into()))
        }
    }
}

impl Plan {
    pub fn clean(
        &self,
        request: CacheCleanRequest,
        task: &Task,
        mut progress: impl FnMut(CacheProgress),
    ) -> Result<CacheCleanResult, String> {
        if request.scan_id != self.scan_id {
            return Err(CHANGED.into());
        }
        clean_targets(request, task, &mut progress, &self.targets, verify)
    }
}

fn clean_targets(
    request: CacheCleanRequest,
    task: &Task,
    progress: &mut impl FnMut(CacheProgress),
    targets: &[InternalTarget],
    validate: impl Fn(&Task, &InternalTarget) -> Result<(), String>,
) -> Result<CacheCleanResult, String> {
    let mut seen = HashSet::new();
    let requested = request
        .ids
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect::<Vec<_>>();
    let total = requested.len();
    progress(CacheProgress {
        phase: "preparing".into(),
        current: 0,
        total,
        percent: 0,
        target_id: None,
        message: "正在读取缓存状态…".into(),
    });
    // Validate the entire batch before touching any target. Never substitute
    // a newly discovered operation for one the user confirmed.
    let mut selected = Vec::new();
    for id in requested {
        let target = targets
            .iter()
            .find(|t| {
                t.public.id == id
                    && t.public.available
                    && t.public.cleanable
                    && t.public.size_bytes > 0
            })
            .ok_or(CHANGED)?;
        selected.push(target);
    }
    // Check the first target last, immediately before the first write.
    for target in selected.iter().skip(1) {
        validate(task, target)?;
    }
    let mut items = Vec::new();
    for (index, target) in selected.into_iter().enumerate() {
        if task.check().is_err() {
            break;
        }
        let id = target.public.id.clone();
        let target_name = &target.public.name;
        let current = index + 1;
        progress(CacheProgress {
            phase: "cleaning".into(),
            current: index,
            total,
            percent: progress_percent(index, total, 99),
            target_id: Some(id.clone()),
            message: format!("正在清理 {target_name}…"),
        });
        let result = match validate(task, target) {
            Ok(()) => clean_operation(task, target.operation.as_ref().ok_or(CHANGED)?),
            Err(e) if index == 0 => return Err(e),
            Err(e) => Err(e),
        };
        let failed = result.is_err();
        match result {
            Ok((bytes, detail)) => items.push(CacheCleanItem {
                id,
                name: target.public.name.clone(),
                success: true,
                bytes_removed: bytes,
                detail,
            }),
            Err(error) => items.push(CacheCleanItem {
                id,
                name: target.public.name.clone(),
                success: false,
                bytes_removed: 0,
                detail: error,
            }),
        }
        progress(CacheProgress {
            phase: "cleaning".into(),
            current,
            total,
            percent: progress_percent(current, total, 99),
            target_id: Some(
                items
                    .last()
                    .map_or_else(String::new, |item| item.id.clone()),
            ),
            message: format!("已处理 {target_name}"),
        });
        if failed {
            break;
        }
    }
    Ok(CacheCleanResult {
        cancelled: task.check().is_err(),
        total_bytes: items.iter().map(|item| item.bytes_removed).sum(),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_deduplicates_and_only_removes_selected_cache_contents() {
        let root = tempfile::tempdir().unwrap();
        let mut targets = Vec::new();
        for id in ["selected", "other"] {
            let path = root.path().join(id);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("data"), b"dummy").unwrap();
            targets.push(directory_target(&Task::default(), id, id, "", "", path));
        }
        let mut progress = Vec::new();
        let result = clean_targets(
            CacheCleanRequest {
                scan_id: 1,
                ids: vec!["selected".into(), "selected".into()],
            },
            &Task::default(),
            &mut |event| progress.push(event.percent),
            &targets,
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(result.items.len(), 1);
        assert!(result.items[0].success);
        assert_eq!(result.total_bytes, 5);
        assert!(root.path().join("selected").is_dir());
        assert!(!root.path().join("selected/data").exists());
        assert!(root.path().join("other/data").exists());
        assert_eq!(progress.first(), Some(&0));
        assert_eq!(progress.last(), Some(&99));
    }

    #[test]
    fn expired_plan_or_changed_member_aborts_the_whole_batch() {
        let root = tempfile::tempdir().unwrap();
        let task = Task::default();
        fs::write(root.path().join("keep"), b"data").unwrap();
        let first = directory_target(&task, "first", "first", "", "", root.path().to_owned());
        let mut second = first.clone();
        second.public.id = "second".into();
        let plan = Plan {
            scan_id: 42,
            targets: vec![first, second],
        };
        let request = CacheCleanRequest {
            scan_id: 41,
            ids: vec!["first".into(), "second".into()],
        };
        assert_eq!(
            plan.clean(request.clone(), &task, |_| {}).unwrap_err(),
            CHANGED
        );
        let result = clean_targets(request, &task, &mut |_| {}, &plan.targets, |_, target| {
            if target.public.id == "second" {
                Err(CHANGED.into())
            } else {
                Ok(())
            }
        });
        assert_eq!(result.unwrap_err(), CHANGED);
        assert!(root.path().join("keep").exists());
    }

    #[test]
    fn replacing_a_directory_at_the_same_path_requires_a_new_scan() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("cache");
        fs::create_dir(&path).unwrap();
        let id = directory_id(&path).unwrap();
        fs::rename(&path, root.path().join("previous")).unwrap();
        fs::create_dir(&path).unwrap();
        fs::write(path.join("keep"), b"data").unwrap();
        assert!(clean_directory(&Task::default(), &path, &id).is_err());
        assert!(path.join("keep").exists());
    }

    #[test]
    fn cancellation_stops_remaining_targets() {
        let task = Task::default();
        let root = tempfile::tempdir().unwrap();
        let mut targets = Vec::new();
        for id in ["one", "two"] {
            let path = root.path().join(id);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("data"), b"abc").unwrap();
            targets.push(directory_target(&task, id, id, "", "", path));
        }
        let result = clean_targets(
            CacheCleanRequest {
                scan_id: 1,
                ids: vec!["one".into(), "two".into()],
            },
            &task,
            &mut |p| {
                if p.current == 1 {
                    task.cancel()
                }
            },
            &targets,
            |t, _| t.check(),
        )
        .unwrap();
        assert!(result.cancelled);
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.total_bytes, 3);
        assert!(root.path().join("two/data").exists());
    }

    #[cfg(unix)]
    #[test]
    fn docker_context_and_engine_are_both_bound_to_the_scan() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("docker");
        fs::write(
            &path,
            r#"#!/bin/sh
case "$1" in
  context) cat "$0.context";;
  --context) case "$3" in
    info) cat "$0.engine";;
    system) echo '{"Type":"Build Cache","Size":"2MB","Reclaimable":"1MB"}';;
    *) exit 1;;
  esac;;
  *) exit 1;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let task = Task::default();
        fs::write(path.with_extension("context"), "A").unwrap();
        fs::write(path.with_extension("engine"), "one").unwrap();
        let target = docker_target(&task, Some(&path));
        assert!(target.public.available);
        let op = target.operation.unwrap();
        assert_eq!(docker_identity(&task, &path).unwrap(), op);
        fs::write(path.with_extension("context"), "B").unwrap();
        assert_ne!(docker_identity(&task, &path).unwrap(), op);
        fs::write(path.with_extension("context"), "A").unwrap();
        fs::write(path.with_extension("engine"), "two").unwrap();
        assert_ne!(docker_identity(&task, &path).unwrap(), op);
    }

    #[test]
    fn parses_human_sizes_and_reclaimable_suffixes() {
        assert_eq!(parse_bytes("0B"), Some(0));
        assert_eq!(parse_bytes("1.5GB"), Some(1_610_612_736));
        assert_eq!(parse_bytes("450.5MB (99%)"), Some(472_383_488));
        assert_eq!(parse_bytes("-"), None);
    }

    #[test]
    fn local_cache_ids_are_stable() {
        let ids = cache_directory_candidates()
            .into_iter()
            .map(|target| target.0)
            .collect::<Vec<_>>();
        for expected in [
            "python-pip",
            "python-uv",
            "node-npm",
            "rust-cargo",
            "homebrew",
        ] {
            assert!(ids.iter().any(|id| id == expected));
        }
    }
}
