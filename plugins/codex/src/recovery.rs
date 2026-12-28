// A durable intent spans the JSON replacement and the independent SQLite commit.
// On interruption we compensate only the target key, never copy a live database.
mod owner;
use crate::{
    catalog::Plan,
    platform::{self, DB, JSON, Profile},
    state::{self, Fields, Mirror, Roots},
};
use anyhow::{Context, Result, bail, ensure};
pub(crate) use owner::{delete_owner, fix_owner, sync_owner};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::Path,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Phase {
    Prepared,
    JsonWritten,
    Complete,
    RolledBack,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    pub version: u8,
    pub id: String,
    pub created: String,
    pub home: std::path::PathBuf,
    pub owner: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_fix: Option<OwnerFix>,
    pub source: String,
    pub undo_of: Option<String>,
    pub before: Option<Roots>,
    pub after: Option<Roots>,
    json_hash: String,
    db_hash: String,
    pub phase: Phase,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OwnerFix {
    #[serde(default)]
    verified_switch: bool,
    pub previous: state::Owners,
    sqlite_home: std::path::PathBuf,
}

impl Record {
    fn new(p: &Profile, owner: String, source: String) -> Self {
        Self {
            version: 1,
            id: platform::new_id(),
            created: platform::now(),
            home: p.home.clone(),
            owner,
            source,
            owner_fix: None,
            before: None,
            after: None,
            undo_of: None,
            phase: Phase::Prepared,
            json_hash: String::new(),
            db_hash: String::new(),
        }
    }
    pub fn pending(&self) -> bool {
        matches!(self.phase, Phase::Prepared | Phase::JsonWritten)
    }
    pub fn diff(&self) -> Roots {
        let (small, big) = if self.undo_of.is_some() {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        big.as_deref()
            .unwrap_or_default()
            .iter()
            .skip(small.as_ref().map_or(0, Vec::len))
            .cloned()
            .collect()
    }
    fn validate(&self, p: &Profile, id: &str) -> Result<()> {
        ensure!(
            self.version == if self.owner_fix.is_some() { 2 } else { 1 }
                && self.id == id
                && self.home == p.home
                && state::valid_owner(&self.owner)
                && self.owner != state::OUT,
            "记录不属于当前目录或版本不支持"
        );
        if let Some(fix) = &self.owner_fix {
            ensure!(
                fix.sqlite_home == p.sqlite_home
                    && state::valid_owner(&fix.previous.json)
                    && state::valid_owner(&fix.previous.sqlite)
                    && self.before.is_none()
                    && self.after.is_none()
                    && self.undo_of.is_none(),
                "账号修复记录无效或 SQLite 路径已变化"
            );
            return Ok(());
        }
        let (sm, bg) = if self.undo_of.is_some() {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        let old = sm.as_deref().unwrap_or_default();
        let new = bg.as_ref().context("记录缺少目录")?;
        ensure!(
            new.len() > old.len() && new.starts_with(old),
            "记录不是追加或撤销操作"
        );
        state::validate(new)
    }
    fn persist(&self, dir: &Path) -> Result<()> {
        platform::save(&dir.join("manifest.json"), self)
    }
    fn verify_backup(&self, dir: &Path) -> Result<()> {
        for (file, digest) in [(JSON, &self.json_hash), (DB, &self.db_hash)] {
            let path = dir.join(file);
            platform::regular(&path)?;
            ensure!(
                platform::hash(&fs::read(&path)?) == *digest,
                "备份内容不完整：{file}"
            );
        }
        let (j, d) = state::pair(dir)?;
        if let Some(fix) = &self.owner_fix {
            ensure!(
                state::Owners::new(&j, &d) == fix.previous,
                "备份的账号标记与清单不符"
            );
            return Ok(());
        }
        state::consistent(&j, &d)?;
        ensure!(
            j.owner == self.owner && j.current() == self.before,
            "备份与操作清单不符"
        );
        Ok(())
    }
}

pub fn history(p: &Profile) -> Result<Vec<Record>> {
    let dir = p.vault.join("backups");
    let mut records = vec![];
    if !dir.try_exists()? {
        return Ok(records);
    }
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let id = entry.file_name().to_string_lossy().into_owned();
        if id.starts_with('.') {
            continue;
        }
        // Legacy account deletion backups have no manifest. Reading history
        // must never remove user files.
        if entry.file_type()?.is_dir()
            && id.strip_prefix("delete-").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
            })
        {
            continue;
        }
        ensure!(
            entry.file_type()?.is_dir() && id.bytes().all(|b| b.is_ascii_digit()),
            "备份目录异常：{id}"
        );
        let rec: Record = platform::read(&entry.path().join("manifest.json"))
            .with_context(|| format!("记录 {id} 不完整"))?;
        rec.validate(p, &id)?;
        records.push(rec);
    }
    records.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(records)
}

