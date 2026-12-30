use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/optional/hotkey.m");
    println!("cargo:rerun-if-changed=src/keyshare_hotkey.c");
    println!("cargo:rerun-if-changed=src/keyshare_notice.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/keyshare_hotkey.c")
            .compile("keyshare_hotkey");
        cc::Build::new()
            .file("src/optional/hotkey.m")
            .file("src/keyshare_notice.m")
            .flag("-fobjc-arc")
            .compile("optional_hotkey");
        println!("cargo:rustc-link-lib=framework=Carbon");
    }
    println!("cargo:rerun-if-changed=icons/toolbox.svg");
    // Keep a plain cargo run/build in sync with the Vue sources. Never package
    // the web source tree, development dependencies or test fixtures.
    for input in [
        "src",
        "plugins",
        "index.html",
        "panel.html",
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
    // Keep the host independent of the implementation crates. Build the
    // executable targets in an isolated directory to avoid nested Cargo locks.
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let target = std::env::var("TARGET").unwrap();
    let profile = std::env::var("PROFILE").unwrap();
    for path in [
        "../../Cargo.lock",
        "../../crates/native-runtime",
        "../../crates/plugin-api",
        "../../plugins/proxygo",
        "../../plugins/codex",
        "../../plugins/frameport",
        "../../plugins/health",
        "../../plugins/cache",
        "../../plugins/keyshare",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-env-changed=TOOLBOX_MACOS_IDENTITY");
    for id in [
        "health",
        "cache",
        "keyshare",
        "proxygo",
        "codex",
        "frameport",
    ] {
        let content = std::fs::read_to_string(format!("../../plugins/{id}/Cargo.toml")).unwrap();
        let version = content
            .lines()
            .find_map(|l| l.strip_prefix("version = "))
            .unwrap()
            .trim_matches('"');
        println!(
            "cargo:rustc-env=BUNDLED_{}_VERSION={}",
            id.to_uppercase(),
            version
        );
    }
    let dir = out.join("sidecars");
    let mut build = Command::new(std::env::var_os("CARGO").unwrap());
    build
        .args([
            "build",
            "--locked",
            "--offline",
            "--target",
            &target,
            "-p",
            "plugin-cache",
            "-p",
            "plugin-keyshare",
            "-p",
            "plugin-health",
            "-p",
            "plugin-proxygo",
            "-p",
            "plugin-frameport",
            "-p",
            "plugin-codex",
            "--bins",
            "--target-dir",
        ])
        .arg(&dir);
    if profile == "release" {
        build.arg("--release");
    }
    assert!(build.status().unwrap().success(), "原生插件构建失败");
    println!(
        "cargo:rustc-env=TOOLBOX_NATIVE_DIR={}",
        dir.join(target).join(profile).display()
    );
    tauri_build::build()
}
