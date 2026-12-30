//! Only compiled adapters have handlers. Catalog entries alone grant no access.
use crate::native;
use plugin_api::{PluginManifest, PluginRuntime, PluginStatus};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{ipc::Invoke, AppHandle, Manager, State, Wry};

type Handler = Arc<dyn Fn(Invoke<Wry>) -> bool + Send + Sync>;
type Factory = fn(&AppHandle) -> Box<dyn PluginRuntime>;

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Options {
    enabled: bool,
    startup: bool,
}

#[derive(Clone, Serialize)]
pub struct PluginInfo {
    #[serde(flatten)]
    manifest: PluginManifest,
    available: bool,
    #[serde(flatten)]
    options: Options,
    started: bool,
    status: Option<PluginStatus>,
    error: Option<String>,
}

struct Plugin {
    info: PluginInfo,
    implementation: Option<(Factory, Handler)>,
    runtime: Option<Box<dyn PluginRuntime>>,
    default_startup: fn() -> bool,
}

impl Plugin {
    fn catalog(manifest: PluginManifest) -> Self {
        Self {
            info: PluginInfo {
                manifest,
                available: false,
                options: Options {
                    enabled: false,
                    startup: false,
                },
                started: false,
                status: None,
                error: None,
            },
            implementation: None,
            runtime: None,
            default_startup: || false,
        }
    }

    fn builtin(
        manifest: PluginManifest,
        factory: Factory,
        handler: Handler,
        default_startup: fn() -> bool,
    ) -> Self {
        let available = manifest.supports_current_platform();
        let mut plugin = Self::catalog(manifest);
        plugin.info.available = available;
        plugin.info.options = Options {
            enabled: available,
            startup: false,
        };
        plugin.default_startup = default_startup;
        plugin.implementation = Some((factory, handler));
        plugin
    }

    fn start(&mut self, app: &AppHandle) -> Result<(), String> {
        if !self.info.available || !self.info.options.enabled {
            return Err("插件不可用或已停用".into());
        }
        if self.info.started {
            return Ok(());
        }
        let (factory, _) = self.implementation.as_ref().ok_or("插件尚未迁入")?;
        let runtime = self.runtime.get_or_insert_with(|| factory(app));
        let result = runtime.start();
        self.info.error = result.as_ref().err().cloned();
        self.info.started = result.is_ok();
        result
    }

    fn stop(&mut self) {
        if let Some(runtime) = &mut self.runtime {
            runtime.shutdown();
        }
        self.info.started = false;
        self.info.error = None;
    }

    fn status(&self) -> Option<PluginStatus> {
        self.runtime
            .as_ref()
            .filter(|_| self.info.started)
            .map(|runtime| runtime.status())
    }

    fn tray_label(&self, status: Option<&PluginStatus>) -> String {
        let state = if !self.info.available {
            "未安装".into()
        } else if !self.info.options.enabled {
            "已停用".to_string()
        } else if self.info.error.is_some() {
            "启动失败".into()
        } else if let Some(status) = status {
            match status {
                PluginStatus::Idle => "空闲".into(),
                PluginStatus::Running(s) | PluginStatus::Busy(s) | PluginStatus::Error(s) => {
                    s.clone()
                }
            }
        } else {
            "未启动".into()
        };
        format!("{}　{state}", self.info.manifest.name)
    }
}

fn builtins() -> Vec<Plugin> {
    native::IDS
        .into_iter()
        .map(|id| {
            let manifest = native::manifest(id);
            if !native::supported(id) {
                return Plugin::catalog(manifest);
            }
            let factory: Factory = match id {
                "proxygo" => native::proxygo,
                "frameport" => native::frameport,
                "codex" => native::codex,
                "cache" => native::cache,
                "keyshare" => native::keyshare,
                "health" => native::health,
                _ => unreachable!(),
            };
            Plugin::builtin(
                manifest,
                factory,
                Arc::new(native::dispatch),
                if id == "proxygo" {
                    native::proxy_startup
                } else {
                    || false
                },
            )
        })
        .collect()
}

#[derive(Default)]
pub struct Registry {
    plugins: Vec<Plugin>,
    path: PathBuf,
    saved: BTreeMap<String, Options>,
    load_error: Option<String>,
    shutting_down: bool,
    installing_host: bool,
}

pub type Shared = Mutex<Registry>;

