//! Agent Skills from GitHub: looks at them, puts them into a vault and copies them to AI tools.
//! Nothing that is downloaded is ever run.

pub mod catalog;
pub mod fetch;
pub mod scan;

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bedrock::skills::{self, CATEGORIES};
use bedrock::{vault, vault_config};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::crypto;
use crate::remote::Result;
use crate::{events, time};
use fetch::{Place, Skill, Source};
use scan::Level;

/// Text of `SKILL.md` that is shown.
const SHOWN_TEXT: usize = 200_000;
const DEFAULT_CATEGORY: &str = "productivity-ai";

/// What was installed into a vault.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    id: String,
    name: String,
    /// The folder in the vault.
    path: String,
    url: String,
    commit: String,
    /// Changes when a file of the skill changes on GitHub.
    tree: String,
    license: String,
    time: i64,
    /// Files with their SHA-256.
    files: BTreeMap<String, String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Records {
    skills: Vec<Record>,
}

impl Records {
    fn load(root: &Path) -> Result<Self> {
        let mut records: Self = match fs::read(skills::records_path(root)) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| "installed-skills.json in the vault is damaged".to_string())?,
            Err(err) if err.kind() == ErrorKind::NotFound => Self::default(),
            Err(err) => return Err(format!("installed-skills.json could not be read: {err}")),
        };
        // The file could have been changed by hand, and skills are uninstalled by deleting them.
        records.skills.retain(|record| {
            scan::wrong_path(&record.path).is_none()
                && record.path.starts_with("skills/")
                && root.join(&record.path).join(skills::FILE).is_file()
        });
        Ok(records)
    }

    fn save(&self, root: &Path) -> Result<()> {
        let data = serde_json::to_vec_pretty(self).map_err(|err| err.to_string())?;
        let path = skills::records_path(root);
        make_folder(path.parent().unwrap_or(root))?;
        vault::write_safely(&path, &data).map_err(|err| format!("the list of skills could not be saved: {err}"))
    }
}

fn make_folder(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|err| format!("the folder {} could not be made: {err}", path.display()))
}

fn hash(data: &[u8]) -> String {
    crypto::hex(&crypto::sha256(data))
}

/// All files below a folder with their hashes.
fn hashes(folder: &Path) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(folder) {
        let entry = entry.map_err(|err| format!("the skill could not be read: {err}"))?;
        if !entry.file_type().is_dir() {
            let data = fs::read(entry.path()).map_err(|err| format!("the skill could not be read: {err}"))?;
            files.insert(vault_config::relative(folder, entry.path()), hash(&data));
        }
    }
    Ok(files)
}

fn vault_root(vault: &str) -> Result<PathBuf> {
    let root = PathBuf::from(vault);
    if root.is_dir() { Ok(root) } else { Err(format!("there is no vault at {vault}")) }
}

/// A name as a folder: small letters, digits and single hyphens, like the standard wants it.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase).take(64) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() || scan::wrong_path(out).is_some() { "skill".to_string() } else { out.to_string() }
}

/// Moves a folder. Virus scanners and sync programs can hold files for a moment.
fn move_folder(from: &Path, to: &Path) -> Result<()> {
    let mut result = fs::rename(from, to);
    for _ in 0..8 {
        if result.is_ok() || !from.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
        result = fs::rename(from, to);
    }
    result.map_err(|err| format!("the folder {} could not be moved: {err}", from.display()))
}

/// Writes files to a new folder beside `target` and then puts it in place, so that a problem in
/// the middle leaves the old one as it was. An old folder is kept at `aside` if that is given.
fn put_in_place(work: &Path, target: &Path, files: &[(String, Vec<u8>)], aside: Option<&Path>) -> Result<()> {
    let mark = crypto::hex(&crypto::random::<6>()?);
    let (fresh, old) = (work.join(format!("new-{mark}")), work.join(format!("old-{mark}")));
    make_folder(&fresh)?;
    let result = (|| {
        for (path, data) in files {
            if scan::wrong_path(path).is_some() {
                return Err(format!("{path} is not a safe file name"));
            }
            let file = fresh.join(path);
            make_folder(file.parent().unwrap_or(&fresh))?;
            fs::write(&file, data).map_err(|err| format!("{path} could not be written: {err}"))?;
        }
        make_folder(target.parent().unwrap_or(work))?;
        let has_old = target.exists();
        if has_old {
            move_folder(target, &old)?;
        }
        if let Err(problem) = move_folder(&fresh, target) {
            if has_old {
                move_folder(&old, target)?;
            }
            return Err(problem);
        }
        if has_old {
            match aside {
                Some(aside) => {
                    make_folder(aside.parent().unwrap_or(work))?;
                    move_folder(&old, aside)?;
                }
                // The new one is in place, so leftovers are no reason to report a problem.
                None => _ = fs::remove_dir_all(&old),
            }
        }
        Ok(())
    })();
    if fresh.exists() {
        let _ = fs::remove_dir_all(&fresh);
    }
    result
}

