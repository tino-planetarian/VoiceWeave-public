fn main() {
    // The app manifest (Common Controls 6, the same file tauri-build would embed) goes in
    // through the linker, so test programs get it too: those that reach the window code
    // import TaskDialogIndirect, and without it Windows cannot start them
    // (STATUS_ENTRYPOINT_NOT_FOUND). This is the way Tauri's documentation gives.
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest()),
    )
    .expect("tauri-build failed");
}
