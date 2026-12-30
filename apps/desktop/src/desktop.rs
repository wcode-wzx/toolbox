use crate::registry::{Registry, Shared};
use serde::Serialize;
use std::{sync::Mutex, time::Duration};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;

const TRAY_ID: &str = "toolbox";

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        if window.label() != "main" {
            return;
        }
        api.prevent_close();
        crate::native::hidden(window.app_handle());
        // Keep the window available if a busy plugin vetoes the fallback exit.
        if window.app_handle().tray_by_id(TRAY_ID).is_none() || window.hide().is_err() {
            window.app_handle().exit(0);
        }
    }
}

type TrayRows = (Vec<MenuItem<tauri::Wry>>, Vec<String>);

fn create_tray(app: &AppHandle) -> tauri::Result<TrayRows> {
    let menu = Menu::new(app)?;
    let show = MenuItem::with_id(app, "show-main", "打开 Toolbox", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit-app", "退出 Toolbox", true, None::<&str>)?;
    menu.append(&show)?;
    let previous = {
        let registry = app.state::<Shared>();
        let registry = registry.lock().unwrap();
        registry.tray_labels(&registry.statuses())
    };
    let mut rows = Vec::new();
    for label in &previous {
        let item = MenuItem::new(app, label, false, None::<&str>)?;
        menu.append(&item)?;
        rows.push(item);
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&quit)?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tauri::include_image!("icons/icon.png"))
        .tooltip("Toolbox")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show-main" => show_main(app),
            "quit-app" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok((rows, previous))
}

// Keep publishing even when tray creation failed. Never call the UI with a registry lock.
fn publish(handle: AppHandle, (rows, mut previous): TrayRows, rx: std::sync::mpsc::Receiver<()>) {
    let mut last = std::collections::BTreeMap::new();
    std::thread::spawn(move || loop {
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(()) => std::thread::sleep(Duration::from_millis(60)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => break,
        }
        let _ = rx.try_recv();
        let Some(shared) = handle.try_state::<Shared>() else {
            break;
        };
        let Ok(registry) = shared.lock() else { break };
        if registry.is_exiting() {
            continue;
        }
        let mut statuses = registry.statuses();
        if let Some(s) = handle.state::<crate::optional::Addon>().status() {
            statuses.insert(crate::optional::ID, s);
        }
        let labels = registry.tray_labels(&statuses);
        drop(registry);
        #[cfg(target_os = "macos")]
        if statuses.get("keyshare") != last.get("keyshare") {
            crate::native::keyshare::status_changed(&handle, statuses.get("keyshare"));
        }
        if statuses != last && handle.emit("host:status", &statuses).is_ok() {
            last = statuses;
        }
        for ((row, old), label) in rows.iter().zip(&mut previous).zip(labels) {
            if label != *old && row.set_text(&label).is_ok() {
                *old = label;
            }
        }
    });
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let (signal, rx) = plugin_api::StatusSignal::channel();
    app.manage(signal);
    crate::updates::setup(app)?;
    let mut registry = Registry::load(app.path().app_config_dir()?.join("plugins.json"));
    let ready = registry.startup(app.handle());
    app.manage(Mutex::new(registry));
    let tray = create_tray(app.handle()).map_err(|e| eprintln!("无法创建系统托盘，{e}"));
    if tray.is_err() || !ready || !std::env::args().any(|arg| arg == "--autostart") {
        show_main(app.handle());
    }
    publish(app.handle().clone(), tray.unwrap_or_default(), rx);
    Ok(())
}

#[derive(Serialize)]
pub struct StartupSettings {
    autostart: bool,
    tray: bool,
}

#[tauri::command]
pub fn host_startup_settings(app: AppHandle) -> Result<StartupSettings, String> {
    Ok(StartupSettings {
        autostart: app
            .autolaunch()
            .is_enabled()
            .map_err(|e| format!("读取登录启动设置失败：{e}"))?,
        tray: app.tray_by_id(TRAY_ID).is_some(),
    })
}

#[tauri::command]
pub fn host_set_autostart(app: AppHandle, enabled: bool) -> Result<StartupSettings, String> {
    let launcher = app.autolaunch();
    if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    }
    .map_err(|e| format!("修改登录启动设置失败：{e}"))?;
    host_startup_settings(app)
}
