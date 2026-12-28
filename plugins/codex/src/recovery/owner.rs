// Repair only the two desktop owner markers. Each mirror keeps its own
// settings and roots, including any pre-existing differences.
use super::*;
use crate::{
    auth,
    state::{OWNER, Owners},
};

pub fn fix_owner(p: &Profile, previous: &Owners, target: &str) -> Result<()> {
    ensure!(!p.demo(), "示例模式不读取真实账号");
    fix_with(p, previous, target, || {
        auth::inventory(p)?
            .desktop_owner
            .context("无法确认当前 ChatGPT 登录及工作区，请刷新")
    })
}

/// Caller holds both workspace locks for the entire switch.
pub(crate) fn sync_owner(
    p: &Profile,
    target: &str,
    current: impl FnMut() -> Result<String>,
) -> Result<()> {
    let json = state::json(&platform::read(&p.json())?)?;
    let sqlite = state::database(&state::open(&p.db(), false)?)?;
    let previous = Owners::new(&json, &sqlite);
    if previous.json == target && previous.sqlite == target {
        return Ok(());
    }
    fix_locked(p, &previous, target, current, true)
}

/// Caller holds both locks. Never make a deletion backup. Validate all
/// changes before commit, and compensate JSON only if this write still owns it.
pub(crate) fn delete_owner(p: &Profile, owner: &str) -> Result<()> {
    ensure!(
        state::valid_owner(owner) && owner != state::OUT,
        "账号标识无效"
    );
    ready(p)?;
    if !p.json().try_exists()? && !p.db().try_exists()? {
        return Ok(());
    }
    let mut db = state::open(&p.db(), true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    platform::regular(&p.json())?;
    let original = fs::read(p.json())?;
    let mut doc: Fields = serde_json::from_slice(
        original
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(&original),
    )?;
    let mut expected = state::json(&doc)?;
    let sqlite = state::database(&tx)?;
    state::consistent(&expected, &sqlite)?;
    if !known(&expected, &sqlite, owner) {
        return Ok(());
    }
    let triggers: i64 = tx.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='settings' COLLATE NOCASE",
        [], |r| r.get(0))?;
    ensure!(triggers == 0, "settings 表存在未知触发器，已停止");
    if expected.roots.remove(owner).is_some() {
        state::put_json(&mut doc, owner, &None);
        state::put_db(&tx, owner, &None)?;
    }
    if expected.owner == owner {
        expected.owner = state::OUT.into();
        doc.insert(
            OWNER.into(),
            serde_json::Value::String(expected.owner.clone()),
        );
        let rows = tx.execute(
            "UPDATE settings SET value=?1 WHERE scope='global' AND key=?2",
            rusqlite::params![serde_json::to_string(state::OUT)?, OWNER],
        )?;
        ensure!(rows == 1, "SQLite 当前账号更新失败");
    }
    ensure!(
        state::database(&tx)? == expected && state::json(&doc)? == expected,
        "清除校验失败，已停止"
    );
    let desired = serde_json::to_vec(&doc)?;
    p.check_process()?;
    ensure!(
        fs::read(p.json())? == original,
        "JSON 已被其他程序修改，已停止"
    );
    let result = (|| -> Result<()> {
        platform::atomic(&p.json(), &desired)?;
        ensure!(fs::read(p.json())? == desired, "清除期间 JSON 已变化");
        tx.commit()?;
        Ok(())
    })();
    if let Err(error) = result {
        let live = fs::read(p.json())?;
        if live == desired {
            ensure!(
                state::database(&db)? == sqlite,
                "SQLite 提交状态已变化，请刷新核对"
            );
            platform::atomic(&p.json(), &original)
                .context("清除失败，JSON 未能恢复，请核对状态")?;
        } else {
            ensure!(
                live == original,
                "其他程序改动了 JSON，已停止回滚，请核对状态"
            );
        }
        bail!("清除失败，未提交变更。{error:#}");
    }
    // Read the selected machine's SQLite. Never undo just JSON after commit.
    ensure!(
        state::load(p).context("清除已提交，回读失败，请刷新核对")? == expected,
        "清除已提交，状态随后发生变化，请刷新核对"
    );
    Ok(())
}