fn audit(skill: &Skill, event: &str) -> Value {
    let findings = scan::scan(&skill.files);
    let has = |level| findings.iter().any(|finding| finding.level == level);
    let main = skill.files.iter().find(|(path, _)| path == skills::FILE);
    let text = main.map(|(_, data)| String::from_utf8_lossy(data).into_owned()).unwrap_or_default();
    let (name, description) = skills::meta(&text);
    let files: Vec<Value> = skill.files.iter().map(|(path, data)| json!({ "path": path, "size": data.len() })).collect();
    json!({
        "event": event,
        "id": skill.place.id(),
        "url": skill.place.url(&skill.commit),
        "commit": skill.commit,
        "name": name.unwrap_or_else(|| skill.place.name().to_string()),
        "description": description.unwrap_or_default(),
        "license": skill.license,
        "lines": text.lines().count(),
        "text": text.chars().take(SHOWN_TEXT).collect::<String>(),
        "files": files,
        "left_out": skill.left_out,
        "is_blocked": has(Level::Blocked),
        "is_dangerous": has(Level::Danger),
        "findings": findings,
    })
}

/// Downloads a skill to memory and says what is in it. Repositories with several skills give a list.
pub fn inspect(source: &Source, id: &str, commit: &str) -> Result<Value> {
    let place = Place::parse(id)?.at(commit);
    if place.path.is_empty() {
        let found = source.skills_in(&place)?;
        if !found.iter().any(String::is_empty) {
            let ids: Vec<String> = found.iter().map(|path| format!("{}/{path}", place.repo)).collect();
            return Ok(json!({ "event": "skill-choice", "repo": place.repo, "skills": ids }));
        }
    }
    Ok(audit(&source.load(&place)?, "skill-audit"))
}

pub struct Install<'a> {
    pub id: &'a str,
    pub vault: &'a str,
    pub category: &'a str,
    /// The version the user looked at.
    pub commit: &'a str,
    /// The user saw the dangers and agreed.
    pub accept: bool,
    /// Changed files of an installed skill may be replaced.
    pub replace: bool,
}

/// `Err` with this start asks the user instead of reporting a problem.
const ASK: &str = "NEEDS_CONFIRMATION ";
const BLOCKED: &str = "this skill cannot be installed";

fn ask(text: String) -> String {
    format!("{ASK}{text}")
}

pub fn install(source: &Source, wanted: &Install) -> Result<Value> {
    let path = put(source, wanted)?;
    let mut answer = installed(None, wanted.vault)?;
    answer["installed"] = json!(path);
    Ok(answer)
}

/// Installs several skills, each as `{"id", "category"}`. One that is not safe or cannot be
/// loaded is reported and does not stop the others. Skills the vault has are left as they are.
pub fn install_many(source: &Source, vault: &str, wanted: &Value) -> Result<Value> {
    let root = vault_root(vault)?;
    for skill in wanted.as_array().ok_or("which skills?")? {
        let id = skill["id"].as_str().ok_or("which skills?")?;
        let category = skill["category"].as_str().unwrap_or_default();
        let is_known = Records::load(&root)?.skills.iter().any(|record| record.id == id);
        let install = Install { id, vault, category, commit: "", accept: false, replace: false };
        match if is_known { Ok(String::new()) } else { put(source, &install) } {
            Ok(_) => events::emit(json!({ "event": "skill-got", "id": id })),
            // All others would get the same answer.
            Err(problem) if problem.starts_with(fetch::NO_MORE) => return Err(problem),
            Err(problem) => {
                let is_unsafe = problem.starts_with(ASK) || problem.starts_with(BLOCKED);
                let text = problem.trim_start_matches(ASK);
                events::emit(json!({ "event": "skill-refused", "id": id, "is_unsafe": is_unsafe, "text": text }));
            }
        }
    }
    installed(None, vault)
}

