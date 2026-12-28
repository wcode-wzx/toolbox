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
