//! The list of skills to choose from. It comes with the program, and a newer one is kept in
//! `skills-catalog.json` after a refresh. It only has names and descriptions: the skills
//! themselves are loaded and checked when somebody wants one.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use bedrock::skills::{self, CATEGORIES};
use bedrock::vault::write_safely;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::fetch::{Place, Source, cache_folder};
use crate::remote::Result;
use crate::{events, time};

const BUILT_IN: &str = include_str!("catalog.json");
const MOST_LETTERS: usize = 200;
/// New descriptions loaded in one refresh.
const MOST_NEW: usize = 400;
const MOST_OWN: usize = 1000;
/// A source is not read again for this long.
const FRESH: i64 = 12 * 3600;
/// Sources read at once without a GitHub account, so that some requests are left for downloads.
const MOST_SOURCES: usize = 40;

/// AI tools a skill is made for. No bit means every tool.
pub const CLAUDE: u8 = 1;
pub const ANTIGRAVITY: u8 = 2;
pub const CODEX: u8 = 4;

/// Repository, title, license, category, tools, and whether its skills have different topics.
type Known = (&'static str, &'static str, &'static str, &'static str, u8, bool);

pub const SOURCES: [Known; 54] = [
    ("anthropics/skills", "Anthropic", "per skill", "writing-docs", 0, true),
    ("anthropics/knowledge-work-plugins", "Anthropic work plugins", "Apache-2.0", "business-strategy", 0, true),
    ("anthropics/claude-plugins-official", "Claude plugins", "Apache-2.0", "productivity-ai", CLAUDE, true),
    ("vercel-labs/agent-skills", "Vercel", "MIT", "frontend-motion", 0, false),
    ("obra/superpowers", "Superpowers", "MIT", "architecture", 0, false),
    ("addyosmani/agent-skills", "Addy Osmani", "MIT", "architecture", 0, true),
    ("mattpocock/skills", "Matt Pocock", "MIT", "architecture", 0, true),
    ("google-labs-code/stitch-skills", "Google Stitch", "Apache-2.0", "design-ui", ANTIGRAVITY, false),
    ("google-gemini/gemini-skills", "Google Gemini", "Apache-2.0", "productivity-ai", ANTIGRAVITY, false),
    ("googleworkspace/cli", "Google Workspace", "Apache-2.0", "productivity-ai", 0, false),
    ("emilkowalski/skills", "Emil Kowalski", "MIT", "design-ui", 0, false),
    ("Leonxlnx/taste-skill", "Taste", "MIT", "design-ui", 0, false),
    ("pbakaus/impeccable", "Impeccable", "Apache-2.0", "design-ui", 0, false),
    ("cathrynlavery/diagram-design", "Diagram Design", "MIT", "design-ui", 0, false),
    ("greensock/gsap-skills", "GSAP", "MIT", "frontend-motion", 0, false),
    ("remotion-dev/skills", "Remotion", "see source", "frontend-motion", 0, false),
    ("expo/skills", "Expo", "MIT", "frontend-motion", 0, false),
    ("callstackincubator/agent-skills", "Callstack", "MIT", "frontend-motion", 0, false),
    ("flutter/skills", "Flutter", "BSD", "frontend-motion", 0, false),
    ("android/skills", "Android", "Apache-2.0", "frontend-motion", 0, false),
    ("supabase/agent-skills", "Supabase", "MIT", "backend-systems", 0, false),
    ("neondatabase/agent-skills", "Neon", "Apache-2.0", "backend-systems", 0, false),
    ("cloudflare/skills", "Cloudflare", "Apache-2.0", "backend-systems", 0, false),
    ("hashicorp/agent-skills", "HashiCorp", "MPL-2.0", "backend-systems", 0, false),
    ("stripe/ai", "Stripe", "MIT", "backend-systems", 0, false),
    ("denoland/skills", "Deno", "MIT", "backend-systems", 0, false),
    ("dotnet/skills", ".NET", "MIT", "backend-systems", 0, false),
    ("microsoft/skills", "Microsoft", "MIT", "backend-systems", 0, false),
    ("Jeffallan/claude-skills", "Jeff Allan", "MIT", "backend-systems", 0, true),
    ("wshobson/agents", "wshobson", "MIT", "backend-systems", 0, true),
    ("alirezarezvani/claude-skills", "Alireza Rezvani", "MIT", "business-strategy", 0, true),
    ("github/awesome-copilot", "Awesome Copilot", "MIT", "productivity-ai", 0, true),
    ("garrytan/gstack", "gstack", "MIT", "architecture", 0, true),
    ("DietrichGebert/ponytail", "Ponytail", "MIT", "architecture", 0, false),
    ("tw93/Waza", "Waza", "MIT", "productivity-ai", 0, true),
    ("coreyhaines31/marketingskills", "Marketing Skills", "MIT", "business-strategy", 0, false),
    ("phuryn/pm-skills", "PM Skills", "MIT", "business-strategy", 0, false),
    ("deanpeters/Product-Manager-Skills", "Product Manager Skills", "see source", "business-strategy", 0, false),
    ("obsidianmd/obsidian-skills", "Obsidian", "MIT", "writing-docs", 0, false),
    ("blader/humanizer", "Humanizer", "MIT", "writing-docs", 0, false),
    ("JimLiu/baoyu-skills", "Baoyu", "MIT", "writing-docs", 0, false),
    ("trailofbits/skills", "Trail of Bits", "CC-BY-SA-4.0", "security-qa", 0, false),
    ("getsentry/skills", "Sentry", "Apache-2.0", "security-qa", 0, true),
    ("huggingface/skills", "Hugging Face", "Apache-2.0", "productivity-ai", 0, false),
    ("muratcankoylan/Agent-Skills-for-Context-Engineering", "Context Engineering", "MIT", "productivity-ai", 0, false),
    ("ayghri/i-have-adhd", "I have ADHD", "MIT", "productivity-ai", 0, false),
    ("nidhinjs/prompt-master", "Prompt Master", "MIT", "productivity-ai", 0, false),
    ("janestreet/agent_skills", "Jane Street", "MIT", "productivity-ai", 0, false),
    ("morluto/rea", "Reverse Engineer Anything", "MIT", "security-qa", 0, false),
    ("gamedev-skills/awesome-gamedev-agent-skills", "Game development", "Apache-2.0", "games-3d", 0, false),
    ("arjun988/blender-skills", "Blender", "MIT", "games-3d", 0, false),
    ("K-Dense-AI/scientific-agent-skills", "Scientific Skills", "MIT", "science-research", 0, false),
    ("Orchestra-Research/AI-Research-SKILLs", "AI Research", "MIT", "science-research", 0, false),
    ("nextlevelbuilder/ui-ux-pro-max-skill", "UI UX Pro Max", "MIT", "design-ui", 0, false),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Origin {
    pub repo: String,
    pub title: String,
    pub license: String,
    /// When its list of skills was last read.
    pub checked: i64,
    /// Added by the user.
    pub is_own: bool,
}

/// Source, folder in the repository, name, description, category, tools, featured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry(pub usize, pub String, pub String, pub String, pub usize, pub u8, pub bool);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    /// Day of the built-in list this one started from.
    pub version: String,
    pub sources: Vec<Origin>,
    pub skills: Vec<Entry>,
}

