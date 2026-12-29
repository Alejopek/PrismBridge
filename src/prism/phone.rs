//! The phone, as the rest of the bridge uses it: what it plays, and what can be asked of it.
//!
//! Over the handoff link anything paired can be asked; whoever paired for the live view as well is
//! followed over the sync link, and asked there first. What's seen here never asks for anything.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::rc::Rc;
use std::time::Duration;

use tokio::sync::{Mutex, Notify, watch};
use tokio::time::{Instant, sleep, timeout};

use super::link::{self, Link, Me, Phone};
use super::sync::{self, Broke, Session};
use super::wire::{Ask, BEFORE, LiveSong, Msg, Now, SONGS, Say, remote};
use crate::discovery::Found;
use crate::model::{Command, No, Player, Queue, Side, Track};
use crate::util::{hex, random, shown};

pub const PORT: u16 = 47321;
const ANSWER: Duration = Duration::from_secs(5);
/// The phone waits twelve seconds for the music to be heard before it says it wasn't.
const STARTING: Duration = Duration::from_secs(25);
/// For music to be heard that's started by the button instead.
const BUTTON: Duration = Duration::from_secs(5);
/// Playing for this long, it wasn't stopped by Android right away.
const SETTLED: Duration = Duration::from_millis(500);
/// How long the phone holds a watch, and then some.
const HELD: Duration = Duration::from_secs(30);
const GAP: Duration = Duration::from_millis(250);
/// The session for commands stays open this long after the last: no handshake for each.
const LINE: Duration = Duration::from_secs(15);
/// What it played stays shown for this long after the connection broke.
const GRACE: Duration = Duration::from_secs(5);
const AGAIN: [Duration; 4] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(60)];
/// Asked no more for this long once it said its live view is off.
const QUIET: Duration = Duration::from_secs(600);

/// What it plays, and the songs coming up there.
#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub player: Player,
    pub coming: Vec<Track>,
}

/// The phone's queue while it's on its way: the phone plays on until it's told that it moved.
pub enum Held {
    Link(Box<Link>),
    Live(String),
}

pub struct Phones {
    pub me: Me,
    /// The first is the one in use.
    pub paired: watch::Sender<Vec<Phone>>,
    /// `None`: not known, because it's away or paired without the live view.
    pub playing: watch::Sender<Option<Playing>>,
    /// Whether anybody wants to know what it plays.
    pub wanted: watch::Sender<bool>,
    found: watch::Receiver<Found>,
    /// From the settings, for networks where nothing is announced.
    fixed: Option<IpAddr>,
    /// Where a paired phone last called from.
    called: RefCell<Option<(String, IpAddr)>>,
    line: Mutex<Option<(Session, Instant)>>,
    kick: Notify,
    /// The live view answers now.
    live: Cell<bool>,
    born: Instant,
}

impl Phones {
    pub fn new(me: Me, paired: Vec<Phone>, found: watch::Receiver<Found>, fixed: Option<IpAddr>) -> Self {
        Self {
            me,
            paired: watch::Sender::new(paired),
            playing: watch::Sender::new(None),
            wanted: watch::Sender::new(false),
            found,
            fixed,
            called: RefCell::default(),
            line: Mutex::default(),
            kick: Notify::new(),
            live: Cell::new(false),
            born: Instant::now(),
        }
    }

    pub fn current(&self) -> Option<Phone> {
        self.paired.borrow().first().cloned()
    }

    pub fn find(&self, device: &str) -> Option<Phone> {
        self.paired.borrow().iter().find(|p| p.device == device).cloned()
    }

    /// Whether its live view answers right now.
    pub fn is_live(&self) -> bool {
        self.live.get()
    }

    /// Whether it's announced on the network.
    pub fn is_near(&self, p: &Phone) -> bool {
        !self.found.borrow().handoff_of(&p.device).is_empty() || !self.found.borrow().sync_of(p).is_empty()
    }

    /// It showed itself: worth trying again at once.
    pub fn kick(&self) {
        self.kick.notify_one();
    }

