use crate::{
    auth, cards,
    catalog::Catalog,
    logins::{
        self,
        originals::{self, Entry, Reply, Request},
    },
    native,
    platform::{self, Profile},
    recovery,
    runtime::Run,
    state,
    task::Task,
    workspace::{self, WorkspaceEntry, WorkspaceRegistry},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::PathBuf;
use zeroize::Zeroizing;

pub struct Model {
    profile: Profile,
    catalog: Catalog,
    registry: WorkspaceRegistry,
    inventory: Option<auth::Inventory>,
    issue: Option<String>,
    originals: Vec<Entry>,
    revision: String,
    auto_save: bool,
}

const WEEK: u64 = 7 * 24 * 60;
const FIVE_HOURS: u64 = 5 * 60;

// Hold only anonymous quota windows so a reset can take effect between CLI refreshes.
pub struct Overview {
    total: usize,
    available: usize,
    projects: Option<usize>,
    demo: bool,
    pending: bool,
    windows: Vec<auth::Window>,
}

impl Overview {
    pub fn view(&self, now: i64) -> Value {
        let remaining = |minutes| {
            self.windows
                .iter()
                .filter(|w| w.minutes == minutes && w.resets.is_none_or(|reset| reset > now))
                .map(|w| u64::from(w.remaining))
                .reduce(|sum, value| sum + value)
        };
        json!({
            "total": self.total, "available": self.available, "projects": self.projects,
            "demo": self.demo, "pending": self.pending,
            "weeklyRemaining": remaining(WEEK),
            "fiveHourRemaining": remaining(FIVE_HOURS)
        })
    }
}

fn field<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data[key].as_str().context("操作参数不完整")
}
fn index(data: &Value) -> Result<usize> {
    usize::try_from(data["index"].as_u64().context("缺少选择项")?).context("选择无效")
}
impl Model {
    pub fn new(demo: bool) -> Result<Self> {
        let profile = if demo {
            Profile::example()?
        } else {
            Profile::local_with_sqlite(None, None)?
        };
        let mut model = Self {
            profile,
            catalog: Catalog::default(),
            registry: WorkspaceRegistry::default(),
            inventory: None,
            issue: None,
            originals: vec![],
            revision: String::new(),
            auto_save: false,
        };
        model.scan();
        Ok(model)
    }
    fn scan(&mut self) {
        let p = &self.profile;
        self.revision = platform::new_id();
        self.catalog = Catalog::scan(p);
        self.auto_save = !p.demo()
            && platform::read::<bool>(&p.vault.join("toolbox-auto-save.json")).unwrap_or(false);
        self.originals.clear();
        self.registry = WorkspaceRegistry::default();
        if p.demo() {
            self.inventory = Some(cards::demo());
            self.catalog.cards = cards::demo_cache();
            return;
        }
        match WorkspaceRegistry::load() {
            Ok(reg) => self.registry = reg,
            Err(e) => self.catalog.warnings.push(e.to_string()),
        }
        match originals::run(p, Request::List) {
            Ok(Reply::List(list)) => self.originals = list,
            Err(e) => self.catalog.warnings.push(e.to_string()),
            _ => {}
        }
    }
    fn query(&mut self, save: bool) {
        self.issue = None;
        self.inventory = None;
        if self.profile.demo() {
            return;
        }
        let p = &self.profile;
        match auth::card_inventory(p, |_| {}) {
            Ok(list) => {
                let result = cards::remember(p, &list).and_then(|_| {
                    if save {
                        logins::auto_save_current(p, &list)?;
                    }
                    Ok(())
                });
                if result.is_err() {
                    self.issue =
                        Some("账号已读取，本机缓存或保存登录更新失败。请检查私有目录权限。".into())
                }
                self.inventory = Some(list);
            }
            Err(e) => self.issue = Some(format!("{e:#}")),
        }
    }
    fn current(&self) -> WorkspaceEntry {
        let p = &self.profile;
        self.registry
            .entries
            .iter()
            .find(|e| e.codex_home == p.home && e.sqlite_home == p.sqlite_home)
            .cloned()
            .unwrap_or_else(|| WorkspaceEntry {
                id: "current".into(),
                name: if p.demo() {
                    "隔离示例"
                } else {
                    "当前工作区"
                }
                .into(),
                codex_home: p.home.clone(),
                sqlite_home: p.sqlite_home.clone(),
                created: String::new(),
                last_used: None,
            })
    }