fn file() -> Option<PathBuf> {
    cache_folder().map(|folder| folder.join("skills-catalog.json"))
}

impl Catalog {
    fn built_in() -> Result<Self> {
        serde_json::from_str(BUILT_IN).map_err(|err| format!("the built-in list of skills is damaged: {err}"))
    }

    /// The refreshed list, or the built-in one if that is newer. Own sources are always kept.
    pub fn load() -> Result<Self> {
        let built_in = Self::built_in()?;
        let kept: Option<Self> = file().and_then(|file| serde_json::from_slice(&fs::read(file).ok()?).ok());
        Ok(match kept {
            Some(kept) if !kept.is_valid() => built_in,
            Some(kept) if kept.version >= built_in.version => kept,
            Some(old) => built_in.with_own(&old),
            None => built_in,
        })
    }

    fn is_valid(&self) -> bool {
        self.skills.iter().all(|entry| entry.0 < self.sources.len() && entry.4 < CATEGORIES.len())
    }

    fn with_own(mut self, old: &Self) -> Self {
        for (at, source) in old.sources.iter().enumerate().filter(|(_, source)| source.is_own) {
            let number = self.sources.len();
            self.sources.push(source.clone());
            let own = old.skills.iter().filter(|entry| entry.0 == at);
            self.skills.extend(own.map(|entry| Entry(number, entry.1.clone(), entry.2.clone(), entry.3.clone(), entry.4, entry.5, entry.6)));
        }
        self
    }