/// Downloads, checks and writes a skill. Returns its folder in the vault.
fn put(source: &Source, wanted: &Install) -> Result<String> {
    let root = vault_root(wanted.vault)?;
    let mut records = Records::load(&root)?;
    let category = match wanted.category {
        "" => DEFAULT_CATEGORY,
        known => CATEGORIES.iter().find(|(name, _)| *name == known).map(|(name, _)| *name).ok_or("this category is not known")?,
    };
    let skill = source.load(&Place::parse(wanted.id)?.at(wanted.commit))?;
    let id = skill.place.id();
    let said = audit(&skill, "skill-audit");
    if said["is_blocked"] == true {
        let why = said["findings"][0]["what"].as_str().unwrap_or("it is not safe").to_string();
        return Err(format!("{BLOCKED}: {why}"));
    }
    if said["is_dangerous"] == true && !wanted.accept {
        return Err(ask("the safety check found something dangerous. Install it anyway?".to_string()));
    }
    let name = said["name"].as_str().unwrap_or("skill").to_string();
    let known = records.skills.iter().find(|record| record.id == id);
    let path = match known {
        Some(record) => record.path.clone(),
        None => {
            let folder = slug(&name);
            let owner = slug(skill.place.repo.split('/').next().unwrap_or_default());
            let places = [format!("skills/{category}/{folder}"), format!("skills/{category}/{folder}-{owner}")];
            places.into_iter().find(|path| !root.join(path).exists()).ok_or("another skill with this name is already in the vault")?
        }
    };
    let target = root.join(&path);
    let work = root.join(".bedrock").join("skills-work");
    let is_edited = known.is_some_and(|record| hashes(&target).is_ok_and(|now| now != record.files));
    if is_edited && !wanted.replace {
        return Err(ask(format!("you changed files of {name}. Replace them? Your version is kept in .bedrock/replaced-skills")));
    }
    // A link in the vault could lead somewhere else.
    let mut above = target.as_path();
    while !above.exists() {
        above = above.parent().ok_or("the vault has no such place")?;
    }
    let real = |path: &Path| path.canonicalize().map_err(|err| format!("the vault could not be read: {err}"));
    if !real(above)?.starts_with(real(&root)?) {
        return Err("the skills folder leads out of the vault".to_string());
    }
    let aside = root.join(".bedrock").join("replaced-skills").join(format!("{}-{}", slug(&name), time::now()));
    make_folder(&work)?;
    let result = put_in_place(&work, &target, &skill.files, is_edited.then_some(aside.as_path()));
    let _ = fs::remove_dir(&work);
    result?;
    records.skills.retain(|record| record.id != id);
    records.skills.push(Record {
        id,
        name,
        path: path.clone(),
        url: skill.place.url(&skill.commit),
        commit: skill.commit.clone(),
        tree: skill.tree.clone(),
        license: skill.license.clone(),
        time: time::now(),
        files: skill.files.iter().map(|(path, data)| (path.clone(), hash(data))).collect(),
    });
    records.save(&root)?;
    Ok(path)
}

/// The skills of a vault. With a source it also looks for newer versions.
pub fn installed(source: Option<&Source>, vault: &str) -> Result<Value> {
    let root = vault_root(vault)?;
    let records = Records::load(&root)?;
    let mut list = Vec::new();
    let mut problem = Value::Null;
    for skill in skills::list(&root) {
        let record = records.skills.iter().find(|record| record.path == skill.path);
        let mut has_update = false;
        if let (Some(source), Some(record), true) = (source, record, problem.is_null()) {
            match Place::parse(&record.id).and_then(|place| source.tree_id(&place)) {
                Ok(tree) => has_update = tree.is_some_and(|tree| tree != record.tree),
                Err(err) => problem = json!(err),
            }
        }
        let is_edited = record.is_some_and(|record| hashes(&root.join(&skill.path)).is_ok_and(|now| now != record.files));
        list.push(json!({
            "name": skill.name,
            "description": skill.description,
            "category": skill.category,
            "path": skill.path,
            "id": record.map_or("", |record| &record.id),
            "url": record.map_or("", |record| &record.url),
            "license": record.map_or("", |record| &record.license),
            "time": record.map_or(0, |record| record.time),
            "is_edited": is_edited,
            "has_update": has_update,
        }));
    }
    Ok(json!({ "event": "skills-installed", "is_checked": source.is_some(), "problem": problem, "skills": list }))
}