    pub fn summary(&self) -> Overview {
        let list = self.inventory.as_ref();
        let rows = cards::rows(&self.catalog, list);
        let mut windows = Vec::new();
        for row in &rows {
            let Some(limits) = row.limits(list).0 else {
                continue;
            };
            for minutes in [WEEK, FIVE_HOURS] {
                if let Some(window) = limits
                    .iter()
                    .find(|w| w.minutes == minutes && w.remaining <= 100)
                {
                    windows.push(*window);
                }
            }
        }
        Overview {
            total: rows.len(),
            available: rows.iter().filter(|r| r.kind == cards::Kind::Saved).count(),
            projects: self
                .catalog
                .live
                .as_ref()
                .and_then(|v| v.current())
                .map(|v| v.len()),
            demo: self.profile.demo(),
            pending: self.catalog.pending().is_some(),
            windows,
        }
    }

    pub fn view(&self) -> Value {
        let p = &self.profile;
        let c = &self.catalog;
        let list = self.inventory.as_ref();
        let rows = cards::rows(c, list);
        let accounts=rows.iter().map(|r|{
            let (limits,cached)=r.limits(list);
            let id=r.owner.unwrap_or_default();
            json!({"id":id,"title":r.title(false),"alias":r.alias,"kind":r.kind.title(),"plan":r.plan(),
                "workspace":r.session.and_then(|s|s.workspace.as_deref()),"group":r.group(),"pinned":r.pinned(),
                "tags":r.preference.map(|v|v.tags.as_str()).unwrap_or_default(),
                "used":r.used(),"added":r.summary.map(|s|s.added),"expires":r.expiry(),
                "limits":limits,"cached":cached,"checked":r.summary.map(|s|s.checked),
                "saved":r.copy==Some(logins::LocalCopy::Present),"indexed":r.copy.is_some(),
                "roots":c.account_roots.get(id),"desktop":r.desktop.map(workspace::account_label)})
        }).collect::<Vec<_>>();
        let keys = rows
            .iter()
            .filter_map(|r| {
                r.session
                    .and_then(|s| s.email.as_deref())
                    .and_then(|e| cards::email_key(p, e))
                    .or_else(|| r.summary.and_then(|s| s.email_key.clone()))
            })
            .collect::<Vec<_>>();
        let originals = self
            .originals
            .iter()
            .map(|e| {
                let status = match &e.email_key {
                    Some(k) if keys.contains(k) => "已匹配",
                    Some(_) if keys.len() == rows.len() => "未匹配",
                    _ => "未核对",
                };
                json!({"label":e.label,"status":status})
            })
            .collect::<Vec<_>>();
        let hidden = c
            .prefs
            .iter()
            .filter(|(_, pref)| pref.hidden)
            .map(|(id, _)| json!({"id":id,"title":c.name(id)}))
            .collect::<Vec<_>>();
        let sources=c.sources.iter().map(|s|json!({"id":s.id(),"title":c.title(s),"owner":c.name(&s.owner),
            "created":s.snapshot.as_ref().map(|v|&v.created),"count":s.roots.len(),
            "rows":c.rows(Some(s)).into_iter().map(|(path,status)|json!({"path":path,"status":format!("{status:?}")})).collect::<Vec<_>>() })).collect::<Vec<_>>();
        let history=c.history.iter().map(|r|json!({"id":r.id,"created":r.created,"owner":c.name(&r.owner),
            "source":r.source,"kind":if r.owner_fix.is_some(){"账号同步"}else if r.undo_of.is_some(){"撤销恢复"}else{"目录恢复"},
            "phase":r.phase,"paths":r.diff(),"pending":r.pending(),"backup":p.vault.join("backups").join(&r.id),
            "undoable":c.can_write() && c.live.as_ref().is_some_and(|m|m.owner==r.owner) && recovery::undoable(&c.history,r)})).collect::<Vec<_>>();
        let processes = c
            .targets
            .iter()
            .map(|v| json!({"label":v.label(),"desktop":v.desktop(),"host":v.host()}))
            .collect::<Vec<_>>();
        let current = list.and_then(|v| v.desktop_owner.as_ref());
        json!({"revision":self.revision,"demo":p.demo(),"ready":p.home.is_dir(),"autoSave":self.auto_save,"workspace":self.current(),"entries":self.registry.entries,"vault":p.vault,
            "cards":accounts,"hidden":hidden,"originals":originals,"issue":self.issue,"queried":list.is_some(),
            "current":current,"limited":list.is_some_and(|v|v.limited),
            "owner":c.live.as_ref().map(|v|c.name(&v.owner)),"roots":c.live.as_ref().and_then(|v|v.current()).unwrap_or_default(),
            "canWrite":c.can_write(),"consistent":c.live.is_some(),"pending":c.pending().is_some(),"conflict":c.conflict,
            "process":c.process,"processes":processes,"errors":c.errors,"warnings":c.warnings,"diagnostic":c.diagnostic,
            "sources":sources,"history":history,"client":c.client})
    }

