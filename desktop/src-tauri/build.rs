fn main() {
    // Linux cannot execute the Windows resource compiler used by tauri-build;
    // the Windows CI target runs the full resource generation on windows-latest.
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-gnu") {
        println!("cargo:rustc-env=TAURI_ENV_TARGET_TRIPLE=x86_64-pc-windows-gnu");
        println!("cargo:rerun-if-changed=tauri.conf.json");
    } else {
        tauri_build::build();
    }
}
