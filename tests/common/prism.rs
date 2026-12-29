//! Android peer from HandoffPeer.kt, HandoffProtocol.kt, LinkCrypto.kt,
//! SyncWire.kt, SyncRounds.kt, LiveWire.kt and LiveLink.kt.
use super::*;
use aes_gcm::{Aes256Gcm, KeyInit, aead::Aead};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use tokio::net::TcpSocket;
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

pub fn snapshot(playing: bool) -> Value {
    let songs = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc", "ddddddddddd"].map(|id| json!({"id":id,"title":id,"durationSec":180}));
    json!({"songs":songs,"index":0,"order":[2,0,3,1],"shuffle":true,"playing":playing,"repeat":2,"positionMs":12345})
}

fn unhex(text: &str) -> Result<Vec<u8>> {
    ensure!(text.is_ascii() && text.len().is_multiple_of(2));
    Ok((0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16)).collect::<Result<Vec<u8>, _>>()?)
}
fn mac(key: &[u8], body: &[u8]) -> String {
    let mut h = Hmac::<Sha256>::new_from_slice(key).unwrap();
    h.update(body);
    hex(&h.finalize().into_bytes())
}
fn hk<const N: usize>(shared: &[u8], salt: &[u8], info: String) -> [u8; N] {
    let mut out = [0; N];
    hkdf::Hkdf::<Sha256>::new(Some(salt), shared).expand(info.as_bytes(), &mut out).unwrap();
    out
}
fn text<'a>(m: &'a Value, k: &str) -> Result<&'a str> {
    m[k].as_str().ok_or_else(|| anyhow::anyhow!("missing {k}"))
}

struct Channel {
    key: Aes256Gcm,
    n: u64,
}
impl Channel {
    fn new(key: &[u8]) -> Self {
        Self { key: Aes256Gcm::new_from_slice(key).unwrap(), n: 0 }
    }
    fn iv(&mut self) -> [u8; 12] {
        let mut iv = [0; 12];
        iv[4..].copy_from_slice(&self.n.to_be_bytes());
        self.n += 1;
        iv
    }
    fn seal(&mut self, data: &[u8]) -> Vec<u8> {
        let iv = self.iv();
        self.key.encrypt(&iv.into(), data).unwrap()
    }
    fn open(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let iv = self.iv();
        self.key.decrypt(&iv.into(), data).map_err(|_| anyhow::anyhow!("invalid Prism frame"))
    }
}
fn channels(shared: &[u8], key: &[u8], t: &str, caller: bool) -> (Channel, Channel) {
    let bytes = hk::<64>(shared, key, format!("prism-session|{t}"));
    let (a, b) = (Channel::new(&bytes[..32]), Channel::new(&bytes[32..]));
    if caller { (a, b) } else { (b, a) }
}

pub struct Handoff {
    socket: BufReader<TcpStream>,
    keys: Option<(Channel, Channel)>,
    log: Trace,
}
impl Handoff {
    pub async fn read(&mut self) -> Result<Value> {
        let mut line = String::new();
        let n = timeout(Duration::from_secs(20), self.socket.read_line(&mut line)).await??;
        ensure!(n > 0);
        let bytes = if let Some((_, rx)) = &mut self.keys {
            ensure!(n <= 4194305);
            rx.open(&B64.decode(line.trim_end().strip_prefix("e:").ok_or_else(|| anyhow::anyhow!("unsealed line"))?)?)?
        } else {
            ensure!(n <= 16385);
            line.into_bytes()
        };
        let m = serde_json::from_slice(&bytes)?;
        self.log.record(&m);
        Ok(m)
    }
    pub async fn send(&mut self, m: Value) -> Result<()> {
        let line = if let Some((tx, _)) = &mut self.keys {
            format!("e:{}\n", B64.encode(tx.seal(&serde_json::to_vec(&m)?)))
        } else {
            format!("{m}\n")
        };
        self.socket.write_all(line.as_bytes()).await?;
        Ok(())
    }
    pub async fn request(&mut self, m: Value) -> Result<Value> {
        self.send(m).await?;
        self.read().await
    }
    async fn rounds(&mut self, caller: bool, code: u32, own: &[u8], other: &[u8]) -> Result<()> {
        for r in 0..20 {
            let bit = ((code >> r) & 1) as u8;
            let nonce = [0x30 + r; 16];
            let commit = |caller: bool, nonce: &[u8], first: &[u8], second: &[u8]| {
                let label: &[u8] = if caller { b"c|" } else { b"s|" };
                mac(nonce, &[label, first, second, &[bit]].concat())
            };
            let mine = json!({"t":"commit","c":commit(caller,&nonce,own,other)});
            let reveal = json!({"t":"reveal","n":hex(&nonce)});
            if caller {
                self.send(mine.clone()).await?;
            }
            let theirs = self.read().await?;
            ensure!(theirs["t"] == "commit");
            if caller {
                self.send(reveal.clone()).await?;
            } else {
                self.send(mine).await?;
            }
            let proof = self.read().await?;
            ensure!(proof["t"] == "reveal");
            let opened = unhex(text(&proof, "n")?)?;
            ensure!(opened.len() == 16 && theirs["c"] == commit(!caller, &opened, other, own));
            if !caller {
                self.send(reveal).await?;
            }
        }
        Ok(())
    }
}

