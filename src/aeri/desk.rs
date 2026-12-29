//! Aeri, as the rest of the bridge uses it: what it plays, and what can be asked of it. To Aeri
//! the bridge is a phone, over a session kept for as long as both run.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::{Instant, sleep, timeout, timeout_at};

use super::link::{self, Fail, Paired};
use super::wire::{self, AFTER, Ask, BEFORE, In, Songs};
use crate::discovery::Found;
use crate::model::{Command, No, Player, Queue, Side};
use crate::util::{defer, shown};

const ANSWER: Duration = Duration::from_secs(5);
/// Aeri has to fetch the song before it's heard. A phone that hands its queue over waits twenty
/// seconds for word of it, so this has to be over well before that.
const STARTING: Duration = Duration::from_secs(16);
/// How long a connection lost in the middle of a move is waited for.
const BACK: Duration = Duration::from_secs(5);
const PING: Duration = Duration::from_secs(20);
/// Silent for this long, Aeri is gone.
const SILENT: Duration = Duration::from_secs(45);
/// Aeri on this computer costs next to nothing to look for, and says so itself when it opens.
const AGAIN: [Duration; 5] =
    [Duration::from_millis(500), Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(10), Duration::from_secs(30)];

enum Answer {
    Done,
    No(String),
    Queue(Box<Queue>),
}

/// How things stand with Aeri.
#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    Unpaired,
    /// Not there, and why in words.
    Away(String),
    /// Connected, to this version.
    Here(String),
}

/// One of Aeri's numbered requests: the session it came in, and its number there.
pub type Turn = (u64, u64);

pub struct Desk {
    /// The id the bridge pairs with, as a phone's.
    pub id: String,
    /// What Aeri lists it as: the phone's name, once there's one.
    pub name: watch::Sender<String>,
    pub paired: watch::Sender<Option<Paired>>,
    pub standing: watch::Sender<Standing>,
    /// `None`: Aeri isn't there.
    pub playing: watch::Sender<Option<Player>>,
    /// The songs of its queue around the one playing, and the number they go with.
    pub queue: watch::Sender<(u64, Songs)>,
    /// Whether the phone's live state can be passed on, so that Aeri may show and control it.
    pub control: watch::Sender<bool>,
    found: watch::Receiver<Found>,
    fixed: Option<SocketAddr>,
    out: RefCell<Option<mpsc::Sender<Value>>>,
    waiting: RefCell<HashMap<u64, oneshot::Sender<Answer>>>,
    next: Cell<u64>,
    /// Which of the connections since the start this is.
    pub session: Cell<u64>,
    /// The last of our commands that's in what it said it plays.
    heard: Cell<u64>,
    /// The connection is to end, and to stay down until then.
    rest: watch::Sender<Option<Instant>>,
    kick: Notify,
}

impl Desk {
    pub fn new(id: String, name: String, paired: Option<Paired>, found: watch::Receiver<Found>, fixed: Option<SocketAddr>) -> Self {
        Self {
            id,
            name: watch::Sender::new(name),
            standing: watch::Sender::new(if paired.is_some() { Standing::Away("not looked for yet".into()) } else { Standing::Unpaired }),
            paired: watch::Sender::new(paired),
            playing: watch::Sender::new(None),
            queue: watch::Sender::default(),
            control: watch::Sender::new(false),
            found,
            fixed,
            out: RefCell::default(),
            waiting: RefCell::default(),
            next: Cell::new(1),
            session: Cell::new(0),
            heard: Cell::new(0),
            rest: watch::Sender::new(None),
            kick: Notify::new(),
        }
    }

    pub fn kick(&self) {
        self.kick.notify_one();
    }

    /// Hangs up, and stays away for a while: Aeri then does what it does for a phone that's gone.
    pub fn hang_up(&self, stay_away: Duration) {
        self.rest.send_replace(Some(Instant::now() + stay_away));
    }

    /// The phone is back: no need to stay away any longer.
    pub fn come_back(&self) {
        self.rest.send_if_modified(|r| r.take().is_some());
    }

    pub fn is_here(&self) -> bool {
        self.out.borrow().is_some()
    }

    /// Says something that wants no answer. Lost if Aeri isn't there.
    pub async fn say(&self, m: Value) {
        let out = self.out.borrow().clone();
        if let Some(out) = out {
            let _ = out.send(m).await;
        }
    }

    /// Says something that answers what was asked in `session`. Lost if that's over: the next one
    /// counts from one again, and would take it for the answer to something else.
    pub async fn say_in(&self, session: u64, m: Value) {
        if self.is_in(session) {
            self.say(m).await;
        }
    }

    pub fn is_in(&self, session: u64) -> bool {
        self.is_here() && self.session.get() == session
    }

    pub async fn answer(&self, (session, n): Turn, done: Result<(), &No>) {
        let m = match done {
            Ok(()) => json!({ "t": "ok", "n": n }),
            Err(no) => json!({ "t": "no", "n": n, "code": no.code() }),
        };
        self.say_in(session, m).await;
    }

    fn number(&self) -> u64 {
        let n = self.next.get();
        self.next.set(n + 1);
        n
    }

