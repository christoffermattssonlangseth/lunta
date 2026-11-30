use std::env;
use std::path::Path;

fn main() {
    // the reader assets are compiled in (include_str!); rebuild when they are regenerated
    println!("cargo:rerun-if-changed=../src/reader/generated");
    println!("cargo:rerun-if-changed=../src/reader/bridge.js");

    // Windows: Common Controls v6 (TaskDialogIndirect and others the dialogs use) for every
    // executable the crate links, the tests' too. tauri-build puts its manifest in a resource
    // linked into the app's binary only, and a test executable without it gets comctl32 5.8 from
    // System32 and stops at once (STATUS_ENTRYPOINT_NOT_FOUND). The same manifest
    // (windows-app-manifest.xml, tauri-build's default) is given to the linker for all targets
    // instead, so the app's binary still has it once.
    let mut attributes = tauri_build::Attributes::new();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        attributes = attributes.windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        let manifest = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