pub struct Live {
    socket: TcpStream,
    tx: Channel,
    rx: Channel,
    caller: bool,
    log: Trace,
}
impl Live {
    pub fn encode(&mut self, m: Value, account: bool) -> Vec<u8> {
        let mut plain = vec![if self.caller { 1 } else { 2 }];
        if !account {
            plain.push(1);
        }
        serde_json::to_writer(&mut plain, &m).unwrap();
        self.tx.seal(&plain)
    }
    pub async fn raw(&mut self, data: &[u8]) -> Result<()> {
        frame(&mut self.socket, data).await
    }
    pub async fn send(&mut self, m: Value) -> Result<()> {
        let data = self.encode(m, false);
        self.raw(&data).await
    }
    pub async fn read(&mut self, account: bool) -> Result<Value> {
        let data = timeout(Duration::from_secs(32), read_frame(&mut self.socket, 12 * 1024 * 1024 + 17)).await??;
        let plain = self.rx.open(&data)?;
        ensure!(plain.first() == Some(&if self.caller { 2 } else { 1 }));
        let body = if account {
            &plain[1..]
        } else {
            ensure!(plain.get(1) == Some(&1));
            &plain[2..]
        };
        let m = serde_json::from_slice(body)?;
        self.log.record(&m);
        Ok(m)
    }
    pub async fn ask(&mut self, m: Value) -> Result<Value> {
        self.send(m).await?;
        self.read(false).await
    }
}

