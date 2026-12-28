//! Read-only, local Mihomo diagnostics. Only fixed endpoints leave this process.
//! No SSH, subscription access, config writes or persistent diagnostic history.
use crate::desktop_command;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    net::IpAddr,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 48;
const DNS_QUERY: &str = "/dns/query?name=whoami.ds.akahelp.net&type=TXT";
const SITES: [(&str, &str, &str, u16); 4] = [
    ("Cloudflare", "www.cloudflare.com", "/cdn-cgi/trace", 200),
    ("Google", "www.google.com", "/generate_204", 204),
    ("GitHub", "github.com", "/robots.txt", 200),
    ("百度", "www.baidu.com", "/robots.txt", 200),
];

#[derive(Clone, Default, Deserialize)]
pub struct Settings {
    controller_port: Option<u16>,
    #[serde(default)]
    token: String,
    proxy_port: Option<u16>,
    #[serde(default)]
    check_system: bool,
}

impl Settings {
    fn validate(&self) -> Result<(), String> {
        if self.controller_port == Some(0) || self.proxy_port == Some(0) {
            return Err("端口必须在 1 到 65535 之间".into());
        }
        if self.token.len() > 1024 || self.token.chars().any(char::is_control) {
            return Err("控制器密钥格式无效".into());
        }
        if !self.token.is_empty() && self.controller_port.is_none() {
            return Err("使用密钥时请指定本机控制器端口".into());
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Default)]
struct Site {
    name: String,
    ms: Option<u64>,
    status: Option<u16>,
    error: Option<String>,
    route: Option<String>,
    rule: Option<String>,
}

#[derive(Clone, Serialize, Default)]
struct Exit {
    ip: String,
    country: String,
}

#[derive(Clone, Serialize, Default)]
struct Report {
    time: u64,
    mode: String,
    api_error: Option<String>,
    port: Option<u16>,
    port_override: bool,
    tun: Option<bool>,
    auto_route: Option<bool>,
    hijack: Vec<String>,
    selection: Option<String>,
    exit: Option<Exit>,
    system_checked: bool,
    system_exit: Option<Exit>,
    system_error: Option<String>,
    system_resolver: Option<IpAddr>,
    system_dns_error: Option<String>,
    resolver: Option<IpAddr>,
    dns_error: Option<String>,
    ecs: bool,
    sites: Vec<Site>,
}

// Never pass a controller key through argv, logs, the UI response or a proxy.
// -q ignores .curlrc (including redirects, insecure TLS and user-defined output).
fn curl() -> Command {
    let mut cmd = desktop_command(if cfg!(target_os = "macos") {
        "/usr/bin/curl"
    } else if cfg!(windows) {
        "curl.exe"
    } else {
        "curl"
    });
    cmd.args([
        "-q",
        "-s",
        "--connect-timeout",
        "3",
        "--write-out",
        "\n%{http_code} %{time_starttransfer} %{local_port}",
    ]);
    cmd
}

struct Response {
    body: String,
    status: u16,
    ms: u64,
    local_port: u16,
}

fn request(mut cmd: Command, token: &str, limit: u64) -> Result<Response, String> {
    if !token.is_empty() {
        cmd.args(["--header", "@-"]).stdin(Stdio::piped());
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动系统 curl")?;
    if let Some(mut stdin) = child.stdin.take() {
        if writeln!(stdin, "Authorization: Bearer {token}").is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("无法传入控制器密钥".into());
        }
    }
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(limit + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > limit {
        let _ = child.kill();
        let _ = child.wait();
        return Err("响应过大或读取失败".into());
    }
    let result = child.wait().map_err(|_| "无法读取 curl 状态")?;
    if !result.success() {
        return Err(match result.code() {
            Some(5 | 6) => "域名解析失败",
            Some(7) => "无法连接，请检查端口",
            Some(28) => "连接或响应超时",
            Some(35 | 60) => "TLS 握手或证书校验失败",
            Some(56 | 97) => "代理握手或接收失败",
            _ => "网络请求失败",
        }
        .into());
    }
    let text = String::from_utf8_lossy(&bytes);
    let (body, meta) = text.rsplit_once('\n').ok_or("响应格式异常")?;
    let mut fields = meta.split_whitespace();
    let status = fields
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or("没有 HTTP 状态")?;
    let seconds: f64 = fields
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or("没有耗时数据")?;
    let local_port = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    Ok(Response {
        body: body.into(),
        status,
        ms: (seconds * 1000.0).round() as u64,
        local_port,
    })
}

fn verge_socket() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let uid = dirs::home_dir()?.metadata().ok()?.uid();
        [
            PathBuf::from(format!(
                "/var/run/clash-verge-service/users/{uid}/verge-mihomo.sock"
            )),
            std::env::temp_dir().join("verge-mihomo.sock"),
        ]
        .into_iter()
        .find(|path| {
            path.symlink_metadata()
                .is_ok_and(|m| m.file_type().is_socket() && m.uid() == uid)
        })
    }
    #[cfg(not(target_os = "macos"))]
    None
}