    fn save(&self) -> Result<()> {
        let file = file().ok_or("Windows has no folder for app data")?;
        let wrong = |err: std::io::Error| format!("the list of skills could not be saved: {err}");
        fs::create_dir_all(file.parent().unwrap_or(&file)).map_err(wrong)?;
        write_safely(&file, &serde_json::to_vec(self).map_err(|err| err.to_string())?).map_err(wrong)
    }

    pub fn public(&self) -> Value {
        let categories: Vec<Value> = CATEGORIES.iter().map(|(name, label)| json!([name, label])).collect();
        json!({ "event": "skills-catalog", "version": self.version, "categories": categories, "sources": self.sources, "skills": self.skills })
    }

    /// Replaces the skills of a source by the ones that are there now.
    fn update(&mut self, at: usize, paths: Vec<String>, texts: HashMap<String, String>) {
        let mut old: HashMap<String, Entry> = HashMap::new();
        self.skills.retain(|entry| {
            let is_other = entry.0 != at;
            if !is_other {
                old.insert(entry.1.clone(), entry.clone());
            }
            is_other
        });
        let repo = self.sources[at].repo.clone();
        let mut names = HashSet::new();
        for path in paths {
            let entry = match (texts.get(&path), old.remove(&path)) {
                (Some(text), _) => describe(at, &repo, &path, text),
                (None, known) => known,
            };
            // Some repositories have the same skill several times. The first has the shortest path.
            if let Some(entry) = entry.filter(|entry| names.insert(entry.2.to_lowercase())) {
                self.skills.push(entry);
            }
        }
        self.sources[at].checked = time::now();
    }
}

/// The short and simple paths first.
pub fn in_order(mut paths: Vec<String>) -> Vec<String> {
    paths.sort_by_key(|path| (path.split('/').count(), path.clone()));
    paths
}

fn shorten(text: &str) -> String {
    let Some((cut, _)) = text.char_indices().nth(MOST_LETTERS) else {
        return text.to_string();
    };
    let start = &text[..cut];
    let end = start.rfind(". ").filter(|end| *end > 80).map(|end| end + 1).or_else(|| start.rfind(' ')).unwrap_or(cut);
    if start[..end].ends_with('.') { start[..end].to_string() } else { format!("{}…", start[..end].trim_end_matches([',', ';', ':', ' '])) }
}

/// Reads one `SKILL.md`. Without a description nobody could choose it.
pub fn describe(at: usize, repo: &str, path: &str, text: &str) -> Option<Entry> {
    let (name, description) = skills::meta(text);
    let description = description?;
    let own = || if path.is_empty() { repo } else { path }.rsplit('/').next().unwrap_or(path).to_string();
    let name: String = name.unwrap_or_else(own).chars().take(80).collect();
    let known = SOURCES.iter().find(|known| known.0.eq_ignore_ascii_case(repo));
    let (default, tools, is_mixed) = known.map_or(("productivity-ai", 0, true), |known| (known.3, known.4, known.5));
    let category = if is_mixed { classify(&name, &description, path).unwrap_or(default) } else { default };
    let category = CATEGORIES.iter().position(|(slug, _)| *slug == category)?;
    let is_featured = FEATURED.iter().any(|(from, names)| from.eq_ignore_ascii_case(repo) && (*names == "*" || names.split(' ').any(|known| known == name)));
    let tools = if tools == 0 { tools_of(&name, &description) } else { tools };
    Some(Entry(at, path.to_string(), name, shorten(&description), category, tools, is_featured))
}

