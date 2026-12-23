//! Makes a website of the notes that are meant for others, and puts it on GitHub Pages.

mod page;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use bedrock::frontmatter;
use bedrock::vault_config::{is_inside_any, relative};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::{Accounts, Kind, address};
use crate::crypto;
use crate::events;
use crate::github::{self, Branch, GitHub};
use crate::http::escape_path;
use crate::remote::{MARKER, Remote, Result};
use crate::time;
use crate::vaults::Vault;
use page::{ROOT, Rendered, escape, slug};

/// Lists the files of a site, so that only our own ones are ever deleted.
const SITE_MARKER: &str = ".bedrock-site.json";
const PAGES_BRANCH: &str = "gh-pages";
/// PBKDF2 rounds for pages with a password.
const ROUNDS: u32 = if cfg!(debug_assertions) { 1_000 } else { 600_000 };
const MAX_SEARCH_TEXT: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub title: String,
    pub description: String,
    /// The note that is shown first.
    pub home: String,
    /// Folders whose notes are published too, unless they say `publish: false`.
    pub included: Vec<String>,
    pub excluded: Vec<String>,
    pub account: String,
    pub repo: String,
    /// Own domain, like `notes.example.com`.
    pub domain: String,
    /// `dark`, `light` or `auto`.
    pub theme: String,
    pub navigation: bool,
    pub search: bool,
    pub graph: bool,
    pub contents: bool,
    pub backlinks: bool,
    pub previews: bool,
    pub stacked: bool,
    /// Whether search engines may list the site.
    pub indexed: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            home: String::new(),
            included: Vec::new(),
            excluded: Vec::new(),
            account: String::new(),
            repo: String::new(),
            domain: String::new(),
            theme: "auto".to_string(),
            navigation: true,
            search: true,
            graph: true,
            contents: true,
            backlinks: true,
            previews: true,
            stacked: false,
            indexed: true,
        }
    }
}

