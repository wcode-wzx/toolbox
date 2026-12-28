//! The Codex child handles OAuth and interpreting the credential file.
//! The short-lived login URL is opened natively and never sent to the WebView.
use crate::{platform::Profile, workspace};
use anyhow::{Context, Result, bail, ensure};
use rustix::process::{Pid, Signal, kill_process_group};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const RPC_TIMEOUT: Duration = Duration::from_secs(6);
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Default, Clone)]
pub struct Control {
    cancelled: Arc<AtomicBool>,
    url: Arc<OnceLock<String>>,
    interactive: bool,
}
impl Control {
    pub fn interactive() -> Self {
        Self {
            interactive: true,
            ..Default::default()
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn url(&self) -> Option<&str> {
        self.url.get().map(String::as_str)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub name: String,
    // Never infer a verified address from a display name or an alias.
    pub email: Option<String>,
    pub active: bool,
    pub owner: Option<String>,
    pub plan: Option<String>,
    pub workspace: Option<String>,
    pub last_used: Option<i64>,
}
#[cfg(test)]
impl Session {
    pub fn label(&self) -> String {
        [
            Some(&self.name),
            self.plan.as_ref(),
            self.workspace.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Window {
    pub minutes: u64,
    pub remaining: u8,
    pub resets: Option<i64>,
}
fn limits(response: &Value, workspace: &str) -> Vec<Window> {
    if response["accountId"] != workspace {
        return vec![];
    }
    let codex = &response["rateLimitsByLimitId"]["codex"];
    let bucket = if codex.is_object() {
        codex
    } else {
        &response["rateLimits"]
    };
    if bucket["limitId"].is_string() && bucket["limitId"] != "codex" {
        return vec![];
    }
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|field| {
            let w = &bucket[field];
            let used = w["usedPercent"].as_u64()?;
            let minutes = w["windowDurationMins"].as_u64().filter(|v| *v > 0)?;
            Some(Window {
                minutes,
                remaining: 100u64.saturating_sub(used) as u8,
                resets: w["resetsAt"].as_i64(),
            })
        })
        .collect()
}

#[derive(Clone, Default)]
pub struct Inventory {
    pub windows: Vec<Window>,
    pub loading_limits: bool,
    pub sessions: Vec<Session>,
    pub desktop_owner: Option<String>,
    pub limited: bool,
}

fn display(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .map(|s| s.chars().take(160).collect())
}

fn identifier(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || c.is_control()))
}

// Match Electron's owner key for the active ChatGPT user and selected
// workspace. Never substitute a session id, an email or the first saved row.
fn active_owner(account: &Value, saved: &Value) -> Option<String> {
    if account["type"] != "chatgpt" {
        return None;
    }
    let id = identifier(&saved["activeSessionId"])?;
    let mut hits = saved["sessions"]
        .as_array()?
        .iter()
        .filter(|s| s["isActive"] == true || s["sessionId"] == id);
    let row = hits.next()?;
    if hits.next().is_some() || row["sessionId"] != id || row["isActive"] != true {
        return None;
    }
    if let (Some(a), Some(b)) = (account["email"].as_str(), row["email"].as_str())
        && !a.eq_ignore_ascii_case(b)
    {
        return None;
    }
    row_owner(row)
}

fn row_owner(row: &Value) -> Option<String> {
    let user = identifier(&row["userId"])?;
    let workspace = identifier(&row["selectedWorkspaceAccountId"])?;
    let mut workspaces = row["workspaces"]
        .as_array()?
        .iter()
        .filter(|w| w["accountId"] == workspace);
    let selected = workspaces.next()?;
    if workspaces.next().is_some()
        || selected["isDeactivated"] == true
        || selected["canAccessWithSession"] == false
    {
        return None;
    }
    let key = serde_json::to_vec(&[user, workspace]).ok()?;
    Some(crate::platform::hash(&key))
}

fn inventory_from(read: &Value, saved: Option<&Value>) -> Result<Inventory> {
    let account = read.get("account").context("Codex 未返回账号状态")?;
    let Some(kind) = account.get("type").and_then(Value::as_str) else {
        ensure!(account.is_null(), "Codex 账号类型无法识别");
        return Ok(Inventory::default());
    };
    let chat = kind == "chatgpt";
    let current_email = account["email"].as_str().filter(|_| chat);
    let current_name = display(&account["email"]).unwrap_or_else(|| {
        match kind {
            "chatgpt" => "ChatGPT 账号",
            "apiKey" => "API Key 模式",
            _ => "其他认证方式",
        }
        .to_owned()
    });
    let rows = saved.and_then(|s| s["sessions"].as_array());
    let desktop_owner = saved.and_then(|s| active_owner(account, s));
    let mut sessions = Vec::new();
    if chat && let Some(rows) = rows {
        for row in rows {
            let active = row["isActive"] == true
                || (row["sessionId"].is_string()
                    && saved.is_some_and(|s| s["activeSessionId"] == row["sessionId"]));
            let name = display(&row["email"])
                .or_else(|| display(&row["displayName"]))
                .unwrap_or_else(|| {
                    if active {
                        current_name.clone()
                    } else {
                        "已保存的 ChatGPT 账号".into()
                    }
                });
            let workspace = row["workspaces"]
                .as_array()
                .and_then(|ws| {
                    ws.iter().find(|w| {
                        w["accountId"].is_string()
                            && w["accountId"] == row["selectedWorkspaceAccountId"]
                    })
                })
                .and_then(|w| {
                    display(&w["name"])
                        .or_else(|| (w["kind"] == "personal").then(|| "个人账号".to_owned()))
                });
            let owner = row_owner(row).filter(|id| !active || Some(id) == desktop_owner.as_ref());
            sessions.push(Session {
                name,
                email: row["email"]
                    .as_str()
                    .or(if active { current_email } else { None })
                    .map(str::to_owned),
                active,
                owner,
                workspace,
                plan: None,
                last_used: row["lastUsedAt"].as_i64().filter(|t| *t > 0),
            });
        }
    }
    if !sessions.iter().any(|s| s.active) {
        sessions.insert(
            0,
            Session {
                name: current_name,
                email: current_email.map(str::to_owned),
                active: true,
                ..Default::default()
            },
        );
    }
    sessions.sort_by_key(|s| !s.active);
    if chat && let Some(item) = sessions.first_mut() {
        item.plan = display(&account["planType"]).filter(|p| p != "unknown");
        if let Some(value) = display(&account["workspaceName"]) {
            item.workspace = Some(value);
        }
    }
    Ok(Inventory {
        desktop_owner,
        windows: vec![],
        loading_limits: false,
        limited: chat && rows.is_none(),
        sessions,
    })
}

struct Server {
    child: Child,
    input: Receiver<Value>,
    next: u32,
}
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        for _ in 0..12 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // The npm launcher can have a native child. Restrict cleanup to
        // the private group created below, never the user's shared daemon.
        let _ = kill_process_group(Pid::from_child(&self.child), Signal::TERM);
        for _ in 0..10 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = kill_process_group(Pid::from_child(&self.child), Signal::KILL);
        let _ = self.child.wait();
    }
}
impl Server {
    fn open(p: &Profile, binary: &Path, control: &Control) -> Result<Self> {
        ensure!(!p.demo(), "示例模式不连接真实账号");
        ensure!(p.home.is_dir(), "找不到 CODEX_HOME，请检查路径");
        let mut child = Command::new(binary)
            .args(["app-server", "--listen", "stdio://"])
            .env("PATH", workspace::cli_path(binary)?)
            .env("CODEX_HOME", &p.home)
            .env("CODEX_SQLITE_HOME", &p.sqlite_home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("无法启动本机 Codex 账号服务")?;
        let stdout = child.stdout.take().context("无法连接 Codex 输出")?;
        let (tx, input) = mpsc::sync_channel(32);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(msg) = serde_json::from_str::<Value>(&line)
                    && (msg.get("id").is_some() || msg["method"] == "account/login/completed")
                    && tx.send(msg).is_err()
                {
                    break;
                }
            }
        });
        let mut server = Self {
            child,
            input,
            next: 0,
        };
        let initialize = json!({
            "clientInfo": {
                "name": "codex_workspace_restore",
                "title": "Codex Account Manager",
                "version": env!("CARGO_PKG_VERSION")
            },
            "capabilities": {"experimentalApi":true, "explicitGatewayOauth":true}
        });
        server.call("initialize", initialize, control)?;
        server.send(json!({"method":"initialized","params":{}}))?;
        Ok(server)
    }
    fn send(&mut self, value: Value) -> Result<()> {
        let stdin = self.child.stdin.as_mut().context("Codex 连接已关闭")?;
        writeln!(stdin, "{value}")?;
        stdin.flush()?;
        Ok(())
    }
    fn receive(&self, deadline: Instant, control: &Control) -> Result<Value> {
        loop {
            ensure!(!control.cancelled(), "已取消登录");
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), "等待 Codex 响应超时，请刷新或重试");
            match self
                .input
                .recv_timeout(remaining.min(Duration::from_millis(80)))
            {
                Ok(msg) => return Ok(msg),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    bail!("Codex 账号服务已断开，请检查 CLI 版本和目录权限")
                }
            }
        }
    }
    fn call(&mut self, method: &str, params: Value, control: &Control) -> Result<Value> {
        ensure!(!control.cancelled(), "已取消登录");
        self.next += 1;
        self.send(json!({"id":self.next,"method":method,"params":params}))?;
        let deadline = Instant::now() + RPC_TIMEOUT;
        loop {
            let msg = self.receive(deadline, control)?;
            if msg["id"] != self.next {
                continue;
            }
            if msg.get("error").is_some() {
                let code = msg["error"]["code"].as_i64().unwrap_or_default();
                bail!("Codex 未接受 {method}（{code}）。请检查 CLI 版本、账号权限和登录端口");
            }
            return msg
                .get("result")
                .cloned()
                .context("Codex 返回的账号数据不完整");
        }
    }

    fn inventory(&mut self, control: &Control) -> Result<(Inventory, Option<String>)> {
        self.read_inventory(control, false)
    }

    fn read_inventory(
        &mut self,
        control: &Control,
        refresh: bool,
    ) -> Result<(Inventory, Option<String>)> {
        let read = self.call("account/read", json!({"refreshToken":false}), control)?;
        let saved = if read["account"]["type"] == "chatgpt" {
            self.call(
                "accountSession/list",
                json!({"refreshWorkspaceMetadata":refresh}),
                control,
            )
            .ok()
        } else {
            None
        };
        let list = inventory_from(&read, saved.as_ref())?;
        let workspace = saved
            .as_ref()
            .and_then(|s| s["sessions"].as_array())
            .and_then(|rows| {
                rows.iter()
                    .find(|r| r["isActive"] == true && list.desktop_owner.is_some())
            })
            .and_then(|row| row["selectedWorkspaceAccountId"].as_str())
            .map(str::to_owned);
        Ok((list, workspace))
    }
    fn authorize(&mut self, control: &Control, timeout: Duration) -> Result<()> {
        let start = self.call(
            "account/login/start",
            json!({"type":"chatgpt","useHostedLoginSuccessPage":false}),
            control,
        )?;
        let id = start["loginId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("缺少登录请求编号")?;
        let result = (|| {
            let url = start["authUrl"].as_str().context("缺少浏览器登录地址")?;
            ensure!(
                url.starts_with("https://auth.openai.com/") && !url.chars().any(char::is_control),
                "无法确认官方登录地址，已停止"
            );
            ensure!(control.url.set(url.to_owned()).is_ok(), "登录请求已使用");
            if control.interactive {
                crate::native::browser(url)?;
            }
            let deadline = Instant::now() + timeout;
            loop {
                let msg = match self.receive(deadline, control) {
                    Err(_) if Instant::now() >= deadline && !control.cancelled() => {
                        bail!(
                            "登录超时，未收到浏览器回调。请在本机浏览器重试，并确保 localhost 不经过代理"
                        )
                    }
                    other => other?,
                };
                if msg["method"] != "account/login/completed" || msg["params"]["loginId"] != id {
                    continue;
                }
                ensure!(
                    msg["params"]["success"] == true,
                    "Codex 未完成授权，请检查浏览器提示后重试"
                );
                return Ok(());
            }
        })();
        if result.is_err() {
            let _ = self.send(
                json!({"id":self.next+1,"method":"account/login/cancel","params":{"loginId":id}}),
            );
            let _ = self.input.recv_timeout(Duration::from_millis(200));
        }
        result
    }
}

