//! Where the installed app is, and how it gets into Windows and out of it again. Shared by the
//! app and its setup file. All of it is for one user, without administrator rights.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Sent by the setup file: get into the start menu and the list of apps, then open.
pub const INSTALLED: &str = "--installed";
/// The same without opening.
pub const REGISTER: &str = "--register";
/// Only tells the list of apps the new version. Icons the user deleted stay away.
pub const UPDATED: &str = "--updated";
pub const UNINSTALL: &str = "--uninstall";
/// This app in the list of apps in the settings of Windows.
const ENTRY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\BedRock";
/// Opens `bedrock://` links.
pub const LINKS: &str = r"HKCU\Software\Classes\bedrock";

pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join("BedRock"))
}

/// Programs that were replaced while they ran.
pub fn old_files(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    files.filter(|path| path.extension().is_some_and(|end| end.to_string_lossy().starts_with("old"))).collect()
}

/// Those still in use stay until the next time.
pub fn remove_old(folder: &Path) {
    for path in old_files(folder) {
        let _ = std::fs::remove_file(path);
    }
}

pub fn free_old_name(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut number = 0;
    loop {
        let old = path.with_file_name(format!("{name}.old{number}"));
        if !old.exists() {
            return old;
        }
        number += 1;
    }
}

/// A program that is part of Windows, with its full path. A name alone would also find a file
/// of the same name beside the app or in the folder it runs in.
#[cfg(windows)]
pub fn windows_program(name: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from).join(name)
}

#[cfg(windows)]
fn quiet(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(windows_program(program));
    command.creation_flags(NO_WINDOW);
    command
}

/// Runs the registry tool of Windows and returns what it says.
#[cfg(windows)]
pub fn registry(words: &[&str]) -> Result<String, String> {
    let done = quiet(r"System32\reg.exe").args(words).output().map_err(|err| err.to_string())?;
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&done.stdout).into_owned())
}

/// Puts the app into the list of apps, where it can be removed again.
#[cfg(windows)]
pub fn add_entry(program: &Path) -> Result<(), String> {
    let folder = program.parent().unwrap_or(program);
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let size: u64 = files.filter_map(|file| file.metadata().ok()).map(|file| file.len() / 1024).sum();
    let (size, icon, folder) = (size.to_string(), program.display().to_string(), folder.display().to_string());
    let remove = format!("\"{icon}\" {UNINSTALL}");
    let values = [
        ("DisplayName", "REG_SZ", "BedRock"),
        ("DisplayVersion", "REG_SZ", env!("CARGO_PKG_VERSION")),
        ("Publisher", "REG_SZ", "BedRock"),
        ("DisplayIcon", "REG_SZ", &icon),
        ("InstallLocation", "REG_SZ", &folder),
        ("UninstallString", "REG_SZ", &remove),
        ("EstimatedSize", "REG_DWORD", &size),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ];
    values.iter().try_for_each(|(name, kind, value)| registry(&["add", ENTRY, "/v", name, "/t", kind, "/d", value, "/f"]).map(drop))
}

/// Removes the programs in `folder`, and what Windows knows about them. Notes and settings stay.
/// The app cannot delete itself, so Windows does that a moment after it has ended.
#[cfg(windows)]
pub fn remove(folder: &Path, app: &Path, shortcuts: &[PathBuf]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    for name in ["bedrock-mcp.exe", "bedrock-cloud.exe"] {
        match std::fs::remove_file(folder.join(name)) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                return Err("An AI tool or a sync is still using BedRock. Close Claude, Codex and Antigravity, then try again.".to_string());
            }
            _ => {}
        }
    }
    remove_old(folder);
    for shortcut in shortcuts {
        let _ = std::fs::remove_file(shortcut);
    }
    let _ = registry(&["delete", ENTRY, "/f"]);
    // The links may belong to another copy of the app.
    let command = format!(r"{LINKS}\shell\open\command");
    if registry(&["query", &command, "/ve"]).is_ok_and(|text| text.to_lowercase().contains(&app.to_string_lossy().to_lowercase())) {
        let _ = registry(&["delete", LINKS, "/f"]);
    }
    let (app, folder, ping) = (app.display(), folder.display(), windows_program(r"System32\ping.exe"));
    let ping = ping.display();
    let work = format!("/d /s /c \"for /l %i in (1,1,40) do @(if exist \"{app}\" (\"{ping}\" -n 2 127.0.0.1 >nul & del /q \"{app}\")) & rmdir \"{folder}\" 2>nul\"");
    quiet(r"System32\cmd.exe").raw_arg(work).current_dir(std::env::temp_dir()).spawn().map(drop).map_err(|err| err.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Ok,
    OkCancel,
    YesNo,
    Problem,
}

/// Shows a small window of Windows. True for OK and Yes.
#[cfg(windows)]
pub fn ask(text: &str, kind: Ask) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: *mut std::ffi::c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    const IN_FRONT: u32 = 0x0001_0000;
    const OK: i32 = 1;
    const YES: i32 = 6;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let look = match kind {
        Ask::Ok => 0x40,
        Ask::OkCancel => 0x41,
        // "No" is chosen at first.
        Ask::YesNo => 0x4 | 0x20 | 0x100,
        Ask::Problem => 0x10,
    };
    let (text, title) = (wide(text), wide("BedRock"));
    // SAFETY: both texts end with zero and outlive the call, and no window is needed.
    let answer = unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), look | IN_FRONT) };
    answer == OK || answer == YES
}