pub fn undoable(records: &[Record], event: &Record) -> bool {
    event.owner_fix.is_none()
        && event.undo_of.is_none()
        && event.phase == Phase::Complete
        && !records
            .iter()
            .any(|r| r.phase == Phase::Complete && r.undo_of.as_ref() == Some(&event.id))
        && !records.iter().take_while(|r| r.id != event.id).any(|r| {
            r.phase == Phase::Complete
                && r.owner_fix.is_none()
                && r.owner == event.owner
                && r.undo_of.is_none()
                && !records
                    .iter()
                    .any(|u| u.phase == Phase::Complete && u.undo_of.as_ref() == Some(&r.id))
        })
}

fn start(p: &Profile) -> Result<((File, File), Vec<Record>)> {
    let lock = p.write_lock()?;
    Ok((lock, ready(p)?))
}

pub(crate) fn ready(p: &Profile) -> Result<Vec<Record>> {
    p.check_process()?;
    let records = history(p)?;
    ensure!(
        !records.iter().any(Record::pending),
        "请先在操作历史中处理未完成的写入"
    );
    Ok(records)
}
pub fn restore(p: &Profile, plan: &Plan) -> Result<()> {
    let (_lock, _history) = start(p)?;
    let current = state::load(p)?;
    ensure!(
        current == plan.preview,
        "预览后账号或列表发生变化，请重新确认"
    );
    plan.source.check(p, &current)?;
    let mut after = current.current().unwrap_or_default();
    after.extend(plan.additions()?);
    let source = plan
        .source
        .snapshot
        .as_ref()
        .map(|s| format!("快照 · {}", s.name))
        .unwrap_or_else(|| format!("账号 {}", state::short(&plan.source.owner)));
    apply(p, current, Some(after), source, None)
}
pub fn undo(p: &Profile, preview: &Record) -> Result<()> {
    let (_lock, records) = start(p)?;
    let record = records
        .iter()
        .find(|r| *r == preview)
        .context("操作记录已变化，请刷新")?;
    ensure!(
        undoable(&records, record),
        "只能撤销该账号最近一次尚未撤销的恢复"
    );
    record.verify_backup(&p.vault.join("backups").join(&record.id))?;
    let current = state::load(p)?;
    ensure!(
        current.owner == record.owner && current.current() == record.after,
        "账号或目录列表已变化，无法安全撤销"
    );
    apply(
        p,
        current,
        record.before.clone(),
        format!("撤销 {}", record.created),
        Some(record.id.clone()),
    )
}
pub fn repair(p: &Profile, preview: &Record) -> Result<()> {
    let _lock = p.write_lock()?;
    p.check_process()?;
    let mut r = history(p)?
        .into_iter()
        .find(|r| r == preview && r.pending())
        .context("记录状态已改变")?;
    let dir = p.vault.join("backups").join(&r.id);
    if r.owner_fix.is_some() {
        return owner::rollback(p, &mut r, &dir);
    }
    compensate(p, &mut r, &dir)
}

fn backup(
    p: &Profile,
    live: &Mirror,
    after: Option<Roots>,
    source: String,
    undo_of: Option<String>,
) -> Result<Record> {
    ensure!(live.owner != state::OUT, "未登录或 API 模式下禁止写入");
    let mut rec = Record::new(p, live.owner.clone(), source);
    rec.before = live.current();
    rec.after = after;
    rec.undo_of = undo_of;
    store_backup(p, rec, Some(live))
}

