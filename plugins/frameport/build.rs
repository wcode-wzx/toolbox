use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=bridge");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        _ => panic!("Frameport requires Apple Silicon or Intel macOS"),
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut go = Command::new("go");
    if env::var_os("GOCACHE").is_none() {
        go.env("GOCACHE", out.ancestors().nth(4).unwrap().join("go-cache"));
    }
    let status = go
        .current_dir("bridge")
        .env("GOOS", "darwin")
        .env("GOARCH", arch)
        .env("CGO_ENABLED", "0")
        .args([
            "build",
            "-mod=readonly",
            "-trimpath",
            "-ldflags=-s -w",
            "-o",
        ])
        .arg(out.join("frameport-bridge"))
        .arg(".")
        .status()
        .expect("Frameport needs Go 1.27.1+");
    assert!(status.success(), "building frameport-bridge failed");
    println!("cargo:rerun-if-env-changed=TOOLBOX_MACOS_IDENTITY");
    if cfg!(target_os = "macos") {
        let identity = env::var("TOOLBOX_MACOS_IDENTITY").unwrap_or_else(|_| "-".into());
        let mut cmd = Command::new("codesign");
        if identity != "-" {
            cmd.args(["--timestamp", "--options", "runtime"]);
        }
        assert!(
            cmd.args(["--force", "--sign", &identity])
                .arg(out.join("frameport-bridge"))
                .status()
                .unwrap()
                .success(),
            "相机桥签名失败"
        );
    }
}
