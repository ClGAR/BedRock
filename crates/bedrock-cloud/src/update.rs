//! Looks for a newer BedRock on GitHub and installs it with its own setup file.

use std::fs;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::accounts::address;
use crate::crypto::{hex, sha256};
use crate::github;
use crate::http::Http;
use crate::remote::Result;
use crate::skills::fetch::cache_folder;

/// The public repository whose releases are the versions of BedRock.
const REPOSITORY: &str = "ClGAR/BedRock";
const SETUP: &str = "BedRock-Setup.exe";
const THIS: &str = env!("CARGO_PKG_VERSION");

struct Release {
    tag: String,
    /// SHA-256 of the setup file, as GitHub measured it when it was uploaded.
    hash: String,
}

/// `v1.2.3` or `1.2.3`. Anything else is not a version.
fn parse(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.').map(|part| {
        part.bytes().all(|byte| byte.is_ascii_digit()).then(|| part.parse().ok()).flatten()
    });
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

fn is_newer(tag: &str) -> bool {
    parse(tag).is_some_and(|version| Some(version) > parse(THIS))
}

/// The newest version, if it is newer than this one and has a setup file.
fn newest(http: &Http) -> Result<Option<Release>> {
    let url = format!("{}/repos/{REPOSITORY}/releases/latest", address(github::API));
    let answer = http.send("GET", &url, &[("Accept", "application/vnd.github+json"), ("X-GitHub-Api-Version", "2022-11-28")], None)?;
    if answer.status == 404 {
        return Ok(None);
    }
    if !answer.is_ok() {
        return Err(format!("GitHub: {}", answer.problem()));
    }
    let release = answer.json();
    let tag = release["tag_name"].as_str().unwrap_or_default();
    let setup = release["assets"].as_array().into_iter().flatten().find(|file| file["name"] == SETUP);
    let hash = setup.and_then(|file| file["digest"].as_str()?.strip_prefix("sha256:"));
    Ok(hash.filter(|_| is_newer(tag)).map(|hash| Release { tag: tag.to_string(), hash: hash.to_lowercase() }))
}

fn said(event: &str, release: Option<&Release>) -> Value {
    json!({ "event": event, "version": release.map_or("", |release| release.tag.trim_start_matches('v')) })
}

pub fn check() -> Result<Value> {
    Ok(said("update", newest(&Http::default())?.as_ref()))
}

/// Downloads the setup file of the newest version, compares it with what was uploaded, and runs it.
pub fn install() -> Result<Value> {
    // The setup file always goes to one place. Another copy of BedRock would stay as it is.
    let here = std::env::current_exe().map_err(|err| err.to_string())?;
    if bedrock::install::folder().is_none_or(|folder| here.parent() != Some(&folder)) {
        return Err("this copy of BedRock was not installed with the setup file".to_string());
    }
    let http = Http::default();
    let release = newest(&http)?.ok_or("there is no newer version")?;
    let url = address(&format!("https://github.com/{REPOSITORY}/releases/download/{}/{SETUP}", release.tag));
    let answer = http.send("GET", &url, &[], None)?;
    if !answer.is_ok() {
        return Err(format!("the new version could not be downloaded: error {}", answer.status));
    }
    if hex(&sha256(&answer.body)) != release.hash {
        return Err("the downloaded file is not the one that was uploaded. Nothing was changed".to_string());
    }
    let folder = cache_folder().ok_or("Windows did not say where files of this user are")?.join("update");
    let setup = folder.join(SETUP);
    let done = fs::create_dir_all(&folder).and_then(|()| fs::write(&setup, &answer.body)).and_then(|()| {
        Command::new(&setup).arg("--quiet").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()
    });
    let _ = fs::remove_dir_all(&folder);
    match done {
        Ok(status) if status.success() => Ok(said("updated", Some(&release))),
        Ok(_) => Err("the new version could not be installed".to_string()),
        Err(err) => Err(format!("the new version could not be installed: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(parse("v1.10.2"), Some([1, 10, 2]));
        for wrong in ["", "v1.2", "1.2.3.4", "1.2.x", "1.2.3-beta", "1..3", "v+1.2.3", "../1.2.3", "vv1.2.3"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
        assert!(parse("0.10.0") > parse("0.9.9"));
        assert!(is_newer("v999.0.0") && !is_newer(THIS) && !is_newer("v0.0.1") && !is_newer("newest"));
    }
}