impl Registry {
    pub fn is_exiting(&self) -> bool {
        self.shutting_down || self.installing_host
    }
    pub fn load(path: PathBuf) -> Self {
        let mut registry = Self {
            plugins: builtins(),
            path,
            ..Default::default()
        };
        let saved = match fs::read(&registry.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        };
        match saved {
            Ok(saved) => registry.saved = saved,
            Err(e) => {
                registry.load_error = Some(format!(
                    "无法读取 {}，已暂停启动和写入，请检查后重启。{e}",
                    registry.path.display()
                ))
            }
        }
        for plugin in &mut registry.plugins {
            if plugin.info.available {
                if registry.load_error.is_some() {
                    plugin.info.options.enabled = false;
                    plugin.info.error.clone_from(&registry.load_error);
                } else if let Some(options) = registry.saved.get(plugin.info.manifest.id) {
                    plugin.info.options = *options;
                }
            }
        }
        registry
    }

    // The legacy preference schema remains readable. Snapshot the two
    // non-secret switches once, without reading plugin databases or tokens.
    fn snapshot_legacy(&self) -> Result<(), String> {
        if self.load_error.is_some() || self.saved.is_empty() {
            return Ok(());
        }
        let backup = self.path.with_file_name("plugins.before-native-v1.json");
        if backup.exists() {
            return Ok(());
        }
        let saved: BTreeMap<_, _> = self
            .saved
            .iter()
            .filter(|(id, _)| native::IDS.contains(&id.as_str()))
            .collect();
        toolbox_updater::atomic(
            &backup,
            &serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?,
            false,
        )
    }

    pub fn startup(&mut self, app: &AppHandle) -> bool {
        let mut ok = self.load_error.is_none();
        if let Err(e) = self.snapshot_legacy() {
            eprintln!("插件偏好快照失败 {e}");
            ok = false;
        }
        for plugin in &mut self.plugins {
            if native::IDS.contains(&plugin.info.manifest.id)
                && app
                    .state::<native::Hub>()
                    .slot(plugin.info.manifest.id)
                    .removed()
            {
                plugin.info.available = false;
            }
            if !plugin.info.available || !plugin.info.options.enabled {
                continue;
            }
            if !self.saved.contains_key(plugin.info.manifest.id) {
                plugin.info.options.startup = (plugin.default_startup)();
            }
            if plugin.info.options.startup {
                ok &= plugin.start(app).is_ok();
            }
        }
        ok
    }

    pub fn statuses(&self) -> BTreeMap<&'static str, PluginStatus> {
        self.plugins
            .iter()
            .filter_map(|p| Some((p.info.manifest.id, p.status()?)))
            .collect()
    }

    pub fn tray_labels(&self, statuses: &BTreeMap<&str, PluginStatus>) -> Vec<String> {
        self.plugins
            .iter()
            .filter(|p| {
                (p.info.available || crate::native::IDS.contains(&p.info.manifest.id))
                    && p.info.manifest.background
            })
            .map(|p| p.tray_label(statuses.get(p.info.manifest.id)))
            .collect()
    }

    pub fn native_presence(&mut self, id: &str, installed: bool) {
        if let Some(p) = self.plugins.iter_mut().find(|p| p.info.manifest.id == id) {
            if !installed {
                p.stop();
            }
            p.info.available = installed;
        }
    }
    pub fn check_idle(&self) -> Result<(), String> {
        for p in &self.plugins {
            if let Some(runtime) = &p.runtime {
                runtime.can_shutdown()?;
            }
        }
        Ok(())
    }
    pub fn begin_install(&mut self) -> Result<(), String> {
        if self.is_exiting() {
            return Err("正在退出或更新".into());
        }
        self.check_idle()?;
        self.installing_host = true;
        Ok(())
    }
    pub fn finish_install(&mut self, restart: bool) {
        self.installing_host = false;
        self.shutting_down = restart;
    }
    pub fn can_exit(&mut self) -> Result<(), String> {
        if self.installing_host {
            return Err("正在替换主程序，请稍候".into());
        }
        self.check_idle()?;
        self.shutting_down = true;
        Ok(())
    }

    pub fn shutdown(&mut self) {
        self.shutting_down = true;
        for plugin in self.plugins.iter_mut().rev() {
            plugin.stop();
        }
    }

    fn plugin_mut(&mut self, id: &str) -> Result<&mut Plugin, String> {
        if self.is_exiting() {
            return Err("Toolbox 正在退出".into());
        }
        self.plugins
            .iter_mut()
            .find(|p| p.info.manifest.id == id && p.info.available)
            .ok_or_else(|| "插件尚未迁入或当前平台不支持".into())
    }

    fn configure(&mut self, id: &str, options: Options) -> Result<(), String> {
        if let Some(e) = &self.load_error {
            return Err(e.clone());
        }
        let plugin = self.plugin_mut(id)?;
        if !options.enabled {
            if let Some(runtime) = &plugin.runtime {
                runtime.can_shutdown()?;
            }
        }
        let mut saved = self.saved.clone();
        saved.insert(id.to_string(), options);
        let dir = self.path.parent().ok_or("插件设置路径无效")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(tmp.as_file(), &saved).map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        tmp.persist(&self.path)
            .map_err(|e| format!("保存插件设置失败，{e}"))?;
        self.saved = saved;
        let plugin = self.plugin_mut(id)?;
        if !options.enabled {
            plugin.stop();
        }
        plugin.info.options = options;
        Ok(())
    }

    pub(crate) fn installed(&self) -> Vec<PluginManifest> {
        self.plugins
            .iter()
            .filter(|p| p.info.available)
            .map(|p| p.info.manifest.clone())
            .collect()
    }

    fn handler(&mut self, command: &str) -> Result<Handler, String> {
        let (id, _) = command.split_once('_').ok_or("缺少插件命名空间")?;
        let plugin = self.plugin_mut(id)?;
        if !plugin.info.options.enabled || !plugin.info.started {
            return Err("插件未启动或已停用".into());
        }
        if !plugin_api::permissions::allows(&plugin.info.manifest, command) {
            return Err("命令未声明或插件权限不足".into());
        }
        Ok(plugin
            .implementation
            .as_ref()
            .ok_or("未注册插件")?
            .1
            .clone())
    }
}

