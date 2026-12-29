//! The running bridge: its two ends, what listens for the phone, and the socket it's asked over.

use std::cell::{Cell, RefCell};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{Context, bail};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream, UnixListener};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::spawn_local;
use tokio::time::{Instant, sleep, timeout};

use crate::aeri::desk::{Desk, Standing};
use crate::aeri::link as aeri_link;
use crate::bridge::Bridge;
use crate::config::Config;
use crate::discovery::{Announced, Discovery, Found, Seen, addresses, is_local};
use crate::ipc::{self, Request, Wire};
use crate::model::{Command, Player, Repeat, Side};
use crate::prism::link::{self as prism_link, Caller, Codes, Me, Phone};
use crate::prism::phone::{PORT, Phones};
use crate::prism::sync;
use crate::prism::wire::Say;
use crate::store::{Keys, Store};

/// How long a code is shown for: time to find the page in Prism. Five wrong ones end it sooner.
const PAIRING: Duration = Duration::from_secs(600);
/// How many programs may ask the bridge something at once.
const ASKERS: usize = 32;

pub struct Daemon {
    config: Config,
    store: Store,
    /// Held while the pairings change, so that no change is lost in another's.
    saving: tokio::sync::Mutex<()>,
    bridge: Rc<Bridge>,
    found: watch::Sender<Found>,
    codes: Codes,
    /// A phone that just paired by this computer's code.
    joined: watch::Sender<Option<String>>,
    watchers: watch::Sender<usize>,
    ports: Announced,
}

/// Connections from outside: only so many, and only so many of them from one address.
struct Gate {
    places: RefCell<Vec<Rc<Place>>>,
    most: usize,
    each: usize,
}

struct Place {
    ip: IpAddr,
    proved: Cell<bool>,
    out: Notify,
}

struct Pass(Rc<Gate>, Rc<Place>);

impl Gate {
    fn new(most: usize, each: usize) -> Rc<Self> {
        Rc::new(Self { places: RefCell::default(), most, each })
    }

    /// A place for a caller. With none left, one that hasn't proved who it is has to go, or else
    /// a few that keep still would shut the phone out: the oldest from the address with the most.
    fn pass(self: &Rc<Self>, ip: IpAddr) -> Option<Pass> {
        if !is_local(ip) {
            return None;
        }
        let mut places = self.places.borrow_mut();
        let of = |ip| places.iter().filter(|p| p.ip == ip).count();
        let own = of(ip) >= self.each;
        if own || places.len() >= self.most {
            let may_go = places.iter().enumerate().rev().filter(|(_, p)| !p.proved.get() && (!own || p.ip == ip));
            let (at, _) = may_go.max_by_key(|(_, p)| of(p.ip))?;
            places.remove(at).out.notify_one();
        }
        let place = Rc::new(Place { ip, proved: Cell::new(false), out: Notify::new() });
        places.push(place.clone());
        Some(Pass(self.clone(), place))
    }
}

impl Pass {
    /// It's a paired phone, so its place is its own.
    fn proved(&self) {
        self.1.proved.set(true);
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        self.0.places.borrow_mut().retain(|p| !Rc::ptr_eq(p, &self.1));
    }
}

/// Listens on `port`, or on any that's free: whoever looks for the bridge is told which.
async fn listen(port: u16) -> anyhow::Result<TcpListener> {
    for port in [port, 0] {
        // Both kinds of address on one socket, or only the older where the newer is switched off.
        for ip in [IpAddr::V6(Ipv6Addr::UNSPECIFIED), IpAddr::V4(Ipv4Addr::UNSPECIFIED)] {
            if let Ok(l) = TcpListener::bind((ip, port)).await {
                return Ok(l);
            }
        }
    }
    bail!("no port to listen on")
}