struct Controller<'a> {
    settings: &'a Settings,
    socket: Option<PathBuf>,
}

impl Controller<'_> {
    fn get(&self, path: &str) -> Result<Value, String> {
        let mut cmd = curl();
        cmd.args([
            "--noproxy",
            "*",
            "--max-time",
            if path == DNS_QUERY { "7" } else { "2" },
        ]);
        if let Some(port) = self.settings.controller_port {
            cmd.arg(format!("http://127.0.0.1:{port}{path}"));
        } else if let Some(socket) = &self.socket {
            cmd.arg("--unix-socket")
                .arg(socket)
                .arg(format!("http://localhost{path}"));
        } else {
            return Err("未找到 Clash Verge，请启动内核或填写控制器端口".into());
        }
        let response = request(cmd, &self.settings.token, 8 * 1024 * 1024)?;
        match response.status {
            200 => serde_json::from_str(&response.body).map_err(|_| "控制器返回了无效数据".into()),
            401 | 403 => Err("控制器拒绝访问，请检查密钥".into()),
            code => Err(format!("控制器返回 HTTP {code}")),
        }
    }

    fn selection(&self, mode: &str) -> Option<String> {
        let group = match mode {
            "direct" => return Some("DIRECT".into()),
            "global" => "GLOBAL".to_string(),
            "rule" => {
                let rules = self.get("/rules").ok()?;
                rules["rules"]
                    .as_array()?
                    .iter()
                    .find(|r| r["type"] == "Match" && r["extra"]["disabled"] != true)?["proxy"]
                    .as_str()?
                    .to_owned()
            }
            _ => return None,
        };
        if group == "DIRECT" || group == "REJECT" {
            return Some(group);
        }
        let nodes = self.get("/proxies").ok()?;
        selected_node(&nodes["proxies"], &group)
    }
}

fn selected_node(nodes: &Value, group: &str) -> Option<String> {
    let mut name = group;
    for _ in 0..16 {
        let node = nodes.get(name)?;
        match node["now"].as_str().filter(|s| !s.is_empty()) {
            Some(next) => name = next,
            None => return Some(name.chars().take(128).collect()),
        }
    }
    None
}

fn parse_dns(value: &Value) -> Result<(IpAddr, bool), String> {
    let answers = value["Answer"].as_array().ok_or("内核未返回 DNS 出口")?;
    parse_txt(
        answers
            .iter()
            .filter(|a| a["type"] == 16)
            .filter_map(|a| a["data"].as_str()),
    )
}

fn parse_txt<'a>(lines: impl Iterator<Item = &'a str>) -> Result<(IpAddr, bool), String> {
    let mut ns = None;
    let mut ecs = false;
    for line in lines {
        let mut parts = line.split_whitespace().map(|s| s.trim_matches('"'));
        match (parts.next(), parts.next()) {
            (Some("ns"), Some(ip)) => ns = ip.parse().ok(),
            (Some("ecs"), Some(_)) => ecs = true,
            _ => {}
        }
    }
    ns.map(|ip| (ip, ecs))
        .ok_or_else(|| "未识别到 Akamai 返回的解析器".into())
}

