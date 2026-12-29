//! Between the two: who asked for what, and the moves from one device to the other.
//!
//! Two rules hold everywhere here. The device giving its music up stops only once the other has
//! said that it's heard there, so anything that goes wrong leaves the music where it was. And
//! nothing is ever asked of a device because of what one was seen to do, only because someone
//! asked for it, so the two can't set each other off.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::{Mutex, MutexGuard, Notify, mpsc, oneshot, watch};
use tokio::task::spawn_local;
use tokio::time::{Instant, timeout};

use crate::aeri::desk::{Desk, Standing, Turn};
use crate::aeri::wire::{self as aeri, Ask};
use crate::model::{Command, No, Player, Queue, Side, Track};
use crate::prism::link::{Link, Phone};
use crate::prism::phone::{Phones, Playing};
use crate::prism::wire::{self as prism, LiveNow, Msg, Say};
use crate::util::defer;

/// How long a phone has to begin the music it asked for, before it counts as not coming.
const TAKING: Duration = Duration::from_secs(25);
/// Aeri gives up on having the music back after five seconds without the queue.
const TAKING_BACK: Duration = Duration::from_millis(4500);
/// The phone itself hangs up twenty seconds after it gave its queue.
const GIVING_BACK: Duration = Duration::from_secs(19);
/// How long a phone's watch is held when there's no news.
const HOLD: Duration = Duration::from_secs(25);
/// How long a queue given over the live view may be claimed.
const OFFER: Duration = Duration::from_secs(60);
/// A phone that watched within this time is told when something plays here again.
const LATELY: Duration = Duration::from_secs(12 * 3600);
const ALIVE: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_secs(10);
/// Aeri waits fifteen seconds for a phone that's gone, then takes its queue back, paused.
const PHONE_LOST: Duration = Duration::from_secs(20);
/// The commands remembered, for one that's asked again after its answer was lost.
const DONE: usize = 128;

/// A queue given to a phone over the live view, that it hasn't said it plays yet.
struct Offer {
    id: String,
    device: String,
    at: Instant,
    queue: Queue,
    /// Which of Aeri's queues it was.
    number: u64,
}

pub struct Bridge {
    pub desk: Rc<Desk>,
    pub phones: Rc<Phones>,
    /// Held while music moves: one move at a time.
    moving: Mutex<()>,
    /// Aeri is taking the music back, and says by this that it's heard there.
    taking: RefCell<Option<oneshot::Sender<Turn>>>,
    /// Aeri shows and controls the phone.
    pub shown: Cell<bool>,
    /// The last of Aeri's commands that's dealt with.
    handled: Cell<u64>,
    /// Aeri is to be told what the phone plays even if it's no news.
    poke: Notify,
    born: Instant,
    /// What the phones were last told that plays here, and its number.
    told: RefCell<(i64, Option<LiveNow>)>,
    /// The number of the newest watch: it ends the ones before it.
    watches: watch::Sender<u64>,
    held: Cell<u32>,
    lately: Cell<Option<Instant>>,
    /// The queue that Aeri was last asked for, and in which session.
    asked: Cell<Turn>,
    offer: RefCell<Option<Offer>>,
    done: RefCell<VecDeque<(String, watch::Receiver<Option<Say>>)>>,
}

impl Bridge {
    pub fn new(desk: Rc<Desk>, phones: Rc<Phones>) -> Rc<Self> {
        Rc::new(Self {
            desk,
            phones,
            moving: Mutex::default(),
            taking: RefCell::default(),
            shown: Cell::new(false),
            handled: Cell::new(0),
            poke: Notify::new(),
            born: Instant::now(),
            told: RefCell::default(),
            watches: watch::Sender::new(0),
            held: Cell::new(0),
            lately: Cell::new(None),
            asked: Cell::new((0, 0)),
            offer: RefCell::default(),
            done: RefCell::default(),
        })
    }

    // ---- moving the music ----

    /// Moves what plays on the other device to `to`.
    pub async fn transfer(&self, to: Side) -> Result<Queue, No> {
        match to {
            Side::Phone => self.to_phone().await,
            Side::Desktop => self.to_desk().await,
        }
    }

