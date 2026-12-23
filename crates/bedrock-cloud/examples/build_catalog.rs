//! Makes the built-in list of skills. Run with a folder that has a checkout of every source,
//! named `owner_repository`:
//! `cargo run -p bedrock-cloud --example build_catalog -- FOLDER 2026-12-22`

use std::path::Path;

use bedrock_cloud::skills::catalog::{self, Catalog, Entry, Origin, SOURCES};
use bedrock_cloud::skills::fetch::skill_folders;
use walkdir::WalkDir;

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(folder), Some(version)) = (args.next(), args.next()) else {
        return eprintln!("a folder and a day are needed");
    };
    let mut list = Catalog { version, ..Catalog::default() };
    for (at, (repo, title, license, ..)) in SOURCES.iter().enumerate() {
        let root = Path::new(&folder).join(repo.replace('/', "_"));
        let files = WalkDir::new(&root).into_iter().filter_entry(|entry| entry.file_name() != ".git").flatten();
        let paths: Vec<String> = files.map(|entry| bedrock::vault_config::relative(&root, entry.path())).collect();
        let mut names = std::collections::HashSet::new();
        let found: Vec<Entry> = catalog::in_order(skill_folders(paths.iter().map(String::as_str)))
            .iter()
            .filter_map(|path| catalog::describe(at, repo, path, &std::fs::read_to_string(root.join(path).join("SKILL.md")).ok()?))
            .filter(|entry| names.insert(entry.2.to_lowercase()))
            .collect();
        eprintln!("{repo}: {}", found.len());
        list.skills.extend(found);
        list.sources.push(Origin { repo: repo.to_string(), title: title.to_string(), license: license.to_string(), checked: 0, is_own: false });
    }
    match serde_json::to_string(&list) {
        Ok(text) => println!("{text}"),
        Err(err) => eprintln!("{err}"),
    }
}