    fn confirm(&self, title: &str, message: &str) -> Result<()> {
        let p = &self.profile;
        if !p.demo() {
            native::confirm(
                title,
                &format!(
                    "{message}\n\nCODEX_HOME   {}\nSQLite   {}",
                    p.home.display(),
                    p.sqlite_home.display()
                ),
            )?;
        }
        Ok(())
    }
    fn prepare(&self, op: &str, data: &Value) -> Result<Task> {
        let c = &self.catalog;
        let id = data["id"].as_str().unwrap_or_default();
        let name = data["name"].as_str().unwrap_or_default().trim().to_string();
        let owner = || -> Result<String> {
            ensure!(
                state::valid_owner(id)
                    && id != state::OUT
                    && cards::rows(c, self.inventory.as_ref())
                        .iter()
                        .any(|r| r.owner == Some(id)),
                "未找到账号，请刷新"
            );
            Ok(id.into())
        };
        let target = c.name(id);
        let previous = self
            .inventory
            .as_ref()
            .and_then(|i| i.desktop_owner.clone());
        let task = match op {
            "demo" => Task::Switch(Profile::example()?),
            "local" => Task::Switch(Profile::local_with_sqlite(None, None)?),
            "refresh" => Task::Refresh,
            "edit" => Task::EditCard(
                owner()?,
                name,
                cards::Preference {
                    group: field(data, "group")?.trim().into(),
                    tags: field(data, "tags")?.trim().into(),
                    pinned: data["pinned"] == true,
                    ..Default::default()
                },
            ),
            "snapshot" => Task::Save(c.live.clone().context("请先核对两份状态")?, name),
            "restore" => {
                let choice = serde_json::from_value(data["selected"].clone())?;
                let plan = c.plan(index(data)?, choice)?;
                self.confirm(
                    "备份并恢复工作区",
                    &format!(
                        "向 {} 新增以下目录，不修改项目文件。请先暂停其他设备写入。\n{}",
                        c.name(&plan.preview.owner),
                        plan.additions()?.join("\n")
                    ),
                )?;
                Task::Restore(plan)
            }
            "undo" | "repair" => {
                let record = c
                    .history
                    .iter()
                    .find(|r| r.id == id)
                    .context("历史记录已变化")?;
                if op == "undo" {
                    ensure!(
                        c.can_write() && recovery::undoable(&c.history, record),
                        "该操作不能撤销"
                    );
                    self.confirm(
                        "撤销恢复",
                        &format!(
                            "从 {} 移除本次新增的目录入口。\n{}",
                            c.name(&record.owner),
                            record.diff().join("\n")
                        ),
                    )?;
                    Task::Undo(record.clone())
                } else {
                    ensure!(record.pending(), "该操作已结束");
                    self.confirm(
                        "回滚未完成操作",
                        &format!("核对并还原 {} 的变更。", record.created),
                    )?;
                    Task::Repair(record.clone())
                }
            }
            "fix" => {
                let conflict = c.conflict.clone().context("没有账号冲突")?;
                let active = previous.context("请先核对当前登录")?;
                ensure!(
                    c.process.is_none() && c.pending().is_none(),
                    "请先退出客户端并处理未完成操作"
                );
                self.confirm(
                    "备份并修复当前账号",
                    &format!(
                        "JSON {}\nSQLite {}\n将两份标记同步为 {}，保留各自目录。",
                        c.name(&conflict.json),
                        c.name(&conflict.sqlite),
                        c.name(&active)
                    ),
                )?;
                Task::FixOwner(conflict, active)
            }
            "paths" => {
                let home = PathBuf::from(field(data, "home")?);
                let sqlite = PathBuf::from(field(data, "sqlite")?);
                ensure!(home.is_absolute() && sqlite.is_absolute(), "请使用绝对路径");
                let next = Profile::local_with_sqlite(Some(home), Some(sqlite))?;
                native::confirm(
                    "载入工作区路径",
                    &format!(
                        "共享目录  {}\n本机 SQLite  {}",
                        next.home.display(),
                        next.sqlite_home.display()
                    ),
                )?;
                Task::Switch(next)
            }
            "register" => {
                self.confirm("登记当前配置", "若本机 SQLite 缺失，将从共享目录初始化。")?;
                Task::RegisterWorkspace(name)
            }
            "select" => {
                let e = self.registry.entry(id).context("请重新选择工作区")?;
                native::confirm(
                    "载入已登记工作区",
                    &format!(
                        "{}\n{}\n{}\n如有需要将初始化本机 SQLite。",
                        e.name,
                        e.codex_home.display(),
                        e.sqlite_home.display()
                    ),
                )?;
                Task::SelectWorkspace(e.clone())
            }
            "client" => {
                let settings: workspace::ClientSettings =
                    serde_json::from_value(data["settings"].clone())?;
                if settings.path != c.client.path {
                    self.confirm(
                        "更改客户端路径",
                        &settings
                            .path
                            .as_ref()
                            .map_or_else(|| "自动查找".into(), |path| path.display().to_string()),
                    )?;
                }
                Task::Client(settings)
            }
            "launch" => {
                self.confirm("启动客户端", "使用当前工作区路径启动桌面客户端。")?;
                Task::LaunchClient(self.current())
            }
            "quit" => {
                ensure!(!c.targets.is_empty(), "没有可退出的进程");
                self.confirm(
                    "退出列出的所有 Codex 进程",
                    &format!(
                        "请保存任务。若列出 ChatGPT，整个应用也将退出。\n{}",
                        c.targets
                            .iter()
                            .map(|t| t.label())
                            .collect::<Vec<_>>()
                            .join("\n")
                    ),
                )?;
                Task::Quit(c.targets.clone())
            }
            "login" => Task::LoginWorkspace(self.current()),
            "add" => Task::AddAccount(if id.is_empty() { None } else { Some(owner()?) }),
            "saveLogin" => {
                ensure!(previous.as_deref() == Some(id), "请先刷新并核对当前账号");
                self.confirm(
                    "更新本机登录",
                    &format!("将 {target} 的当前登录保存到本机私有目录。"),
                )?;
                Task::SaveLogin(owner()?)
            }
            "switch" => {
                let id = owner()?;
                ensure!(self.inventory.is_some(), "请先刷新当前登录");
                ensure!(
                    c.copies.get(&id) == Some(&logins::LocalCopy::Present)
                        && previous.as_ref() != Some(&id),
                    "当前无法切换此账号"
                );
                let targets = c
                    .targets
                    .iter()
                    .filter(|t| t.desktop())
                    .cloned()
                    .collect::<Vec<_>>();
                ensure!(
                    targets.is_empty() || c.client.offer_quit,
                    "请手动退出桌面客户端后刷新"
                );
                let message = targets
                    .iter()
                    .map(|v| v.label())
                    .collect::<Vec<_>>()
                    .join("\n");
                self.confirm("切换 Codex 登录",&format!("切换至 {target}，将更新共享登录和当前账号标记。请先保存任务并暂停其他设备写入。\n{}{}",
                    if targets.is_empty(){""}else{"以下桌面进程将退出，含列出的整个 ChatGPT 应用。\n"},message))?;
                Task::SwitchLogin(id, previous, targets)
            }
            "logout" => {
                self.confirm(
                    "退出登录",
                    "注销当前工作区并移除该账号的本机登录副本，其他账号保留。",
                )?;
                Task::LogoutWorkspace(self.current())
            }
            "unhide" => {
                ensure!(c.prefs.get(id).is_some_and(|v| v.hidden), "未找到隐藏账号");
                Task::Unhide(id.into())
            }
            "forget" | "delete" | "clear" => {
                let id = owner()?;
                let (title, detail, task) = match op {
                    "forget" => (
                        "移除本机登录",
                        "保留当前会话、卡片及工作区。",
                        Task::ForgetLogin(id),
                    ),
                    "delete" => (
                        "删除账号卡片",
                        "删除备注、标签和保存的登录。保留活动会话和桌面历史。",
                        Task::DeleteCard(id),
                    ),
                    _ => (
                        "永久清除账号数据",
                        "同时清除共享 JSON 和本机 SQLite 中的目录记录，不生成备份，无法撤销。",
                        Task::DeleteAccount(id),
                    ),
                };
                self.confirm(title, &format!("{target}\n{detail}"))?;
                task
            }
            "export" => {
                let owner = owner()?;
                self.confirm(
                    "导出私密登录文件",
                    &format!("{target}\n文件包含可用于登录的敏感凭据，请保存在私人目录。"),
                )?;
                let path = native::choose("export")?.context("已取消导出")?;
                Task::ExportLogin(owner, path, data["sub2api"] == true)
            }
            _ => bail!("不支持的账号操作"),
        };
        Ok(task)
    }

