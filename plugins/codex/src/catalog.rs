use crate::{
    platform::{self, Profile, private_dir},
    processes,
    recovery::{self, Record},
    state::{self, Mirror, Roots},
    workspace::{self, AccountInfo},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub version: u8,
    pub id: String,
    pub name: String,
    pub owner: String,
    pub created: String,
    pub roots: Roots,
}
impl Snapshot {
    fn load(path: &Path, id: &str) -> Result<Self> {
        let s = if id == "legacy" {
            let data: serde_json::Value = platform::read(path)?;
            ensure!(data["version"] == 1, "旧版快照版本不支持");
            Self {
                version: 2,
                id: id.into(),
                name: "旧版快照".into(),
                owner: data["sourceOwner"].as_str().context("缺少来源账号")?.into(),
                created: data["capturedAt"].as_str().context("缺少快照日期")?.into(),
                roots: serde_json::from_value(data["keys"][state::ROOTS].clone())
                    .context("目录列表无效")?,
            }
        } else {
            platform::read(path)?
        };
        ensure!(
            s.id == id && s.version == 2 && state::valid_owner(&s.owner) && !s.roots.is_empty(),
            "快照无效或版本不支持"
        );
        state::validate(&s.roots)?;
        Ok(s)
    }
}
pub fn save_snapshot(p: &Profile, preview: &Mirror, name: &str) -> Result<()> {
    let _lock = p.lock()?;
    let live = state::load(p)?;
    ensure!(&live == preview, "状态已变化，请刷新后重新保存");
    let roots = live.current().unwrap_or_default();
    ensure!(!roots.is_empty(), "当前账号没有可保存的工作区");
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control),
        "请输入 1 到 80 字的快照名"
    );
    let dir = p.vault.join("snapshots");
    private_dir(&dir)?;
    let id = platform::new_id();
    let dest = dir.join(format!("{id}.json"));
    ensure!(!dest.try_exists()?, "请重新保存");
    platform::save(
        &dest,
        &Snapshot {
            version: 2,
            id,
            name: name.trim().into(),
            owner: live.owner,
            created: platform::now(),
            roots,
        },
    )
}
pub type Aliases = BTreeMap<String, String>;
#[cfg(test)]
pub fn save_aliases(p: &Profile, names: &Aliases) -> Result<()> {
    let _lock = p.lock()?;
    ensure!(
        names.iter().all(|(id, label)| state::valid_owner(id)
            && label.chars().count() <= 24
            && !label.chars().any(char::is_control)),
        "每个账号别名最多 24 字"
    );
    platform::save(&p.vault.join("aliases.json"), names)
}