    pub fn called(&self, p: &Phone, from: IpAddr) {
        *self.called.borrow_mut() = Some((p.device.clone(), from));
    }

    /// Where to look for it on `port`: where it's announced, then where it was before, and last
    /// wherever else somebody announces it.
    fn places(&self, p: &Phone, port: u16, found: Vec<SocketAddr>) -> Vec<SocketAddr> {
        let called = self.called.borrow().as_ref().filter(|(d, _)| *d == p.device).map(|(_, ip)| *ip);
        let last = p.last.map(|a| if port == PORT { a } else { SocketAddr::new(a.ip(), port) });
        let mut all = Vec::new();
        let before = self.fixed.into_iter().chain(called).map(|ip| SocketAddr::new(ip, port)).chain(last);
        for a in found.iter().copied().take(1).chain(before).chain(found.iter().copied().skip(1)) {
            if !all.contains(&a) {
                all.push(a);
            }
        }
        all.truncate(8);
        all
    }

    async fn call(&self) -> Result<Link, No> {
        let p = self.current().ok_or(No::NotPaired(Side::Phone))?;
        let first = self.found.borrow().handoff_of(&p.device);
        link::call(&self.places(&p, PORT, first), &self.me, &p).await
    }

    async fn session(&self) -> Result<Session, Broke> {
        let p = self.current().filter(|p| p.live).ok_or(Broke::NotSpoken)?;
        let first = self.found.borrow().sync_of(&p);
        sync::call(&self.places(&p, sync::PORT, first), &self.me, &p).await
    }

    /// One question over the commands' own session, so that a watch held open never delays it.
    async fn ask(&self, a: Ask) -> Result<Say, Broke> {
        let mut line = self.line.lock().await;
        // One kept open may have died unseen. Asked twice under one id it's still done once.
        if let Some((mut s, _)) = line.take().filter(|(_, at)| at.elapsed() < LINE)
            && let Ok(say) = s.ask(&a, ANSWER).await
        {
            *line = Some((s, Instant::now()));
            return Ok(say);
        }
        let said = async {
            let mut s = self.session().await?;
            let say = s.ask(&a, ANSWER).await?;
            *line = Some((s, Instant::now()));
            Ok(say)
        };
        said.await.inspect_err(|_| {
            // Gone without a word, while it was thought idle: looked for again.
            self.live.set(false);
            self.kick();
        })
    }

    /// Hangs up on a commands' session nobody uses.
    async fn tidy(&self) {
        loop {
            sleep(LINE).await;
            let mut line = self.line.lock().await;
            if line.as_ref().is_some_and(|(_, at)| at.elapsed() >= LINE) {
                *line = None;
            }
        }
    }

    /// Plays `queue` there. Done once it's heard (or, paused, once it's there).
    pub async fn play(&self, queue: Queue) -> Result<(), No> {
        let began = Instant::now();
        match self.take_on(queue.clone()).await {
            Err(no @ No::Refused(..)) if queue.playing && self.is_live() => {
                if self.start_by_button(queue, began).await {
                    Ok(())
                } else {
                    Err(no)
                }
            }
            done => done,
        }
    }

    /// A Prism in the background turns down music that plays, as Android may keep it from starting.
    /// Android doesn't while Prism's player still has its notification, though. So it's given the
    /// music paused and its Play button is pressed, and only what it plays then counts.
    async fn start_by_button(&self, mut queue: Queue, began: Instant) -> bool {
        let id = queue.current().map(|t| t.id.clone());
        queue.playing = false;
        queue.pos_ms += began.elapsed().as_millis() as u64;
        if self.take_on(queue).await.is_err() {
            return false;
        }
        let plays = |p: &Option<Playing>| {
            p.as_ref().is_some_and(|p| p.player.playing && !p.player.loading && p.player.track.as_ref().map(|t| &t.id) == id.as_ref())
        };
        let mut playing = self.playing.subscribe();
        let started = async {
            self.press(&Command::Play).await.ok()?;
            playing.wait_for(plays).await.ok().map(drop)?;
            sleep(SETTLED).await;
            plays(&playing.borrow()).then_some(())
        };
        if timeout(BUTTON, started).await.is_ok_and(|s| s.is_some()) {
            return true;
        }
        // Or it might start yet, beside the desktop.
        let _ = self.press(&Command::Pause).await;
        false
    }

