// The app owns the Carbon event target. Only the connected worker may switch.
use super::{Runtime, Slot};
use plugin_api::PluginStatus;
use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock, Weak,
};
use tauri::AppHandle;

static SLOT: OnceLock<Weak<Mutex<Slot>>> = OnceLock::new();
static CONFLICT: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn toolbox_keyshare_bind(enable: bool) -> i32;
    fn toolbox_keyshare_notice(remote: bool);
}

pub(super) fn setup(runtime: &Runtime) {
    SLOT.get_or_init(|| Arc::downgrade(&runtime.0));
}

pub(super) fn conflict() -> bool {
    CONFLICT.load(Ordering::Acquire)
}

#[no_mangle]
extern "C" fn toolbox_keyshare_switch() {
    let Some(slot) = SLOT.get().and_then(Weak::upgrade) else {
        return;
    };
    // Do not wait for IPC on the UI thread or start an idle plugin.
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(slot) = slot.lock() {
            if let Some(client) = &slot.client {
                let _ = client.request("keyshare_switch", Value::Null);
            }
        }
    });
}

// The tray publisher also observes worker errors, shutdown and plugin removal.
pub(crate) fn status_changed(app: &AppHandle, status: Option<&PluginStatus>) {
    let local = status == Some(&native_runtime::keyshare_local_status());
    let remote = status == Some(&native_runtime::keyshare_remote_status());
    if app
        .run_on_main_thread(move || {
            let failed = unsafe { toolbox_keyshare_bind(local) } != 0;
            CONFLICT.store(failed, Ordering::Release);
            unsafe { toolbox_keyshare_notice(remote) };
        })
        .is_err()
    {
        CONFLICT.store(local, Ordering::Release);
    }
}
