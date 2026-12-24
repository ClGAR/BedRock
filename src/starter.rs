//! What a new vault starts with: a short explanation, a page about its owner, one example of
//! each kind of note, and templates.

use std::io;
use std::path::{Path, PathBuf};

use crate::vault;

pub const ABOUT_ME: &str = "Knowledge/About me.md";
pub const ABOUT_ME_TEXT: &str = "\
# About me

Your AI reads this first. Replace the examples with a few words about yourself.

- **What I do:** student, designer, shop owner…
- **What I am working on:** …
- **What I want help with:** …
- **How I like answers:** short, with steps…
";

const WELCOME: &str = "\
# BedRock

A place for your notes that you and your AI can both read. All notes are plain files in this folder.

## Where things go
- **Projects**: what you are building. See [[Example project]]
- **Planning**: what comes next
- **Decisions**: what you chose, and why. See [[Example decision]]
- **Knowledge**: things worth keeping. Start with [[About me]]
- **skills**: instructions your AI follows for special jobs. The Skills Hub, the brain on the left, has many
- **daily**: one note for each day

You do not have to sort anything. A note in the wrong place is still found.

## Try this
- [ ] Fill in [[About me]]
- [ ] Settings → Connect your AI: Claude, Codex or Antigravity
- [ ] Ask your AI: \"What do you know about me from BedRock?\"
- [ ] Link two notes by typing two square brackets
";

const PROJECT: &str = "\
# Example project

#project

What this is, in one sentence.

## Goal
What is true when it is finished?

## Next steps
- [ ] The smallest first step
- [ ] The step after it

## Notes
Decisions about it: [[Example decision]]

Delete this note when you have your own.
";

const DECISION: &str = "\
# Example decision

**Decided:** use BedRock for all notes of [[Example project]].

**Why:** the notes are plain files, and my AI can read them.

**What else was possible:** a paper notebook, a chat with myself.

Delete this note when you have your own.
";

const NEW_PROJECT: &str = "# {{title}}\n\n#project\n\nStarted {{date}}.\n\n## Goal\n\n## Next steps\n- [ ] \n\n## Notes\n";
const NEW_DECISION: &str = "# {{title}}\n\n#decision\n\n**Decided on {{date}}:** \n\n**Why:** \n\n**What else was possible:** \n";
const NEW_MEETING: &str = "# {{title}}\n\n#meeting\n\n{{date}}, with \n\n## What was said\n\n## To do\n- [ ] \n";

const NOTES: [(&str, &str); 7] = [
    ("BedRock.md", WELCOME),
    (ABOUT_ME, ABOUT_ME_TEXT),
    ("Projects/Example project.md", PROJECT),
    ("Decisions/Example decision.md", DECISION),
    ("templates/Project.md", NEW_PROJECT),
    ("templates/Decision.md", NEW_DECISION),
    ("templates/Meeting.md", NEW_MEETING),
];

