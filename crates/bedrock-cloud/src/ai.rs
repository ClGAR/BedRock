//! Connects AI tools with BedRock's server, and only when the user asked for it. Claude Code and
//! Codex change their own settings through their own commands. Antigravity has no such command,
//! so its file is changed here, with a copy of the old one beside it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::remote::Result;

/// The name BedRock has in all tools.
const NAME: &str = "bedrock";
const TOOLS: [(&str, &str); 3] = [("claude", "Claude Code"), ("codex", "Codex"), ("antigravity", "Antigravity")];

/// Where the tools are looked for.
pub struct Computer {
    home: PathBuf,
    claude_settings: PathBuf,
    codex_settings: PathBuf,
    /// Folders with programs.
    programs: Vec<PathBuf>,
}

/// What a tool starts: the program and the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    command: String,
    args: Vec<String>,
}

/// Runs a program with these words. Says what went wrong.
pub type Run<'a> = &'a dyn Fn(&Path, &[&str]) -> Result<()>;

pub fn run_program(program: &Path, words: &[&str]) -> Result<()> {
    let mut command = Command::new(program);
    command.args(words).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    let name = program.file_stem().unwrap_or_default().to_string_lossy();
    let output = command.output().map_err(|err| format!("{name} could not be started: {err}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let last = said.lines().rfind(|line| !line.trim().is_empty()).unwrap_or("it gave no reason");
    Err(format!("{name} did not accept this: {last}"))
}

fn read_json(path: &Path) -> Result<Value> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(err) => return Err(format!("{} could not be read: {err}", path.display())),
    };
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(text).map_err(|err| format!("{} is not valid, so it was left alone: {err}", path.display()))
}

fn link_in_json(settings: &Value) -> Option<Link> {
    let entry = settings.get("mcpServers")?.get(NAME)?;
    let args = entry["args"].as_array().into_iter().flatten();
    Some(Link {
        command: entry["command"].as_str().unwrap_or_default().to_string(),
        args: args.filter_map(|arg| arg.as_str().map(str::to_string)).collect(),
    })
}

/// The quoted texts of a line of TOML.
fn quoted(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find(['"', '\'']) {
        let mark = rest.as_bytes()[start] as char;
        let inner = &rest[start + 1..];
        let mut is_escaped = false;
        let end = inner.char_indices().find(|(_, c)| {
            let is_end = *c == mark && !is_escaped;
            is_escaped = mark == '"' && *c == '\\' && !is_escaped;
            is_end
        });
        let Some((end, _)) = end else {
            break;
        };
        let raw = &inner[..end];
        found.push(if mark == '"' { serde_json::from_str(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_string()) } else { raw.to_string() });
        rest = &inner[end + 1..];
    }
    found
}

fn link_in_toml(text: &str) -> Option<Link> {
    let head = format!("[mcp_servers.{NAME}]");
    let mut lines = text.lines().map(str::trim).skip_while(|line| *line != head);
    lines.next()?;
    let mut link = Link { command: String::new(), args: Vec::new() };
    let mut is_in_args = false;
    for line in lines.take_while(|line| !line.starts_with("[mcp_") && !line.starts_with("[[") && !(line.starts_with('[') && line.ends_with(']') && !line.contains(['"', '\'']))) {
        let value = line.split_once('=').map(|(key, value)| (key.trim(), value));
        match value {
            Some(("command", value)) if !is_in_args => link.command = quoted(value).into_iter().next().unwrap_or_default(),
            Some(("args", value)) if !is_in_args => {
                link.args = quoted(value);
                is_in_args = !value.trim_end().ends_with(']');
            }
            _ if is_in_args => {
                link.args.extend(quoted(line));
                is_in_args = !line.ends_with(']');
            }
            _ => {}
        }
    }
    Some(link)
}

fn same_path(a: &str, b: &str) -> bool {
    let plain = |path: &str| path.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    plain(a) == plain(b)
}