#[derive(Clone)]
pub struct Phone {
    ip: Ipv4Addr,
    pub log: Trace,
    pub effects: Trace,
    key: Arc<Mutex<Option<[u8; 32]>>>,
    serial: Arc<AtomicU32>,
    state: watch::Sender<(u64, Value)>,
    restart: watch::Sender<u64>,
    given: Arc<Mutex<Option<Value>>>,
    done: Arc<Mutex<VecDeque<(Value, Value)>>>,
}
impl Phone {
    pub fn listen(ip: Ipv4Addr, handoff: TcpListener, live: TcpListener, queue: Value) -> Self {
        let phone = Self {
            ip,
            log: Default::default(),
            effects: Default::default(),
            key: Arc::new(Mutex::new(Some(KEY))),
            serial: Arc::new(AtomicU32::new(1)),
            state: watch::Sender::new((1, queue)),
            restart: watch::Sender::new(0),
            given: Default::default(),
            done: Default::default(),
        };
        for (l, sync) in [(handoff, false), (live, true)] {
            let phone = phone.clone();
            tokio::spawn(async move {
                while let Ok((s, _)) = l.accept().await {
                    let p = phone.clone();
                    let mut stop = p.restart.subscribe();
                    tokio::spawn(async move {
                        tokio::select! {
                            _=stop.changed()=>{},
                            _=async { if sync {p.serve_live(s).await} else {p.serve_handoff(s).await} }=>{},
                        }
                    });
                }
            });
        }
        phone
    }
    pub fn key(&self, key: Option<[u8; 32]>) {
        *self.key.lock().unwrap() = key;
    }
    pub fn restart(&self) {
        self.restart.send_modify(|v| *v += 1);
    }
    pub fn playing(&self) -> bool {
        self.state.borrow().1["playing"] == true
    }
    pub fn queue(&self) -> Value {
        self.state.borrow().1.clone()
    }
    pub fn set(&self, q: Value) {
        self.state.send_modify(|(n, old)| {
            *n += 1;
            *old = q;
        });
    }
    pub fn play(&self, on: bool) {
        let mut q = self.queue();
        if q.is_object() {
            q["playing"] = json!(on);
            self.set(q);
        }
    }
    async fn dial(&self, port: u16) -> Result<TcpStream> {
        let sock = TcpSocket::new_v4()?;
        sock.bind((self.ip, 0).into())?;
        Ok(sock.connect((Ipv4Addr::LOCALHOST, port).into()).await?)
    }
    fn fresh(&self) -> ([u8; 32], [u8; 32], [u8; 16]) {
        let seq = self.serial.fetch_add(1, Ordering::Relaxed);
        let mut secret = [0x51; 32];
        secret[4..8].copy_from_slice(&seq.to_le_bytes());
        let mut nonce = [0x24; 16];
        nonce[..4].copy_from_slice(&seq.to_le_bytes());
        (secret, x25519(secret, X25519_BASEPOINT_BYTES), nonce)
    }
    pub async fn caller(&self, port: u16, code: Option<u32>) -> Result<Handoff> {
        self.handoff(self.dial(port).await?, true, code).await
    }
    async fn handoff(&self, s: TcpStream, caller: bool, code: Option<u32>) -> Result<Handoff> {
        s.set_nodelay(true)?;
        let mut h = Handoff { socket: BufReader::new(s), keys: None, log: self.log.clone() };
        let (secret, public, nonce) = self.fresh();
        let mut mine =
            json!({"t":"challenge","device":PHONE,"name":"Phone","key":hex(&public),"nonce":hex(&nonce),"kind":"phone","tv":false});
        if caller {
            mine["t"] = json!("hello");
            mine["version"] = json!(2);
            h.send(mine.clone()).await?;
        }
        let other = h.read().await?;
        ensure!(other["device"] == PC && other["kind"] == "computer" && other["tv"] != true);
        if !caller {
            ensure!(other["t"] == "hello" && other["version"] == 2);
            if matches!(self.log.step("hello").await, Some(Fault::Drop)) {
                anyhow::bail!("before challenge");
            }
            h.send(mine.clone()).await?;
        } else {
            ensure!(other["t"] == "challenge");
        }
        let peer: [u8; 32] = unhex(text(&other, "key")?)?.try_into().map_err(|_| anyhow::anyhow!("public key length"))?;
        let shared = x25519(secret, peer);
        ensure!(shared != [0; 32]);
        let (c, a) = if caller { (&mine, &other) } else { (&other, &mine) };
        let t = format!(
            "v2|{}|{}|{}|{}|{}|{}|00|k:{},{}",
            text(c, "device")?,
            text(a, "device")?,
            text(c, "key")?,
            text(a, "key")?,
            text(c, "nonce")?,
            text(a, "nonce")?,
            text(c, "kind")?,
            text(a, "kind")?
        );
        let mut first = if caller { Value::Null } else { h.read().await? };
        if caller && code.is_some() || first["t"] == "pair_request" {
            if caller {
                ensure!(h.request(json!({"t":"pair_request"})).await?["t"] == "enter_code");
            } else {
                h.send(json!({"t":"enter_code"})).await?;
            }
            if let Err(e) = h.rounds(caller, code.unwrap_or(CODE), &public, &peer).await {
                if !caller {
                    h.send(json!({"t":"denied","reason":"wrong code"})).await?;
                }
                return Err(e);
            }
            if caller {
                ensure!(h.read().await?["t"] == "paired");
            }
            self.key(Some(hk(&shared, b"prism-pair", format!("prism-pair|{t}"))));
            if !caller {
                h.send(json!({"t":"paired"})).await?;
                first = h.read().await?;
            }
        }
        let key = *self.key.lock().unwrap();
        let proof = |key: &[u8], side: &str| mac(key, format!("prism-auth|{side}|{t}").as_bytes());
        if caller {
            let key = key.unwrap();
            let back = h.request(json!({"t":"auth","mac":proof(&key,"c")})).await?;
            ensure!(back["t"] == "auth_ok" && back["mac"] == proof(&key, "s"));
        } else {
            if first["t"] != "auth" || !key.is_some_and(|k| first["mac"] == proof(&k, "c")) {
                h.send(json!({"t":"denied","reason":"unpaired","unpaired":true})).await?;
                anyhow::bail!("unpaired");
            }
            if matches!(self.log.step("auth").await, Some(Fault::Drop)) {
                anyhow::bail!("before auth_ok");
            }
            h.send(json!({"t":"auth_ok","mac":proof(&key.unwrap(),"s")})).await?;
        }
        h.keys = Some(channels(&shared, &key.unwrap(), &t, caller));
        Ok(h)
    }