    /// Held for as long as the music is being moved. What was offered before that no longer counts.
    fn one_move(&self) -> Result<MutexGuard<'_, ()>, No> {
        let one = self.moving.try_lock().map_err(|_| No::Busy)?;
        self.offer.take();
        Ok(one)
    }

    async fn to_phone(&self) -> Result<Queue, No> {
        let _one = self.one_move()?;
        let queue = self.desk.take().await?;
        let queue = Phones::portable(queue).ok_or(No::StaysThere(Side::Desktop))?;
        self.phones.play(queue.clone()).await?;
        self.phones.expect(&queue);
        self.tell_aeri().await;
        self.stopped(Side::Desktop, self.desk.release(queue.playing).await).await?;
        Ok(queue)
    }

    async fn to_desk(&self) -> Result<Queue, No> {
        let _one = self.one_move()?;
        let (queue, held) = self.phones.pull().await?;
        let queue = Desk::portable(queue).ok_or(No::StaysThere(Side::Phone))?;
        self.desk.play(queue.clone()).await?;
        self.stopped(Side::Phone, self.phones.release(held).await).await?;
        Ok(queue)
    }

    /// The music is heard where it was to go, and `side` was told to stop. If it says it won't, the
    /// other one gives way, so that they don't both play. Not knowing is no reason to: it could
    /// leave both silent.
    async fn stopped(&self, side: Side, done: Result<(), No>) -> Result<(), No> {
        match done {
            Ok(()) | Err(No::NothingPlaying(_)) => Ok(()),
            Err(no @ No::Refused(..)) => {
                let other = match side {
                    // One without the live view won't say that it stopped.
                    Side::Desktop => self.phones.press(&Command::Pause).await.map(|()| self.phones.expect_quiet()),
                    Side::Phone => self.desk.stop().await,
                };
                if let Err(no) = other {
                    log::warn!("both may be playing: the {} couldn't be stopped again: {no}", side.other());
                }
                Err(no)
            }
            Err(no) => {
                log::warn!("the music moved, but the {side} may still be playing: {no}");
                Ok(())
            }
        }
    }

    /// Aeri wants the music back from the phone. It says itself when it's heard there.
    async fn give_back(&self, turn: Turn) {
        let given = async {
            let one = self.one_move()?;
            let (queue, held) = self.phones.pull().await?;
            let m = aeri::give_message("re", turn.1, queue).ok_or(No::StaysThere(Side::Phone))?;
            Ok((one, m, held))
        };
        let given = timeout(TAKING_BACK, given).await.unwrap_or(Err(No::Silent(Side::Phone)));
        let (_one, m, held) = match given {
            Ok(g) => g,
            Err(no) => {
                log::warn!("Aeri can't take the music back: {no}");
                return self.desk.answer(turn, Err(&no)).await;
            }
        };
        if !self.desk.is_in(turn.0) {
            return;
        }
        let (tx, rx) = oneshot::channel();
        *self.taking.borrow_mut() = Some(tx);
        self.desk.say_in(turn.0, m).await;
        match timeout(GIVING_BACK, rx).await {
            Ok(Ok(turn)) => {
                let done = self.stopped(Side::Phone, self.phones.release(held).await).await;
                match &done {
                    Ok(()) => log::info!("moved to the desktop"),
                    Err(no) => log::warn!("the music stays on the phone: {no}"),
                }
                self.dealt_with(turn, done).await;
            }
            // It didn't start, or never said: the phone plays on.
            _ => {
                self.taking.take();
                log::warn!("Aeri didn't start the music, so it stays on the phone");
            }
        }
    }

    // ---- what Aeri asks ----

    /// Answers Aeri for as long as the bridge runs.
    pub async fn answer_aeri(self: Rc<Self>, mut asks: mpsc::Receiver<(u64, Ask)>) {
        let (tx, rx) = mpsc::channel(32);
        spawn_local(self.clone().press_phone(rx));
        while let Some((session, ask)) = asks.recv().await {
            let me = self.clone();
            match ask {
                Ask::Come => {
                    spawn_local(async move {
                        match me.to_phone().await {
                            Ok(q) => log::info!("moved to the phone: {} songs", q.tracks.len()),
                            Err(no) => {
                                log::warn!("Aeri's music stays there: {no}");
                                me.desk.say_in(session, json!({ "t": "stay" })).await;
                            }
                        }
                    });
                }
                Ask::Take(n) => {
                    spawn_local(async move { me.give_back((session, n)).await });
                }
                Ask::Play(n, queue) => {
                    spawn_local(async move {
                        // A sign of life, as starting a song can take the phone a while.
                        me.poke.notify_one();
                        let done = me.play_on_phone(*queue).await;
                        if let Err(no) = &done {
                            log::warn!("the phone didn't play what Aeri asked: {no}");
                        }
                        me.dealt_with((session, n), done).await;
                    });
                }
                Ask::Moved(n) => {
                    let taking = self.taking.take();
                    if let Some(taking) = taking {
                        let _ = taking.send((session, n));
                    } else {
                        spawn_local(async move {
                            let done = me.phones.press(&Command::Pause).await;
                            me.dealt_with((session, n), done).await;
                        });
                    }
                }
                Ask::Command(n, c) => {
                    let _ = tx.send(((session, n), c)).await;
                }
                Ask::Queue => {
                    let playing = self.phones.playing.borrow().clone();
                    let songs: Vec<Track> = playing.iter().flat_map(|p| p.player.track.iter().chain(&p.coming)).cloned().collect();
                    let number = playing.map_or(0, |p| p.player.queue);
                    self.desk.say(aeri::queue_message(number, 0, &songs)).await;
                }
                Ask::Watch(on) => {
                    self.shown.set(on);
                    if !on {
                        // Without a word that it's heard, taking the music back has failed.
                        self.taking.take();
                    }
                    self.poke.notify_one();
                }
            }
        }
    }

    async fn play_on_phone(&self, queue: Queue) -> Result<(), No> {
        let _one = self.one_move()?;
        let queue = Phones::portable(queue).ok_or(No::StaysThere(Side::Desktop))?;
        self.phones.play(queue.clone()).await?;
        self.phones.expect(&queue);
        log::info!("Aeri had the phone play {} songs", queue.tracks.len());
        Ok(())
    }

    /// Aeri's buttons, one after another as they were pressed.
    async fn press_phone(self: Rc<Self>, mut asked: mpsc::Receiver<(Turn, Command)>) {
        while let Some(first) = asked.recv().await {
            let mut all = VecDeque::from([first]);
            while let Ok(more) = asked.try_recv() {
                all.push_back(more);
            }
            while let Some((turn, c)) = all.pop_front() {
                // Of a slider being dragged only the last place counts.
                let slides = matches!(c, Command::Seek(_) | Command::Volume(_));
                let stale = slides && all.front().is_some_and(|(_, next)| std::mem::discriminant(next) == std::mem::discriminant(&c));
                // Aeri hangs up on a phone that gives no sign of life for three seconds.
                let alive = async {
                    loop {
                        tokio::time::sleep(ALIVE).await;
                        self.poke.notify_one();
                    }
                };
                let press = async { if stale { Ok(()) } else { self.phones.press(&c).await } };
                let done = tokio::select! {
                    done = press => done,
                    never = alive => never,
                };
                if let Err(no) = &done {
                    log::info!("the phone didn't do what Aeri asked: {no}");
                }
                self.dealt_with(turn, done).await;
            }
        }
    }

    async fn dealt_with(&self, turn: Turn, done: Result<(), No>) {
        if turn.0 == self.desk.session.get() {
            self.handled.set(self.handled.get().max(turn.1));
        }
        self.desk.answer(turn, done.as_ref().copied()).await;
        // Aeri shows what it asked for until it hears how things really are.
        self.poke.notify_one();
    }

    /// Says what the phone plays, if Aeri may show it.
    async fn tell_aeri(&self) {
        if !*self.desk.control.borrow() {
            return;
        }
        let player = self.phones.playing.borrow().as_ref().map(|p| p.player.clone());
        let now = Instant::now();
        self.desk.say(aeri::state_message(&player.unwrap_or_else(|| Player::nothing(now)), self.handled.get(), now)).await;
    }

    /// Keeps Aeri told what the phone plays.
    pub async fn keep_aeri_told(self: Rc<Self>) {
        let mut playing = self.phones.playing.subscribe();
        let mut standing = self.desk.standing.subscribe();
        loop {
            let ticks = self.shown.get() && playing.borrow().as_ref().is_some_and(|p| p.player.playing);
            tokio::select! {
                r = playing.changed() => {
                    if r.is_err() {
                        return;
                    }
                    let gone = playing.borrow().is_none();
                    if gone && self.shown.get() && *self.desk.control.borrow() {
                        log::warn!("the phone is gone, so Aeri is left to take its queue back");
                        self.shown.set(false);
                        self.desk.hang_up(PHONE_LOST);
                        continue;
                    }
                    if !gone {
                        self.desk.come_back();
                    }
                }
                r = standing.changed() => {
                    if r.is_err() {
                        return;
                    }
                    if !matches!(*standing.borrow_and_update(), Standing::Here(_)) {
                        self.shown.set(false);
                        self.taking.take();
                        self.handled.set(0);
                        continue;
                    }
                }
                () = self.poke.notified() => {}
                () = tokio::time::sleep(TICK), if ticks => {
                    let pos = playing.borrow().as_ref().map(|p| p.player.pos_at(Instant::now()));
                    if let Some(pos) = pos {
                        self.desk.say(json!({ "t": "tick", "pos": pos })).await;
                    }
                    continue;
                }
            }
            self.tell_aeri().await;
        }
    }

    // ---- what the phone asks ----

    /// One request over the handoff link, from a phone that has proved itself.
    pub async fn answer_phone(&self, mut link: Link, phone: Phone) -> Option<()> {
        let deny = |reason: String| Msg::Denied { reason, unpaired: false };
        match link.hear(Duration::from_secs(20)).await? {
            Msg::Move { snapshot } => {
                let done = async {
                    let _one = self.one_move()?;
                    let queue = snapshot.queue().and_then(Desk::portable).ok_or(No::StaysThere(Side::Phone))?;
                    self.desk.play(queue).await
                };
                match done.await {
                    Ok(()) => {
                        if !link.stands().await || link.say(&Msg::Moved).await.is_none() {
                            // It gave up waiting, and plays on.
                            let _ = self.desk.press(&Command::Pause).await;
                            return None;
                        }
                        log::info!("moved to the desktop, from {}", phone.name);
                        link.hear(Duration::from_secs(2)).await;
                    }
                    Err(no) => {
                        log::warn!("{}'s music stays there: {no}", phone.name);
                        link.say(&deny(no.to_string())).await?;
                    }
                }
            }
            Msg::Pull => {
                let given = async {
                    let one = self.one_move()?;
                    let queue = Phones::portable(self.desk.take().await?);
                    queue.map(|q| (one, q)).ok_or(No::StaysThere(Side::Desktop))
                };
                let (_one, queue) = match given.await {
                    Ok(q) => q,
                    Err(no) => return link.say(&deny(no.to_string())).await,
                };
                link.say(&Msg::Snapshot { snapshot: queue.clone().into() }).await?;
                if link.hear(TAKING).await == Some(Msg::Moved) {
                    self.phones.expect(&queue);
                    self.tell_aeri().await;
                    match self.stopped(Side::Desktop, self.desk.release(queue.playing).await).await {
                        Ok(()) => log::info!("moved to {}", phone.name),
                        Err(no) => log::warn!("the music stays on the desktop: {no}"),
                    }
                }
            }
            // Only a pairing being tried out.
            Msg::Ok => {}
            _ => link.say(&deny("PrismBridge has nothing for this".to_owned())).await?,
        }
        Some(())
    }

    /// One question of the live view, from a phone that has proved itself.
    pub async fn answer_live(self: &Rc<Self>, phone: &Phone, ask: prism::Ask) -> Say {
        let numbered = (8..=40).contains(&ask.id.len()) && ask.id.bytes().all(|b| b.is_ascii_hexdigit());
        match ask.op.as_str() {
            "watch" => {
                if ask.since == 0 {
                    // It's there, and knows the live view: worth looking at in turn.
                    self.phones.kick();
                }
                self.hold(ask.since).await
            }
            "here" => {
                self.phones.kick();
                Say::default()
            }
            "do" | "taken" if numbered => self.once(phone, ask).await,
            "take" if numbered => match self.offer(phone, ask.id).await {
                Ok(snapshot) => Say { snapshot: Some(snapshot), ..Default::default() },
                Err(no) => {
                    log::warn!("{} can't have the music: {no}", phone.name);
                    Say::no(match no {
                        No::Busy => "busy",
                        No::StaysThere(_) => "stays",
                        No::NothingPlaying(_) | No::Offline(_) | No::NotPaired(_) => "gone",
                        _ => "failed",
                    })
                }
            },
            _ => Say::no("unknown"),
        }
    }

    async fn offer(&self, phone: &Phone, id: String) -> Result<prism::Snapshot, No> {
        let _one = self.one_move()?;
        let queue = Phones::portable(self.desk.take().await?).ok_or(No::StaysThere(Side::Desktop))?;
        let number = self.desk.playing.borrow().as_ref().map_or(0, |p| p.queue);
        *self.offer.borrow_mut() = Some(Offer { id, device: phone.device.clone(), at: Instant::now(), queue: queue.clone(), number });
        Ok(queue.into())
    }

    /// Does what's asked once, however often it's asked: an answer that got lost is given again.
    async fn once(self: &Rc<Self>, phone: &Phone, ask: prism::Ask) -> Say {
        let key = format!("{} {}", phone.device, ask.id);
        let before = self.done.borrow().iter().find(|(k, _)| *k == key).map(|(_, r)| r.clone());
        let mut answer = before.unwrap_or_else(|| {
            let (tx, rx) = watch::channel(None);
            let me = self.clone();
            let device = phone.device.clone();
            // On its own, so that it's done to its end whatever becomes of the connection.
            spawn_local(async move {
                let done = if ask.op == "taken" { me.taken(&device, &ask.id).await } else { me.press_desk(&ask).await };
                let _ = tx.send(Some(done.err().map_or_else(Say::default, Say::no)));
            });
            let mut done = self.done.borrow_mut();
            done.push_back((key, rx.clone()));
            if done.len() > DONE {
                done.pop_front();
            }
            rx
        });
        answer.wait_for(Option::is_some).await.ok().and_then(|s| s.clone()).unwrap_or_else(|| Say::no("failed"))
    }

    async fn taken(&self, device: &str, id: &str) -> Result<(), &'static str> {
        let offered = |o: &mut Offer| o.id == id && o.device == device && o.at.elapsed() < OFFER;
        let offer = self.offer.borrow_mut().take_if(offered).ok_or("gone")?;
        // Another queue was put on here since. A no makes the phone stop again, unlike "failed".
        let other = |p: &Player| p.queue != offer.number && p.track.as_ref().map(|t| &t.id) != offer.queue.current().map(|t| &t.id);
        if self.desk.playing.borrow().as_ref().is_some_and(other) {
            return Err("gone");
        }
        let was_playing = offer.queue.playing;
        // It always starts there, even what was paused here.
        self.phones.expect(&Queue { playing: true, ..offer.queue });
        self.tell_aeri().await;
        self.stopped(Side::Desktop, self.desk.release(was_playing).await).await.map_err(|no| {
            log::warn!("the music stays on the desktop: {no}");
            "stays"
        })?;
        log::info!("moved to the phone");
        Ok(())
    }

    async fn press_desk(&self, ask: &prism::Ask) -> Result<(), &'static str> {
        if self.desk.playing.borrow().as_ref().is_none_or(|p| p.track.is_none()) {
            return Err("gone");
        }
        let c = match ask.key.as_str() {
            "PLAY" => Command::Play,
            "PAUSE" => Command::Pause,
            "NEXT" => Command::Next,
            "PREVIOUS" => Command::Previous,
            "SEEK_TO" => Command::Seek(u64::try_from(ask.value).map_err(|_| "unknown")?.min(crate::model::MAX_MS)),
            "VOLUME" => Command::Volume((ask.value.clamp(0, 100) as f32) / 100.0),
            "PICK" => {
                let song = ask.song.as_ref().ok_or("gone")?;
                let coming = self.coming();
                let at = usize::try_from(ask.value).ok().filter(|i| coming.get(*i).is_some_and(|(_, t)| song.is(t)));
                let (index, t) = at.or_else(|| coming.iter().position(|(_, t)| song.is(t))).and_then(|i| coming.get(i)).ok_or("gone")?;
                Command::Jump { index: *index, id: t.id.clone() }
            }
            _ => return Err("unknown"),
        };
        self.desk.press(&c).await.map_err(|no| {
            log::info!("Aeri didn't do what the phone asked: {no}");
            if matches!(no, No::NothingPlaying(_) | No::Offline(_)) { "gone" } else { "failed" }
        })
    }

    /// The songs behind the one playing here, with their places in Aeri's queue.
    fn coming(&self) -> Vec<(usize, Track)> {
        let (number, songs) = &*self.desk.queue.borrow();
        let playing = self.desk.playing.borrow();
        let Some(p) = playing.as_ref().filter(|p| p.queue == *number) else { return Vec::new() };
        songs.iter().filter(|(i, _)| *i > p.index).take(prism::COMING).cloned().collect()
    }

    /// What plays here and its number, a new one if it's news to who was told last.
    fn look(&self, telling: bool) -> (i64, Option<LiveNow>) {
        let now = Instant::now();
        let coming: Vec<Track> = self.coming().into_iter().map(|(_, t)| t).collect();
        let at = now.duration_since(self.born).as_millis() as i64;
        let plays = self.desk.playing.borrow().as_ref().and_then(|p| LiveNow::of(p, &coming, now, at));
        let mut told = self.told.borrow_mut();
        let news = told.0 == 0
            || match (&plays, &told.1) {
                (Some(a), Some(b)) => a.is_news(b),
                (a, b) => a.is_some() != b.is_some(),
            };
        told.0 += i64::from(news);
        if news || telling {
            told.1 = plays.clone();
        }
        (told.0, plays)
    }

    /// Answers a watch: when there's something other than what `since` stands for, or in the end.
    async fn hold(&self, since: i64) -> Say {
        self.lately.set(Some(Instant::now()));
        self.watches.send_modify(|n| *n += 1);
        let mut newer = self.watches.subscribe();
        let (mut playing, mut queue) = (self.desk.playing.subscribe(), self.desk.queue.subscribe());
        self.held.set(self.held.get() + 1);
        // Also if the phone is unpaired meanwhile.
        let held = defer(|| self.held.set(self.held.get() - 1));
        let waited = timeout(HOLD, async {
            loop {
                self.want_queue().await;
                if self.look(false).0 != since {
                    return;
                }
                tokio::select! {
                    _ = playing.changed() => {}
                    _ = queue.changed() => {}
                    // Its session was dropped over there, and this one is what counts.
                    _ = newer.changed() => return,
                }
            }
        });
        let quiet = waited.await.is_err() || since == 0;
        drop(held);
        let (seq, now) = self.look(true);
        // Nothing plays: the phone may hang up, and is told when that changes.
        let idle = quiet && !now.as_ref().is_some_and(|n| n.playing);
        Say { seq, now, idle, ..Default::default() }
    }

    /// Asks Aeri for the queue that goes with what it plays, once for each.
    async fn want_queue(&self) {
        let number = self.desk.playing.borrow().as_ref().map_or(0, |p| p.queue);
        let now = (self.desk.session.get(), number);
        if number != self.desk.queue.borrow().0 && self.asked.replace(now) != now {
            self.desk.ask_queue().await;
        }
    }

    /// Tells a phone that looked lately when something plays here again.
    pub async fn keep_phone_told(self: Rc<Self>) {
        let mut playing = self.desk.playing.subscribe();
        let mut was = false;
        while playing.changed().await.is_ok() {
            let is = playing.borrow_and_update().as_ref().is_some_and(|p| p.playing);
            if is && !was && !self.phones.is_live() {
                self.phones.expect_quiet();
            }
            let lately = self.lately.get().is_some_and(|at| at.elapsed() < LATELY);
            // shortcut: only the phone in use is told, add the others if anybody follows from two at once.
            if is && !was && lately && self.held.get() == 0 && !self.phones.here().await {
                self.lately.set(None);
            }
            was = is;
        }
    }

    // ---- what the command line asks ----

    /// The device the listener means when none is named: where it plays, else where it last did.
    pub fn active(&self) -> Side {
        let desk = self.desk.playing.borrow();
        let phone = self.phones.playing.borrow();
        let phone = phone.as_ref().map(|p: &Playing| &p.player);
        let (here, there) = (|f: fn(&Player) -> bool| desk.as_ref().is_some_and(f), |f: fn(&Player) -> bool| phone.is_some_and(f));
        if here(|p| p.playing) {
            Side::Desktop
        } else if self.shown.get() || there(|p| p.playing) {
            Side::Phone
        } else if here(|p| p.track.is_some()) || !there(|p| p.track.is_some()) && self.desk.is_here() {
            Side::Desktop
        } else {
            Side::Phone
        }
    }

    pub async fn press(&self, on: Side, c: Command) -> Result<(), No> {
        let player = match on {
            Side::Desktop => self.desk.playing.borrow().clone(),
            Side::Phone => self.phones.playing.borrow().as_ref().map(|p| p.player.clone()),
        };
        // What's relative is worked out here if it can be, and there if it can't.
        let c = match (c, &player) {
            (Command::Toggle, Some(p)) => {
                if p.playing {
                    Command::Pause
                } else {
                    Command::Play
                }
            }
            (Command::SeekBy(by), Some(p)) => {
                let at = p.pos_at(Instant::now()).saturating_add_signed(by);
                Command::Seek(if p.dur_ms > 0 { at.min(p.dur_ms) } else { at })
            }
            (Command::VolumeBy(by), Some(Player { volume: Some(v), .. })) => Command::Volume((v + by).clamp(0.0, 1.0)),
            (c, _) => c,
        };
        match on {
            Side::Desktop => self.desk.press(&c).await,
            Side::Phone => self.phones.press(&c).await,
        }
    }
}