impl Computer {
    pub fn this() -> Result<Self> {
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let home = var("USERPROFILE").ok_or("Windows has no user folder")?;
        let mut programs: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
        programs.push(home.join(".local").join("bin"));
        programs.extend(var("APPDATA").map(|folder| folder.join("npm")));
        Ok(Self {
            claude_settings: var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.clone()).join(".claude.json"),
            codex_settings: var("CODEX_HOME").unwrap_or_else(|| home.join(".codex")).join("config.toml"),
            home,
            programs,
        })
    }

    fn program(&self, name: &str) -> Option<PathBuf> {
        let files = self.programs.iter().filter(|folder| folder.is_absolute());
        files.flat_map(|folder| ["exe", "cmd"].map(|end| folder.join(format!("{name}.{end}")))).find(|file| file.is_file())
    }

    fn settings_of(&self, tool: &str) -> PathBuf {
        let gemini = self.home.join(".gemini");
        let (new, old) = (gemini.join("config"), gemini.join("antigravity"));
        match tool {
            "claude" => self.claude_settings.clone(),
            "codex" => self.codex_settings.clone(),
            _ if !new.is_dir() && old.is_dir() => old.join("mcp_config.json"),
            _ => new.join("mcp_config.json"),
        }
    }

    fn is_found(&self, tool: &str) -> bool {
        match tool {
            "antigravity" => self.settings_of(tool).parent().is_some_and(Path::is_dir),
            _ => self.program(tool).is_some(),
        }
    }

    fn link(&self, tool: &str) -> Result<Option<Link>> {
        let path = self.settings_of(tool);
        if tool != "codex" {
            return Ok(link_in_json(&read_json(&path)?));
        }
        match fs::read_to_string(&path) {
            Ok(text) => Ok(link_in_toml(&text)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("{} could not be read: {err}", path.display())),
        }
    }

    /// All tools, and whether they know BedRock.
    pub fn status(&self, server: &Path) -> Value {
        let tools = TOOLS.iter().map(|(id, name)| {
            let (link, problem) = match self.link(id) {
                Ok(link) => (link, String::new()),
                Err(problem) => (None, problem),
            };
            let is_current = link.as_ref().is_some_and(|link| same_path(&link.command, &server.to_string_lossy()));
            let vault = link.as_ref().and_then(|link| link.args.first()).cloned().unwrap_or_default();
            json!({
                "id": id, "name": name, "is_found": self.is_found(id), "is_connected": link.is_some(), "is_current": is_current,
                "vault": vault, "place": self.settings_of(id), "problem": problem,
            })
        });
        json!({ "event": "ai-tools", "tools": tools.collect::<Vec<_>>() })
    }

    pub fn connect(&self, tool: &str, server: &Path, vault: &str, run: Run) -> Result<()> {
        if !server.is_file() {
            return Err("bedrock-mcp.exe is missing beside BedRock".to_string());
        }
        if !Path::new(vault).is_dir() {
            return Err("the folder of this vault does not exist".to_string());
        }
        let old = self.link(tool)?;
        let new = Link { command: server.to_string_lossy().into_owned(), args: vec![vault.to_string()] };
        if old.as_ref() == Some(&new) {
            return Ok(());
        }
        if tool == "antigravity" {
            self.change_file(tool, Some(&new))?;
        } else {
            let program = self.found_program(tool)?;
            // A name can only be used once.
            if old.is_some() {
                run(&program, &remove_words(tool))?;
            }
            if let Err(problem) = add(tool, &program, &new, run) {
                if let Some(old) = &old {
                    let _ = add(tool, &program, old, run);
                }
                return Err(problem);
            }
        }
        // Said to be connected only if it can be read back.
        if self.link(tool)?.is_some_and(|link| same_path(&link.command, &new.command) && link.args == new.args) {
            Ok(())
        } else {
            Err(format!("the tool said yes, but BedRock is not in {}", self.settings_of(tool).display()))
        }
    }

    pub fn disconnect(&self, tool: &str, run: Run) -> Result<()> {
        if self.link(tool)?.is_none() {
            return Ok(());
        }
        if tool == "antigravity" { self.change_file(tool, None) } else { run(&self.found_program(tool)?, &remove_words(tool)) }
    }

    fn found_program(&self, tool: &str) -> Result<PathBuf> {
        if !TOOLS.iter().any(|(id, _)| *id == tool) {
            return Err("the tool is claude, codex or antigravity".to_string());
        }
        self.program(tool).ok_or_else(|| format!("the command {tool} was not found on this computer"))
    }

    /// Sets or removes only BedRock's own entry.
    fn change_file(&self, tool: &str, link: Option<&Link>) -> Result<()> {
        let path = self.settings_of(tool);
        let mut settings = read_json(&path)?;
        let wrong = || format!("{} looks different than expected, so it was left alone", path.display());
        let servers = settings.as_object_mut().ok_or_else(wrong)?.entry("mcpServers").or_insert_with(|| json!({}));
        let servers = servers.as_object_mut().ok_or_else(wrong)?;
        match link {
            Some(link) => servers.insert(NAME.to_string(), json!({ "command": link.command, "args": link.args })),
            None => servers.remove(NAME),
        };
        let failed = |err: std::io::Error| format!("{} could not be changed: {err}", path.display());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        if path.is_file() {
            fs::copy(&path, path.with_extension("json.before-bedrock")).map_err(failed)?;
        }
        let text = serde_json::to_string_pretty(&settings).map_err(|err| err.to_string())?;
        bedrock::vault::write_safely(&path, format!("{text}\n").as_bytes()).map_err(failed)
    }
}

