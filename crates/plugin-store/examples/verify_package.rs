//! Exercise the release archive in the same Wasmi runtime the desktop uses.
use plugin_store::{packages::Library, Registry};
use std::{env, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = PathBuf::from(env::args_os().nth(1).ok_or("需要提供发布清单")?);
    let data: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    let index = Registry::parse(&serde_json::to_vec(&serde_json::json!({
        "schemaVersion":1,"plugins":[data]
    }))?)?;
    let p = &index.plugins[0];
    let cases: Vec<(String, String)> = serde_json::from_slice(&fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins")
            .join(&p.id)
            .join("cases.json"),
    )?)?;
    assert!(!cases.is_empty());
    let temp = tempfile::tempdir()?;
    let mut library = Library::load(temp.path().to_owned(), env!("CARGO_PKG_VERSION"))?;
    let release = p.release.as_ref().ok_or("缺少发布包")?;
    let dir = manifest.parent().ok_or("发布目录不存在")?;
    // All six names contain the same portable module. Compare the archive bytes, too.
    let first = &release.assets[0];
    let bytes = fs::read(dir.join(&first.name))?;
    for a in &release.assets {
        assert_eq!(a.sha256, first.sha256);
        assert_eq!(a.size, bytes.len() as u64);
        assert!(fs::read(dir.join(&a.name))? == bytes, "发布包内容不一致");
    }
    library.install(p, &first.sha256, |_| Ok(bytes))?;
    let version = p.version.to_string();
    for (input, expected) in &cases {
        assert_eq!(&library.run(&p.id, &version, input)?, expected);
    }
    library.uninstall(&p.id)?;
    println!("{} · Wasmi 通过 {} 个用例", release.tag, cases.len());
    Ok(())
}
