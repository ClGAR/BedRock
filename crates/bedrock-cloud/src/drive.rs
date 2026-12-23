//! The parts of Google Drive that sync uses. BedRock only sees files it made itself.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::crypto::{self, Secret};
use crate::http::{Answer, Http};
use crate::remote::Result;
use crate::store::quoted;

pub struct Drive {
    http: Http,
    /// `https://www.googleapis.com`
    api: String,
    token: Secret,
    folder_name: String,
    folder: Mutex<Option<String>>,
}

impl Drive {
    pub fn new(api: &str, token: Secret, folder_name: &str) -> Self {
        Self { http: Http::default(), api: api.to_string(), token, folder_name: folder_name.to_string(), folder: Mutex::default() }
    }

    fn login(&self) -> String {
        format!("Bearer {}", self.token.expose())
    }

    fn checked(answer: Answer) -> Result<Answer> {
        if answer.is_ok() { Ok(answer) } else { Err(format!("Google Drive: {}", answer.problem())) }
    }

    fn query(&self, query: &str) -> Result<Vec<String>> {
        let url = format!("{}/drive/v3/files?fields=files(id)&pageSize=20&q={query}", self.api);
        let answer = Self::checked(self.http.send("GET", &url, &[("Authorization", &self.login())], None)?)?;
        let ids = answer.json()["files"].as_array().cloned().unwrap_or_default();
        Ok(ids.iter().filter_map(|file| file["id"].as_str().map(ToString::to_string)).collect())
    }

    fn folder(&self) -> Result<String> {
        let mut known = self.folder.lock().unwrap_or_else(|lock| lock.into_inner());
        if let Some(id) = &*known {
            return Ok(id.clone());
        }
        let kind = "application/vnd.google-apps.folder";
        let query = format!("name={}%20and%20mimeType={}%20and%20trashed=false", quoted(&self.folder_name), quoted(kind));
        let id = match self.query(&query)?.into_iter().min() {
            Some(id) => id,
            None => {
                let url = format!("{}/drive/v3/files?fields=id", self.api);
                let body = json!({ "name": self.folder_name, "mimeType": kind });
                let answer = self.http.send_json("POST", &url, &[("Authorization", &self.login())], &body)?;
                id_of(&Self::checked(answer)?.json())?
            }
        };
        *known = Some(id.clone());
        Ok(id)
    }

    pub fn find(&self, name: &str) -> Result<Vec<String>> {
        let folder = self.folder()?;
        self.query(&format!("name={}%20and%20{}%20in%20parents%20and%20trashed=false", quoted(name), quoted(&folder)))
    }

    pub fn download(&self, id: &str) -> Result<Vec<u8>> {
        let url = format!("{}/drive/v3/files/{id}?alt=media", self.api);
        Self::checked(self.http.send("GET", &url, &[("Authorization", &self.login())], None)?).map(|answer| answer.body)
    }

    pub fn create(&self, name: &str, data: &[u8]) -> Result<String> {
        let line = format!("bedrock{}", crypto::hex(&crypto::random::<12>()?));
        let about = json!({ "name": name, "parents": [self.folder()?] });
        let mut body = format!(
            "--{line}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{about}\r\n--{line}\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend(data);
        body.extend(format!("\r\n--{line}--\r\n").into_bytes());
        let url = format!("{}/upload/drive/v3/files?uploadType=multipart&fields=id", self.api);
        let kind = format!("multipart/related; boundary={line}");
        let headers = [("Authorization", self.login()), ("Content-Type", kind)];
        let headers: Vec<(&str, &str)> = headers.iter().map(|(name, value)| (*name, value.as_str())).collect();
        id_of(&Self::checked(self.http.send("POST", &url, &headers, Some(&body))?)?.json())
    }

    pub fn replace(&self, id: &str, data: &[u8]) -> Result<()> {
        let url = format!("{}/upload/drive/v3/files/{id}?uploadType=media", self.api);
        let headers = [("Authorization", self.login()), ("Content-Type", "application/octet-stream".to_string())];
        let headers: Vec<(&str, &str)> = headers.iter().map(|(name, value)| (*name, value.as_str())).collect();
        Self::checked(self.http.send("PATCH", &url, &headers, Some(data))?).map(|_| ())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        let url = format!("{}/drive/v3/files/{id}", self.api);
        Self::checked(self.http.send("DELETE", &url, &[("Authorization", &self.login())], None)?).map(|_| ())
    }
}

fn id_of(file: &Value) -> Result<String> {
    file["id"].as_str().map(ToString::to_string).ok_or_else(|| "Google Drive gave no id".to_string())
}