fn fix_with(
    p: &Profile,
    previous: &Owners,
    target: &str,
    current: impl FnMut() -> Result<String>,
) -> Result<()> {
    let (_lock, _history) = start(p)?;
    fix_locked(p, previous, target, current, false)
}

fn fix_locked(
    p: &Profile,
    previous: &Owners,
    target: &str,
    mut current: impl FnMut() -> Result<String>,
    verified_switch: bool,
) -> Result<()> {
    ensure!(
        target != state::OUT && state::valid_owner(target),
        "登录账号无效"
    );
    ensure!(current()? == target, "登录账号已变化，请刷新");
    let j = state::json(&platform::read(&p.json())?)?;
    let d = state::database(&state::open(&p.db(), false)?)?;
    ensure!(
        &Owners::new(&j, &d) == previous,
        "当前账号标记已变化，请刷新"
    );
    ensure!(
        verified_switch || known(&j, &d, target),
        "当前登录在桌面状态中没有对应记录，请先用该账号登录桌面端"
    );
    let mut rec = Record::new(
        p,
        target.to_owned(),
        format!(
            "原 JSON {} · 原 SQLite {}",
            state::short(&previous.json),
            state::short(&previous.sqlite)
        ),
    );
    rec.version = 2;
    rec.owner_fix = Some(OwnerFix {
        verified_switch,
        previous: previous.clone(),
        sqlite_home: p.sqlite_home.clone(),
    });
    let mut rec = store_backup(p, rec, None).context("修复前备份或校验失败，未写入")?;
    let dir = p.vault.join("backups").join(&rec.id);
    let mut attempted = false;
    let result = (|| -> Result<()> {
        ensure!(current()? == target, "备份期间登录账号已变化，请刷新");
        transition(p, &mut rec, &dir, false, &mut attempted)
    })();
    if let Err(error) = result {
        if !attempted {
            rec.phase = Phase::RolledBack;
            rec.persist(&dir)?;
            bail!("已停止修复，未更改账号标记。{error:#}");
        }
        if let Err(rollback_error) = rollback(p, &mut rec, &dir) {
            bail!("修复未完成。{error:#}。回滚暂停。{rollback_error:#}。请检查操作历史");
        }
        bail!("修复失败，已回滚账号标记。{error:#}");
    }
    Ok(())
}

fn known(j: &Mirror, d: &Mirror, target: &str) -> bool {
    [j, d]
        .iter()
        .any(|m| m.owner == target || m.roots.contains_key(target))
}

pub(super) fn rollback(p: &Profile, rec: &mut Record, dir: &Path) -> Result<()> {
    let mut attempted = false;
    transition(p, rec, dir, true, &mut attempted)
}