pub fn set_alias_locked(p: &Profile, owner: &str, name: &str) -> Result<()> {
    ensure!(
        name.chars().count() <= 24 && !name.chars().any(char::is_control),
        "备注无效"
    );
    let path = p.vault.join("aliases.json");
    let mut names: Aliases = if path.try_exists()? {
        platform::read(&path)?
    } else {
        Aliases::new()
    };
    if !name.is_empty() {
        names.insert(owner.to_owned(), name.to_owned());
        platform::save(&path, &names)?;
    } else if names.remove(owner).is_some() {
        platform::save(&path, &names)?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub owner: String,
    pub roots: Roots,
    pub snapshot: Option<Snapshot>,
}
impl Source {
    pub fn id(&self) -> &str {
        self.snapshot.as_ref().map_or(&self.owner, |s| &s.id)
    }
    pub fn check(&self, p: &Profile, live: &Mirror) -> Result<()> {
        if let Some(snap) = &self.snapshot {
            let file = if snap.id == "legacy" {
                p.legacy.clone().context("找不到旧版快照")?
            } else {
                p.vault.join("snapshots").join(format!("{}.json", snap.id))
            };
            ensure!(
                snap.owner == self.owner
                    && snap.roots == self.roots
                    && &Snapshot::load(&file, &snap.id)? == snap,
                "快照已变化，请刷新"
            );
        } else {
            ensure!(
                self.owner != live.owner && live.roots.get(&self.owner) == Some(&self.roots),
                "来源账号已变化，请刷新"
            );
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Add,
    Shared,
    Keep,
    Missing,
    NoAccess,
    Unsupported,
}
pub fn check_path(s: &str) -> Status {
    let p = Path::new(s);
    if !p.is_absolute()
        || s.starts_with("//")
        || p.components().any(|c| matches!(c, Component::ParentDir))
        || s.chars().any(char::is_control)
    {
        return Status::Unsupported;
    }
    match fs::read_dir(p) {
        Ok(_) => Status::Add,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Status::NoAccess,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Status::Missing,
        _ => Status::Unsupported,
    }
}
#[derive(Clone, Debug)]
pub struct Plan {
    pub preview: Mirror,
    pub source: Source,
    pub selected: BTreeSet<String>,
}
impl Plan {
    pub fn additions(&self) -> Result<Roots> {
        let mut seen: BTreeSet<_> = self
            .preview
            .current()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let mut out = vec![];
        for path in &self.source.roots {
            if self.selected.contains(path) && seen.insert(path.clone()) {
                ensure!(
                    check_path(path) == Status::Add,
                    "目录不再可用，请重新预览：{path}"
                );
                out.push(path.clone());
            }
        }
        ensure!(
            !out.is_empty() && out.len() == self.selected.len(),
            "选择已失效或没有新增目录"
        );
        Ok(out)
    }
}

#[derive(Default)]
pub struct Catalog {
    pub live: Option<Mirror>,
    pub conflict: Option<state::Owners>,
    pub sources: Vec<Source>,
    pub history: Vec<Record>,
    pub aliases: Aliases,
    pub errors: Vec<String>,
    pub process: Option<String>,
    pub targets: Vec<processes::Target>,
    pub warnings: Vec<String>,
    pub paths: BTreeMap<String, Status>,
    pub diagnostic: Vec<String>,
    pub accounts: Vec<AccountInfo>,
    pub cards: crate::cards::Saved,
    pub client: workspace::ClientSettings,
    pub prefs: crate::cards::Preferences,
    pub logins: crate::logins::Index,
    pub copies: crate::logins::Copies,
    pub account_roots: BTreeMap<String, [Option<Roots>; 2]>,
}
impl Catalog {
    pub fn scan(p: &Profile) -> Self {
        let mut c = Self::default();
        if !p.demo() {
            match processes::scan() {
                Ok(targets) => {
                    c.process = processes::check(&targets).err().map(|e| e.to_string());
                    c.targets = targets;
                }
                Err(e) => c.process = Some(format!("无法检查进程 · {e:#}")),
            }
        }
        c.read_state(p);
        match workspace::ClientSettings::load(p) {
            Ok(settings) => c.client = settings,
            Err(_) => c.warnings.push("无法读取客户端设置，请恢复默认".into()),
        }
        match crate::logins::index(p) {
            Ok(index) => {
                c.copies = crate::logins::copies(p, &index);
                c.logins = index;
            }
            Err(_) => c.warnings.push("无法读取已保存的登录索引".into()),
        }
        match crate::cards::preferences(p) {
            Ok(prefs) => c.prefs = prefs,
            Err(_) => c.warnings.push("无法读取卡片分组及隐藏设置".into()),
        }
        match crate::cards::read(p) {
            Ok(cards) => c.cards = cards,
            Err(_) => c.warnings.push("无法读取本机账号卡片缓存".into()),
        }
        if let Err(e) = c.read_sources(p) {
            c.warnings.push(format!("快照列表无法载入：{e:#}"));
        }
        match recovery::history(p) {
            Ok(rows) => c.history = rows,
            Err(e) => c.errors.push(format!("无法校验操作记录：{e:#}")),
        }
        if p.demo() {
            c.aliases.insert(platform::hash(b"personal"), "个人".into());
            c.aliases.insert(platform::hash(b"work"), "工作".into());
        }
        let alias = p.vault.join("aliases.json");
        if alias.exists() {
            match platform::read::<Aliases>(&alias) {
                Ok(names) => c.aliases = names,
                Err(e) => c.warnings.push(format!("别名无法载入：{e}")),
            }
        }
        for path in c.sources.iter().flat_map(|s| &s.roots) {
            c.paths
                .entry(path.clone())
                .or_insert_with(|| check_path(path));
        }
        c
    }
    fn read_state(&mut self, p: &Profile) {
        let j = platform::read(&p.json()).and_then(|doc| state::json(&doc));
        let d = state::open(&p.db(), false).and_then(|db| state::database(&db));
        self.accounts = workspace::desktop_accounts(j.as_ref().ok(), d.as_ref().ok());
        for (i, (name, data)) in [("JSON", &j), ("SQLite", &d)].into_iter().enumerate() {
            match data {
                Err(e) => self.errors.push(format!("{name}：{e:#}")),
                Ok(m) => {
                    self.diagnostic
                        .push(format!("{name} · 当前账号 {}", state::short(&m.owner)));
                    for (owner, paths) in &m.roots {
                        if owner != state::OUT {
                            self.account_roots.entry(owner.clone()).or_default()[i] =
                                Some(paths.clone());
                        }
                        self.diagnostic.push(format!(
                            "{}  ·  {} 个目录",
                            state::short(owner),
                            paths.len()
                        ));
                    }
                }
            }
        }
        if let (Ok(j), Ok(d)) = (j, d) {
            if j.owner != d.owner {
                self.conflict = Some(state::Owners::new(&j, &d));
            }
            if let Err(e) = state::consistent(&j, &d) {
                self.errors.push(e.to_string());
                return;
            }
            self.live = Some(j);
        }
    }
    fn read_sources(&mut self, p: &Profile) -> Result<()> {
        let mut files = vec![];
        let dir = p.vault.join("snapshots");
        if dir.try_exists()? {
            for e in fs::read_dir(dir)? {
                let path = e?.path();
                if path.extension().is_some_and(|s| s == "json") {
                    let id = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    if id.bytes().all(|b| b.is_ascii_digit()) {
                        files.push((id, path));
                    } else {
                        self.warnings.push("发现无法识别的快照文件".into());
                    }
                }
            }
        }
        files.sort_by(|a, b| b.0.cmp(&a.0));
        if let Some(file) = &p.legacy
            && file.try_exists()?
        {
            files.push(("legacy".into(), file.clone()));
        }
        for (id, file) in files {
            match Snapshot::load(&file, &id) {
                Ok(s) => self.sources.push(Source {
                    owner: s.owner.clone(),
                    roots: s.roots.clone(),
                    snapshot: Some(s),
                }),
                Err(e) => self.warnings.push(format!("快照 {id} 无法使用：{e:#}")),
            }
        }
        if let Some(live) = &self.live {
            for (owner, roots) in &live.roots {
                if owner != &live.owner && !roots.is_empty() {
                    self.sources.push(Source {
                        owner: owner.clone(),
                        roots: roots.clone(),
                        snapshot: None,
                    });
                }
            }
        }
        Ok(())
    }
    pub fn name(&self, id: &str) -> String {
        if let Some(s) = self.aliases.get(id).filter(|s| !s.trim().is_empty()) {
            format!("{} · {}", s.trim(), state::short(id))
        } else {
            state::short(id)
        }
    }
    pub fn title(&self, s: &Source) -> String {
        if let Some(snap) = &s.snapshot {
            format!("快照 · {}", snap.name)
        } else {
            self.name(&s.owner)
        }
    }
    pub fn pending(&self) -> Option<&Record> {
        self.history.iter().find(|r| r.pending())
    }
    pub fn can_write(&self) -> bool {
        self.errors.is_empty()
            && self.process.is_none()
            && self.pending().is_none()
            && self.live.as_ref().is_some_and(|l| l.owner != state::OUT)
    }
    pub fn rows(&self, source: Option<&Source>) -> Vec<(String, Status)> {
        let current = self
            .live
            .as_ref()
            .and_then(Mirror::current)
            .unwrap_or_default();
        let mut seen = BTreeSet::new();
        let mut out = vec![];
        for path in source.into_iter().flat_map(|s| &s.roots) {
            if seen.insert(path.clone()) {
                let status = if current.contains(path) {
                    Status::Shared
                } else {
                    self.paths.get(path).copied().unwrap_or(Status::Unsupported)
                };
                out.push((path.clone(), status));
            }
        }
        for path in current {
            if seen.insert(path.clone()) {
                out.push((path, Status::Keep));
            }
        }
        out
    }
    pub fn plan(&self, index: usize, selected: BTreeSet<String>) -> Result<Plan> {
        if !self.can_write() {
            bail!("请先解决状态或进程问题");
        }
        Ok(Plan {
            source: self.sources.get(index).context("请选择来源")?.clone(),
            preview: self.live.clone().context("请刷新账号")?,
            selected,
        })
    }
}
