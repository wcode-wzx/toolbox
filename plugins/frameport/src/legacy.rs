// WebKit stores each origin in its own SQLite database. Read only review
// records on explicit user request. No path or SQL is supplied by the webview.
use crate::Result;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

pub fn reviews() -> Result<Value> {
    let root = dirs::home_dir()
        .ok_or("无法定位用户目录")?
        .join("Library/WebKit/app.frameport.desktop/WebsiteData");
    let mut result = json!({});
    if root.try_exists()? {
        collect(&root, 6, &mut result)?;
    }
    Ok(result)
}

fn collect(dir: &Path, depth: usize, result: &mut Value) -> Result<()> {
    if depth == 0 || !dir.symlink_metadata()?.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(&path, depth - 1, result)?;
        } else if kind.is_file()
            && path
                .file_name()
                .is_some_and(|name| name == "localstorage.sqlite3")
            && dir.ends_with("LocalStorage")
        {
            read(&path, result)?;
        }
    }
    Ok(())
}

fn read(path: &Path, result: &mut Value) -> Result<()> {
    let output = Command::new("/usr/bin/sqlite3")
        .args(["-init", "/dev/null", "-readonly", "-batch", "-json"])
        .arg(path)
        .arg("SELECT key, hex(value) AS data FROM ItemTable WHERE key GLOB 'frameport.review.*' AND length(value) <= 10485760")
        .output()?;
    if !output.status.success() {
        return Err("无法读取独立版选片记录，请退出 Frameport 后重试".into());
    }
    if output.stdout.is_empty() {
        return Ok(());
    }
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout)?;
    for row in rows {
        let key = row["key"].as_str().ok_or("记录名称无效")?;
        let source = key.strip_prefix("frameport.review.").unwrap_or_default();
        if !matches!(source, "local" | "camera" | "demo")
            && !(source.len() == 64 && source.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            continue;
        }
        let hex = row["data"].as_str().ok_or("选片记录无效")?;
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let marks: Value = if let Ok(value) = serde_json::from_slice(&bytes) {
            value
        } else {
            let units = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect::<Vec<_>>();
            serde_json::from_str(&String::from_utf16(&units)?)?
        };
        let Some(entries) = marks.as_object() else {
            continue;
        };
        for (photo, mark) in entries {
            let Ok((_, _, _)) = serde_json::from_str::<(u32, String, String)>(photo) else {
                continue;
            };
            let mut clean = json!({});
            if let Some(flag @ ("pick" | "reject")) = mark["flag"].as_str() {
                clean["flag"] = json!(flag);
            }
            if let Some(star @ 1..=5) = mark["star"].as_u64() {
                clean["star"] = json!(star);
            }
            if clean != json!({}) {
                result[key][photo] = clean;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_only_valid_marks_from_webkit() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("Default/hash/LocalStorage");
        fs::create_dir_all(&dir)?;
        let db = dir.join("localstorage.sqlite3");
        let photo = r#"[0,"2026-12-28","DSC01"]"#;
        let bytes = json!({photo:{"flag":"pick","star":4,"other":"ignored"}})
            .to_string()
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let sql = format!("CREATE TABLE ItemTable(key TEXT, value BLOB);
          INSERT INTO ItemTable VALUES ('frameport.review.local',X'{}'),('frameport.autoConnect','true'),
          ('frameport.review.camera','{{}}'),('frameport.review.invalid','invalid')",crate::library::hex(&bytes));
        assert!(Command::new("/usr/bin/sqlite3")
            .args(["-init", "/dev/null"])
            .arg(&db)
            .arg(sql)
            .status()?
            .success());
        let mut result = json!({});
        collect(tmp.path(), 6, &mut result)?;
        assert_eq!(
            result,
            json!({"frameport.review.local":{photo:{"flag":"pick","star":4}}})
        );
        Ok(())
    }
}
