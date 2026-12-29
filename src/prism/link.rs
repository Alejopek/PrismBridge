//! A handoff connection: one request between two devices that are paired, after both have proved
//! it (`HandoffPeer.kt`). Also how they come to be paired, whichever of them asks for the code.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

use super::crypto::{End, Half, Key, ROUNDS, Seal, commitment, new_code, pair_key, proof, proves, session_keys};
use super::wire::{COMPUTER, Hello, Msg, PHONE, VERSION};
use crate::model::{No, Side};
use crate::util::{b64, first_of, hex, random, same, shown, unb64, unhex};

const PLAIN_LINE: usize = 16 * 1024;
const SEALED_LINE: usize = 4 * 1024 * 1024;
const CONNECT: Duration = Duration::from_secs(3);
/// A stranger's whole handshake.
const HANDSHAKE: Duration = Duration::from_secs(15);
const ANSWER: Duration = Duration::from_secs(8);
const SENDING: Duration = Duration::from_secs(20);
/// How long somebody has to type the code.
const CODE_WAIT: Duration = Duration::from_secs(180);
/// How long each of the code's messages may take: on a poor network one of them can be slow.
const ROUND: Duration = Duration::from_secs(30);

/// Who the bridge is to a Prism.
#[derive(Clone, Debug)]
pub struct Me {
    pub device: String,
    pub name: String,
}

/// A phone the bridge is paired with. `key` is a secret.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Phone {
    pub device: String,
    pub name: String,
    pub key: String,
    /// Paired for Prism's sync link too, which carries the live view.
    #[serde(default)]
    pub live: bool,
    /// Where it last was, for when nothing announces it.
    #[serde(default)]
    pub last: Option<SocketAddr>,
}

impl std::fmt::Debug for Phone {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Phone({}, {})", self.name, self.device)
    }
}

impl Phone {
    pub fn key(&self) -> Option<Key> {
        unhex(&self.key)?.try_into().ok()
    }
}

/// An id is part of what every proof is bound to, so nothing in it may shift the parts around it.
pub fn is_device(id: &str) -> bool {
    (1..=64).contains(&id.len()) && !id.contains(|c: char| c == '|' || c.is_control())
}

pub struct Link {
    io: BufReader<TcpStream>,
    seals: Option<(Seal, Seal)>,
}

impl Link {
    fn new(s: TcpStream) -> Self {
        let _ = s.set_nodelay(true);
        Self { io: BufReader::new(s), seals: None }
    }

    pub async fn say(&mut self, m: &Msg) -> Option<()> {
        let text = serde_json::to_vec(m).expect("messages are plain data");
        let mut line = match &mut self.seals {
            Some((ours, _)) => ["e:", &b64(&ours.seal(&text))].concat().into_bytes(),
            None => text,
        };
        line.push(b'\n');
        // A queue over the most a line may be isn't sent: the other end would only hang up on it.
        if line.len() > SEALED_LINE {
            return None;
        }
        timeout(SENDING, self.io.write_all(&line)).await.ok()?.ok()
    }

    /// Whether the connection still stands, at a time when the other end has nothing to say. What's
    /// written into one that's been hung up gets lost without an error.
    pub async fn stands(&mut self) -> bool {
        timeout(Duration::ZERO, self.io.fill_buf()).await.is_err()
    }

    /// The next message. `None`: the connection is over, or as good as.
    pub async fn hear(&mut self, within: Duration) -> Option<Msg> {
        timeout(within, self.line()).await.ok()?
    }

    async fn line(&mut self) -> Option<Msg> {
        let most = if self.seals.is_some() { SEALED_LINE } else { PLAIN_LINE };
        let mut line = Vec::new();
        loop {
            let got = self.io.fill_buf().await.ok().filter(|b| !b.is_empty())?;
            let end = got.iter().position(|b| *b == b'\n');
            let take = end.unwrap_or(got.len());
            if line.len() + take > most {
                return None;
            }
            line.extend_from_slice(&got[..take]);
            self.io.consume(take + usize::from(end.is_some()));
            if end.is_none() {
                continue;
            }
            if line.trim_ascii().is_empty() {
                line.clear();
                continue;
            }
            return match &mut self.seals {
                Some((_, theirs)) => {
                    serde_json::from_slice(&theirs.open(&unb64(str::from_utf8(&line).ok()?.trim_end().strip_prefix("e:")?)?)?).ok()
                }
                None => serde_json::from_slice(&line).ok(),
            };
        }
    }

    async fn say_or(&mut self, m: &Msg, no: No) -> Result<(), No> {
        self.say(m).await.ok_or(no)
    }

    fn peer(&self) -> Option<SocketAddr> {
        self.io.get_ref().peer_addr().ok()
    }

