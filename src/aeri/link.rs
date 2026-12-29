//! The connection to Aeri Link: pairing with the code on Aeri's screen, and sealed sessions.

use std::net::SocketAddr;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::timeout;

use super::crypto::{BLOCK, OneTime, PUBLIC, PairServer, Sealer, Start, TAG, pair_key, session_keys};
use super::wire::{self, In, LARGE, SMALL, Said};
use crate::util::{b64, random, shown, unb64};

/// What each side sends first: the name, and the version of the handshake and the framing.
const PREAMBLE: [u8; 5] = *b"AERI\x01";
const CONNECT: Duration = Duration::from_secs(3);
/// Aeri gives a connection ten seconds to prove itself.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long Aeri may take what's sent to it.
const SENDING: Duration = Duration::from_secs(10);

/// Why there's no connection, or no more.
#[derive(Debug, PartialEq)]
pub enum Fail {
    /// Nothing listens there: Aeri is closed, or Aeri Link is off.
    Unreachable,
    /// Aeri doesn't know this pairing (any more).
    Unpaired,
    /// No pairing code is on Aeri's screen.
    NoCode,
    /// That code was tried too often.
    Tries,
    WrongCode,
    Busy,
    /// What answers isn't the Aeri that was paired, or speaks another version.
    NotAeri,
    /// The connection ended.
    Lost,
}

impl std::error::Error for Fail {}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Fail::Unreachable => "Aeri doesn't answer. Is it open, with Settings › Connections › Aeri on your phone switched on?",
            Fail::Unpaired => "Aeri doesn't know this bridge any more. Pair again with `prismbridge pair aeri`",
            Fail::NoCode => "Aeri shows no pairing code. Open Settings › Connections › Aeri on your phone › Pair a phone, and use the code within two minutes",
            Fail::Tries => "that code was tried too often. Ask Aeri for a new one",
            Fail::WrongCode => "that isn't the code Aeri shows",
            Fail::Busy => "Aeri has too many connections right now",
            Fail::NotAeri => "what answered isn't the paired Aeri, or it speaks a version of Aeri Link this bridge doesn't know",
            Fail::Lost => "the connection to Aeri was lost",
        })
    }
}

impl From<std::io::Error> for Fail {
    fn from(_: std::io::Error) -> Self {
        Fail::Lost
    }
}

/// An Aeri this bridge is paired with. `key` is a secret.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub key: String,
}

fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn frame(message: &Value) -> Vec<u8> {
    let text = message.to_string();
    [&(text.len() as u32).to_be_bytes()[..], text.as_bytes()].concat()
}

/// The connection before there are keys: the greeting, then small plain messages.
struct Plain(TcpStream);

impl Plain {
    async fn greet(at: SocketAddr) -> Result<Self, Fail> {
        let mut s = timeout(CONNECT, TcpStream::connect(at)).await.map_err(|_| Fail::Unreachable)?.map_err(|_| Fail::Unreachable)?;
        let _ = s.set_nodelay(true);
        s.write_all(&PREAMBLE).await?;
        let mut theirs = [0; PREAMBLE.len()];
        s.read_exact(&mut theirs).await?;
        if theirs == PREAMBLE { Ok(Self(s)) } else { Err(Fail::NotAeri) }
    }

    async fn say(&mut self, message: Value) -> Result<(), Fail> {
        Ok(self.0.write_all(&frame(&message)).await?)
    }

    /// The next message, which must be a `t`; a "no" in its place says why there is none.
    async fn hear(&mut self, t: &str) -> Result<Said, Fail> {
        let len = self.0.read_u32().await? as usize;
        if !(2..=SMALL).contains(&len) {
            return Err(Fail::NotAeri);
        }
        let mut bytes = vec![0; len];
        self.0.read_exact(&mut bytes).await?;
        let said: Said = serde_json::from_slice(&bytes).map_err(|_| Fail::NotAeri)?;
        match said.get("t").and_then(Value::as_str) {
            Some("no") => Err(match said.get("code").and_then(Value::as_str) {
                Some("unpaired") => Fail::Unpaired,
                Some("closed") => Fail::NoCode,
                Some("tries") => Fail::Tries,
                Some("busy") => Fail::Busy,
                _ => Fail::NotAeri,
            }),
            Some(got) if got == t => Ok(said),
            _ => Err(Fail::NotAeri),
        }
    }
}

fn bytes(said: &Said, key: &str) -> Result<Vec<u8>, Fail> {
    said.get(key).and_then(Value::as_str).and_then(unb64).ok_or(Fail::NotAeri)
}

fn same_version(said: &Said) -> Result<(), Fail> {
    if said.get("v").and_then(Value::as_u64) == Some(1) { Ok(()) } else { Err(Fail::NotAeri) }
}