    fn here(&self) -> Result<(), No> {
        match () {
            () if self.is_here() => Ok(()),
            () if self.paired.borrow().is_some() => Err(No::Offline(Side::Desktop)),
            () => Err(No::NotPaired(Side::Desktop)),
        }
    }

    /// Whether Aeri is there, or is again soon.
    async fn back(&self) -> bool {
        self.kick();
        let mut standing = self.standing.subscribe();
        timeout(BACK, standing.wait_for(|s| matches!(s, Standing::Here(_)))).await.is_ok_and(|s| s.is_ok())
    }

    async fn ask(&self, n: u64, m: Value, within: Duration) -> Result<Answer, No> {
        let (tx, rx) = oneshot::channel();
        self.here()?;
        self.waiting.borrow_mut().insert(n, tx);
        // Also if whoever asked stops waiting.
        let _done = defer(|| drop(self.waiting.borrow_mut().remove(&n)));
        self.say(m).await;
        let answer = timeout(within, rx).await;
        match answer {
            Ok(Ok(Answer::No(code))) => Err(match code.as_str() {
                "empty" => No::NothingPlaying(Side::Desktop),
                "jam" => No::Refused(Side::Desktop, "a jam is on".into()),
                _ => No::Refused(Side::Desktop, shown(&code, 40)),
            }),
            Ok(Ok(a)) => Ok(a),
            Ok(Err(_)) => Err(No::Offline(Side::Desktop)),
            Err(_) => Err(No::Silent(Side::Desktop)),
        }
    }

    /// Does `c` there. Relative ones are to be made absolute first.
    pub async fn press(&self, c: &Command) -> Result<(), No> {
        let n = self.number();
        let m = wire::command_message(n, c).ok_or(No::Unsupported(Side::Desktop))?;
        self.ask(n, m, ANSWER).await.map(drop)
    }

    /// What it plays, whole. It plays on.
    pub async fn take(&self) -> Result<Queue, No> {
        // Something plays that has no id: a file on this computer.
        if self.playing.borrow().as_ref().is_some_and(|p| p.track.is_none() && p.count > 0) {
            return Err(No::StaysThere(Side::Desktop));
        }
        let n = self.number();
        match self.ask(n, json!({ "t": "take", "n": n }), ANSWER).await? {
            Answer::Queue(q) => Ok(*q),
            _ => Err(No::Silent(Side::Desktop)),
        }
    }

    /// Plays `queue` there. Done once it's heard (or, paused, once it's there).
    pub async fn play(&self, queue: Queue) -> Result<(), No> {
        let (id, playing) = (queue.current().map(|t| t.id.clone()), queue.playing);
        let n = self.number();
        let m = wire::give_message("n", n, queue).ok_or(No::StaysThere(Side::Phone))?;
        let mut state = self.playing.subscribe();
        self.here()?;
        // Taking it on isn't worth waiting for, as the state says so too: the answer may get lost.
        let refused = async {
            match self.ask(n, m, ANSWER).await {
                Ok(_) | Err(No::Silent(_)) => std::future::pending().await,
                Err(no) => no,
            }
        };
        // Taking it on is no more than a promise: the song still has to be fetched.
        let there = |p: &Option<Player>| {
            p.as_ref().is_some_and(|p| {
                self.heard.get() >= n && p.track.as_ref().map(|t| t.id.as_str()) == id.as_deref() && (!playing || p.playing && !p.loading)
            })
        };
        let no = tokio::select! {
            heard = timeout(STARTING, state.wait_for(there)) => match heard {
                Ok(Ok(_)) => return Ok(()),
                _ => No::NotStarted(Side::Desktop),
            },
            no = refused => no,
        };
        if matches!(no, No::NotStarted(_) | No::Offline(_)) {
            // It may start yet, and would then play beside the phone.
            let _ = self.stop().await;
        }
        Err(no)
    }

    /// Pauses it, even if the connection has to come back first.
    pub async fn stop(&self) -> Result<(), No> {
        match self.press(&Command::Pause).await {
            Err(No::Offline(_)) if self.back().await => self.press(&Command::Pause).await,
            done => done,
        }
    }

    /// The music is heard on the phone: Aeri stops, and shows the phone as the place it plays if
    /// it can follow it there.
    pub async fn release(&self, playing: bool) -> Result<(), No> {
        let n = self.number();
        if *self.control.borrow() {
            match self.ask(n, wire::moved_message(n), ANSWER).await {
                Err(No::Offline(_)) if playing => self.stop().await,
                done => done.map(drop),
            }
        } else if playing {
            self.stop().await
        } else {
            Ok(())
        }
    }

    /// The queue around the song playing, asked for if the one kept is of another time.
    pub async fn ask_queue(&self) {
        self.say(json!({ "t": "queue" })).await;
    }

    fn places(&self, p: &Paired) -> Vec<SocketAddr> {
        let mut all: Vec<SocketAddr> = self.fixed.into_iter().collect();
        if all.is_empty() {
            all.push(([127, 0, 0, 1], wire::PORT).into());
            all.extend(self.found.borrow().aeri_of(&p.id).unwrap_or_default());
        }
        all
    }

