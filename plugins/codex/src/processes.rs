//! Local, user-scoped inventory. Never match arguments, arbitrary path substrings
//! or process groups. Only the snapshot displayed for confirmation is eligible.
use anyhow::{Context, Result, ensure};
use std::{process::Command, thread, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pid: u32,
    started: String,
    executable: String,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Desktop,
    Host,
    Worker,
    Helper,
}

fn classify(path: &str) -> Option<Kind> {
    let name = path.rsplit('/').next()?;
    match name {
        "Codex" | "codex-desktop" => Some(Kind::Desktop),
        "ChatGPT" if path.ends_with(".app/Contents/MacOS/ChatGPT") => Some(Kind::Host),
        "codex" | "codex-cli" | "codex-app-server" | "codex-code-mode-host" | "codex-exec" => {
            Some(Kind::Worker)
        }
        "SkyComputerUseService"
            if path.ends_with("/Codex Computer Use.app/Contents/MacOS/SkyComputerUseService") =>
        {
            Some(Kind::Helper)
        }
        _ if (path.contains("/ChatGPT.app/Contents/Frameworks/")
            || path.contains("/Codex.app/Contents/Frameworks/"))
            && (name.starts_with("Codex (")
                || name.starts_with("Codex Helper")
                || (name == "browser_crashpad_handler"
                    && path.contains("/Codex Framework.framework/"))) =>
        {
            Some(Kind::Helper)
        }
        _ => None,
    }
}

impl Target {
    pub fn label(&self) -> String {
        let label = match self.kind {
            Kind::Desktop => "Codex 桌面端",
            Kind::Host => "ChatGPT 桌面端（整个应用）",
            Kind::Worker if self.executable.contains("/.vscode/") => "VS Code 的 Codex 扩展",
            Kind::Worker if self.executable.contains("/app-server-daemon/") => "Codex 后台服务",
            Kind::Worker => "Codex CLI / 服务",
            Kind::Helper => "Codex 辅助进程",
        };
        format!("{label} · PID {}  {}", self.pid, self.executable)
    }
    pub fn desktop(&self) -> bool {
        matches!(self.kind, Kind::Host | Kind::Desktop)
    }
    pub fn host(&self) -> bool {
        self.kind == Kind::Host
    }
}

pub(crate) fn parse(text: &str, uid: u32, own_pid: u32) -> Result<Vec<Target>> {
    let mut result = Vec::new();
    let mut seen_self = false;
    for line in text.lines() {
        let mut fields = line.split_ascii_whitespace();
        if fields.next().and_then(|v| v.parse().ok()) != Some(uid) {
            continue;
        }
        let Some(pid) = fields.next().and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        let started = fields.by_ref().take(5).collect::<Vec<_>>().join(" ");
        let executable = fields.collect::<Vec<_>>().join(" ");
        if executable.is_empty() || pid <= 1 {
            continue;
        }
        if pid == own_pid {
            seen_self = true;
            continue;
        }
        if let Some(kind) = classify(&executable) {
            result.push(Target {
                pid,
                started,
                executable,
                kind,
            });
        }
    }
    ensure!(seen_self, "无法核对当前用户的进程列表，请检查系统权限");
    // A standalone ChatGPT installation is outside this action's scope.
    let integrated = result.iter().any(|t| {
        t.executable.contains("/ChatGPT.app/Contents/")
            && matches!(t.kind, Kind::Helper | Kind::Worker)
    });
    if !integrated {
        result.retain(|t| {
            !t.host()
                || std::path::Path::new(&t.executable)
                    .parent()
                    .and_then(|p| p.parent())
                    .is_some_and(|p| p.join("Resources/codex-cli").is_dir())
        });
    }
    Ok(result)
}

