use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=migrations/");
    println!("cargo:rerun-if-changed=vendor/cr-sqlite/");

    let target = env::var("TARGET").expect("cargo always sets TARGET");

    // Only the server half talks to SQLite, so the browser build links nothing.
    if target.starts_with("wasm32") || env::var_os("CARGO_FEATURE_SSR").is_none() {
        return;
    }

    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
        .join("target")
        .join("crsqlite")
        .join(&target);
    let archive = dir.join("libcrsqlite.a");

    if !archive.is_file() {
        panic!(
            "missing {}\n\
             cr-sqlite is linked statically; build the archive first:\n\n    make crsqlite\n",
            archive.display()
        );
    }

    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=crsqlite");
    println!("cargo:rerun-if-changed={}", archive.display());
}