fn store_backup(p: &Profile, mut rec: Record, live: Option<&Mirror>) -> Result<Record> {
    let parent = p.vault.join("backups");
    platform::private_dir(&parent)?;
    let temp = tempfile::Builder::new()
        .prefix(".preparing-")
        .tempdir_in(&parent)?;
    let dir = temp.path();
    platform::private_dir(dir)?;
    platform::regular(&p.json())?;
    let bytes = fs::read(p.json())?;
    platform::atomic(&dir.join(JSON), &bytes)?;
    let db = state::open(&p.db(), false)?;
    let db_copy = dir.join(DB);
    platform::atomic(&db_copy, &[])?;
    db.backup(rusqlite::MAIN_DB, &db_copy, None)?;
    let copy = state::open(&db_copy, true)?;
    copy.pragma_update(None, "journal_mode", "DELETE")?;
    ensure!(
        copy.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? == "ok",
        "SQLite 备份损坏"
    );
    drop(copy);
    File::open(&db_copy)?.sync_all()?;
    rec.json_hash = platform::hash(&bytes);
    rec.db_hash = platform::hash(&fs::read(db_copy)?);
    rec.validate(p, &rec.id)?;
    rec.verify_backup(dir)?;
    if let Some(live) = live {
        ensure!(&state::pair(dir)?.0 == live, "备份期间状态已变化");
    }
    rec.persist(dir)?;
    let dest = parent.join(&rec.id);
    ensure!(!dest.try_exists()?, "操作 ID 冲突，请重试");
    fs::rename(dir, &dest)?;
    File::open(parent)?.sync_all()?;
    Ok(rec)
}

// Fingerprint the non-target rows without retaining unrelated values in the UI or logs.
fn other_rows(db: &Connection, owner: &str) -> Result<Vec<u8>> {
    fingerprint_except(db, &state::key(owner))
}
fn fingerprint_except(db: &Connection, excluded: &str) -> Result<Vec<u8>> {
    use sha2::{Digest, Sha256};
    let mut q=db.prepare("SELECT scope,key,value FROM settings WHERE NOT (scope='global' AND key=?1) ORDER BY scope,key")?;
    let mut rows = q.query([excluded])?;
    let mut hash = Sha256::new();
    while let Some(r) = rows.next()? {
        for col in 0..3 {
            let bytes = r.get_ref(col)?.as_bytes()?;
            hash.update((bytes.len() as u64).to_be_bytes());
            hash.update(bytes);
        }
    }
    Ok(hash.finalize().to_vec())
}
fn check_target(m: &Mirror, owner: &str, value: &Option<Roots>) -> Result<()> {
    ensure!(
        m.owner == owner && &m.current() == value,
        "目标账号或目录与预期不符"
    );
    Ok(())
}
fn verify_live(
    p: &Profile,
    doc: &Fields,
    unrelated: &[u8],
    owner: &str,
    expected: &Option<Roots>,
) -> Result<()> {
    let back: Fields = platform::read(&p.json())?;
    ensure!(back == *doc, "JSON 回读不一致");
    check_target(&state::json(&back)?, owner, expected)?;
    let db = state::open(&p.db(), false)?;
    check_target(&state::database(&db)?, owner, expected)?;
    ensure!(
        other_rows(&db, owner)? == unrelated,
        "SQLite 其他设置已变化"
    );
    Ok(())
}
fn apply(
    p: &Profile,
    live: Mirror,
    after: Option<Roots>,
    source: String,
    undo_of: Option<String>,
) -> Result<()> {
    let mut r = backup(p, &live, after, source, undo_of)?;
    let dir = p.vault.join("backups").join(&r.id);
    let mut replacing_json = false;
    let result = (|| -> Result<()> {
        p.check_process()?;
        let mut db = state::open(&p.db(), true)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut doc: Fields = platform::read(&p.json())?;
        ensure!(
            state::json(&doc)? == live && state::database(&tx)? == live,
            "准备写入期间状态已变化"
        );
        let unrelated = other_rows(&tx, &r.owner)?;
        ensure!(
            unrelated == other_rows(&state::open(&dir.join(DB), false)?, &r.owner)?,
            "备份后数据库发生变化"
        );
        state::put_db(&tx, &r.owner, &r.after)?;
        check_target(&state::database(&tx)?, &r.owner, &r.after)?;
        ensure!(
            other_rows(&tx, &r.owner)? == unrelated,
            "SQLite 写入影响了其他设置，已停止"
        );
        state::put_json(&mut doc, &r.owner, &r.after);
        ensure!(
            platform::hash(&fs::read(p.json())?) == r.json_hash,
            "备份后 JSON 已变化"
        );
        let encoded = serde_json::to_vec(&doc)?;
        replacing_json = true;
        platform::atomic(&p.json(), &encoded)?;
        r.phase = Phase::JsonWritten;
        r.persist(&dir)?;
        tx.commit()?;
        verify_live(p, &doc, &unrelated, &r.owner, &r.after)?;
        r.phase = Phase::Complete;
        r.persist(&dir)?;
        Ok(())
    })();
    if let Err(e) = result {
        // The transaction was dropped before commit. Until the first rename
        // attempt, anything new on disk belongs to another writer.
        if !replacing_json {
            r.phase = Phase::RolledBack;
            r.persist(&dir)?;
            bail!("写入已停止，事务已回滚：{e:#}");
        }
        if let Err(undo) = compensate(p, &mut r, &dir) {
            bail!("写入未完成：{e:#}。自动回滚暂停：{undo:#}。请检查操作历史。");
        }
        bail!("写入失败，已核对回滚结果：{e:#}");
    }
    Ok(())
}

