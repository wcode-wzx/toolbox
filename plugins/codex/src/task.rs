use crate::progress::{Progress, Step};
use crate::{
    auth, cards,
    catalog::{self, Catalog, Plan},
    logins,
    platform::{self, Profile},
    processes,
    recovery::{self, Record},
    state::{self, Mirror},
    workspace::{self, WorkspaceRegistry},
};
use anyhow::{Context, Result};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[derive(Clone)]
pub(crate) enum Task {
    Refresh,
    Quit(Vec<processes::Target>),
    Switch(Profile),
    SelectWorkspace(workspace::WorkspaceEntry),
    LaunchClient(workspace::WorkspaceEntry),
    LoginWorkspace(workspace::WorkspaceEntry),
    ExportLogin(String, PathBuf, bool),
    AddAccount(Option<String>),
    SaveLogin(String),
    SwitchLogin(String, Option<String>, Vec<processes::Target>),
    Client(workspace::ClientSettings),
    EditCard(String, String, cards::Preference),
    Unhide(String),
    ForgetLogin(String),
    DeleteCard(String),
    DeleteAccount(String),
    LogoutWorkspace(workspace::WorkspaceEntry),
    Save(Mirror, String),
    RegisterWorkspace(String),
    Restore(Plan),
    Undo(Record),
    Repair(Record),
    FixOwner(state::Owners, String),
}
fn switch_and_launch(
    progress: &Progress,
    settings: &workspace::ClientSettings,
    target: &str,
    confirmed: &[processes::Target],
    quit: impl FnOnce(&[processes::Target]) -> Result<()>,
    switch: impl FnOnce() -> Result<bool>,
    launch: impl FnOnce(bool) -> Result<()>,
) -> Result<String> {
    if !confirmed.is_empty() {
        anyhow::ensure!(settings.offer_quit, "请手动退出客户端再试");
        progress.enter(Step::Stop)?;
        quit(confirmed)?;
    }
    progress.enter(Step::Switch)?;
    let synced = switch()?;
    let status = if synced {
        "JSON 与本机 SQLite 的当前账号已同步"
    } else {
        "尚无桌面状态，已跳过同步"
    };
    let mut msg = format!("已切换至 {}，{status}。", state::short(target));
    if settings.auto_start {
        progress.enter(Step::Start)?;
        launch(synced).with_context(|| format!("{msg}客户端未启动，请核对当前账号和启动路径"))?;
        msg.push_str("已请求启动桌面客户端。");
    }
    Ok(msg)
}

