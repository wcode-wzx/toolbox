// The camera worker serializes capture and manual handoff. A successful open
// means macOS accepted the request, not that PixCake imported a photo.
use crate::{library, App, Result};
use serde::Serialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Default, Clone, Serialize)]
pub(super) struct PixCake {
    pub live: bool,
    pub project: String,
    pub sent: usize,
    pub error: String,
    #[serde(skip)]
    files: HashSet<String>,
}

pub(super) fn validate(name: &str) -> Result<()> {
    if name.trim().is_empty()
        || name.trim() != name
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || name.chars().count() > 60
    {
        return Err("请输入有效的项目名称（最多 60 个字符，不能含路径分隔符或首尾句点）".into());
    }
    Ok(())
}

impl App {
    pub(super) fn set_link(&self, enabled: bool, name: &str) -> Result<()> {
        let mut s = self.status.lock().unwrap();
        if !enabled {
            s.pixcake = PixCake::default();
            return Ok(());
        }
        if !s.auto || s.info.is_none() || s.browsing {
            return Err("请先连接相机并开启自动同步".into());
        }
        validate(name)?;
        if !s.pixcake.project.is_empty() && s.pixcake.project != name {
            return Err("请先结束当前像素蛋糕项目".into());
        }
        s.pixcake.project = name.into();
        s.pixcake.live = true;
        s.pixcake.error.clear();
        Ok(())
    }

    pub(super) fn send_photos(&self, ids: &[String], name: Option<&str>, live: bool) -> Result<()> {
        let first = {
            let s = self.status.lock().unwrap();
            let link = &s.pixcake;
            if live && (!link.live || ids.first().is_some_and(|id| link.files.contains(id))) {
                return Ok(());
            }
            if link.sent == 0 {
                name.map(str::to_owned)
                    .or_else(|| (!link.project.is_empty()).then(|| link.project.clone()))
            } else {
                None
            }
        };
        handoff(&self.folder()?, ids, first.as_deref(), |paths| {
            let output = Command::new("/usr/bin/open")
                .args(["-b", "com.xiangtian.pixcakepc"])
                .args(paths)
                .output()?;
            if !output.status.success() {
                return Err("无法打开像素蛋糕，请检查是否已安装".into());
            }
            Ok(())
        })?;
        let mut s = self.status.lock().unwrap();
        if let Some(name) = first {
            s.pixcake.project = name;
        }
        if !s.pixcake.project.is_empty() {
            s.pixcake.sent += ids.len();
            s.pixcake.files.extend(ids.iter().cloned());
            s.pixcake.error.clear();
        }
        Ok(())
    }
}

fn handoff(
    root: &Path,
    ids: &[String],
    project: Option<&str>,
    open: impl FnOnce(&[PathBuf]) -> Result<()>,
) -> Result<()> {
    if ids.is_empty() {
        return Err("请先选择照片".into());
    }
    let files = ids
        .iter()
        .map(|id| library::local(root, id))
        .collect::<Result<Vec<_>>>()?;
    let Some(name) = project else {
        return open(&files);
    };
    validate(name)?;
    // Opening a folder from PixCake's home page uses its name for the new
    // project. Keep the first batch available after the asynchronous open.
    let base = root.join("PixCake");
    library::directory(&base)?;
    let session = tempfile::Builder::new()
        .prefix("session-")
        .tempdir_in(base)?;
    let folder = session.path().join(name);
    fs::create_dir(&folder)?;
    for source in files {
        let filename = source.file_name().ok_or("照片文件名无效")?;
        let mut dest = folder.join(filename);
        let mut n = 1;
        while dest.try_exists()? {
            dest = folder.join(format!("{n}-{}", filename.to_string_lossy()));
            n += 1;
        }
        fs::copy(source, dest)?;
    }
    open(&[folder])?;
    let _ = session.keep();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn named_batch_is_isolated_and_appends_use_originals() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let ids = ["2026-01-02/A.JPG".to_owned(), "2026-01-03/A.JPG".to_owned()];
        for id in &ids {
            let path = root.join(id);
            fs::create_dir(path.parent().unwrap())?;
            fs::write(path, id)?;
        }
        let mut created = PathBuf::new();
        handoff(root, &ids, Some("新项目 1"), |paths| {
            assert_eq!(paths.len(), 1);
            created = paths[0].clone();
            assert!(created.ends_with("新项目 1"));
            Ok(())
        })?;
        assert_eq!(fs::read_to_string(created.join("A.JPG"))?, ids[0]);
        assert_eq!(fs::read_to_string(created.join("1-A.JPG"))?, ids[1]);
        assert_eq!(library::list(root)?.len(), 2);
        handoff(root, &ids, None, |paths| {
            assert_eq!(paths, &[root.join(&ids[0]), root.join(&ids[1])]);
            Ok(())
        })?;
        assert!(handoff(root, &ids, Some("新项目 1"), |_| Err("模拟失败".into())).is_err());
        assert_eq!(fs::read_dir(root.join("PixCake"))?.count(), 1);
        assert!(created.exists());
        Ok(())
    }

    #[test]
    fn invalid_names_and_symlinks_never_reach_editor() -> Result<()> {
        for name in [
            "",
            ".",
            "..",
            "  ",
            "a/b",
            "a:b",
            "a\\b",
            ".hidden",
            "abc.",
            "a\nb",
            &"名".repeat(61),
        ] {
            assert!(validate(name).is_err());
        }
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::create_dir(root.join("2026-01-02"))?;
        fs::write(root.join("2026-01-02/A.JPG"), "test")?;
        std::os::unix::fs::symlink(root, root.join("PixCake"))?;
        assert!(handoff(
            root,
            &["2026-01-02/A.JPG".into()],
            Some("test"),
            |_| panic!()
        )
        .is_err());
        Ok(())
    }

    #[test]
    fn link_requires_sync_and_stops_on_disconnect() -> Result<()> {
        let app = App::default();
        assert!(app.set_link(true, "test").is_err());
        app.dispatch("demo", json!({}))?;
        assert!(!app.status.lock().unwrap().pixcake.live);
        app.set_link(true, "test")?;
        assert!(app.set_link(true, "other").is_err());
        app.status
            .lock()
            .unwrap()
            .pixcake
            .files
            .insert("duplicate".into());
        app.send_photos(&["duplicate".into()], None, true)?;
        app.dispatch("sync", json!({"enabled":false}))?;
        assert!(!app.status.lock().unwrap().pixcake.live);
        app.send_photos(&["disabled".into()], None, true)?;
        app.dispatch("disconnect", json!({}))?;
        assert!(app.status.lock().unwrap().pixcake.project.is_empty());
        Ok(())
    }
}
