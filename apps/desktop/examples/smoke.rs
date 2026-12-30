//! End-to-end check using the real desktop WebView and the embedded Vue build.
//! A separate binary keeps the test exit commands out of the production router.
#[cfg(target_os = "macos")]
fn main() {
    use std::time::Duration;
    use tauri::{webview::PageLoadEvent, Manager};
    use toolbox_desktop::{desktop, registry::Shared};

    let fixture = std::env::var_os("TOOLBOX_TEST_UPDATES").map(std::path::PathBuf::from);
    let optional = std::env::var_os("TOOLBOX_TEST_CLIPBOARD").map(std::path::PathBuf::from);
    let clip = optional.is_some();
    let next = optional.clone();
    let verify = optional.clone();
    static PANEL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let testing = fixture.is_some();
    let distribution = std::env::var("TOOLBOX_TEST_SOURCE").as_deref() == Ok("public");
    let root = tempfile::tempdir().unwrap();
    // Set HOME before starting any threads. Both dirs and the plugin read this
    // path on macOS. Never restore auto-connect profiles from the actual home.
    let home = fixture
        .as_ref()
        .map(|p| p.join("test-profile"))
        .unwrap_or_else(|| root.path().to_owned());
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);
    // The host may inherit overrides even when HOME is isolated.
    std::env::remove_var("CODEX_HOME");
    std::env::remove_var("CODEX_SQLITE_HOME");
    std::env::remove_var("XDG_DATA_HOME");

    let mut context = tauri::generate_context!();
    context.config_mut().identifier = "app.toolbox.desktop.smoke".into();
    context.config_mut().app.windows[0].incognito = true;
    context.config_mut().app.windows[0].title = "Toolbox · 隔离测试".into();
    let app = toolbox_desktop::optional::protocol(tauri::Builder::default())
        .setup(move |app| {
            assert!(app.path().app_config_dir()?.starts_with(&home));
            let packages = app.path().app_data_dir()?.join("web-plugins");
            assert!(packages.starts_with(&home));
            if let Some(path) = fixture.or(optional) {
                app.manage(toolbox_desktop::updates::Fixture(path));
            } else if !distribution {
                plugin_store::fixtures::seed(packages, env!("CARGO_PKG_VERSION"));
            }
            desktop::setup(app)?;
            if let Some(dir) = verify {
                // Exercise the offline importer without trusting a WebView-supplied path.
                let addon = app.state::<toolbox_desktop::optional::Addon>();
                let signed = dir.join("inbox/stable.json");
                let bytes = std::fs::read(&signed)?;
                let feed: toolbox_updater::Signed = serde_json::from_slice(&bytes)?;
                let name = &feed.feed.get("clipboard").unwrap().name;
                let tmp = tempfile::tempdir()?;
                let mut changed = std::fs::read(dir.join("inbox").join(name))?;
                changed[0] ^= 1;
                std::fs::write(tmp.path().join(name), changed)?;
                let path = tmp.path().join("stable.json");
                std::fs::write(&path, &bytes)?;
                assert!(addon.import(&path).is_err());
                let mut invalid = feed;
                invalid.feed.revision += 1;
                std::fs::write(&path, serde_json::to_vec(&invalid)?)?;
                assert!(addon.import(&path).is_err());
                addon.import(&signed).unwrap();
            }
            assert!(app.tray_by_id("toolbox").is_some());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(if distribution || testing {
                    120
                } else {
                    70
                }));
                eprintln!("Toolbox smoke test timed out");
                std::process::exit(2);
            });
            Ok(())
        })
        .on_window_event(desktop::on_window_event)
        .invoke_handler(move |invoke| match invoke.message.command() {
            "smoke_next" if clip => {
                let folder = next.as_ref().unwrap();
                std::fs::copy(folder.join("second.json"), folder.join("inbox/stable.json"))
                    .unwrap();
                invoke.resolver.resolve(true);
                true
            }
            "smoke_panel" if clip => {
                PANEL.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let app = invoke.message.webview().app_handle().clone();
                invoke.resolver.resolve(true);
                toolbox_desktop::optional::panel::close(&app, false);
                true
            }
            "smoke_panel_ready" if clip => {
                let closed = invoke
                    .message
                    .webview()
                    .app_handle()
                    .get_webview_window("optional-panel")
                    .is_none();
                invoke
                    .resolver
                    .resolve((PANEL.load(std::sync::atomic::Ordering::SeqCst), closed));
                true
            }
            "smoke_close" => {
                let handle = invoke.message.webview().app_handle().clone();
                let window = handle.get_webview_window("main").unwrap();
                window.close().unwrap();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        std::thread::sleep(Duration::from_millis(50));
                        if matches!(window.is_visible(), Ok(false)) {
                            // Give WebKit a turn to deliver the hide notification before reopening.
                            std::thread::sleep(Duration::from_millis(300));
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
                let script = if clip {
                    include_str!("clipboard.js")
                } else if testing {
                    include_str!("updates.js")
                } else if distribution {
                    include_str!("distribution.js")
                } else {
                    include_str!("smoke.js")
                };
                if testing {
                    let phase = std::env::var("TOOLBOX_TEST_PHASE").unwrap();
                    assert!(matches!(phase.as_str(), "install" | "rollback" | "recover"));
                    view.eval(format!("window.smokePhase='{phase}'")).unwrap();
                }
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
            app.state::<toolbox_desktop::optional::Addon>().shutdown();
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
