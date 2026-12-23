//! One short note per kind of work, such as `skills/Design guide.md`, that an AI tool reads
//! before anything else: how to go about it, how to answer, and the skills in the vault for it.
//! The lists follow what is installed. Shared by the app and the server for AI tools.

use std::io;
use std::path::{Path, PathBuf};

use crate::categories::{self, INDEX_MARK};
use crate::skills::{self, Skill};
use crate::vault;
use crate::vault_config::{VaultConfig, is_inside_any};

/// The list is all below this line.
const LIST_START: &str = "\n## Skills\n";
/// Skills listed in one guide, so that it stays quick to read.
const MOST_LISTED: usize = 60;
const MOST_LETTERS: usize = 110;
/// Belongs to every kind of work.
const ALWAYS: &str = "i-have-adhd";

struct Topic {
    name: &'static str,
    /// Follows "Before".
    work: &'static str,
    kinds: &'static [&'static str],
    /// Listed first. Also here when they are of another kind.
    first: &'static [&'static str],
}

/// The last one takes everything without a kind.
const TOPICS: [Topic; 7] = [
    Topic {
        name: "Design",
        work: "designing a website, an app or anything people look at",
        kinds: &["design-ui", "frontend-motion"],
        first: &["impeccable", "ui-ux-pro-max", "emil-design-eng", "design-taste-frontend", "frontend-design"],
    },
    Topic {
        name: "Coding",
        work: "writing, fixing or checking code",
        kinds: &["backend-systems", "architecture", "security-qa", "frontend-motion"],
        first: &["ponytail", "caveman", "using-superpowers", "systematic-debugging"],
    },
    Topic { name: "Writing", work: "writing a text, a document or slides", kinds: &["writing-docs"], first: &["humanizer"] },
    Topic { name: "Business", work: "work on a business, marketing or a plan", kinds: &["business-strategy"], first: &[] },
    Topic { name: "Games", work: "making a game or something in 3D", kinds: &["games-3d"], first: &[] },
    Topic { name: "Research", work: "research, studying or work with data", kinds: &["science-research"], first: &[] },
    Topic { name: "Everyday", work: "any other work", kinds: &["productivity-ai"], first: &[] },
];

fn path_of(topic: &Topic) -> String {
    format!("{}/{} guide.md", skills::FOLDER, topic.name)
}

/// The place of a skill in the list of a topic, or nothing if it is not for it.
fn rank(at: usize, skill: &Skill) -> Option<usize> {
    let name = skill.name.to_lowercase();
    if name == ALWAYS {
        return None;
    }
    let topic = &TOPICS[at];
    if let Some(place) = topic.first.iter().position(|first| *first == name) {
        return Some(place);
    }
    let is_elsewhere = TOPICS.iter().any(|other| other.first.contains(&name.as_str()));
    let is_known = TOPICS.iter().any(|other| other.kinds.contains(&skill.category.as_str()));
    let fits = topic.kinds.contains(&skill.category.as_str()) && !is_elsewhere || !is_known && !is_elsewhere && at == TOPICS.len() - 1;
    fits.then_some(topic.first.len())
}

/// Names of the guides a skill of this kind is in, like `Design and Coding`.
pub fn names_for(kind: &str) -> String {
    let names: Vec<&str> = TOPICS.iter().filter(|topic| topic.kinds.contains(&kind)).map(|topic| topic.name).collect();
    if names.is_empty() { TOPICS[TOPICS.len() - 1].name.to_string() } else { names.join(" and ") }
}

/// What a new guide says above the list. The user may change it.
fn start_of(topic: &Topic) -> String {
    format!(
        "{INDEX_MARK}tags: [guide]\n---\n# {} guide\n\nAI tools read this first, before {}. BedRock keeps the skills below up to date. What you write above them stays.\n
## Before you start
1. Pick the one skill below that fits best and read it, two at most. Leave the others closed.
2. Look in the vault for what is already decided about this project.
3. Do not guess. Look it up or ask when something is not known.
4. Do the work, then check it against the skill.\n
## How to answer
- The result or the next step first, without an introduction.
- Steps with numbers, 5 or fewer.
- Only what was asked. No side topics, and no summary at the end.
- Say plainly what failed or is not certain.
- End with one small next step.\n",
        topic.name, topic.work
    )
}

fn line(skill: &Skill) -> String {
    let is_plain = |c: &char| !matches!(c, '[' | ']' | '|' | '#' | '^' | '*' | '`' | '<' | '>' | '\r' | '\n');
    let name: String = skill.name.chars().filter(is_plain).collect();
    let mut about: String = skill.description.chars().filter(is_plain).take(MOST_LETTERS).collect();
    if skill.description.chars().count() > MOST_LETTERS {
        about.truncate(about.rfind(' ').unwrap_or(about.len()));
        about.push('…');
    }
    let about = if about.is_empty() { String::new() } else { format!(": {about}") };
    format!("- [[{}/SKILL|{name}]]{about}\n", skill.path)
}

