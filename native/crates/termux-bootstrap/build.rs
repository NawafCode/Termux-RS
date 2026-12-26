//! Selects the bootstrap ZIP to embed: `TERMUX_BOOTSTRAP_ZIP` for Android
//! builds, an empty file for host builds (clippy and tests) without it.

use std::env;
use std::fs;
use std::path::PathBuf;

const INPUT: &str = "TERMUX_BOOTSTRAP_ZIP";

fn main() {
    println!("cargo:rerun-if-env-changed={INPUT}");
    println!("cargo:rerun-if-changed=build.rs");

    let zip = match env::var_os(INPUT) {
        Some(path) => PathBuf::from(path),
        None if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") => {
            panic!("{INPUT} must name the bootstrap ZIP of the target ABI")
        }
        None => {
            let empty = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("empty.zip");
            fs::write(&empty, []).unwrap();
            empty
        }
    };
    let zip = fs::canonicalize(&zip)
        .unwrap_or_else(|error| panic!("cannot find {}: {error}", zip.display()));
    println!("cargo:rerun-if-changed={}", zip.display());
    println!("cargo:rustc-env=BOOTSTRAP_ZIP_PATH={}", zip.display());
}