// dig uses resolv.conf, which may differ from scoped macOS and browser DNS.
// Only run it when the user explicitly requests the system comparison.
fn system_dns() -> Result<IpAddr, String> {
    let out = desktop_command("/usr/bin/dig")
        .env("HOME", "/var/empty")
        .args([
            "+time=3",
            "+tries=1",
            "+short",
            "whoami.ds.akahelp.net.",
            "TXT",
        ])
        .output()
        .map_err(|_| "无法运行 dig")?;
    if !out.status.success() {
        return Err("本机 DNS 查询失败".into());
    }
    parse_txt(String::from_utf8_lossy(&out.stdout).lines()).map(|(ns, _)| ns)
}

fn parse_exit(text: &str) -> Option<Exit> {
    let mut lines = text.lines().filter_map(|l| l.split_once('='));
    let ip = lines
        .clone()
        .find(|(k, _)| *k == "ip")?
        .1
        .parse::<IpAddr>()
        .ok()?;
    let country = lines
        .find(|(k, _)| *k == "loc")
        .map(|(_, v)| v)
        .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()))
        .unwrap_or("—");
    Some(Exit {
        ip: ip.to_string(),
        country: country.into(),
    })
}

fn probe(index: usize, port: Option<u16>) -> (Site, Option<Exit>, u16) {
    let (name, host, path, expected) = SITES[index];
    let mut site = Site {
        name: name.into(),
        ..Default::default()
    };
    let mut cmd = curl();
    cmd.args(["--max-time", "10"]);
    if let Some(port) = port {
        cmd.args([
            "--noproxy",
            "",
            "--proxy",
            &format!("http://127.0.0.1:{port}"),
        ]);
    } else {
        // This branch is opt-in. The OS route may still go through TUN.
        cmd.args(["--noproxy", "*"]);
    }
    cmd.arg(format!("https://{host}{path}"));
    let response = match request(cmd, "", 256 * 1024) {
        Ok(response) => response,
        Err(error) => {
            site.error = Some(error);
            return (site, None, 0);
        }
    };
    site.ms = Some(response.ms);
    site.status = Some(response.status);
    let mut exit = None;
    if response.status != expected {
        site.error = Some(format!("预期 HTTP {expected}，收到 {}", response.status));
    } else if index == 0 {
        exit = parse_exit(&response.body);
        if exit.is_none() {
            site.error = Some("无法识别出口地址".into());
        }
    }
    (site, exit, response.local_port)
}

// Correlate the short-lived HTTPS probes by loopback client port AND hostname.
// Never retain the controller's raw connections or infer a route on a miss.
type Routes = HashMap<(String, u16), (String, String)>;
fn record_routes(routes: &mut Routes, data: &Value, port: u16) {
    let Some(rows) = data["connections"].as_array() else {
        return;
    };
    for row in rows {
        let meta = &row["metadata"];
        let host = meta["host"].as_str().unwrap_or_default();
        if meta["sourceIP"] != "127.0.0.1" || !SITES.iter().any(|s| s.1 == host) {
            continue;
        }
        let number = |v: &Value| {
            v.as_str()
                .and_then(|n| n.parse::<u16>().ok())
                .or_else(|| v.as_u64().and_then(|n| u16::try_from(n).ok()))
        };
        if number(&meta["inboundPort"]) != Some(port) {
            continue;
        }
        let Some(local) = number(&meta["sourcePort"]).filter(|v| *v != 0) else {
            continue;
        };
        let Some(node) = row["chains"].get(0).and_then(Value::as_str) else {
            continue;
        };
        let rule = row["rule"].as_str().unwrap_or("");
        routes.insert(
            (host.into(), local),
            (
                node.chars().take(128).collect(),
                rule.chars().take(48).collect(),
            ),
        );
    }
}