/// The list of a guide, or nothing when the vault has no skill for it.
fn list(at: usize, all: &[Skill]) -> Option<String> {
    let mut fitting: Vec<(usize, &Skill)> = all.iter().filter_map(|skill| Some((rank(at, skill)?, skill))).collect();
    if fitting.is_empty() {
        return None;
    }
    fitting.sort_by_key(|(place, _)| *place);
    let mut out = format!("{LIST_START}\n");
    if let Some(always) = all.iter().find(|skill| skill.name.eq_ignore_ascii_case(ALWAYS)) {
        out.push_str(&format!("- **Always**, once in each chat: [[{}/SKILL|{ALWAYS}]] says how to answer.\n", always.path));
    }
    fitting.iter().take(MOST_LISTED).for_each(|(_, skill)| out.push_str(&line(skill)));
    if fitting.len() > MOST_LISTED {
        let kinds = TOPICS[at].kinds.join(", ");
        out.push_str(&format!("\n{} more: search with vault_list_skills, or look in the folders {kinds}.\n", fitting.len() - MOST_LISTED));
    }
    Some(out)
}

/// Writes the guides that changed and returns how many. A guide without skills goes, unless
/// the user wrote in it. A note of the user with such a name is never touched, nor is `busy`.
pub fn write(vault_root: &Path, config: &VaultConfig, busy: Option<&Path>) -> io::Result<usize> {
    if !vault_root.join(skills::FOLDER).is_dir() {
        return Ok(0);
    }
    let mut all = skills::list(vault_root);
    // AI tools read these notes, so nothing hidden from them may be in there.
    all.retain(|skill| !is_inside_any(&skill.path, &config.ai_blocked));
    let mut changed = 0;
    for (at, topic) in TOPICS.iter().enumerate() {
        let path: PathBuf = vault_root.join(path_of(topic)).components().collect();
        if busy == Some(path.as_path()) {
            continue;
        }
        let old = match vault::read_note(&path) {
            Ok(old) => Some(old),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let list = list(at, &all);
        let start = start_of(topic);
        let new = match (&old, list) {
            (None, None) => continue,
            (None, Some(list)) => format!("{start}{list}"),
            (Some(old), list) => {
                let text = old.replace("\r\n", "\n");
                let Some(end) = text.rfind(LIST_START).filter(|_| categories::is_index(old)) else {
                    continue;
                };
                match list {
                    None if text[..end] == start => {
                        std::fs::remove_file(&path)?;
                        changed += 1;
                        continue;
                    }
                    list => vault::keep_line_endings(old, &format!("{}{}", &text[..end], list.unwrap_or_else(|| format!("{LIST_START}\nNone yet.\n")))),
                }
            }
        };
        if old.as_ref() != Some(&new) {
            vault::write_note(&path, &new)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// The guides that are there, each with the work it is for.
pub fn existing(vault_root: &Path, config: &VaultConfig) -> Vec<(String, &'static str)> {
    let found = TOPICS.iter().map(|topic| (path_of(topic), topic.work));
    found.filter(|(path, _)| !is_inside_any(path, &config.ai_blocked) && vault_root.join(path).is_file()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_follow_the_skills() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let add = |path: &str, about: &str| {
            let folder = root.join("skills").join(path);
            std::fs::create_dir_all(&folder).expect("folder");
            let name = path.rsplit('/').next().expect("name");
            std::fs::write(folder.join("SKILL.md"), format!("---\nname: {name}\ndescription: {about}\n---\n")).expect("skill");
        };
        let config = VaultConfig { ai_blocked: vec!["skills/secret".into()], ..VaultConfig::default() };
        let update = || write(root, &config, None).expect("written");
        let read = |name: &str| std::fs::read_to_string(root.join(format!("skills/{name} guide.md"))).unwrap_or_default();
        assert_eq!(update(), 0);
        add("design-ui/cards", "Draws [nice] cards");
        add("design-ui/impeccable", "Checks pages");
        add("secret/hidden", "h");
        assert_eq!((update(), update()), (1, 0));
        let design = read("Design");
        assert!(design.contains("before designing a website") && design.contains("- [[skills/design-ui/cards/SKILL|cards]]: Draws nice cards\n"), "{design}");
        assert!(design.find("|impeccable") < design.find("|cards") && !design.contains("hidden") && !design.contains("Always"));
        assert_eq!(existing(root, &config).len(), 1, "only guides that are needed");

        // In all guides, but it makes none by itself.
        add("productivity-ai/i-have-adhd", "Short answers");
        add("business-strategy/caveman", "Few words");
        add("mine", &"word ".repeat(60));
        assert_eq!(update(), 3);
        for name in ["Design", "Coding", "Everyday"] {
            assert_eq!(read(name).matches("/i-have-adhd/SKILL|").count(), 1, "{name}");
        }
        assert!(read("Coding").contains("|caveman]]") && read("Business").is_empty() && read("Everyday").contains("word…\n"));

        let path = root.join("skills/Coding guide.md");
        std::fs::write(&path, read("Coding").replace("5 or fewer", "3 or fewer").replace('\n', "\r\n")).expect("write");
        std::fs::write(root.join("skills/Games guide.md"), "Mine").expect("write");
        for skill in ["business-strategy/caveman", "design-ui"] {
            std::fs::remove_dir_all(root.join("skills").join(skill)).expect("removed");
        }
        add("games-3d/loop", "Loop");
        assert_eq!(update(), 2);
        assert!(read("Coding").contains("3 or fewer.\r\n") && read("Coding").contains("None yet.\r\n") && read("Design").is_empty());
        assert_eq!(read("Games"), "Mine");
        assert_eq!((names_for("frontend-motion"), names_for("own")), ("Design and Coding".into(), "Everyday".into()));
    }
}
