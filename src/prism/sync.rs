//! Prism's sync link (`SyncWire.kt`, `SyncTransport.kt`, `SyncRounds.kt`), for the live view it
//! carries. The library data it was made for is neither asked for nor taken.

use std::net::SocketAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::crypto::{End, Half, Key, Seal, TAG, proof, proves, session_keys, tag};
use super::link::{Me, Phone};
use super::wire::{Ask, COMPUTER, PHONE, Say};
use crate::util::{first_of, hex, random, same};

pub const PORT: u16 = 47323;
const CONNECT: Duration = Duration::from_secs(4);
const HANDSHAKE: Duration = Duration::from_secs(5);
/// A caller has to say who it is this soon.
const HELLO: Duration = Duration::from_secs(2);
const MESSAGE: Duration = Duration::from_secs(60);
/// A session that asks nothing for this long is closed.
const IDLE: Duration = Duration::from_secs(30);

const HANDSHAKE_FRAME: usize = 512;
/// The most a phone may ask in: its library's hello, which is refused, is the largest.
const ASK_FRAME: usize = 256 * 1024;
/// The most it may answer: a whole queue.
const SAY_FRAME: usize = 4 * 1024 * 1024 + 64;

const REQUEST: u8 = 1;
const ANSWER: u8 = 2;
const DATA: u8 = 0;
const LIVE: u8 = 1;

/// This side of the account check. The bridge has no YouTube account, and says so.
const SIGNED_OUT: &str = "out";

#[derive(Serialize, Deserialize)]
struct Account {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    op: String,
    proof: String,
}

/// What a session with the phone came to, short of an answer.
#[derive(Debug, PartialEq)]
pub enum Broke {
    /// Nothing there, or it hung up.
    Gone,
    /// It doesn't know the live view, or not this bridge.
    NotSpoken,
}

struct Hello {
    device: String,
    kind: String,
    key: Key,
    nonce: [u8; 16],
}

impl Hello {
    fn encode(&self) -> Vec<u8> {
        let text = |s: &str| [&[s.len() as u8], s.as_bytes()].concat();
        [b"PSYN\x01", &text(&self.device)[..], &text(&self.kind), &self.key, &self.nonce].concat()
    }

    fn decode(b: &[u8]) -> Option<Self> {
        fn text(b: &[u8], most: usize) -> Option<(String, &[u8])> {
            let (n, b) = b.split_first()?;
            let (s, b) = b.split_at_checked(usize::from(*n))?;
            (s.len() <= most).then_some((String::from_utf8(s.to_vec()).ok()?, b))
        }
        let (device, b) = text(b.strip_prefix(b"PSYN\x01")?, 64)?;
        let (kind, b) = text(b, 16)?;
        let (key, nonce) = b.split_at_checked(32)?;
        let known = !device.is_empty() && device.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        known.then_some(Self { device, kind, key: key.try_into().ok()?, nonce: nonce.try_into().ok()? })
    }
}

fn said(caller: &Hello, answerer: &Hello) -> String {
    let (c, a) = (caller, answerer);
    format!(
        "prism-sync|v1|{}|{}|{}|{}|{}|{}|{}|{}",
        c.device,
        a.device,
        c.kind,
        a.kind,
        hex(&c.key),
        hex(&a.key),
        hex(&c.nonce),
        hex(&a.nonce)
    )
}

pub struct Session {
    s: TcpStream,
    ours: Seal,
    theirs: Seal,
}

async fn send(s: &mut TcpStream, body: &[u8]) -> Option<()> {
    let frame = [&(body.len() as u32).to_be_bytes(), body].concat();
    timeout(MESSAGE, s.write_all(&frame)).await.ok()?.ok()
}

async fn receive(s: &mut TcpStream, most: usize, wait: Duration) -> Option<Vec<u8>> {
    let len = timeout(wait, s.read_u32()).await.ok()?.ok()? as usize;
    if len > most {
        return None;
    }
    let mut body = Vec::new();
    // Memory grows as bytes come, not to a length that's only claimed.
    timeout(MESSAGE, s.take(len as u64).read_to_end(&mut body)).await.ok()?.ok()?;
    (body.len() == len).then_some(body)
}

fn local(me: &Me, half: &Half) -> Hello {
    Hello { device: me.device.clone(), kind: COMPUTER.to_owned(), key: half.public, nonce: random() }
}

/// A session with `phone`, its account check done.
pub async fn call(at: &[SocketAddr], me: &Me, phone: &Phone) -> Result<Session, Broke> {
    let key = phone.key().ok_or(Broke::NotSpoken)?;
    first_of(at, |a| {
        let (me, phone) = (me.clone(), phone.clone());
        async move { open(a, &me, &phone, key).await }
    })
    .await
    .map_err(|_| Broke::Gone)
}