/// Tools a skill is clearly made for, by what it says about itself.
fn tools_of(name: &str, description: &str) -> u8 {
    let text = format!("{name} {description}").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let mut tools = 0;
    if has(&["claude code", "claude.md", "claude-code", "claude plugin", "claude-md"]) {
        tools |= CLAUDE;
    }
    if has(&["antigravity", "gemini cli", "gemini.md"]) {
        tools |= ANTIGRAVITY;
    }
    if has(&["codex"]) {
        tools |= CODEX;
    }
    // Made for all of them.
    if tools == CLAUDE | ANTIGRAVITY | CODEX { 0 } else { tools }
}

/// The category whose words come up most, the ones in the name first.
fn classify(name: &str, description: &str, path: &str) -> Option<&'static str> {
    const WORDS: [(&str, &str); 10] = [
        ("design-ui", "design ui ux figma accessibility a11y visual typography color brand branding logo wireframe mockup layout canvas poster illustration icon adobe photoshop illustrator presentation slide slides theme"),
        ("frontend-motion", "frontend react nextjs vue angular svelte css tailwind animation motion gsap javascript typescript component components browser mobile ios swift swiftui android flutter expo native webgl threejs web landing storybook shadcn"),
        ("backend-systems", "backend api apis database sql postgres postgresql mysql mongodb redis server serverless docker kubernetes k8s terraform aws azure gcp cloud devops deploy deployment pipeline ci cd microservices microservice python django fastapi flask rust go golang java spring kotlin dotnet csharp php laravel ruby rails graphql grpc kafka queue infrastructure helm linux bash shell observability monitoring prometheus grafana sre etl airflow dbt spark data-pipeline nodejs cosmos cpp"),
        ("architecture", "architecture architect refactor refactoring patterns pattern codebase monorepo plan planning spec specification tdd debugging debug domain-driven ddd adr legacy migration technical-debt review implementation git commit branch"),
        ("business-strategy", "business marketing sales strategy pricing finance financial revenue customer customers market campaign campaigns seo growth product roadmap prd stakeholder investor startup ceo cfo cto cmo hr hiring recruiting legal contract compliance budget invoice crm lead leads okr ads ad advertising ecommerce accounting forecast competitor competitive deal deals vendor payroll procurement commercial signup conversion cro churn onboarding accountant ecommerce saas headcount bookkeeping meetings executive"),
        ("writing-docs", "writing write documentation docs document documents readme blog article editor editing copy copywriting content translation markdown pdf docx xlsx pptx word excel powerpoint email newsletter report changelog summarize meeting notes comic"),
        ("security-qa", "security secure vulnerability vulnerabilities audit auditing threat exploit penetration owasp test testing tests qa e2e playwright cypress jest pytest coverage fuzzing malware forensics secrets sast incident risk gdpr soc2 iso cve xss injection regression"),
        ("productivity-ai", "agent agents ai llm prompt prompts mcp rag embedding embeddings automation memory productivity assistant copilot gemini openai langchain model hook hooks subagent subagents tasks calendar slack"),
        ("games-3d", "game games unity unreal godot 3d blender shader shaders gameplay roblox voxel multiplayer"),
        ("science-research", "research scientific science biology chemistry physics statistics statistical academic paper papers genomics clinical literature bioinformatics experiment simulation dataset machine-learning ml mathematics math"),
    ];
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 1).map(ToString::to_string).collect()
    };
    let (name, description, mut path) = (words(name), words(description), words(path));
    // Names of folders that say nothing about the topic.
    path.retain(|word| !matches!(word.as_str(), "agents" | "agent" | "skill" | "skills" | "docs"));
    let score = |list: &str| -> usize {
        let known: HashSet<&str> = list.split(' ').collect();
        let count = |words: &[String]| words.iter().map(String::as_str).collect::<HashSet<_>>().intersection(&known).count();
        // The folders above the skill often name the topic.
        count(&name) * 4 + count(&path) * 2 + count(&description)
    };
    let (best, points) = WORDS.iter().map(|(category, list)| (*category, score(list))).rev().max_by_key(|(_, points)| *points)?;
    (points > 1).then_some(best)
}