#[tauri::command]
pub async fn host_list_plugins(app: AppHandle) -> Result<Vec<serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(move || list_plugins(&app))
        .await
        .map_err(|_| "读取插件列表失败")?
}
fn list_plugins(app: &AppHandle) -> Result<Vec<serde_json::Value>, String> {
    let registry = app.state::<Shared>();
    let mut plugins: Vec<_> = registry
        .lock()
        .map_err(|_| "插件状态不可用")?
        .plugins
        .iter()
        .map(|p| {
            serde_json::json!(PluginInfo {
                status: p.status(),
                ..p.info.clone()
            })
        })
        .collect();
    let hub = app.state::<native::Hub>();
    for row in &mut plugins {
        for id in native::IDS {
            if row["id"] == id {
                let slot = hub.slot(id);
                row["version"] = slot.version().into();
                row["native"] = true.into();
                if slot.removed() {
                    row["available"] = false.into();
                }
            }
        }
    }
    plugins.retain(|row| {
        !native::IDS
            .iter()
            .any(|&id| row["id"] == id && hub.slot(id).removed())
    });
    // A damaged external install record must never prevent opening built-ins.
    if let Ok(library) = crate::marketplace::library(app) {
        for record in library.installed() {
            let p = &record.current;
            if plugins.iter().any(|row| row["id"] == p.id) {
                continue;
            }
            plugins.push(serde_json::json!({
                "id":p.id,"name":p.name,"version":p.version,"description":p.description,
                "entry":null,"external":true,"available":true,"enabled":record.enabled,
                "platforms":p.platforms,"capabilities":[],"startup":false,"started":false,"background":false,"error":null
            }));
        }
    }
    plugins.retain(|p| p["id"] != crate::optional::ID);
    if let Some(row) = app.state::<crate::optional::Addon>().plugin() {
        plugins.push(row)
    }
    Ok(plugins)
}

#[tauri::command]
pub fn host_runtime_status(
    app: AppHandle,
    registry: State<'_, Shared>,
) -> Result<BTreeMap<&'static str, PluginStatus>, String> {
    let mut statuses = registry.lock().map_err(|_| "插件状态不可用")?.statuses();
    if let Some(s) = app.state::<crate::optional::Addon>().status() {
        statuses.insert(crate::optional::ID, s);
    }
    Ok(statuses)
}

#[tauri::command]
pub async fn host_open_plugin(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if id == crate::optional::ID {
            return app.state::<crate::optional::Addon>().open(&app);
        }
        let result = app
            .state::<Shared>()
            .lock()
            .map_err(|_| "插件状态不可用")?
            .plugin_mut(&id)?
            .start(&app);
        app.state::<plugin_api::StatusSignal>().notify();
        result
    })
    .await
    .map_err(|_| "启动插件失败")?
}

