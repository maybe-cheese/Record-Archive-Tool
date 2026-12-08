mod version_resource;

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.res");
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");
    println!("cargo:rerun-if-changed=version_resource.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if !matches!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("windows")) { return; }
    let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("output directory"));
    let resource = out_dir.join("app.res");
    let mut bytes = std::fs::read(root.join("assets/app-icon.res")).expect("read icon resource");
    let part = |key| std::env::var(key).expect("Cargo version").parse::<u16>().expect("Windows version component");
    version_resource::append_version_info(&mut bytes, [part("CARGO_PKG_VERSION_MAJOR"), part("CARGO_PKG_VERSION_MINOR"), part("CARGO_PKG_VERSION_PATCH")], &std::env::var("CARGO_PKG_VERSION").expect("Cargo version"));
    std::fs::write(&resource, bytes).expect("write Windows resources");
    if matches!(std::env::var("CARGO_CFG_TARGET_ENV").as_deref(), Ok("msvc")) {
        println!("cargo:rustc-link-arg-bin=record-archive-tool={}", resource.display());
    } else {
        // GNU Windows toolchains need a COFF object rather than an MSVC .res file.
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("output directory")).join("app-icon.o");
        let windres = std::env::var_os("WINDRES").unwrap_or_else(|| "windres".into());
        let status = std::process::Command::new(windres).args(["-J", "res", "-O", "coff", "-i"])
            .arg(&resource).arg("-o").arg(&out).status().expect("Windows GNU build requires windres (or WINDRES)");
        assert!(status.success(), "windres failed to compile application icon");
        println!("cargo:rustc-link-arg-bin=record-archive-tool={}", out.display());
    }
}