fn check(settings: &Settings) -> Report {
    let api = Controller {
        settings,
        socket: verge_socket(),
    };
    let mut report = Report::default();
    let config = api.get("/configs").and_then(|data| {
        if data["mode"].is_string() {
            Ok(data)
        } else {
            Err("请确认填写的是 Mihomo 控制器端口".into())
        }
    });
    match config {
        Ok(data) => {
            report.mode = data["mode"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            report.tun = data["tun"]["enable"].as_bool();
            report.auto_route = data["tun"]["auto-route"].as_bool();
            report.hijack = data["tun"]["dns-hijack"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(12)
                .map(|s| s.chars().take(64).collect())
                .collect();
            report.port = ["mixed-port", "port"].iter().find_map(|k| {
                data[k]
                    .as_u64()
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|p| *p != 0)
            });
        }
        Err(error) => report.api_error = Some(error),
    }
    let api_ok = report.api_error.is_none();
    let core_port = report.port;
    report.port = settings.proxy_port.or(core_port);
    report.port_override = api_ok && report.port != core_port;
    report.system_checked = settings.check_system;
    thread::scope(|scope| {
        let mode = &report.mode;
        let selection = api_ok.then(|| scope.spawn(|| api.selection(mode)));
        let dns = api_ok.then(|| scope.spawn(|| api.get(DNS_QUERY).and_then(|v| parse_dns(&v))));
        let system_resolver =
            (settings.check_system && cfg!(target_os = "macos")).then(|| scope.spawn(system_dns));
        let system = settings
            .check_system
            .then(|| scope.spawn(|| probe(0, None)));
        if let Some(port) = report.port {
            let jobs: Vec<_> = (0..SITES.len())
                .map(|i| scope.spawn(move || probe(i, Some(port))))
                .collect();
            let mut routes = Routes::new();
            if core_port == Some(port) {
                for wait in [130, 320, 550] {
                    thread::sleep(Duration::from_millis(wait));
                    if jobs.iter().all(|j| j.is_finished()) {
                        break;
                    }
                    let Ok(data) = api.get("/connections") else {
                        break;
                    };
                    record_routes(&mut routes, &data, port);
                }
            }
            for (i, job) in jobs.into_iter().enumerate() {
                let (mut site, exit, local) = job.join().unwrap();
                if i == 0 {
                    report.exit = exit;
                }
                if let Some((route, rule)) = routes.remove(&(SITES[i].1.into(), local)) {
                    site.route = Some(route);
                    site.rule = Some(rule);
                }
                report.sites.push(site);
            }
        }
        if let Some(job) = selection {
            report.selection = job.join().unwrap();
        }
        if let Some(job) = dns {
            match job.join().unwrap() {
                Ok((resolver, ecs)) => {
                    report.resolver = Some(resolver);
                    report.ecs = ecs;
                }
                Err(error) => report.dns_error = Some(error),
            }
        }
        if let Some(job) = system_resolver {
            match job.join().unwrap() {
                Ok(ip) => report.system_resolver = Some(ip),
                Err(error) => report.system_dns_error = Some(error),
            }
        }
        if let Some(job) = system {
            let (site, exit, _) = job.join().unwrap();
            report.system_exit = exit;
            report.system_error = site.error;
        }
    });
    report.time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    report
}

#[derive(Default, Clone, Serialize)]
pub struct Snapshot {
    running: bool,
    minutes: u32,
    history: VecDeque<Report>,
    error: Option<String>,
}

#[derive(Default)]
struct State {
    active: bool,
    generation: u64,
    snapshot: Snapshot,
    schedule: Option<(Settings, Instant)>,
}

#[derive(Default, Clone)]
pub struct Monitor {
    pub(crate) signal: plugin_api::StatusSignal,
    state: Arc<Mutex<State>>,
    wake: Arc<Condvar>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    Read,
    Run { settings: Settings, minutes: u32 },
    Stop,
    Clear,
}

impl State {
    fn start(
        &mut self,
        settings: Settings,
        minutes: u32,
        now: Instant,
    ) -> Result<Settings, String> {
        if self.snapshot.running {
            return Err("正在体检，请稍候".into());
        }
        if !matches!(minutes, 0 | 5 | 15 | 30 | 60) {
            return Err("不支持的检测间隔".into());
        }
        settings.validate()?;
        self.schedule = (minutes != 0).then(|| {
            (
                settings.clone(),
                now + Duration::from_secs(u64::from(minutes) * 60),
            )
        });
        self.snapshot.minutes = minutes;
        self.snapshot.running = true;
        self.snapshot.error = None;
        Ok(settings)
    }

    fn due(&mut self, now: Instant) -> Option<Settings> {
        let (settings, deadline) = self.schedule.as_ref()?;
        if now < *deadline || self.snapshot.running {
            return None;
        }
        self.start(settings.clone(), self.snapshot.minutes, now)
            .ok()
    }

    fn finish(&mut self, result: Result<Report, String>) {
        self.snapshot.running = false;
        match result {
            Ok(report) => {
                self.snapshot.history.push_front(report);
                self.snapshot.history.truncate(LIMIT);
            }
            Err(error) => self.snapshot.error = Some(error),
        }
    }
}

impl Monitor {
    pub(crate) fn activate(&self) -> Result<(), String> {
        self.state.lock().map_err(|_| "本机体检状态不可用")?.active = true;
        Ok(())
    }

    pub(crate) fn reset(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = State {
                generation: state.generation.wrapping_add(1),
                ..State::default()
            };
        }
        self.wake.notify_one();
    }

    pub(crate) fn running(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.snapshot.running)
    }

    pub(crate) fn interval(&self) -> u32 {
        self.state.lock().map_or(0, |state| state.snapshot.minutes)
    }

    // No periodic wakeups without a schedule. Recheck the deadline after
    // every notification, including completion of a long-running check.
    fn wait_for_check(&self) -> Option<(Settings, u64)> {
        let mut state = self.state.lock().ok()?;
        while state.active {
            let now = Instant::now();
            if let Some(settings) = state.due(now) {
                return Some((settings, state.generation));
            }
            state = match &state.schedule {
                Some((_, deadline)) if !state.snapshot.running => {
                    let delay = deadline.saturating_duration_since(now);
                    self.wake.wait_timeout(state, delay).ok()?.0
                }
                _ => self.wake.wait(state).ok()?,
            };
        }
        None
    }

    pub(crate) fn run_schedule(&self) {
        while let Some((settings, generation)) = self.wait_for_check() {
            self.launch(settings, generation);
        }
    }

    fn launch(&self, settings: Settings, generation: u64) {
        self.signal.notify();
        let monitor = self.clone();
        tauri::async_runtime::spawn(async move {
            let result = tauri::async_runtime::spawn_blocking(move || check(&settings))
                .await
                .map_err(|_| "体检任务中断，请重试".to_string());
            if let Ok(mut state) = monitor.state.lock() {
                // Discard a late result after shutdown and reactivation.
                if state.generation == generation {
                    state.finish(result);
                    monitor.signal.notify();
                    monitor.wake.notify_one();
                }
            }
        });
    }
}

