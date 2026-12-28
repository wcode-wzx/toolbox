//! End-to-end check using the real desktop WebView and the embedded Vue build.
//! A separate binary keeps the test exit commands out of the production router.
#[cfg(target_os = "macos")]
fn main() {
    use std::time::Duration;
    use tauri::{webview::PageLoadEvent, Manager};
    use toolbox_desktop::{desktop, registry::Shared};

    let distribution = std::env::var("TOOLBOX_TEST_SOURCE").as_deref() == Ok("public");
    let root = tempfile::tempdir().unwrap();
    // Set HOME before starting any threads. Both dirs and the plugin read this
    // path on macOS. Never restore auto-connect profiles from the actual home.
    std::env::set_var("HOME", root.path());
    // The host may inherit overrides even when HOME is isolated.
    std::env::remove_var("CODEX_HOME");
    std::env::remove_var("CODEX_SQLITE_HOME");
    std::env::remove_var("XDG_DATA_HOME");
    let home = root.path().to_owned();
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = "app.toolbox.desktop.smoke".into();
    context.config_mut().app.windows[0].incognito = true;
    context.config_mut().app.windows[0].title = "Toolbox · 隔离测试".into();
    let app = tauri::Builder::default()
        .setup(move |app| {
            assert!(app.path().app_config_dir()?.starts_with(&home));
            let packages = app.path().app_data_dir()?.join("web-plugins");
            assert!(packages.starts_with(&home));
            if !distribution {
                plugin_store::fixtures::seed(packages, env!("CARGO_PKG_VERSION"));
            }
            desktop::setup(app)?;
            assert!(app.tray_by_id("toolbox").is_some());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(if distribution { 120 } else { 30 }));
                eprintln!("Toolbox smoke test timed out");
                std::process::exit(2);
            });
            Ok(())
        })
        .on_window_event(desktop::on_window_event)
        .invoke_handler(|invoke| match invoke.message.command() {
            "smoke_close" => {
                let handle = invoke.message.webview().app_handle().clone();
                let window = handle.get_webview_window("main").unwrap();
                window.close().unwrap();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        std::thread::sleep(Duration::from_millis(50));
                        if matches!(window.is_visible(), Ok(false)) {
                            desktop::show_main(&handle);
                            invoke.resolver.resolve(true);
                            return;
                        }
                    }
                    invoke.resolver.reject("未隐藏窗口");
                });
                true
            }

            "smoke_pass" | "smoke_fail" => {
                let ok = invoke.message.command() == "smoke_pass";
                eprintln!(
                    "{} {:?}",
                    invoke.message.command(),
                    invoke.message.payload()
                );
                invoke
                    .message
                    .webview()
                    .app_handle()
                    .exit(if ok { 0 } else { 1 });
                true
            }
            _ => {
                eprintln!("invoke {}", invoke.message.command());
                toolbox_desktop::route(invoke)
            }
        })
        .on_page_load(move |view, page| {
            eprintln!("page {:?}", page.event());
            if matches!(page.event(), PageLoadEvent::Finished) {
                let script = if distribution {
                    include_str!("distribution.js")
                } else {
                    include_str!("smoke.js")
                };
                view.eval(script).unwrap();
            }
        })
        .build(context)
        .unwrap();
    let code = app.run_return(|app, event| {
        if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
            app.state::<Shared>().lock().unwrap().can_exit().unwrap();
        }
        if matches!(event, tauri::RunEvent::Exit) {
            app.state::<Shared>().lock().unwrap().shutdown();
        }
    });
    drop(root);
    std::process::exit(code);
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This isolated WebKit smoke check is macOS only.");
}
