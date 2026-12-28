use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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
    pub targets: Vec<CacheTarget>,
    pub total_bytes: u64,
    pub scanned_at: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CacheCleanRequest {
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

#[derive(Debug, Clone)]
enum CleanOperation {
    Directory(PathBuf),
    DockerBuilder { context: String },
    KiriBuilder { program: PathBuf },
    KiriForge { program: PathBuf },
}

#[derive(Debug, Clone)]
struct InternalTarget {
    public: CacheTarget,
    operation: Option<CleanOperation>,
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

fn run_program(program: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{} 执行失败：{error}", program.display()))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if detail.is_empty() {
            format!("{} 退出码 {:?}", program.display(), output.status.code())
        } else {
            detail
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_docker(program: &Path, context: &str, args: &[&str]) -> Result<String, String> {
    let mut full_args = vec!["--context", context];
    full_args.extend_from_slice(args);
    run_program(program, &full_args)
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

fn directory_size(path: &Path) -> Result<u64, String> {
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
        let entry = entry.map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
        let child = entry.path();
        let metadata = fs::symlink_metadata(&child)
            .map_err(|error| format!("读取 {} 失败：{error}", child.display()))?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        total = total.saturating_add(if metadata.is_dir() {
            directory_size(&child)?
        } else {
            metadata.len()
        });
    }
    Ok(total)
}

fn clean_directory(path: &Path) -> Result<u64, String> {
    let before = if path.exists() {
        directory_size(path)?
    } else {
        0
    };
    if !path.exists() {
        return Ok(0);
    }
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(format!("缓存路径不是目录：{}", path.display()));
    }
    for entry in
        fs::read_dir(path).map_err(|error| format!("读取 {} 失败：{error}", path.display()))?
    {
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
    let after = directory_size(path).unwrap_or(0);
    Ok(before.saturating_sub(after))
}

fn directory_target(
    id: &str,
    name: &str,
    category: &str,
    description: &str,
    path: PathBuf,
) -> InternalTarget {
    let (available, size_bytes, detail) = if path.is_dir() {
        match directory_size(&path) {
            Ok(size) => (true, size, None),
            Err(error) => (false, 0, Some(error)),
        }
    } else {
        (false, 0, Some("未找到缓存目录".into()))
    };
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
        operation: Some(CleanOperation::Directory(path)),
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

fn docker_contexts(program: &Path) -> Vec<String> {
    let mut contexts = Vec::new();
    if let Ok(output) = run_program(program, &["context", "ls", "--format", "{{.Name}}"]) {
        contexts.extend(
            output
                .lines()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        );
    }
    let current = run_program(program, &["context", "show"])
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if let Some(current) = current {
        contexts.insert(0, current);
    }
    if contexts.is_empty() {
        contexts.push("default".into());
    }
    contexts.sort();
    contexts.dedup();
    contexts.retain(|context| !context.eq_ignore_ascii_case("kiri"));
    contexts
}

fn docker_build_cache(program: &Path, context: &str) -> Result<(u64, String), String> {
    let output = run_docker(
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

fn docker_target(program: Option<&Path>) -> InternalTarget {
    let Some(program) = program else {
        return unavailable_target(
            "docker-build",
            "Docker · BuildKit 构建缓存",
            "容器工具",
            "只清理 Docker 构建缓存，不会删除镜像、容器或卷。",
            "未找到 docker 命令".into(),
            None,
        );
    };
    for context in docker_contexts(program) {
        if let Ok((size, detail)) = docker_build_cache(program, &context) {
            return InternalTarget {
                public: CacheTarget {
                    id: "docker-build".into(),
                    name: "Docker · BuildKit 构建缓存".into(),
                    category: "容器工具".into(),
                    description: "只清理 Docker 构建缓存，不会删除镜像、容器或卷。".into(),
                    path: Some(format!("Docker context: {context}")),
                    size_bytes: size,
                    available: true,
                    cleanable: true,
                    detail: Some(detail),
                },
                operation: Some(CleanOperation::DockerBuilder { context }),
            };
        }
    }
    unavailable_target(
        "docker-build",
        "Docker · BuildKit 构建缓存",
        "容器工具",
        "只清理 Docker 构建缓存，不会删除镜像、容器或卷。",
        "Docker daemon 未运行或当前用户无法连接".into(),
        None,
    )
}

fn kiri_targets(program: Option<&Path>) -> Vec<InternalTarget> {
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
    match run_program(program, &["system", "df", "--format", "{{json .}}"]) {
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
    match run_program(program, &["forge", "du", "--json"]) {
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

fn collect_targets() -> Vec<InternalTarget> {
    let mut targets = Vec::new();
    for (id, name, category, description, candidates) in cache_directory_candidates() {
        let path = candidates
            .iter()
            .find(|path| path.is_dir())
            .cloned()
            .unwrap_or_else(|| candidates[0].clone());
        targets.push(directory_target(&id, &name, &category, &description, path));
    }
    targets.push(docker_target(find_program("docker").as_deref()));
    targets.extend(kiri_targets(find_program("kiri").as_deref()));
    targets
}

pub fn scan() -> CacheScan {
    let targets = collect_targets()
        .into_iter()
        .map(|target| target.public)
        .collect::<Vec<_>>();
    CacheScan {
        total_bytes: targets.iter().map(|target| target.size_bytes).sum(),
        targets,
        scanned_at: now_seconds(),
    }
}

fn clean_operation(operation: &CleanOperation) -> Result<(u64, String), String> {
    match operation {
        CleanOperation::Directory(path) => {
            let bytes = clean_directory(path)?;
            Ok((bytes, format!("已清理 {}", display_path(path))))
        }
        CleanOperation::DockerBuilder { context } => {
            let program = find_program("docker").ok_or("未找到 docker 命令")?;
            let output = run_docker(&program, context, &["builder", "prune", "--all", "--force"])?;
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
            let output = run_program(program, &["builder", "prune", "--all", "--force"])?;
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
            let output = run_program(program, &["forge", "prune", "--all", "--force"])?;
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

pub fn clean_with_progress<F>(request: CacheCleanRequest, mut progress: F) -> CacheCleanResult
where
    F: FnMut(CacheProgress),
{
    clean_targets(request, &mut progress, collect_targets)
}

fn clean_targets(
    request: CacheCleanRequest,
    progress: &mut impl FnMut(CacheProgress),
    discover: impl FnOnce() -> Vec<InternalTarget>,
) -> CacheCleanResult {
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
    let targets = discover();
    let mut items = Vec::new();
    for (index, id) in requested.into_iter().enumerate() {
        let current = index + 1;
        let target_name = targets
            .iter()
            .find(|target| target.public.id == id)
            .map(|target| target.public.name.clone())
            .unwrap_or_else(|| "未知缓存".into());
        progress(CacheProgress {
            phase: "cleaning".into(),
            current: index,
            total,
            percent: progress_percent(index, total, 99),
            target_id: Some(id.clone()),
            message: format!("正在清理 {target_name}…"),
        });
        let Some(target) = targets.iter().find(|target| target.public.id == id) else {
            items.push(CacheCleanItem {
                id,
                name: "未知缓存".into(),
                success: false,
                bytes_removed: 0,
                detail: "缓存项目已变化，请重新扫描".into(),
            });
            continue;
        };
        let result = if !target.public.available || !target.public.cleanable {
            Err(target
                .public
                .detail
                .clone()
                .unwrap_or_else(|| "当前不可清理".into()))
        } else {
            target
                .operation
                .as_ref()
                .ok_or_else(|| "当前不可清理".to_string())
                .and_then(clean_operation)
        };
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
    }
    progress(CacheProgress {
        phase: "complete".into(),
        current: total,
        total,
        percent: 100,
        target_id: None,
        message: "缓存清理完成".into(),
    });
    CacheCleanResult {
        total_bytes: items.iter().map(|item| item.bytes_removed).sum(),
        items,
    }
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
            targets.push(directory_target(id, id, "", "", path));
        }
        let mut progress = Vec::new();
        let result = clean_targets(
            CacheCleanRequest {
                ids: vec!["selected".into(), "selected".into(), "missing".into()],
            },
            &mut |event| progress.push(event.percent),
            || targets,
        );
        assert_eq!(result.items.len(), 2);
        assert!(result.items[0].success && !result.items[1].success);
        assert_eq!(result.total_bytes, 5);
        assert!(root.path().join("selected").is_dir());
        assert!(!root.path().join("selected/data").exists());
        assert!(root.path().join("other/data").exists());
        assert_eq!(progress.first(), Some(&0));
        assert_eq!(progress.last(), Some(&100));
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
