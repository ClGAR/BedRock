//! Packs the finished programs into the setup file, with the compression that is part of Windows.
//! `BEDROCK_PROGRAMS` is the folder with them. Without it the setup is empty, which is enough
//! for checks and tests.

use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "../../build_resources.rs"]
mod build_resources;
#[path = "src/pack.rs"]
mod pack;

const ICON: &str = "../../assets/bedrock.ico";

fn main() {
    println!("cargo:rerun-if-env-changed=BEDROCK_PROGRAMS");
    for file in ["build.rs", "../../build_resources.rs", "src/pack.rs", ICON] {
        println!("cargo:rerun-if-changed={file}");
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets the folder"));
    let programs = env::var_os("BEDROCK_PROGRAMS").map(PathBuf::from);
    for name in pack::PROGRAMS {
        let data = programs.as_deref().map(|folder| read(&folder.join(name))).unwrap_or_default();
        let packed = if data.is_empty() { Vec::new() } else { pack::pack(&data).expect("Windows can compress it") };
        fs::write(out.join(name), packed).expect("the package can be written");
    }
    let is = |name: &str, wanted: &str| env::var(name).is_ok_and(|value| value == wanted);
    if is("CARGO_CFG_TARGET_OS", "windows") && is("CARGO_CFG_TARGET_ENV", "msvc") {
        let version = env::var("CARGO_PKG_VERSION").expect("cargo sets the version");
        let icon = fs::read(ICON).expect("the icon is part of the project");
        let path = out.join("setup.res");
        fs::write(&path, build_resources::resources(&icon, &version, "BedRock-Setup.exe")).expect("the resources can be written");
        println!("cargo:rustc-link-arg-bins={}", path.display());
    }
}

fn read(path: &Path) -> Vec<u8> {
    println!("cargo:rerun-if-changed={}", path.display());
    fs::read(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}
