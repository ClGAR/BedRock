//! A small stand-in for GitHub, WebDAV and Google Drive on this computer.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use bedrock_cloud::crypto;
use serde_json::{Value, json};

#[derive(Default, Clone)]
pub struct Repo {
    pub is_private: bool,
    pub refs: HashMap<String, String>,
    pub pages: Option<String>,
}

#[derive(Default)]
pub struct World {
    pub repos: HashMap<String, Repo>,
    blobs: HashMap<String, Vec<u8>>,
    trees: HashMap<String, BTreeMap<String, String>>,
    commits: HashMap<String, (String, Vec<String>, String, i64)>,
    /// Files of the WebDAV server.
    pub files: BTreeMap<String, Vec<u8>>,
    pub folders: Vec<String>,
    /// Google Drive: id, name, parent, data.
    pub drive: Vec<(String, String, String, Vec<u8>)>,
    pub requests: Vec<String>,
    /// Answers with a limit this many times.
    pub limits: usize,
    /// Another device commits just before the next update of a branch.
    pub interrupt: bool,
    pub polls: usize,
    /// Answers for exact paths, for everybody.
    pub open: HashMap<String, Vec<u8>>,
    /// The only access token that works. Renewing gives the next one.
    pub token: String,
}

pub struct Server {
    pub url: String,
    pub world: Arc<Mutex<World>>,
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

type Answer = (u16, Vec<(String, String)>, Vec<u8>);

fn id(data: &[u8]) -> String {
    crypto::hex(&crypto::sha256(data))[..40].to_string()
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("port");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let world = Arc::new(Mutex::new(World { token: "good-token".into(), ..World::default() }));
        let shared = world.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let world = shared.clone();
                std::thread::spawn(move || serve(stream, &world));
            }
        });
        Self { url, world }
    }

    /// Replaces a repository that everybody can read.
    pub fn publish(&self, name: &str, files: &[(&str, &str)]) {
        let mut world = self.world.lock().expect("world");
        world.repos.entry(name.to_string()).or_default();
        let mut tree = BTreeMap::new();
        for (path, text) in files {
            let blob = id(text.as_bytes());
            world.blobs.insert(blob.clone(), text.as_bytes().to_vec());
            tree.insert(path.to_string(), blob);
        }
        let now = 1_800_000_000 + world.commits.len() as i64;
        commit(&mut world, name, "main", tree, "publish", now);
    }

    pub fn files(&self, repo: &str, branch: &str) -> BTreeMap<String, Vec<u8>> {
        let world = self.world.lock().expect("world");
        let Some(commit) = world.repos[repo].refs.get(branch) else {
            return BTreeMap::new();
        };
        let tree = &world.trees[&world.commits[commit].0];
        tree.iter().map(|(path, blob)| (path.clone(), world.blobs[blob].clone())).collect()
    }
}

fn serve(stream: TcpStream, world: &Mutex<World>) {
    let mut reader = BufReader::new(stream.try_clone().expect("stream"));
    let mut stream = stream;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut words = line.split_whitespace();
        let (method, target) = (words.next().unwrap_or_default().to_string(), words.next().unwrap_or_default().to_string());
        let mut headers = HashMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("header");
            let Some((name, value)) = line.trim().split_once(':') else {
                break;
            };
            headers.insert(name.to_lowercase(), value.trim().to_string());
        }
        let length = headers.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).expect("body");
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        let query = query.split('&').filter_map(|field| field.split_once('='));
        let query = query.map(|(name, value)| (name.to_string(), bedrock_cloud::http::unescape(value))).collect();
        let request = Request { method, path: bedrock_cloud::http::unescape(path), query, headers, body };
        let (status, extra, body) = {
            let mut world = world.lock().expect("world");
            world.requests.push(format!("{} {}", request.method, request.path));
            answer(&mut world, &request)
        };
        let extra: String = extra.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
        let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{extra}\r\n", body.len());
        if stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body)).is_err() {
            return;
        }
    }
}

fn reply(status: u16, body: Value) -> Answer {
    (status, vec![("Content-Type".into(), "application/json".into())], body.to_string().into_bytes())
}

