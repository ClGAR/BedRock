//! Per-vault settings in `<vault>/.bedrock/vault.txt`, shared by the app and the MCP server,
//! and the log of changes made by AI tools.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_AI_LOG_BYTES: u64 = 512 * 1024;

/// Look of one sidebar folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderStyle {
    /// Vault-relative folder with `/` separators.
    pub folder: String,
    /// Icon name, empty for none.
    pub icon: String,
    /// Index into the theme's series colors.
    pub color: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultConfig {
    pub daily_folder: String,
    pub new_note_folder: String,
    pub snapshots_kept: usize,
    /// Folders hidden from the sidebar, search and graph.
    pub excluded: Vec<String>,
    pub ai_read_only: bool,
    /// Folders AI tools can neither see nor change.
    pub ai_blocked: Vec<String>,
    pub folder_styles: Vec<FolderStyle>,
    /// Categories of the user, like `Recipes: cooking, food`.
    pub categories: Vec<String>,
    /// Names of the chosen sets of folders.
    pub presets: Vec<String>,
    /// Index notes are kept up to date.
    pub has_indexes: bool,
    /// Loose notes and text files move to the folder of their category by themselves.
    pub auto_organize: bool,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            daily_folder: "daily".to_string(),
            new_note_folder: String::new(),
            snapshots_kept: crate::snapshots::MAX_SNAPSHOTS_PER_NOTE,
            excluded: Vec::new(),
            ai_read_only: false,
            ai_blocked: Vec::new(),
            folder_styles: Vec::new(),
            categories: Vec::new(),
            presets: Vec::new(),
            has_indexes: false,
            auto_organize: false,
        }
    }
}

/// Cleans a typed folder name to `a/b`. `None` if it could leave the vault or is hidden.
pub fn clean_folder(raw: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in raw.trim().split(['/', '\\']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let is_bad = part.starts_with('.')
            || part.ends_with('.')
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'));
        if is_bad {
            return None;
        }
        parts.push(part);
    }
    Some(parts.join("/"))
}