#[tauri::command]
pub fn host_configure_plugin(
    app: AppHandle,
    registry: State<'_, Shared>,
    id: String,
    enabled: bool,
    startup: bool,
) -> Result<(), String> {
    let result = registry
        .lock()
        .map_err(|_| "插件状态不可用")?
        .configure(&id, Options { enabled, startup });
    app.state::<plugin_api::StatusSignal>().notify();
    result
}

pub fn dispatch(invoke: Invoke<Wry>) -> bool {
    let view = invoke.message.webview();
    let handler = view
        .state::<Shared>()
        .lock()
        .map_err(|_| "插件状态不可用".to_string())
        .and_then(|mut r| r.handler(invoke.message.command()));
    match handler {
        Ok(handler) => handler(invoke),
        Err(message) => {
            invoke.resolver.reject(message);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_matches_compiled_manifests_and_permissions() {
        let index = plugin_store::Registry::parse(plugin_store::BUNDLED).unwrap();
        assert_eq!(
            index
                .plugins
                .iter()
                .filter(|p| p.runtime == plugin_store::Runtime::Builtin)
                .count(),
            builtins().len()
        );
        for plugin in builtins() {
            let local = plugin.info.manifest;
            let entry = index.plugins.iter().find(|p| p.id == local.id).unwrap();
            assert_eq!(entry.name, local.name);
            assert_eq!(entry.version.to_string(), local.version);
            assert_eq!(entry.description, local.description);
            assert_eq!(entry.platforms, local.platforms);
            assert_eq!(entry.capabilities, local.capabilities);
            assert_eq!(entry.background, local.background);
        }
        let mut cache = native::manifest("cache");
        assert!(plugin_api::permissions::allows(&cache, "cache_clean"));
        cache.capabilities.retain(|c| *c != "cache-cleanup");
        assert!(plugin_api::permissions::allows(&cache, "cache_scan"));
        for cmd in [
            "cache_clean",
            "cache_unknown",
            "proxygo_overview",
            "host_open_plugin",
        ] {
            assert!(!plugin_api::permissions::allows(&cache, cmd));
        }
    }

    #[test]
    fn unique_namespaces_and_gated_routing() {
        let dir = tempfile::tempdir().unwrap();
        let mut registry = Registry::load(dir.path().join("plugins.json"));
        let mut ids = std::collections::HashSet::new();
        for p in &registry.plugins {
            let id = p.info.manifest.id;
            assert!(ids.insert(id) && !id.contains('_') && id != "host");
        }
        for cmd in [
            "list_hosts",
            "unknown_test",
            "frameport_action",
            "codex_action",
            "proxygo_list_hosts",
            "health_action",
            "health_overview",
            "keyshare_connect",
            "keyshare_switch",
            "keyshare_clipboard",
            "cache_scan",
            "cache_clean",
            "cache_cancel",
            "cache_reveal",
        ] {
            assert!(registry.handler(cmd).is_err());
        }
        let info = &mut registry.plugins[0].info;
        info.available = true;
        info.started = true;
        info.options.enabled = true;
        assert!(registry.handler("proxygo_list_hosts").is_ok());
        registry
            .configure(
                "proxygo",
                Options {
                    enabled: false,
                    startup: true,
                },
            )
            .unwrap();
        assert!(registry.handler("proxygo_list_hosts").is_err());
        let reloaded = Registry::load(registry.path);
        assert!(!reloaded.plugins[0].info.options.enabled);
    }

    #[test]
    fn local_tools_are_independent_of_proxygo_and_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let mut registry = Registry::load(dir.path().join("plugins.json"));
        let disabled = Options {
            enabled: false,
            startup: false,
        };
        if native::manifest("proxygo").supports_current_platform() {
            registry.configure("proxygo", disabled).unwrap();
        }
        for id in ["health", "cache"] {
            let plugin = registry.plugin_mut(id).unwrap();
            assert_eq!(plugin.info.manifest.entry, Some(id));
            assert!(plugin.info.options.enabled && !plugin.info.options.startup);
            plugin.info.started = true;
        }
        assert!(registry.handler("health_action").is_ok());
        assert!(registry.handler("health_overview").is_ok());
        registry.configure("health", disabled).unwrap();
        assert!(registry.handler("health_action").is_err());
        assert!(registry.handler("health_overview").is_err());
        assert!(registry.handler("cache_scan").is_ok());
        assert!(registry.handler("cache_clean").is_ok());
        assert!(registry.handler("cache_cancel").is_ok());
        registry.configure("cache", disabled).unwrap();
        assert!(registry.handler("cache_scan").is_err());
        assert!(registry.handler("cache_clean").is_err());
        assert!(registry.handler("cache_cancel").is_err());
        let mut reloaded = Registry::load(registry.path);
        for id in ["health", "cache"] {
            assert!(!reloaded.plugin_mut(id).unwrap().info.options.enabled);
        }
    }

    #[test]
    fn host_install_blocks_exit_and_failure_resumes_routing() {
        let mut registry = Registry::default();
        registry.begin_install().unwrap();
        assert!(registry.begin_install().is_err());
        assert!(registry.can_exit().is_err());
        registry.finish_install(false);
        assert!(!registry.is_exiting());
        registry.can_exit().unwrap();
        assert!(registry.begin_install().is_err());
    }

    #[test]
    fn busy_plugin_vetoes_exit_and_disable_without_losing_its_configuration() {
        struct Busy;
        impl PluginRuntime for Busy {
            fn start(&mut self) -> Result<(), String> {
                Ok(())
            }
            fn status(&self) -> PluginStatus {
                PluginStatus::Busy("传输中".into())
            }
            fn can_shutdown(&self) -> Result<(), String> {
                Err("传输中".into())
            }
            fn shutdown(&mut self) {
                panic!("busy plugin was stopped");
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let mut registry = Registry::load(dir.path().join("plugins.json"));
        let plugin = &mut registry.plugins[0];
        plugin.info.available = true;
        plugin.info.options.enabled = true;
        plugin.info.started = true;
        plugin.runtime = Some(Box::new(Busy));
        assert!(registry.tray_labels(&registry.statuses())[0].contains("传输中"));
        assert!(registry.can_exit().is_err());
        assert!(registry.begin_install().is_err());
        assert!(!registry.is_exiting());
        assert!(registry
            .configure(
                "proxygo",
                Options {
                    enabled: false,
                    startup: false
                }
            )
            .is_err());
        assert!(registry.handler("proxygo_list_hosts").is_ok());
        assert!(!registry.path.exists());
    }

    #[test]
    fn failed_preferences_write_keeps_plugin_available() {
        let dir = tempfile::tempdir().unwrap();
        let mut registry = Registry::load(dir.path().join("plugins.json"));
        registry.plugins[0].info.available = true;
        registry.plugins[0].info.options.enabled = true;
        fs::create_dir(&registry.path).unwrap();
        assert!(registry
            .configure(
                "proxygo",
                Options {
                    enabled: false,
                    startup: false
                }
            )
            .is_err());
        assert!(registry.plugins[0].info.options.enabled);
        assert!(registry.saved.is_empty());
    }

    #[test]
    fn migration_preserves_user_preferences_without_copying_unknown_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plugins.json");
        let original = r#"{"proxygo":{"enabled":false,"startup":true,"unknown":"private"}}"#;
        fs::write(&path, original).unwrap();
        let registry = Registry::load(path.clone());
        registry.snapshot_legacy().unwrap();
        let backup = dir.path().join("plugins.before-native-v1.json");
        let data = fs::read_to_string(&backup).unwrap();
        assert!(!data.contains("private"));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        fs::write(&path, r#"{"proxygo":{"enabled":true,"startup":false}}"#).unwrap();
        Registry::load(path).snapshot_legacy().unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), data);
    }

    #[test]
    fn damaged_settings_never_start_services_or_get_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plugins.json");
        fs::write(&path, "{").unwrap();
        let mut registry = Registry::load(path.clone());
        assert!(registry.plugins.iter().all(|p| !p.info.options.enabled));
        assert!(registry
            .configure(
                "proxygo",
                Options {
                    enabled: true,
                    startup: true
                }
            )
            .is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "{");
    }

    #[test]
    fn catalog_and_unsupported_platforms_ignore_saved_enabled_flag() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plugins.json");
        fs::write(&path, r#"{"codex":{"enabled":true,"startup":true}}"#).unwrap();
        let mut registry = Registry::load(path);
        let available = cfg!(all(
            any(target_os = "macos", target_os = "linux"),
            feature = "codex"
        ));
        assert_eq!(registry.plugin_mut("codex").is_ok(), available);
        assert_eq!(
            registry
                .plugins
                .iter()
                .find(|p| p.info.manifest.id == "codex")
                .unwrap()
                .info
                .options
                .enabled,
            available
        );
        assert!(registry.handler("codex_action").is_err());
        let mut manifest = native::manifest("proxygo");
        manifest.platforms.clear();
        let p = Plugin::builtin(manifest, native::proxygo, Arc::new(|_| false), || true);
        assert!(!p.info.available && !p.info.options.enabled);
    }
}
