//! Agent Skills in a vault: folders with a `SKILL.md` below `skills/`. Shared by the app, the
//! server for AI tools and the downloader. It only reads.

use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::frontmatter;

/// The folder in the vault that holds the skills.
pub const FOLDER: &str = "skills";
pub const FILE: &str = "SKILL.md";

/// Folder names and labels of the categories.
pub const CATEGORIES: [(&str, &str); 10] = [
    ("design-ui", "Design & UI"),
    ("frontend-motion", "Frontend & Motion"),
    ("backend-systems", "Backend & Systems"),
    ("architecture", "Architecture"),
    ("business-strategy", "Business & Strategy"),
    ("writing-docs", "Writing & Docs"),
    ("security-qa", "Security & QA"),
    ("productivity-ai", "Productivity & AI"),
    ("games-3d", "Games & 3D"),
    ("science-research", "Science & Research"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// The folder between `skills` and the skill, or nothing.
    pub category: String,
    /// The folder of the skill, from the vault, with `/`.
    pub path: String,
}

/// Where the downloader keeps what it installed.
pub fn records_path(vault_root: &Path) -> PathBuf {
    vault_root.join(".bedrock").join("installed-skills.json")
}

/// `name` and `description` of a `SKILL.md`.
pub fn meta(md: &str) -> (Option<String>, Option<String>) {
    let properties = frontmatter::parse_frontmatter(md).0;
    let get = |key: &str| {
        let value = properties.as_ref()?.get_property(key)?;
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        (!value.is_empty()).then_some(value)
    };
    (get("name"), get("description"))
}

/// All skills of the vault by name.
pub fn list(vault_root: &Path) -> Vec<Skill> {
    let root = vault_root.join(FOLDER);
    let is_shown = |entry: &walkdir::DirEntry| {
        entry.depth() == 0 || !entry.file_type().is_dir() || !entry.file_name().to_string_lossy().starts_with('.')
    };
    let files = WalkDir::new(&root).max_depth(4).into_iter().filter_entry(is_shown).flatten();
    let mut skills: Vec<Skill> = files
        .filter(|entry| entry.depth() > 1 && entry.file_type().is_file() && entry.file_name() == FILE)
        .filter_map(|entry| {
            let folder = entry.path().parent()?;
            let (name, description) = meta(&crate::vault::read_note(entry.path()).ok()?);
            let path = crate::vault_config::relative(vault_root, folder);
            let parts: Vec<&str> = path.split('/').collect();
            let category = if parts.len() > 2 { parts[1].to_string() } else { String::new() };
            let name = name.or_else(|| parts.last().map(ToString::to_string))?;
            Some(Skill { name, description: description.unwrap_or_default(), category, path })
        })
        .collect();
    skills.sort_by(|a, b| (a.name.to_lowercase(), &a.path).cmp(&(b.name.to_lowercase(), &b.path)));
    // Files inside of a skill are no skills of their own.
    let folders: Vec<String> = skills.iter().map(|skill| format!("{}/", skill.path)).collect();
    skills.retain(|skill| !folders.iter().any(|folder| skill.path.starts_with(folder)));
    skills
}

/// All files of a skill, from its folder, with `/`.
pub fn files(folder: &Path) -> Vec<String> {
    let entries = WalkDir::new(folder).sort_by_file_name().into_iter().flatten();
    entries.filter(|entry| entry.file_type().is_file()).map(|entry| crate::vault_config::relative(folder, entry.path())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_are_found_in_their_categories() {
        let dir = tempfile::tempdir().expect("tempdir");
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            std::fs::write(path, text).expect("write");
        };
        write("skills/design-ui/b-skill/SKILL.md", "---\nname: b-skill\ndescription: >\n  Makes\n  things.\n---\n# B\n");
        write("skills/design-ui/b-skill/examples/SKILL.md", "---\nname: inner\n---\n");
        write("skills/own/SKILL.md", "---\ndescription: \"Mine: yes\"\n---\n");
        write("skills/.staging/x/SKILL.md", "---\nname: x\n---\n");
        write("Notes/SKILL.md", "---\nname: y\n---\n");
        let skills = list(dir.path());
        let found: Vec<_> = skills.iter().map(|s| (s.name.as_str(), s.category.as_str(), s.path.as_str(), s.description.as_str())).collect();
        assert_eq!(found, [("b-skill", "design-ui", "skills/design-ui/b-skill", "Makes things."), ("own", "", "skills/own", "Mine: yes")]);
        assert_eq!(meta("---\ndescription: one\n  two\n---\n").1.as_deref(), Some("one two"));
    }
}