    /// The code's twenty rounds. Each side commits to its bit before either shows its own, so
    /// someone in between is caught with even odds in each.
    /// `first`: the caller's first message, if it was heard already.
    async fn rounds(&mut self, end: End, code: u32, own: &Key, other: &Key, mut first: Option<Msg>) -> Option<bool> {
        let they = if end == End::Caller { End::Answerer } else { End::Caller };
        for round in 0..ROUNDS {
            let nonce: [u8; 16] = random();
            let mine = Msg::Commit { c: commitment(&nonce, end, own, other, code, round) };
            let (shows, theirs, showed);
            if end == End::Caller {
                self.say(&mine).await?;
                theirs = self.hear(ROUND).await?;
                self.say(&Msg::Reveal { n: hex(&nonce) }).await?;
                showed = self.hear(ROUND).await?;
                shows = true;
            } else {
                theirs = match first.take() {
                    Some(m) => m,
                    None => self.hear(ROUND).await?,
                };
                self.say(&mine).await?;
                showed = self.hear(ROUND).await?;
                shows = false;
            }
            let (Msg::Commit { c }, Msg::Reveal { n }) = (theirs, showed) else { return Some(false) };
            let Some(n) = unhex(&n) else { return Some(false) };
            if !same(commitment(&n, they, other, own, code, round).as_bytes(), c.as_bytes()) {
                return Some(false);
            }
            if !shows {
                self.say(&Msg::Reveal { n: hex(&nonce) }).await?;
            }
        }
        Some(true)
    }
}

fn hello(me: &Me, half: &Half, version: Option<u32>) -> Hello {
    Hello {
        name: me.name.clone(),
        device: me.device.clone(),
        version,
        key: hex(&half.public),
        nonce: hex(&random::<16>()),
        tv: false,
        kind: COMPUTER.to_owned(),
    }
}

/// Everything both sides said, which their keys and proofs are bound to.
fn said(caller: &Hello, answerer: &Hello) -> String {
    let bit = |tv| u8::from(tv);
    let mut t = format!(
        "v{VERSION}|{}|{}|{}|{}|{}|{}|{}{}",
        caller.device,
        answerer.device,
        caller.key,
        answerer.key,
        caller.nonce,
        answerer.nonce,
        bit(caller.tv),
        bit(answerer.tv)
    );
    // Only when both say what they are, so that one too old to say it still pairs.
    if !caller.kind.is_empty() && !answerer.kind.is_empty() {
        t += &format!("|k:{},{}", caller.kind, answerer.kind);
    }
    t
}

fn their_key(h: &Hello) -> Option<Key> {
    unhex(&h.key)?.try_into().ok()
}

fn name_of(h: &Hello) -> String {
    Some(shown(&h.name, 60)).filter(|n| !n.is_empty()).unwrap_or_else(|| "phone".to_owned())
}

fn refused(why: &str) -> No {
    No::Refused(Side::Phone, shown(why, 200))
}

async fn connect(at: &[SocketAddr]) -> Result<Link, No> {
    for a in at {
        if let Ok(Ok(s)) = timeout(CONNECT, TcpStream::connect(a)).await {
            return Ok(Link::new(s));
        }
    }
    Err(No::Offline(Side::Phone))
}

/// Greets the phone: the link, what was said, and the secret both now share.
async fn greet(at: &[SocketAddr], me: &Me) -> Result<(Link, Half, Hello, String, Key), No> {
    let mut link = connect(at).await?;
    let half = Half::new(random());
    let mine = hello(me, &half, Some(VERSION));
    link.say_or(&Msg::Hello(mine.clone()), No::Offline(Side::Phone)).await?;
    let theirs = match link.hear(ANSWER).await {
        Some(Msg::Challenge(h)) => h,
        Some(Msg::Denied { reason, .. }) => return Err(refused(&reason)),
        _ => return Err(No::Silent(Side::Phone)),
    };
    // What says it's a TV or a computer is no phone, whoever's key it holds.
    if theirs.tv || !(theirs.kind.is_empty() || theirs.kind == PHONE) || !is_device(&theirs.device) {
        return Err(refused("this isn't a phone"));
    }
    let shared =
        their_key(&theirs).and_then(|k| half.agree(&k)).ok_or_else(|| refused("this Prism speaks another version of Prism Connect"))?;
    let t = said(&mine, &theirs);
    Ok((link, half, theirs, t, shared))
}