fn remove_words(tool: &str) -> Vec<&'static str> {
    if tool == "claude" { vec!["mcp", "remove", "--scope", "user", NAME] } else { vec!["mcp", "remove", NAME] }
}

fn add(tool: &str, program: &Path, link: &Link, run: Run) -> Result<()> {
    let mut words = if tool == "claude" { vec!["mcp", "add", "--scope", "user", NAME, "--"] } else { vec!["mcp", "add", NAME, "--"] };
    words.push(&link.command);
    words.extend(link.args.iter().map(String::as_str));
    run(program, &words)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn computer() -> (tempfile::TempDir, Computer, PathBuf, String) {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("My home");
        for folder in ["bin", ".gemini/config", "vault ü"] {
            fs::create_dir_all(home.join(folder)).expect("folder");
        }
        for file in ["bin/claude.exe", "bin/codex.cmd", "bedrock-mcp.exe"] {
            fs::write(home.join(file), "").expect("file");
        }
        let computer = Computer {
            claude_settings: home.join(".claude.json"),
            codex_settings: home.join("config.toml"),
            programs: vec![home.join("bin")],
            home: home.clone(),
        };
        let vault = home.join("vault ü").to_string_lossy().into_owned();
        (dir, computer, home.join("bedrock-mcp.exe"), vault)
    }

    #[test]
    fn antigravity_keeps_its_other_servers() {
        let (_dir, computer, server, vault) = computer();
        let path = computer.settings_of("antigravity");
        let before = r#"{"mcpServers":{"other":{"command":"x","args":["1"],"env":{"K":"V"}}},"more":2}"#;
        fs::write(&path, before).expect("write");
        let never: Run = &|_, _| panic!("no program is needed");
        computer.connect("antigravity", &server, &vault, never).expect("connect");
        let now = read_json(&path).expect("json");
        assert_eq!((&now["mcpServers"]["other"]["env"]["K"], &now["more"]), (&json!("V"), &json!(2)));
        assert_eq!(now["mcpServers"]["bedrock"]["args"], json!([vault]));
        assert_eq!(fs::read_to_string(path.with_extension("json.before-bedrock")).expect("copy"), before);
        let tool = computer.status(&server)["tools"][2].clone();
        assert_eq!((&tool["is_connected"], &tool["is_current"], &tool["vault"]), (&json!(true), &json!(true), &json!(vault)));
        computer.disconnect("antigravity", never).expect("disconnect");
        assert_eq!(read_json(&path).expect("json"), serde_json::from_str::<Value>(before).expect("json"));

        for wrong in ["{ // a comment\n}", "[]", r#"{"mcpServers":[]}"#] {
            fs::write(&path, wrong).expect("write");
            assert!(computer.connect("antigravity", &server, &vault, never).is_err());
            assert_eq!(fs::read_to_string(&path).expect("read"), wrong, "left alone");
        }
    }

    #[test]
    fn claude_and_codex_change_their_settings_themselves() {
        let (_dir, computer, server, vault) = computer();
        let said = RefCell::new(Vec::new());
        // Does what the real programs do.
        let run = |program: &Path, words: &[&str]| -> Result<()> {
            said.borrow_mut().push(words[..words.len().min(5)].join(" "));
            let args = words.iter().skip_while(|word| **word != "--").skip(1).collect::<Vec<_>>();
            let is_claude = program.ends_with("claude.exe");
            let text = match (is_claude, args.as_slice()) {
                (true, []) => "{}".to_string(),
                (false, []) => String::new(),
                (true, [command, rest @ ..]) => json!({ "mcpServers": { "bedrock": { "type": "stdio", "command": command, "args": rest } } }).to_string(),
                (false, [command, rest @ ..]) => format!("model = \"x\"\n\n[mcp_servers.bedrock]\ncommand = {}\nargs = {}\n\n[other]\nargs = [\"no\"]\n", json!(command), json!(rest)),
            };
            fs::write(if is_claude { &computer.claude_settings } else { &computer.codex_settings }, text).map_err(|err| err.to_string())
        };
        for tool in ["claude", "codex"] {
            computer.connect(tool, &server, &vault, &run).expect("connect");
            assert_eq!(computer.link(tool).expect("link").expect("connected").args, [vault.clone()]);
            computer.connect(tool, &server, &vault, &run).expect("again");
        }
        assert_eq!(said.borrow().len(), 2, "nothing to do the second time");
        assert_eq!(said.borrow()[0], "mcp add --scope user bedrock");
        assert!(said.borrow()[1].starts_with("mcp add bedrock -- "));
        // Another vault: the old entry goes first.
        let other = computer.home.to_string_lossy().into_owned();
        computer.connect("claude", &server, &other, &run).expect("change");
        assert_eq!(said.borrow()[2], "mcp remove --scope user bedrock");
        assert_eq!(computer.link("claude").expect("link").expect("connected").args, [other]);
        computer.disconnect("codex", &run).expect("disconnect");
        assert_eq!(computer.link("codex"), Ok(None));
        assert!(computer.connect("nothing", &server, &vault, &run).is_err());
        let fails: Run = &|_, _| Ok(());
        assert!(computer.connect("codex", &server, &vault, fails).expect_err("not there").contains("said yes"));
    }

    #[test]
    fn toml_is_read_in_all_its_shapes() {
        let read = |text: &str| link_in_toml(text).map(|link| (link.command, link.args));
        let wanted = Some(("C:\\a b\\x.exe".to_string(), vec!["D:\\v".to_string()]));
        assert_eq!(read("[mcp_servers.bedrock]\ncommand = 'C:\\a b\\x.exe'\nargs = ['D:\\v']\n"), wanted);
        assert_eq!(read("[mcp_servers.bedrock]\nargs = [\n  \"D:\\\\v\",\n]\ncommand = \"C:\\\\a b\\\\x.exe\"\n[mcp_servers.z]\ncommand = \"no\""), wanted);
        assert_eq!(read("[mcp_servers.other]\ncommand = 'x'"), None);
    }
}