impl Options {
    fn load(vault: &Vault) -> Self {
        vault.read_file("publish.json").and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    /// Changes the settings that are in `new`.
    pub fn save(vault: &Vault, new: &Value) -> Result<()> {
        let mut all = serde_json::to_value(Self::load(vault)).map_err(|err| err.to_string())?;
        for (key, value) in new.as_object().into_iter().flatten() {
            all[key] = value.clone();
        }
        let options: Self = serde_json::from_value(all).map_err(|_| "these settings are not valid")?;
        if !options.repo.is_empty() {
            github::check_name(&options.repo)?;
        }
        let is_domain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.');
        if !options.domain.chars().all(is_domain) {
            return Err("write the domain like notes.example.com".to_string());
        }
        let data = serde_json::to_vec_pretty(&options).map_err(|err| err.to_string())?;
        vault.write_file("publish.json", &data)
    }
}

pub struct Note {
    /// In the vault, with `/`.
    pub path: String,
    pub title: String,
    /// On the site, like `folder/note/`. Empty for the first page.
    pub url: String,
    /// Without properties and comments.
    pub text: String,
    description: String,
    image: String,
    tags: Vec<String>,
    aliases: Vec<String>,
    password: String,
    modified: i64,
}

impl Note {
    pub fn is_locked(&self) -> bool {
        !self.password.is_empty()
    }
}

/// Where a link leads.
pub enum Found<'a> {
    Page(usize, Option<&'a str>),
    /// A heading of the same page.
    Here(&'a str),
    File(String),
    Web(&'a str),
    /// A note that is not published, or an address that is not safe.
    Nothing,
}

pub struct Site<'a> {
    vault: &'a Vault,
    options: Options,
    pub notes: Vec<Note>,
    by_path: HashMap<String, usize>,
    by_name: HashMap<String, usize>,
    /// Other files of the vault by their name in lowercase.
    files: HashMap<String, Vec<String>>,
    problems: Vec<String>,
}

fn list(value: Option<String>) -> Vec<String> {
    let value = value.unwrap_or_default();
    let items = value.trim().trim_start_matches('[').trim_end_matches(']').split(',');
    items.map(|item| item.trim().trim_matches(['"', '\'']).to_string()).filter(|item| !item.is_empty()).collect()
}

impl<'a> Site<'a> {
    pub fn load(vault: &'a Vault) -> Result<Self> {
        let options = Options::load(vault);
        let mut site = Self {
            vault,
            options,
            notes: Vec::new(),
            by_path: HashMap::new(),
            by_name: HashMap::new(),
            files: HashMap::new(),
            problems: Vec::new(),
        };
        let mut urls = BTreeSet::new();
        for entry in walkdir::WalkDir::new(&vault.root).sort_by_file_name().into_iter().filter_entry(|entry| {
            entry.depth() == 0 || !entry.file_type().is_dir() || !bedrock::vault::is_hidden_folder(&entry.file_name().to_string_lossy())
        }) {
            let entry = entry.map_err(|err| format!("the vault could not be read: {err}"))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = relative(&vault.root, entry.path());
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            if !path.to_lowercase().ends_with(".md") {
                site.files.entry(name.to_lowercase()).or_default().push(path);
                continue;
            }
            let content = bedrock::vault::read_note(entry.path()).map_err(|err| format!("{path} could not be read: {err}"))?;
            let modified = entry.metadata().ok().and_then(|file| file.modified().ok());
            let modified = modified.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |time| time.as_secs() as i64);
            site.add_note(path, &content, modified, &mut urls);
        }
        Ok(site)
    }

    fn add_note(&mut self, path: String, content: &str, modified: i64, urls: &mut BTreeSet<String>) {
        let (properties, body) = frontmatter::parse_frontmatter(content);
        let property = |name: &str| properties.as_ref().and_then(|properties| properties.get_property(name)).unwrap_or_default();
        let is_public = match property("publish").trim().to_lowercase().as_str() {
            "true" | "yes" => true,
            "" => is_inside_any(&path, &self.options.included) && !is_inside_any(&path, &self.options.excluded),
            // `false`, and anything that is not clearly a yes.
            _ => false,
        };
        if !is_public {
            return;
        }
        let stem = path.rsplit('/').next().unwrap_or(&path);
        let stem = stem[..stem.len() - 3].to_string();
        let is_home = path == self.options.home;
        let wanted = [property("permalink"), property("slug")].into_iter().find(|link| !link.trim().is_empty());
        let wanted = wanted.unwrap_or_else(|| path[..path.len() - 3].to_string());
        let parts: Vec<String> = wanted.split('/').map(slug).filter(|part| !part.is_empty()).collect();
        let mut url = if parts.is_empty() { "note".to_string() } else { parts.join("/") };
        // Folders of the site itself.
        if ["data", "files", "assets"].contains(&parts.first().map_or("", String::as_str)) {
            url = format!("note-{url}");
        }
        while !urls.insert(url.clone()) {
            url.push_str("-2");
        }
        let title = Some(property("title")).filter(|title| !title.trim().is_empty()).unwrap_or_else(|| stem.clone());
        let image = [property("image"), property("cover")].into_iter().find(|image| !image.is_empty()).unwrap_or_default();
        let number = self.notes.len();
        self.by_path.insert(path[..path.len() - 3].to_lowercase(), number);
        self.by_name.entry(stem.to_lowercase()).or_insert(number);
        let aliases: Vec<String> = [property("aliases"), property("alias")].into_iter().flat_map(|value| list(Some(value))).collect();
        self.notes.push(Note {
            title,
            url: if is_home { String::new() } else { format!("{url}/") },
            text: page::strip_comments(&body),
            description: property("description"),
            image: image.trim_matches(['!', '[', ']']).to_string(),
            tags: properties.as_ref().map(frontmatter::Frontmatter::tags).unwrap_or_default(),
            aliases,
            password: property("password"),
            modified,
            path,
        });
    }

    /// Where a link of a note leads.
    pub fn find<'t>(&self, from: usize, target: &'t str, is_wiki: bool) -> Found<'t> {
        let lower = target.to_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:") {
            return Found::Web(target);
        }
        if lower.split('/').next().is_some_and(|start| start.contains(':')) {
            return Found::Nothing;
        }
        let (name, part) = target.split_once('#').map_or((target, None), |(name, part)| (name, Some(part)));
        if name.trim().is_empty() {
            return part.map_or(Found::Nothing, Found::Here);
        }
        let name = bedrock::graph::percent_decode(name.trim()).replace('\\', "/").to_lowercase();
        let own = self.notes[from].path.to_lowercase();
        let folder = own.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mut from_here: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
        for step in name.split('/') {
            match step {
                "" | "." => {}
                ".." => {
                    from_here.pop();
                }
                step => from_here.push(step),
            }
        }
        let (from_here, from_root) = (from_here.join("/"), name.trim_start_matches(['.', '/']).to_string());
        let stem = |path: &str| path.strip_suffix(".md").unwrap_or(path).to_string();
        if is_wiki || name.ends_with(".md") {
            let short = stem(name.rsplit('/').next().unwrap_or(&name));
            let page = self.by_path.get(&stem(&from_root)).or_else(|| self.by_path.get(&stem(&from_here)));
            let page = page.or_else(|| self.by_name.get(&short)).copied();
            let page = page.or_else(|| self.notes.iter().position(|note| note.aliases.iter().any(|alias| alias.to_lowercase() == short)));
            if let Some(page) = page {
                return Found::Page(page, part);
            }
        }
        let same = self.files.get(name.rsplit('/').next().unwrap_or(&name));
        let same = same.map(Vec::as_slice).unwrap_or_default();
        let exact = [&from_here, &from_root].into_iter().find_map(|wanted| same.iter().find(|file| file.to_lowercase() == **wanted));
        let ending = || same.iter().filter(|file| file.to_lowercase().ends_with(&from_root)).min_by_key(|file| file.len());
        exact.or_else(ending).map_or(Found::Nothing, |file| Found::File(file.clone()))
    }

    /// The name of an attachment on the site: readable, but not telling its folder.
    pub fn file_name(&self, path: &str) -> String {
        let name = path.rsplit('/').next().unwrap_or(path);
        let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "bin"));
        let hash = crypto::hex(&crypto::sha256(path.as_bytes())[..4]);
        format!("files/{}-{hash}.{}", slug(stem), slug(extension))
    }

    /// Address of the finished site.
    fn base_url(&self) -> Option<String> {
        if !self.options.domain.is_empty() {
            return Some(format!("https://{}/", self.options.domain));
        }
        let (owner, repo) = self.options.repo.split_once('/')?;
        let (owner, repo) = (owner.to_lowercase(), repo.to_lowercase());
        Some(if repo == format!("{owner}.github.io") { format!("https://{repo}/") } else { format!("https://{owner}.github.io/{repo}/") })
    }

    fn site_title(&self) -> String {
        let folder = || self.vault.root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if self.options.title.is_empty() { folder() } else { self.options.title.clone() }
    }

    /// What would be public, and what changed since the last time.
    pub fn overview(&self) -> Result<Value> {
        let last: BTreeMap<String, String> =
            self.vault.read_file("published.json").and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        let hash = self.hashes();
        let notes: Vec<Value> = self
            .notes
            .iter()
            .map(|note| {
                let state = match last.get(&note.path) {
                    None => "new",
                    Some(old) if *old == hash[&note.path] => "same",
                    Some(_) => "changed",
                };
                json!({ "path": note.path, "title": note.title, "url": note.url, "state": state, "locked": note.is_locked() })
            })
            .collect();
        let removed: Vec<&String> = last.keys().filter(|path| !hash.contains_key(*path)).collect();
        Ok(json!({
            "event": "overview",
            "options": self.options,
            "address": self.base_url(),
            "notes": notes,
            "removed": removed,
            "problems": self.problems,
        }))
    }

    fn hashes(&self) -> BTreeMap<String, String> {
        let hash = |note: &Note| crypto::hex(&crypto::sha256(format!("{}\n{}\n{}", note.title, note.url, note.text).as_bytes()));
        self.notes.iter().map(|note| (note.path.clone(), hash(note))).collect()
    }

    /// Makes all files of the site.
    fn build(&self) -> Result<BTreeMap<String, Vec<u8>>> {
        if self.notes.is_empty() {
            return Err("no note is meant for others yet. Add the property publish: true to a note, or choose folders".to_string());
        }
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut attachments: BTreeMap<String, String> = BTreeMap::new();
        let pages: Vec<Rendered> = (0..self.notes.len()).map(|number| page::render(self, number)).collect();
        let mut backlinks: Vec<Vec<usize>> = vec![Vec::new(); self.notes.len()];
        for (from, page) in pages.iter().enumerate() {
            if let Some(problem) = &page.problem {
                return Err(problem.clone());
            }
            attachments.extend(page.files.clone());
            // What a locked note links to is part of its secret.
            if !self.notes[from].is_locked() {
                page.links.iter().filter(|to| **to != from).for_each(|to| backlinks[*to].push(from));
            }
        }
        let navigation = self.navigation();
        let has_home = self.notes.iter().any(|note| note.url.is_empty());
        for (number, page) in pages.iter().enumerate() {
            let note = &self.notes[number];
            let html = self.page_html(number, page, &backlinks[number], &navigation, &mut attachments)?;
            files.insert(format!("{}index.html", note.url), html.into_bytes());
            for alias in &note.aliases {
                let old: Vec<String> = alias.split('/').map(slug).filter(|part| !part.is_empty()).collect();
                let file = format!("{}/index.html", old.join("/"));
                if !old.is_empty() && !files.contains_key(&file) && !self.notes.iter().any(|note| note.url == format!("{}/", old.join("/"))) {
                    let to = format!("{}{}", "../".repeat(old.len()), note.url);
                    let to = escape(&to);
                    files.insert(file, format!("<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0;url={to}\"><link rel=\"canonical\" href=\"{to}\"><a href=\"{to}\">{}</a>", escape(&note.title)).into_bytes());
                }
            }
        }
        if !has_home {
            files.insert("index.html".into(), self.start_page(&navigation).into_bytes());
        }
        let missing = self.frame("Not found", "", "<h1>Not found</h1><p>This page does not exist.</p>", "", "", &navigation, true);
        // The address of a missing page can have any depth, so its links must be absolute.
        let base = self.base_url().unwrap_or_else(|| "/".to_string());
        files.insert("404.html".into(), missing.replace(ROOT, &base).into_bytes());

        let open = |number: &usize| !self.notes[*number].is_locked();
        let index: Vec<Value> = (0..self.notes.len())
            .map(|number| {
                let (note, page) = (&self.notes[number], &pages[number]);
                if note.is_locked() {
                    return json!({ "t": note.title, "u": note.url });
                }
                let text: String = page.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_SEARCH_TEXT).collect();
                let headings: Vec<&String> = page.headings.iter().map(|(_, _, text)| text).collect();
                json!({ "t": note.title, "u": note.url, "h": headings, "x": text, "g": note.tags })
            })
            .collect();
        let edges: Vec<[usize; 2]> = (0..pages.len()).filter(open).flat_map(|from| pages[from].links.iter().map(move |to| [from, *to])).filter(|[a, b]| a != b).collect();
        let data = |value: &Value| value.to_string().into_bytes();
        if self.options.search {
            files.insert("data/search.json".into(), data(&json!(index)));
        }
        if self.options.graph {
            let nodes: Vec<Value> = self.notes.iter().map(|note| json!({ "t": note.title, "u": note.url })).collect();
            files.insert("data/graph.json".into(), data(&json!({ "nodes": nodes, "links": edges })));
        }
        files.insert("assets/site.css".into(), include_bytes!("site.css").to_vec());
        files.insert("assets/site.js".into(), include_bytes!("site.js").to_vec());
        let own_css = fs::read(self.vault.root.join("publish.css")).unwrap_or_default();
        files.insert("assets/custom.css".into(), own_css);
        for (name, path) in &attachments {
            let data = fs::read(self.vault.root.join(path)).map_err(|err| format!("{path} could not be read: {err}"))?;
            files.insert(name.clone(), data);
        }
        // GitHub would leave out files with a dot or underscore otherwise.
        files.insert(".nojekyll".into(), Vec::new());
        if !self.options.domain.is_empty() {
            files.insert("CNAME".into(), self.options.domain.clone().into_bytes());
        }
        let robots = if self.options.indexed { "User-agent: *\nAllow: /\n" } else { "User-agent: *\nDisallow: /\n" };
        let mut robots = robots.to_string();
        if let Some(base) = self.base_url().filter(|_| self.options.indexed) {
            robots.push_str(&format!("Sitemap: {base}sitemap.xml\n"));
            files.insert("sitemap.xml".into(), self.sitemap(&base).into_bytes());
            files.insert("rss.xml".into(), self.rss(&base).into_bytes());
        }
        files.insert("robots.txt".into(), robots.into_bytes());
        let mut names: Vec<&String> = files.keys().collect();
        names.sort();
        let marker = json!({ "bedrock": 1, "files": names }).to_string();
        files.insert(SITE_MARKER.into(), marker.into_bytes());
        Ok(files)
    }

    fn sitemap(&self, base: &str) -> String {
        let line = |note: &Note| {
            format!("<url><loc>{base}{}</loc><lastmod>{}</lastmod></url>\n", escape(&escape_path(&note.url)), &time::iso(note.modified)[..10])
        };
        let urls: String = self.notes.iter().map(line).collect();
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>\n")
    }

    fn rss(&self, base: &str) -> String {
        let mut notes: Vec<&Note> = self.notes.iter().collect();
        notes.sort_by_key(|note| std::cmp::Reverse(note.modified));
        let item = |note: &&Note| {
            let url = escape(&format!("{base}{}", escape_path(&note.url)));
            format!(
                "<item><title>{}</title><link>{url}</link><guid>{url}</guid><pubDate>{}</pubDate><description>{}</description></item>\n",
                escape(&note.title),
                time::rfc822(note.modified),
                escape(&note.description)
            )
        };
        let items: String = notes.iter().take(30).map(item).collect();
        let (title, about) = (escape(&self.site_title()), escape(&self.options.description));
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel><title>{title}</title><link>{}</link><description>{about}</description>\n{items}</channel></rss>\n", escape(base))
    }

    /// The folders with their notes.
    fn navigation(&self) -> String {
        #[derive(Default)]
        struct Folder<'a> {
            folders: BTreeMap<&'a str, Folder<'a>>,
            notes: Vec<&'a Note>,
        }
        fn write(folder: &Folder<'_>, out: &mut String) {
            for (name, inner) in &folder.folders {
                out.push_str(&format!("<details><summary>{}</summary>", escape(name)));
                write(inner, out);
                out.push_str("</details>");
            }
            for note in &folder.notes {
                out.push_str(&format!("<a class=\"internal\" href=\"{ROOT}{}\">{}</a>", note.url, escape(&note.title)));
            }
        }
        let mut root = Folder::default();
        for note in &self.notes {
            let mut folder = &mut root;
            if let Some((folders, _)) = note.path.rsplit_once('/') {
                for name in folders.split('/') {
                    folder = folder.folders.entry(name).or_default();
                }
            }
            folder.notes.push(note);
        }
        let mut out = String::new();
        write(&root, &mut out);
        out
    }

    fn start_page(&self, navigation: &str) -> String {
        let items: String = self.notes.iter().map(|note| format!("<li><a class=\"internal\" href=\"{ROOT}{}\">{}</a></li>", note.url, escape(&note.title))).collect();
        let content = format!("<h1>{}</h1><p>{}</p><ul>{items}</ul>", escape(&self.site_title()), escape(&self.options.description));
        self.frame(&self.site_title(), &self.options.description, &content, "", "", navigation, false).replace(ROOT, "")
    }

    fn page_html(&self, number: usize, page: &Rendered, backlinks: &[usize], navigation: &str, attachments: &mut BTreeMap<String, String>) -> Result<String> {
        let note = &self.notes[number];
        let mut article = String::new();
        if !page.has_title {
            article.push_str(&format!("<h1>{}</h1>", escape(&note.title)));
        }
        let mut side = String::new();
        if note.is_locked() {
            let salt = crypto::random::<16>()?;
            let key = crypto::pbkdf2(note.password.as_bytes(), &salt, ROUNDS);
            let way = "../".repeat(note.url.matches('/').count());
            let sealed = crypto::seal(&key, page.html.replace(ROOT, &way).as_bytes(), "")?;
            let data = crypto::base64(&[salt.as_slice(), &sealed].concat());
            article = format!(
                "<h1>{}</h1><form class=\"locked\" data-rounds=\"{ROUNDS}\" data-content=\"{data}\"><p>This page has a password.</p><input type=\"password\" aria-label=\"Password\" autocomplete=\"off\"><button>Open</button><p class=\"problem\" role=\"alert\"></p></form>",
                escape(&note.title)
            );
        } else {
            article.push_str(&page.html);
            let headings: Vec<_> = page.headings.iter().filter(|(level, ..)| (2..=4).contains(level)).collect();
            if self.options.contents && headings.len() > 1 {
                let items: String = headings.iter().map(|(level, id, text)| format!("<a class=\"level{level}\" href=\"#{}\">{}</a>", escape(id), escape(text))).collect();
                side.push_str(&format!("<nav class=\"contents\" aria-label=\"On this page\"><h2>On this page</h2>{items}</nav>"));
            }
        }
        if self.options.backlinks && !backlinks.is_empty() {
            let items: String = backlinks.iter().map(|from| &self.notes[*from]).map(|from| format!("<a class=\"internal\" href=\"{ROOT}{}\">{}</a>", from.url, escape(&from.title))).collect();
            side.push_str(&format!("<nav class=\"backlinks\" aria-label=\"Links to this page\"><h2>Links to this page</h2>{items}</nav>"));
        }
        let mut head = String::new();
        if let Some(base) = self.base_url() {
            head.push_str(&format!("<link rel=\"canonical\" href=\"{base}{0}\"><meta property=\"og:url\" content=\"{base}{0}\">", escape(&escape_path(&note.url))));
            let image = match self.find(number, &note.image, false) {
                Found::Web(url) if url.starts_with("https://") => Some(url.to_string()),
                Found::File(path) if !note.image.is_empty() && !note.is_locked() => {
                    let name = self.file_name(&path);
                    attachments.insert(name.clone(), path);
                    Some(format!("{base}{}", escape_path(&name)))
                }
                _ => None,
            };
            if let Some(image) = image {
                head.push_str(&format!("<meta property=\"og:image\" content=\"{}\"><meta name=\"twitter:card\" content=\"summary_large_image\">", escape(&image)));
            }
        }
        let description = match (note.description.is_empty(), note.is_locked()) {
            (false, _) => note.description.clone(),
            (true, true) => String::new(),
            (true, false) => page.text.split_whitespace().take(30).collect::<Vec<_>>().join(" "),
        };
        let way = "../".repeat(note.url.matches('/').count());
        Ok(self.frame(&note.title, &description, &article, &side, &head, navigation, false).replace(ROOT, &way))
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(&self, title: &str, description: &str, article: &str, side: &str, head: &str, navigation: &str, is_hidden: bool) -> String {
        let options = &self.options;
        let site = escape(&self.site_title());
        let title = escape(title);
        let full = if title == site { site.clone() } else { format!("{title} · {site}") };
        let robots = if options.indexed && !is_hidden { "" } else { "<meta name=\"robots\" content=\"noindex\">" };
        let theme = if matches!(options.theme.as_str(), "dark" | "light") { options.theme.as_str() } else { "auto" };
        let flag = |name: &str, is_on: bool| if is_on { format!(" data-{name}") } else { String::new() };
        let flags = [("previews", options.previews), ("stacked", options.stacked)].map(|(name, is_on)| flag(name, is_on)).concat();
        let part = |is_on: bool, html: String| if is_on { html } else { String::new() };
        let search = part(options.search, "<input id=\"search\" type=\"search\" placeholder=\"Search\" aria-label=\"Search\" autocomplete=\"off\"><div id=\"results\" role=\"listbox\" hidden></div>".into());
        let navigation = part(options.navigation, format!("<nav class=\"pages\" aria-label=\"Pages\">{navigation}</nav>"));
        let graph = part(options.graph, "<section class=\"graph\"><h2>Graph</h2><canvas id=\"graph\" height=\"220\" aria-label=\"Graph of linked pages\"></canvas></section>".into());
        format!(
            "<!doctype html>\n<html lang=\"en\" data-theme=\"{theme}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self'; img-src 'self' https: data:; media-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; object-src 'none'; base-uri 'none'\">\
<title>{full}</title><meta name=\"description\" content=\"{about}\"><meta property=\"og:title\" content=\"{title}\"><meta property=\"og:description\" content=\"{about}\"><meta property=\"og:type\" content=\"article\"><meta property=\"og:site_name\" content=\"{site}\">{robots}{head}\
<link rel=\"stylesheet\" href=\"{ROOT}assets/site.css\"><link rel=\"stylesheet\" href=\"{ROOT}assets/custom.css\"><script defer src=\"{ROOT}assets/site.js\"></script></head>\
<body data-root=\"{ROOT}\"{flags}><a class=\"skip\" href=\"#content\">Skip to the text</a>\
<header><button id=\"menu\" aria-label=\"Menu\">☰</button><a class=\"site internal\" href=\"{ROOT}\">{site}</a><button id=\"theme\" aria-label=\"Light or dark\">◐</button></header>\
<div class=\"layout\"><aside class=\"left\">{search}{navigation}</aside><main id=\"content\"><article>{article}</article></main><aside class=\"right\">{graph}{side}</aside></div></body></html>\n",
            about = escape(description),
        )
    }

    /// Makes the site and puts it into a folder, on GitHub Pages, or both.
    pub fn publish(&self, accounts: &mut Accounts, out: Option<&Path>, deploy: bool) -> Result<()> {
        if out.is_none() && !deploy {
            return Err("say where the site should go: --out FOLDER or --deploy github-pages".to_string());
        }
        events::progress("Making the pages", 0, self.notes.len());
        let files = self.build()?;
        if let Some(out) = out {
            write_site(out, &self.vault.root, &files)?;
        }
        let mut url = None;
        if deploy {
            url = Some(self.deploy(accounts, files)?);
            let hashes = serde_json::to_vec(&self.hashes()).map_err(|err| err.to_string())?;
            self.vault.write_file("published.json", &hashes)?;
            self.vault.log("general", &format!("Published {} notes", self.notes.len()));
        }
        events::emit(json!({ "event": "published", "notes": self.notes.len(), "url": url, "folder": out }));
        Ok(())
    }

    fn deploy(&self, accounts: &mut Accounts, files: BTreeMap<String, Vec<u8>>) -> Result<String> {
        let options = &self.options;
        github::check_name(&options.repo).map_err(|_| "choose a repository for the website first".to_string())?;
        if accounts.find(&options.account)?.kind != Kind::GitHub {
            return Err("GitHub Pages needs a GitHub account".to_string());
        }
        let is_notes = self.vault.connection().is_some_and(|sync| sync.target.eq_ignore_ascii_case(&options.repo));
        if is_notes {
            return Err("this repository has your notes in it. A website needs its own one".to_string());
        }
        let connect = |accounts: &mut Accounts| Ok::<_, String>(GitHub::new(&address(github::API), accounts.token(&options.account)?));
        let github = connect(accounts)?;
        if github.repo(&options.repo)?.is_none() {
            github.create_repo(&options.repo, false, "Website made with BedRock")?;
        }
        let main = Branch { github, repo: options.repo.clone(), branch: "main".to_string() };
        match main.head()? {
            Some(head) if main.list(&head)?.iter().any(|file| file.path == MARKER) => {
                return Err("this repository has synced notes in it. A website needs its own one".to_string());
            }
            Some(_) => {}
            None => main.write_first_file("README.md", b"Website made with BedRock. The pages are in the branch gh-pages.\n")?,
        }
        let pages = Branch { github: connect(accounts)?, repo: options.repo.clone(), branch: PAGES_BRANCH.to_string() };
        if let Some(head) = pages.head()?
            && !pages.list(&head)?.iter().any(|file| file.path == SITE_MARKER)
        {
            return Err("this repository has another website already. Choose a new one, so that nothing is replaced".to_string());
        }
        let files: Vec<(String, Vec<u8>)> = files.into_iter().collect();
        if let Some((name, _)) = files.iter().find(|(_, data)| data.len() > 95 * 1024 * 1024) {
            return Err(format!("{name} is too large for GitHub Pages"));
        }
        events::progress("Uploading the site", 0, files.len());
        pages.replace_all(&files, &format!("{} pages", self.notes.len()))?;
        let found = pages.github.enable_pages(&options.repo, PAGES_BRANCH)?;
        Ok(if found.is_empty() { self.base_url().unwrap_or_default() } else { found })
    }
}

