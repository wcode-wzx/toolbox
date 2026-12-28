use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=icons/toolbox.svg");
    // Keep a plain cargo run/build in sync with the Vue sources. Never package
    // the web source tree, development dependencies or test fixtures.
    for input in [
        "src",
        "plugins",
        "index.html",
        "vite.config.ts",
        "tsconfig.json",
        "package.json",
        "package-lock.json",
    ] {
        println!("cargo:rerun-if-changed=../../web/{input}");
    }
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let result = Command::new(npm)
        .current_dir("../../web")
        .args(["run", "build"])
        .status()
        .expect("构建 Toolbox 前端需要 Node.js 和 npm");
    assert!(
        result.success(),
        "前端构建失败，请检查 npm ci --prefix web 是否已执行"
    );
    tauri_build::build()
}
