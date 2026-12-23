//! The accounts of the user, stored encrypted by Windows, and signing in.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::crypto::{self, Secret};
use crate::events;
use crate::github::{self, GitHub};
use crate::http::{Http, escape, unescape};
use crate::remote::Result;
use crate::time;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    GitHub,
    Google,
    WebDav,
    S3,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::GitHub => "github",
            Kind::Google => "google",
            Kind::WebDav => "webdav",
            Kind::S3 => "s3",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub kind: Kind,
    /// Login name or address.
    pub name: String,
    /// What the account may do, or where it is.
    pub detail: String,
    /// Settings that are not secret.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    secrets: BTreeMap<String, Secret>,
    /// When the access ends and must be renewed.
    #[serde(default)]
    expires: Option<i64>,
}

impl Account {
    fn new(kind: Kind, name: &str, detail: &str) -> Self {
        Self {
            id: format!("{}:{}", kind.name(), name.to_lowercase()),
            kind,
            name: name.to_string(),
            detail: detail.to_string(),
            values: BTreeMap::new(),
            secrets: BTreeMap::new(),
            expires: None,
        }
    }

    pub fn value(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    pub fn secret(&self, key: &str) -> Secret {
        self.secrets.get(key).cloned().unwrap_or_default()
    }

    /// Everything that may be shown.
    pub fn public(&self) -> Value {
        json!({ "id": self.id, "kind": self.kind, "name": self.name, "detail": self.detail, "values": self.values })
    }
}

/// Name for new notes and shared vaults. Works without any account.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Identity {
    pub name: String,
    pub handle: String,
}

/// What GitHub or Google knows BedRock by.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppId {
    pub id: String,
    #[serde(default)]
    pub secret: Secret,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Accounts {
    #[serde(default)]
    pub identity: Identity,
    #[serde(default)]
    pub list: Vec<Account>,
    /// The app of each service that was signed in with last, so it is asked for only once.
    #[serde(default)]
    apps: BTreeMap<String, AppId>,
    /// Keys of encrypted vaults.
    #[serde(default)]
    keys: BTreeMap<String, Secret>,
}

