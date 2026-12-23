//! A list of moves an AI tool proposes: `.bedrock/plan.tsv`. The AI only writes the list. The
//! app shows it, and moves what the user says yes to. Shared by the app and the AI server.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::categories::Move;
use crate::vault_config::{VaultConfig, clean_folder, is_inside_any};
use crate::{skills, vault};

/// More lines nobody reads before saying yes.
pub const MOST: usize = 500;

pub fn path(vault_root: &Path) -> PathBuf {
    vault_root.join(".bedrock").join("plan.tsv")
}

/// Whether something may move, and the clean paths. Both are paths from the vault.
fn check(vault_root: &Path, config: &VaultConfig, step: &Move) -> Result<Move, String> {
    let clean = |raw: &str| clean_folder(raw).filter(|path| !path.is_empty()).ok_or_else(|| format!("{raw}: this path does not work"));
    let (from, to) = (clean(&step.from)?, clean(&step.to)?);
    let hides = |path: &str| config.ai_blocked.iter().any(|folder| is_inside_any(folder, &[path.to_string()]));
    if is_inside_any(&from, &config.ai_blocked) || is_inside_any(&to, &config.ai_blocked) || hides(&from) {
        return Err(format!("{from}: the user has hidden this folder from AI tools"));
    }
    if is_inside_any(&from, &[skills::FOLDER.to_string(), config.daily_folder.clone()]) {
        return Err(format!("{from}: BedRock needs this folder at its place"));
    }
    let Ok(file) = vault_root.join(&from).symlink_metadata() else {
        return Err(format!("{from}: there is no such file or folder"));
    };
    if from.eq_ignore_ascii_case(&to) || is_inside_any(&to, std::slice::from_ref(&from)) {
        return Err(format!("{from}: it cannot move to {to}"));
    }
    let ending = |path: &str| Path::new(path).extension().map(|ending| ending.to_ascii_lowercase());
    let old = vault_root.join(&to);
    if file.is_file() && (ending(&from) != ending(&to) || old.exists()) {
        return Err(format!("{from}: {to} must be a free path with the same file ending"));
    }
    if file.is_dir() && old.is_file() {
        return Err(format!("{from}: {to} is a file"));
    }
    Ok(Move { from, to })
}

/// The moves that work, and why the others do not. What is deeper comes first, so that a note
/// leaves its folder before the folder moves.
pub fn sorted(vault_root: &Path, config: &VaultConfig, steps: &[Move]) -> (Vec<Move>, Vec<String>) {
    let (mut good, mut problems, mut known, mut taken) = (Vec::new(), Vec::new(), HashSet::new(), HashSet::new());
    for step in steps.iter().take(MOST) {
        match check(vault_root, config, step) {
            Ok(step) if !known.insert(step.from.to_lowercase()) => problems.push(format!("{}: it is in the list twice", step.from)),
            Ok(step) if vault_root.join(&step.from).is_file() && !taken.insert(step.to.to_lowercase()) => {
                problems.push(format!("{}: something else goes to {}", step.from, step.to));
            }
            Ok(step) => good.push(step),
            Err(problem) => problems.push(problem),
        }
    }
    if steps.len() > MOST {
        problems.push(format!("only the first {MOST} moves count; move whole folders instead"));
    }
    good.sort_by_key(|step| std::cmp::Reverse(step.from.matches('/').count()));
    (good, problems)
}

pub fn save(vault_root: &Path, steps: &[Move]) -> io::Result<()> {
    let path = path(vault_root);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let text: String = steps.iter().map(|step| format!("{}\t{}\n", step.from, step.to)).collect();
    vault::write_safely(&path, text.as_bytes())
}

/// The list as it is good for now: things may have moved since it was written.
pub fn load(vault_root: &Path, config: &VaultConfig) -> io::Result<Vec<Move>> {
    let text = std::fs::read_to_string(path(vault_root))?;
    let steps: Vec<Move> = text.lines().filter_map(|line| line.split_once('\t')).map(|(from, to)| Move { from: from.into(), to: to.into() }).collect();
    Ok(sorted(vault_root, config, &steps).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_moves_are_in_a_plan() {
        let dir = tempfile::tempdir().expect("tempdir");
        for path in ["Old/a.md", "Old/deep/b.md", "Secret/In/c.md", "daily/d.md", "skills/x/SKILL.md", "New/a.md", "e.md", "f.png"] {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(path, "x").expect("write");
        }
        let config = VaultConfig { ai_blocked: vec!["Secret/In".into()], ..VaultConfig::default() };
        let step = |from: &str, to: &str| Move { from: from.into(), to: to.into() };
        let good = [step("Old", "Projects"), step("Old/deep/b.md", "Coding/b.md"), step("f.png", "Projects/f.png"), step("New", "Old")];
        let bad = [
            step("Old", "Twice"), step("Secret/In/c.md", "c.md"), step("Secret", "Open"), step("e.md", "Secret/In/e.md"), step("daily", "Days"),
            step("skills/x", "x"), step("none.md", "a.md"), step("Old/a.md", "New/a.md"), step("e.md", "e.txt"), step("e.md", "../e.md"),
            step("New/a.md", ".git/a.md"), step("Old/deep", "Old/deep/er"), step("e.md", "Projects/F.png"), step("C:/x", "x"),
        ];
        let (found, problems) = sorted(dir.path(), &config, &[good.as_slice(), &bad].concat());
        assert_eq!(found.iter().map(|step| step.from.as_str()).collect::<Vec<_>>(), ["Old/deep/b.md", "Old", "f.png", "New"]);
        assert_eq!(problems.len(), bad.len(), "{problems:#?}");
        save(dir.path(), &found).expect("saved");
        std::fs::remove_file(dir.path().join("f.png")).expect("gone");
        assert_eq!(load(dir.path(), &config).expect("plan").len(), 3);
    }
}
