#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() -> Result<(), String> {
    plugin_codex::serve()
}
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {}