/// Reads the lists of all sources again. Stops early if GitHub allows no more requests, and goes
/// on with the oldest ones the next time.
pub fn refresh(source: &Source) -> Result<Catalog> {
    let mut catalog = Catalog::load()?;
    let is_old = |at: &usize| {
        let origin = &catalog.sources[*at];
        origin.is_own || time::now() - origin.checked > FRESH
    };
    let mut order: Vec<usize> = (0..catalog.sources.len()).filter(is_old).collect();
    order.sort_by_key(|at| (!catalog.sources[*at].is_own, catalog.sources[*at].checked));
    let later = order.len().saturating_sub(if source.has_account() { order.len() } else { MOST_SOURCES });
    order.truncate(order.len() - later);
    let (mut new, mut problem) = (0, None);
    for (done, at) in order.iter().enumerate() {
        events::progress(&format!("Reading {}", catalog.sources[*at].title), done, order.len());
        match read_source(source, &catalog, *at, MOST_NEW.saturating_sub(new)) {
            Ok((paths, texts)) => {
                new += texts.len();
                catalog.update(*at, paths, texts);
            }
            Err(err) => {
                let is_over = err.contains("allows no more") || err.starts_with("offline");
                problem = Some(err);
                if is_over {
                    break;
                }
            }
        }
    }
    catalog.save()?;
    // Sources that were not read stay as they were.
    let text = match problem {
        Some(problem) => format!("Not all sources could be read: {problem}"),
        None if later > 0 => format!("{} sources are up to date. Refresh again in an hour for the other {later}", order.len()),
        None => "The list is up to date".to_string(),
    };
    events::emit(json!({ "event": "note", "text": text }));
    Ok(catalog)
}

type Found = (Vec<String>, HashMap<String, String>);

/// The skills of a source, and the texts of the ones that are not in the list yet.
fn read_source(source: &Source, catalog: &Catalog, at: usize, most: usize) -> Result<Found> {
    let repo = &catalog.sources[at].repo;
    let paths = in_order(source.newest_skills(repo)?);
    let known: HashSet<&str> = catalog.skills.iter().filter(|entry| entry.0 == at).map(|entry| entry.1.as_str()).collect();
    let new: Vec<String> = paths.iter().filter(|path| !known.contains(path.as_str())).take(most).cloned().collect();
    let files: Vec<String> = new.iter().map(|path| format!("{path}/{}", skills::FILE).trim_start_matches('/').to_string()).collect();
    let texts = source.files(repo, "HEAD", &files)?;
    let texts = texts.into_iter().map(|text| String::from_utf8_lossy(&text).into_owned());
    Ok((paths, new.into_iter().zip(texts).collect()))
}

/// Adds a repository the user chose.
pub fn add(source: &Source, address: &str) -> Result<Catalog> {
    let repo = Place::parse(address)?.repo;
    let mut catalog = Catalog::load()?;
    if let Some(known) = catalog.sources.iter().find(|known| known.repo.eq_ignore_ascii_case(&repo)) {
        return Err(format!("{} is already in the list", known.repo));
    }
    let at = catalog.sources.len();
    catalog.sources.push(Origin { title: repo.clone(), repo, license: "see source".into(), checked: 0, is_own: true });
    let (paths, texts) = read_source(source, &catalog, at, MOST_OWN)?;
    catalog.update(at, paths, texts);
    if !catalog.skills.iter().any(|entry| entry.0 == at) {
        return Err("the skills in this repository have no description".to_string());
    }
    catalog.save()?;
    Ok(catalog)
}