    pub async fn live(&self, port: u16) -> Result<Live> {
        self.sync(self.dial(port).await?, true).await
    }
    async fn sync(&self, mut s: TcpStream, caller: bool) -> Result<Live> {
        s.set_nodelay(true)?;
        let (secret, public, nonce) = self.fresh();
        let hello = [b"PSYN\x01".as_slice(), &[PHONE.len() as u8], PHONE.as_bytes(), b"\x05phone", &public, &nonce].concat();
        if caller {
            frame(&mut s, &hello).await?;
        }
        let other = read_frame(&mut s, 512).await?;
        self.log.record(&json!({"t":"sync-hello","bytes":hex(&other)}));
        let prefix = [b"PSYN\x01".as_slice(), &[PC.len() as u8], PC.as_bytes(), b"\x08computer"].concat();
        ensure!(other.starts_with(&prefix) && other.len() == prefix.len() + 48);
        let key = (*self.key.lock().unwrap()).ok_or_else(|| anyhow::anyhow!("revoked"))?;
        if !caller {
            frame(&mut s, &hello).await?;
        }
        let (pk, random) = other[prefix.len()..].split_at(32);
        let shared = x25519(secret, pk.try_into()?);
        ensure!(shared != [0; 32]);
        let us = (PHONE, "phone", hex(&public), hex(&nonce));
        let them = (PC, "computer", hex(pk), hex(random));
        let (c, a) = if caller { (us, them) } else { (them, us) };
        let t = format!("prism-sync|v1|{}|{}|{}|{}|{}|{}|{}|{}", c.0, a.0, c.1, a.1, c.2, a.2, c.3, a.3);
        let proof = |side: &str| mac(&key, format!("prism-auth|{side}|{t}").as_bytes());
        if caller {
            frame(&mut s, proof("c").as_bytes()).await?;
        }
        let theirs = read_frame(&mut s, 512).await?;
        self.log.record(&json!({"t":"sync-proof","to":if caller { "caller" } else { "answerer" },"bytes":hex(&theirs)}));
        ensure!(theirs == proof(if caller { "s" } else { "c" }).as_bytes());
        if !caller {
            frame(&mut s, proof("s").as_bytes()).await?;
        }
        let (tx, rx) = channels(&shared, &key, &t, caller);
        let mut live = Live { socket: s, tx, rx, caller, log: self.log.clone() };
        if caller {
            let data = live.encode(json!({"op":"account","proof":"out"}), true);
            live.raw(&data).await?;
            ensure!(live.read(true).await?["proof"] == "out");
        } else {
            let m = live.read(true).await?;
            ensure!(m["op"] == "account" && m["proof"] == "out");
            let data = live.encode(json!({"proof":"out"}), true);
            live.raw(&data).await?;
        }
        Ok(live)
    }

    fn remote(&self, m: &Value) {
        self.effects.record(m);
        match m["key"].as_str() {
            Some("PLAY") => self.play(true),
            Some("PAUSE") => self.play(false),
            Some("TOGGLE") => self.play(!self.playing()),
            Some("SEEK_TO") => {
                let mut q = self.queue();
                q["positionMs"] = m["value"].clone();
                self.set(q);
            }
            _ => {}
        }
    }
    async fn serve_handoff(&self, s: TcpStream) -> Result<()> {
        let mut h = self.handoff(s, false, None).await?;
        let m = h.read().await?;
        let t = text(&m, "t")?;
        let fault = self.log.step(t).await;
        let denied = json!({"t":"denied","reason":"unavailable"});
        match fault {
            Some(Fault::Drop) => return Ok(()),
            Some(Fault::Junk) => {
                h.socket.write_all(b"e:broken\n").await?;
                return Ok(());
            }
            Some(Fault::Refuse) => return h.send(denied).await,
            _ => {}
        }
        let back = match t {
            "ok" => return Ok(()),
            "move" => {
                let q = &m["snapshot"];
                ensure!(
                    q["songs"].as_array().is_some_and(|a| a.len() <= 2000 && a.len() > q["index"].as_u64().unwrap_or(u64::MAX) as usize)
                );
                match self.log.step("start").await {
                    Some(Fault::Drop) => return Ok(()),
                    Some(Fault::Refuse) => return h.send(denied).await,
                    _ => {}
                }
                self.set(q.clone());
                json!({"t":"moved"})
            }
            "pull" => {
                let q = self.queue();
                if q.is_null() || q["file"] == true {
                    return h.send(denied).await;
                }
                h.send(json!({"t":"snapshot","snapshot":q})).await?;
                if matches!(self.log.step("snapshot").await, Some(Fault::Drop)) {
                    return Ok(());
                }
                if h.read().await?["t"] == "moved" {
                    self.play(false);
                }
                return Ok(());
            }
            "remote" => {
                self.remote(&m);
                json!({"t":"ok"})
            }
            "now" => {
                let now = self.now();
                json!({"t":"now_is","now":now.map(|n|json!({"title":n["song"]["title"],"artist":"","playing":n["playing"],"positionMs":n["positionMs"],"durationMs":180000}))})
            }
            _ => denied,
        };
        if !matches!(fault, Some(Fault::LoseReply)) {
            h.send(back).await?;
        }
        Ok(())
    }