    // Only explicitly requested fields leave the private store. The list and
    // the widget never contain raw records, credentials or login URLs.
    fn original(&mut self, op: &str, mut data: Value) -> Result<Value> {
        let old = if data["index"].is_null() {
            None
        } else {
            Some(
                self.originals
                    .get(index(&data)?)
                    .context("记录已变化")?
                    .clone(),
            )
        };
        let p = &self.profile;
        let request = match op {
            "originalDelete" => {
                let e = old.context("请选择要删除的记录")?;
                self.confirm(
                    "删除原始账号资料",
                    &format!("删除 {} 的本机资料，无法撤销。登录卡片保留。", e.label),
                )?;
                Request::Delete(e)
            }
            "originalField" => {
                let i = data["field"]
                    .as_u64()
                    .filter(|v| *v < 4)
                    .context("字段无效")? as usize;
                let entry = old.context("请选择记录")?;
                self.confirm(
                    "查看私密字段",
                    &format!(
                        "查看 {} 的{}，15 秒后将隐藏。",
                        entry.label,
                        ["账号", "密码", "2FA", "邮件地址"][i]
                    ),
                )?;
                let Reply::Open(updated, fields) = originals::run(p, Request::Open(entry))? else {
                    bail!("读取失败")
                };
                self.originals[index(&data)?] = updated;
                return Ok(json!(fields[i]));
            }
            "originalSave" => {
                let mut fields: originals::Fields = Zeroizing::new(
                    serde_json::from_value(data["fields"].take()).context("需要四个字段")?,
                );
                let mut previous = old;
                if let Some(e) = previous.as_ref() {
                    self.confirm(
                        "更新原始账号",
                        &format!("更新 {} 的本机私密资料。", e.label),
                    )?;
                    if fields.iter().any(String::is_empty) {
                        let Reply::Open(entry, existing) =
                            originals::run(p, Request::Open(e.clone()))?
                        else {
                            bail!("读取失败")
                        };
                        for (field, saved) in fields.iter_mut().zip(existing.iter()) {
                            if field.is_empty() {
                                field.clone_from(saved);
                            }
                        }
                        previous = Some(entry);
                    }
                }
                Request::Save(previous, fields)
            }
            _ => bail!("不支持的资料操作"),
        };
        originals::run(p, request)?;
        self.scan();
        let mut result = self.view();
        result["message"] = json!("本机账号资料已更新");
        Ok(result)
    }