/// Writes the notes that are not there yet and returns them.
pub fn write(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut made = Vec::new();
    for (name, text) in NOTES {
        let path: PathBuf = root.join(name).components().collect();
        if path.exists() {
            continue;
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        vault::write_note(&path, text)?;
        made.push(path);
    }
    Ok(made)
}

/// The welcome note with other folders, each with what goes there.
fn welcome(folders: &[(String, String)]) -> String {
    let (start, end) = ("## Where things go\n", "\nYou do not have to sort");
    let (Some(from), Some(to)) = (WELCOME.find(start), WELCOME.find(end)) else {
        return WELCOME.to_string();
    };
    let list: String = folders.iter().map(|(folder, words)| format!("- **{folder}**: {words}\n")).collect();
    let rest = "- **Knowledge**: start with [[About me]]\n- **skills**: instructions your AI follows for special jobs. The Skills Hub, the brain on the left, has many\n- **daily**: one note for each day\n";
    format!("{}{list}{rest}{}", &WELCOME[..from + start.len()], &WELCOME[to..])
}

fn is_still(root: &Path, name: &str, text: &str) -> bool {
    std::fs::read_to_string(root.join(name)).is_ok_and(|now| now.replace('\r', "") == text)
}

/// After other folders were chosen: the examples nobody touched go when they have no place, and
/// the welcome note tells the new places. Returns the notes that are gone.
pub fn follow(root: &Path, before: &[(String, String)], folders: &[(String, String)]) -> io::Result<Vec<PathBuf>> {
    let mut gone = Vec::new();
    for (name, text) in NOTES.into_iter().filter(|(name, _)| name.contains("/Example ")) {
        let folder = name.split('/').next().unwrap_or(name);
        if !folders.is_empty() && folders.iter().all(|(other, _)| other != folder) && is_still(root, name, text) {
            let path: PathBuf = root.join(name).components().collect();
            std::fs::remove_file(&path)?;
            gone.push(path);
        }
    }
    let text = |folders: &[(String, String)]| if folders.is_empty() { WELCOME.to_string() } else { welcome(folders) };
    if is_still(root, NOTES[0].0, &text(before)) {
        vault::write_note(&root.join(NOTES[0].0), &text(folders))?;
    }
    Ok(gone)
}

/// `true` for the names of the notes every new vault has.
pub fn is_starter(name: &str) -> bool {
    NOTES.iter().any(|(starter, _)| *starter == name)
}

/// The user has filled in the page about them, or written an own note if there is no such page.
pub fn has_written(root: &Path, names: impl Iterator<Item = String>) -> bool {
    if let Ok(text) = std::fs::read_to_string(root.join(ABOUT_ME)) {
        return text.replace('\r', "").trim() != ABOUT_ME_TEXT.trim();
    }
    let mut has_own = names.filter(|name| !is_starter(name) && !name.starts_with("Categories/") && !name.starts_with("skills/"));
    has_own.next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_examples_follow_the_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path()).expect("notes");
        let own = "Projects/Example project.md";
        std::fs::write(dir.path().join(own), "mine").expect("note");
        let recipes = [("Recipes".to_string(), "dish, dessert".to_string())];
        let gone = follow(dir.path(), &[], &recipes).expect("follow");
        assert_eq!(gone.len(), 1);
        assert!(dir.path().join(own).is_file());
        let text = || std::fs::read_to_string(dir.path().join("BedRock.md")).expect("welcome");
        assert!(text().contains("- **Recipes**: dish, dessert\n") && !text().contains("Example") && text().contains("## Try this"));
        follow(dir.path(), &recipes, &[]).expect("follow");
        assert_eq!(text(), WELCOME);
    }

    #[test]
    fn starter_notes_are_written_once_and_link_to_each_other() {
        let dir = tempfile::tempdir().expect("tempdir");
        let made = write(dir.path()).expect("write");
        assert_eq!(made.len(), NOTES.len());
        let graph = crate::graph::KnowledgeGraph::from_files(&made);
        assert!(graph.forward[&made[0]].len() >= 3, "{:?}", graph.forward);
        let names = || NOTES.iter().map(|(name, _)| name.to_string());
        assert!(!has_written(dir.path(), names()));
        assert!(!has_written(dir.path(), names().chain(["Mine.md".to_string()])), "another note does not tell who you are");
        std::fs::write(dir.path().join(ABOUT_ME), "# About me\nI bake.\n").expect("write");
        assert!(has_written(dir.path(), names()));
        std::fs::remove_file(dir.path().join(ABOUT_ME)).expect("remove");
        assert!(!has_written(dir.path(), names()) && has_written(dir.path(), names().chain(["Mine.md".to_string()])));
        std::fs::write(dir.path().join(ABOUT_ME), "# About me\nI bake.\n").expect("write");
        assert!(write(dir.path()).expect("again").is_empty(), "nothing is replaced");
    }
}