    fn now(&self) -> Option<Value> {
        let state = self.state.borrow();
        let q = &state.1;
        let i = q["index"].as_u64()? as usize;
        let song = |s: &Value| json!({"id":s["id"],"title":s["title"]});
        let songs = q["songs"].as_array()?;
        let order = if q["shuffle"] == true {
            q["order"].as_array()?.iter().map(|v| v.as_u64().unwrap() as usize).collect()
        } else {
            (0..songs.len()).collect::<Vec<_>>()
        };
        let coming: Vec<_> = order.into_iter().skip_while(|j| *j != i).skip(1).take(20).map(|j| song(&songs[j])).collect();
        Some(
            json!({"song":song(&songs[i]),"playing":q["playing"],"positionMs":q["positionMs"],"durationMs":180000,"at":100,"volume":56,"coming":coming}),
        )
    }

    async fn serve_live(&self, s: TcpStream) -> Result<()> {
        let mut live = self.sync(s, false).await?;
        loop {
            let m = live.read(false).await?;
            let op = text(&m, "op")?;
            let fault = self.log.step(op).await;
            match fault {
                Some(Fault::Drop) => return Ok(()),
                Some(Fault::HeaderOnly) => {
                    live.socket.write_u32(32).await?;
                    return std::future::pending().await;
                }
                Some(Fault::Junk) => return live.raw(&[0; 20]).await,
                Some(Fault::Refuse) => {
                    live.send(json!({"no":"busy"})).await?;
                    continue;
                }
                _ => {}
            }
            let back = match op {
                "watch" => {
                    let mut state = self.state.subscribe();
                    let since = m["since"].as_u64().unwrap_or_default();
                    // At once to a watch that has just begun, as Prism's LiveLink.hold does.
                    let quiet = since == 0 || timeout(Duration::from_secs(25), state.wait_for(|(n, _)| *n != since)).await.is_err();
                    json!({"seq":state.borrow().0,"now":self.now(),"idle":quiet && !self.playing()})
                }
                "here" => json!({}),
                "take" => {
                    let q = self.queue();
                    if q.is_null() {
                        json!({"no":"gone"})
                    } else if q["file"] == true {
                        json!({"no":"stays"})
                    } else {
                        *self.given.lock().unwrap() = Some(m["id"].clone());
                        json!({"snapshot":q})
                    }
                }
                "taken" | "do" => {
                    let id = text(&m, "id")?;
                    ensure!((8..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
                    let mut done = self.done.lock().unwrap();
                    if let Some((_, answer)) = done.iter().find(|(i, _)| *i == m["id"]) {
                        answer.clone()
                    } else {
                        let answer = if op == "taken" {
                            let mut given = self.given.lock().unwrap();
                            if given.as_ref() == Some(&m["id"]) {
                                *given = None;
                                self.effects.record(&m);
                                self.play(false);
                                json!({})
                            } else {
                                json!({"no":"gone"})
                            }
                        } else if self.queue().is_null() {
                            json!({"no":"gone"})
                        } else {
                            if !matches!(fault, Some(Fault::Pretend)) {
                                self.remote(&m);
                            }
                            json!({})
                        };
                        done.push_back((m["id"].clone(), answer.clone()));
                        if done.len() > 128 {
                            done.pop_front();
                        }
                        answer
                    }
                }
                _ => json!({"no":"unknown"}),
            };
            if matches!(fault, Some(Fault::LoseReply)) {
                return Ok(());
            }
            live.send(back).await?;
        }
    }
}
