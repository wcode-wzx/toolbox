use super::*;
use serde_json::{json, Value};

fn sample() -> Value {
    serde_json::from_slice(BUNDLED).unwrap()
}
fn parse(data: &Value) -> Result<Registry, String> {
    Registry::parse(&serde_json::to_vec(data).unwrap())
}

#[test]
fn invalid_indexes_are_rejected_as_a_unit() {
    assert!(Registry::parse(&vec![0; LIMIT + 1]).is_err());
    for (key, value) in [
        ("id", json!("host")),
        ("id", json!("../cache")),
        ("version", json!("1.0")),
        ("version", json!("1.0.0-rc.1")),
        ("schemaVersion", json!(2)),
        ("platforms", json!(["unknown"])),
        ("capabilities", json!(["unknown"])),
        ("capabilities", json!(["ssh", "ssh"])),
        ("official", json!(false)),
        ("repository", json!("attacker/toolbox")),
        ("entry", json!("file:///bad")),
        ("runtime", json!("web")),
    ] {
        let mut data = sample();
        data["plugins"][0][key] = value;
        assert!(parse(&data).is_err(), "{key}");
    }
    let mut data = sample();
    data["plugins"][1] = data["plugins"][0].clone();
    assert!(parse(&data).is_err());
    let mut data = sample();
    data["plugins"].as_array_mut().unwrap().pop();
    assert!(parse(&data)
        .unwrap()
        .validate_against(&Registry::parse(BUNDLED).unwrap())
        .is_err());
}

#[test]
fn semver_update_permissions_and_compatibility_are_independent() {
    let local = PluginManifest {
        id: "cache",
        name: "cache",
        description: "",
        entry: None,
        version: "0.9.9",
        platforms: vec![Platform::current()],
        capabilities: vec!["filesystem"],
        background: false,
    };
    let mut entry = Registry::parse(BUNDLED)
        .unwrap()
        .plugins
        .into_iter()
        .find(|m| m.id == "cache")
        .unwrap();
    entry.version = Version::new(0, 10, 0);
    entry.min_host_version = Version::new(0, 2, 0);
    let row = entry.listing(std::slice::from_ref(&local), &Version::new(0, 1, 0));
    assert!(row.update);
    assert!(row.incompatibility.unwrap().contains("0.2.0"));
    assert_eq!(row.added_permissions, ["cache-cleanup"]);
    let mut entry = row.manifest;
    entry.api_version = 2;
    let row = entry.listing(&[], &Version::new(1, 0, 0));
    assert!(!row.update);
    assert!(row.incompatibility.unwrap().contains("API"));
    let mut entry = row.manifest;
    entry.api_version = API;
    entry.version = Version::new(0, 1, 0);
    let row = entry.listing(&[local], &Version::new(1, 0, 0));
    assert!(!row.update && row.incompatibility.is_none());
}

#[test]
fn community_releases_require_namespaced_ids_valid_assets_and_matching_tags() {
    let mut data = sample();
    let p = &mut data["plugins"][0];
    p["official"] = json!(false);
    p["repository"] = json!("sample/demo");
    p["id"] = json!("sample.demo");
    p["runtime"] = json!("web");
    p["platforms"] = json!(["macos"]);
    p["version"] = json!("1.2.0");
    p["release"] = json!({"tag":"sample.demo-v1.2.0","assets":[{"platform":"macos","arch":"aarch64","size":123,"sha256":"0".repeat(64),"name":"sample-demo.zip"}]});
    assert!(parse(&data).is_ok());
    for (path, value) in [
        ("/id", "cache"),
        ("/repository", "other/demo"),
        ("/release/tag", "wrong"),
        ("/release/assets/0/name", "../file.zip"),
        ("/release/assets/0/sha256", "bad"),
        ("/release/assets/0/platform", "linux"),
    ] {
        let mut broken = data.clone();
        *broken["plugins"][0].pointer_mut(path).unwrap() = json!(value);
        assert!(parse(&broken).is_err(), "{path}");
    }
}

mod lifecycle {
    use super::*;
    use crate::fixtures::*;
    use crate::packages::{digest, Library};
    use std::fs;
    fn index(p: &Manifest) -> Registry {
        Registry {
            schema_version: SCHEMA,
            plugins: vec![p.clone()],
        }
    }

