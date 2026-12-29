fn main() {
    println!("cargo:rerun-if-changed=src/pasteboard.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/pasteboard.m")
            .flag("-fobjc-arc")
            .compile("pasteboard");
        println!("cargo:rustc-link-lib=framework=AppKit");
    }
}
