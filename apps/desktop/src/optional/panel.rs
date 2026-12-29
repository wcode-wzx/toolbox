use super::*;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering},
    OnceLock,
};
use tauri::{PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
const PANEL: &str = "optional-panel";
static HANDLE: OnceLock<AppHandle> = OnceLock::new();
static BOUND: AtomicI32 = AtomicI32::new(0);
static CONFLICT: AtomicBool = AtomicBool::new(false);
pub fn conflict() -> bool {
    CONFLICT.load(Ordering::SeqCst)
}
pub fn setup(app: &tauri::App) {
    let _ = HANDLE.set(app.handle().clone());
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn toolbox_bind(code: i32) -> i32;
    fn toolbox_focus(restore: i32);
}
fn focus(restore: bool) {
    #[cfg(target_os = "macos")]
    unsafe {
        toolbox_focus(i32::from(restore))
    }
}
fn register(value: &str) -> Result<(), String> {
    let code = match value {
        "off" => 0,
        "shift-v" => 1,
        "option-v" => 2,
        "option-c" => 3,
        _ => return Err("未知的快捷键".into()),
    };
    if BOUND.load(Ordering::SeqCst) != code {
        #[cfg(target_os = "macos")]
        if unsafe { toolbox_bind(code) } != 0 {
            return Err("快捷键注册失败，可能已被占用，请更换组合".into());
        }
        BOUND.store(code, Ordering::SeqCst);
    }
    CONFLICT.store(false, Ordering::SeqCst);
    Ok(())
}
pub fn bind(app: &AppHandle, value: String) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if value == "off" {
            close(&handle, false)
        }
        if register(&value).is_err() {
            CONFLICT.store(true, Ordering::SeqCst)
        }
    });
}
pub fn change(app: &AppHandle, value: String) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(register(&value));
    })
    .map_err(|_| "无法设置快捷键")?;
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "快捷键注册超时")?
}
#[no_mangle]
pub extern "C" fn toolbox_panel_pressed() {
    if let Some(app) = HANDLE.get() {
        let _ = show(app);
    }
}
pub fn close(app: &AppHandle, restore: bool) {
    if let Some(w) = app.get_webview_window(PANEL) {
        if restore {
            let _ = app.run_on_main_thread(|| focus(true));
        }
        let _ = w.destroy();
    }
}
pub fn show(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window(PANEL).is_some() {
        close(app, true);
        return Ok(());
    }
    let addon = app.state::<Addon>();
    let version = addon
        .ui
        .lock()
        .unwrap()
        .as_ref()
        .map(|(v, _)| v.clone())
        .ok_or("请先启动插件")?;
    app.run_on_main_thread(|| focus(false))
        .map_err(|_| "无法保存当前窗口")?;
    let window = WebviewWindowBuilder::new(
        app,
        PANEL,
        WebviewUrl::App(format!("index.html?panel={version}").into()),
    )
    .title("剪贴板")
    .inner_size(540., 430.)
    .center()
    .visible(false)
    .resizable(false)
    .always_on_top(true)
    .decorations(false)
    .skip_taskbar(true)
    .build()
    .map_err(|_| "无法打开快捷面板")?;
    if let Ok(cursor) = app.cursor_position() {
        if let Ok(Some(screen)) = app.monitor_from_point(cursor.x, cursor.y) {
            let area = screen.work_area();
            if let Ok(size) = window.outer_size() {
                let _ = window.set_position(PhysicalPosition::new(
                    area.position.x + (area.size.width as i32 - size.width as i32) / 2,
                    area.position.y + (area.size.height as i32 - size.height as i32) / 2,
                ));
            }
        }
    }
    let handle = app.clone();
    window.on_window_event(move |e| {
        if matches!(e, tauri::WindowEvent::Focused(false)) {
            close(&handle, false)
        }
    });
    window
        .show()
        .and_then(|_| window.set_focus())
        .map_err(|_| "打开快捷面板失败".into())
}
