//! `bedrock-cloud`: accounts, sync and publishing, for the app and for the command line.
//! Everything it says is one JSON object per line. Secrets are only read from standard input.

use std::collections::HashMap;
use std::io::{BufRead, Read};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use bedrock_cloud::ai;
use bedrock_cloud::accounts::{self, Accounts, Identity, Kind};
use bedrock_cloud::crypto::Secret;
use bedrock_cloud::events::emit;
use bedrock_cloud::publish;
use bedrock_cloud::remote::Result;
use bedrock_cloud::skills;
use bedrock_cloud::sync::Filter;
use bedrock_cloud::update;
use bedrock_cloud::vaults::{self, Connection, Vault};
use serde_json::{Value, json};

const HELP: &str = "bedrock-cloud: accounts, sync and publishing for BedRock

  accounts                                   show the accounts
  identity --name N --handle H               set the local name
  sign-in github-token                       the token comes from standard input
  sign-in github [--client-id ID]            with a code on github.com
  sign-in google [--client-id ID]            in the browser; a client secret may come from standard input
  sign-in webdav --url U --user N            the password comes from standard input
  sign-in s3 --endpoint U --bucket B --key K [--region R]     the secret comes from standard input
  sign-out ID
  repositories --account ID                  private repositories BedRock may use

  connect --vault PATH --account ID|folder --target T [--encrypt] [--create] [--device NAME]
                                             a passphrase comes from standard input
  disconnect --vault PATH
  options --vault PATH                       settings as JSON from standard input
  status --vault PATH
  sync --vault PATH [--dry-run] [--allow-deletes] [--watch [SECONDS]]
  history --vault PATH --note NOTE
  version --vault PATH --note NOTE --id ID   shows an old version

  publish --vault PATH [--list] [--out FOLDER] [--deploy github-pages]
  publish-options --vault PATH               settings as JSON from standard input

  ai status                                  which AI tools know BedRock
  ai connect claude|codex|antigravity --vault PATH
                                             changes the settings of that tool
  ai disconnect claude|codex|antigravity

  update check                               whether there is a newer BedRock
  update install                             downloads, checks and installs it

  skills catalog [--refresh] [--add REPO] [--remove REPO]
                                             skills to choose from
  skills inspect ID|URL [--commit C]         downloads to memory and checks, saves nothing
  skills install ID|URL --vault PATH [--category C] [--commit C] [--accept] [--replace]
                                             --accept: despite dangers, --replace: also changed files
  skills install-many --vault PATH           a list as JSON from standard input, only safe ones
  skills installed --vault PATH [--check]    --check looks for newer versions
  skills export FOLDER --target claude|antigravity|codex|universal [--vault PATH] [--look] [--replace]
                                             copies to an AI tool, --look only says where to
";

/// `--name value` and `--switch`, after the words of the command.
struct Args {
    words: Vec<String>,
    options: HashMap<String, String>,
}

impl Args {
    fn read(args: impl Iterator<Item = String>) -> Self {
        const SWITCHES: [&str; 11] =
            ["encrypt", "create", "dry-run", "allow-deletes", "list", "no-auto", "refresh", "check", "look", "accept", "replace"];
        let mut args = args.peekable();
        let (mut words, mut options) = (Vec::new(), HashMap::new());
        while let Some(arg) = args.next() {
            let Some(name) = arg.strip_prefix("--") else {
                words.push(arg);
                continue;
            };
            let value = if SWITCHES.contains(&name) { None } else { args.next_if(|next| !next.starts_with("--")) };
            options.insert(name.to_string(), value.unwrap_or_default());
        }
        Self { words, options }
    }

    fn has(&self, name: &str) -> bool {
        self.options.contains_key(name)
    }

    fn get(&self, name: &str) -> &str {
        self.options.get(name).map_or("", String::as_str)
    }

    fn needed(&self, name: &str) -> Result<&str> {
        Some(self.get(name)).filter(|value| !value.is_empty()).ok_or_else(|| format!("--{name} is missing"))
    }

    fn vault(&self) -> Result<Vault> {
        Vault::new(&PathBuf::from(self.needed("vault")?))
    }
}

/// One line from standard input. Command lines can be seen by other programs, this cannot.
fn read_secret() -> Result<Secret> {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|err| err.to_string())?;
    Ok(Secret::new(line.trim_end_matches(['\r', '\n'])))
}