    /// Stays connected to Aeri for as long as the bridge runs. What Aeri asks goes to `asks`.
    pub async fn run(self: Rc<Self>, asks: mpsc::Sender<(u64, Ask)>) {
        let mut paired = self.paired.subscribe();
        let mut control = self.control.subscribe();
        let mut name = self.name.subscribe();
        let mut tries = 0;
        loop {
            let Some(p) = paired.borrow_and_update().clone() else {
                self.standing.send_replace(Standing::Unpaired);
                if paired.changed().await.is_err() {
                    return;
                }
                continue;
            };
            let control_now = *control.borrow_and_update();
            let name_now = name.borrow_and_update().clone();
            let mut rest = self.rest.subscribe();
            let until = rest.borrow().unwrap_or_else(Instant::now);
            let _ = timeout_at(until, rest.wait_for(Option::is_none)).await;
            let mut fail = Fail::Unreachable;
            for at in self.places(&p) {
                match link::open(at, &self.id, &name_now, &p, control_now).await {
                    Ok(s) => {
                        let began = Instant::now();
                        log::info!("connected to Aeri {}", s.version);
                        self.standing.send_replace(Standing::Here(s.version.clone()));
                        fail = tokio::select! {
                            f = self.session(s, &asks) => f,
                            _ = paired.changed() => Fail::Lost,
                            _ = control.changed() => Fail::Lost,
                            _ = name.changed() => Fail::Lost,
                            _ = rest.wait_for(|r| r.is_some_and(|until| until > Instant::now())) => Fail::Lost,
                        };
                        log::info!("disconnected from Aeri");
                        self.out.take();
                        self.waiting.borrow_mut().clear();
                        self.playing.send_replace(None);
                        self.queue.send_replace(Default::default());
                        if began.elapsed() > PING {
                            tries = 0;
                        }
                        break;
                    }
                    // Another one answers there, or none: on to the next place.
                    Err(f) => {
                        log::debug!("no Aeri at {at}: {f}");
                        if fail == Fail::Unreachable {
                            fail = f;
                        }
                    }
                }
            }
            self.standing.send_replace(Standing::Away(fail.to_string()));
            // An Aeri that forgot this pairing won't remember it by being asked.
            let wait = if fail == Fail::Unpaired { AGAIN[AGAIN.len() - 1] } else { AGAIN[tries.min(AGAIN.len() - 1)] };
            tries += 1;
            tokio::select! {
                () = sleep(wait) => {}
                () = self.kick.notified() => {}
                _ = paired.changed() => paired.mark_changed(),
            }
        }
    }

    async fn session(&self, s: link::Session, asks: &mpsc::Sender<(u64, Ask)>) -> Fail {
        let link::Session { mut ear, mut mouth, .. } = s;
        self.session.set(self.session.get() + 1);
        let (tx, mut rx) = mpsc::channel(32);
        *self.out.borrow_mut() = Some(tx);
        let says = async {
            loop {
                let m = match timeout(PING, rx.recv()).await {
                    Ok(Some(m)) => m,
                    Ok(None) => return Fail::Lost,
                    Err(_) => json!({ "t": "ping" }),
                };
                if let Err(f) = mouth.say(&m).await {
                    return f;
                }
            }
        };
        let hears = async {
            loop {
                match timeout_at(Instant::now() + SILENT, ear.hear()).await {
                    Ok(Ok(m)) => self.take_in(m, asks).await,
                    Ok(Err(f)) => return f,
                    Err(_) => return Fail::Lost,
                }
            }
        };
        tokio::select! {
            f = says => f,
            f = hears => f,
        }
    }

    async fn take_in(&self, m: In, asks: &mpsc::Sender<(u64, Ask)>) {
        let settle = |n: u64, a: Answer| {
            if let Some(tx) = self.waiting.borrow_mut().remove(&n) {
                let _ = tx.send(a);
            }
        };
        match m {
            In::State(p, cmd) => {
                self.heard.set(cmd);
                self.playing.send_replace(Some(*p));
            }
            In::Tick(pos) => {
                self.playing.send_if_modified(|p| {
                    let Some(p) = p else { return false };
                    let now = Instant::now();
                    let jumped = p.pos_at(now).abs_diff(pos) > 1000;
                    (p.pos_ms, p.at) = (pos, now);
                    jumped
                });
            }
            In::Queue { number, songs } => {
                self.queue.send_replace((number, songs));
            }
            In::Ok(n) => settle(n, Answer::Done),
            In::No(Some(n), code) => settle(n, Answer::No(code)),
            In::Given(re, q) => settle(re, Answer::Queue(q)),
            In::Ask(a) => {
                let _ = asks.send((self.session.get(), a)).await;
            }
            In::Bad(n) => self.say(json!({ "t": "no", "n": n, "code": "bad" })).await,
            In::No(None, _) | In::Hello { .. } | In::Other => {}
        }
    }

    /// `queue` cut to what Aeri takes.
    pub fn portable(queue: Queue) -> Option<Queue> {
        queue.portable(BEFORE, AFTER)
    }
}