/// Path of `path` inside the vault with `/` separators.
pub fn relative(vault_root: &Path, path: &Path) -> String {
    path.strip_prefix(vault_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Whether the vault-relative `path` is one of `folders` or inside one, ignoring case.
pub fn is_inside_any(path: &str, folders: &[String]) -> bool {
    let path = path.to_lowercase();
    folders.iter().any(|folder| {
        path.strip_prefix(folder.to_lowercase().as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

fn config_path(vault_root: &Path) -> PathBuf {
    vault_root.join(".bedrock").join("vault.txt")
}

fn ai_log_path(vault_root: &Path) -> PathBuf {
    vault_root.join(".bedrock").join("ai-log.tsv")
}

impl VaultConfig {
    /// Loads the settings, or the defaults when the vault has none.
    pub fn load(vault_root: &Path) -> io::Result<Self> {
        match fs::read_to_string(config_path(vault_root)) {
            Ok(raw) => Ok(Self::parse(&raw)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err),
        }
    }

    pub fn save(&self, vault_root: &Path) -> io::Result<()> {
        let path = config_path(vault_root);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        crate::vault::write_safely(&path, self.serialize().as_bytes())
    }

    pub fn parse(raw: &str) -> Self {
        let mut config = Self::default();
        for line in raw.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let folder = || clean_folder(value).filter(|f| !f.is_empty());
            match key.trim() {
                "daily_folder" => {
                    if let Some(folder) = folder() {
                        config.daily_folder = folder;
                    }
                }
                "new_note_folder" => config.new_note_folder = folder().unwrap_or_default(),
                "snapshots_kept" => {
                    if let Ok(count) = value.parse::<usize>() {
                        config.snapshots_kept = count.clamp(5, 200);
                    }
                }
                "excluded" => config.excluded.extend(folder()),
                "ai_read_only" => config.ai_read_only = value == "true",
                "ai_blocked" => config.ai_blocked.extend(folder()),
                "category" if !value.is_empty() => config.categories.push(value.to_string()),
                "preset" if !value.is_empty() => config.presets.push(value.to_string()),
                "category_indexes" => config.has_indexes = value == "true",
                "auto_organize" => config.auto_organize = value == "true",
                "folder_style" => {
                    let mut parts = value.split('|');
                    let folder = parts.next().and_then(clean_folder).unwrap_or_default();
                    let icon = parts.next().unwrap_or_default().trim().to_string();
                    let color = parts.next().and_then(|c| c.trim().parse().ok());
                    if !folder.is_empty() {
                        config.folder_styles.push(FolderStyle { folder, icon, color });
                    }
                }
                _ => {}
            }
        }
        config
    }

    /// Settings from another computer. They may hide more from AI tools than before, never less:
    /// who can write to the place of the sync could open private folders to an AI otherwise.
    pub fn keep_ai_rules(&self, theirs: &str) -> String {
        let mut new = Self::parse(theirs);
        let missing: Vec<String> = self.ai_blocked.iter().filter(|folder| !is_inside_any(folder, &new.ai_blocked)).cloned().collect();
        if missing.is_empty() && new.ai_read_only >= self.ai_read_only {
            return theirs.to_string();
        }
        new.ai_blocked.extend(missing);
        new.ai_read_only |= self.ai_read_only;
        new.serialize()
    }

    pub fn serialize(&self) -> String {
        let mut out = format!(
            "daily_folder={}\nnew_note_folder={}\nsnapshots_kept={}\nai_read_only={}\n",
            self.daily_folder, self.new_note_folder, self.snapshots_kept, self.ai_read_only
        );
        for folder in &self.excluded {
            out.push_str(&format!("excluded={folder}\n"));
        }
        for folder in &self.ai_blocked {
            out.push_str(&format!("ai_blocked={folder}\n"));
        }
        for category in &self.categories {
            out.push_str(&format!("category={}\n", category.replace(['\r', '\n'], " ")));
        }
        for preset in &self.presets {
            out.push_str(&format!("preset={preset}\n"));
        }
        if self.has_indexes {
            out.push_str("category_indexes=true\n");
        }
        if self.auto_organize {
            out.push_str("auto_organize=true\n");
        }
        for style in &self.folder_styles {
            let color = style.color.map(|c| c.to_string()).unwrap_or_default();
            out.push_str(&format!("folder_style={}|{}|{color}\n", style.folder, style.icon));
        }
        out
    }

    pub fn folder_style(&self, folder: &str) -> Option<&FolderStyle> {
        self.folder_styles
            .iter()
            .find(|style| style.folder.eq_ignore_ascii_case(folder))
    }

    /// Changes one folder's look, dropping the entry when nothing is set.
    pub fn set_folder_style(&mut self, style: FolderStyle) {
        self.folder_styles
            .retain(|old| !old.folder.eq_ignore_ascii_case(&style.folder));
        if !style.icon.is_empty() || style.color.is_some() {
            self.folder_styles.push(style);
        }
    }

    /// Follows a folder to its new path. A folder that was closed to AI tools stays closed,
    /// also when it leaves the closed folder it was in.
    pub fn move_folder(&mut self, old: &str, new: &str) {
        let was_blocked = is_inside_any(old, &self.ai_blocked);
        let old_lower = old.to_lowercase();
        let follow = |folder: &mut String| {
            let is_inside = folder.to_lowercase().strip_prefix(&old_lower).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with('/')
            });
            if is_inside {
                let rest: Vec<&str> = folder.split('/').skip(old.split('/').count()).collect();
                let rest = if rest.is_empty() { String::new() } else { format!("/{}", rest.join("/")) };
                *folder = format!("{new}{rest}");
            }
        };
        follow(&mut self.daily_folder);
        follow(&mut self.new_note_folder);
        self.excluded.iter_mut().for_each(follow);
        self.ai_blocked.iter_mut().for_each(follow);
        self.folder_styles.iter_mut().map(|style| &mut style.folder).for_each(follow);
        if was_blocked && !is_inside_any(new, &self.ai_blocked) {
            self.ai_blocked.push(new.to_string());
        }
    }

    pub fn is_excluded(&self, vault_root: &Path, path: &Path) -> bool {
        !self.excluded.is_empty() && is_inside_any(&relative(vault_root, path), &self.excluded)
    }
}

/// One change made through the MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiChange {
    pub unix_secs: i64,
    pub tool: String,
    pub path: String,
}

/// Adds a line to the AI change log, keeping the newer half when it grows too large.
pub fn log_ai_change(vault_root: &Path, tool: &str, path: &str) -> io::Result<()> {
    let log = ai_log_path(vault_root);
    if let Some(dir) = log.parent() {
        fs::create_dir_all(dir)?;
    }
    if fs::metadata(&log).is_ok_and(|meta| meta.len() > MAX_AI_LOG_BYTES) {
        let raw = fs::read_to_string(&log)?;
        let lines: Vec<&str> = raw.lines().collect();
        fs::write(&log, lines[lines.len() / 2..].join("\n") + "\n")?;
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut file = fs::OpenOptions::new().create(true).append(true).open(log)?;
    writeln!(file, "{secs}\t{tool}\t{path}")
}

/// All logged AI changes, oldest first.
pub fn read_ai_log(vault_root: &Path) -> Vec<AiChange> {
    let raw = fs::read_to_string(ai_log_path(vault_root)).unwrap_or_default();
    raw.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            Some(AiChange {
                unix_secs: parts.next()?.parse().ok()?,
                tool: parts.next()?.to_string(),
                path: parts.next()?.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrips_and_ignores_bad_values() {
        let mut config = VaultConfig {
            daily_folder: "Journal/Daily".to_string(),
            new_note_folder: "Inbox".to_string(),
            snapshots_kept: 50,
            excluded: vec!["Archive".to_string()],
            ai_read_only: true,
            ai_blocked: vec!["Private Records".to_string()],
            categories: vec!["Recipes: cooking, food".to_string()],
            presets: vec!["Student".to_string()],
            has_indexes: true,
            auto_organize: true,
            folder_styles: Vec::new(),
        };
        config.set_folder_style(FolderStyle {
            folder: "Work/A".to_string(),
            icon: "Board".to_string(),
            color: Some(3),
        });
        assert_eq!(VaultConfig::parse(&config.serialize()), config);

        let bad = VaultConfig::parse(
            "daily_folder=../x\nexcluded=\nai_blocked=C:\\x\nsnapshots_kept=9999\nnope\n",
        );
        assert_eq!(bad, VaultConfig { snapshots_kept: 200, ..VaultConfig::default() });
    }

    #[test]
    fn clearing_a_folder_style_removes_it() {
        let style = |icon: &str, color| FolderStyle {
            folder: "A".to_string(),
            icon: icon.to_string(),
            color,
        };
        let mut config = VaultConfig::default();
        config.set_folder_style(style("Tag", None));
        config.set_folder_style(style("Tag", Some(1)));
        assert_eq!(config.folder_styles.len(), 1);
        config.set_folder_style(style("", None));
        assert!(config.folder_styles.is_empty());
    }

    #[test]
    fn inside_any_matches_whole_folder_names() {
        let folders = vec!["Private".to_string()];
        assert!(is_inside_any("private/a.md", &folders));
        assert!(is_inside_any("Private", &folders));
        assert!(!is_inside_any("Private Notes/a.md", &folders));
        assert!(!is_inside_any("x/Private/a.md", &folders));
    }

    #[test]
    fn ai_log_appends_and_reads_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(read_ai_log(dir.path()).is_empty());
        log_ai_change(dir.path(), "vault_write_note", "a b.md").expect("log");
        log_ai_change(dir.path(), "vault_memory_write", "memory/x.md").expect("log");
        let log = read_ai_log(dir.path());
        assert_eq!(log.len(), 2);
        assert_eq!((log[0].tool.as_str(), log[0].path.as_str()), ("vault_write_note", "a b.md"));
        assert!(log[0].unix_secs > 1_700_000_000);
    }

    #[test]
    fn settings_follow_a_moved_folder() {
        let style = |folder: &str| FolderStyle { folder: folder.into(), icon: "star".into(), color: None };
        let mut config = VaultConfig {
            daily_folder: "Log/Daily".into(),
            new_note_folder: "Logs".into(),
            excluded: vec!["log".into()],
            ai_blocked: vec!["Log/Äpfel/x".into(), "Safe".into()],
            folder_styles: vec![style("Log/Daily"), style("Catalog")],
            ..VaultConfig::default()
        };
        config.move_folder("Log", "Old/Journal");
        assert_eq!(config.daily_folder, "Old/Journal/Daily");
        assert_eq!(config.new_note_folder, "Logs");
        assert_eq!(config.excluded, ["Old/Journal"]);
        assert_eq!(config.ai_blocked, ["Old/Journal/Äpfel/x", "Safe"]);
        assert_eq!(config.folder_styles, [style("Old/Journal/Daily"), style("Catalog")]);
        config.move_folder("Safe/inner", "Open");
        config.move_folder("Logs", "Safe/Logs");
        assert_eq!(config.ai_blocked, ["Old/Journal/Äpfel/x", "Safe", "Open"]);
    }
}