    #[test]
    fn install_restart_update_offline_rollback_and_remove() {
        let temp = tempfile::tempdir().unwrap();
        let open = || Library::load(temp.path().into(), "0.1.0").unwrap();
        let (one, first) = package("1.0.0", ECHO, "main.wasm");
        let (two, second) = package("1.1.0", UPPER, "main.wasm");
        install(&mut open(), &one, &first).unwrap();
        let mut lib = open();
        assert_eq!(lib.run(ID, "1.0.0", "a中文").unwrap(), "a中文");
        assert!(lib.listings(index(&two), &[])[0].update);
        lib.configure(ID, false).unwrap();
        install(&mut lib, &two, &second).unwrap();
        assert!(open().run(ID, "1.1.0", "abc").is_err());
        lib.configure(ID, true).unwrap();
        assert_eq!(lib.run(ID, "1.1.0", "a1Z中文").unwrap(), "A1Z中文");
        assert!(lib.run(ID, "1.0.0", "stale").is_err());
        assert!(install(&mut lib, &one, &first).is_err());
        let offline = lib.listings(Registry::parse(BUNDLED).unwrap(), &[]);
        let local = offline.last().unwrap();
        assert!(local.offline_only && local.package_hash.is_none());
        assert_eq!(local.previous_version.as_deref(), Some("1.0.0"));
        lib.rollback(ID).unwrap();
        assert_eq!(open().run(ID, "1.0.0", "test").unwrap(), "test");
        assert!(lib.rollback(ID).is_err());
        lib.uninstall(ID).unwrap();
        assert!(open().installed().next().is_none());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn rejected_downloads_and_bad_archives_leave_current_version_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let mut lib = Library::load(temp.path().into(), "0.1.0").unwrap();
        let (p, bytes) = package("1.0.0", ECHO, "main.wasm");
        install(&mut lib, &p, &bytes).unwrap();
        let (next, mut data) = package("1.1.0", UPPER, "main.wasm");
        let hash = &next.target_asset().unwrap().sha256;
        assert!(lib.install(&next, "stale", |_| panic!()).is_err());
        assert!(lib.install(&next, hash, |_| Err("timeout".into())).is_err());
        data[0] ^= 1;
        assert!(install(&mut lib, &next, &data).is_err());
        let (bad, data) = package("1.1.0", UPPER, "../main.wasm");
        assert!(install(&mut lib, &bad, &data).is_err());
        let (mut renamed, data) = package("1.1.0", UPPER, "main.wasm");
        renamed.version = Version::new(1, 2, 0);
        renamed.release.as_mut().unwrap().tag = format!("{ID}-v1.2.0");
        assert!(install(&mut lib, &renamed, &data).is_err());
        let (bad, data) = package("1.1.0", "(module)", "main.wasm");
        assert!(install(&mut lib, &bad, &data).is_err());
        assert_eq!(lib.run(ID, "1.0.0", "abc").unwrap(), "abc");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
    }

    #[test]
    fn only_compatible_permissionless_packages_can_be_downloaded() {
        let temp = tempfile::tempdir().unwrap();
        let mut lib = Library::load(temp.path().into(), "0.1.0").unwrap();
        let (p, _) = package("1.0.0", ECHO, "main.wasm");
        for key in [
            "capabilities",
            "api",
            "host",
            "background",
            "native",
            "size",
        ] {
            let mut bad = p.clone();
            match key {
                "capabilities" => bad.capabilities.push("filesystem".into()),
                "api" => bad.api_version = 2,
                "host" => bad.min_host_version = Version::new(5, 0, 0),
                "background" => bad.background = true,
                "native" => bad.runtime = Runtime::Native,
                _ => bad.release.as_mut().unwrap().assets[0].size = 10_000_000,
            }
            let hash = &bad.target_asset().unwrap().sha256;
            assert!(lib.install(&bad, hash, |_| panic!()).is_err());
            assert!(lib.listings(index(&bad), &[])[0].package_hash.is_none());
        }
    }

    #[test]
    fn damaged_rollback_package_does_not_replace_working_copy() {
        let temp = tempfile::tempdir().unwrap();
        let mut lib = Library::load(temp.path().into(), "0.1.0").unwrap();
        let (p, first) = package("1.0.0", ECHO, "main.wasm");
        let (next, second) = package("2.0.0", UPPER, "main.wasm");
        install(&mut lib, &p, &first).unwrap();
        install(&mut lib, &next, &second).unwrap();
        fs::write(
            temp.path().join(format!("{}.zip", digest(&first))),
            b"broken",
        )
        .unwrap();
        assert!(lib.rollback(ID).is_err());
        assert_eq!(lib.run(ID, "2.0.0", "a").unwrap(), "A");
        fs::write(
            temp.path().join(format!("{}.zip", digest(&second))),
            b"broken",
        )
        .unwrap();
        assert!(lib.run(ID, "2.0.0", "a").is_err());
        lib.uninstall(ID).unwrap();
    }

    #[test]
    fn sandbox_limits_imports_memory_fuel_and_io() {
        let run =
            |wat: &str, text: &str| sandbox::execute(&wat::parse_str(wat).unwrap(), Some(text));
        assert!(run(r#"(module (import "host" "read" (func)))"#, "").is_err());
        assert!(run(&ECHO.replace(" 4)", " 300)"), "").is_err());
        assert!(run(&ECHO.replace("(i64.shl", "(loop (br 0)) (i64.shl"), "").is_err());
        assert!(run(ECHO, &"a".repeat(256 * 1024 + 1)).is_err());
        assert!(run(&ECHO.replace("i32.const 0", "i32.const -1"), "abc").is_err());
    }
}