/// `BEDROCK_CLOUD_HOME` keeps tests away from the real accounts.
fn home() -> Option<PathBuf> {
    std::env::var_os("BEDROCK_CLOUD_HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

fn file() -> Result<PathBuf> {
    let folder = home().or_else(|| std::env::var_os("APPDATA").map(|folder| PathBuf::from(folder).join("BedRock")));
    Ok(folder.ok_or("Windows has no folder for app settings")?.join("accounts.bin"))
}

impl Accounts {
    pub fn load() -> Result<Self> {
        match fs::read(file()?) {
            Ok(locked) => Self::parse(&crypto::unprotect(&locked)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(format!("the accounts could not be read: {err}")),
        }
    }

    fn parse(data: &[u8]) -> Result<Self> {
        serde_json::from_slice(data).map_err(|_| "the stored accounts are damaged".to_string())
    }

    pub fn save(&self) -> Result<()> {
        let path = file()?;
        let wrong = |err: std::io::Error| format!("the accounts could not be saved: {err}");
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(wrong)?;
        }
        let data = serde_json::to_vec(self).map_err(|err| err.to_string())?;
        bedrock::vault::write_safely(&path, &crypto::protect(&data)?).map_err(wrong)
    }

    pub fn put(&mut self, account: Account) {
        self.list.retain(|known| known.id != account.id);
        self.list.push(account);
    }

    pub fn find(&self, id: &str) -> Result<&Account> {
        self.list.iter().find(|account| account.id == id).ok_or_else(|| "this account is not signed in".to_string())
    }

    /// The app with this ID, or the one used last if there is none.
    pub fn app(&self, kind: Kind, id: &str, secret: Secret) -> Result<AppId> {
        match id.trim() {
            "" => self.apps.get(kind.name()).cloned().ok_or_else(|| "BedRock has no ID for this sign-in yet".to_string()),
            id => Ok(AppId { id: id.to_string(), secret }),
        }
    }

    pub fn remember_app(&mut self, kind: Kind, app: AppId) {
        self.apps.insert(kind.name().to_string(), app);
    }

    pub fn key(&self, vault: &str) -> Option<crypto::Key> {
        crypto::from_base64(self.keys.get(vault)?.expose())?.try_into().ok()
    }

    pub fn set_key(&mut self, vault: &str, key: Option<&crypto::Key>) {
        match key {
            Some(key) => self.keys.insert(vault.to_string(), Secret::new(crypto::base64(key))),
            None => self.keys.remove(vault),
        };
    }

    pub fn public(&self) -> Value {
        json!({
            "event": "accounts",
            "identity": self.identity,
            "accounts": self.list.iter().map(Account::public).collect::<Vec<_>>(),
            "apps": self.apps.keys().collect::<Vec<_>>(),
        })
    }

    /// A token that works now. Renews it if it ends soon.
    pub fn token(&mut self, id: &str) -> Result<Secret> {
        let account = self.find(id)?;
        if account.expires.is_none_or(|end| end > time::now() + 120) {
            return Ok(account.secret("token"));
        }
        let renewed = match account.kind {
            Kind::GitHub => renew(account, GITHUB_TOKEN)?,
            Kind::Google => renew(account, GOOGLE_TOKEN)?,
            Kind::WebDav | Kind::S3 => return Ok(account.secret("token")),
        };
        let token = renewed.secret("token");
        self.put(renewed);
        self.save()?;
        Ok(token)
    }
}

const GITHUB_CODE: &str = "https://github.com/login/device/code";
const GITHUB_TOKEN: &str = "https://github.com/login/oauth/access_token";
const GOOGLE_LOGIN: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_USER: &str = "https://www.googleapis.com/oauth2/v3/userinfo";
const GOOGLE_SCOPES: &str = "https://www.googleapis.com/auth/drive.file https://www.googleapis.com/auth/userinfo.email";

/// The address of a service. Tests put a server on this computer in its place. The finished app
/// never does, or another program could have the tokens sent to itself.
pub fn address(real: &str) -> String {
    if !cfg!(debug_assertions) {
        return real.to_string();
    }
    let Some(test) = std::env::var("BEDROCK_CLOUD_TEST_SERVER").ok().filter(|test| test.starts_with("http://127.0.0.1:")) else {
        return real.to_string();
    };
    let path = real.split_once("://").and_then(|(_, rest)| rest.split_once('/')).map_or("", |(_, path)| path);
    format!("{test}/{path}").trim_end_matches('/').to_string()
}

fn take_tokens(account: &mut Account, answer: &Value) -> Result<()> {
    let text = |key: &str| answer[key].as_str().filter(|text| !text.is_empty());
    let token = text("access_token").ok_or("the sign-in gave no access")?;
    account.secrets.insert("token".into(), Secret::new(token));
    if let Some(refresh) = text("refresh_token") {
        account.secrets.insert("refresh".into(), Secret::new(refresh));
    }
    account.expires = answer["expires_in"].as_i64().map(|seconds| time::now() + seconds);
    Ok(())
}

fn renew(account: &Account, url: &str) -> Result<Account> {
    let (refresh, client_secret) = (account.secret("refresh"), account.secret("client_secret"));
    if refresh.is_empty() {
        return Err(format!("the sign-in of {} has ended. Sign in again in Settings", account.name));
    }
    let mut fields = vec![
        ("client_id", account.value("client_id")),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.expose()),
    ];
    if !client_secret.is_empty() {
        fields.push(("client_secret", client_secret.expose()));
    }
    let answer = Http::default().send_form(&address(url), &fields)?;
    let json = answer.json();
    if !answer.is_ok() || json["error"].is_string() {
        return Err(format!("the sign-in of {} has ended. Sign in again in Settings", account.name));
    }
    let mut renewed = account.clone();
    take_tokens(&mut renewed, &json)?;
    Ok(renewed)
}

/// Checks a personal access token and makes an account of it.
pub fn github_with_token(token: Secret) -> Result<Account> {
    let token = Secret::new(token.expose().trim());
    if token.is_empty() || token.expose().chars().any(|c| !c.is_ascii_graphic()) {
        return Err("this does not look like a token".to_string());
    }
    let (login, scopes) = GitHub::new(&address(github::API), token.clone()).user()?;
    let detail = match scopes.as_str() {
        "" => "Token for chosen repositories".to_string(),
        scopes => format!("Token with: {scopes}"),
    };
    let mut account = Account::new(Kind::GitHub, &login, &detail);
    account.secrets.insert("token".into(), token);
    Ok(account)
}

/// Signs in on a web page with a short code. Nothing secret is needed for this.
pub fn github_with_code(client_id: &str) -> Result<Account> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err("the client ID of your GitHub App is missing".to_string());
    }
    let http = Http::default();
    let answer = http.send_form(&address(GITHUB_CODE), &[("client_id", client_id)])?;
    let start = answer.json();
    let (Some(device), Some(code)) = (start["device_code"].as_str(), start["user_code"].as_str()) else {
        return Err(match start["error"].as_str() {
            Some("device_flow_disabled") => "switch on \"Enable Device Flow\" in the settings of your GitHub App".to_string(),
            _ => format!("GitHub: {}", answer.problem()),
        });
    };
    // Shown to the user, so it must be GitHub's own page.
    let page = start["verification_uri"].as_str().filter(|page| page.starts_with("https://github.com/"));
    let page = page.unwrap_or("https://github.com/login/device");
    events::emit(json!({ "event": "code", "code": code, "url": page }));
    let mut pause = start["interval"].as_u64().unwrap_or(5).clamp(1, 60);
    let end = Instant::now() + Duration::from_secs(start["expires_in"].as_u64().unwrap_or(900));
    while Instant::now() < end {
        sleep(Duration::from_secs(pause));
        let fields = [
            ("client_id", client_id),
            ("device_code", device),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ];
        let answer = http.send_form(&address(GITHUB_TOKEN), &fields)?;
        let json = answer.json();
        match json["error"].as_str() {
            Some("authorization_pending") => {}
            Some("slow_down") => pause = json["interval"].as_u64().unwrap_or(pause + 5),
            Some("access_denied") => return Err("the sign-in was cancelled on GitHub".to_string()),
            Some("expired_token") => break,
            Some(_) => return Err(format!("GitHub: {}", answer.problem())),
            None => {
                let mut account = Account::new(Kind::GitHub, "", "GitHub App, chosen repositories only");
                take_tokens(&mut account, &json)?;
                let (login, _) = GitHub::new(&address(github::API), account.secret("token")).user()?;
                account.id = format!("github:{}", login.to_lowercase());
                account.name = login;
                account.values.insert("client_id".into(), client_id.to_string());
                return Ok(account);
            }
        }
    }
    Err("the code has expired. Start again".to_string())
}

