#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use toolbox_desktop::{desktop, registry};

use tauri::{Emitter, Manager, RunEvent};

fn main() {
    let app = toolbox_desktop::optional::protocol(tauri::Builder::default())
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|arg| arg == "--autostart") {
                desktop::show_main(app);
            }
        }))
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg("--autostart")
                .build(),
        )
        .setup(desktop::setup)
        .on_window_event(desktop::on_window_event)
        .invoke_handler(toolbox_desktop::route)
        .build(tauri::generate_context!())
        .expect("启动 Toolbox 失败");

    app.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => desktop::show_main(app),
        RunEvent::ExitRequested { api, .. } => {
            let result = app.state::<registry::Shared>().lock().unwrap().can_exit();
            if let Err(error) = result {
                api.prevent_exit();
                desktop::show_main(app);
                let _ = app.emit("host:exit-blocked", error);
            }
        }
        RunEvent::Exit => {
            app.state::<toolbox_desktop::optional::Addon>().shutdown();
            app.state::<registry::Shared>().lock().unwrap().shutdown()
        }
        _ => {}
    });
}
