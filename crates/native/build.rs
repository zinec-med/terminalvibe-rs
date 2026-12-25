// The browser engine's library lies beside the program. On Windows the program also gets its icon and its manifest.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=TV_EXE={}", if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") { ".exe" } else { "" });
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") { return; }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN"); return; }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/windows");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.o");
    for f in ["app.rc", "app.ico", "app.manifest"] { println!("cargo:rerun-if-changed={}", dir.join(f).display()); }
    let tool = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
    let ok = std::process::Command::new(&tool).current_dir(&dir).args(["app.rc", "-O", "coff", "-o"]).arg(&out).status().is_ok_and(|s| s.success());
    assert!(ok, "{tool} could not make the program's resources");
    println!("cargo:rustc-link-arg-bins={}", out.display());
    println!("cargo:rustc-link-arg-bins=-Wl,--stack,8388608"); // Chromium's own size
}
