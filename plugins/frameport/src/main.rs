#[cfg(target_os = "macos")]
fn main() -> Result<(), String> {
    plugin_frameport::serve()
}
#[cfg(not(target_os = "macos"))]
fn main() {}