fn compensate(p: &Profile, r: &mut Record, dir: &Path) -> Result<()> {
    r.verify_backup(dir)?;
    p.check_process()?;
    let mut db = state::open(&p.db(), true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let raw = fs::read(p.json())?;
    let mut doc: Fields = platform::read(&p.json())?;
    let j = state::json(&doc)?;
    let d = state::database(&tx)?;
    for m in [&j, &d] {
        ensure!(
            m.owner == r.owner && (m.current() == r.before || m.current() == r.after),
            "账号或目标值已被外部修改，保留现场"
        );
    }
    let other = other_rows(&tx, &r.owner)?;
    if d.current() != r.before {
        state::put_db(&tx, &r.owner, &r.before)?;
    }
    check_target(&state::database(&tx)?, &r.owner, &r.before)?;
    ensure!(other_rows(&tx, &r.owner)? == other, "撤销会影响其他设置");
    if j.current() != r.before {
        state::put_json(&mut doc, &r.owner, &r.before);
        ensure!(fs::read(p.json())? == raw, "回滚期间状态已变化");
        platform::atomic(&p.json(), &serde_json::to_vec(&doc)?)?;
    }
    tx.commit()?;
    verify_live(p, &doc, &other, &r.owner, &r.before)?;
    r.phase = Phase::RolledBack;
    r.persist(dir)
}
#[cfg(test)]
mod fault_tests {
    use super::*;
    #[test]
    fn recover_partial_and_committed_but_unverified() {
        for committed in [false, true] {
            let p = Profile::example().unwrap();
            let orig = state::load(&p).unwrap();
            let mut after = orig.current().unwrap();
            after.push("/recovery-test".into());
            let r = backup(&p, &orig, Some(after), "test".into(), None).unwrap();
            let mut doc: Fields = platform::read(&p.json()).unwrap();
            state::put_json(&mut doc, &r.owner, &r.after);
            platform::save(&p.json(), &doc).unwrap();
            if committed {
                state::put_db(&state::open(&p.db(), true).unwrap(), &r.owner, &r.after).unwrap();
            }
            assert!(start(&p).is_err());
            repair(&p, &r).unwrap();
            assert_eq!(state::load(&p).unwrap(), orig);
            assert_eq!(history(&p).unwrap()[0].phase, Phase::RolledBack);
        }
    }
}
