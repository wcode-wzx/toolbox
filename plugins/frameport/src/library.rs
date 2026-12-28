use crate::{Photo, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::NamedTempFile;

fn supported(name: &str) -> bool {
    matches!(
        name.rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .as_deref(),
        Some("arw" | "jpg" | "jpeg" | "heic" | "hif" | "heif")
    )
}
fn day(s: &str) -> bool {
    s.len() == 10
        && s.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}
fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
        && supported(s)
}
fn directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err("照片目录不可使用符号链接".into());
    }
    Ok(())
}
pub fn digest_hex(path: &Path) -> Result<String> {
    Ok(hex(&digest(path)?))
}
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(s, "{b:02x}").unwrap()
    }
    s
}
fn digest(path: &Path) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    use std::io::Read;
    let mut file = File::open(path)?;
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}
pub fn stage(root: &Path) -> Result<NamedTempFile> {
    directory(root)?;
    Ok(tempfile::Builder::new()
        .prefix(".incoming-")
        .tempfile_in(root)?)
}
pub fn finish(root: &Path, file: NamedTempFile, p: &Photo) -> Result<String> {
    let date = p.taken.get(..10).filter(|v| day(v)).ok_or("相机日期无效")?;
    if !safe_name(&p.name) {
        return Err("相机返回了无法识别的照片文件名，请从存储卡导入".into());
    }
    if p.size == 0 || file.as_file().metadata()?.len() != p.size {
        return Err("照片未完整接收".into());
    }
    file.as_file().sync_all()?;
    let dir = root.join(date);
    directory(&dir)?;
    let (stem, ext) = p.name.rsplit_once('.').unwrap();
    let mut hash = None;
    for i in 0..10000 {
        let name = if i == 0 {
            p.name.clone()
        } else {
            format!("{stem}-{i}.{ext}")
        };
        let dest = dir.join(&name);
        let id = format!("{date}/{name}");
        match dest.symlink_metadata() {
            Ok(m) => {
                if m.is_file() && m.len() == p.size {
                    let source = match hash {
                        Some(h) => h,
                        None => *hash.insert(digest(file.path())?),
                    };
                    if source == digest(&dest)? {
                        return Ok(id);
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                file.persist_noclobber(&dest)?;
                return Ok(id);
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err("同名照片过多".into())
}
pub fn local(root: &Path, id: &str) -> Result<PathBuf> {
    let (d, f) = id.split_once('/').ok_or("照片路径无效")?;
    if !day(d) || !safe_name(f) {
        return Err("照片路径无效".into());
    }
    let path = root.join(id);
    if !root.symlink_metadata()?.is_dir()
        || !root.join(d).symlink_metadata()?.is_dir()
        || !path.symlink_metadata()?.is_file()
    {
        return Err("无法打开该照片".into());
    }
    Ok(path)
}
pub fn list(root: &Path) -> Result<Vec<Photo>> {
    let mut out = vec![];
    if !root.try_exists()? {
        return Ok(out);
    }
    directory(root)?;
    for d in fs::read_dir(root)? {
        let d = d?;
        let date = d.file_name().to_string_lossy().into_owned();
        if !day(&date) || !d.file_type()?.is_dir() {
            continue;
        }
        for f in fs::read_dir(d.path())? {
            let f = f?;
            let name = f.file_name().to_string_lossy().into_owned();
            if f.file_type()?.is_file() && safe_name(&name) {
                out.push(Photo {
                    id: format!("{date}/{name}"),
                    name,
                    taken: date.clone(),
                    size: f.metadata()?.len(),
                });
            }
        }
    }
    Ok(out)
}
pub fn original_path(dir: &Path, file: NamedTempFile, photo: &Photo) -> Result<PathBuf> {
    if !safe_name(&photo.name) || photo.size == 0 || file.as_file().metadata()?.len() != photo.size
    {
        return Err("原片传输不完整".into());
    }
    let path = dir.join(&photo.name);
    file.persist_noclobber(&path)?;
    Ok(path)
}
pub fn archive(root: &Path, path: &Path, photo: &Photo) -> Result<String> {
    let mut file = stage(root)?;
    io::copy(&mut File::open(path)?, &mut file)?;
    finish(root, file, photo)
}
pub fn preview(path: &Path, large: bool) -> Result<String> {
    if large
        && path
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg"))
    {
        return Ok(format!(
            "data:image/jpeg;base64,{}",
            STANDARD.encode(fs::read(path)?)
        ));
    }
    let tmp = tempfile::tempdir()?;
    let jpeg = tmp.path().join("preview.jpg");
    let status = Command::new("/usr/bin/sips")
        .args([
            "-s",
            "format",
            "jpeg",
            "-s",
            "formatOptions",
            if large { "95" } else { "88" },
            "-Z",
            if large { "6144" } else { "720" },
        ])
        .arg(path)
        .arg("--out")
        .arg(&jpeg)
        .output()?;
    if !status.status.success() || !jpeg.exists() {
        return Err("macOS 无法生成此格式的预览".into());
    }
    Ok(format!(
        "data:image/jpeg;base64,{}",
        STANDARD.encode(fs::read(jpeg)?)
    ))
}
pub fn camera_preview(data: &str, large: bool) -> Result<String> {
    if data.starts_with("/9j/") {
        return Ok(format!("data:image/jpeg;base64,{data}"));
    }
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("preview.heic");
    fs::write(&path, STANDARD.decode(data)?)?;
    preview(&path, large)
}
pub fn open(root: &Path, ids: Option<Vec<String>>) -> Result<()> {
    let mut cmd = Command::new("/usr/bin/open");
    if let Some(files) = ids {
        if files.is_empty() {
            return Err("请先选择照片".into());
        }
        cmd.args(["-b", "com.xiangtian.pixcakepc"]);
        for id in files {
            cmd.arg(local(root, &id)?);
        }
    } else {
        directory(root)?;
        cmd.arg(root);
    }
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(format!(
            "macOS 打开失败，{}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn no_overwrites() -> Result<()> {
        let d = tempfile::tempdir()?;
        let root = d.path();
        let mut p = Photo {
            id: String::new(),
            taken: "2026-06-13".into(),
            name: "DSC00001.ARW".into(),
            size: 4,
        };
        let save = |bytes: &[u8], p: &Photo| {
            let mut f = stage(root)?;
            f.write_all(bytes)?;
            finish(root, f, p)
        };
        let a = save(b"ABCD", &p)?;
        assert_eq!(save(b"ABCD", &p)?, a);
        assert_ne!(save(b"ABCE", &p)?, a);
        assert_eq!(fs::read(local(root, &a)?)?, b"ABCD");
        assert!(save(b"bad", &p).is_err());
        p.name = "../bad.ARW".into();
        assert!(save(b"ABCD", &p).is_err());
        assert!(local(root, "2026-06-13/../../bad.ARW").is_err());
        assert_eq!(list(root)?.len(), 2);
        Ok(())
    }
}