fn form(body: &[u8]) -> HashMap<String, String> {
    let text = String::from_utf8_lossy(body).into_owned();
    text.split('&').filter_map(|field| field.split_once('=')).map(|(name, value)| (name.to_string(), bedrock_cloud::http::unescape(value))).collect()
}

fn answer(world: &mut World, request: &Request) -> Answer {
    let path = request.path.as_str();
    let json: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    match path {
        "/login/device/code" => {
            return reply(200, json!({ "device_code": "dev", "user_code": "ABCD-1234", "verification_uri": "https://github.com/login/device", "interval": 1, "expires_in": 60 }));
        }
        "/login/oauth/access_token" => {
            let fields = form(&request.body);
            if fields["grant_type"] == "refresh_token" {
                if fields["refresh_token"] != "refresh-1" {
                    return reply(200, json!({ "error": "bad_refresh_token" }));
                }
                world.token = "renewed-token".into();
                return reply(200, json!({ "access_token": "renewed-token", "refresh_token": "refresh-2", "expires_in": 28800 }));
            }
            world.polls += 1;
            return match world.polls {
                1 => reply(200, json!({ "error": "authorization_pending" })),
                _ => reply(200, json!({ "access_token": "good-token", "refresh_token": "refresh-1", "expires_in": 30 })),
            };
        }
        _ => {}
    }
    if let Some(data) = world.open.get(path) {
        return (200, Vec::new(), data.clone());
    }
    if let Some(path) = path.strip_prefix("/dav") {
        return webdav(world, request, path);
    }
    if let Some(answer) = public(world, request) {
        return answer;
    }
    let login = request.headers.get("authorization").cloned().unwrap_or_default();
    if login != format!("Bearer {}", world.token) {
        return reply(401, json!({ "message": "Bad credentials" }));
    }
    if path.starts_with("/drive") || path.starts_with("/upload/drive") {
        return drive(world, request, &json);
    }
    if world.limits > 0 {
        world.limits -= 1;
        return (403, vec![("Retry-After".into(), "1".into())], b"{\"message\":\"secondary rate limit\"}".to_vec());
    }
    github(world, request, &json)
}

/// What GitHub shows to everybody: commits, lists of files and files of public repositories.
fn public(world: &World, request: &Request) -> Option<Answer> {
    let is_api = request.path.starts_with("/repos/");
    let mut parts = request.path.trim_start_matches("/repos/").trim_start_matches('/').splitn(3, '/');
    let name = format!("{}/{}", parts.next()?, parts.next()?);
    let rest = parts.next()?;
    let head = world.repos.get(&name).filter(|repo| name.starts_with("public/") && !repo.is_private)?.refs.get("main")?;
    let commit = |at: &str| if at == "HEAD" || at == "main" { head.clone() } else { at.to_string() };
    if !is_api {
        assert!(!request.headers.contains_key("authorization"), "the token is only for the API");
        let (at, path) = rest.split_once('/')?;
        let tree = &world.trees[&world.commits.get(&commit(at))?.0];
        return Some(tree.get(path).map_or_else(|| (404, Vec::new(), Vec::new()), |blob| (200, Vec::new(), world.blobs[blob].clone())));
    }
    if world.limits > 0 {
        return Some((403, vec![("X-RateLimit-Remaining".into(), "0".into()), ("X-RateLimit-Reset".into(), "1".into())], b"{}".to_vec()));
    }
    if let Some(at) = rest.strip_prefix("commits/") {
        return Some((200, Vec::new(), commit(at).into_bytes()));
    }
    let tree = &world.trees[&world.commits.get(&commit(rest.strip_prefix("git/trees/")?))?.0];
    let mut folders: BTreeMap<String, String> = BTreeMap::new();
    for (path, blob) in tree {
        for (at, _) in path.match_indices('/') {
            *folders.entry(path[..at].to_string()).or_default() += &format!("{path}{blob}");
        }
    }
    let folders = folders.iter().map(|(path, all)| json!({ "path": path, "type": "tree", "mode": "040000", "sha": id(all.as_bytes()) }));
    let files = tree.iter().map(|(path, blob)| {
        let mode = if path.ends_with(".link") { "120000" } else { "100644" };
        json!({ "path": path, "type": "blob", "mode": mode, "sha": blob, "size": world.blobs[blob].len() })
    });
    Some(reply(200, json!({ "tree": folders.chain(files).collect::<Vec<_>>(), "truncated": false })))
}

