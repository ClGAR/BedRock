//! Web requests with the encryption and certificates of Windows.

use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const MAX_ANSWER: u64 = 200 * 1024 * 1024;

pub struct Http {
    agent: Agent,
}

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    /// What the server says went wrong, short enough for a line on the screen.
    pub fn problem(&self) -> String {
        let json = self.json();
        let said = ["message", "error_description", "error"].iter().find_map(|key| match &json[*key] {
            Value::String(text) => Some(text.clone()),
            Value::Object(error) => error.get("message")?.as_str().map(ToString::to_string),
            _ => None,
        });
        let said: String = said.unwrap_or_default().chars().take(200).collect();
        if said.is_empty() { format!("error {}", self.status) } else { format!("{said} ({})", self.status) }
    }
}

/// Unencrypted requests are only for servers on this computer.
fn is_allowed(url: &str) -> bool {
    let host = |start: &str| {
        let rest = url.strip_prefix(start)?;
        // A name in front of the real host could make the address look like another one.
        rest.split(['/', '?', '#']).next().filter(|host| !host.contains('@'))
    };
    match (host("https://"), host("http://")) {
        (Some(host), _) => !host.is_empty(),
        (_, Some(host)) => {
            let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
            matches!(name, "127.0.0.1" | "localhost" | "[::1]")
        }
        _ => false,
    }
}

impl Default for Http {
    fn default() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .max_redirects(5)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(Duration::from_secs(300)))
            .user_agent("BedRock")
            .build();
        Self { agent: config.new_agent() }
    }
}

impl Http {
    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<Answer, String> {
        if !is_allowed(url) {
            return Err("only https:// addresses are allowed".to_string());
        }
        let mut request = ureq::http::Request::builder().method(method).uri(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let wrong = |err: ureq::http::Error| format!("the request is not valid: {err}");
        // Also where a server sends the request on to.
        let is_safe = url.starts_with("https://");
        let answer = match body {
            Some(body) => self.agent.run(self.agent.configure_request(request.body(body).map_err(wrong)?).https_only(is_safe).build()),
            None => self.agent.run(self.agent.configure_request(request.body(()).map_err(wrong)?).https_only(is_safe).build()),
        };
        let mut answer = answer.map_err(|err| match err {
            ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
                "offline: the server cannot be reached".to_string()
            }
            ureq::Error::Timeout(_) => "offline: the server did not answer in time".to_string(),
            other => format!("the request failed: {other}"),
        })?;
        let headers = answer.headers().iter();
        let headers = headers.map(|(name, value)| (name.to_string(), String::from_utf8_lossy(value.as_bytes()).into_owned()));
        let headers = headers.collect();
        let read = answer.body_mut().with_config().limit(MAX_ANSWER).read_to_vec();
        let body = read.map_err(|_| "offline: the answer stopped in the middle".to_string())?;
        Ok(Answer { status: answer.status().as_u16(), headers, body })
    }

    pub fn send_json(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: &impl Serialize,
    ) -> Result<Answer, String> {
        let body = serde_json::to_vec(body).map_err(|err| err.to_string())?;
        let headers = [headers, &[("Content-Type", "application/json")]].concat();
        self.send(method, url, &headers, Some(&body))
    }

    /// Sends fields like a form on a web page.
    pub fn send_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Answer, String> {
        let body: Vec<String> =
            fields.iter().map(|(name, value)| format!("{}={}", escape(name), escape(value))).collect();
        let headers = [("Content-Type", "application/x-www-form-urlencoded"), ("Accept", "application/json")];
        self.send("POST", url, &headers, Some(body.join("&").as_bytes()))
    }
}

/// Text for a part of an address.
pub fn escape(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(byte).to_string(),
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

/// A path for an address: everything but the slashes is escaped.
pub fn escape_path(path: &str) -> String {
    path.split('/').map(escape).collect::<Vec<_>>().join("/")
}

/// The opposite of [`escape`], also for `+` in queries.
pub fn unescape(text: &str) -> String {
    bedrock::graph::percent_decode(&text.replace('+', " "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_addresses_are_used() {
        for url in ["https://api.github.com/x", "http://127.0.0.1:80/x", "http://localhost"] {
            assert!(is_allowed(url), "{url}");
        }
        for url in ["http://example.com", "http://127.0.0.1.evil.com/", "file:///c:/x", "https://", "http://localhost@evil.com", "http://127.0.0.1:x@evil.com/"] {
            assert!(!is_allowed(url), "{url}");
        }
        assert_eq!(escape_path("a b/ü&c.md"), "a%20b/%C3%BC%26c.md");
        assert_eq!(unescape("a%20b+c"), "a b c");
    }
}
