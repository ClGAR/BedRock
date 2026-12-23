#![cfg_attr(not(test), windows_subsystem = "windows")]
//! The one file for a new user: puts BedRock on this computer for this user, without
//! administrator rights, and opens it. Started again it replaces the programs by its own.
//! `--quiet` asks and opens nothing.

mod pack;

use std::path::Path;
use std::process::{Command, ExitCode};

use bedrock::install::{self, Ask};

const PACKAGES: [&[u8]; 3] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/bedrock.exe")),
    include_bytes!(concat!(env!("OUT_DIR"), "/bedrock-cloud.exe")),
    include_bytes!(concat!(env!("OUT_DIR"), "/bedrock-mcp.exe")),
];

fn main() -> ExitCode {
    let is_quiet = std::env::args().any(|arg| arg == "--quiet");
    let question = "Install BedRock?\n\nYour notes stay plain files on this computer. No account and no administrator rights are needed.\n\nInstalling it again only updates the app.";
    if !is_quiet && !install::ask(question, Ask::OkCancel) {
        return ExitCode::SUCCESS;
    }
    match set_up(is_quiet) {
        Ok(was_open) => {
            if was_open && !is_quiet {
                install::ask("BedRock is updated.\n\nClick Update at the top of the open BedRock window to use the new version.", Ask::Ok);
            }
            ExitCode::SUCCESS
        }
        Err(problem) => {
            if !is_quiet {
                install::ask(&format!("BedRock could not be installed.\n\n{problem}"), Ask::Problem);
            }
            ExitCode::FAILURE
        }
    }
}

/// Returns whether an older BedRock is open.
fn set_up(is_quiet: bool) -> Result<bool, String> {
    let folder = install::folder().ok_or("Windows did not say where programs of this user are.")?;
    let files: Option<Vec<Vec<u8>>> = PACKAGES.iter().map(|package| pack::unpack(package)).collect();
    let files = files.ok_or("This setup file is damaged. Please download it again.")?;
    let is_update = folder.join(pack::PROGRAMS[0]).exists();
    let was_open = place(&folder, &files).map_err(|err| format!("{}\n{err}", folder.display()))?;
    let mut app = Command::new(folder.join(pack::PROGRAMS[0]));
    app.arg(match (is_quiet || was_open, is_update) {
        (true, true) => install::UPDATED,
        (true, false) => install::REGISTER,
        (false, _) => install::INSTALLED,
    });
    let mut app = app.current_dir(&folder).spawn().map_err(|err| format!("BedRock did not start: {err}"))?;
    if is_quiet || was_open {
        app.wait().map_err(|err| err.to_string())?;
    }
    Ok(was_open)
}

/// Writes all files first, and only then takes the places of the old ones. A program that runs
/// cannot be replaced, but it can get another name.
fn place(folder: &Path, files: &[Vec<u8>]) -> std::io::Result<bool> {
    std::fs::create_dir_all(folder)?;
    let new = |name: &str| folder.join(format!("{name}.new"));
    for (name, data) in pack::PROGRAMS.iter().zip(files) {
        std::fs::write(new(name), data)?;
    }
    for name in pack::PROGRAMS {
        let path = folder.join(name);
        if path.exists() {
            std::fs::rename(&path, install::free_old_name(&path))?;
        }
        std::fs::rename(new(name), &path)?;
    }
    install::remove_old(folder);
    Ok(install::old_files(folder).iter().any(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(pack::PROGRAMS[0]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_comes_back_as_it_was() {
        let data: Vec<u8> = (0..300_000_u32).flat_map(|n| (n / 7).to_le_bytes()).collect();
        let package = pack::pack(&data).expect("pack");
        assert!(package.len() < data.len() / 4);
        assert!(pack::unpack(&package).expect("unpack") == data);
        assert!(pack::unpack(&package[..package.len() / 2]).is_none() && pack::unpack(b"").is_none());
    }

    #[test]
    fn files_are_placed_and_replaced_also_while_one_is_in_use() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = dir.path().join("Programs").join("BedRock");
        let files = |text: &str| vec![text.as_bytes().to_vec(); 3];
        assert!(!place(&folder, &files("one")).expect("first"));
        // A copy of a program of Windows that runs a while.
        let app = folder.join(pack::PROGRAMS[0]);
        let ping = Path::new(&std::env::var_os("SystemRoot").expect("windows")).join("System32").join("PING.EXE");
        std::fs::copy(ping, &app).expect("copy");
        let mut open = Command::new(&app).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().expect("start");
        assert!(place(&folder, &files("two")).expect("second"), "it is open");
        assert!(place(&folder, &files("three")).expect("third"), "still open");
        assert_eq!(std::fs::read(&app).expect("app"), b"three");
        open.kill().expect("stop");
        open.wait().expect("end");
        assert!(!place(&folder, &files("four")).expect("fourth"));
        assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 3, "nothing old is left");
    }
}
