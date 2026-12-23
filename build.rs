//! Gives `bedrock.exe` its icon, name and version for Windows. The linker of Visual Studio takes
//! a compiled resource file, so one is written here without any other tool.

use std::path::PathBuf;
use std::{env, fs};

#[path = "build_resources.rs"]
mod build_resources;

const ICON: &str = "assets/bedrock.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_resources.rs");
    println!("cargo:rerun-if-changed={ICON}");
    let is = |name: &str, wanted: &str| env::var(name).is_ok_and(|value| value == wanted);
    let has_window = env::var_os("CARGO_FEATURE_GUI").is_some();
    if !has_window || !is("CARGO_CFG_TARGET_OS", "windows") || !is("CARGO_CFG_TARGET_ENV", "msvc") {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets the version");
    let icon = fs::read(ICON).expect("the icon is part of the project");
    let path = PathBuf::from(env::var("OUT_DIR").expect("cargo sets the folder")).join("bedrock.res");
    fs::write(&path, build_resources::resources(&icon, &version, "bedrock.exe")).expect("the resources can be written");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