fn read_json() -> Result<Value> {
    let mut text = String::new();
    std::io::stdin().lock().read_to_string(&mut text).map_err(|err| err.to_string())?;
    serde_json::from_str(&text).map_err(|_| "the settings are not valid JSON".to_string())
}

fn sign_in(args: &Args, accounts: &mut Accounts) -> Result<()> {
    let account = match args.words.get(1).map(String::as_str) {
        Some("github-token") => accounts::github_with_token(read_secret()?)?,
        Some("github") => {
            let app = accounts.app(Kind::GitHub, args.get("client-id"), Secret::default())?;
            let account = accounts::github_with_code(&app.id)?;
            accounts.remember_app(Kind::GitHub, app);
            account
        }
        Some("google") => {
            let app = accounts.app(Kind::Google, args.get("client-id"), read_secret()?)?;
            let account = accounts::google(&app.id, app.secret.clone())?;
            accounts.remember_app(Kind::Google, app);
            account
        }
        Some("webdav") => accounts::webdav(args.needed("url")?, args.needed("user")?, read_secret()?)?,
        Some("s3") => accounts::s3(
            args.needed("endpoint")?,
            args.get("region"),
            args.needed("bucket")?,
            args.needed("key")?,
            read_secret()?,
        )?,
        _ => return Err("sign in with github-token, github, google, webdav or s3".to_string()),
    };
    accounts.put(account);
    accounts.save()
}

fn device_name(args: &Args) -> String {
    let given = args.get("device").trim();
    let name = if given.is_empty() { std::env::var("COMPUTERNAME").unwrap_or_default() } else { given.to_string() };
    if name.is_empty() { "This computer".to_string() } else { name }
}

fn connect(args: &Args, accounts: &mut Accounts) -> Result<()> {
    let vault = args.vault()?;
    let (account, target) = (args.needed("account")?, args.get("target"));
    let passphrase = read_secret()?;
    if args.has("create") {
        vaults::create_repo(accounts, account, target, true)?;
    }
    let old = vault.connection();
    let connection = Connection {
        account: account.to_string(),
        target: target.to_string(),
        encrypted: args.has("encrypt"),
        device: device_name(args),
        filter: old.map_or_else(Filter::default, |old| old.filter),
        auto: !args.has("no-auto"),
    };
    vault.connect(accounts, connection, Some(passphrase))?;
    emit(vault.status());
    Ok(())
}

fn sync(args: &Args, accounts: &mut Accounts) -> Result<()> {
    let vault = args.vault()?;
    let pause = args.has("watch").then(|| args.get("watch").parse().unwrap_or(60_u64).max(10));
    loop {
        let result = vault.sync(accounts, args.has("allow-deletes"), args.has("dry-run"));
        match (&result, pause) {
            (Ok(report), _) => emit(json!({ "event": "synced", "changes": report.changes(), "report": report })),
            // A pause without network is normal, so watching goes on.
            (Err(problem), Some(_)) => emit(json!({ "event": "error", "text": problem })),
            (Err(_), None) => {}
        }
        let Some(pause) = pause else {
            return result.map(|_| ());
        };
        std::thread::sleep(Duration::from_secs(pause));
    }
}

fn skills(args: &Args, accounts: &mut Accounts) -> Result<()> {
    let word = |at: usize| args.words.get(at).map(String::as_str);
    let wanted = || word(2).ok_or("which skill?");
    let source = skills::fetch::Source::new(accounts);
    emit(match word(1) {
        Some("catalog") if args.has("add") => skills::catalog::add(&source, args.needed("add")?)?.public(),
        Some("catalog") if args.has("remove") => skills::catalog::remove(args.needed("remove")?)?.public(),
        Some("catalog") if args.has("refresh") => skills::catalog::refresh(&source)?.public(),
        Some("catalog") => skills::catalog::Catalog::load()?.public(),
        Some("inspect") => skills::inspect(&source, wanted()?, args.get("commit"))?,
        Some("install") => {
            let install = skills::Install {
                id: wanted()?,
                vault: args.needed("vault")?,
                category: args.get("category"),
                commit: args.get("commit"),
                accept: args.has("accept"),
                replace: args.has("replace"),
            };
            skills::install(&source, &install)?
        }
        Some("install-many") => skills::install_many(&source, args.needed("vault")?, &read_json()?)?,
        Some("installed") => skills::installed(args.has("check").then_some(&source), args.needed("vault")?)?,
        Some("export") => skills::export(wanted()?, args.get("vault"), args.needed("target")?, args.has("look"), args.has("replace"))?,
        _ => return Err("use skills catalog, inspect, install, install-many, installed or export".to_string()),
    });
    Ok(())
}

