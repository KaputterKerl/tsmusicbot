//! Configuration file and persistent identity.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;
use tsclientlib::Identity;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub server: String,
    pub nickname: String,
    /// Channel to join, as a path such as `Lobby/Music`.
    pub channel: Option<String>,
    pub identity_file: PathBuf,
    pub server_password_file: Option<PathBuf>,
    pub cookies_file: Option<PathBuf>,
    pub avatar_file: Option<PathBuf>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        Ok(toml::from_str(&text)?)
    }

    pub fn server_password(&self) -> Result<Option<String>> {
        let Some(path) = &self.server_password_file else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        Ok(Some(text.trim_end_matches(['\r', '\n']).to_string()))
    }
}

pub fn load_identity(path: &Path) -> Result<Identity> {
    match std::fs::read(path) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let identity = Identity::create();
            save_identity(path, &identity)?;
            Ok(identity)
        }
        Err(error) => Err(error.into()),
    }
}

pub fn save_identity(path: &Path, identity: &Identity) -> Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    file.write_all(&serde_json::to_vec(identity)?)?;
    Ok(())
}
