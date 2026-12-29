use crate::{
    discovery::{Discovery, Options},
    safety::{Snapshot, CHANGED},
    task::Task,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
    pub modified: u64,
    pub method: &'static str,
    pub review: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheScan {
    pub protection: u8,
    pub free_bytes: Option<u64>,
    pub disk_bytes: Option<u64>,
    pub skipped: usize,
    pub truncated: bool,
    pub scan_id: u64,
    pub targets: Vec<CacheTarget>,
    pub total_bytes: u64,
    pub scanned_at: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheCleanRequest {
    #[serde(default)]
    pub confirm_review: bool,
    #[serde(default)]
    pub confirm_prune: bool,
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
pub(crate) enum CleanOperation {
    Local(Snapshot),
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
pub(crate) struct InternalTarget {
    pub public: CacheTarget,
    pub operation: Option<CleanOperation>,
}

pub(crate) fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn home_dir() -> Option<PathBuf> {
    dirs::home_dir()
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
            modified: 0,
            method: "prune",
            review: true,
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
                        modified: 0,
                        method: "prune",
                        review: true,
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
                    modified: 0,
                    method: "prune",
                    review: true,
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

pub(crate) struct Plan {
    scan_id: u64,
    issued: Instant,
    home: PathBuf,
    targets: Vec<InternalTarget>,
}

pub fn scan(task: &Task, options: Options) -> Result<(CacheScan, Plan), String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    task.check()?;
    let home = home_dir()
        .ok_or("用户目录不可用")?
        .canonicalize()
        .map_err(|_| "用户目录不可用")?;
    let mut discovery = Discovery::new(&home, task, &options)?;
    discovery.collect(&options)?;
    let mut targets = discovery.targets;
    if options.containers {
        task.check()?;
        targets.push(docker_target(task, find_program("docker").as_deref()));
        task.check()?;
        targets.extend(kiri_targets(task, find_program("kiri").as_deref()));
    }
    task.check()?;
    let scan_id = (u64::from(std::process::id()) << 20) | NEXT.fetch_add(1, Ordering::Relaxed);
    let scan = CacheScan {
        protection: 1,
        scan_id,
        free_bytes: fs2::available_space(&home).ok(),
        disk_bytes: fs2::total_space(&home).ok(),
        skipped: discovery.skipped,
        truncated: discovery.truncated,
        total_bytes: targets
            .iter()
            .filter(|t| t.public.cleanable)
            .map(|t| t.public.size_bytes)
            .sum(),
        targets: targets.iter().map(|t| t.public.clone()).collect(),
        scanned_at: now_seconds(),
    };
    Ok((
        scan,
        Plan {
            scan_id,
            issued: Instant::now(),
            home,
            targets,
        },
    ))
}

fn verify(task: &Task, home: &Path, target: &InternalTarget) -> Result<(), String> {
    task.check()?;
    let operation = target.operation.as_ref().ok_or(CHANGED)?;
    let same = match operation {
        CleanOperation::Local(snap) => {
            snap.verify(task, home)?;
            target.public.category != crate::discovery::BUILD
                || crate::discovery::known_build(home, &snap.path)
        }
        CleanOperation::DockerBuilder {
            program, context, ..
        } => {
            find_program("docker").as_ref() == Some(program)
                && docker_identity(task, program)? == *operation
                && docker_build_cache(task, program, context)?.0 == target.public.size_bytes
        }
        CleanOperation::KiriBuilder { program } | CleanOperation::KiriForge { program } => {
            find_program("kiri").as_ref() == Some(program)
                && kiri_targets(task, Some(program)).iter().any(|t| {
                    t.public.available
                        && t.public.id == target.public.id
                        && t.operation == target.operation
                        && t.public.path == target.public.path
                        && t.public.size_bytes == target.public.size_bytes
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
        CleanOperation::Local(snap) => {
            task.check()?;
            snap.trash()?;
            Ok((snap.bytes, "已移入废纸篓，清空后才会释放空间".into()))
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
    fn current(&self, id: u64) -> bool {
        self.scan_id == id && self.issued.elapsed() < Duration::from_secs(900)
    }
    pub fn reveal(&self, scan_id: u64, id: &str) -> Result<(), String> {
        if !self.current(scan_id) {
            return Err(CHANGED.into());
        }
        let Some(CleanOperation::Local(snapshot)) = self
            .targets
            .iter()
            .find(|t| t.public.id == id)
            .and_then(|t| t.operation.as_ref())
        else {
            return Err(CHANGED.into());
        };
        let path = &snapshot.path;
        if !crate::safety::direct(&self.home, path) {
            return Err(CHANGED.into());
        }
        #[cfg(target_os = "macos")]
        let result = std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .output();
        #[cfg(windows)]
        let result = std::process::Command::new("explorer.exe")
            .arg(path.parent().ok_or(CHANGED)?)
            .output();
        #[cfg(not(any(windows, target_os = "macos")))]
        let result = std::process::Command::new("/usr/bin/xdg-open")
            .arg(path.parent().ok_or(CHANGED)?)
            .output();
        if result.is_ok_and(|s| s.status.success()) {
            Ok(())
        } else {
            Err("无法在文件管理器中显示".into())
        }
    }
    pub fn clean(
        &self,
        request: CacheCleanRequest,
        task: &Task,
        mut progress: impl FnMut(CacheProgress),
    ) -> Result<CacheCleanResult, String> {
        if !self.current(request.scan_id) || request.ids.is_empty() || request.ids.len() > 650 {
            return Err(CHANGED.into());
        }
        clean_targets(
            request,
            task,
            &mut progress,
            &self.targets,
            |task, t| verify(task, &self.home, t),
            clean_operation,
        )
    }
}

fn clean_targets(
    request: CacheCleanRequest,
    task: &Task,
    progress: &mut impl FnMut(CacheProgress),
    targets: &[InternalTarget],
    validate: impl Fn(&Task, &InternalTarget) -> Result<(), String>,
    execute: impl Fn(&Task, &CleanOperation) -> Result<(u64, String), String>,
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
        message: "正在核对清理范围…".into(),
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
        if target.public.review && !request.confirm_review {
            return Err("请确认已逐项核对清理范围".into());
        }
        if target.public.method == "prune" && !request.confirm_prune {
            return Err("请单独确认不可撤销的容器清理".into());
        }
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
            Ok(()) => execute(task, target.operation.as_ref().ok_or(CHANGED)?),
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

    use std::fs;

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
}

#[cfg(test)]
mod safety_tests {
    use super::*;
    use std::fs;

    fn seed(home: &Path, path: &str) -> PathBuf {
        let f = home.join(path);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, b"testing").unwrap();
        f
    }
    fn plan(home: &Path, options: Options) -> Plan {
        let task = Task::default();
        let mut d = Discovery::new(home, &task, &options).unwrap();
        d.collect(&options).unwrap();
        Plan {
            home: home.into(),
            scan_id: 42,
            issued: Instant::now(),
            targets: d.targets,
        }
    }
    fn request(p: &Plan) -> CacheCleanRequest {
        CacheCleanRequest {
            scan_id: p.scan_id,
            ids: p.targets.iter().map(|t| t.public.id.clone()).collect(),
            confirm_prune: false,
            confirm_review: false,
        }
    }
    fn simulate(
        p: &Plan,
        req: CacheCleanRequest,
        task: &Task,
        progress: &mut impl FnMut(CacheProgress),
    ) -> Result<CacheCleanResult, String> {
        // Do not access the user's Trash. Use a disposable recovery directory.
        let trash = p.home.join("recovery");
        clean_targets(
            req,
            task,
            progress,
            &p.targets,
            |task, t| verify(task, &p.home, t),
            |_, op| {
                let CleanOperation::Local(s) = op else {
                    panic!("CLI must never run in tests")
                };
                fs::create_dir_all(&trash).unwrap();
                fs::rename(&s.path, trash.join(s.path.file_name().unwrap()))
                    .map_err(|e| e.to_string())?;
                Ok((s.bytes, "test".into()))
            },
        )
    }

    #[test]
    fn default_scope_covers_caches_but_never_user_downloads_or_chats() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        for path in [
            ".cache/pip/x",
            ".cache/uv/x",
            ".npm/_cacache/x",
            ".cache/pnpm/x",
            ".cargo/registry/cache/x",
            "Library/Caches/go-build/x",
            "Library/Caches/Homebrew/downloads/x",
            "Library/Application Support/Code/Cache/x",
            "Library/Caches/Google/Chrome/Default/Cache/x",
            "Library/Application Support/LarkShell/Cache/x",
            "Library/Application Support/LarkShell/Local Storage/data",
            "Downloads/installer.pkg",
            "Library/Logs/today.log",
            "Library/Caches/TemporaryItems/new.tmp",
            "Library/Caches/arbitrary/data",
            "Library/Containers/com.tencent.xinWeChat/Data/Documents/message.db",
        ] {
            seed(h, path);
        }
        for path in [
            "Library/Logs/old.log",
            "Library/Caches/TemporaryItems/old.tmp",
        ] {
            let f = seed(h, path);
            fs::File::open(f)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(1000))
                .unwrap();
        }
        let p = plan(h, Options::default());
        assert_eq!(p.targets.len(), 11);
        assert_eq!(p.targets.iter().filter(|t| !t.public.review).count(), 7);
        assert!(p.targets.iter().all(|t| t.public.method == "trash"));
        let p = plan(
            h,
            Options {
                messengers: true,
                downloads: true,
                ..Default::default()
            },
        );
        assert_eq!(p.targets.len(), 13);
    }

    #[test]
    fn project_artifacts_require_manifest_markers_and_no_sensitive_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        for path in [
            "Projects/ui/package.json",
            "Projects/ui/node_modules/.bin/tool",
            "Projects/ui/dist/index.html",
            "Projects/ui/build/static/a",
            "Projects/rust/Cargo.toml",
            "Projects/rust/target/.rustc_info.json",
            "Projects/notes/build/static/a",
            "Projects/doc/dist/important",
            "Projects/secret/package.json",
            "Projects/secret/dist/index.html",
            "Projects/secret/dist/.env",
            "Projects/hidden/package.json",
            "Projects/hidden/build/index.html",
            "Projects/hidden/build/.git/config",
            "Projects/nested/package.json",
            "Projects/nested/dist/personal.txt",
        ] {
            seed(h, path);
        }
        assert!(plan(h, Options::default()).targets.is_empty());
        let p = plan(
            h,
            Options {
                projects: true,
                ..Default::default()
            },
        );
        assert_eq!(p.targets.len(), 4);
        assert!(p
            .targets
            .iter()
            .all(|t| t.public.review && t.public.category == "构建产物"));
        assert!(simulate(&p, request(&p), &Task::default(), &mut |_| {})
            .unwrap_err()
            .contains("逐项"));
        assert!(!h.join("recovery").exists());
    }

    #[test]
    fn lost_project_marker_aborts_even_when_contents_are_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let manifest = seed(h, "Projects/Demo/package.json");
        let data = seed(h, "Projects/Demo/dist/index.html");
        let p = plan(
            h,
            Options {
                projects: true,
                ..Default::default()
            },
        );
        assert_eq!(p.targets.len(), 1);
        fs::rename(manifest, h.join("moved-manifest")).unwrap();
        let mut req = request(&p);
        req.confirm_review = true;
        assert_eq!(
            simulate(&p, req, &Task::default(), &mut |_| {}).unwrap_err(),
            CHANGED
        );
        assert!(data.exists());
    }

    #[test]
    fn arbitrary_paths_and_personal_files_are_never_cleanable() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        for path in [
            "Downloads/movie.mp4",
            "Documents/report.pdf",
            "Desktop/book.zip",
        ] {
            let f = seed(h, path);
            fs::OpenOptions::new()
                .write(true)
                .open(f)
                .unwrap()
                .set_len(20 * 1024 * 1024)
                .unwrap();
        }
        seed(h, "Downloads/old.dmg");
        let p = plan(
            h,
            Options {
                downloads: true,
                documents: true,
                ..Default::default()
            },
        );
        assert_eq!(p.targets.len(), 4);
        assert_eq!(p.targets.iter().filter(|t| !t.public.cleanable).count(), 3);
        let mut req = request(&p);
        req.confirm_review = true;
        assert!(simulate(&p, req, &Task::default(), &mut |_| {}).is_err());
        assert!(!h.join("recovery").exists());
        assert!(serde_json::from_str::<CacheCleanRequest>(
            r#"{"scan_id":42,"ids":["item-1"],"path":"/"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<Options>(r#"{"root":"/"}"#).is_err());
    }

    #[test]
    fn protected_children_and_redirected_paths_cannot_be_moved() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        seed(h, ".cache/pip/keep");
        seed(h, ".cache/uv/data");
        let opts = Options {
            exclude: vec!["~/.cache/PIP/keep".into(), "~/.cache/uv".into()],
            ..Default::default()
        };
        assert!(plan(h, opts).targets.is_empty());
        for value in ["~/../foo", "/tmp", "~/", "~/*"] {
            let bad = Options {
                exclude: vec![value.into()],
                ..Default::default()
            };
            assert!(Discovery::new(h, &Task::default(), &bad).is_err())
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            seed(h, "personal/_cacache/data");
            symlink(h.join("personal"), h.join(".npm")).unwrap();
            symlink(h.join("personal"), h.join(".cache/pnpm")).unwrap();
            assert_eq!(plan(h, Options::default()).targets.len(), 2);
        }
    }

    #[test]
    fn changed_tree_or_replacement_aborts_before_any_move() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let keep = seed(h, ".cache/pip/file");
        let second = seed(h, ".cache/uv/sub/data");
        let p = plan(h, Options::default());
        fs::write(&second, b"different").unwrap();
        assert_eq!(
            simulate(&p, request(&p), &Task::default(), &mut |_| {}).unwrap_err(),
            CHANGED
        );
        let p = plan(h, Options::default());
        fs::rename(h.join(".cache/uv"), h.join("previous")).unwrap();
        seed(h, ".cache/uv/sub/data");
        assert_eq!(
            simulate(&p, request(&p), &Task::default(), &mut |_| {}).unwrap_err(),
            CHANGED
        );
        assert!(keep.is_file() && second.is_file() && !h.join("recovery").exists());
    }

    #[test]
    fn plan_expires_rejects_forged_ids_and_requires_separate_prune_ack() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        seed(h, ".cache/pip/file");
        let mut p = plan(h, Options::default());
        let task = Task::default();
        let mut req = request(&p);
        req.scan_id = 1;
        assert!(p.clean(req, &task, |_| {}).is_err());
        let mut req = request(&p);
        req.ids.push("not-scanned".into());
        assert!(simulate(&p, req, &task, &mut |_| {}).is_err());
        p.issued -= Duration::from_secs(901);
        assert!(p.clean(request(&p), &task, |_| {}).is_err());
        p.targets[0].public.method = "prune";
        assert!(simulate(&p, request(&p), &task, &mut |_| {})
            .unwrap_err()
            .contains("单独确认"));
    }

    #[test]
    fn deduplication_cancellation_and_recovery_preserve_unselected_files() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        seed(h, ".cache/pip/data");
        let untouched = seed(h, ".cache/uv/data");
        let p = plan(h, Options::default());
        let task = Task::default();
        let mut req = request(&p);
        req.ids.push(req.ids[0].clone());
        let r = simulate(&p, req, &task, &mut |v| {
            assert_eq!(v.total, 2);
            if v.current == 1 {
                task.cancel()
            }
        })
        .unwrap();
        assert_eq!(r.items.len(), 1);
        assert!(r.cancelled && untouched.exists());
        assert_eq!(fs::read(h.join("recovery/pip/data")).unwrap(), b"testing");
        assert!(!h.join(".cache/pip").exists());
    }
}