/// Writes the site into a folder that is empty or has an older site in it.
fn write_site(out: &Path, vault: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    if !out.is_absolute() || out.starts_with(vault) || vault.starts_with(out) {
        return Err("choose a whole path outside of the vault for the website".to_string());
    }
    let wrong = |err: std::io::Error| format!("the website could not be written: {err}");
    fs::create_dir_all(out).map_err(wrong)?;
    let old: Option<Value> = fs::read(out.join(SITE_MARKER)).ok().and_then(|data| serde_json::from_slice(&data).ok());
    let is_empty = fs::read_dir(out).map_err(wrong)?.next().is_none();
    if old.is_none() && !is_empty {
        return Err("this folder has other files in it. Choose an empty one".to_string());
    }
    for name in old.iter().filter_map(|old| old["files"].as_array()).flatten().filter_map(Value::as_str) {
        let is_inside = !name.split(['/', '\\']).any(|part| part == ".." || part.contains(':')) && !name.starts_with(['/', '\\']);
        if is_inside && !files.contains_key(name) {
            let _ = fs::remove_file(out.join(name));
        }
    }
    for (name, data) in files {
        let path: PathBuf = out.join(name);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(wrong)?;
        }
        fs::write(path, data).map_err(wrong)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(notes: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("Garden");
        for (name, text) in notes {
            let path = root.join(name);
            fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            fs::write(path, text).expect("write");
        }
        // Settings of tests stay in the temp folder.
        let vault = Vault::for_tests(&root, &dir.path().join("cloud"));
        (dir, vault)
    }

    fn text(files: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
        String::from_utf8_lossy(files.get(name).unwrap_or_else(|| panic!("{name} in {:?}", files.keys()))).into_owned()
    }

    #[test]
    fn only_public_things_are_in_the_site() {
        let (_dir, vault) = vault(&[
            ("Start.md", "---\npublish: true\n---\n# Start\n[[Second|two]] [[Hidden plan]] ![[Hidden plan]] ![[pic.png|50]] ![[secret.png]]x %%a remark%%\n"),
            ("Blog/Second.md", "---\npublish: true\naliases: [Old/Name]\ntags: [a]\n---\nBack to [s](../Start.md#Start) [bad](javascript:alert) #tag\n<script>alert(1)</script>\n"),
            ("Hidden plan.md", "nobody knows"),
            ("Blog/No.md", "---\npublish: false\n---\nneither this"),
            ("Blog/Unclear.md", "---\npublish: maybe\n---\nnor this"),
            ("Blog/Draft.md", "in a chosen folder"),
            ("img/pic.png", "PNG"),
            ("unused.png", "UNUSED"),
        ]);
        Options::save(&vault, &json!({ "title": "My <site>", "home": "Start.md", "included": ["Blog"], "domain": "n.example.com" })).expect("options");
        let site = Site::load(&vault).expect("site");
        let files = site.build().expect("build");
        let names: Vec<&str> = files.keys().map(String::as_str).filter(|name| name.ends_with(".html") || name.starts_with("files/")).collect();
        assert_eq!(names[..5], ["404.html", "blog/draft/index.html", "blog/second/index.html", names[3], "index.html"]);
        assert!(names[3].starts_with("files/pic-") && names[5..] == ["old/name/index.html"]);
        let all: String = files.values().map(|data| String::from_utf8_lossy(data).into_owned()).collect();
        for secret in ["nobody knows", "neither this", "nor this", "a remark", "UNUSED", "Hidden plan.md", "<script>alert", "javascript:alert", "publish: true"] {
            assert!(!all.contains(secret), "{secret}");
        }
        let start = text(&files, "index.html");
        assert!(start.contains("href=\"blog/second/\">two</a>") && start.contains("width=\"50\""), "{start}");
        assert!(start.contains("Links to this page") && start.contains("My &lt;site&gt;"));
        assert_eq!(start.matches("<h1").count(), 1);
        assert!(!all.contains(ROOT));
        let second = text(&files, "blog/second/index.html");
        assert!(second.contains("href=\"../../#start\"") && second.contains("<span class=\"tag\">#tag</span>"), "{second}");
        assert!(second.contains("href=\"../../assets/site.css\"") && second.contains("https://n.example.com/blog/second/"));
        assert!(text(&files, "old/name/index.html").contains("url=../../blog/second/"));
        assert_eq!(text(&files, "CNAME"), "n.example.com");
        assert!(text(&files, "sitemap.xml").contains("<loc>https://n.example.com/blog/draft/</loc>"));
        assert!(text(&files, "data/graph.json").contains("\"links\":[[") );
        let overview = site.overview().expect("overview");
        assert_eq!(overview["notes"].as_array().map(Vec::len), Some(3));
        assert_eq!(overview["notes"][0]["state"], "new");
    }

    #[test]
    fn markdown_looks_like_in_the_app() {
        let (_dir, vault) = vault(&[(
            "A.md",
            "---\npublish: true\npassword: \n---\n> [!tip]- Folded **title**\n> body\n\n> [!note]\n> x\n\n> quote\n\n| a | b |\n|---|---|\n| [[A\\|me]] | 2 |\n\n- [x] done\n\n```lua\nlocal x = 1 -- <c>\n```\n\n$x^2$ ==hot== a_b [^1]\n\n[^1]: foot\n\n## One\n## One\n## <b>\n",
        )]);
        let site = Site::load(&vault).expect("site");
        let files = site.build().expect("build");
        let page = text(&files, "a/index.html");
        for expected in [
            "<details class=\"callout\" data-kind=\"tip\"><summary class=\"callout-title\">Folded <strong>title</strong></summary>",
            "<div class=\"callout\" data-kind=\"note\"><div class=\"callout-title\">Note</div>",
            "<blockquote>",
            ">me</a></td>",
            "type=\"checkbox\"",
            "<span class=\"c-keyword\">local</span>",
            "<span class=\"c-comment\">-- &lt;c&gt;</span>",
            "<msup><mi>x</mi>",
            "<mark>hot</mark>",
            "footnote",
            "id=\"one\"",
            "id=\"one-2\"",
            "On this page",
            "<h1>A</h1>",
        ] {
            assert!(page.contains(expected), "{expected}\n{page}");
        }
        assert!(text(&files, "index.html").contains("Garden"), "a list if no note is the start");
    }

    #[test]
    fn locked_pages_show_only_their_title() {
        let (_dir, vault) = vault(&[
            ("Safe.md", "---\npublish: true\npassword: open sesame\ndescription: about it\n---\n# Safe\nhidden words [[Other]]\n"),
            ("Other.md", "---\npublish: true\n---\nx ![[Safe]]\n"),
        ]);
        let files = Site::load(&vault).expect("site").build().expect("build");
        let all: String = files.values().map(|data| String::from_utf8_lossy(data).into_owned()).collect();
        assert!(!all.contains("hidden words") && !all.contains("open sesame"));
        assert!(!text(&files, "other/index.html").contains("Links to this page"));
        let page = text(&files, "safe/index.html");
        let data = page.split("data-content=\"").nth(1).and_then(|rest| rest.split('"').next()).expect("content");
        let data = crypto::from_base64(data).expect("base64");
        let key = crypto::pbkdf2(b"open sesame", &data[..16], ROUNDS);
        let html = String::from_utf8(crypto::open(&key, &data[16..], "").expect("open")).expect("text");
        assert!(html.contains("hidden words") && html.contains("href=\"../other/\""), "{html}");
    }

    #[test]
    fn files_of_a_locked_page_are_locked_too() {
        let (_dir, vault) = vault(&[
            ("Safe.md", "---\npublish: true\npassword: open sesame\ncover: photo.png\n---\n![[photo.png]] [[plan.pdf]] ![[both.png]]\n"),
            ("Open.md", "---\npublish: true\n---\n![[both.png]]\n"),
            ("photo.png", "PHOTO-SECRET"),
            ("plan.pdf", "PLAN-SECRET"),
            ("both.png", "for all"),
        ]);
        Options::save(&vault, &json!({ "repo": "me/site" })).expect("options");
        let files = Site::load(&vault).expect("site").build().expect("build");
        let all: String = files.values().map(|data| String::from_utf8_lossy(data).into_owned()).collect();
        for secret in ["PHOTO-SECRET", "PLAN-SECRET", "files/photo", "files/plan"] {
            assert!(!all.contains(secret), "{secret}");
        }
        assert!(files.keys().any(|name| name.starts_with("files/both")) && !files.keys().any(|name| name.contains("photo") || name.contains("plan")));
        let page = text(&files, "safe/index.html");
        let data = page.split("data-content=\"").nth(1).and_then(|rest| rest.split('"').next()).expect("content");
        let data = crypto::from_base64(data).expect("base64");
        let key = crypto::pbkdf2(b"open sesame", &data[..16], ROUNDS);
        let html = String::from_utf8(crypto::open(&key, &data[16..], "").expect("open")).expect("text");
        assert!(html.contains(&format!("src=\"data:image/png;base64,{}\"", crypto::base64(b"PHOTO-SECRET"))), "{html}");
        assert!(html.contains("download=\"plan.pdf\"") && html.contains(&crypto::base64(b"PLAN-SECRET")), "{html}");
    }

    /// Notes from other people can be anything. None may stop the app or bring a script along.
    #[test]
    fn strange_notes_make_harmless_pages() {
        const PARTS: [&str; 26] = [
            "<script>", "</script>", "<img src=x onerror=y>", "[a](javascript:x)", "[a](JaVaScRiPt:x)", "[a](data:text/html,x)", "\"", "'", "> ", "[!", "]", "- ", "#", "```", "$$", "$", "%%",
            "==", "|", "![[", "]]", "\n", "\n\n", "é\u{1}", "<a href='javascript:x'>", "\\frac{",
        ];
        let mut seed = 7_u32;
        let mut next = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize % below
        };
        let notes: Vec<(String, String)> = (0..400)
            .map(|n| (format!("{n}.md"), (0..60).map(|_| PARTS[next(PARTS.len())]).collect::<String>()))
            .map(|(name, text)| (name, format!("---\npublish: true\n---\n{text}")))
            .collect();
        let notes: Vec<(&str, &str)> = notes.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
        let (_dir, vault) = vault(&notes);
        for (name, data) in Site::load(&vault).expect("site").build().expect("build") {
            if name.ends_with(".html") {
                let page = String::from_utf8_lossy(&data).to_lowercase();
                assert_eq!(page.matches("<script").count(), page.matches("<script defer src=").count(), "{name}");
                assert!(!page.contains("<img src=x") && !page.contains("href=\"javascript") && !page.contains("href=\"data:") && !page.contains("<a href='"), "{name}");
            }
        }
    }

    #[test]
    fn folders_of_others_are_left_alone() {
        let (dir, vault) = vault(&[("A.md", "---\npublish: true\n---\nx"), ("B.md", "---\npublish: true\n---\ny")]);
        let out = dir.path().join("out");
        let build = || Site::load(&vault).expect("site").build().expect("build");
        fs::create_dir(&out).expect("out");
        fs::write(out.join("mine.txt"), "mine").expect("mine");
        assert!(write_site(&out, &vault.root, &build()).is_err());
        fs::remove_file(out.join("mine.txt")).expect("remove");
        write_site(&out, &vault.root, &build()).expect("write");
        assert!(out.join("b/index.html").exists());
        fs::write(out.join("mine.txt"), "mine").expect("mine");
        fs::remove_file(vault.root.join("B.md")).expect("remove");
        write_site(&out, &vault.root, &build()).expect("write");
        assert!(!out.join("b/index.html").exists() && out.join("a/index.html").exists() && out.join("mine.txt").exists());
        assert!(write_site(&vault.root.join("site"), &vault.root, &build()).is_err());
    }
}