pub async fn run(config: Config) -> anyhow::Result<()> {
    let socket = claim().await?;
    let store = Store::new(!config.no_keyring)?;
    let why = RefCell::new("the keyring hasn't answered, it may be locked".to_owned());
    let keys = async {
        loop {
            match store.load().await {
                Ok(k) => break k,
                Err(e) => {
                    // Going on with none would lose them.
                    log::error!("the pairings can't be read, trying again in ten seconds: {e:#}");
                    why.replace(format!("{e:#}"));
                    sleep(Duration::from_secs(10)).await;
                }
            }
        }
    };
    let keys = tokio::select! {
        k = keys => k,
        () = excuse(&socket, &why) => unreachable!(),
    };
    let (handoff, live) = (listen(PORT).await?, listen(sync::PORT).await?);
    let ports = Announced { handoff: handoff.local_addr()?.port(), sync: live.local_addr()?.port() };
    let found = watch::Sender::new(Found::default());
    let name = config.name();
    let me = Me { device: keys.prism_id, name: name.clone() };
    let desk = Rc::new(Desk::new(keys.aeri_id, name, keys.aeri, found.subscribe(), config.aeri));
    let phones = Rc::new(Phones::new(me, keys.phones, found.subscribe(), config.phone));
    let bridge = Bridge::new(desk.clone(), phones.clone());
    let d = Rc::new(Daemon {
        config,
        store,
        saving: Default::default(),
        bridge: bridge.clone(),
        found,
        codes: Codes::default(),
        joined: watch::Sender::new(None),
        watchers: watch::Sender::new(0),
        ports,
    });
    log::info!("PrismBridge {} is running", env!("CARGO_PKG_VERSION"));

    let (asks, asked) = mpsc::channel(32);
    let gone = Rc::new(Notify::new());
    spawn_local(d.clone().weigh());
    spawn_local(desk.run(asks));
    spawn_local(phones.follow());
    spawn_local(bridge.clone().answer_aeri(asked));
    spawn_local(bridge.clone().keep_aeri_told());
    spawn_local(bridge.keep_phone_told());
    spawn_local(d.clone().discover(gone.clone()));
    spawn_local(d.clone().accept_handoffs(handoff));
    spawn_local(d.clone().accept_live(live));
    spawn_local(d.clone().accept_askers(socket));

    let (mut term, mut int) = (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?);
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
    log::info!("stopping");
    gone.notify_one();
    // The phone forgets a bridge that says goodbye at once, and one that doesn't after an hour.
    let _ = timeout(Duration::from_secs(1), gone.notified()).await;
    let _ = std::fs::remove_file(ipc::path()?);
    Ok(())
}

