//! A plain copy of all notes in another folder. It can be opened as a vault like any other.

use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backup {
    pub folder: PathBuf,
    pub files: usize,
    /// Files that could not be read, from the vault.
    pub missed: Vec<PathBuf>,
}

/// Copies the vault into a new folder called `name` in `place`. Nothing there is replaced.
pub fn copy(vault: &Path, place: &Path, name: &str) -> Result<Backup, String> {
    let real = |path: &Path| path.canonicalize().map_err(|err| format!("{}: {err}", path.display()));
    let (vault, inside) = (real(vault)?, real(place)?);
    if inside.starts_with(&vault) {
        return Err("This folder belongs to your notes. Choose one outside of them, like on a USB drive".to_string());
    }
    let mut folder = place.join(name);
    let mut number = 2;
    while folder.exists() {
        folder = place.join(format!("{name} ({number})"));
        number += 1;
    }
    let mut backup = Backup { folder: folder.clone(), ..Backup::default() };
    copy_folder(&vault, &vault, &folder, &mut backup).map_err(|err| format!("The backup is not complete: {err}"))?;
    Ok(backup)
}

/// Fails when nothing can be written, for example because the drive is full.
fn copy_folder(vault: &Path, from: &Path, to: &Path, backup: &mut Backup) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    let Ok(entries) = std::fs::read_dir(from) else {
        backup.missed.push(from.strip_prefix(vault).unwrap_or(from).to_path_buf());
        return Ok(());
    };
    for entry in entries.flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        let Ok(kind) = entry.file_type() else { continue };
        // A link could lead anywhere, and the history of Git is not part of the notes.
        if kind.is_symlink() || entry.file_name() == ".git" {
            continue;
        }
        if kind.is_dir() {
            copy_folder(vault, &path, &target, backup)?;
        } else if std::fs::File::open(&path).is_err() {
            backup.missed.push(path.strip_prefix(vault).unwrap_or(&path).to_path_buf());
        } else {
            std::fs::copy(&path, &target)?;
            backup.files += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_copied_and_nothing_replaced() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (vault, place) = (dir.path().join("Notes"), dir.path().join("Drive"));
        for (file, text) in [("Ä note.md", "one"), ("a/b/c.md", "two"), (".bedrock/vault.txt", "x"), (".git/config", "no")] {
            let file = vault.join(file);
            std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
            std::fs::write(file, text).expect("file");
        }
        std::fs::create_dir(&place).expect("place");
        let first = copy(&vault, &place, "Backup").expect("first");
        assert_eq!((first.files, first.missed.len()), (3, 0));
        assert_eq!(std::fs::read_to_string(first.folder.join("a/b/c.md")).expect("copy"), "two");
        assert!(first.folder.join("Ä note.md").is_file() && !first.folder.join(".git").exists());
        let second = copy(&vault, &place, "Backup").expect("second");
        assert_eq!(second.folder, place.join("Backup (2)"));
        assert!(copy(&vault, &vault.join("a"), "Backup").is_err(), "never into the notes");
        assert!(!vault.join("a").join("Backup").exists());
    }
}