/// Signs in to Google in the browser, with the user's own client.
pub fn google(client_id: &str, client_secret: Secret) -> Result<Account> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err("the client ID of your Google project is missing".to_string());
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|err| format!("no free port for the sign-in: {err}"))?;
    let port = listener.local_addr().map_err(|err| err.to_string())?.port();
    let back = format!("http://127.0.0.1:{port}/callback");
    let verifier = crypto::base64_url(&crypto::random::<48>()?);
    let challenge = crypto::base64_url(&crypto::sha256(verifier.as_bytes()));
    let state = crypto::base64_url(&crypto::random::<18>()?);
    let url = format!(
        "{GOOGLE_LOGIN}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={challenge}&code_challenge_method=S256&state={state}&access_type=offline&prompt=consent",
        escape(client_id),
        escape(&back),
        escape(GOOGLE_SCOPES),
    );
    events::emit(json!({ "event": "browser", "url": url }));
    let code = wait_for_code(&listener, &state, Duration::from_secs(300))?;

    let mut fields = vec![
        ("client_id", client_id),
        ("code", code.as_str()),
        ("code_verifier", verifier.as_str()),
        ("grant_type", "authorization_code"),
        ("redirect_uri", back.as_str()),
    ];
    if !client_secret.is_empty() {
        fields.push(("client_secret", client_secret.expose()));
    }
    let http = Http::default();
    let answer = http.send_form(&address(GOOGLE_TOKEN), &fields)?;
    if !answer.is_ok() {
        return Err(format!("Google: {}", answer.problem()));
    }
    let mut account = Account::new(Kind::Google, "", "Google Drive, only files made by BedRock");
    take_tokens(&mut account, &answer.json())?;
    let login = format!("Bearer {}", account.secret("token").expose());
    let user = http.send("GET", &address(GOOGLE_USER), &[("Authorization", &login)], None)?.json();
    account.name = user["email"].as_str().unwrap_or("Google account").to_string();
    account.id = format!("google:{}", account.name.to_lowercase());
    account.values.insert("client_id".into(), client_id.to_string());
    if !client_secret.is_empty() {
        account.secrets.insert("client_secret".into(), client_secret);
    }
    Ok(account)
}

