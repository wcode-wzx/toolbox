//! Local-only fixtures shared by unit tests and the isolated desktop smoke example.
use super::*;
use crate::packages::{digest, Library};
use serde_json::json;
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, ZipWriter};
pub(crate) const ID: &str = "sample.text";
pub(crate) const UPPER: &str = include_str!("../fixtures/uppercase.wat");
pub(crate) const ECHO: &str = r#"(module (memory (export "memory") 4)
        (func (export "alloc") (param i32)(result i32) i32.const 0)
        (func (export "transform") (param i32 i32)(result i64)
         (i64.shl (i64.extend_i32_u (local.get 1)) (i64.const 32))))"#;

pub(crate) fn package(version: &str, code: &str, name: &str) -> (Manifest, Vec<u8>) {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("plugin.json", SimpleFileOptions::default())
        .unwrap();
    write!(zip, "{}", json!({"id":ID,"version":version,"apiVersion":1})).unwrap();
    zip.start_file(name, SimpleFileOptions::default()).unwrap();
    zip.write_all(&wat::parse_str(code).unwrap()).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let p = Manifest {
        schema_version: SCHEMA,
        id: ID.into(),
        name: "Text".into(),
        version: version.parse().unwrap(),
        description: "Text tool".into(),
        category: "开发".into(),
        repository: "sample/text".into(),
        official: false,
        runtime: Runtime::Web,
        api_version: API,
        min_host_version: Version::new(0, 1, 0),
        platforms: vec![Platform::current()],
        capabilities: vec![],
        background: false,
        widgets: vec![],
        release: Some(Release {
            tag: format!("{ID}-v{version}"),
            assets: vec![Asset {
                platform: Platform::current(),
                arch: std::env::consts::ARCH.into(),
                name: "text.zip".into(),
                size: bytes.len() as u64,
                sha256: digest(&bytes),
            }],
        }),
    };
    assert!(p.valid());
    (p, bytes)
}
pub(crate) fn install(lib: &mut Library, p: &Manifest, bytes: &[u8]) -> Result<(), String> {
    lib.install(p, &p.target_asset().unwrap().sha256, |_| Ok(bytes.to_vec()))
}

pub fn seed(root: std::path::PathBuf, host: &str) {
    let mut library = Library::load(root, host).unwrap();
    assert!(library.installed().next().is_none());
    for (version, source) in [("1.0.0", ECHO), ("1.1.0", UPPER)] {
        let (manifest, bytes) = package(version, source, "main.wasm");
        install(&mut library, &manifest, &bytes).unwrap();
    }
}