/// Pairs as the phone `id` with the Aeri at `at`, which shows `code`. Aeri has to prove first that
/// it knows the code; a wrong one ends here without telling anything.
pub async fn pair(at: SocketAddr, id: &str, name: &str, code: &str) -> Result<Paired, Fail> {
    // Before connecting: it takes a moment, and the handshake's time runs.
    let server = PairServer::new(code, random(), random());
    let mut s = Plain::greet(at).await?;
    let paired = async {
        s.say(json!({ "t": "pair", "v": 1, "id": id, "name": name, "salt": b64(&server.salt), "B": b64(&server.public) })).await?;
        let answer = s.hear("pair").await?;
        same_version(&answer)?;
        let desktop = answer.get("id").and_then(Value::as_str).filter(|id| valid_id(id)).ok_or(Fail::NotAeri)?.to_owned();
        let proven = server.prove(&bytes(&answer, "A")?, &bytes(&answer, "M1")?).ok_or(Fail::WrongCode)?;
        s.say(json!({ "t": "pair", "M2": b64(&proven.m2) })).await?;
        // Only once Aeri says it has saved the phone is it a pairing.
        if s.hear("pair").await?.get("ok") != Some(&Value::Bool(true)) {
            return Err(Fail::NotAeri);
        }
        let name = shown(answer.get("name").and_then(Value::as_str).unwrap_or_default(), 40);
        Ok(Paired { key: b64(&pair_key(&proven.key, id, &desktop)), id: desktop, name })
    };
    timeout(HANDSHAKE, paired).await.map_err(|_| Fail::Lost)?
}

/// What's heard from Aeri once there are keys.
pub struct Ear {
    read: OwnedReadHalf,
    seal: Sealer,
    plain: Vec<u8>,
}

impl Ear {
    async fn fill(&mut self, want: usize) -> Result<(), Fail> {
        while self.plain.len() < want {
            let mut aad = [0; 2];
            self.read.read_exact(&mut aad).await?;
            let len = usize::from(u16::from_le_bytes(aad));
            if !(1..=BLOCK).contains(&len) {
                return Err(Fail::NotAeri);
            }
            let mut sealed = [0; BLOCK + TAG];
            let sealed = &mut sealed[..len + TAG];
            self.read.read_exact(sealed).await?;
            self.plain.extend_from_slice(&self.seal.open(aad, sealed).ok_or(Fail::NotAeri)?);
        }
        Ok(())
    }

    /// The next message. Not to be dropped half way: what was read of it would be lost.
    pub async fn hear(&mut self) -> Result<In, Fail> {
        self.fill(4).await?;
        let len = u32::from_be_bytes(self.plain[..4].try_into().expect("four bytes")) as usize;
        if !(2..=LARGE).contains(&len) {
            return Err(Fail::NotAeri);
        }
        self.fill(4 + len).await?;
        let said: Said = serde_json::from_slice(&self.plain[4..4 + len]).map_err(|_| Fail::NotAeri)?;
        self.plain.drain(..4 + len);
        // Not a megabyte held on to for one long queue.
        self.plain.shrink_to(4096);
        Ok(wire::read(said))
    }
}

/// What's said to Aeri once there are keys.
pub struct Mouth {
    write: OwnedWriteHalf,
    seal: Sealer,
}

impl Mouth {
    pub async fn say(&mut self, message: &Value) -> Result<(), Fail> {
        let sealed = self.seal.seal(&frame(message));
        timeout(SENDING, self.write.write_all(&sealed)).await.map_err(|_| Fail::Lost)??;
        Ok(())
    }
}

/// A session with the paired Aeri, up once Aeri's own hello has opened: only who holds the
/// pairing's key can have sent that.
pub struct Session {
    pub ear: Ear,
    pub mouth: Mouth,
    pub version: String,
    pub caps: Vec<String>,
}

pub async fn open(at: SocketAddr, id: &str, name: &str, paired: &Paired, control: bool) -> Result<Session, Fail> {
    let key = unb64(&paired.key).filter(|k| k.len() == 32).ok_or(Fail::Unpaired)?;
    let mut s = Plain::greet(at).await?;
    // Only now, as it takes a millisecond, and an Aeri that's closed is called again and again.
    let (nonce, once): ([u8; 32], _) = (random(), OneTime::new(random()));
    let opened = async {
        s.say(json!({ "t": "open", "v": 1, "id": id, "n": b64(&nonce), "e": b64(&once.public) })).await?;
        let answer = s.hear("open").await?;
        same_version(&answer)?;
        let (n, e) = (bytes(&answer, "n")?, bytes(&answer, "e")?);
        if answer.get("id").and_then(Value::as_str) != Some(&paired.id) || n.len() != 32 || e.len() != PUBLIC {
            return Err(Fail::NotAeri);
        }
        let dh = once.agree(&e).ok_or(Fail::NotAeri)?;
        let (p2d, d2p) = session_keys(&key, &dh, &Start { nonce: &nonce, public: &once.public }, &Start { nonce: &n, public: &e });
        let (read, write) = s.0.into_split();
        let mut mouth = Mouth { write, seal: Sealer::new(p2d) };
        let mut ear = Ear { read, seal: Sealer::new(d2p), plain: Vec::new() };
        mouth.say(&wire::hello(name, control)).await?;
        match ear.hear().await? {
            In::Hello { version, caps, .. } => Ok(Session { ear, mouth, version, caps }),
            _ => Err(Fail::NotAeri),
        }
    };
    timeout(HANDSHAKE, opened).await.map_err(|_| Fail::Lost)?
}