// The dashboard never receives raw reports, addresses, routes or error text.
#[derive(Serialize)]
pub struct Overview {
    running: bool,
    minutes: u32,
    failed: bool,
    latest: Option<CheckSummary>,
}

#[derive(Serialize)]
struct CheckSummary {
    time: u64,
    reachable: usize,
    total: usize,
    tun: Option<bool>,
}

impl Snapshot {
    fn overview(&self) -> Overview {
        Overview {
            running: self.running,
            minutes: self.minutes,
            failed: self.error.is_some(),
            latest: self.history.front().map(|report| CheckSummary {
                time: report.time,
                reachable: report.sites.iter().filter(|s| s.error.is_none()).count(),
                total: report.sites.len(),
                tun: report.tun,
            }),
        }
    }
}

#[tauri::command(rename = "health_overview")]
pub fn overview(monitor: tauri::State<'_, Monitor>) -> Result<Overview, String> {
    let state = monitor.state.lock().map_err(|_| "本机体检状态不可用")?;
    if !state.active {
        return Err("本机体检已停用".into());
    }
    Ok(state.snapshot.overview())
}

#[tauri::command(rename = "health_action")]
pub fn local_health(
    request: Action,
    monitor: tauri::State<'_, Monitor>,
) -> Result<Snapshot, String> {
    let mut state = monitor.state.lock().map_err(|_| "本机体检状态不可用")?;
    if !state.active {
        return Err("本机体检已停用".into());
    }
    match request {
        Action::Read => {}
        Action::Run { settings, minutes } => {
            let settings = state.start(settings, minutes, Instant::now())?;
            monitor.launch(settings, state.generation);
            monitor.wake.notify_one();
        }
        Action::Stop => {
            monitor.signal.notify();
            state.schedule = None;
            state.snapshot.minutes = 0;
            monitor.wake.notify_one();
        }
        Action::Clear => {
            if state.snapshot.running {
                return Err("请等本轮检测结束后清空".into());
            }
            state.snapshot.history.clear();
            state.snapshot.error = None;
        }
    }
    Ok(state.snapshot.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn overview_summarizes_only_latest_check_without_private_fields() {
        let mut snapshot = Snapshot::default();
        assert!(snapshot.overview().latest.is_none());
        snapshot.minutes = 15;
        snapshot.history.push_front(Report::default());
        snapshot.history.push_front(Report {
            time: 12,
            tun: Some(true),
            selection: Some("private-node".into()),
            resolver: Some("203.0.113.12".parse().unwrap()),
            sites: vec![
                Site::default(),
                Site {
                    error: Some("private error".into()),
                    ..Site::default()
                },
            ],
            ..Report::default()
        });
        assert_eq!(
            serde_json::to_value(snapshot.overview()).unwrap(),
            json!({
                "minutes":15,"running":false,"failed":false,
                "latest":{"time":12,"tun":true,"reachable":1,"total":2}
            })
        );
    }

    #[test]
    fn resolver_is_not_client_or_subnet() {
        let v = json!({"Answer":[{"type":16,"data":"\"ip\" \"203.0.113.33\""},{"type":16,"data":"\"ns\" \"2001:db8::1\""},{"type":16,"data":"\"ecs\" \"203.0.113.0/24/24\""}]});
        assert_eq!(
            parse_dns(&v).unwrap(),
            ("2001:db8::1".parse().unwrap(), true)
        );
        assert!(
            parse_dns(&json!({"Answer":[{"type":16,"data":"\"ip\" \"203.0.113.2\""}]})).is_err()
        );
        assert!(parse_dns(&json!({"Status":2})).is_err());
        let exit = parse_exit("ip=192.0.2.21\nloc=US\n").unwrap();
        assert_eq!(exit.country, "US");
        assert!(parse_exit("ip=bad").is_none());
    }

    #[test]
    fn only_correlate_local_probes_and_follow_nested_selections() {
        let nodes =
            json!({"main":{"now":"auto"},"auto":{"now":"Tokyo"},"Tokyo":{},"loop":{"now":"loop"}});
        assert_eq!(selected_node(&nodes, "main").as_deref(), Some("Tokyo"));
        assert!(selected_node(&nodes, "loop").is_none());
        let row = json!({"metadata":{"host":"github.com","sourceIP":"127.0.0.1","inboundPort":"7897","sourcePort":1234},"chains":["Tokyo","main"],"rule":"DomainKeyword"});
        let mut other = row.clone();
        other["metadata"]["host"] = json!("private.example");
        let mut routes = Routes::new();
        record_routes(&mut routes, &json!({"connections":[row,other]}), 7890);
        assert!(routes.is_empty());
        record_routes(&mut routes, &json!({"connections":[row,other]}), 7897);
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[&("github.com".into(), 1234)].0, "Tokyo");
        assert!(!routes.contains_key(&("github.com".into(), 5678)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn controller_auth_stays_local_and_errors_do_not_echo_body() {
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let settings = Settings {
            controller_port: Some(listener.local_addr().unwrap().port()),
            token: "test-only".into(),
            ..Settings::default()
        };
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let headers = BufReader::new(&stream)
                .lines()
                .map(Result::unwrap)
                .take_while(|l| !l.is_empty())
                .collect::<Vec<_>>();
            assert_eq!(headers[0], "GET /configs HTTP/1.1");
            assert!(headers
                .iter()
                .any(|v| v == "Authorization: Bearer test-only"));
            stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 9\r\nConnection: close\r\n\r\ntest-only").unwrap();
        });
        let api = Controller {
            settings: &settings,
            socket: None,
        };
        let error = api.get("/configs").unwrap_err();
        assert!(error.contains("密钥") && !error.contains("test-only"));
        server.join().unwrap();
    }

    #[test]
    fn runtime_vetoes_busy_shutdown_and_forgets_schedules_on_restart() {
        use crate::HealthRuntime;
        use plugin_api::{PluginRuntime, PluginStatus};
        let monitor = Monitor::default();
        let mut runtime = HealthRuntime {
            monitor: monitor.clone(),
            worker: None,
        };
        runtime.start().unwrap();
        runtime.start().unwrap();
        monitor
            .state
            .lock()
            .unwrap()
            .start(Settings::default(), 5, Instant::now())
            .unwrap();
        assert!(runtime.can_shutdown().is_err());
        assert!(matches!(runtime.status(), PluginStatus::Busy(_)));
        monitor.state.lock().unwrap().finish(Ok(Report::default()));
        assert!(matches!(runtime.status(), PluginStatus::Running(_)));
        runtime.can_shutdown().unwrap();
        runtime.shutdown();
        assert!(runtime.worker.is_none());
        assert!(!monitor.state.lock().unwrap().active);
        runtime.start().unwrap();
        assert_eq!(runtime.status(), PluginStatus::Idle);
        assert!(monitor.state.lock().unwrap().snapshot.history.is_empty());
        assert!(monitor.state.lock().unwrap().schedule.is_none());
        runtime.shutdown();
    }

    #[test]
    fn idle_scheduler_wakes_for_a_deadline_and_for_shutdown() {
        let monitor = Monitor::default();
        monitor.activate().unwrap();
        let worker = monitor.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            tx.send(worker.wait_for_check().is_some()).unwrap();
            tx.send(worker.wait_for_check().is_some()).unwrap();
        });
        {
            let mut state = monitor.state.lock().unwrap();
            state.start(Settings::default(), 5, Instant::now()).unwrap();
            state.finish(Ok(Report::default()));
            state.schedule.as_mut().unwrap().1 = Instant::now() + Duration::from_millis(20);
        }
        monitor.wake.notify_one();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(true));
        monitor.reset();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(false));
        thread.join().unwrap();
    }

    #[test]
    fn scheduler_never_overlaps_or_serializes_secrets() {
        let mut state = State::default();
        let start = Instant::now();
        let settings = Settings {
            controller_port: Some(9097),
            token: "private-key".into(),
            ..Default::default()
        };
        assert!(state.start(settings.clone(), 1, start).is_err());
        state.start(settings.clone(), 5, start).unwrap();
        assert!(state.start(settings, 0, start).is_err());
        assert!(!serde_json::to_string(&state.snapshot)
            .unwrap()
            .contains("private-key"));
        assert!(state.due(start + Duration::from_secs(301)).is_none());
        state.finish(Ok(Report::default()));
        assert!(state.due(start + Duration::from_secs(299)).is_none());
        assert!(state.due(start + Duration::from_secs(300)).is_some());
        for time in 1..60 {
            state.finish(Ok(Report {
                time,
                ..Default::default()
            }));
        }
        assert_eq!(state.snapshot.history.len(), LIMIT);
        assert_eq!(state.snapshot.history.front().unwrap().time, 59);
        assert!(Settings {
            token: "a\nb".into(),
            controller_port: Some(1234),
            ..Default::default()
        }
        .validate()
        .is_err());
        assert!(Settings {
            token: "a".into(),
            ..Default::default()
        }
        .validate()
        .is_err());
    }

    #[test]
    #[ignore = "opt-in integration check with local Clash Verge and fixed HTTPS targets"]
    fn live_verge() {
        let result = check(&Settings::default());
        assert!(result.api_error.is_none(), "{:?}", result.api_error);
        assert!(result.resolver.is_some(), "{:?}", result.dns_error);
        assert!(result.exit.is_some());
        assert_eq!(result.sites.len(), 4);
        assert!(
            !result.system_checked
                && result.system_exit.is_none()
                && result.system_resolver.is_none()
        );
        if cfg!(target_os = "macos") {
            assert!(system_dns().is_ok());
        }
        for row in &result.sites {
            eprintln!(
                "{} {:?} {:?} ms, {:?} {:?}",
                row.name, row.status, row.ms, row.rule, row.error
            );
        }
        assert!(result.sites.iter().any(|s| s.route.is_some()));
    }
}