    async fn take_on(&self, queue: Queue) -> Result<(), No> {
        let mut link = self.call().await?;
        link.say(&Msg::Move { snapshot: queue.into() }).await.ok_or(No::Offline(Side::Phone))?;
        match link.hear(STARTING).await {
            Some(Msg::Moved) => Ok(()),
            Some(Msg::Denied { reason, .. }) => Err(No::Refused(Side::Phone, shown(&reason, 200))),
            _ => {
                // It may start yet, with nobody left to stop the other side.
                let _ = self.press(&Command::Pause).await;
                Err(No::Silent(Side::Phone))
            }
        }
    }

    /// What it plays, whole, while it plays on: until [`Self::release`] it's still the phone's.
    pub async fn pull(&self) -> Result<(Queue, Held), No> {
        if self.is_live() {
            let id = hex(&random::<16>());
            if let Ok(say) = self.ask(Ask { op: "take".into(), id: id.clone(), ..Default::default() }).await {
                match (say.no.as_deref(), say.snapshot) {
                    (None, Some(s)) => return Ok((s.queue().ok_or(No::Silent(Side::Phone))?, Held::Live(id))),
                    (Some("gone"), _) => return Err(No::NothingPlaying(Side::Phone)),
                    (Some("stays"), _) => return Err(No::StaysThere(Side::Phone)),
                    (Some("busy"), _) => return Err(No::Busy),
                    // The live view is off: there's still the other way.
                    _ => {}
                }
            }
        }
        let mut link = self.call().await?;
        link.say(&Msg::Pull).await.ok_or(No::Offline(Side::Phone))?;
        match link.hear(STARTING).await {
            Some(Msg::Snapshot { snapshot }) => Ok((snapshot.queue().ok_or(No::Silent(Side::Phone))?, Held::Link(Box::new(link)))),
            Some(Msg::Denied { reason, .. }) => Err(No::Refused(Side::Phone, shown(&reason, 200))),
            _ => Err(No::Silent(Side::Phone)),
        }
    }

    /// The music is heard elsewhere: the phone fades out and pauses.
    pub async fn release(&self, held: Held) -> Result<(), No> {
        let told = match held {
            // It hangs up once it has stopped.
            Held::Link(mut link) => {
                let told = link.stands().await && link.say(&Msg::Moved).await.is_some();
                link.hear(ANSWER).await;
                told
            }
            Held::Live(id) => self.ask(Ask { op: "taken".into(), id, ..Default::default() }).await.is_ok_and(|s| s.no.is_none()),
        };
        if !told {
            self.press(&Command::Pause).await?;
        }
        self.expect_quiet();
        Ok(())
    }

    /// Does `c` there.
    pub async fn press(&self, c: &Command) -> Result<(), No> {
        if self.is_live()
            && let Some(a) = self.button(c)
        {
            match self.ask(Ask { op: "do".into(), id: hex(&random::<16>()), ..a }).await {
                Ok(Say { no: None, .. }) => {
                    // An idle one doesn't tell what others had it do.
                    self.kick();
                    return Ok(());
                }
                Ok(Say { no: Some(why), .. }) => match why.as_str() {
                    "gone" => return Err(No::NothingPlaying(Side::Phone)),
                    "off" => {}
                    _ => return Err(No::Refused(Side::Phone, shown(&why, 40))),
                },
                // It may have been done, so not once more by another way.
                Err(Broke::Gone) => return Err(No::Silent(Side::Phone)),
                Err(Broke::NotSpoken) => {}
            }
        }
        let m = remote(c).ok_or(No::Unsupported(Side::Phone))?;
        let mut link = self.call().await?;
        link.say(&m).await.ok_or(No::Offline(Side::Phone))?;
        match link.hear(ANSWER).await {
            Some(Msg::Ok) => Ok(()),
            Some(Msg::Denied { reason, .. }) => Err(No::Refused(Side::Phone, shown(&reason, 200))),
            _ => Err(No::Silent(Side::Phone)),
        }
    }