fn github(world: &mut World, request: &Request, json: &Value) -> Answer {
    let path = request.path.as_str();
    let missing = || reply(404, json!({ "message": "Not Found" }));
    if path == "/user" {
        return reply(200, json!({ "login": "Tester" }));
    }
    if path.starts_with("/user/installations") {
        let repos = world.repos.iter().map(|(name, repo)| json!({ "full_name": name, "private": repo.is_private, "permissions": { "push": true } }));
        return reply(200, if path.contains("/7/repositories") {
            json!({ "repositories": repos.collect::<Vec<_>>() })
        } else {
            json!({ "installations": [{ "id": 7 }] })
        });
    }
    if path == "/user/repos" {
        let name = format!("Tester/{}", json["name"].as_str().expect("name"));
        world.repos.insert(name, Repo { is_private: json["private"] == true, ..Repo::default() });
        return reply(201, json!({}));
    }
    let mut parts = path.trim_start_matches("/repos/").splitn(3, '/');
    let name = format!("{}/{}", parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let rest = parts.next().unwrap_or_default().to_string();
    let Some(repo) = world.repos.get(&name).cloned() else {
        return missing();
    };
    let is_empty = repo.refs.is_empty();
    let now = 1_800_000_000 + world.commits.len() as i64;
    match (request.method.as_str(), rest.as_str()) {
        ("GET", "") => reply(200, json!({ "full_name": name, "private": repo.is_private, "permissions": { "push": true } })),
        ("GET", "pages") => match &repo.pages {
            Some(url) => reply(200, json!({ "html_url": url })),
            None => missing(),
        },
        ("POST", "pages") => {
            world.repos.get_mut(&name).expect("repo").pages = Some("https://tester.github.io/site/".into());
            reply(201, json!({}))
        }
        ("PUT", rest) if rest.starts_with("contents/") => {
            let data = crypto::from_base64(json["content"].as_str().expect("content")).expect("base64");
            let blob = id(&data);
            world.blobs.insert(blob.clone(), data);
            let tree = BTreeMap::from([(rest["contents/".len()..].to_string(), blob)]);
            // The default branch is not always "main".
            let branch = if name.ends_with("new") { "master" } else { "main" };
            commit(world, &name, branch, tree, "first", now);
            reply(201, json!({}))
        }
        ("GET", rest) if rest.starts_with("git/ref/heads/") => match repo.refs.get(&rest["git/ref/heads/".len()..]) {
            Some(commit) => reply(200, json!({ "object": { "sha": commit } })),
            None if is_empty => reply(409, json!({ "message": "Git Repository is empty." })),
            None => missing(),
        },
        // Like GitHub: nothing works before there is a first file.
        (_, rest) if rest.starts_with("git/") && is_empty => reply(409, json!({ "message": "Git Repository is empty." })),
        ("POST", "git/blobs") => {
            let data = crypto::from_base64(json["content"].as_str().expect("content")).expect("base64");
            let blob = id(&data);
            world.blobs.insert(blob.clone(), data);
            reply(201, json!({ "sha": blob }))
        }
        ("GET", rest) if rest.starts_with("git/blobs/") => match world.blobs.get(&rest["git/blobs/".len()..]) {
            Some(data) => (200, Vec::new(), data.clone()),
            None => missing(),
        },
        ("POST", "git/trees") => {
            let mut tree = match json["base_tree"].as_str() {
                Some(base) => world.trees.get(base).cloned().expect("base tree"),
                None => BTreeMap::new(),
            };
            for entry in json["tree"].as_array().expect("tree") {
                let path = entry["path"].as_str().expect("path").to_string();
                if let Some(content) = entry["content"].as_str() {
                    let blob = id(content.as_bytes());
                    world.blobs.insert(blob.clone(), content.as_bytes().to_vec());
                    tree.insert(path, blob);
                } else if let Some(sha) = entry["sha"].as_str() {
                    if !world.blobs.contains_key(sha) {
                        return reply(422, json!({ "message": "tree.sha does not exist" }));
                    }
                    tree.insert(path, sha.to_string());
                } else if tree.remove(&path).is_none() {
                    return reply(422, json!({ "message": "GitRPC::BadObjectState" }));
                }
            }
            let sha = id(format!("{tree:?}").as_bytes());
            let list: Vec<Value> = tree.iter().map(|(path, blob)| json!({ "path": path, "type": "blob", "sha": blob })).collect();
            world.trees.insert(sha.clone(), tree);
            reply(201, json!({ "sha": sha, "tree": list }))
        }
        ("GET", rest) if rest.starts_with("git/trees/") => {
            assert_eq!(request.query["recursive"], "1");
            let tree = &world.trees[&rest["git/trees/".len()..]];
            let list: Vec<Value> = tree.iter().map(|(path, blob)| json!({ "path": path, "type": "blob", "sha": blob })).collect();
            reply(200, json!({ "tree": list, "truncated": false }))
        }
        ("POST", "git/commits") => {
            let parents: Vec<String> = json["parents"].as_array().expect("parents").iter().map(|id| id.as_str().expect("id").to_string()).collect();
            let (tree, message) = (json["tree"].as_str().expect("tree").to_string(), json["message"].as_str().expect("message").to_string());
            let sha = id(format!("{tree}{parents:?}{message}{now}").as_bytes());
            world.commits.insert(sha.clone(), (tree, parents, message, now));
            reply(201, json!({ "sha": sha }))
        }
        ("GET", rest) if rest.starts_with("git/commits/") => {
            reply(200, json!({ "tree": { "sha": world.commits[&rest["git/commits/".len()..]].0 } }))
        }
        ("POST", "git/refs") => {
            let branch = json["ref"].as_str().expect("ref").trim_start_matches("refs/heads/").to_string();
            world.repos.get_mut(&name).expect("repo").refs.insert(branch, json["sha"].as_str().expect("sha").to_string());
            reply(201, json!({}))
        }
        ("PATCH", rest) if rest.starts_with("git/refs/heads/") => {
            let branch = rest["git/refs/heads/".len()..].to_string();
            if std::mem::take(&mut world.interrupt) {
                let mut tree = world.trees[&world.commits[&repo.refs[&branch]].0].clone();
                let blob = id(b"from another device");
                world.blobs.insert(blob.clone(), b"from another device".to_vec());
                tree.insert("Other device.md".into(), blob);
                commit(world, &name, &branch, tree, "other", now);
            }
            let new = json["sha"].as_str().expect("sha").to_string();
            let current = world.repos[&name].refs[&branch].clone();
            assert_eq!(json["force"], false);
            if !world.commits[&new].1.contains(&current) {
                return reply(422, json!({ "message": "Update is not a fast forward" }));
            }
            world.repos.get_mut(&name).expect("repo").refs.insert(branch, new);
            reply(200, json!({}))
        }
        ("GET", "commits") => {
            let wanted = &request.query["path"];
            let mut list = Vec::new();
            let mut at = repo.refs.get(&request.query["sha"]).cloned();
            while let Some(sha) = at {
                let (tree, parents, message, time) = &world.commits[&sha];
                let before = parents.first().and_then(|parent| world.trees[&world.commits[parent].0].get(wanted));
                if world.trees[tree].get(wanted) != before {
                    let date = bedrock_cloud::time::iso(*time);
                    list.push(json!({ "sha": sha, "commit": { "message": message, "committer": { "date": date } } }));
                }
                at = parents.first().cloned();
            }
            reply(200, json!(list))
        }
        ("GET", rest) if rest.starts_with("contents/") => {
            match world.trees[&world.commits[&request.query["ref"]].0].get(&rest["contents/".len()..]) {
                Some(blob) => reply(200, json!({ "sha": blob })),
                None => missing(),
            }
        }
        _ => missing(),
    }
}

fn commit(world: &mut World, repo: &str, branch: &str, tree: BTreeMap<String, String>, message: &str, time: i64) {
    let sha = id(format!("{tree:?}").as_bytes());
    world.trees.insert(sha.clone(), tree);
    let parent: Vec<String> = world.repos[repo].refs.get(branch).cloned().into_iter().collect();
    let new = id(format!("{sha}{parent:?}{message}{time}").as_bytes());
    world.commits.insert(new.clone(), (sha, parent, message.to_string(), time));
    world.repos.get_mut(repo).expect("repo").refs.insert(branch.to_string(), new);
}

fn webdav(world: &mut World, request: &Request, path: &str) -> Answer {
    if request.headers.get("authorization").map(String::as_str) != Some("Basic bWU6cGFzcw==") {
        return (401, Vec::new(), Vec::new());
    }
    let path = path.trim_end_matches('/');
    let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent).to_string();
    match request.method.as_str() {
        "MKCOL" if world.folders.iter().any(|folder| folder == path) || path == "/" || path.is_empty() => (405, Vec::new(), Vec::new()),
        "MKCOL" => {
            world.folders.push(path.to_string());
            (201, Vec::new(), Vec::new())
        }
        "GET" => match world.files.get(path) {
            Some(data) => (200, Vec::new(), data.clone()),
            None => (404, Vec::new(), Vec::new()),
        },
        "PUT" if !parent.is_empty() && !world.folders.contains(&parent) => (409, Vec::new(), Vec::new()),
        "PUT" if request.headers.contains_key("if-none-match") && world.files.contains_key(path) => (412, Vec::new(), Vec::new()),
        "PUT" => {
            world.files.insert(path.to_string(), request.body.clone());
            (201, Vec::new(), Vec::new())
        }
        _ => (400, Vec::new(), Vec::new()),
    }
}

