//! Who the bridge is and whom it's paired with. The pairings' keys are secrets: they're kept in the
//! desktop's keyring (through `secret-tool`), or in a file only this user can read if there's none.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

use crate::aeri::link::Paired;
use crate::prism::link::Phone;
use crate::util::{hex, random};

/// The keyring may have to ask for its password first.
const KEYRING: Duration = Duration::from_secs(60);
const ITEM: [&str; 4] = ["application", "prismbridge", "type", "pairings"];

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Keys {
    /// This bridge's id to Aeri, and to Prism.
    pub aeri_id: String,
    pub prism_id: String,
    pub aeri: Option<Paired>,
    pub phones: Vec<Phone>,
}

impl Keys {
    fn new() -> Self {
        Self { aeri_id: hex(&random::<8>()), prism_id: hex(&random::<16>()), aeri: None, phones: Vec::new() }
    }
}

pub struct Store {
    keyring: bool,
    file: PathBuf,
}

impl Store {
    pub fn new(keyring: bool) -> anyhow::Result<Self> {
        Ok(Self { keyring, file: crate::config::dir("XDG_STATE_HOME", ".local/state")?.join("pairings.json") })
    }

    /// What was saved, or a new identity if nothing ever was. An error if it can't be told: taking
    /// a locked keyring for an empty one would forget every pairing at the next save.
    pub async fn load(&self) -> anyhow::Result<Keys> {
        match std::fs::read(&self.file) {
            Ok(b) => return serde_json::from_slice(&b).with_context(|| format!("{} is damaged", self.file.display())),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("{} can't be read", self.file.display()));
            }
            Err(_) => {}
        }
        if !self.keyring {
            return Ok(Keys::new());
        }
        let out =
            match timeout(KEYRING, Command::new("secret-tool").arg("lookup").args(ITEM).stdin(Stdio::null()).kill_on_drop(true).output())
                .await
            {
                // No keyring program: the file is the only place there can be.
                Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Keys::new()),
                r => r.context("the keyring doesn't answer")??,
            };
        if out.status.success() {
            return serde_json::from_slice(&out.stdout).context("what the keyring has for PrismBridge is damaged");
        }
        // It says nothing when there's simply no such item.
        let why = String::from_utf8_lossy(&out.stderr);
        if why.trim().is_empty() { Ok(Keys::new()) } else { bail!("the keyring can't be read: {}", why.trim()) }
    }

    /// Saves all of it. In words: where.
    pub async fn save(&self, keys: &Keys) -> anyhow::Result<&'static str> {
        let text = serde_json::to_vec(keys)?;
        if self.keyring {
            match self.to_keyring(&text).await {
                Ok(()) => {
                    // Not in two places: the older one would win at the next start.
                    let _ = std::fs::remove_file(&self.file);
                    return Ok("the keyring");
                }
                Err(e) => log::warn!("no keyring to keep the pairings in ({e:#}), so they go to a private file"),
            }
        }
        let dir = self.file.parent().context("no directory")?;
        std::fs::create_dir_all(dir)?;
        let new = self.file.with_extension("new");
        let _ = std::fs::remove_file(&new);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        f.write_all(&text)?;
        f.sync_all()?;
        std::fs::rename(&new, &self.file)?;
        Ok("a file only you can read")
    }

    async fn to_keyring(&self, text: &[u8]) -> anyhow::Result<()> {
        // Handed over on its input: arguments can be read by every process.
        let mut child = Command::new("secret-tool")
            .args(["store", "--label=PrismBridge pairings"])
            .args(ITEM)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        child.stdin.take().context("no input")?.write_all(text).await?;
        let out = timeout(KEYRING, child.wait_with_output()).await.context("it doesn't answer")??;
        if out.status.success() { Ok(()) } else { bail!("{}", String::from_utf8_lossy(&out.stderr).trim()) }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[tokio::test]
    async fn a_private_file_keeps_the_pairings() {
        let dir = std::env::temp_dir().join(format!("prismbridge-test-{}", hex(&random::<8>())));
        let store = Store { keyring: false, file: dir.join("pairings.json") };
        let mut keys = store.load().await.unwrap();
        assert!(keys.phones.is_empty());
        keys.phones.push(Phone { device: "p".into(), name: "Pixel".into(), key: "ab".into(), live: true, last: None });
        store.save(&keys).await.unwrap();
        store.save(&keys).await.unwrap();
        assert_eq!(std::fs::metadata(&store.file).unwrap().permissions().mode() & 0o777, 0o600);
        let back = store.load().await.unwrap();
        assert_eq!((back.prism_id, back.phones), (keys.prism_id, keys.phones));
        std::fs::write(&store.file, "{").unwrap();
        assert!(store.load().await.is_err(), "damaged isn't empty");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
