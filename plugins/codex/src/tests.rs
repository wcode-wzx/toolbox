use super::{
    catalog::{self, Catalog, Plan, Status},
    platform::{self, Profile},
    recovery::{self, Phase},
    state::{self, Fields, Mirror},
    workspace,
};
use rusqlite::params;
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

fn plan(p: &Profile) -> Plan {
    let c = Catalog::scan(p);
    assert!(c.errors.is_empty(), "{:?}", c.errors);
    let choice = c
        .rows(c.sources.first())
        .into_iter()
        .filter(|(_, s)| *s == Status::Add)
        .map(|(k, _)| k)
        .collect();
    c.plan(0, choice).unwrap()
}
fn set_roots(p: &Profile, m: &Mirror, paths: Option<Vec<String>>) {
    let mut doc: Fields = platform::read(&p.json()).unwrap();
    state::put_json(&mut doc, &m.owner, &paths);
    platform::save(&p.json(), &doc).unwrap();
    state::put_db(&state::open(&p.db(), true).unwrap(), &m.owner, &paths).unwrap();
}

#[test]
fn preview_merge_and_selective_undo() {
    let p = Profile::example().unwrap();
    let mut req = plan(&p);
    assert_eq!(req.selected.len(), 2);
    req.selected.retain(|s| s.ends_with("api"));
    assert!(!p.vault.exists());
    let orig = req.preview.clone();
    recovery::restore(&p, &req).unwrap();
    let mut expected = orig.current().unwrap();
    expected.extend(req.selected);
    assert_eq!(state::load(&p).unwrap().current().unwrap(), expected);
    let record = recovery::history(&p).unwrap().remove(0);
    let db = state::open(&p.db(), true).unwrap();
    db.execute("INSERT INTO settings VALUES('global','other','42')", [])
        .unwrap();
    let mut doc: Fields = platform::read(&p.json()).unwrap();
    doc.insert("other".into(), json!({"enabled":true}));
    platform::save(&p.json(), &doc).unwrap();
    recovery::undo(&p, &record).unwrap();
    assert_eq!(state::load(&p).unwrap(), orig);
    assert_eq!(
        platform::read::<Fields>(&p.json()).unwrap()["other"]["enabled"],
        true
    );
    assert_eq!(
        db.query_row("SELECT value FROM settings WHERE key='other'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "42"
    );
    assert!(recovery::undo(&p, &record).is_err());
}
#[test]
fn missing_key_and_duplicate_apply() {
    let p = Profile::example().unwrap();
    set_roots(&p, &state::load(&p).unwrap(), None);
    let req = plan(&p);
    recovery::restore(&p, &req).unwrap();
    assert!(recovery::restore(&p, &req).is_err());
    assert!(recovery::restore(&p, &plan(&p)).is_err());
    assert_eq!(recovery::history(&p).unwrap().len(), 1);
    recovery::undo(&p, &recovery::history(&p).unwrap()[0]).unwrap();
    assert!(state::load(&p).unwrap().current().is_none());
}
#[test]
fn conflict_never_merges() {
    let p = Profile::example().unwrap();
    let req = plan(&p);
    let mut doc: Fields = platform::read(&p.json()).unwrap();
    state::put_json(&mut doc, &req.preview.owner, &Some(vec![]));
    platform::save(&p.json(), &doc).unwrap();
    assert!(!Catalog::scan(&p).can_write());
    assert!(recovery::restore(&p, &req).is_err());
    assert_eq!(state::pair(&p.home).unwrap().1, req.preview);
}
#[test]
fn missing_file_read_only() {
    let p = Profile::example().unwrap();
    fs::remove_file(p.json()).unwrap();
    let c = Catalog::scan(&p);
    assert!(!c.can_write() && !c.diagnostic.is_empty());
    assert!(!p.json().exists());
}
#[test]
fn sqlite_ignored_write_aborted_or_side_effect() {
    for change in [
        "SELECT RAISE(IGNORE)",
        "SELECT RAISE(ABORT,'fault')",
        "INSERT INTO settings VALUES('x','unrelated','1')",
    ] {
        let p = Profile::example().unwrap();
        let req = plan(&p);
        state::open(&p.db(), true)
            .unwrap()
            .execute_batch(&format!(
                "CREATE TRIGGER faulty BEFORE UPDATE ON settings BEGIN {change}; END;"
            ))
            .unwrap();
        let err = recovery::restore(&p, &req).unwrap_err().to_string();
        assert!(err.contains("回滚"), "{err}");
        assert_eq!(state::load(&p).unwrap(), req.preview);
        assert_eq!(recovery::history(&p).unwrap()[0].phase, Phase::RolledBack);
    }
}
#[test]
fn corrupt_legacy_snapshot_rejected() {
    let mut p = Profile::example().unwrap();
    let path = p.vault.join("legacy.json");
    p.legacy = Some(path.clone());
    platform::private_dir(&p.vault).unwrap();
    for val in [
        json!("bad"),
        json!({"version":1,"capturedAt":"today","sourceOwner":"a".repeat(64),"keys":{state::ROOTS:"/path"}}),
    ] {
        platform::save(&path, &val).unwrap();
        let c = Catalog::scan(&p);
        assert!(!c.warnings.is_empty());
        assert!(c.sources.iter().all(|s| s.snapshot.is_none()));
    }
    platform::save(&path,&json!({"version":1,"capturedAt":"today","sourceOwner":"a".repeat(64),"keys":{state::ROOTS:["/tmp"],"ignored":42}})).unwrap();
    assert_eq!(Catalog::scan(&p).sources[0].roots, vec!["/tmp"]);
}
#[test]
fn snapshot_name_permissions_and_stale_source() {
    let p = Profile::example().unwrap();
    let live = state::load(&p).unwrap();
    catalog::save_snapshot(&p, &live, "切号前").unwrap();
    let c = Catalog::scan(&p);
    let snap = c.sources[0].snapshot.as_ref().unwrap();
    assert_eq!(snap.roots, live.current().unwrap());
    let file = p.vault.join("snapshots").join(format!("{}.json", snap.id));
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::write(file, b"broken").unwrap();
    assert!(c.sources[0].check(&p, &live).is_err());
}
#[test]
fn backup_integrity_and_scope() {
    let p = Profile::example().unwrap();
    let other = Profile::example().unwrap();
    recovery::restore(&p, &plan(&p)).unwrap();
    let r = recovery::history(&p).unwrap().remove(0);
    let dir = p.vault.join("backups").join(&r.id);
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(dir.join(platform::DB))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(recovery::undo(&other, &r).is_err());
    let before = state::load(&p).unwrap();
    fs::remove_file(dir.join(platform::DB)).unwrap();
    assert!(recovery::undo(&p, &r).is_err());
    assert_eq!(state::load(&p).unwrap(), before);
}
#[test]
fn stale_plan_and_changed_target_undo() {
    let p = Profile::example().unwrap();
    let req = plan(&p);
    set_roots(&p, &req.preview, Some(vec!["/unexpected".into()]));
    assert!(recovery::restore(&p, &req).is_err());
    recovery::restore(&p, &plan(&p)).unwrap();
    let r = recovery::history(&p).unwrap().remove(0);
    set_roots(&p, &req.preview, Some(vec!["/changed".into()]));
    assert!(recovery::undo(&p, &r).is_err());
}
#[test]
fn wal_commit_preserved() {
    let p = Profile::example().unwrap();
    let db = state::open(&p.db(), true).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    let req = plan(&p);
    recovery::restore(&p, &req).unwrap();
    db.execute("INSERT INTO settings VALUES('other','pref','true')", [])
        .unwrap();
    recovery::undo(&p, &recovery::history(&p).unwrap()[0]).unwrap();
    assert_eq!(state::database(&db).unwrap(), req.preview);
    assert_eq!(
        db.query_row("SELECT count(*) FROM settings WHERE key='pref'", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap(),
        1
    );
}
#[test]
fn signed_out_and_mismatched_owner() {
    let p = Profile::example().unwrap();
    let req = plan(&p);
    let db = state::open(&p.db(), true).unwrap();
    db.execute(
        "UPDATE settings SET value=? WHERE key=?",
        params![json!(state::OUT).to_string(), state::OWNER],
    )
    .unwrap();
    assert!(state::load(&p).is_err());
    let mut doc: Fields = platform::read(&p.json()).unwrap();
    doc.insert(state::OWNER.into(), json!(state::OUT));
    platform::save(&p.json(), &doc).unwrap();
    assert!(!Catalog::scan(&p).can_write());
    assert!(recovery::restore(&p, &req).is_err());
}
#[test]
fn process_match_and_lock() {
    assert!(platform::desktop_running(
        " /Applications/ChatGPT.app/Contents/MacOS/ChatGPT\n"
    ));
    assert!(platform::desktop_running(
        "/Applications/Codex.app/Contents/MacOS/Codex"
    ));
    #[cfg(not(target_os = "macos"))]
    assert!(platform::desktop_running(
        "/usr/bin/codex\n/Applications/Codex Workspace Restore.app/Contents/MacOS/codex-workspace-restore"
    ));
    #[cfg(target_os = "macos")]
    assert!(!platform::desktop_running(
        "/usr/bin/codex\n/Applications/Codex Workspace Restore.app/Contents/MacOS/codex-workspace-restore"
    ));
    assert!(!platform::desktop_running(
        "/Users/wzx/.codex/packages/app-server-daemon/releases/0.179.0-aarch64-apple-darwin/bin/codex"
    ));
    let p = Profile::example().unwrap();
    let _lock = p.lock().unwrap();
    assert!(p.lock().is_err());
}
#[test]
fn path_checks_and_revalidation() {
    let p = Profile::example().unwrap();
    let req = plan(&p);
    fs::remove_dir(Path::new(req.selected.first().unwrap())).unwrap();
    assert!(recovery::restore(&p, &req).is_err());
    assert_eq!(catalog::check_path("remote://x"), Status::Unsupported);
    assert_eq!(catalog::check_path("/tmp/../"), Status::Unsupported);
    assert_eq!(state::load(&p).unwrap(), req.preview);
}

#[test]
fn switch_account_then_restore_snapshot_in_original_order() {
    let p = Profile::example().unwrap();
    let old = state::load(&p).unwrap();
    catalog::save_snapshot(&p, &old, "切号前").unwrap();
    let new_owner = "e".repeat(64);
    let mut doc: Fields = platform::read(&p.json()).unwrap();
    doc.insert(state::OWNER.into(), json!(new_owner));
    platform::save(&p.json(), &doc).unwrap();
    state::open(&p.db(), true)
        .unwrap()
        .execute(
            "UPDATE settings SET value=?1 WHERE scope='global' AND key=?2",
            params![json!(new_owner).to_string(), state::OWNER],
        )
        .unwrap();
    let req = plan(&p);
    assert!(req.source.snapshot.is_some());
    assert_eq!(req.preview.owner, new_owner);
    recovery::restore(&p, &req).unwrap();
    let after = state::load(&p).unwrap();
    assert_eq!(after.current(), old.current());
    assert_eq!(after.roots.get(&old.owner), old.roots.get(&old.owner));
    recovery::undo(&p, &recovery::history(&p).unwrap()[0]).unwrap();
    assert_eq!(state::load(&p).unwrap(), req.preview);
}
#[test]
fn unknown_database_layout_blocks_writes() {
    let p = Profile::example().unwrap();
    let req = plan(&p);
    let before = fs::read(p.json()).unwrap();
    state::open(&p.db(), true)
        .unwrap()
        .execute_batch("ALTER TABLE settings ADD COLUMN future INTEGER;")
        .unwrap();
    let model = Catalog::scan(&p);
    assert!(!model.can_write());
    assert!(recovery::restore(&p, &req).is_err());
    assert_eq!(fs::read(p.json()).unwrap(), before);
}
#[test]
fn deduplicate_source_and_preserve_target_order() {
    let p = Profile::example().unwrap();
    let mut req = plan(&p);
    let mut copy = req.source.roots.clone();
    let first = copy[0].clone();
    copy.extend([first.clone(), first.clone()]);
    req.source.roots = copy;
    let additions = req.additions().unwrap();
    assert_eq!(additions.len(), 2);
    assert_eq!(additions[0], first);
}
#[test]
fn alias_is_local_and_snapshot_is_independent() {
    let p = Profile::example().unwrap();
    let m = state::load(&p).unwrap();
    let mut aliases = catalog::Aliases::new();
    aliases.insert(m.owner.clone(), "团队".into());
    catalog::save_aliases(&p, &aliases).unwrap();
    catalog::save_snapshot(&p, &m, "第一份").unwrap();
    catalog::save_snapshot(&p, &m, "第二份").unwrap();
    let c = Catalog::scan(&p);
    assert_eq!(c.sources.iter().filter(|s| s.snapshot.is_some()).count(), 2);
    assert!(c.name(&m.owner).contains("团队"));
    assert_eq!(state::load(&p).unwrap(), m);
}

#[test]
fn shared_codex_home_uses_machine_local_sqlite_home() {
    let shared = tempfile::tempdir().unwrap();
    let sqlite = tempfile::tempdir().unwrap();
    let p = Profile::local_with_sqlite(
        Some(shared.path().to_owned()),
        Some(sqlite.path().to_owned()),
    )
    .unwrap();
    assert_eq!(p.home, shared.path().canonicalize().unwrap());
    assert_eq!(p.sqlite_home, sqlite.path().canonicalize().unwrap());
    assert_eq!(
        p.db(),
        sqlite.path().canonicalize().unwrap().join(platform::DB)
    );
    assert_ne!(p.home, p.sqlite_home);
}

#[test]
fn account_inventory_marks_current_owner_without_reading_tokens() {
    let p = Profile::example().unwrap();
    let inventory = workspace::accounts(&p).unwrap();
    assert_eq!(inventory.len(), 2);
    assert!(
        inventory
            .iter()
            .any(|a| a.json_current && a.sqlite_current && a.json_roots == Some(2))
    );
    assert!(inventory.iter().all(|a| a.sqlite_roots == a.json_roots));
}

#[test]
fn prepare_sqlite_copies_shared_database_once() {
    let mut p = Profile::example().unwrap();
    let local_sqlite = tempfile::tempdir().unwrap();
    p.sqlite_home = local_sqlite.path().canonicalize().unwrap();
    assert!(workspace::prepare_sqlite(&p).unwrap());
    assert!(p.db().exists());
    assert_eq!(
        state::database(&state::open(&p.db(), false).unwrap()).unwrap(),
        state::load(&p).unwrap()
    );
    assert!(!workspace::prepare_sqlite(&p).unwrap());
}

#[test]
fn codex_process_actions_receive_workspace_environment() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("shared-home");
    let sqlite = root.path().join("local-sqlite");
    let output = root.path().join("process.txt");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&sqlite).unwrap();
    let binary = root.path().join("fake-codex");
    fs::write(
        &binary,
        format!(
            "#!/bin/sh\nprintf '%s\\n%s\\n%s\\n' \"$CODEX_HOME\" \"$CODEX_SQLITE_HOME\" \"$1\" > '{}'\n",
            output.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let entry = workspace::WorkspaceEntry {
        id: "test".into(),
        name: "测试工作区".into(),
        codex_home: home.clone(),
        sqlite_home: sqlite.clone(),
        created: platform::now(),
        last_used: None,
    };
    workspace::logout_with_binary(&entry, &binary).unwrap();
    let lines = fs::read_to_string(output).unwrap();
    let values: Vec<_> = lines.lines().collect();
    assert_eq!(values[0], home.to_string_lossy());
    assert_eq!(values[1], sqlite.to_string_lossy());
    assert_eq!(values[2], "logout");
}

#[test]
fn local_sqlite_is_authoritative_even_when_shared_database_exists() {
    let mut p = Profile::example().unwrap();
    let dir = tempfile::tempdir().unwrap();
    p.sqlite_home = dir.path().canonicalize().unwrap();
    assert!(state::load(&p).is_err());
    workspace::prepare_sqlite(&p).unwrap();
    let original = state::load(&p).unwrap();
    state::open(&p.db(), true)
        .unwrap()
        .execute(
            "UPDATE settings SET value=? WHERE key=?",
            params![json!(state::OUT).to_string(), state::OWNER],
        )
        .unwrap();
    assert!(state::load(&p).is_err());
    let rows = workspace::accounts(&p).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|a| a.json_current && !a.sqlite_current));
    assert!(!Catalog::scan(&p).can_write());
    assert_eq!(state::pair(&p.home).unwrap().1, original);
}