/// The folder an AI tool reads skills from. Codex and Antigravity share the universal one.
fn agent_folder(home: &Path, target: &str) -> Result<PathBuf> {
    Ok(match target {
        "claude" => home.join(".claude").join("skills"),
        "antigravity" => home.join(".gemini").join("config").join("skills"),
        "universal" | "codex" => home.join(".agents").join("skills"),
        _ => return Err("the target is claude, antigravity, codex or universal".to_string()),
    })
}

fn home() -> Result<PathBuf> {
    std::env::var_os("USERPROFILE").filter(|home| !home.is_empty()).map(PathBuf::from).ok_or_else(|| "Windows has no user folder".to_string())
}

/// Copies a skill to the folder of an AI tool. `look` only says what would happen.
pub fn export(skill: &str, vault: &str, target: &str, look: bool, replace: bool) -> Result<Value> {
    let folder = if vault.is_empty() {
        PathBuf::from(skill)
    } else {
        if scan::wrong_path(skill).is_some() {
            return Err("this is not a skill of the vault".to_string());
        }
        vault_root(vault)?.join(skill)
    };
    let main = fs::read_to_string(folder.join(skills::FILE)).map_err(|_| format!("there is no SKILL.md in {}", folder.display()))?;
    let own = folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    // Tools want the folder to have the name of the skill.
    let name = slug(&skills::meta(&main).0.unwrap_or(own));
    let agents = agent_folder(&home()?, target)?;
    let to = agents.join(&name);
    let files = hashes(&folder)?;
    let exists = to.exists();
    let is_same = exists && hashes(&to)? == files;
    let answer = |is_done: bool| {
        json!({
            "event": "skill-export", "skill": skill, "name": name, "target": target, "folder": to,
            "exists": exists, "is_same": is_same, "is_done": is_done,
        })
    };
    if look || is_same {
        return Ok(answer(is_same));
    }
    if exists && !replace {
        return Err(ask(format!("{} already exists and is different. Replace it? The old one is kept", to.display())));
    }
    let mut data = Vec::new();
    for path in files.keys() {
        data.push((path.clone(), fs::read(folder.join(path)).map_err(|err| format!("{path} could not be read: {err}"))?));
    }
    // Beside `skills`, so that no tool takes the old or the unfinished one for a skill.
    let beside = agents.parent().unwrap_or(&agents);
    let work = beside.join("bedrock-skills-work");
    let aside = beside.join("bedrock-replaced-skills").join(format!("{name}-{}", time::now()));
    make_folder(&work)?;
    let result = put_in_place(&work, &to, &data, Some(&aside));
    let _ = fs::remove_dir(&work);
    result?;
    Ok(answer(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_safe_folders() {
        assert_eq!(slug("My  Skill: v2!"), "my-skill-v2");
        assert_eq!([slug("../.."), slug("CON"), slug("ü")], ["skill", "skill", "skill"]);
        assert_eq!(slug(&"a".repeat(99)).len(), 64);
        let home = Path::new("H");
        assert_eq!(agent_folder(home, "codex"), agent_folder(home, "universal"));
        assert!(agent_folder(home, "other").is_err());
    }

    #[test]
    fn a_problem_leaves_the_old_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("t");
        fs::create_dir(&target).expect("folder");
        fs::write(target.join("a"), "old").expect("write");
        let wrong = [("a".to_string(), b"new".to_vec()), ("../b".to_string(), b"x".to_vec())];
        assert!(put_in_place(dir.path(), &target, &wrong, None).is_err());
        assert_eq!(fs::read_to_string(target.join("a")).expect("read"), "old");
        assert!(!dir.path().join("b").exists());
        assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1, "nothing is left over");
        let aside = dir.path().join("kept").join("t-1");
        put_in_place(dir.path(), &target, &wrong[..1], Some(&aside)).expect("replace");
        assert_eq!(fs::read_to_string(target.join("a")).expect("read"), "new");
        assert_eq!(fs::read_to_string(aside.join("a")).expect("read"), "old");
    }
}
