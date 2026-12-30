mod history;
use history::History;
use native_runtime::{progress, Worker};
use plugin_api::{PluginRuntime, PluginStatus, StatusSignal};
#[cfg(all(test, target_os = "macos"))]
use security_framework as _;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    sync::{Arc, Condvar, LazyLock, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, &'static str>;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn sensitive(s: &str) -> bool {
    static PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r#"(?ix)(?:^\s*\d{4,8}\s*$|验证码|一次性密码|one[-\s]?time[\s-]?code|-----BEGIN[^\r\n]*PRIVATE\sKEY|\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AKIA|ASIA)[a-z0-9_-]{8,}|\beyJ[\w-]+\.[\w-]+\.|bearer\s+\S+|(?:password|passwd|pwd|secret|token|authorization|api[-_]?key|access[-_]?key|密码)["'\s]*[:=]|://[^/\s]+:[^/\s]+@|^\s*[a-z0-9_+/=-]{40,}\s*$)"#
    ).unwrap()
    });
    PATTERN.is_match(s)
}
fn excluded(s: &str, list: &[String]) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.is_empty()
        || [
            "1password",
            "agilebits",
            "bitwarden",
            "keepass",
            "passwords",
            "lastpass",
            "dashlane",
            "enpass",
            "protonpass",
            "proton.pass",
            "keepersecurity",
        ]
        .iter()
        .any(|x| lower.contains(x))
        || list.iter().any(|x| s.eq_ignore_ascii_case(x))
}
#[cfg(all(not(test), target_os = "macos"))]
mod board {
    use super::*;
    use std::ffi::{c_char, CStr, CString};
    unsafe extern "C" {
        fn clip_count() -> i64;
        fn clip_source() -> *mut c_char;
        fn clip_read(n: i64) -> *mut c_char;
        fn clip_free(s: *mut c_char);
        fn clip_write(s: *const c_char) -> i64;
    }
    fn take(p: *mut c_char) -> Option<Zeroizing<String>> {
        if p.is_null() {
            return None;
        }
        unsafe {
            let value = CStr::from_ptr(p)
                .to_str()
                .ok()
                .map(|s| Zeroizing::new(s.to_string()));
            clip_free(p);
            value
        }
    }
    pub fn count() -> i64 {
        unsafe { clip_count() }
    }
    pub fn read(n: i64, list: &[String]) -> Option<Zeroizing<String>> {
        let source = take(unsafe { clip_source() })?;
        if excluded(&source, list) {
            return None;
        }
        take(unsafe { clip_read(n) })
    }
    pub fn write(text: &str) -> Result<i64> {
        let text = CString::new(text).map_err(|_| "内容无效")?;
        let n = unsafe { clip_write(text.as_ptr()) };
        if n < 0 {
            Err("写入剪贴板失败")
        } else {
            Ok(n)
        }
    }
}
#[cfg(test)]
mod board {
    use super::*;
    use std::cell::RefCell;
    thread_local! {static DATA: RefCell<(i64,String)>=RefCell::default();}
    pub fn count() -> i64 {
        DATA.with(|d| d.borrow().0)
    }
    pub fn read(_: i64, _: &[String]) -> Option<Zeroizing<String>> {
        DATA.with(|d| Some(Zeroizing::new(d.borrow().1.clone())))
    }
    pub fn write(text: &str) -> Result<i64> {
        DATA.with(|d| {
            let mut p = d.borrow_mut();
            p.0 += 1;
            p.1 = text.to_owned();
            Ok(p.0)
        })
    }
}
#[cfg(all(not(test), not(target_os = "macos")))]
mod board {
    use super::*;
    pub fn count() -> i64 {
        0
    }
    pub fn read(_: i64, _: &[String]) -> Option<Zeroizing<String>> {
        None
    }
    pub fn write(_: &str) -> Result<i64> {
        Err("仅支持 macOS")
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Action {
    Init {
        root: std::path::PathBuf,
        fresh: bool,
    },
    Stats,
    Settings,
    Record {
        enabled: bool,
        minutes: i64,
    },
    Configure {
        days: i64,
        limit: i64,
        excluded: Vec<String>,
    },
    List {
        filter: String,
        q: String,
        offset: usize,
    },
    Preview {
        id: i64,
        #[serde(default)]
        compact: bool,
    },
    Copy {
        id: i64,
    },
    Star {
        id: i64,
    },
    Delete {
        ids: Vec<i64>,
    },
    Clear,
}
#[derive(Default)]
struct State {
    db: Option<History>,
    count: i64,
    stop: bool,
    error: Option<&'static str>,
}
impl State {
    fn active(&self) -> bool {
        self.db.as_ref().is_some_and(|h| h.settings.recording) && self.error.is_none()
    }
    fn record(&mut self, enabled: bool, minutes: i64) -> Result<()> {
        if !matches!(minutes, 0 | 5 | 30 | 60) || enabled && minutes != 0 {
            return Err("暂停时间无效");
        }
        let h = self.db.as_mut().ok_or("插件未初始化")?;
        if enabled {
            h.unlock()?;
            self.count = board::count();
        }
        let mut prefs = h.settings.clone();
        prefs.recording = enabled;
        prefs.until = if minutes == 0 {
            0
        } else {
            now() + 60 * minutes
        };
        h.save(prefs)?;
        self.error = None;
        Ok(())
    }
    fn action(&mut self, action: Action) -> Result<Value> {
        if let Action::Init { root, fresh } = action {
            if self.db.is_some() {
                return Err("重复初始化");
            }
            std::fs::create_dir_all(&root).map_err(|_| "无法打开历史目录")?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))
                    .map_err(|_| "无法保护历史目录")?;
            }
            let mut h = History::init(
                rusqlite::Connection::open(root.join("history.sqlite"))
                    .map_err(|_| "无法打开历史库")?,
            )?;
            if fresh {
                let mut p = h.settings.clone();
                p.recording = false;
                p.until = 0;
                h.save(p)?;
            }
            let resume = h.settings.recording;
            self.db = Some(h);
            if resume {
                self.error = self.record(true, 0).err();
            }
            return Ok(Value::Null);
        }
        let h = self.db.as_mut().ok_or("插件未初始化")?;
        match action {
            Action::Init { .. } => unreachable!(),
            Action::Stats => {
                let mut v = h.stats()?;
                v["recording"] = json!(h.settings.recording && self.error.is_none());
                v["until"] = json!(h.settings.until);
                v["error"] = json!(self.error);
                return Ok(v);
            }
            Action::Settings => return Ok(json!(h.settings)),
            Action::Record { enabled, minutes } => self.record(enabled, minutes)?,
            Action::Configure {
                days,
                limit,
                excluded,
            } => {
                let mut p = h.settings.clone();
                p.days = days;
                p.limit = limit;
                p.excluded = excluded;
                h.save(p)?;
            }
            Action::List { filter, q, offset } => return h.list(&filter, &q, offset),
            Action::Preview { id, compact } => {
                let text = h.text(id)?;
                if !compact {
                    return Ok(json!(&*text));
                }
                // Never split a multibyte character. Keep the original value in
                // the worker until the user explicitly asks to see all of it.
                let end = text.char_indices().nth(16_384).map(|(i, _)| i);
                return Ok(json!({
                    "text": &text[..end.unwrap_or(text.len())],
                    "truncated": end.is_some()
                }));
            }
            Action::Copy { id } => self.count = board::write(&h.text(id)?)?,
            Action::Star { id } => h.star(id)?,
            Action::Delete { ids } => h.delete(ids)?,
            Action::Clear => h.clear()?,
        }
        Ok(Value::Null)
    }
    fn tick(&mut self) -> Result<bool> {
        if self.error.is_some() {
            return Ok(false);
        }
        if !self.active() {
            if self
                .db
                .as_ref()
                .is_some_and(|h| h.settings.until > 0 && now() >= h.settings.until)
            {
                self.record(true, 0)?;
                return Ok(true);
            }
            return Ok(false);
        }
        let n = board::count();
        if self.count == n {
            return Ok(false);
        }
        self.count = n;
        let h = self.db.as_mut().unwrap();
        if let Some(text) = board::read(n, &h.settings.excluded) {
            h.add(&text)?;
            return Ok(true);
        }
        Ok(false)
    }
}
#[derive(Default)]
struct Service {
    shared: Arc<(Mutex<State>, Condvar)>,
    thread: Option<thread::JoinHandle<()>>,
    signal: StatusSignal,
}
impl PluginRuntime for Service {
    fn start(&mut self) -> std::result::Result<(), String> {
        if self.thread.is_some() {
            return Ok(());
        }
        let shared = self.shared.clone();
        let signal = self.signal.clone();
        shared.0.lock().unwrap().stop = false;
        self.thread = Some(thread::spawn(move || {
            let (lock, wake) = &*shared;
            let mut s = lock.lock().unwrap();
            let mut cleanup = Instant::now();
            while !s.stop {
                let timeout = if s.active() {
                    Duration::from_millis(450)
                } else {
                    let until = s.db.as_ref().map(|h| h.settings.until).unwrap_or(0);
                    Duration::from_secs(if until > 0 && s.error.is_none() {
                        (until - now()).clamp(0, 3600) as u64
                    } else {
                        3600
                    })
                };
                s = wake.wait_timeout(s, timeout).unwrap().0;
                if s.stop {
                    break;
                }
                let mut changed = false;
                if cleanup.elapsed() >= Duration::from_secs(3600) {
                    if let Some(h) = s.db.as_mut() {
                        if let Err(e) = h.prune() {
                            s.error = Some(e)
                        }
                    }
                    changed = true;
                    cleanup = Instant::now();
                }
                match s.tick() {
                    Ok(b) => changed |= b,
                    Err(e) => {
                        s.error = Some(e);
                        changed = true
                    }
                }
                if changed {
                    drop(s);
                    signal.notify();
                    progress("changed");
                    s = lock.lock().unwrap();
                }
            }
        }));
        Ok(())
    }
    fn status(&self) -> PluginStatus {
        let s = self.shared.0.lock().unwrap();
        if let Some(e) = s.error {
            PluginStatus::Error(e.into())
        } else if s.active() {
            PluginStatus::Running("正在记录".into())
        } else {
            PluginStatus::Idle
        }
    }
    fn shutdown(&mut self) {
        self.shared.0.lock().unwrap().stop = true;
        self.shared.1.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
impl Worker for Service {
    fn call(&self, command: &str, args: Value) -> std::result::Result<Value, String> {
        if command != "clipboard_action" {
            return Err("未知操作".into());
        }
        let action: Action = serde_json::from_value(args).map_err(|_| "请求参数无效")?;
        let notify = matches!(
            action,
            Action::Record { .. } | Action::Init { .. } | Action::Configure { .. }
        );
        let result = self.shared.0.lock().unwrap().action(action)?;
        if notify {
            self.shared.1.notify_one();
        }
        Ok(result)
    }
}
fn main() {
    let (signal, rx) = StatusSignal::channel();
    let _ = native_runtime::serve(
        Service {
            signal,
            ..Default::default()
        },
        native_runtime::clipboard(env!("CARGO_PKG_VERSION")),
        rx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deny_unidentified_and_private_apps() {
        let blocked = vec!["com.apple.Terminal".into()];
        for s in [
            "",
            "com.apple.terminal",
            "com.agilebits.onepassword7",
            "com.apple.Passwords",
            "com.bitwarden.desktop",
        ] {
            assert!(excluded(s, &blocked))
        }
        assert!(!excluded("com.apple.TextEdit", &blocked));
    }
    #[test]
    fn no_consent_no_reads() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = State::default();
        s.action(Action::Init {
            root: dir.path().into(),
            fresh: true,
        })
        .unwrap();
        assert!(!s.active());
        assert!(!s.tick().unwrap());
        assert!(s
            .action(Action::Record {
                enabled: false,
                minutes: 7
            })
            .is_err());
        assert_eq!(s.action(Action::Stats).unwrap()["recording"], false);
        assert!(s
            .action(Action::Configure {
                days: 0,
                limit: 1,
                excluded: vec![]
            })
            .is_err());
        assert!(s
            .action(Action::Configure {
                days: 7,
                limit: 50,
                excluded: vec!["../foo".into()]
            })
            .is_err());
    }
    #[test]
    fn pauses_skip_intermediate_changes_and_own_writes() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = State::default();
        s.action(Action::Init {
            root: dir.path().into(),
            fresh: true,
        })
        .unwrap();
        board::write("before consent").unwrap();
        s.record(true, 0).unwrap();
        assert!(!s.tick().unwrap());
        board::write("keep me").unwrap();
        assert!(s.tick().unwrap());
        s.record(false, 5).unwrap();
        board::write("private during pause").unwrap();
        assert!(!s.tick().unwrap());
        s.db.as_mut().unwrap().settings.until = now() - 1;
        assert!(s.tick().unwrap());
        assert!(!s.tick().unwrap());
        s.action(Action::Copy { id: 1 }).unwrap();
        assert!(!s.tick().unwrap());
        assert_eq!(s.action(Action::Stats).unwrap()["count"], 1);
        drop(s);
        let mut reinstalled = State::default();
        reinstalled
            .action(Action::Init {
                root: dir.path().into(),
                fresh: true,
            })
            .unwrap();
        assert!(!reinstalled.active());
        assert_eq!(reinstalled.action(Action::Stats).unwrap()["count"], 1);
    }
    #[test]
    fn compact_preview_is_bounded_and_full_preview_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = State::default();
        s.action(Action::Init {
            root: dir.path().into(),
            fresh: true,
        })
        .unwrap();
        let h = s.db.as_mut().unwrap();
        h.unlock().unwrap();
        let prefix = "文🌿".repeat(8192);
        let original = format!("{prefix}尾");
        h.add(&original).unwrap();
        let short = s
            .action(Action::Preview {
                id: 1,
                compact: true,
            })
            .unwrap();
        assert_eq!(short["truncated"], true);
        assert_eq!(short["text"], prefix);
        let full: Action = serde_json::from_value(json!({"op":"preview","id":1})).unwrap();
        assert_eq!(s.action(full).unwrap(), original);
    }
    #[test]
    fn probe_is_inert_and_stops_promptly() {
        let mut w = Service::default();
        w.start().unwrap();
        w.start().unwrap();
        assert_eq!(w.status(), PluginStatus::Idle);
        assert!(w.call("clipboard_action", json!({"op":"stats"})).is_err());
        assert!(w
            .call("clipboard_action", json!({"op":"clear","root":"/"}))
            .is_err());
        w.shutdown();
        w.start().unwrap();
        w.shutdown();
    }
}