    /// `c` as one of the live view's buttons, which all mean the same when they come late.
    fn button(&self, c: &Command) -> Option<Ask> {
        let ask = |key: &str, value: i64| Some(Ask { key: key.to_owned(), value, ..Default::default() });
        match c {
            Command::Play => ask("PLAY", 0),
            Command::Pause => ask("PAUSE", 0),
            Command::Next => ask("NEXT", 0),
            Command::Previous => ask("PREVIOUS", 0),
            Command::Seek(at) => ask("SEEK_TO", *at as i64),
            Command::Volume(v) => ask("VOLUME", (v.clamp(0.0, 1.0) * 100.0).round() as i64),
            Command::Jump { index, id } => {
                let playing = self.playing.borrow();
                let at = index.checked_sub(1)?;
                let song = playing.as_ref()?.coming.get(at).filter(|t| t.id == *id)?;
                Some(Ask { song: Some(LiveSong::from(song)), ..ask("PICK", at as i64)? })
            }
            _ => None,
        }
    }

    /// What it plays, asked for once: for a phone that's paired without the live view.
    pub async fn now(&self) -> Result<Option<Now>, No> {
        let mut link = self.call().await?;
        link.say(&Msg::Now).await.ok_or(No::Offline(Side::Phone))?;
        match link.hear(ANSWER).await {
            Some(Msg::NowIs { now }) => Ok(now),
            _ => Err(No::Silent(Side::Phone)),
        }
    }

    /// Tells it that something plays here now. Whether it's looking.
    pub async fn here(&self) -> bool {
        self.ask(Ask { op: "here".into(), ..Default::default() }).await.is_ok_and(|s| s.no.is_none())
    }

    /// `queue` went there and plays: shown at once, until the phone itself says where it is.
    pub fn expect(&self, queue: &Queue) {
        let Some(t) = queue.current() else { return };
        let coming: Vec<Track> = queue.tracks[queue.index + 1..].iter().take(super::wire::COMING).cloned().collect();
        let player = Player {
            track: Some(t.clone()),
            count: 1 + coming.len(),
            playing: queue.playing,
            pos_ms: queue.pos_ms,
            dur_ms: u64::from(t.duration.unwrap_or(0)) * 1000,
            queue: super::wire::number(std::iter::once(t).chain(&coming)),
            ..Player::nothing(Instant::now())
        };
        self.playing.send_replace(Some(Playing { player, coming }));
    }

    /// It was made to stop, or the music goes on elsewhere. One that isn't followed won't say so.
    pub fn expect_quiet(&self) {
        self.playing.send_if_modified(|p| p.as_mut().is_some_and(|p| std::mem::replace(&mut p.player.playing, false)));
    }

    /// Follows what the phone plays for as long as the bridge runs, whichever phone it is.
    pub async fn follow(self: Rc<Self>) {
        tokio::join!(self.tidy(), async {
            let mut paired = self.paired.subscribe();
            loop {
                let device = paired.borrow_and_update().first().filter(|p| p.live).map(|p| (p.device.clone(), p.key.clone()));
                let other = async {
                    while paired.changed().await.is_ok() {
                        if paired.borrow().first().filter(|p| p.live).map(|p| (p.device.clone(), p.key.clone())) != device {
                            return;
                        }
                    }
                };
                tokio::select! {
                    () = other => {}
                    () = self.watch(), if device.is_some() => {}
                }
                self.away();
                *self.line.lock().await = None;
            }
        });
    }

    fn away(&self) {
        self.live.set(false);
        self.playing.send_if_modified(|p| p.take().is_some());
    }

