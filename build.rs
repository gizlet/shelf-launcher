//! With `gizlet-os`, raylib-sys links Gizlet runtime 1's libraylib.so from the
//! folder named by `GIZLET_RAYLIB_LIB` (see `scripts/package.sh`).

fn main() {
    println!("cargo:rerun-if-env-changed=GIZLET_RAYLIB_LIB");
    println!("cargo:rerun-if-env-changed=GIZLET_APP_VERSION");
    if let Ok(version) = std::env::var("GIZLET_APP_VERSION") {
        println!("cargo:rustc-env=SHELF_LAUNCHER_VERSION={version}");
    } else {
        println!(
            "cargo:rustc-env=SHELF_LAUNCHER_VERSION={}",
            env!("CARGO_PKG_VERSION")
        );
    }
    if std::env::var_os("CARGO_FEATURE_GIZLET_OS").is_none() {
        return;
    }
    if let Some(dir) = std::env::var_os("GIZLET_RAYLIB_LIB") {
        println!("cargo:rustc-link-search=native={}", dir.to_string_lossy());
    }
}
