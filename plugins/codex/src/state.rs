use crate::platform::{self, Profile, regular};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fs, path::Path, time::Duration};

pub const OWNER: &str = "electron-renderer-content-owner";
pub const ROOTS: &str = "electron-saved-workspace-roots";
pub const OUT: &str = "signed-out";
const PREFIX: &str = "electron-owner-value:electron-saved-workspace-roots:";
pub type Roots = Vec<String>;
pub type Fields = Map<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Owners {
    pub json: String,
    pub sqlite: String,
}
impl Owners {
    pub fn new(json: &Mirror, sqlite: &Mirror) -> Self {
        Self {
            json: json.owner.clone(),
            sqlite: sqlite.owner.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mirror {
    pub owner: String,
    pub roots: BTreeMap<String, Roots>,
}
impl Mirror {
    pub fn current(&self) -> Option<Roots> {
        self.roots.get(&self.owner).cloned()
    }
    fn parse(doc: &Fields) -> Result<Self> {
        let owner = doc
            .get(OWNER)
            .and_then(Value::as_str)
            .context("缺少当前账号标识")?;
        ensure!(valid_owner(owner), "当前账号标识格式不受支持");
        let mut roots = BTreeMap::new();
        for (k, v) in doc {
            if let Some(id) = k.strip_prefix(PREFIX) {
                ensure!(valid_owner(id), "存在无法识别的工作区账号");
                let paths: Roots = serde_json::from_value(v.clone())
                    .with_context(|| format!("{} 的目录列表格式错误", short(id)))?;
                validate(&paths)?;
                roots.insert(id.to_owned(), paths);
            }
        }
        Ok(Self {
            owner: owner.to_owned(),
            roots,
        })
    }
}
pub fn valid_owner(id: &str) -> bool {
    id == OUT
        || (id.len() == 64
            && id
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
}
pub fn short(id: &str) -> String {
    if id == OUT {
        "未登录 / API".into()
    } else {
        format!("{}…", id.chars().take(10).collect::<String>())
    }
}
pub fn key(id: &str) -> String {
    format!("{PREFIX}{id}")
}
pub fn validate(paths: &Roots) -> Result<()> {
    ensure!(
        paths
            .iter()
            .all(|p| !p.is_empty() && !p.chars().any(char::is_control)),
        "目录含有空路径或控制字符"
    );
    Ok(())
}
pub fn open(path: &Path, write: bool) -> Result<Connection> {
    regular(path)?;
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.busy_timeout(Duration::from_secs(3))?;
    db.pragma_update(None, "trusted_schema", false)?;
    Ok(db)
}
pub fn json(doc: &Fields) -> Result<Mirror> {
    Mirror::parse(doc)
}
pub fn database(db: &Connection) -> Result<Mirror> {
    let mut schema = db.prepare("PRAGMA table_info('settings')")?;
    let columns = schema
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let expected = [("scope", 1), ("key", 2), ("value", 0)];
    ensure!(
        columns.len() == expected.len()
            && columns
                .iter()
                .zip(expected)
                .all(|((name, kind, pk), (wanted, order))| name == wanted
                    && kind.eq_ignore_ascii_case("TEXT")
                    && *pk == order),
        "暂不支持这个版本的 SQLite settings 表结构"
    );
    let mut q = db.prepare(
        "SELECT key,value FROM settings WHERE scope='global' AND (key=?1 OR key GLOB ?2)",
    )?;
    let mut rows = q.query(params![OWNER, format!("{PREFIX}*")])?;
    let mut doc = Fields::new();
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let text: String = row.get(1)?;
        let val = serde_json::from_str(&text).context("SQLite 工作区设置格式异常")?;
        ensure!(doc.insert(key, val).is_none(), "SQLite 工作区键重复");
    }
    Mirror::parse(&doc)
}
pub fn pair(home: &Path) -> Result<(Mirror, Mirror)> {
    let j = json(&platform::read(&home.join(platform::JSON))?).context("JSON 读取失败")?;
    let s = database(&open(&home.join(platform::DB), false)?).context("SQLite 读取失败")?;
    Ok((j, s))
}
pub fn consistent(j: &Mirror, s: &Mirror) -> Result<()> {
    ensure!(
        j.owner == s.owner,
        "当前账号不一致：JSON 为 {}，SQLite 为 {}。",
        short(&j.owner),
        short(&s.owner)
    );
    for id in j.roots.keys().chain(s.roots.keys()) {
        let a = j.roots.get(id);
        let b = s.roots.get(id);
        let count =
            |r: Option<&Roots>| r.map_or("缺键".to_owned(), |v| format!("{} 项", v.len()));
        ensure!(
            a == b,
            "{} 的目录列表不一致（JSON {}，SQLite {}）。请先在 Codex 中确认状态。",
            short(id),
            count(a),
            count(b)
        );
    }
    Ok(())
}
pub fn load(p: &Profile) -> Result<Mirror> {
    let j = json(&platform::read(&p.json())?).context("JSON 读取失败")?;
    let s = database(&open(&p.db(), false)?).context("SQLite 读取失败")?;
    consistent(&j, &s)?;
    Ok(j)
}
pub fn put_json(doc: &mut Fields, id: &str, roots: &Option<Roots>) {
    if let Some(paths) = roots {
        doc.insert(key(id), serde_json::json!(paths));
    } else {
        doc.shift_remove(&key(id));
    }
}
pub fn put_db(db: &Connection, id: &str, roots: &Option<Roots>) -> Result<()> {
    let count = if let Some(paths) = roots {
        db.execute("INSERT INTO settings(scope,key,value) VALUES('global',?1,?2) ON CONFLICT(scope,key) DO UPDATE SET value=excluded.value",params![key(id),serde_json::to_string(paths)?])?
    } else {
        db.execute(
            "DELETE FROM settings WHERE scope='global' AND key=?1",
            [key(id)],
        )?
    };
    ensure!(count == 1, "SQLite 未更新目标工作区");
    Ok(())
}

pub fn seed_example(p: &Profile) -> Result<()> {
    let a = platform::hash(b"personal");
    let b = platform::hash(b"work");
    let root = p.home.parent().unwrap().join("Projects");
    for n in ["website", "api", "docs", "notes"] {
        fs::create_dir_all(root.join(n))?;
    }
    let list = |names: &[&str]| {
        names
            .iter()
            .map(|n| root.join(n).display().to_string())
            .collect::<Roots>()
    };
    let mut doc = Fields::new();
    doc.insert(OWNER.into(), Value::String(b.clone()));
    put_json(
        &mut doc,
        &a,
        &Some(list(&["website", "api", "docs", "archive"])),
    );
    put_json(&mut doc, &b, &Some(list(&["docs", "notes"])));
    platform::save(&p.json(), &doc)?;
    let db = Connection::open(p.db())?;
    db.execute_batch("CREATE TABLE settings(scope TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(scope,key)) WITHOUT ROWID;")?;
    for (k, v) in doc {
        db.execute(
            "INSERT INTO settings VALUES('global',?1,?2)",
            params![k, v.to_string()],
        )?;
    }
    Ok(())
}