/// Waits until the browser comes back with the right `state`.
fn wait_for_code(listener: &TcpListener, state: &str, patience: Duration) -> Result<String> {
    listener.set_nonblocking(true).map_err(|err| err.to_string())?;
    let end = Instant::now() + patience;
    while Instant::now() < end {
        let Ok((mut stream, _)) = listener.accept() else {
            sleep(Duration::from_millis(100));
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut data = [0; 8192];
        let length = stream.read(&mut data).unwrap_or(0);
        let request = String::from_utf8_lossy(&data[..length]).into_owned();
        let target = request.split(' ').nth(1).unwrap_or_default();
        let found = read_callback(target, state);
        let (status, text) = match &found {
            Some(Ok(_)) => ("200 OK", "Signed in. You can close this page and go back to BedRock."),
            Some(Err(_)) => ("200 OK", "The sign-in was cancelled. You can close this page."),
            None => ("404 Not Found", "Nothing here."),
        };
        let page = format!("<!doctype html><meta charset=utf-8><title>BedRock</title><p style=\"font:16px sans-serif;margin:3em\">{text}</p>");
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        if let Some(found) = found {
            return found;
        }
    }
    Err("nobody signed in within five minutes".to_string())
}

/// The code in `/callback?code=…&state=…`. `None` for requests that are not the answer.
fn read_callback(target: &str, state: &str) -> Option<Result<String>> {
    let query = target.strip_prefix("/callback?")?;
    let field = |name: &str| {
        let mut fields = query.split('&').filter_map(|field| field.split_once('='));
        fields.find(|(known, _)| *known == name).map(|(_, value)| unescape(value))
    };
    if field("state")? != state {
        return None;
    }
    if field("error").is_some() {
        return Some(Err("the sign-in was cancelled in the browser".to_string()));
    }
    field("code").filter(|code| !code.is_empty()).map(Ok)
}

pub fn webdav(url: &str, user: &str, password: Secret) -> Result<Account> {
    let url = url.trim().trim_end_matches('/');
    let host = url.split("://").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or_default();
    if host.is_empty() || user.trim().is_empty() {
        return Err("address and user name are needed".to_string());
    }
    let mut account = Account::new(Kind::WebDav, &format!("{}@{host}", user.trim()), "WebDAV");
    account.values.extend([("url".to_string(), url.to_string()), ("user".to_string(), user.trim().to_string())]);
    account.secrets.insert("password".into(), password);
    Ok(account)
}

pub fn s3(endpoint: &str, region: &str, bucket: &str, key: &str, secret: Secret) -> Result<Account> {
    let (endpoint, bucket) = (endpoint.trim().trim_end_matches('/'), bucket.trim().trim_matches('/'));
    if endpoint.is_empty() || bucket.is_empty() || key.trim().is_empty() {
        return Err("address, bucket and access key are needed".to_string());
    }
    let host = endpoint.split("://").nth(1).unwrap_or(endpoint);
    let mut account = Account::new(Kind::S3, &format!("{bucket}@{host}"), "S3 storage");
    for (name, value) in [("endpoint", endpoint), ("region", region.trim()), ("bucket", bucket), ("key", key.trim())] {
        account.values.insert(name.to_string(), value.to_string());
    }
    account.secrets.insert("secret".into(), secret);
    Ok(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown_never_has_secrets() {
        let mut accounts = Accounts::default();
        accounts.put(webdav("https://cloud.example/dav/", "me", Secret::new("hunter2")).expect("account"));
        accounts.put(s3("https://s3.example", "", "b", "KEY", Secret::new("s3cret")).expect("account"));
        accounts.set_key("v", Some(&[9; 32]));
        accounts.remember_app(Kind::Google, AppId { id: "g1".into(), secret: Secret::new("hunter2") });
        for text in [accounts.public().to_string(), format!("{accounts:?}")] {
            assert!(!text.contains("hunter2") && !text.contains("s3cret") && !text.contains("CQkJ"), "{text}");
        }
        let read = Accounts::parse(&serde_json::to_vec(&accounts).expect("json")).expect("read");
        assert_eq!(read.find("webdav:me@cloud.example").expect("found").secret("password").expose(), "hunter2");
        assert_eq!((read.key("v"), read.key("x")), (Some([9; 32]), None));
        let known = |kind, id| read.app(kind, id, Secret::default()).map(|app| (app.id, app.secret.expose().to_string()));
        assert_eq!(known(Kind::Google, ""), Ok(("g1".into(), "hunter2".into())));
        assert_eq!(known(Kind::Google, " g2 "), Ok(("g2".into(), String::new())));
        assert!(known(Kind::GitHub, "").is_err());
        accounts.put(webdav("https://cloud.example/dav", "me", Secret::new("new")).expect("account"));
        assert_eq!(accounts.list.len(), 2, "the same account is replaced");
    }

    #[test]
    fn only_the_right_answer_of_the_browser_counts() {
        assert_eq!(read_callback("/callback?state=s&code=a%2Fb", "s"), Some(Ok("a/b".into())));
        assert!(matches!(read_callback("/callback?error=access_denied&state=s", "s"), Some(Err(_))));
        for other in ["/callback?state=x&code=a", "/callback?code=a", "/favicon.ico", "/callback?state=s"] {
            assert_eq!(read_callback(other, "s"), None, "{other}");
        }
    }
}
