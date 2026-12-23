//! What sync needs from a place in the cloud, and encryption for any of them.

use serde::{Deserialize, Serialize};

use crate::crypto::{self, Keys};

/// Describes the place. Not encrypted, and never written into the vault.
pub const MARKER: &str = ".bedrock-sync.json";

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteFile {
    pub path: String,
    /// Names exactly this content.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Version {
    /// Seconds since 1970.
    pub time: i64,
    pub message: String,
    /// `None` if the file was deleted then.
    pub id: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Committed {
    /// The new state.
    Done(String),
    /// Another device was faster.
    Moved,
}

pub type Result<T> = std::result::Result<T, String>;

pub trait Remote: Send + Sync {
    /// The newest state, or `None` if there is nothing yet.
    fn head(&self) -> Result<Option<String>>;
    fn list(&self, state: &str) -> Result<Vec<RemoteFile>>;
    fn read(&self, file: &RemoteFile) -> Result<Vec<u8>>;
    /// Uploads contents, which nobody sees before [`Self::commit`]. Returns their ids.
    fn store(&self, files: &[(String, Vec<u8>)]) -> Result<Vec<String>>;
    /// Makes a new state out of `parent`. A path without an id is deleted.
    fn commit(&self, parent: Option<&str>, changes: &[(String, Option<String>)], message: &str) -> Result<Committed>;
    /// Versions of one file, newest first.
    fn history(&self, path: &str, limit: usize) -> Result<Vec<Version>>;
    /// Whether contents should be text.
    fn wants_text(&self) -> bool {
        false
    }
}

/// The content of [`MARKER`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub bedrock: u32,
    pub encrypted: bool,
    #[serde(default)]
    salt: String,
    /// A known text, encrypted, to notice a wrong passphrase.
    #[serde(default)]
    check: String,
}

const CHECK: &[u8] = b"BedRock";

impl Marker {
    pub fn plain() -> Self {
        Self { bedrock: 1, encrypted: false, salt: String::new(), check: String::new() }
    }

    /// A marker for a new passphrase, with its key.
    pub fn encrypted(passphrase: &str) -> Result<(Self, crypto::Key)> {
        let salt = crypto::random::<16>()?;
        let key = crypto::passphrase_key(passphrase, &salt)?;
        let check = crypto::seal(&key, CHECK, "check")?;
        let marker = Self { bedrock: 1, encrypted: true, salt: crypto::base64(&salt), check: crypto::base64(&check) };
        Ok((marker, key))
    }

    pub fn is_key(&self, key: &crypto::Key) -> bool {
        let check = crypto::from_base64(&self.check).unwrap_or_default();
        crypto::open(key, &check, "check").is_ok_and(|text| text == CHECK)
    }

    pub fn unlock(&self, passphrase: &str) -> Result<crypto::Key> {
        let salt = crypto::from_base64(&self.salt).filter(|salt| salt.len() == 16);
        let key = crypto::passphrase_key(passphrase, &salt.ok_or("the encryption settings there are damaged")?)?;
        if self.is_key(&key) { Ok(key) } else { Err("this passphrase does not fit the notes that are there".to_string()) }
    }
}

/// A place that only sees encrypted names and contents.
pub struct Sealed {
    pub inner: Box<dyn Remote>,
    pub keys: Keys,
}

impl Sealed {
    fn pack(&self, name: &str, data: &[u8]) -> Result<Vec<u8>> {
        let sealed = self.keys.seal(data, name)?;
        Ok(if self.wants_text() { crypto::base64(&sealed).into_bytes() } else { sealed })
    }

    fn unpack(&self, name: &str, data: Vec<u8>) -> Result<Vec<u8>> {
        let sealed = if self.wants_text() {
            let text = String::from_utf8(data).map_err(|_| "this file is not from BedRock".to_string())?;
            crypto::from_base64(&text).ok_or("this file is not from BedRock")?
        } else {
            data
        };
        self.keys.open(&sealed, name)
    }
}

impl Remote for Sealed {
    fn head(&self) -> Result<Option<String>> {
        self.inner.head()
    }

    fn list(&self, state: &str) -> Result<Vec<RemoteFile>> {
        let mut files = Vec::new();
        for file in self.inner.list(state)? {
            if file.path == MARKER {
                files.push(file);
            } else if let Some(path) = self.keys.open_path(&file.path) {
                files.push(RemoteFile { path, id: file.id });
            }
        }
        Ok(files)
    }

    fn read(&self, file: &RemoteFile) -> Result<Vec<u8>> {
        let name = self.keys.seal_path(&file.path)?;
        let data = self.inner.read(&RemoteFile { path: name.clone(), id: file.id.clone() })?;
        self.unpack(&name, data)
    }

    fn store(&self, files: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
        let seal = |(path, data): &(String, Vec<u8>)| {
            let name = self.keys.seal_path(path)?;
            let data = self.pack(&name, data)?;
            Ok((name, data))
        };
        self.inner.store(&files.iter().map(seal).collect::<Result<Vec<_>>>()?)
    }

    fn commit(&self, parent: Option<&str>, changes: &[(String, Option<String>)], _: &str) -> Result<Committed> {
        let seal = |(path, id): &(String, Option<String>)| Ok((self.keys.seal_path(path)?, id.clone()));
        // Messages could name notes.
        self.inner.commit(parent, &changes.iter().map(seal).collect::<Result<Vec<_>>>()?, "BedRock sync")
    }

    fn history(&self, path: &str, limit: usize) -> Result<Vec<Version>> {
        self.inner.history(&self.keys.seal_path(path)?, limit)
    }

    fn wants_text(&self) -> bool {
        self.inner.wants_text()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_knows_its_passphrase() {
        let (marker, key) = Marker::encrypted("long passphrase").expect("marker");
        let text = serde_json::to_string(&marker).expect("json");
        assert!(!text.contains("passphrase"));
        let read: Marker = serde_json::from_str(&text).expect("read");
        assert_eq!(read.unlock("long passphrase"), Ok(key));
        assert!(read.unlock("wrong").is_err() && !read.is_key(&[0; 32]) && !Marker::plain().is_key(&key));
    }
}