fn transition(
    p: &Profile,
    rec: &mut Record,
    dir: &Path,
    reverse: bool,
    attempted: &mut bool,
) -> Result<()> {
    rec.verify_backup(dir)?;
    let fix = rec.owner_fix.as_ref().context("缺少账号修复记录")?;
    let before = &fix.previous;
    let (mut j, mut d) = state::pair(dir)?;
    ensure!(
        fix.verified_switch || known(&j, &d, &rec.owner),
        "无法核对备份中的账号"
    );
    let original = fs::read(dir.join(JSON))?;
    let updated = if before.json == rec.owner {
        original.clone()
    } else {
        let mut doc: Fields = platform::read(&dir.join(JSON))?;
        doc.insert(OWNER.into(), serde_json::Value::String(rec.owner.clone()));
        serde_json::to_vec(&doc)?
    };
    let expected_rows = fingerprint_except(&state::open(&dir.join(DB), false)?, OWNER)?;
    p.check_process()?;
    let mut db = state::open(&p.db(), true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    platform::regular(&p.json())?;
    let raw = fs::read(p.json())?;
    let live = state::database(&tx)?;
    ensure!(
        raw == original || (reverse && raw == updated),
        "备份后 JSON 有其他改动"
    );
    ensure!(
        live.owner == before.sqlite || (reverse && live.owner == rec.owner),
        "SQLite 账号已被其他程序修改"
    );
    ensure!(
        fingerprint_except(&tx, OWNER)? == expected_rows,
        "备份后 SQLite 有其他改动"
    );
    let desired = if reverse {
        &original
    } else {
        j.owner.clone_from(&rec.owner);
        d.owner.clone_from(&rec.owner);
        &updated
    };
    if live.owner != d.owner {
        let triggers: i64 = tx.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='settings' COLLATE NOCASE",
            [],
            |r| r.get(0),
        )?;
        ensure!(triggers == 0, "settings 表存在未知触发器，已停止");
        let rows = tx.execute(
            "UPDATE settings SET value=?1 WHERE scope='global' AND key=?2",
            rusqlite::params![serde_json::to_string(&d.owner)?, OWNER],
        )?;
        ensure!(rows == 1, "SQLite 当前账号更新失败");
    }
    ensure!(
        state::database(&tx)? == d && fingerprint_except(&tx, OWNER)? == expected_rows,
        "SQLite 写入校验失败"
    );
    ensure!(fs::read(p.json())? == raw, "写入前 JSON 已变化");
    if &raw != desired {
        *attempted = true;
        platform::atomic(&p.json(), desired)?;
        if !reverse {
            rec.phase = Phase::JsonWritten;
            rec.persist(dir)?;
        }
    }
    *attempted = true;
    tx.commit()?;
    ensure!(
        fs::read(p.json())? == *desired && state::json(&platform::read(&p.json())?)? == j,
        "JSON 回读校验失败"
    );
    ensure!(
        state::database(&db)? == d && fingerprint_except(&db, OWNER)? == expected_rows,
        "SQLite 回读校验失败"
    );
    rec.phase = if reverse {
        Phase::RolledBack
    } else {
        Phase::Complete
    };
    rec.persist(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::Catalog, workspace};
    use std::os::unix::fs::PermissionsExt;

    fn conflict() -> (Profile, Owners) {
        let p = Profile::example().unwrap();
        let db = state::open(&p.db(), true).unwrap();
        db.execute(
            "UPDATE settings SET value=?1 WHERE key=?2",
            rusqlite::params![
                serde_json::to_string(&platform::hash(b"personal")).unwrap(),
                OWNER
            ],
        )
        .unwrap();
        let owners = Catalog::scan(&p).conflict.unwrap();
        (p, owners)
    }

    #[test]
    fn delete_uses_local_sqlite_without_backup_and_keeps_projects() {
        let mut p = Profile::example().unwrap();
        let shared = state::load(&p).unwrap();
        let local = tempfile::tempdir().unwrap();
        p.sqlite_home = local.path().canonicalize().unwrap();
        workspace::prepare_sqlite(&p).unwrap();
        let _locks = p.write_lock().unwrap();
        let id = platform::hash(b"personal");
        let mut expected = shared.clone();
        let projects = expected.roots.remove(&id).unwrap();
        for _ in 0..2 {
            delete_owner(&p, &id).unwrap();
            assert_eq!(state::load(&p).unwrap(), expected);
            assert_eq!(state::pair(&p.home).unwrap().1, shared);
            assert!(std::path::Path::new(&projects[0]).is_dir());
            assert!(!p.vault.join("backups").exists());
        }
        delete_owner(&p, &shared.owner).unwrap();
        let state = state::load(&p).unwrap();
        assert!(state.roots.is_empty());
        assert_eq!(state.owner, state::OUT);
    }
    #[test]
    fn delete_aborts_before_mutating_on_conflict_or_trigger() {
        for (p, trigger) in [(conflict().0, false), (Profile::example().unwrap(), true)] {
            let _locks = p.write_lock().unwrap();
            if trigger {
                state::open(&p.db(),true).unwrap().execute_batch(
                    "CREATE TRIGGER test AFTER DELETE ON settings BEGIN DELETE FROM settings; END;"
                ).unwrap();
            }
            let raw = fs::read(p.json()).unwrap();
            let before = state::pair(&p.home).unwrap();
            assert!(delete_owner(&p, &platform::hash(b"personal")).is_err());
            assert_eq!(before, state::pair(&p.home).unwrap());
            assert_eq!(raw, fs::read(p.json()).unwrap());
            assert!(!p.vault.join("backups").exists());
        }
    }
    #[test]
    fn legacy_deletion_history_is_skipped_but_never_removed() {
        let p = Profile::example().unwrap();
        let dir = p.vault.join("backups");
        let legacy = dir.join("delete-1798010619375297000");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("keep"), "original").unwrap();
        assert!(history(&p).unwrap().is_empty());
        assert_eq!(fs::read(legacy.join("keep")).unwrap(), b"original");
        fs::create_dir(dir.join("delete-unexpected")).unwrap();
        assert!(history(&p).is_err());
    }
    #[test]
    fn two_local_vaults_cannot_write_to_one_home_together() {
        let p = Profile::example().unwrap();
        let mut second = p.clone();
        second.vault = p.vault.with_file_name("other");
        let locks = p.write_lock().unwrap();
        assert!(second.write_lock().is_err());
        drop(locks);
        assert!(second.write_lock().is_ok());
    }
    #[test]
    fn verified_switch_can_update_marker_without_creating_roots_or_duplicate_backup() {
        let p = Profile::example().unwrap();
        let id = platform::hash(b"new");
        let _locks = p.write_lock().unwrap();
        for _ in 0..2 {
            sync_owner(&p, &id, || Ok(id.clone())).unwrap();
            assert_eq!(history(&p).unwrap().len(), 1);
        }
        let state = state::load(&p).unwrap();
        assert_eq!(state.owner, id);
        assert!(!state.roots.contains_key(&id));
        delete_owner(&p, &id).unwrap();
        assert_eq!(state::load(&p).unwrap().owner, state::OUT);
        assert_eq!(history(&p).unwrap().len(), 1);
    }

    #[test]
    fn actual_account_wins_in_either_direction_and_backup_includes_wal() {
        for use_json in [true, false] {
            let (mut p, prev) = conflict();
            let shared = state::pair(&p.home).unwrap();
            let local = tempfile::tempdir().unwrap();
            p.sqlite_home = local.path().canonicalize().unwrap();
            workspace::prepare_sqlite(&p).unwrap();
            let db = state::open(&p.db(), true).unwrap();
            db.pragma_update(None, "journal_mode", "WAL").unwrap();
            db.execute(
                "INSERT INTO settings VALUES('other',?1,'leave me')",
                [OWNER],
            )
            .unwrap();
            let before = fs::read(p.json()).unwrap();
            let target = if use_json { &prev.json } else { &prev.sqlite };
            fix_with(&p, &prev, target, || Ok(target.clone())).unwrap();
            let live = state::load(&p).unwrap();
            assert_eq!(&live.owner, target);
            assert_eq!(live.roots, shared.0.roots);
            assert_eq!(state::pair(&p.home).unwrap().1, shared.1);
            assert_eq!(before == fs::read(p.json()).unwrap(), use_json);
            let records = history(&p).unwrap();
            assert_eq!(records.len(), 1);
            let rec = &records[0];
            assert_eq!(rec.phase, Phase::Complete);
            assert!(!undoable(&records, rec));
            assert_eq!(rec.owner_fix.as_ref().unwrap().previous, prev);
            let dir = p.vault.join("backups").join(&rec.id);
            rec.verify_backup(&dir).unwrap();
            assert_eq!(state::pair(&dir).unwrap(), shared);
            assert_eq!(fs::read(dir.join(JSON)).unwrap(), before);
            for f in [DB, JSON, "manifest.json"] {
                assert_eq!(
                    fs::metadata(dir.join(f)).unwrap().permissions().mode() & 0o077,
                    0
                );
            }
            let copy = state::open(&dir.join(DB), false).unwrap();
            for c in [&db, &copy] {
                assert_eq!(
                    c.query_row("SELECT value FROM settings WHERE scope='other'", [], |r| {
                        r.get::<_, String>(0)
                    })
                    .unwrap(),
                    "leave me"
                );
            }
        }
    }

    #[test]
    fn third_login_updates_both_without_merging_different_roots_and_can_recover_interrupt() {
        let (p, prev) = conflict();
        let target = platform::hash(b"third");
        let mut doc: Fields = platform::read(&p.json()).unwrap();
        state::put_json(&mut doc, &target, &Some(vec!["/json-only".into()]));
        doc.insert("untouched".into(), serde_json::json!([3, "ok"]));
        platform::save(&p.json(), &doc).unwrap();
        let before = state::pair(&p.home).unwrap();
        fix_with(&p, &prev, &target, || Ok(target.clone())).unwrap();
        let after = state::pair(&p.home).unwrap();
        assert_eq!(after.0.owner, target);
        assert_eq!(after.1.owner, target);
        assert_eq!(before.0.roots, after.0.roots);
        assert_eq!(before.1.roots, after.1.roots);
        assert!(state::load(&p).is_err());
        assert!(Catalog::scan(&p).conflict.is_none());
        // Simulate a crash after the commit and before the final readback.
        let mut rec = history(&p).unwrap().remove(0);
        rec.phase = Phase::JsonWritten;
        rec.persist(&p.vault.join("backups").join(&rec.id)).unwrap();
        assert!(start(&p).is_err());
        repair(&p, &rec).unwrap();
        assert_eq!(state::pair(&p.home).unwrap(), before);
        assert_eq!(platform::read::<Fields>(&p.json()).unwrap(), doc);
        assert_eq!(history(&p).unwrap()[0].phase, Phase::RolledBack);
    }

    #[test]
    fn unknown_or_changed_login_and_stale_preview_never_write() {
        let (p, prev) = conflict();
        let before = state::pair(&p.home).unwrap();
        let absent = platform::hash(b"unknown");
        for target in [state::OUT, &absent] {
            assert!(fix_with(&p, &prev, target, || Ok(target.to_owned())).is_err());
        }
        assert!(fix_with(&p, &prev, &prev.sqlite, || Ok(prev.json.clone())).is_err());
        let mut stale = prev.clone();
        stale.json = absent;
        assert!(fix_with(&p, &stale, &prev.sqlite, || Ok(prev.sqlite.clone())).is_err());
        assert!(history(&p).unwrap().is_empty());
        let mut calls = [prev.json.clone(), prev.sqlite.clone()].into_iter();
        assert!(fix_with(&p, &prev, &prev.json, || Ok(calls.next().unwrap())).is_err());
        assert_eq!(history(&p).unwrap()[0].phase, Phase::RolledBack);
        assert_eq!(state::pair(&p.home).unwrap(), before);
    }

    #[test]
    fn concurrent_edit_or_corrupt_backup_is_not_overwritten() {
        for corrupt in [true, false] {
            let (p, prev) = conflict();
            let before = state::pair(&p.home).unwrap();
            let mut first = true;
            let res = fix_with(&p, &prev, &prev.sqlite, || {
                if !first {
                    let rec = history(&p)?.remove(0);
                    if corrupt {
                        fs::write(p.vault.join("backups").join(&rec.id).join(JSON), b"broken")?;
                    } else {
                        let mut doc: Fields = platform::read(&p.json())?;
                        doc.insert("concurrent".into(), true.into());
                        platform::save(&p.json(), &doc)?;
                    }
                }
                first = false;
                Ok(prev.sqlite.clone())
            });
            assert!(res.is_err());
            assert_eq!(state::pair(&p.home).unwrap(), before);
            if !corrupt {
                assert_eq!(
                    platform::read::<Fields>(&p.json()).unwrap()["concurrent"],
                    true
                );
            }
        }
    }

    #[test]
    fn failed_backup_keeps_conflict_intact() {
        let (p, prev) = conflict();
        let before = state::pair(&p.home).unwrap();
        platform::private_dir(&p.vault).unwrap();
        fs::write(p.vault.join("backups"), "blocked").unwrap();
        assert!(fix_with(&p, &prev, &prev.json, || Ok(prev.json.clone())).is_err());
        assert_eq!(state::pair(&p.home).unwrap(), before);
    }
}