async fn prove(link: &mut Link, key: &Key, shared: &Key, t: &str) -> Result<(), No> {
    link.say_or(&Msg::Auth { mac: proof(key, End::Caller, t) }, No::Offline(Side::Phone)).await?;
    match link.hear(ANSWER).await {
        Some(Msg::AuthOk { mac }) if proves(mac.as_bytes(), key, End::Answerer, t) => {}
        // Whoever answers there doesn't hold the pairing's key.
        Some(Msg::AuthOk { .. }) => return Err(No::Offline(Side::Phone)),
        Some(Msg::Denied { unpaired: true, .. }) => return Err(No::NotPaired(Side::Phone)),
        Some(Msg::Denied { reason, .. }) => return Err(refused(&reason)),
        _ => return Err(No::Silent(Side::Phone)),
    }
    let (to, back) = session_keys(shared, key, t);
    link.seals = Some((Seal::new(&to), Seal::new(&back)));
    Ok(())
}

/// A link to a phone that's paired, proved on both sides and ready for one request.
pub async fn call(at: &[SocketAddr], me: &Me, phone: &Phone) -> Result<Link, No> {
    let key = phone.key().ok_or(No::NotPaired(Side::Phone))?;
    let through = first_of(at, |a| {
        let (me, device) = (me.clone(), phone.device.clone());
        async move {
            let (mut link, _, theirs, t, shared) = greet(&[a], &me).await?;
            if theirs.device != device {
                return Err(No::Offline(Side::Phone));
            }
            prove(&mut link, &key, &shared, &t).await?;
            Ok(link)
        }
    });
    // Of all that went wrong, what tells more than that nobody's there.
    through.await.map_err(|all| all.into_iter().find(|no| !matches!(no, No::Offline(_))).unwrap_or(No::Offline(Side::Phone)))
}

/// Pairs with the phone at `at`, which shows a code: `code` is asked for it once it does.
pub async fn pair(at: &[SocketAddr], me: &Me, code: impl Future<Output = Option<u32>>) -> Result<Phone, No> {
    let (mut link, half, theirs, t, shared) = greet(at, me).await?;
    let silent = || No::Silent(Side::Phone);
    link.say_or(&Msg::PairRequest, silent()).await?;
    match link.hear(ANSWER).await {
        Some(Msg::EnterCode) => {}
        Some(Msg::Denied { reason, .. }) => return Err(refused(&reason)),
        _ => return Err(silent()),
    }
    let code = timeout(CODE_WAIT, code).await.ok().flatten().ok_or_else(|| refused("no code was entered"))?;
    let other = their_key(&theirs).ok_or_else(silent)?;
    match link.rounds(End::Caller, code, &half.public, &other, None).await {
        Some(true) => {}
        Some(false) => return Err(refused("that isn't the code it shows")),
        None => return Err(silent()),
    }
    match link.hear(SENDING).await {
        Some(Msg::Paired) => {}
        Some(Msg::Denied { reason, .. }) => return Err(refused(&reason)),
        _ => return Err(silent()),
    }
    let key = pair_key(&shared, &t);
    prove(&mut link, &key, &shared, &t).await?;
    let phone = Phone { device: theirs.device.clone(), name: name_of(&theirs), key: hex(&key), live: false, last: link.peer() };
    // Nothing asked but this: it's a pairing.
    let _ = link.say(&Msg::Ok).await;
    Ok(phone)
}

/// The code shown on this computer for a phone to type, while one may: a fresh one after each try.
pub struct Codes {
    pub shown: watch::Sender<Option<u32>>,
    failed: AtomicU32,
    /// Changes whenever a window opens or closes, and with that a try begun before is over.
    window: watch::Sender<()>,
}

/// How many wrong codes close the window.
const TRIES: u32 = 5;

impl Default for Codes {
    fn default() -> Self {
        Self { shown: watch::Sender::new(None), failed: AtomicU32::new(0), window: watch::Sender::new(()) }
    }
}

impl Codes {
    pub fn open(&self) {
        self.failed.store(0, Relaxed);
        self.window.send_replace(());
        self.shown.send_replace(Some(new_code()));
    }

    /// Too many tries went wrong: there won't be another code.
    pub fn are_spent(&self) -> bool {
        self.failed.load(Relaxed) >= TRIES
    }

    pub fn close(&self) {
        self.window.send_replace(());
        self.shown.send_replace(None);
    }
}

/// A try at the code, which nobody else can use meanwhile. Each gives away a bit or two of it, so
/// however one ends, there's a fresh code after it. Unless it's told that none is needed.
struct Try<'a>(Option<&'a Codes>);

impl Drop for Try<'_> {
    fn drop(&mut self) {
        if let Some(c) = self.0 {
            c.failed.fetch_add(1, Relaxed);
            c.shown.send_replace((!c.are_spent()).then(new_code));
        }
    }
}

/// Who called, once proved.
pub enum Caller {
    /// A phone paired before, about to ask for something.
    Known(Box<Link>, Phone),
    /// One that just paired with the code.
    New(Phone),
}