/// The bridge's socket, unless another bridge has it.
async fn claim() -> anyhow::Result<UnixListener> {
    let path = ipc::path()?;
    if tokio::net::UnixStream::connect(&path).await.is_ok() {
        bail!("the bridge is already running");
    }
    // What a bridge that crashed left behind.
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).with_context(|| format!("can't open {}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

/// Tells who asks that there are no pairings to answer with yet, once that takes longer than usual.
async fn excuse(l: &UnixListener, why: &RefCell<String>) {
    sleep(Duration::from_secs(2)).await;
    loop {
        let Ok((s, _)) = l.accept().await else {
            sleep(Duration::from_secs(1)).await;
            continue;
        };
        let mut wire = Wire::new(s);
        if wire.is_ours() {
            let _ = timeout(Duration::from_secs(1), wire.hear::<Request>()).await;
            let no = anyhow::anyhow!("the pairings can't be read yet: {}", why.borrow());
            let _ = wire.say(&failure(&no)).await;
        }
    }
}

impl Daemon {
    /// Works out what's worth following from who's there to see it.
    async fn weigh(self: Rc<Self>) {
        let (desk, phones) = (&self.bridge.desk, &self.bridge.phones);
        let (mut paired, mut standing, mut watchers) = (phones.paired.subscribe(), desk.standing.subscribe(), self.watchers.subscribe());
        loop {
            let (live, name) =
                paired.borrow_and_update().first().map_or_else(|| (false, phones.me.name.clone()), |p| (p.live, p.name.clone()));
            let wanted = live && (matches!(*standing.borrow_and_update(), Standing::Here(_)) || *watchers.borrow_and_update() > 0);
            desk.control.send_if_modified(|c| std::mem::replace(c, live) != live);
            desk.name.send_if_modified(|n| {
                *n != name && {
                    *n = name;
                    true
                }
            });
            phones.wanted.send_if_modified(|w| std::mem::replace(w, wanted) != wanted);
            let changed = tokio::select! {
                r = paired.changed() => r,
                r = standing.changed() => r,
                r = watchers.changed() => r,
            };
            if changed.is_err() {
                return;
            }
        }
    }

    async fn discover(self: Rc<Self>, stop: Rc<Notify>) {
        let changed = Notify::new();
        let phones = &self.bridge.phones;
        let kicks = async {
            loop {
                changed.notified().await;
                phones.kick();
                self.bridge.desk.kick();
            }
        };
        let run = async {
            loop {
                let ports = Announced { ..self.ports };
                match Discovery::new(phones.me.clone(), self.config.interfaces.clone(), ports) {
                    Ok(d) => {
                        tokio::select! {
                            r = d.run(phones.paired.subscribe(), &self.found, &changed) => {
                                if let Err(e) = r {
                                    log::warn!("looking around on the network failed: {e}");
                                }
                            }
                            () = stop.notified() => {
                                d.stop().await;
                                stop.notify_one();
                                return;
                            }
                        }
                    }
                    Err(e) => log::warn!("can't look around on the network: {e}"),
                }
                sleep(Duration::from_secs(10)).await;
            }
        };
        tokio::select! {
            () = kicks => {}
            () = run => {}
        }
    }

    // ---- the phone, calling ----

    async fn accept(self: Rc<Self>, l: TcpListener, gate: Rc<Gate>, serve: impl AsyncFn(Rc<Self>, TcpStream, IpAddr, &Pass) + 'static) {
        let serve = Rc::new(serve);
        loop {
            let (s, from) = match l.accept().await {
                Ok(c) => c,
                Err(e) => {
                    // Out of files, most likely: it may pass.
                    log::warn!("can't take a connection: {e}");
                    sleep(Duration::from_secs(1)).await;
                    continue;
                }
            };
            let ip = from.ip().to_canonical();
            let here = s.local_addr().map(|a| a.ip().to_canonical());
            let used = || {
                self.config.interfaces.is_empty()
                    || here.is_ok_and(|ip| {
                        if_addrs::get_if_addrs()
                            .is_ok_and(|all| all.iter().any(|i| i.ip() == ip && self.config.interfaces.contains(&i.name)))
                    })
            };
            // Nobody to answer to: not a byte is read.
            let expected = !self.bridge.phones.paired.borrow().is_empty() || self.codes.shown.borrow().is_some();
            let Some(pass) = (expected && used()).then(|| gate.pass(ip)).flatten() else { continue };
            let (me, serve) = (self.clone(), serve.clone());
            spawn_local(async move {
                tokio::select! {
                    () = serve(me, s, ip, &pass) => {}
                    () = pass.1.out.notified() => {}
                }
            });
        }
    }

    async fn accept_handoffs(self: Rc<Self>, l: TcpListener) {
        self.accept(l, Gate::new(6, 3), async |d, s, ip, pass| {
            let phones = &d.bridge.phones;
            match prism_link::accept(s, &phones.me, |id| phones.find(id), &d.codes).await {
                Some(Caller::Known(link, phone)) => {
                    pass.proved();
                    phones.called(&phone, ip);
                    phones.kick();
                    tokio::select! {
                        biased;
                        () = d.unpaired(&phone) => {}
                        _ = d.bridge.answer_phone(*link, phone.clone()) => {}
                    }
                }
                Some(Caller::New(mut phone)) => {
                    phone.last = Some(SocketAddr::new(ip, PORT));
                    let name = phone.name.clone();
                    if let Err(e) = d.add_phone(phone).await {
                        log::error!("the pairing couldn't be saved: {e:#}");
                        return;
                    }
                    d.joined.send_replace(Some(name));
                }
                None => {}
            }
        })
        .await;
    }

    async fn accept_live(self: Rc<Self>, l: TcpListener) {
        self.accept(l, Gate::new(16, 4), async |d, s, ip, pass| {
            let phones = &d.bridge.phones;
            let known = |id: &str| phones.find(id);
            let live = async |phone: &Phone, ask| {
                // Only now that it has proved itself: anybody can say its name.
                pass.proved();
                phones.called(phone, ip);
                tokio::select! {
                    biased;
                    () = d.unpaired(phone) => Say::no("gone"),
                    say = d.bridge.answer_live(phone, ask) => say,
                }
            };
            sync::serve(s, &phones.me, known, live).await;
        })
        .await;
    }

    // ---- the pairings ----

    /// Once this pairing of `phone` is gone. Connections opened with it end there, too.
    async fn unpaired(&self, phone: &Phone) {
        let mut paired = self.bridge.phones.paired.subscribe();
        let _ = paired.wait_for(|all| all.iter().all(|p| p.device != phone.device || p.key != phone.key)).await;
    }

    /// Changes the pairings: first where they're kept, then here.
    async fn change(&self, change: impl FnOnce(&mut Keys)) -> anyhow::Result<&'static str> {
        let _one = self.saving.lock().await;
        let (desk, phones) = (&self.bridge.desk, &self.bridge.phones);
        let mut keys = Keys {
            aeri_id: desk.id.clone(),
            prism_id: phones.me.device.clone(),
            aeri: desk.paired.borrow().clone(),
            phones: phones.paired.borrow().clone(),
        };
        change(&mut keys);
        let saved = self.store.save(&keys).await?;
        let key = |p: &Option<aeri_link::Paired>| p.as_ref().map(|p| p.key.clone());
        desk.paired.send_if_modified(|p| {
            let news = key(p) != key(&keys.aeri);
            *p = keys.aeri;
            news
        });
        phones.paired.send_if_modified(|p| {
            *p != keys.phones && {
                *p = keys.phones;
                true
            }
        });
        Ok(saved)
    }

    async fn add_phone(&self, phone: Phone) -> anyhow::Result<()> {
        let name = phone.name.clone();
        let change = self.change(|k| {
            // The newest is the one to use.
            k.phones.retain(|p| p.device != phone.device);
            k.phones.insert(0, phone);
        });
        // Not in the log's arguments: those are only looked at if the level is on.
        let place = change.await?;
        log::info!("paired with {name}, its key is in {place}");
        Ok(())
    }

    async fn pair_aeri(&self, code: &str) -> anyhow::Result<Value> {
        let code: String = code.chars().filter(char::is_ascii_digit).collect();
        anyhow::ensure!(code.len() == 6, "Aeri's code has six digits");
        let desk = &self.bridge.desk;
        let mut places: Vec<SocketAddr> = self.config.aeri.into_iter().collect();
        if places.is_empty() {
            places.push(([127, 0, 0, 1], crate::aeri::wire::PORT).into());
            places.extend(self.found.borrow().aeri.values().flat_map(|s| s.at.clone()));
        }
        let known_as = desk.name.borrow().clone();
        let mut fail = aeri_link::Fail::Unreachable;
        for at in places {
            match aeri_link::pair(at, &desk.id, &known_as, &code).await {
                Ok(p) => {
                    let name = p.name.clone();
                    let place = self.change(|k| k.aeri = Some(p)).await?;
                    log::info!("paired with Aeri, its key is in {place}");
                    return Ok(json!({ "ok": true, "name": name }));
                }
                Err(f) => fail = f,
            }
            // Another place only if none answered here: a code has only so many tries.
            if fail != aeri_link::Fail::Unreachable {
                break;
            }
        }
        bail!(fail)
    }

    /// The phones on the network that aren't paired.
    fn strangers(&self) -> Vec<Seen> {
        let paired = self.bridge.phones.paired.borrow();
        self.found.borrow().handoff.values().filter(|s| paired.iter().all(|p| p.device != s.id)).cloned().collect()
    }

    /// Where the phone to pair with is: at `address`, or the only one there is.
    async fn unpaired_phone(&self, address: Option<&str>) -> anyhow::Result<Vec<SocketAddr>> {
        if let Some(a) = address {
            let at = a
                .parse::<SocketAddr>()
                .or_else(|_| a.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, PORT)))
                .with_context(|| format!("{a} is no IP address"))?;
            anyhow::ensure!(is_local(at.ip()), "{a} isn't on the local network");
            return Ok(vec![at]);
        }
        if let Some(ip) = self.config.phone {
            return Ok(vec![SocketAddr::new(ip, PORT)]);
        }
        let mut found = self.found.subscribe();
        let near = timeout(Duration::from_secs(10), found.wait_for(|f| !f.handoff.is_empty())).await;
        let all = near.ok().and_then(Result::ok).map(|f| f.handoff.values().cloned().collect::<Vec<_>>()).unwrap_or_default();
        // One that's paired already is only meant if there's no other.
        let new = self.strangers();
        match if new.is_empty() { &all[..] } else { &new[..] } {
            [] => bail!(
                "no phone was found. In Prism, open Settings › Speakers & TVs and switch on \"Available for handoff\", on the same Wi-Fi. If it's on, name its address: `prismbridge pair phone 192.168.1.20`"
            ),
            [one] => Ok(one.at.clone()),
            many => bail!(
                "there's more than one phone, so name one's address: {}",
                many.iter().map(|s| format!("{} ({})", s.name, s.at[0].ip())).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    /// Pairs with the phone's code: `wire` is told when to ask for it, and says it.
    async fn pair_phone(&self, wire: &mut Wire, address: Option<&str>) -> anyhow::Result<Value> {
        let at = self.unpaired_phone(address).await?;
        let code = async {
            wire.say(&json!({ "event": "code-wanted" })).await.ok()?;
            match wire.hear::<Request>().await.ok()?? {
                Request::Code { code } => {
                    code.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok().filter(|c| (100_000..1_000_000).contains(c))
                }
                _ => None,
            }
        };
        let phone = prism_link::pair(&at, &self.bridge.phones.me, code).await?;
        // Paired anew for this alone, it isn't for the live view any more: the phone has another key now.
        let name = phone.name.clone();
        self.add_phone(phone).await?;
        Ok(json!({ "ok": true, "name": name, "live": false }))
    }

    /// Pairs by this computer's code, which is shown to `wire` until a phone has typed it.
    async fn pair_live(&self, wire: &mut Wire) -> anyhow::Result<Value> {
        let host = addresses(&self.config.interfaces).first().copied().context("this computer has no address in a home network")?;
        let at = if self.ports.handoff == PORT { host.to_string() } else { format!("{host}:{}", self.ports.handoff) };
        anyhow::ensure!(self.codes.shown.borrow().is_none(), "another pairing is under way");
        let mut joined = self.joined.subscribe();
        joined.mark_unchanged();
        self.codes.open();
        struct Close<'a>(&'a Codes);
        impl Drop for Close<'_> {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let _close = Close(&self.codes);
        let mut codes = self.codes.shown.subscribe();
        codes.mark_changed();
        let until = Instant::now() + PAIRING;
        loop {
            tokio::select! {
                _ = joined.changed() => {
                    let name = joined.borrow().clone();
                    return Ok(json!({ "ok": true, "name": name, "live": self.bridge.phones.current().is_some_and(|p| p.live) }));
                }
                _ = codes.changed() => {
                    let code = *codes.borrow_and_update();
                    anyhow::ensure!(!self.codes.are_spent(), "five tries went wrong, so pairing was called off. If they weren't yours, somebody else on this network is trying");
                    // None while a phone tries one.
                    if let Some(code) = code {
                        wire.say(&json!({ "event": "code", "code": code.to_string(), "address": at })).await?;
                    }
                }
                () = wire.gone() => bail!("given up"),
                () = tokio::time::sleep_until(until) => bail!("no phone typed the code in time"),
            }
        }
    }

    async fn unpair(&self, what: &str) -> anyhow::Result<Value> {
        let phones = self.bridge.phones.paired.borrow().clone();
        if what.eq_ignore_ascii_case("aeri") {
            anyhow::ensure!(self.bridge.desk.paired.borrow().is_some(), "Aeri isn't paired");
            self.change(|k| k.aeri = None).await?;
            return Ok(json!({ "ok": true, "name": "Aeri" }));
        }
        let p = named(&phones, what)?;
        self.change(|k| k.phones.retain(|o| o.device != p.device)).await?;
        Ok(json!({ "ok": true, "name": p.name }))
    }

    async fn use_phone(&self, what: &str) -> anyhow::Result<Value> {
        let phones = self.bridge.phones.paired.borrow().clone();
        let p = named(&phones, what)?;
        self.change(|k| k.phones.sort_by_key(|o| o.device != p.device)).await?;
        Ok(json!({ "ok": true, "name": p.name }))
    }

    // ---- the command line and widgets, asking ----

    async fn accept_askers(self: Rc<Self>, l: UnixListener) {
        let asking = Rc::new(Cell::new(0));
        loop {
            let Ok((s, _)) = l.accept().await else {
                sleep(Duration::from_secs(1)).await;
                continue;
            };
            let mut wire = Wire::new(s);
            if !wire.is_ours() || asking.get() >= ASKERS {
                continue;
            }
            asking.set(asking.get() + 1);
            let (me, asking) = (self.clone(), asking.clone());
            spawn_local(async move {
                loop {
                    let request = match wire.hear::<Request>().await {
                        Ok(Some(r)) => r,
                        Ok(None) => break,
                        Err(e) => {
                            let _ = wire.say(&failure(&e)).await;
                            break;
                        }
                    };
                    let answer = me.answer(&mut wire, request).await.unwrap_or_else(|e| failure(&e));
                    if wire.say(&answer).await.is_err() {
                        break;
                    }
                }
                asking.set(asking.get() - 1);
            });
        }
    }

    async fn answer(&self, wire: &mut Wire, request: Request) -> anyhow::Result<Value> {
        let b = &self.bridge;
        match request {
            Request::Status => {
                let mut s = self.status();
                // A phone that isn't followed is asked, if it's there.
                if b.phones.current().is_some_and(|p| !p.live && b.phones.is_near(&p))
                    && let Ok(Ok(Some(n))) = timeout(Duration::from_secs(2), b.phones.now()).await
                {
                    s["phone"]["playing"] = json!({ "title": plain(&n.title), "artist": plain(&n.artist), "playing": n.playing, "position": n.position_ms, "duration": n.duration_ms, "volume": n.volume });
                    if n.playing && !b.desk.playing.borrow().as_ref().is_some_and(|p| p.playing) {
                        s["active"] = json!(Side::Phone);
                    }
                }
                Ok(s)
            }
            Request::Watch => {
                self.watchers.send_modify(|n| *n += 1);
                let r = self.keep_told(wire).await;
                self.watchers.send_modify(|n| *n -= 1);
                r.and_then(|()| bail!("over"))
            }
            Request::Transfer { to } => {
                let to = to.unwrap_or_else(|| b.active().other());
                let began = Instant::now();
                let q = b.transfer(to).await?;
                log::info!("moved to the {to} in {} ms", began.elapsed().as_millis());
                Ok(
                    json!({ "ok": true, "to": to, "songs": q.tracks.len(), "title": q.current().map(|t| plain(&t.title)), "playing": q.playing }),
                )
            }
            Request::Press { command, value, on } => {
                let on = on.unwrap_or_else(|| b.active());
                b.press(on, button(&command, value.as_deref())?).await?;
                Ok(json!({ "ok": true, "on": on }))
            }
            Request::PairAeri { code } => self.pair_aeri(&code).await,
            Request::PairPhone { live: true, .. } => self.pair_live(wire).await,
            Request::PairPhone { address, .. } => self.pair_phone(wire, address.as_deref()).await,
            Request::Unpair { what } => self.unpair(&what).await,
            Request::Use { phone } => self.use_phone(&phone).await,
            Request::Code { .. } => bail!("no code was asked for"),
        }
    }

    /// Says how things are now, and whenever that changes, until the other end hangs up.
    async fn keep_told(&self, wire: &mut Wire) -> anyhow::Result<()> {
        let (desk, phones) = (&self.bridge.desk, &self.bridge.phones);
        let (mut a, mut b, mut c, mut d) =
            (desk.playing.subscribe(), desk.standing.subscribe(), phones.playing.subscribe(), phones.paired.subscribe());
        let mut found = self.found.subscribe();
        let mut last = Value::Null;
        loop {
            let now = self.status();
            if now != last {
                wire.say(&now).await?;
                last = now;
            }
            tokio::select! {
                _ = a.changed() => {}
                _ = b.changed() => {}
                _ = c.changed() => {}
                _ = d.changed() => {}
                _ = found.changed() => {}
                () = wire.gone() => return Ok(()),
            }
            // What belongs together often comes one after the other.
            sleep(Duration::from_millis(50)).await;
        }
    }

    pub fn status(&self) -> Value {
        let (desk, phones) = (&self.bridge.desk, &self.bridge.phones);
        let (state, detail) = match &*desk.standing.borrow() {
            Standing::Unpaired => ("unpaired", None),
            Standing::Away(why) => ("away", Some(why.clone())),
            Standing::Here(version) => ("connected", Some(version.clone())),
        };
        let phone = phones.current().map(|p| {
            json!({
                "id": p.device,
                "name": p.name,
                "near": phones.is_near(&p),
                "live": p.live,
                "connected": phones.is_live(),
                "playing": phones.playing.borrow().as_ref().map(|n| shown(&n.player)),
            })
        });
        json!({
            "ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "active": self.bridge.active(),
            "aeri": { "state": state, "detail": detail, "shows_phone": self.bridge.shown.get(), "playing": desk.playing.borrow().as_ref().and_then(|p| p.track.is_some().then(|| shown(p))) },
            "phone": phone,
            "phones": phones.paired.borrow().iter().map(|p| json!({ "id": p.device, "name": p.name, "live": p.live, "near": phones.is_near(p) })).collect::<Vec<_>>(),
            "unpaired": self.strangers().iter().map(|s| json!({ "name": s.name, "address": s.at[0].ip() })).collect::<Vec<_>>(),
            "ports": { "handoff": self.ports.handoff, "live": self.ports.sync },
        })
    }
}

/// What a song says of itself, for a terminal.
fn plain(s: &str) -> String {
    crate::util::shown(s, 300)
}

/// A player for a widget. `position` was so when this was said.
fn shown(p: &Player) -> Value {
    let t = p.track.as_ref();
    json!({
        "id": t.map(|t| &t.id),
        "title": t.map(|t| plain(&t.title)),
        "artist": t.map(|t| plain(&t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "))),
        "album": t.and_then(|t| t.album.as_ref()).map(|a| plain(&a.name)),
        "art": t.and_then(|t| t.art.as_ref()),
        "playing": p.playing,
        "loading": p.loading,
        "position": p.pos_at(Instant::now()),
        "duration": p.dur_ms,
        "volume": p.volume.map(|v| (v * 100.0).round()),
        "repeat": p.repeat,
        "shuffle": p.shuffle,
    })
}

fn named(phones: &[Phone], what: &str) -> anyhow::Result<Phone> {
    let mut all = phones.iter().filter(|p| p.device == what || p.name.eq_ignore_ascii_case(what));
    match (all.next(), all.next()) {
        (Some(p), None) => Ok(p.clone()),
        (Some(_), Some(_)) => bail!("more than one phone is called {what}, so name it by its id (`prismbridge devices`)"),
        _ => bail!("no phone called {what} is paired"),
    }
}

fn failure(e: &anyhow::Error) -> Value {
    let code = e.downcast_ref::<crate::model::No>().map_or("failed", crate::model::No::code);
    json!({ "ok": false, "code": code, "error": format!("{e:#}") })
}

/// `seek` and `volume` take a place, or a step with its sign.
fn button(command: &str, value: Option<&str>) -> anyhow::Result<Command> {
    let step = value.is_some_and(|v| v.starts_with(['+', '-']));
    let number =
        || value.and_then(|v| v.parse::<f64>().ok()).filter(|n| n.is_finite()).with_context(|| format!("{command} needs a number"));
    Ok(match command {
        "play" => Command::Play,
        "pause" => Command::Pause,
        "toggle" => Command::Toggle,
        "next" => Command::Next,
        "previous" => Command::Previous,
        "seek" if step => Command::SeekBy((number()? * 1000.0) as i64),
        "seek" => Command::Seek((number()? * 1000.0) as u64),
        "volume" if step => Command::VolumeBy((number()? / 100.0) as f32),
        "volume" => Command::Volume((number()? / 100.0).clamp(0.0, 1.0) as f32),
        "shuffle" => Command::Shuffle,
        "repeat" => Command::Repeat(match value {
            Some("off") => Repeat::Off,
            Some("all") => Repeat::All,
            Some("one") => Repeat::One,
            _ => bail!("repeat is off, all or one"),
        }),
        _ => bail!("there is no button called {command}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_keeps_still_makes_way() {
        let gate = Gate::new(3, 2);
        let ip = |n| IpAddr::from([192, 168, 1, n]);
        let pass = |n| gate.pass(ip(n)).unwrap();
        let there = || gate.places.borrow().iter().map(|p| p.ip).collect::<Vec<_>>();
        let (first, second, phone) = (pass(1), pass(1), pass(2));
        phone.proved();
        // Full: who has the most places loses its oldest.
        let third = pass(3);
        assert_eq!(there(), [ip(1), ip(2), ip(3)]);
        assert!(!gate.places.borrow().iter().any(|p| Rc::ptr_eq(p, &first.1)));
        drop(first);
        assert_eq!(there().len(), 3, "a place that was given away isn't given back");
        // Who proved itself stays, and so nobody gets in when all have.
        second.proved();
        third.proved();
        assert!(gate.pass(ip(4)).is_none());
        drop(second);
        // One address has only its own to lose.
        let own = [pass(4), pass(4)];
        assert_eq!(there(), [ip(2), ip(3), ip(4)]);
        assert!(gate.pass([8, 8, 8, 8].into()).is_none(), "nobody from outside");
        drop((own, phone, third));
        assert!(there().is_empty());
    }

    #[test]
    fn steps_have_a_sign_and_places_dont() {
        assert_eq!(button("seek", Some("90")).unwrap(), Command::Seek(90_000));
        assert_eq!(button("seek", Some("-10")).unwrap(), Command::SeekBy(-10_000));
        assert_eq!(button("volume", Some("+5")).unwrap(), Command::VolumeBy(0.05));
        assert_eq!(button("volume", Some("250")).unwrap(), Command::Volume(1.0));
        for (c, v) in [("seek", None), ("seek", Some("nan")), ("repeat", Some("x")), ("dance", None)] {
            assert!(button(c, v).is_err());
        }
    }
}
