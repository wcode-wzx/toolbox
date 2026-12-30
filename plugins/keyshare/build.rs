fn main() {
    println!("cargo:rerun-if-changed=src/capture.c");
    println!("cargo:rerun-if-changed=src/clipboard.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new().file("src/capture.c").compile("capture");
        cc::Build::new()
            .file("src/clipboard.m")
            .flag("-fobjc-arc")
            .compile("keyshare_clipboard");
        for framework in ["ApplicationServices", "Carbon", "AppKit", "ImageIO"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