async fn open(at: SocketAddr, me: &Me, phone: &Phone, key: Key) -> Result<Session, Broke> {
    let Some(mut s) = timeout(CONNECT, TcpStream::connect(at)).await.ok().and_then(Result::ok) else {
        log::debug!("no sync link at {at}");
        return Err(Broke::Gone);
    };
    // How far it came, for the log: a phone says nothing when it hangs up.
    let step = std::cell::Cell::new("the hello");
    let opened = async {
        let _ = s.set_nodelay(true);
        let half = Half::new(random());
        let mine = local(me, &half);
        send(&mut s, &mine.encode()).await?;
        let theirs =
            Hello::decode(&receive(&mut s, HANDSHAKE_FRAME, HANDSHAKE).await?).filter(|h| h.device == phone.device && h.kind == PHONE)?;
        let shared = half.agree(&theirs.key)?;
        let t = said(&mine, &theirs);
        step.set("the proof");
        send(&mut s, proof(&key, End::Caller, &t).as_bytes()).await?;
        if !proves(&receive(&mut s, HANDSHAKE_FRAME, HANDSHAKE).await?, &key, End::Answerer, &t) {
            return None;
        }
        step.set("the account check");
        let (to, back) = session_keys(&shared, &key, &t);
        let mut session = Session { s, ours: Seal::new(&to), theirs: Seal::new(&back) };
        let ask = serde_json::to_vec(&Account { op: "account".into(), proof: SIGNED_OUT.into() }).expect("plain data");
        // Whatever it answers: with one side signed out there's nothing to compare.
        let _: Account = serde_json::from_slice(&session.exchange(&ask, HANDSHAKE).await.ok()?).ok()?;
        Some(session)
    };
    let opened = timeout(2 * HANDSHAKE, opened).await.ok().flatten();
    opened.ok_or_else(|| {
        log::debug!("{}'s sync link ended at {}", phone.name, step.get());
        Broke::Gone
    })
}

impl Session {
    async fn exchange(&mut self, body: &[u8], within: Duration) -> Result<Vec<u8>, Broke> {
        let sealed = self.ours.seal(&[&[REQUEST], body].concat());
        send(&mut self.s, &sealed).await.ok_or(Broke::Gone)?;
        // The whole of it: a length alone, with nothing behind it, buys no more time.
        let sealed = timeout(within, receive(&mut self.s, SAY_FRAME, within)).await.ok().flatten().ok_or(Broke::Gone)?;
        let mut plain = self.theirs.open(&sealed).ok_or(Broke::Gone)?;
        match plain.first() {
            Some(&ANSWER) => {
                plain.remove(0);
                Ok(plain)
            }
            // What a Prism from before the live view answers.
            Some(_) if plain[1..] == *b"failed" => Err(Broke::NotSpoken),
            _ => Err(Broke::Gone),
        }
    }

    /// Asks one thing of the live view.
    pub async fn ask(&mut self, ask: &Ask, within: Duration) -> Result<Say, Broke> {
        let mut body = vec![LIVE];
        serde_json::to_writer(&mut body, ask).expect("plain data");
        let back = self.exchange(&body, within).await?;
        let say: Say = back.strip_prefix(&[LIVE]).and_then(|b| serde_json::from_slice(b).ok()).ok_or(Broke::Gone)?;
        if say.seq < 0 || say.now.as_ref().is_some_and(|n| !n.is_sane()) { Err(Broke::Gone) } else { Ok(say) }
    }
}