fn run(args: &Args) -> Result<()> {
    // Needs no account.
    if args.words.first().is_some_and(|word| word == "update") {
        emit(match args.words.get(1).map(String::as_str) {
            Some("check") => update::check()?,
            Some("install") => update::install()?,
            _ => return Err("use update check or update install".to_string()),
        });
        return Ok(());
    }
    let mut accounts = Accounts::load()?;
    match args.words.first().map(String::as_str) {
        Some("accounts") => emit(accounts.public()),
        Some("identity") => {
            accounts.identity = Identity { name: args.get("name").trim().into(), handle: args.get("handle").trim().into() };
            accounts.save()?;
            emit(accounts.public());
        }
        Some("sign-in") => {
            sign_in(args, &mut accounts)?;
            emit(accounts.public());
        }
        Some("sign-out") => {
            let id = args.words.get(1).ok_or("which account?")?;
            accounts.list.retain(|account| account.id != *id);
            accounts.save()?;
            emit(accounts.public());
        }
        Some("repositories") => vaults::show_repos(&mut accounts, args.needed("account")?)?,
        Some("connect") => connect(args, &mut accounts)?,
        Some("disconnect") => {
            let vault = args.vault()?;
            vault.disconnect(&mut accounts)?;
            emit(vault.status());
        }
        Some("options") => {
            let vault = args.vault()?;
            let mut connection = vault.connection().ok_or("this vault is not connected")?;
            let new = read_json()?;
            if let Some(filter) = new.get("filter") {
                connection.filter = serde_json::from_value(filter.clone()).map_err(|_| "these settings are not valid")?;
            }
            if let Some(auto) = new["auto"].as_bool() {
                connection.auto = auto;
            }
            vault.save_connection(&connection)?;
            emit(vault.status());
        }
        Some("status") => emit(args.vault()?.status()),
        Some("sync") => sync(args, &mut accounts)?,
        Some("history") => {
            let note = args.needed("note")?;
            let versions = args.vault()?.history(&mut accounts, note)?;
            emit(json!({ "event": "history", "note": note, "versions": versions }));
        }
        Some("version") => {
            let (note, id) = (args.needed("note")?, args.needed("id")?);
            let data = args.vault()?.read_version(&mut accounts, note, id)?;
            let text = String::from_utf8(data).map_err(|_| "this version is not a text")?;
            emit(json!({ "event": "version", "note": note, "id": id, "text": text }));
        }
        Some("publish") => {
            let vault = args.vault()?;
            let site = publish::Site::load(&vault)?;
            if args.has("list") {
                emit(site.overview()?);
                return Ok(());
            }
            let deploy = match args.get("deploy") {
                "" => false,
                "github-pages" => true,
                other => return Err(format!("{other} is not known. Use github-pages, or --out for another host")),
            };
            let out = Some(args.get("out")).filter(|out| !out.is_empty()).map(PathBuf::from);
            site.publish(&mut accounts, out.as_deref(), deploy)?;
        }
        Some("publish-options") => {
            let vault = args.vault()?;
            publish::Options::save(&vault, &read_json()?)?;
            emit(publish::Site::load(&vault)?.overview()?);
        }
        Some("ai") => {
            let computer = ai::Computer::this()?;
            let server = std::env::current_exe().map_err(|err| err.to_string())?.with_file_name("bedrock-mcp.exe");
            let tool = args.words.get(2).map_or("", String::as_str);
            match args.words.get(1).map(String::as_str) {
                Some("connect") => computer.connect(tool, &server, args.needed("vault")?, &ai::run_program)?,
                Some("disconnect") => computer.disconnect(tool, &ai::run_program)?,
                _ => {}
            }
            emit(computer.status(&server));
        }
        Some("skills") => skills(args, &mut accounts)?,
        _ => print!("{HELP}"),
    }
    Ok(())
}

fn main() -> ExitCode {
    bedrock::crash::watch("bedrock-cloud");
    match run(&Args::read(std::env::args().skip(1))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            match problem.strip_prefix("NEEDS_CONFIRMATION ") {
                Some(text) => emit(json!({ "event": "confirm", "text": text })),
                None => emit(json!({ "event": "error", "text": problem })),
            }
            ExitCode::FAILURE
        }
    }
}
