use super::*;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering},
    OnceLock,
};
use tauri::{Monitor, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
const PANEL: &str = "optional-panel";
const COMPACT: u32 = 540;
const EXPANDED: u32 = 760;
const HEIGHT: u32 = 448;

#[derive(Default, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Position {
    #[default]
    Center,
    Cursor,
    Remember,
}
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Appearance {
    transparency: u8,
    position: Position,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            transparency: 16,
            position: Position::Center,
        }
    }
}
#[derive(Default, Clone, Copy, Deserialize, Serialize)]
pub(super) struct Preferences {
    appearance: Appearance,
    center: Option<(i32, i32)>,
}
impl Preferences {
    pub(super) fn load(root: &Path) -> Self {
        fs::read(root.join("data/panel.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Self>(&data).ok())
            .filter(|p| p.appearance.transparency <= 45)
            .unwrap_or_default()
    }
    fn save(&self, root: &Path) -> Result<(), String> {
        atomic(
            &root.join("data/panel.json"),
            &serde_json::to_vec(self).map_err(|_| "外观设置无效")?,
            false,
        )
    }
}

// Only the host chooses dimensions and coordinates. Keep the whole panel on
// the usable part of the chosen display, including negative display origins.
fn axis(start: i32, available: u32, size: u32, center: Option<i32>) -> i32 {
    let offset = available.saturating_sub(size) as i32;
    center.map_or(start + offset / 2, |c| {
        c.saturating_sub((size / 2) as i32)
            .clamp(start, start + offset)
    })
}
fn place(
    window: &WebviewWindow,
    screen: &Monitor,
    expanded: bool,
    center: Option<(i32, i32)>,
) -> Result<(), String> {
    let area = screen.work_area();
    let scaled = |n: u32| (n as f64 * screen.scale_factor()).round() as u32;
    let size = PhysicalSize::new(
        scaled(if expanded { EXPANDED } else { COMPACT }).min(area.size.width),
        scaled(HEIGHT).min(area.size.height),
    );
    let position = PhysicalPosition::new(
        axis(
            area.position.x,
            area.size.width,
            size.width,
            center.map(|p| p.0),
        ),
        axis(
            area.position.y,
            area.size.height,
            size.height,
            center.map(|p| p.1),
        ),
    );
    if window.outer_size().ok() != Some(size) {
        window.set_size(size).map_err(|_| "调整面板大小失败")?;
    }
    window
        .set_position(position)
        .map_err(|_| "调整面板位置失败".into())
}
fn midpoint(window: &WebviewWindow) -> Option<(i32, i32)> {
    let p = window.outer_position().ok()?;
    let s = window.outer_size().ok()?;
    Some((p.x + (s.width / 2) as i32, p.y + (s.height / 2) as i32))
}

pub(super) fn configure(addon: &Addon, action: &Value) -> Result<(), String> {
    let appearance: Appearance =
        serde_json::from_value(action["appearance"].clone()).map_err(|_| "外观设置无效")?;
    if appearance.transparency > 45 {
        return Err("背景透明度超出范围".into());
    }
    let mut current = addon.panel.lock().unwrap();
    let next = Preferences {
        appearance,
        center: current
            .center
            .filter(|_| appearance.position == Position::Remember),
    };
    next.save(&addon.root)?;
    *current = next;
    Ok(())
}

pub(super) fn resize(window: &WebviewWindow, action: &Value) -> Result<(), String> {
    let expanded = action["expanded"].as_bool().ok_or("面板布局无效")?;
    let screen = window
        .current_monitor()
        .ok()
        .flatten()
        .ok_or("无法获取显示器")?;
    place(window, &screen, expanded, midpoint(window))
}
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
        let addon = app.state::<Addon>();
        let remember = addon.panel.lock().unwrap().appearance.position == Position::Remember;
        if remember {
            if let Some(center) = midpoint(&w) {
                let mut current = addon.panel.lock().unwrap();
                if current.center != Some(center)
                    && current.appearance.position == Position::Remember
                {
                    current.center = Some(center);
                    let _ = current.save(&addon.root);
                }
            }
        }
        let _ = w.destroy();
        if restore {
            let _ = app.run_on_main_thread(|| focus(true));
        }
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
    let prefs = *addon.panel.lock().unwrap();
    let transparency = prefs.appearance.transparency;
    let position = match prefs.appearance.position {
        Position::Center => "center",
        Position::Cursor => "cursor",
        Position::Remember => "remember",
    };
    let builder = WebviewWindowBuilder::new(
        app,
        PANEL,
        WebviewUrl::App(
            format!("panel.html?panel={version}&transparency={transparency}&position={position}")
                .into(),
        ),
    )
    .title("剪贴板")
    .inner_size(COMPACT as f64, HEIGHT as f64)
    .center()
    .visible(false)
    .resizable(false)
    .always_on_top(true)
    .decorations(false)
    .transparent(true)
    .skip_taskbar(true);
    #[cfg(target_os = "macos")]
    let builder = builder.effects(
        tauri::window::EffectsBuilder::new()
            .effect(tauri::window::Effect::Popover)
            .state(tauri::window::EffectState::Active)
            .radius(18.)
            .build(),
    );
    let window = builder.build().map_err(|_| "无法打开快捷面板")?;
    let cursor = app.cursor_position().ok().map(|p| (p.x as i32, p.y as i32));
    let center = match prefs.appearance.position {
        Position::Center => None,
        Position::Cursor => cursor,
        Position::Remember => prefs.center,
    };
    let monitor = |(x, y): (i32, i32)| app.monitor_from_point(x as f64, y as f64).ok().flatten();
    let target = center.and_then(monitor);
    let anchor = target.as_ref().and(center);
    if let Some(screen) = target
        .or_else(|| cursor.and_then(monitor))
        .or_else(|| window.current_monitor().ok().flatten())
    {
        let _ = place(&window, &screen, false, anchor);
    }
    let handle = app.clone();
    window.on_window_event(move |e| {
        if matches!(e, tauri::WindowEvent::Focused(false)) {
            close(&handle, false)
        }
    });
    if window.show().and_then(|_| window.set_focus()).is_err() {
        close(app, true);
        return Err("打开快捷面板失败".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_respects_work_area() {
        assert_eq!(axis(-1920, 1920, 540, None), -1230);
        assert_eq!(axis(-1920, 1920, 760, Some(-12)), -760);
        assert_eq!(axis(-1920, 1920, 760, Some(-1920)), -1920);
        assert_eq!(axis(48, 800, 448, Some(400)), 176);
        assert_eq!(axis(20, 400, 448, Some(220)), 20);
        assert_eq!(axis(0, 1440, 760, Some(720)), 340);
    }
    #[test]
    fn appearance_is_local_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::load(dir.path());
        assert_eq!(prefs.appearance.transparency, 16);
        prefs.appearance.transparency = 45;
        prefs.appearance.position = Position::Remember;
        prefs.center = Some((-140, 500));
        prefs.save(dir.path()).unwrap();
        let saved = Preferences::load(dir.path());
        assert_eq!(saved.appearance.transparency, 45);
        assert_eq!(saved.center, prefs.center);
        prefs.appearance.transparency = 90;
        prefs.save(dir.path()).unwrap();
        assert_eq!(Preferences::load(dir.path()).appearance.transparency, 16);
    }
}