#[test]
fn divergent_owners_keep_four_desktop_records_without_enabling_writes() {
    let mut p = Profile::example().unwrap();
    let req = plan(&p);
    let db = state::open(&p.db(), true).unwrap();
    let mut doc: Fields = platform::read(&p.json()).unwrap();
    let roots = Some((0..10).map(|i| format!("/tmp/project-{i}")).collect());
    for id in ["personal", "work", "other", "another"]
        .map(|s| platform::hash(s.as_bytes()))
        .iter()
        .map(String::as_str)
        .chain([state::OUT])
    {
        state::put_json(&mut doc, id, &roots);
        state::put_db(&db, id, &roots).unwrap();
    }
    platform::save(&p.json(), &doc).unwrap();
    db.execute(
        "UPDATE settings SET value=? WHERE key=?",
        params![json!(platform::hash(b"personal")).to_string(), state::OWNER],
    )
    .unwrap();
    let before = state::pair(&p.home).unwrap();
    let c = Catalog::scan(&p);
    assert_eq!(c.accounts.len(), 4);
    assert!(
        c.accounts.iter().all(|r| r.owner != state::OUT
            && r.json_roots == Some(10)
            && r.sqlite_roots == Some(10))
    );
    assert!(
        c.accounts
            .iter()
            .any(|r| r.json_current && !r.sqlite_current)
    );
    assert!(
        c.accounts
            .iter()
            .any(|r| r.sqlite_current && !r.json_current)
    );
    assert!(!c.can_write());
    assert!(recovery::restore(&p, &req).is_err());
    assert_eq!(state::pair(&p.home).unwrap(), before);
    let other = tempfile::tempdir().unwrap();
    p.sqlite_home = other.path().to_owned();
    let rows = workspace::accounts(&p).unwrap();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .all(|r| r.sqlite_roots.is_none() && !r.sqlite_current)
    );
    assert!(!Catalog::scan(&p).can_write());
}

#[test]
fn failed_sqlite_initialization_leaves_destination_available() {
    let mut profile = Profile::example().unwrap();
    let original = profile.db();
    let bytes = fs::read(&original).unwrap();
    let target = tempfile::tempdir().unwrap();
    profile.sqlite_home = target.path().to_owned();
    fs::write(&original, b"damaged database").unwrap();
    assert!(workspace::prepare_sqlite(&profile).is_err());
    assert!(!profile.db().exists());
    fs::write(&original, bytes).unwrap();
    assert!(workspace::prepare_sqlite(&profile).unwrap());
}