/// The answering side: every question of the live view goes to `live`, until the phone hangs up.
/// `known` finds a pairing by the caller's id.
pub async fn serve(
    mut s: TcpStream,
    me: &Me,
    known: impl Fn(&str) -> Option<Phone>,
    mut live: impl AsyncFnMut(&Phone, Ask) -> Say,
) -> Option<()> {
    let (phone, mut ours, mut theirs) = timeout(HANDSHAKE, async {
        let _ = s.set_nodelay(true);
        // One that isn't paired gets no answer at all, and costs no key.
        let caller = Hello::decode(&receive(&mut s, HANDSHAKE_FRAME, HELLO).await?).filter(|h| h.kind == PHONE && h.device != me.device)?;
        let phone = known(&caller.device).filter(|p| p.live)?;
        let key = phone.key()?;
        let half = Half::new(random());
        let mine = local(me, &half);
        send(&mut s, &mine.encode()).await?;
        let shared = half.agree(&caller.key)?;
        let t = said(&caller, &mine);
        if !proves(&receive(&mut s, HANDSHAKE_FRAME, HANDSHAKE).await?, &key, End::Caller, &t) {
            return None;
        }
        send(&mut s, proof(&key, End::Answerer, &t).as_bytes()).await?;
        let (to, back) = session_keys(&shared, &key, &t);
        Some((phone, Seal::new(&back), Seal::new(&to)))
    })
    .await
    .ok()??;
    let mut checked = false;
    loop {
        let plain = theirs.open(&receive(&mut s, ASK_FRAME, IDLE).await?)?;
        let body = plain.strip_prefix(&[REQUEST])?;
        // Never what it says: there's a proof of its account in there, and its library.
        log::debug!(
            "{} asks over the sync link: {}",
            phone.name,
            if !checked {
                "account check"
            } else if body.first() == Some(&LIVE) {
                "live view"
            } else {
                "library"
            }
        );
        // Unpaired since: nothing more for it.
        known(&phone.device).filter(|p| p.key == phone.key)?;
        let answer = match body.split_first()? {
            _ if !checked => {
                serde_json::from_slice::<Account>(body).ok().filter(|a| a.op == "account")?;
                checked = true;
                serde_json::to_vec(&Account { op: String::new(), proof: SIGNED_OUT.into() }).expect("plain data")
            }
            (&LIVE, ask) => {
                let ask: Ask = serde_json::from_slice(ask).ok()?;
                let mut out = vec![LIVE];
                serde_json::to_writer(&mut out, &live(&phone, ask).await).expect("plain data");
                out
            }
            // The library: its lists stay on the phone, and so do the sign-ins it can hand over once.
            (&DATA, ask) => {
                let why: &[u8] = if ask.starts_with(br#"{"once":"#) { br#"{"error":"bad-request"}"# } else { br#"{"error":"refused"}"# };
                [&[DATA], why].concat()
            }
            _ => return None,
        };
        send(&mut s, &ours.seal(&[&[ANSWER], &answer[..]].concat())).await?;
    }
}

/// What the bridge announces as `_prismsync`: a fresh number, and a mark for each pairing that
/// only the phone at its other end can tell from noise.
pub fn announcement(phones: &[Phone]) -> (String, String) {
    let nonce = hex(&random::<16>());
    let mut tags: Vec<String> =
        phones.iter().filter(|p| p.live).filter_map(Phone::key).take(20).map(|k| tag(&k, COMPUTER, &nonce)).collect();
    while !tags.len().is_multiple_of(4) || tags.is_empty() {
        tags.push(hex(&random::<{ TAG / 2 }>()));
    }
    // In an order that says nothing.
    tags.sort();
    (nonce, tags.concat())
}

/// Whether an announcement is by the phone at the other end of a pairing.
pub fn announces(nonce: &str, tags: &str, phone: &Phone) -> bool {
    let plain = (16..=64).contains(&nonce.len()) && tags.len() <= 20 * TAG && tags.len().is_multiple_of(TAG) && tags.is_ascii();
    plain
        && phone.key().is_some_and(|k| {
            let mine = tag(&k, PHONE, nonce);
            tags.as_bytes().chunks(TAG).any(|t| same(t, mine.as_bytes()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone() -> Phone {
        Phone { device: "phone-1".into(), name: "Pixel".into(), key: hex(&[9; 32]), live: true, last: None }
    }

    #[test]
    fn a_hello_reads_back_and_junk_doesnt() {
        let h = Hello { device: "a-1".into(), kind: "phone".into(), key: [1; 32], nonce: [2; 16] };
        let b = h.encode();
        let back = Hello::decode(&b).unwrap();
        assert_eq!((back.device.as_str(), back.kind.as_str(), back.key, back.nonce), ("a-1", "phone", [1; 32], [2; 16]));
        assert!(
            Hello::decode(&b[..b.len() - 1]).is_none()
                && Hello::decode(&[&b[..], &[0]].concat()).is_none()
                && Hello::decode(b"PSYN\x02").is_none()
        );
        let odd = Hello { device: "a|b".into(), ..h };
        assert!(Hello::decode(&odd.encode()).is_none(), "an id that would shift what's proved");
    }

    #[test]
    fn only_the_paired_phone_knows_its_mark() {
        let p = phone();
        let (nonce, tags) = announcement(std::slice::from_ref(&p));
        assert_eq!(tags.len(), 4 * TAG);
        assert!(tags.contains(&tag(&p.key().unwrap(), COMPUTER, &nonce)));
        assert!(!announces(&nonce, &tags, &p), "the bridge's own mark isn't the phone's");
        let theirs = format!("{}{}", "0".repeat(TAG), tag(&p.key().unwrap(), PHONE, &nonce));
        assert!(announces(&nonce, &theirs, &p));
        assert!(!announces(&nonce, &theirs, &Phone { key: hex(&[8; 32]), ..p }));
    }

    async fn pair_of() -> (TcpStream, SocketAddr, tokio::net::TcpListener) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        (TcpStream::connect(at).await.unwrap(), at, l)
    }

    #[tokio::test]
    async fn a_stranger_gets_no_answer() {
        let (mut s, _, l) = pair_of().await;
        let me = Me { device: "pc".into(), name: "PC".into() };
        let serve = async { serve(l.accept().await.unwrap().0, &me, |_| None, async |_, _| unreachable!()).await };
        let stranger = async {
            send(&mut s, &Hello { device: "x".into(), kind: PHONE.into(), key: Half::new([3; 32]).public, nonce: [0; 16] }.encode()).await;
            receive(&mut s, HANDSHAKE_FRAME, HANDSHAKE).await
        };
        assert_eq!(tokio::join!(serve, stranger), (None, None));
    }
}