/// Removes a repository the user added.
pub fn remove(repo: &str) -> Result<Catalog> {
    let mut catalog = Catalog::load()?;
    let at = catalog.sources.iter().position(|known| known.is_own && known.repo.eq_ignore_ascii_case(repo));
    let at = at.ok_or("only sources you added can be removed")?;
    catalog.sources.remove(at);
    catalog.skills.retain(|entry| entry.0 != at);
    for entry in catalog.skills.iter_mut().filter(|entry| entry.0 > at) {
        entry.0 -= 1;
    }
    catalog.save()?;
    Ok(catalog)
}

/// Skills shown first, by source. A star means all.
const FEATURED: [(&str, &str); 39] = [
    ("nextlevelbuilder/ui-ux-pro-max-skill", "ui-ux-pro-max"),
    ("anthropics/skills", "frontend-design skill-creator mcp-builder docx pdf pptx xlsx webapp-testing canvas-design theme-factory web-artifacts-builder claude-api doc-coauthoring algorithmic-art"),
    ("vercel-labs/agent-skills", "*"),
    ("obra/superpowers", "*"),
    ("addyosmani/agent-skills", "*"),
    ("google-labs-code/stitch-skills", "design-md stitch::generate-design taste-design enhance-prompt shadcn-ui stitch::react-components"),
    ("google-gemini/gemini-skills", "gemini-api-dev gemini-live-api-dev gemini-embeddings-rag"),
    ("googleworkspace/cli", "gws-calendar gws-docs gws-drive gws-gmail gws-sheets gws-gmail-triage"),
    ("emilkowalski/skills", "*"),
    ("Leonxlnx/taste-skill", "design-taste-frontend taste-copywriting taste-brand-mark taste-illustrate"),
    ("pbakaus/impeccable", "*"),
    ("cathrynlavery/diagram-design", "*"),
    ("greensock/gsap-skills", "*"),
    ("remotion-dev/skills", "remotion-best-practices remotion-create remotion-captions"),
    ("expo/skills", "expo-overview expo-router expo-animation expo-native-ui expo-design-system expo-upgrade"),
    ("callstackincubator/agent-skills", "react-native-best-practices react-navigation upgrading-react-native"),
    ("flutter/skills", "flutter-build-responsive-layout flutter-fix-layout-issues flutter-apply-architecture-best-practices"),
    ("android/skills", "edge-to-edge jetpack-compose-performance testing-setup android-intent-security"),
    ("supabase/agent-skills", "*"),
    ("neondatabase/agent-skills", "neon neon-postgres neon-auth postgres-best-practices"),
    ("cloudflare/skills", "cloudflare agents-sdk durable-objects wrangler workers-best-practices web-perf"),
    ("hashicorp/agent-skills", "terraform-style-guide terraform-test refactor-module"),
    ("stripe/ai", "stripe-best-practices stripe-docs stripe-projects"),
    ("denoland/skills", "deno deno-deploy"),
    ("mattpocock/skills", "tdd grill-me research prototype codebase-design diagnosing-bugs code-review handoff to-spec triage writing-for-agents teach"),
    ("coreyhaines31/marketingskills", "copywriting seo-audit pricing content-strategy marketing-plan cro launch emails ads social customer-research marketing-psychology ai-seo offers cold-email"),
    ("phuryn/pm-skills", "create-prd business-model competitor-analysis customer-journey-map gtm-strategy ideal-customer-profile"),
    ("obsidianmd/obsidian-skills", "*"),
    ("blader/humanizer", "*"),
    ("JimLiu/baoyu-skills", "baoyu-infographic baoyu-diagram baoyu-slide-deck baoyu-translate baoyu-youtube-transcript"),
    ("trailofbits/skills", "codeql semgrep audit-context-building differential-review fp-check modern-python property-based-testing sharp-edges supply-chain-risk-auditor variant-analysis cargo-fuzz"),
    ("getsentry/skills", "code-review find-bugs security-review commit pr-writer gha-security-review skill-scanner"),
    ("huggingface/skills", "hf-cli huggingface-datasets huggingface-gradio transformers-js trl-training"),
    ("muratcankoylan/Agent-Skills-for-Context-Engineering", "context-fundamentals context-compression memory-systems multi-agent-patterns tool-design evaluation"),
    ("ayghri/i-have-adhd", "*"),
    ("nidhinjs/prompt-master", "*"),
    ("gamedev-skills/awesome-gamedev-agent-skills", "game-ai game-feel game-loop game-ui-ux godot-gdscript godot-2d-movement fps-shooter camera-systems audio-design unity-csharp-scripting unreal-blueprints procedural-gen"),
    ("arjun988/blender-skills", "blender-director blender-modeler animation lighting materials rigging lowpoly-style geometry-nodes export-pipeline voxel-style"),
    ("K-Dense-AI/scientific-agent-skills", "biopython citation-management literature-review matplotlib scientific-writing statistical-analysis scikit-learn exploratory-data-analysis hypothesis-generation astropy"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_list_is_complete() {
        let catalog = Catalog::built_in().expect("list");
        assert!(catalog.is_valid());
        assert_eq!(catalog.sources.len(), SOURCES.len());
        assert!(catalog.skills.len() > 2900, "{}", catalog.skills.len());
        for (at, (_, label)) in CATEGORIES.iter().enumerate() {
            assert!(catalog.skills.iter().filter(|entry| entry.4 == at).count() > 40, "{label}");
        }
        for (at, source) in catalog.sources.iter().enumerate() {
            assert!(catalog.skills.iter().any(|entry| entry.0 == at), "{}", source.repo);
        }
        let mut ids = HashSet::new();
        for Entry(at, path, name, description, ..) in &catalog.skills {
            let id = format!("{}/{path}", catalog.sources[*at].repo);
            Place::parse(&id).unwrap_or_else(|err| panic!("{id}: {err}"));
            assert!(ids.insert(id) && !name.is_empty() && !description.is_empty() && description.chars().count() <= MOST_LETTERS + 1);
        }
        for (repo, names) in FEATURED {
            for name in names.split(' ').filter(|name| *name != "*") {
                let is_there = catalog.skills.iter().any(|entry| entry.6 && entry.2 == name && catalog.sources[entry.0].repo == repo);
                assert!(is_there, "{repo} {name}");
            }
        }
    }

    #[test]
    fn topics_and_tools_are_recognized() {
        let topic = |name: &str, description: &str| classify(name, description, "");
        assert_eq!(topic("sql-optimizer", "Makes database queries fast"), Some("backend-systems"));
        assert_eq!(topic("landing", "Build a React landing page with CSS"), Some("frontend-motion"));
        assert_eq!(topic("e2e-testing", "Playwright tests"), Some("security-qa"));
        assert_eq!(topic("x", "y"), None);
        assert_eq!(tools_of("a", "for Claude Code and Codex"), CLAUDE | CODEX);
        assert_eq!(tools_of("a", "for Claude Code, Codex and Gemini CLI"), 0);
        assert!(shorten(&"word ".repeat(90)).ends_with("word…"));
    }

    #[test]
    fn own_sources_survive_a_newer_list() {
        let mut old = Catalog::built_in().expect("list");
        let at = old.sources.len();
        old.sources.push(Origin { repo: "me/x".into(), title: "me/x".into(), license: String::new(), checked: 0, is_own: true });
        let text = "---\nname: mine\ndescription: d\n---\n";
        old.update(at, in_order(vec!["b/mine".into(), "mine".into()]), HashMap::from([("mine".into(), text.into()), ("b/mine".into(), text.into())]));
        let new = Catalog::built_in().expect("list").with_own(&old);
        assert!(new.is_valid());
        let own: Vec<_> = new.skills.iter().filter(|entry| new.sources[entry.0].is_own).collect();
        assert_eq!(own.len(), 1, "the same skill is listed once");
        assert_eq!(own[0].1, "mine");
    }
}