pub fn scan() -> Result<Vec<Target>> {
    let id = Command::new("/usr/bin/id").arg("-u").output()?;
    ensure!(id.status.success(), "无法核对当前用户");
    let uid = std::str::from_utf8(&id.stdout)?.trim().parse()?;
    let output = Command::new("/bin/ps")
        .env("LC_ALL", "C")
        .args(["-axww", "-o", "uid=,pid=,lstart=,comm="])
        .output()
        .context("无法读取本机进程")?;
    ensure!(output.status.success(), "无法列出本机进程");
    parse(
        &String::from_utf8_lossy(&output.stdout),
        uid,
        std::process::id(),
    )
}

pub fn check(list: &[Target]) -> Result<()> {
    ensure!(
        !list
            .iter()
            .any(|t| crate::platform::desktop_running(&t.executable)),
        "Codex 正在运行。请到「工作区管理 → 状态诊断」退出进程后再写入。"
    );
    Ok(())
}

fn request_exit(target: &Target) -> Result<()> {
    #[cfg(target_os = "macos")]
    if matches!(target.kind, Kind::Host | Kind::Desktop) {
        // NSRunningApplication only addresses an existing PID and lets the
        // application handle pending work or cancellation before it closes.
        let script = format!(
            "ObjC.import('AppKit'); $.NSRunningApplication.runningApplicationWithProcessIdentifier({}).terminate",
            target.pid
        );
        let result = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", &script])
            .output()?;
        ensure!(
            result.status.success() && result.stdout.starts_with(b"true"),
            "桌面端未接受退出请求"
        );
        return Ok(());
    }
    let status = Command::new("/bin/kill")
        .arg("-TERM")
        .arg(target.pid.to_string())
        .output()?;
    ensure!(status.status.success(), "系统未接受退出请求");
    Ok(())
}

fn stop_confirmed(
    confirmed: &[Target],
    mut list: impl FnMut() -> Result<Vec<Target>>,
    mut stop: impl FnMut(&Target) -> Result<()>,
    mut pause: impl FnMut(),
) -> Result<String> {
    ensure!(!confirmed.is_empty(), "没有待退出的进程");
    let mut failures = Vec::new();
    for desktop in [true, false] {
        for target in confirmed
            .iter()
            .filter(|t| matches!(t.kind, Kind::Host | Kind::Desktop) == desktop)
        {
            if list()?.contains(target) && stop(target).is_err() {
                failures.push(target.pid);
            }
        }
        // Give the application time to close its own children first.
        for _ in 0..if desktop { 10 } else { 12 } {
            if !list()?.iter().any(|t| {
                confirmed.contains(t) && (!desktop || matches!(t.kind, Kind::Desktop | Kind::Host))
            }) {
                break;
            }
            pause();
        }
    }
    let remaining = list()?;
    let left = remaining.iter().filter(|t| confirmed.contains(t)).count();
    let new = remaining.len() - left;
    let count = confirmed.len() - left;
    failures.retain(|pid| remaining.iter().any(|t| t.pid == *pid));
    let detail = if failures.is_empty() {
        String::new()
    } else {
        format!("，请求失败的 PID {failures:?}")
    };
    ensure!(
        remaining.is_empty(),
        "已退出 {count} 个，仍在运行 {left} 个，新增或重启 {new} 个{detail}。请检查桌面端和编辑器。"
    );
    Ok(format!(
        "已确认 {count} 个 Codex 相关进程全部退出，登录信息保留。"
    ))
}

// Switching never stops CLI jobs, IDE workers or unconfirmed new processes.
pub fn quit_desktop(confirmed: &[Target]) -> Result<()> {
    ensure!(
        !confirmed.is_empty() && confirmed.iter().all(Target::desktop),
        "请核对桌面进程"
    );
    stop_confirmed(
        confirmed,
        || Ok(scan()?.into_iter().filter(Target::desktop).collect()),
        request_exit,
        || thread::sleep(Duration::from_millis(200)),
    )?;
    Ok(())
}

