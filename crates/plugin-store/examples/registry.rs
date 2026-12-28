//! Rebuild the single GitHub index from reviewed, per-plugin manifests.
use plugin_store::{Manifest, Registry, Runtime, SCHEMA};
use std::{fs, path::Path};

fn read(path: &Path) -> Manifest {
    serde_json::from_slice(&fs::read(path).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../registry");
    let mut plugins = vec![];
    for group in ["official", "community"] {
        for item in fs::read_dir(root.join(group)).unwrap() {
            let path = item.unwrap().path();
            if !path.extension().is_some_and(|x| x == "json") {
                continue;
            }
            let manifest = read(&path);
            assert_eq!(manifest.official, group == "official");
            assert_eq!(path.file_stem().unwrap(), manifest.id.as_str());
            plugins.push(manifest);
        }
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    let target = root.join("registry.json");
    let output = match args.as_slice() {
        [] => target.clone(),
        [flag] if flag == "--check" => target.clone(),
        [flag, path] if flag == "--candidate" => {
            // Validate a future index without changing the checkout or publishing it.
            let file = Path::new(path);
            let next = read(file);
            assert!(next.official && next.runtime == Runtime::Web);
            assert_eq!(file.file_stem().unwrap(), next.id.as_str());
            if let Some(old) = plugins.iter_mut().find(|p| p.id == next.id) {
                assert!(
                    old.runtime == Runtime::Web && next.version > old.version,
                    "版本必须高于同名 Web 插件，内置插件不能替换"
                );
                *old = next;
            } else {
                plugins.push(next);
            }
            file.with_file_name("registry.json")
        }
        _ => panic!("registry [--check | --candidate <manifest>]"),
    };
    plugins.sort_by(|a, b| a.id.cmp(&b.id));
    let data = serde_json::to_string_pretty(&Registry {
        schema_version: SCHEMA,
        plugins,
    })
    .unwrap()
        + "\n";
    Registry::parse(data.as_bytes()).unwrap();
    if args.first().is_some_and(|s| s == "--check") {
        assert!(
            fs::read_to_string(target).unwrap() == data,
            "registry.json is stale"
        );
    } else {
        fs::write(output, data).unwrap()
    }
}
