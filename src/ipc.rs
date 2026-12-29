//! The bridge's own interface, for its command line and for desktop widgets: a socket only this
//! user can open, one JSON object on each line. See `docs/ipc.md`.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::timeout;

use crate::model::Side;

/// Who doesn't read what it's told is hung up on: a frozen widget would keep its place for good.
const READING: Duration = Duration::from_secs(5);
/// The longest line either way: a status with two songs in it is about two kilobytes.
const LINE: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    Status,
    /// The status now, and again whenever something in it changes.
    Watch,
    /// Moves the music to `to`, or to wherever it isn't.
    Transfer {
        #[serde(default)]
        to: Option<Side>,
    },
    /// One of the buttons, on `on` or on the device that's playing.
    Press {
        command: String,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        on: Option<Side>,
    },
    PairAeri {
        code: String,
    },
    /// Without `live` the phone shows a code, and `code` is to be sent once it's asked for. With
    /// it the bridge has the code, for the phone's Settings › Speakers & TVs › Pair a device.
    PairPhone {
        #[serde(default)]
        address: Option<String>,
        #[serde(default)]
        live: bool,
    },
    Code {
        code: String,
    },
    /// `what`: "aeri", or a phone by its id or name.
    Unpair {
        what: String,
    },
    /// The phone to use, by its id or name.
    Use {
        phone: String,
    },
}

pub fn path() -> anyhow::Result<PathBuf> {
    let dir =
        std::env::var_os("XDG_RUNTIME_DIR").context("$XDG_RUNTIME_DIR isn't set, so there's no private place for the bridge's socket")?;
    Ok(PathBuf::from(dir).join("prismbridge.sock"))
}

/// One end of a connection.
pub struct Wire(BufReader<UnixStream>);

impl Wire {
    pub fn new(s: UnixStream) -> Self {
        Self(BufReader::new(s))
    }

    pub async fn connect() -> anyhow::Result<Self> {
        let s =
            UnixStream::connect(path()?).await.context("the bridge isn't running. Start it with `systemctl --user start prismbridge`")?;
        Ok(Self::new(s))
    }

    pub async fn say(&mut self, m: &impl Serialize) -> anyhow::Result<()> {
        let mut line = serde_json::to_vec(m)?;
        line.push(b'\n');
        timeout(READING, self.0.write_all(&line)).await.context("it doesn't read what it's told")??;
        Ok(())
    }

    /// The next line. `None`: the other end hung up.
    pub async fn hear<T: for<'a> Deserialize<'a>>(&mut self) -> anyhow::Result<Option<T>> {
        let mut line = Vec::new();
        (&mut self.0).take(LINE).read_until(b'\n', &mut line).await?;
        if line.is_empty() {
            return Ok(None);
        }
        anyhow::ensure!(line.ends_with(b"\n"), "a line that's too long, or cut off");
        Ok(Some(serde_json::from_slice(&line).context("not a request the bridge knows")?))
    }

    /// Done once the other end hangs up.
    pub async fn gone(&mut self) {
        while self.0.fill_buf().await.is_ok_and(|b| !b.is_empty()) {
            let n = self.0.buffer().len();
            self.0.consume(n);
        }
    }

    pub fn is_ours(&self) -> bool {
        let owner = path().and_then(|p| Ok(std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(p)?)));
        matches!((self.0.get_ref().peer_cred(), owner), (Ok(c), Ok(uid)) if c.uid() == uid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn one_that_never_reads_is_let_go() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let mut wire = Wire::new(ours);
        let line = "x".repeat(60_000);
        for _ in 0..1000 {
            if wire.say(&line).await.is_err() {
                return;
            }
        }
        panic!("it took in sixty megabytes");
    }
}