/// The answering side of a connection, up to who it is. `known` finds a pairing by the caller's id.
pub async fn accept(s: TcpStream, me: &Me, known: impl Fn(&str) -> Option<Phone>, codes: &Codes) -> Option<Caller> {
    let mut link = Link::new(s);
    let deny = |reason: &str, unpaired| Msg::Denied { reason: reason.to_owned(), unpaired };
    let (mine, half, theirs) = timeout(HANDSHAKE, async {
        let Some(Msg::Hello(theirs)) = link.hear(ANSWER).await else { return None };
        let nonce = theirs.nonce.len() == 32 && theirs.nonce.bytes().all(|b| b.is_ascii_hexdigit());
        if theirs.version != Some(VERSION) || !nonce || !is_device(&theirs.device) || their_key(&theirs).is_none() {
            link.say(&deny("PrismBridge speaks another version of Prism Connect", false)).await;
            return None;
        }
        if theirs.tv || !(theirs.kind.is_empty() || theirs.kind == PHONE) || theirs.device == me.device {
            link.say(&deny("PrismBridge only works with Prism on a phone", false)).await;
            return None;
        }
        let half = Half::new(random());
        let mine = hello(me, &half, None);
        link.say(&Msg::Challenge(mine.clone())).await?;
        Some((mine, half, theirs))
    })
    .await
    .ok()??;
    let other = their_key(&theirs)?;
    let t = said(&theirs, &mine);
    match link.hear(ANSWER).await? {
        Msg::Auth { mac } => {
            let phone = known(&theirs.device);
            let Some((phone, key)) =
                phone.and_then(|p| p.key().map(|k| (p, k))).filter(|(_, k)| proves(mac.as_bytes(), k, End::Caller, &t))
            else {
                sleep(Duration::from_millis(400)).await;
                link.say(&deny("This phone isn't paired with PrismBridge any more", true)).await;
                return None;
            };
            open(&mut link, &key, &half.agree(&other)?, &t).await?;
            Some(Caller::Known(Box::new(link), phone))
        }
        Msg::PairRequest => {
            let none = deny("The computer shows no code now. There, run: prismbridge pair phone --live", false);
            if codes.shown.borrow().is_none() {
                link.say(&none).await;
                return None;
            }
            let mut window = codes.window.subscribe();
            link.say(&Msg::EnterCode).await?;
            // Somebody types the code there now, or nobody does, so others may ask for it meanwhile.
            let first = tokio::select! {
                biased;
                _ = window.changed() => return None,
                first = link.hear(CODE_WAIT) => first.filter(|m| matches!(m, Msg::Commit { .. }))?,
            };
            let Some(code) = codes.shown.send_replace(None) else {
                link.say(&none).await;
                return None;
            };
            let mut this = Try(Some(codes));
            let paired = async {
                if !link.rounds(End::Answerer, code, &half.public, &other, Some(first)).await? {
                    sleep(Duration::from_millis(700)).await;
                    link.say(&deny("That isn't the code the computer shows", false)).await;
                    return None;
                }
                let shared = half.agree(&other)?;
                let key = pair_key(&shared, &t);
                link.say(&Msg::Paired).await?;
                let Msg::Auth { mac } = link.hear(ANSWER).await? else { return None };
                if !proves(mac.as_bytes(), &key, End::Caller, &t) {
                    return None;
                }
                open(&mut link, &key, &shared, &t).await?;
                let phone = Phone { device: theirs.device.clone(), name: name_of(&theirs), key: hex(&key), live: true, last: None };
                // It asks for the sync link in the same breath, and only then is it the pairing that was asked for.
                match link.hear(SENDING).await? {
                    Msg::SyncMark { ack } => {
                        link.say(&Msg::SyncMarked).await?;
                        (!ack || link.hear(SENDING).await? == Msg::Ok).then_some(phone)
                    }
                    Msg::Ok => Some(Phone { live: false, ..phone }),
                    _ => {
                        link.say(&deny("PrismBridge takes no sign-in and no library", false)).await;
                        None
                    }
                }
            };
            let paired = tokio::select! {
                biased;
                // Given up on this computer: nobody would see a fresh code.
                _ = window.changed() => {
                    this.0 = None;
                    None
                }
                paired = paired => paired,
            }?;
            this.0 = None;
            Some(Caller::New(paired))
        }
        _ => None,
    }
}

async fn open(link: &mut Link, key: &Key, shared: &Key, t: &str) -> Option<()> {
    link.say(&Msg::AuthOk { mac: proof(key, End::Answerer, t) }).await?;
    let (to, back) = session_keys(shared, key, t);
    link.seals = Some((Seal::new(&back), Seal::new(&to)));
    Some(())
}
