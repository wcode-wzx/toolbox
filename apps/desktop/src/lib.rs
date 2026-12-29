pub mod desktop;
mod marketplace;
mod native;
pub mod optional;
pub mod registry;
pub mod updates;

pub fn route(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    if invoke.message.webview_ref().label() != "main" && invoke.message.command() != "host_optional"
    {
        invoke.resolver.reject("窗口未授权");
        return true;
    }
    let host: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        optional::host_optional,
        optional::host_import_optional,
        updates::host_updates,
        updates::host_apply_update,
        marketplace::host_store_catalog,
        marketplace::host_manage_package,
        marketplace::host_run_web_plugin,
        marketplace::host_open_github,
        registry::host_list_plugins,
        registry::host_runtime_status,
        registry::host_open_plugin,
        registry::host_configure_plugin,
        desktop::host_startup_settings,
        desktop::host_set_autostart,
    ];
    if invoke.message.command().starts_with("host_") {
        host(invoke)
    } else {
        registry::dispatch(invoke)
    }
}