    pub fn request(&mut self, op: &str, data: Value, run: &Run) -> Result<Value> {
        if op == "scan" {
            return Ok(self.view());
        }
        ensure!(
            data["revision"] == self.revision,
            "工作区已变化，请刷新后重试"
        );
        if self.profile.demo() {
            ensure!(
                matches!(
                    op,
                    "local"
                        | "refresh"
                        | "edit"
                        | "snapshot"
                        | "restore"
                        | "undo"
                        | "repair"
                        | "emails"
                ),
                "隔离示例不会操作真实资料或进程"
            );
        }
        match op {
            "pick" => {
                let kind = field(&data, "kind")?;
                ensure!(matches!(kind, "folder" | "client"), "请选择目录或客户端");
                return Ok(json!(native::choose(kind)?));
            }
            "emails" => {
                let mut names = json!({});
                for row in cards::rows(&self.catalog, self.inventory.as_ref()) {
                    if let (Some(id), Some(email)) =
                        (row.owner, row.session.and_then(|s| s.email.as_ref()))
                    {
                        names[id] = json!(email);
                    }
                }
                return Ok(names);
            }
            "originalParse" => {
                let fields = originals::parse(field(&data, "text")?)?;
                return Ok(json!(&*fields));
            }
            "originalSave" | "originalDelete" | "originalField" => return self.original(op, data),
            "autoSave" => {
                let enabled = data["enabled"].as_bool().context("缺少保存选项")?;
                if enabled {
                    self.confirm(
                        "自动保存当前登录",
                        "今后打开此工作区或刷新额度时，将当前账号的登录副本写入本机私有目录。",
                    )?;
                }
                let _lock = self.profile.lock()?;
                platform::save(&self.profile.vault.join("toolbox-auto-save.json"), &enabled)?;
                self.scan();
                return Ok(self.view());
            }
            "unregister" => {
                let id = field(&data, "id")?;
                let mut registry = WorkspaceRegistry::load()?;
                let entry = registry.entry(id).context("请先刷新工作区")?;
                ensure!(self.registry.entry(id) == Some(entry), "工作区已变化");
                self.confirm(
                    "移除工作区登记",
                    &format!("仅移除「{}」的路径登记，保留本地文件和账号。", entry.name),
                )?;
                registry.remove(id)?;
                self.scan();
                return Ok(self.view());
            }
            _ => {}
        }
        let task = self.prepare(op, &data)?;
        let operation = task.perform(&mut self.profile, &run.login, &run.switch);
        if matches!(op, "demo" | "local" | "paths" | "select") && operation.is_ok() {
            self.inventory = None;
            self.issue = None;
        }
        if matches!(
            op,
            "refresh"
                | "login"
                | "add"
                | "switch"
                | "logout"
                | "saveLogin"
                | "fix"
                | "local"
                | "select"
                | "paths"
        ) {
            self.query(op == "refresh" && self.auto_save);
        }
        self.scan();
        let mut view = self.view();
        match operation {
            Ok(message) => view["message"] = json!(message),
            Err(e) => view["failure"] = json!(format!("{e:#}")),
        }
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn act(m: &mut Model, op: &str, mut data: Value) -> Result<Value> {
        data["revision"] = json!(m.revision);
        m.request(op, data, &Run::new(op))
    }

    #[test]
    fn overview_sums_each_visible_account_once_and_expires_windows_independently() -> Result<()> {
        let mut model = Model::new(true)?;
        let window = |minutes, remaining, reset| auth::Window {
            minutes,
            remaining,
            resets: Some(reset),
        };
        let live = model.inventory.as_mut().unwrap();
        live.windows = vec![window(WEEK, 0, 30), window(FIVE_HOURS, 29, 20)];
        let current = live.desktop_owner.clone().unwrap();
        model.catalog.cards.clear();
        // A cached copy of the current account must not supplement live readings.
        for id in (0..7).map(|i| format!("test-{i}")).chain([current]) {
            model.catalog.cards.insert(
                id,
                cards::Summary {
                    windows: vec![
                        window(WEEK, 50, 10),
                        window(FIVE_HOURS, 100, 20),
                        window(FIVE_HOURS, 100, 20),
                        window(60, 90, 40),
                    ],
                    ..Default::default()
                },
            );
        }
        model
            .catalog
            .prefs
            .entry("test-6".into())
            .or_default()
            .hidden = true;
        let summary = model.summary();
        assert_eq!(summary.view(1)["weeklyRemaining"], 300);
        assert_eq!(summary.view(1)["fiveHourRemaining"], 629);
        assert_eq!(summary.view(10)["weeklyRemaining"], 0);
        assert_eq!(summary.view(10)["fiveHourRemaining"], 629);
        assert_eq!(summary.view(20)["fiveHourRemaining"], Value::Null);
        assert_eq!(summary.view(30)["weeklyRemaining"], Value::Null);
        Ok(())
    }

    #[test]
    fn demo_routes_validate_revision_and_restore_only_selected_paths() -> Result<()> {
        let mut m = Model::new(true)?;
        let view = m.view();
        assert!(!view.to_string().contains("alex@example"));
        assert!(!m.summary().view(0).to_string().contains("Projects"));
        assert!(act(&mut m, "quit", json!({})).is_err());
        assert!(act(&mut m, "originalField", json!({})).is_err());
        let path = view["sources"][0]["rows"][0]["path"].clone();
        let after = act(&mut m, "restore", json!({"index":0,"selected":[path]}))?;
        assert_eq!(after["roots"].as_array().unwrap().len(), 3);
        assert!(
            m.request(
                "undo",
                json!({"revision":view["revision"]}),
                &Run::new("undo")
            )
            .is_err()
        );
        let undo = act(&mut m, "undo", json!({"id":after["history"][0]["id"]}))?;
        assert_eq!(undo["roots"], view["roots"]);
        let saved = act(&mut m, "snapshot", json!({"name":"隔离测试"}))?;
        assert_eq!(saved["sources"][0]["title"], "快照 · 隔离测试");
        Ok(())
    }
}