pub fn inventory(p: &Profile) -> Result<Inventory> {
    let control = Control::default();
    Ok(Server::open(p, &workspace::codex_binary()?, &control)?
        .inventory(&control)?
        .0)
}

// Keep the same Codex connection for the session and its usage read. Emit
// the list before the network request and never attach another account's data.
pub fn card_inventory(p: &Profile, show: impl FnOnce(Inventory)) -> Result<Inventory> {
    let control = Control::default();
    let mut server = Server::open(p, &workspace::codex_binary()?, &control)?;
    let (mut list, workspace) = server.inventory(&control)?;
    if let Some(workspace) = workspace {
        list.loading_limits = true;
        show(list.clone());
        if let Ok(result) = server.call(
            "account/rateLimits/read",
            json!({"excludeResetCreditDetails":true}),
            &control,
        ) {
            list.windows = limits(&result, &workspace);
        }
        list.loading_limits = false;
    }
    Ok(list)
}

pub fn validate_session(p: &Profile, expected: &str) -> Result<()> {
    let control = Control::default();
    let mut server = Server::open(p, &workspace::codex_binary()?, &control)?;
    let (mut list, mut workspace) = server.inventory(&control)?;
    if list.desktop_owner.is_none() {
        (list, workspace) = server.read_inventory(&control, true)?;
    }
    ensure!(
        list.desktop_owner.as_deref() == Some(expected),
        "已保存的登录不匹配或已过期，请重新授权"
    );
    let workspace = workspace.context("无法确认目标工作区")?;
    let result = server
        .call(
            "account/rateLimits/read",
            json!({"excludeResetCreditDetails":true}),
            &control,
        )
        .map_err(|_| anyhow::anyhow!("无法验证目标会话，请检查网络。若登录已过期，请重新授权"))?;
    ensure!(
        result["accountId"] == workspace,
        "无法验证目标账号，已停止切换"
    );
    Ok(())
}