    async fn watch(&self) {
        let mut wanted = self.wanted.subscribe();
        let mut fails = 0;
        loop {
            if wanted.wait_for(|w| *w).await.is_err() {
                return;
            }
            let began = Instant::now();
            let end = tokio::select! {
                end = self.one_watch() => end,
                _ = wanted.wait_for(|w| !*w) => {
                    self.away();
                    continue;
                }
            };
            self.live.set(false);
            if began.elapsed() > Duration::from_secs(20) {
                fails = 0;
            }
            log::debug!("the live view of the phone ended: {end:?}");
            match end {
                // It plays nothing and nobody looks at it: it says when that changes.
                Ok(true) => {
                    self.live.set(true);
                    self.kick.notified().await;
                }
                Ok(false) | Err(Broke::NotSpoken) => {
                    self.away();
                    let _ = timeout(QUIET, self.kick.notified()).await;
                }
                Err(Broke::Gone) => {
                    let wait = AGAIN[fails.min(AGAIN.len() - 1)];
                    fails += 1;
                    let kicked = timeout(GRACE.min(wait), self.kick.notified()).await.is_ok();
                    if !kicked && wait >= GRACE {
                        self.away();
                        // Away for good, as far as can be told: no more tries until it's seen again.
                        let near = self.current().is_some_and(|p| self.is_near(&p));
                        if fails > AGAIN.len() && !near {
                            self.kick.notified().await;
                        } else {
                            let _ = timeout(wait - GRACE, self.kick.notified()).await;
                        }
                    }
                }
            }
        }
    }

    /// One session's watches. `Ok(true)`: it's idle; `Ok(false)`: its live view is off.
    async fn one_watch(&self) -> Result<bool, Broke> {
        let mut s = self.session().await?;
        // How far the phone's clock is from this one's, by the quickest of its last answers.
        let mut lags = VecDeque::with_capacity(8);
        let mut since = 0;
        loop {
            let asked = Instant::now();
            let say = s.ask(&Ask { op: "watch".into(), since, ..Default::default() }, HELD).await?;
            match say.no.as_deref() {
                None => {}
                Some("failed") => return Err(Broke::Gone),
                Some(_) => return Ok(false),
            }
            self.live.set(true);
            let got = Instant::now();
            let playing = say.now.map(|n| {
                let ms = |at: Instant| at.duration_since(self.born).as_millis() as i64;
                if lags.len() == 8 {
                    lags.pop_front();
                }
                lags.push_back(ms(got) - n.at);
                let at = n.at + lags.iter().min().copied().unwrap_or(0);
                let (player, coming) = n.player(self.born + Duration::from_millis(at.max(0) as u64));
                Playing { player, coming }
            });
            self.playing.send_if_modified(|p| {
                let news = match (&*p, &playing) {
                    (Some(a), Some(b)) => a.coming != b.coming || !b.player.is_still(&a.player),
                    (a, b) => a.is_some() != b.is_some(),
                };
                if news {
                    *p = playing;
                }
                news
            });
            if say.idle {
                return Ok(true);
            }
            // The same news over and over isn't what a Prism does: not asked faster than it's held.
            let empty = say.seq == since && asked.elapsed() < HELD / 3;
            since = say.seq;
            sleep(if empty { AGAIN[1] } else { GAP }).await;
        }
    }

    /// `queue` cut to what Prism takes.
    pub fn portable(queue: Queue) -> Option<Queue> {
        queue.portable(BEFORE, SONGS - BEFORE - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_was_comes_before_what_else_is_announced() {
        let at = |n: u8, port| SocketAddr::from(([192, 168, 1, n], port));
        let phone = Phone { device: "phone".into(), name: String::new(), key: String::new(), live: false, last: Some(at(9, 1234)) };
        let me = Me { device: "me".into(), name: String::new() };
        let phones = Phones::new(me, vec![phone.clone()], watch::Sender::new(Found::default()).subscribe(), None);
        phones.called(&phone, at(8, 0).ip());
        let found: Vec<_> = (20..40).map(|n| at(n, 5)).collect();
        let all = phones.places(&phone, PORT, found.clone());
        assert_eq!(all[..4], [at(20, 5), at(8, PORT), at(9, 1234), at(21, 5)]);
        assert_eq!(all.len(), 8, "not a whole network");
        assert_eq!(phones.places(&phone, sync::PORT, vec![])[1], at(9, sync::PORT));
    }
}