pub fn quit(confirmed: &[Target]) -> Result<String> {
    stop_confirmed(confirmed, scan, request_exit, || {
        thread::sleep(Duration::from_millis(200))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    fn fixture() -> Vec<Target> {
        parse("501 20 Wed Dec 23 10:28:21 2026 /bin/codex
501 42 Wed Dec 23 10:28:21 2026 /Applications/ChatGPT.app/Contents/MacOS/ChatGPT
501 43 Wed Dec 23 10:28:21 2026 /Applications/ChatGPT.app/Contents/Frameworks/Codex (Aperitif)
501 44 Wed Dec 23 10:28:21 2026 /Users/me/.vscode/extensions/openai.chatgpt/bin/codex
501 45 Wed Dec 23 10:28:21 2026 /a/.codex/packages/app-server-daemon/bin/codex
501 46 Wed Dec 23 10:28:21 2026 /Applications/Codex 工作区恢复助手.app/Contents/MacOS/codex-workspace-restore
501 47 Wed Dec 23 10:28:21 2026 /a/codex/node
501 48 Wed Dec 23 10:28:21 2026 /a/Codex Helper
502 49 Wed Dec 23 10:28:21 2026 /bin/codex
501 50 Wed Dec 23 10:28:21 2026 /Applications/Visual Studio Code.app/Contents/MacOS/Electron
501 51 Wed Dec 23 10:28:21 2026 /a/ChatGPT
501 52 Wed Dec 23 10:28:21 2026 /a/codex",501,52).unwrap()
    }

    #[test]
    fn inventory_excludes_other_users_self_editors_and_similar_names() {
        let items = fixture();
        assert_eq!(
            items.iter().map(|t| t.pid).collect::<Vec<_>>(),
            [20, 42, 43, 44, 45]
        );
        assert!(check(&items).is_err());
        assert!(items[1].host());
        assert!(parse("bad output", 501, 52).is_err());
    }

    #[test]
    fn desktop_first_and_already_closed_helpers_are_skipped() {
        let confirmed = fixture();
        let live = RefCell::new(confirmed.clone());
        let mut stopped = vec![];
        stop_confirmed(
            &confirmed,
            || Ok(live.borrow().clone()),
            |t| {
                stopped.push(t.pid);
                live.borrow_mut()
                    .retain(|other| other != t && other.pid != 43);
                Ok(())
            },
            || {},
        )
        .unwrap();
        assert_eq!(stopped, [42, 20, 44, 45]);
    }

    #[test]
    fn reused_pid_and_new_processes_are_never_stopped() {
        let confirmed = fixture();
        let mut replacement = confirmed[0].clone();
        replacement.started.push('x');
        let err = stop_confirmed(
            &confirmed[..1],
            || Ok(vec![replacement.clone(), confirmed[2].clone()]),
            |_| panic!("unexpected signal"),
            || {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("新增或重启 2"));
    }

    #[test]
    fn failure_does_not_claim_success_or_escalate() {
        let confirmed = fixture();
        let mut calls = 0;
        let err = stop_confirmed(
            &confirmed[..1],
            || Ok(confirmed[..1].to_vec()),
            |_| {
                calls += 1;
                anyhow::bail!("denied")
            },
            || {},
        )
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(err.to_string().contains("仍在运行 1"));
        assert!(stop_confirmed(&[], || panic!(), |_| panic!(), || {}).is_err());
    }

    #[test]
    #[ignore = "requires native process inspection; only targets a disposable child"]
    fn terminate_only_own_synthetic_child() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("codex");
        std::fs::copy("/bin/sleep", &binary).unwrap();
        let mut child = Command::new(&binary).arg("5").spawn().unwrap();
        let pid = child.id();
        let only_child = || -> Result<Vec<Target>> {
            Ok(scan()?.into_iter().filter(|t| t.pid == pid).collect())
        };
        let confirmed = only_child().unwrap();
        assert_eq!(confirmed.len(), 1);
        let res = stop_confirmed(
            &confirmed,
            || {
                if child.try_wait()?.is_some() {
                    Ok(vec![])
                } else {
                    only_child()
                }
            },
            request_exit,
            || thread::sleep(Duration::from_millis(60)),
        );
        assert!(!child.wait().unwrap().success());
        res.unwrap();
    }
}
