//! Rebuild the single GitHub index from reviewed, per-plugin manifests.
use plugin_store::{Manifest, Registry, SCHEMA};
use std::{fs, path::Path};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../registry");
    let mut plugins = vec![];
    for group in ["official", "community"] {
        for item in fs::read_dir(root.join(group)).unwrap() {
            let path = item.unwrap().path();
            if !path.extension().is_some_and(|x| x == "json") {
                continue;
            }
            let manifest: Manifest = serde_json::from_slice(&fs::read(&path).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(manifest.official, group == "official");
            assert_eq!(path.file_stem().unwrap(), manifest.id.as_str());
            plugins.push(manifest);
        }
    }
    plugins.sort_by(|a, b| a.id.cmp(&b.id));
    let data = serde_json::to_string_pretty(&Registry {
        schema_version: SCHEMA,
        plugins,
    })
    .unwrap()
        + "\n";
    Registry::parse(data.as_bytes()).unwrap();
    let target = root.join("registry.json");
    if std::env::args().any(|a| a == "--check") {
        assert!(
            fs::read_to_string(target).unwrap() == data,
            "registry.json is stale"
        );
    } else {
        fs::write(target, data).unwrap()
    }
}