impl Task {
    pub fn perform(
        self,
        p: &mut Profile,
        control: &auth::Control,
        progress: &Progress,
    ) -> Result<String> {
        if p.demo()
            && !matches!(
                self,
                Self::Refresh
                    | Self::Switch(_)
                    | Self::Save(..)
                    | Self::EditCard(..)
                    | Self::Restore(_)
                    | Self::Undo(_)
                    | Self::Repair(_)
            )
        {
            anyhow::bail!("示例模式不操作真实工作区或进程");
        }
        match self {
            Self::Quit(targets) => processes::quit(&targets),
            Self::Refresh => Ok(String::new()),
            Self::Switch(profile) => {
                *p = profile;
                Ok(String::new())
            }
            Self::SelectWorkspace(entry) => {
                let mut registry = WorkspaceRegistry::load()?;
                anyhow::ensure!(
                    registry.entry(&entry.id) == Some(&entry),
                    "登记项已变化，请刷新"
                );
                workspace::ensure_paths(&entry.codex_home, &entry.sqlite_home)?;
                let profile = Profile::local_with_sqlite(
                    Some(entry.codex_home.clone()),
                    Some(entry.sqlite_home.clone()),
                )?;
                workspace::prepare_sqlite(&profile)?;
                registry.touch(&entry.id)?;
                *p = profile;
                Ok(format!("已载入工作区 {}。", entry.name))
            }
            Self::Client(settings) => {
                settings.save(p)?;
                Ok("当前工作区的客户端设置已保存。".into())
            }
            Self::LaunchClient(entry) => {
                let target =
                    Profile::local_with_sqlite(Some(entry.codex_home), Some(entry.sqlite_home))?;
                let _lock = target.write_lock()?;
                let catalog = Catalog::scan(&target);
                anyhow::ensure!(
                    catalog.conflict.is_none(),
                    "目标工作区的当前账号不一致，请载入该工作区并修复账号。"
                );
                anyhow::ensure!(catalog.pending().is_none(), "请先回滚未完成的操作");
                workspace::launch_client(&target, &workspace::ClientSettings::load(&target)?)?;
                Ok(format!("已请求启动 {} 的桌面客户端。", entry.name))
            }
            Self::LoginWorkspace(entry) => {
                {
                    let _lock = p.write_lock()?;
                    p.check_process()?;
                    anyhow::ensure!(
                        auth::inventory(p)?.sessions.is_empty(),
                        "已有登录，请使用「添加账号」或卡片上的「一键切换」"
                    );
                    auth::login(p, control)?;
                }
                let list = auth::inventory(p)?;
                let owner = list
                    .desktop_owner
                    .as_deref()
                    .context("登录成功但无法确认当前账号")?;
                logins::save(p, owner)
                    .context("登录成功，但自动保存账号失败，请检查本机私有登录库")?;
                Ok(format!(
                    "「{}」已登录并自动保存。下次可直接在账号卡片切换。",
                    entry.name
                ))
            }
            Self::AddAccount(owner) => {
                logins::add(p, control, owner.as_deref())?;
                Ok("已保存到本机私有登录库，点击该卡片的「一键切换」即可使用。".into())
            }
            Self::SaveLogin(owner) => {
                logins::save(p, &owner)?;
                Ok("当前登录已保存到本机私有登录库。".into())
            }
            Self::ExportLogin(owner, destination, sub2api) => {
                logins::export(p, &owner, sub2api, &destination)?;
                Ok(format!(
                    "已导出{}到 {}。该文件包含登录凭据，请妥善保管。",
                    if sub2api {
                        "Sub2API JSON"
                    } else {
                        "账号 JSON"
                    },
                    destination.display()
                ))
            }
            Self::SwitchLogin(target, previous, confirmed) => {
                logins::preflight(p, &target)?;
                progress.enter(Step::Client)?;
                let settings = workspace::ClientSettings::load(p)?;
                if settings.auto_start {
                    settings.binary()?;
                }
                let live = processes::scan()?;
                anyhow::ensure!(
                    live.iter()
                        .filter(|t| t.desktop())
                        .all(|t| confirmed.contains(t)),
                    "桌面进程已变化，请刷新并重新确认"
                );
                let mut message = switch_and_launch(
                    progress,
                    &settings,
                    &target,
                    &confirmed,
                    processes::quit_desktop,
                    || logins::switch(p, &target, previous.as_deref()),
                    |synced| {
                        let _lock = p.write_lock()?;
                        recovery::ready(p)?;
                        anyhow::ensure!(
                            auth::inventory(p)?.desktop_owner.as_deref() == Some(target.as_str()),
                            "登录已变化，请刷新"
                        );
                        if synced {
                            let j = state::json(&platform::read(&p.json())?)?;
                            let d = state::database(&state::open(&p.db(), false)?)?;
                            anyhow::ensure!(
                                j.owner == target && d.owner == target,
                                "桌面账号已变化，请刷新"
                            );
                        }
                        workspace::launch_client(p, &settings)
                    },
                )?;
                if settings.auto_start {
                    progress.enter(Step::Verify)?;
                    let start = Instant::now();
                    loop {
                        if processes::scan()
                            .context("已切换，无法检查客户端进程")?
                            .iter()
                            .any(processes::Target::desktop)
                        {
                            break;
                        }
                        anyhow::ensure!(
                            start.elapsed() < Duration::from_secs(8),
                            "已切换，8 秒内未检测到桌面进程。请核对启动路径。"
                        );
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    message.push_str("已检测到桌面进程。");
                }
                progress.enter(Step::Refresh)?;
                Ok(message)
            }
            Self::EditCard(id, name, pref) => {
                anyhow::ensure!(
                    name.chars().count() <= 24 && !name.chars().any(char::is_control),
                    "备注最多 24 字"
                );
                anyhow::ensure!(
                    pref.group.chars().count() <= 48 && pref.tags.chars().count() <= 160,
                    "分组或标签过长"
                );
                let _lock = p.lock()?;
                cards::change(p, &id, |v| {
                    v.group = pref.group;
                    v.tags = pref.tags;
                    v.pinned = pref.pinned;
                })?;
                catalog::set_alias_locked(p, &id, &name)?;
                Ok("备注、分组和标签已保存。".into())
            }
            Self::Unhide(id) => {
                let _lock = p.lock()?;
                cards::change(p, &id, |v| {
                    v.hidden = false;
                    v.manual = false;
                })?;
                Ok("已取消隐藏。仅显示仍有记录的账号，已清除的数据无法恢复。".into())
            }
            Self::ForgetLogin(owner) => {
                logins::forget(p, &owner)?;
                Ok("已移除本机保存的登录，保留当前会话和工作区记录。".into())
            }
            Self::DeleteCard(owner) => {
                logins::delete(p, &owner, false)?;
                Ok("已移除本机卡片缓存、备注和保存的登录。桌面端历史记录仍会保留。".into())
            }
            Self::DeleteAccount(owner) => {
                logins::delete(p, &owner, true)?;
                Ok("已清除账号的 JSON、SQLite、卡片和保存登录。此操作没有创建备份。".into())
            }
            Self::LogoutWorkspace(entry) => {
                logins::logout(p, &entry)?;
                Ok(format!("已退出工作区 {} 的 Codex 登录。", entry.name))
            }
            Self::Save(live, name) => {
                catalog::save_snapshot(p, &live, &name)?;
                Ok("快照已保存在本机。".into())
            }
            Self::RegisterWorkspace(name) => {
                workspace::ensure_paths(&p.home, &p.sqlite_home)?;
                let copied = workspace::prepare_sqlite(p)?;
                let mut registry = WorkspaceRegistry::load()?;
                let id = registry.register(&name, &p.home, &p.sqlite_home)?;
                Ok(if copied {
                    format!("共享工作区已登记（{id}），已初始化本机 SQLite。")
                } else {
                    format!("共享工作区已登记（{id}）。")
                })
            }
            Self::Restore(plan) => {
                recovery::restore(p, &plan)?;
                if p.demo() {
                    Ok("示例数据已恢复。可在操作历史中撤销。".into())
                } else {
                    Ok("两份状态均已校验，请重新打开 Codex 核对侧栏。".into())
                }
            }
            Self::Undo(r) => {
                recovery::undo(p, &r)?;
                Ok("已撤销本次新增的工作区入口，项目文件保持原样。".into())
            }
            Self::FixOwner(previous, target) => {
                recovery::fix_owner(p, &previous, &target)?;
                let note = if state::load(p).is_ok() {
                    "两份状态已校验。"
                } else {
                    "目录状态仍需核对，恢复写入保持暂停。"
                };
                Ok(format!(
                    "已修复当前账号 {}。{note}备份见「操作历史」。",
                    state::short(&target)
                ))
            }
            Self::Repair(r) => {
                recovery::repair(p, &r)?;
                Ok("已回滚未完成的操作并校验两份状态。".into())
            }
        }
    }
}