fn drive(world: &mut World, request: &Request, json: &Value) -> Answer {
    let file = request.path.rsplit_once("/files/").map(|(_, id)| id.to_string());
    match (request.method.as_str(), file) {
        ("GET", None) => {
            let query = &request.query["q"];
            let quoted: Vec<&str> = query.split('\'').skip(1).step_by(2).collect();
            let parent = if query.contains("in parents") { quoted[1] } else { "" };
            let found = world.drive.iter().filter(|(_, name, folder, _)| name == quoted[0] && folder == parent);
            reply(200, json!({ "files": found.map(|(id, ..)| json!({ "id": id })).collect::<Vec<_>>() }))
        }
        ("GET", Some(id)) => match world.drive.iter().find(|(known, ..)| *known == id) {
            Some((.., data)) => (200, Vec::new(), data.clone()),
            None => reply(404, json!({ "error": { "message": "File not found" } })),
        },
        ("POST", None) => {
            let id = format!("f{:04}", world.drive.len());
            if request.path.starts_with("/upload") {
                let line = request.headers["content-type"].split("boundary=").nth(1).expect("boundary").to_string();
                let text = String::from_utf8_lossy(&request.body).into_owned();
                let about = text.split("\r\n\r\n").nth(1).and_then(|part| part.split("\r\n--").next()).expect("about");
                let about: Value = serde_json::from_str(about).expect("json");
                let start = b"application/octet-stream\r\n\r\n";
                let from = request.body.windows(start.len()).position(|part| part == start).expect("data") + start.len();
                let data = request.body[from..request.body.len() - line.len() - 8].to_vec();
                world.drive.push((id.clone(), about["name"].as_str().expect("name").into(), about["parents"][0].as_str().expect("parent").into(), data));
            } else {
                world.drive.push((id.clone(), json["name"].as_str().expect("name").into(), String::new(), Vec::new()));
            }
            reply(200, json!({ "id": id }))
        }
        ("PATCH", Some(id)) => {
            world.drive.iter_mut().find(|(known, ..)| *known == id).expect("file").3 = request.body.clone();
            reply(200, json!({ "id": id }))
        }
        ("DELETE", Some(id)) => {
            world.drive.retain(|(known, ..)| *known != id);
            (204, Vec::new(), Vec::new())
        }
        _ => reply(400, json!({})),
    }
}