pub fn login(p: &Profile, control: &Control) -> Result<()> {
    workspace::ensure_paths(&p.home, &p.sqlite_home)?;
    let mut server = Server::open(p, &workspace::codex_binary()?, control)?;
    server.authorize(control, LOGIN_TIMEOUT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn desktop_owner_requires_unique_active_session_and_selected_workspace() {
        let user = json!({"type":"chatgpt","email":"active@example.org"});
        let saved = json!({"activeSessionId":"b","sessions":[
            {"sessionId":"a","isActive":false},
            {"sessionId":"b","isActive":true,"userId":"u","selectedWorkspaceAccountId":"w","email":"active@example.org","workspaces":[{"accountId":"other"},{"accountId":"w","isDeactivated":false}]}
        ]});
        assert_eq!(
            active_owner(&user, &saved),
            Some(crate::platform::hash(br#"["u","w"]"#))
        );
        assert!(active_owner(&json!({"type":"apiKey"}), &saved).is_none());
        for (pointer, value) in [
            ("/activeSessionId", json!("a")),
            ("/sessions/0/isActive", json!(true)),
            ("/sessions/1/email", json!("stale@example.org")),
            ("/sessions/1/userId", Value::Null),
            ("/sessions/1/selectedWorkspaceAccountId", json!("unknown")),
            ("/sessions/1/workspaces/1/isDeactivated", json!(true)),
        ] {
            let mut invalid = saved.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(active_owner(&user, &invalid).is_none());
        }
    }

    #[test]
    fn quotas_require_matching_account_and_use_reported_window_sizes() {
        let mut response = json!({
            "accountId":"workspace-a",
            "rateLimits":{"primary":{"windowDurationMins":300,"usedPercent":100}},
            "rateLimitsByLimitId":{"codex":{"limitId":"codex",
              "primary":{"windowDurationMins":300,"usedPercent":26,"resetsAt":1900000000},
              "secondary":{"windowDurationMins":10080,"usedPercent":74}
            }}
        });
        assert!(limits(&response, "workspace-b").is_empty());
        let windows = limits(&response, "workspace-a");
        assert_eq!(
            windows[0],
            Window {
                minutes: 300,
                remaining: 74,
                resets: Some(1900000000)
            }
        );
        assert_eq!(windows[1].remaining, 26);
        response["rateLimitsByLimitId"] = Value::Null;
        assert_eq!(limits(&response, "workspace-a")[0].remaining, 0);
        response["accountId"] = Value::Null;
        assert!(limits(&response, "workspace-a").is_empty());
    }

    fn isolated() -> (tempfile::TempDir, Profile) {
        let dir = tempfile::tempdir().unwrap();
        let p =
            Profile::local_with_sqlite(Some(dir.path().to_owned()), Some(dir.path().join("local")))
                .unwrap();
        workspace::ensure_paths(&p.home, &p.sqlite_home).unwrap();
        (dir, p)
    }

    #[test]
    #[ignore = "Needs a local Codex CLI and loopback listener. No browser or real login."]
    fn native_login_cancel() {
        let (_dir, p) = isolated();
        let control = Control::default();
        let mut server = Server::open(&p, &workspace::codex_binary().unwrap(), &control).unwrap();
        let listener = control.clone();
        let watcher = thread::spawn(move || {
            for _ in 0..160 {
                if listener.url().is_some() {
                    listener.cancel();
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        let error = server
            .authorize(&control, Duration::from_secs(10))
            .unwrap_err();
        assert_eq!(error.to_string(), "已取消登录");
        watcher.join().unwrap();
        assert!(control.url().is_some());
        assert!(!p.home.join("auth.json").exists());
    }

    fn mock(script: &str) -> (tempfile::TempDir, Server) {
        let (dir, p) = isolated();
        let path = dir.path().join("codex");
        let body = r#"#!/bin/sh
read_request() {
    IFS= read -r request || exit 1
    printf '%s\n' "$request" >> "$CODEX_HOME/requests"
}
read_request
echo '{"id":1,"result":{}}'
read_request
read_request
"#;
        fs::write(&path, format!("{body}{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let server = Server::open(&p, &path, &Control::default()).unwrap();
        (dir, server)
    }

    const PENDING: &str = r#"echo '{"id":2,"result":{"loginId":"abc","authUrl":"https://auth.openai.com/authorize?mock"}}'"#;

    #[test]
    fn add_ignores_stale_failure_and_waits_for_own_success() {
        let (dir, mut server) = mock(&format!(
            r#"{PENDING}
echo '{{"method":"account/login/completed","params":{{"loginId":"old","success":false}}}}'
echo '{{"method":"account/login/completed","params":{{"loginId":"abc","success":true}}}}'"#
        ));
        let control = Control::default();
        server.authorize(&control, Duration::from_secs(1)).unwrap();
        assert!(control.url().is_some());
        let requests = fs::read_to_string(dir.path().join("requests")).unwrap();
        assert!(requests.contains("account/login/start"));
        assert!(!requests.contains("logout"));
    }

    #[test]
    fn stale_success_cannot_mask_failed_login_or_leak_error() {
        let (_dir, mut server) = mock(&format!(
            r#"{PENDING}
echo '{{"method":"account/login/completed","params":{{"loginId":"old","success":true}}}}'
echo '{{"method":"account/login/completed","params":{{"loginId":"abc","success":false,"error":"private"}}}}'"#
        ));
        let error = server
            .authorize(&Control::default(), Duration::from_secs(1))
            .unwrap_err()
            .to_string();
        assert!(error.contains("未完成授权") && !error.contains("private"));
    }

    #[test]
    fn abandoned_browser_times_out_and_cancels_same_request() {
        let (dir, mut server) = mock(&format!(
            "{PENDING}\nread_request\necho '{{\"id\":3,\"result\":{{}}}}'"
        ));
        let error = server
            .authorize(&Control::default(), Duration::from_millis(50))
            .unwrap_err();
        assert!(error.to_string().contains("登录超时"));
        let requests = fs::read_to_string(dir.path().join("requests")).unwrap();
        let last: Value = serde_json::from_str(requests.lines().last().unwrap()).unwrap();
        assert_eq!(last["method"], "account/login/cancel");
        assert_eq!(last["params"]["loginId"], "abc");
    }

    #[test]
    fn rejects_unexpected_browser_destination() {
        let (_dir, mut server) = mock(&PENDING.replace("openai.com/", "openai.com.example.org/"));
        let control = Control::default();
        assert!(server.authorize(&control, Duration::from_secs(1)).is_err());
        assert!(control.url().is_none());
    }

    #[test]
    fn lists_current_and_saved_sessions_and_handles_older_cli() {
        let read = json!({"account":{"type":"chatgpt","email":"me@example.org","planType":"team"}});
        let list = inventory_from(
            &read,
            Some(&json!({"activeSessionId":"a","sessions":[
                {"sessionId":"b","email":"other@example.org"},
                {"sessionId":"a","email":"me@example.org"}
            ]})),
        )
        .unwrap();
        assert_eq!(list.sessions.len(), 2);
        assert_eq!(list.sessions[0].label(), "me@example.org · team");
        assert!(list.sessions[0].active && !list.sessions[1].active);
        let fallback = inventory_from(&read, None).unwrap();
        assert!(fallback.limited);
        assert_eq!(fallback.sessions.len(), 1);
        assert!(
            inventory_from(&json!({"account":null}), None)
                .unwrap()
                .sessions
                .is_empty()
        );
        let api = inventory_from(
            &json!({"account":{"type":"apiKey","apiKey":"private"}}),
            None,
        )
        .unwrap();
        assert_eq!(api.sessions[0].label(), "API Key 模式");
    }
}
