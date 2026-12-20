//! Builds the plugins ircx carries inside itself, then Tauri's own build.
//!
//! Uploads (`plugins/uploads`) is an ordinary WebAssembly plugin that ircx
//! installs on first start. It is built here, from source, every time its
//! source changes, so the component in the app is always the one the
//! repository holds: no binary is committed. This needs the target:
//!
//! ```text
//! rustup target add wasm32-wasip2
//! ```

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    build_plugin("uploads");
    tauri_build::build()
}

/// Builds `plugins/<name>` for wasm32-wasip2 and leaves the component at
/// `$OUT_DIR/<name>.wasm`, for `include_bytes!`.
fn build_plugin(name: &str) {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let root = manifest_dir.join("..");
    let source = root.join("plugins").join(name);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));

    for watched in ["src", "Cargo.toml", "Cargo.lock", "plugin.json"] {
        rerun_if_changed(&source.join(watched));
    }
    // The interface it is built against.
    rerun_if_changed(&root.join("crates/ircx-plugin/wit"));

    // A target directory of its own, inside this build's, so the nested
    // cargo never waits on the lock the outer one holds.
    let target = out.join("plugin-build");
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--quiet", "--release", "--locked"])
        .args(["--target", "wasm32-wasip2"])
        .arg("--manifest-path")
        .arg(source.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        // Settings for the outer, native build do not apply to this one.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_MAKEFLAGS")
        .status();
    match status {
        Ok(status) if status.success() => {}
        Ok(_) | Err(_) => panic!(
            "could not build plugins/{name}. It is a WebAssembly plugin ircx ships with, and \
             building it needs the target: rustup target add wasm32-wasip2"
        ),
    }
    let built = target.join(format!("wasm32-wasip2/release/{name}.wasm"));
    std::fs::copy(&built, out.join(format!("{name}.wasm")))
        .unwrap_or_else(|error| panic!("copy {}: {error}", built.display()));
}

fn rerun_if_changed(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
}
