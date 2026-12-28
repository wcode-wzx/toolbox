// Keep authorization URLs, file selection and confirmation of sensitive actions
// out of the shared WebView. The caller cannot pass a browser destination.
use anyhow::{Result, ensure};
#[cfg(target_os = "macos")]
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::{path::PathBuf, process::Command};

pub fn confirm(title: &str, detail: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    let ok = MessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_title(title)
        .set_description(detail)
        .set_buttons(MessageButtons::OkCancelCustom("确认".into(), "取消".into()))
        .show()
        == MessageDialogResult::Custom("确认".into());
    #[cfg(target_os = "linux")]
    let ok = Command::new("/usr/bin/zenity")
        .args([
            "--question",
            "--no-markup",
            "--default-cancel",
            "--title",
            title,
            "--text",
            detail,
        ])
        .status()?
        .success();
    ensure!(ok, "已取消操作");
    Ok(())
}

pub fn choose(kind: &str) -> Result<Option<PathBuf>> {
    ensure!(
        matches!(kind, "client" | "folder" | "export"),
        "选择类型无效"
    );
    #[cfg(target_os = "macos")]
    {
        let dialog = FileDialog::new();
        Ok(match kind {
            "export" => dialog.set_file_name("codex-account.json").save_file(),
            "client" => dialog.add_filter("应用", &["app"]).pick_file(),
            _ => dialog.pick_folder(),
        })
    }
    #[cfg(target_os = "linux")]
    {
        let mut dialog = Command::new("/usr/bin/zenity");
        dialog.arg("--file-selection");
        match kind {
            "export" => {
                dialog.args([
                    "--save",
                    "--confirm-overwrite",
                    "--filename=codex-account.json",
                ]);
            }
            "folder" => {
                dialog.arg("--directory");
            }
            _ => {}
        }
        let out = dialog.output()?;
        Ok(out
            .status
            .success()
            .then(|| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim_end())))
    }
}

pub fn browser(url: &str) -> Result<()> {
    ensure!(
        url.starts_with("https://auth.openai.com/") && !url.chars().any(char::is_control),
        "登录地址无效"
    );
    #[cfg(target_os = "macos")]
    let opener = "/usr/bin/open";
    #[cfg(target_os = "linux")]
    let opener = "/usr/bin/xdg-open";
    ensure!(
        Command::new(opener).arg(url).output()?.status.success(),
        "无法打开默认浏览器"
    );
    Ok(())
}
