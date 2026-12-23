//! Finds the skills that fit to what somebody writes about, by the words both have in common.
//! Nothing leaves the computer for this.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::{starter, vault_config};

/// Words that say nothing about a topic.
const PLAIN: &str = " the and for with from that this your you are not all any can use used using uses into when what how why who new old \
 one two make makes making made create creates creating build builds building note notes file files folder skill skills index readme agents \
 project projects plan planning plans decision decisions knowledge daily guide guides reference references about user users work works working \
 app apps tool tools code task tasks system systems help helps claude agent data based best practices readme list set via its has have will \
 them they their more most than then also only each such over under between out get gets test change changes add adds step steps name names \
 like time day days first need needs want wants write writes writing review ask asks part parts run runs start untitled ";

/// Words of a text in lowercase, without plain ones and numbers.
pub fn words(text: &str) -> HashSet<String> {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| word.chars().count() > 2);
    words
        .map(str::to_lowercase)
        .filter(|word| !word.chars().any(|c| c.is_ascii_digit()) && !PLAIN.contains(&format!(" {word} ")))
        .collect()
}

/// In how many texts each word is.
pub fn count<'a>(texts: impl Iterator<Item = &'a str>) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for text in texts {
        for word in words(text) {
            *counts.entry(word).or_default() += 1;
        }
    }
    counts
}

/// The words in the names and folders of the notes somebody wrote.
pub fn topics(root: &Path, notes: &[PathBuf]) -> HashMap<String, usize> {
    let names: Vec<String> = notes.iter().map(|note| vault_config::relative(root, note)).collect();
    let is_own = |name: &&String| !starter::is_starter(name) && !["skills/", "templates/", "Categories/"].iter().any(|folder| name.starts_with(folder));
    count(names.iter().filter(is_own).map(|name| name.trim_end_matches(".md")))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    /// Place in the list of skills.
    pub at: usize,
    pub score: f32,
    /// The words that fit, the most telling first.
    pub because: Vec<String>,
}

/// The skills, as name and description, that fit best to the counted words.
pub fn rank<'a>(skills: impl Iterator<Item = (&'a str, &'a str)>, topics: &HashMap<String, usize>) -> Vec<Suggestion> {
    let skills: Vec<_> = skills.map(|(name, about)| (words(name), words(about))).collect();
    let mut known: HashMap<&str, usize> = HashMap::new();
    for (name, about) in &skills {
        for word in name.union(about) {
            *known.entry(word).or_default() += 1;
        }
    }
    let all = skills.len() as f32;
    let mut found = Vec::new();
    for (at, (name, about)) in skills.iter().enumerate() {
        let mut fitting: Vec<(f32, &String)> = name
            .union(about)
            .filter_map(|word| {
                let notes = *topics.get(word)? as f32;
                // A word many skills have says little about one of them.
                let rare = (all / known[word.as_str()] as f32).ln().max(0.1);
                let place = if name.contains(word) { 3.0 } else { 1.0 };
                Some(((1.0 + notes).ln() * rare * place, word))
            })
            .collect();
        if fitting.is_empty() {
            continue;
        }
        fitting.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        // Long descriptions have more words and are not better for that.
        let score = fitting.iter().take(4).map(|(score, _)| score).sum();
        found.push(Suggestion { at, score, because: fitting.iter().take(3).map(|(_, word)| word.to_string()).collect() });
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.at.cmp(&b.at)));
    // Not twenty times the same topic.
    let mut topics: HashMap<String, usize> = HashMap::new();
    found.retain(|suggestion| {
        let seen = topics.entry(suggestion.because[0].clone()).or_default();
        *seen += 1;
        *seen <= 4
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_fit_by_their_topic() {
        let skills = [
            ("roblox-datastores", "Save player data in Roblox"),
            ("seo-audit", "Find problems of a website"),
            ("cooking", "Recipes with pasta"),
            ("animation-basics", "Animation for games and websites"),
        ];
        let topics = count(["Roblox/Cat game.md", "Roblox/Animation ideas.md", "Pasta 2026.md", "Projects/Plan.md"].into_iter());
        assert_eq!(topics.get("roblox"), Some(&2));
        assert!(!topics.contains_key("projects") && !topics.contains_key("2026"));
        let found = rank(skills.into_iter(), &topics);
        let names: Vec<_> = found.iter().map(|fit| skills[fit.at].0).collect();
        assert_eq!(names, ["roblox-datastores", "animation-basics", "cooking"]);
        assert_eq!(found[0].because, ["roblox"]);
        assert!(rank(skills.into_iter(), &HashMap::new()).is_empty());
    }
}
