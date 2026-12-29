//! Desktop end of Aeri v0.5.1. Sources: src/airplay/pair.rs, src/aerilink.rs,
//! src/ui/aerilink.rs and src/ui/aerilink/place.rs at that tag.
use super::*;
use chacha20poly1305::{
    ChaCha20Poly1305, KeyInit,
    aead::{Aead, Payload},
};
use num_bigint::BigUint as Int;
use sha2::{Digest, Sha512};
use tokio::sync::mpsc;

const N_3072: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DD",
    "EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F",
    "83655D23DCA3AD961C62F356208552BB9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B",
    "E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF6955817183995497CEA956AE515D2261898FA0510",
    "15728E5A8AAAC42DAD33170D04507A33A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7",
    "ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864D87602733EC86A64521F2B18177B200C",
    "BBE117577A615D6C770988C0BAD946E208E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF",
);

fn hash(parts: &[&[u8]]) -> Vec<u8> {
    Sha512::digest(parts.concat()).to_vec()
}
fn number(b: &[u8]) -> Int {
    Int::from_bytes_be(b)
}
fn padded(n: &Int) -> Vec<u8> {
    let b = n.to_bytes_be();
    [vec![0; 384 - b.len()], b].concat()
}
fn derive(secret: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    hkdf::Hkdf::<Sha512>::new(Some(salt), secret).expand(info, &mut out).unwrap();
    out
}
fn field(m: &Value, k: &str) -> Result<Vec<u8>> {
    Ok(B64.decode(m[k].as_str().unwrap_or_default())?)
}

struct Blocks {
    cipher: ChaCha20Poly1305,
    counter: u64,
}
impl Blocks {
    fn iv(&mut self) -> [u8; 12] {
        let mut iv = [0; 12];
        iv[4..].copy_from_slice(&self.counter.to_le_bytes());
        self.counter += 1;
        iv
    }
    fn seal(&mut self, m: Value) -> Vec<u8> {
        let data = serde_json::to_vec(&m).unwrap();
        let mut raw = (data.len() as u32).to_be_bytes().to_vec();
        raw.extend(data);
        let mut bytes = vec![];
        for msg in raw.chunks(1024) {
            let aad = (msg.len() as u16).to_le_bytes();
            bytes.extend(aad);
            let iv = self.iv();
            bytes.extend(self.cipher.encrypt(&iv.into(), Payload { msg, aad: &aad }).unwrap());
        }
        bytes
    }
    async fn read(&mut self, reader: &mut tokio::net::tcp::OwnedReadHalf, plain: &mut Vec<u8>) -> Result<Value> {
        loop {
            if plain.len() >= 4 {
                let n = u32::from_be_bytes(plain[..4].try_into()?) as usize;
                ensure!((1..=1048576).contains(&n));
                if plain.len() >= n + 4 {
                    let m = serde_json::from_slice(&plain[4..n + 4])?;
                    plain.drain(..n + 4);
                    return Ok(m);
                }
            }
            let len = reader.read_u16_le().await?;
            ensure!((1..=1024).contains(&len));
            let mut block = vec![0; len as usize + 16];
            reader.read_exact(&mut block).await?;
            let iv = self.iv();
            let body = Payload { msg: &block, aad: &len.to_le_bytes() };
            plain.extend(self.cipher.decrypt(&iv.into(), body).map_err(|_| anyhow::anyhow!("invalid Aeri block"))?);
        }
    }
}

pub fn queue(playing: bool) -> Value {
    let ids = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc", "ddddddddddd"];
    let items: Vec<_> = [2, 0, 3, 1].map(|i| json!({"id":ids[i],"title":ids[i],"artists":[],"thumbs":[],"duration":180})).into();
    json!({"t":"give","items":items,"order":ids,"index":1,"pos":12345,"playing":playing,"repeat":"all"})
}

enum Output {
    Message(Value),
    Disconnect,
    Junk,
    Replay,
}
#[derive(Clone)]
pub struct Desktop {
    pub log: Trace,
    key: Arc<Mutex<Option<[u8; 32]>>>,
    out: Arc<Mutex<Option<mpsc::UnboundedSender<Output>>>>,
    queue: Arc<Mutex<Value>>,
    revision: Arc<AtomicU32>,
}

impl Desktop {
    pub fn listen(l: TcpListener, queue: Value) -> Self {
        let d = Self {
            log: Trace::default(),
            key: Arc::new(Mutex::new(Some(KEY))),
            out: Default::default(),
            queue: Arc::new(Mutex::new(queue)),
            revision: Arc::new(AtomicU32::new(1)),
        };
        let desk = d.clone();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let d = desk.clone();
                tokio::spawn(async move {
                    let _ = d.connection(s).await;
                });
            }
        });
        d
    }

    pub fn key(&self, key: Option<[u8; 32]>) {
        *self.key.lock().unwrap() = key;
    }
    pub fn queue(&self) -> Value {
        self.queue.lock().unwrap().clone()
    }
    pub fn playing(&self) -> bool {
        self.queue.lock().unwrap()["playing"] == true
    }
    pub fn set(&self, q: Value) {
        *self.queue.lock().unwrap() = q;
        self.revision.fetch_add(1, Ordering::Relaxed);
        self.send(self.state(0, false));
    }
    fn output(&self, out: Output) {
        self.out.lock().unwrap().as_ref().unwrap().send(out).unwrap();
    }
    pub fn send(&self, v: Value) {
        self.output(Output::Message(v));
    }
    pub fn restart(&self) {
        self.output(Output::Disconnect);
    }
    pub fn replay(&self) {
        self.output(Output::Replay);
    }
    pub fn watch(&self, on: bool) {
        self.send(json!({"t":"watch","on":on}));
    }
    pub fn moved(&self, n: u64) {
        self.send(json!({"t":"cmd","k":"pause","moved":true,"n":n}));
        self.watch(false);
    }
    fn state(&self, cmd: u64, loading: bool) -> Value {
        let q = self.queue.lock().unwrap();
        let i = q["index"].as_u64().unwrap_or(0) as usize;
        let count = q["items"].as_array().map_or(0, Vec::len);
        let track = if q["file"] == true { Value::Null } else { q["items"][i].clone() };
        json!({"t":"state","cmd":cmd,"track":track,"count":count,"index":i,"playing":q["playing"]==true,
            "loading":loading,"pos":q["pos"].as_u64().unwrap_or(0),"dur":180000,"volume":0.5,
            "queue":self.revision.load(Ordering::Relaxed),"repeat":q["repeat"].as_str().unwrap_or("off"),
            "shuffle":q["order"].is_array(),"liked":false,"disliked":false,"jam":null})
    }
    async fn pair(&self, s: &mut TcpStream, m: &Value, p: &Int, g: &Int) -> Result<()> {
        let salt = field(m, "salt")?;
        let b = number(&field(m, "B")?);
        ensure!(salt.len() == 16 && &b % p != Int::ZERO);
        let secret = number(&[0x11; 32]);
        let public = g.modpow(&secret, p);
        let k = number(&hash(&[&p.to_bytes_be(), &padded(g)]));
        let scramble = number(&hash(&[&padded(&public), &padded(&b)]));
        let x = number(&hash(&[&salt, &hash(&[format!("aeri-link:{CODE}").as_bytes()])]));
        let base = (p + &b - (k * g.modpow(&x, p)) % p) % p;
        let session = hash(&[&base.modpow(&(secret + scramble * x), p).to_bytes_be()]);
        let xor: Vec<u8> = hash(&[&p.to_bytes_be()]).into_iter().zip(hash(&[&[5]])).map(|(a, b)| a ^ b).collect();
        let a = public.to_bytes_be();
        let proof = hash(&[&xor, &hash(&[b"aeri-link"]), &salt, &a, &b.to_bytes_be(), &session]);
        let answer = json!({"t":"pair","v":1,"id":DESK,"name":"Desktop","A":B64.encode(&a),"M1":B64.encode(&proof)});
        frame(s, &serde_json::to_vec(&answer)?).await?;
        let m2: Value = serde_json::from_slice(&read_frame(s, 4096).await?)?;
        self.log.record(&m2);
        ensure!(m2["t"] == "pair" && field(&m2, "M2")? == hash(&[&a, &proof, &session]));
        self.key(Some(derive(&session, format!("{MOBILE}{DESK}").as_bytes(), b"aeri-link pair")));
        frame(s, br#"{"t":"pair","ok":true}"#).await
    }

    async fn connection(&self, mut s: TcpStream) -> Result<()> {
        s.set_nodelay(true)?;
        s.write_all(b"AERI\x01").await?;
        let mut greeting = [0; 5];
        s.read_exact(&mut greeting).await?;
        ensure!(&greeting == b"AERI\x01");
        let m: Value = serde_json::from_slice(&read_frame(&mut s, 4096).await?)?;
        self.log.record(&m);
        ensure!(m["v"] == 1 && m["id"] == MOBILE);
        let p = Int::parse_bytes(N_3072.as_bytes(), 16).unwrap();
        let g = Int::from(5u32);
        if m["t"] == "pair" {
            return self.pair(&mut s, &m, &p, &g).await;
        }
        ensure!(m["t"] == "open");
        let key = *self.key.lock().unwrap();
        let Some(key) = key else { return frame(&mut s, br#"{"t":"no","code":"unpaired"}"#).await };
        let r = number(&[0x66; 32]);
        let nonce = [0x44; 32];
        let e = padded(&g.modpow(&r, &p));
        let theirs = field(&m, "e")?;
        let peer = number(&theirs) % &p;
        ensure!(theirs.len() == 384 && peer > Int::from(1u32) && peer < &p - 1u32);
        let dh = padded(&peer.modpow(&r, &p));
        let salt = [field(&m, "n")?, nonce.to_vec()].concat();
        let mut ikm = key.to_vec();
        ikm.extend(dh);
        let blocks = |way: &[u8]| {
            let key = derive(&ikm, &salt, &[way, &theirs, &e].concat());
            Blocks { cipher: ChaCha20Poly1305::new(&key.into()), counter: 0 }
        };
        let mut read = blocks(b"aeri-link p2d");
        let mut write = blocks(b"aeri-link d2p");
        let answer = json!({"t":"open","v":1,"id":DESK,"n":B64.encode(nonce),"e":B64.encode(e)});
        frame(&mut s, &serde_json::to_vec(&answer)?).await?;
        let (mut rx, mut tx) = s.into_split();
        let hello = json!({"t":"hello","app":"desktop","ver":"0.5.1","name":"Desktop","now":0,
            "caps":["remote","play","speed","come","control","sound","hidden"]});
        tx.write_all(&write.seal(hello)).await?;
        let mut buf = vec![];
        let hello = read.read(&mut rx, &mut buf).await?;
        self.log.record(&hello);
        ensure!(hello["t"] == "hello" && hello["caps"].as_array().is_some_and(|caps| caps.contains(&json!("play"))));
        let (out, mut input) = mpsc::unbounded_channel();
        *self.out.lock().unwrap() = Some(out);
        self.send(self.state(0, false));
        let sending = async {
            let mut last = vec![];
            loop {
                match timeout(Duration::from_secs(20), input.recv()).await {
                    Ok(Some(Output::Message(m))) => last = write.seal(m),
                    Ok(Some(Output::Replay)) => {}
                    Ok(Some(Output::Junk)) => {
                        last = write.seal(json!({"t":"ping"}));
                        last[2] ^= 1;
                    }
                    Ok(_) => return Ok(()),
                    Err(_) => last = write.seal(json!({"t":"ping"})),
                }
                tx.write_all(&last).await?;
            }
        };
        let receiving = async {
            loop {
                let msg = read.read(&mut rx, &mut buf).await?;
                self.log.record(&msg);
                self.handle(msg).await?;
            }
        };
        tokio::select! {r=sending=>r,r=receiving=>r}
    }

    async fn handle(&self, m: Value) -> Result<()> {
        let t = m["t"].as_str().unwrap_or_default();
        let n = m["n"].as_u64().unwrap_or_default();
        let fault = self.log.step(t).await;
        match fault {
            Some(Fault::Drop) => anyhow::bail!("disconnect"),
            Some(Fault::Refuse) => {
                self.send(json!({"t":"no","n":n,"code":"jam"}));
                return Ok(());
            }
            Some(Fault::Junk) => {
                self.output(Output::Junk);
                return Ok(());
            }
            _ => (),
        }
        match t {
            "queue" | "take" => {
                let q = self.queue.lock().unwrap();
                let all = q["items"].as_array().map_or(&[][..], Vec::as_slice);
                let index = q["index"].as_u64().unwrap_or_default() as usize;
                let first = index.saturating_sub(50);
                let items = &all[first..all.len().min(index + 501)];
                if t == "queue" {
                    self.send(json!({"t":"queue","queue":self.revision.load(Ordering::Relaxed),"first":first,"items":items}));
                } else if items.is_empty() || q["file"] == true {
                    self.send(json!({"t":"no","n":n,"code":"empty"}));
                } else {
                    let mut give = json!({"t":"give","re":n,"items":items,"index":index-first,"pos":q["pos"],"playing":q["playing"],"repeat":q["repeat"]});
                    if !q["order"].is_null() {
                        give["order"] = q["order"].clone();
                    }
                    self.send(give);
                }
            }
            "give" if m["n"].is_number() => {
                ensure!(
                    m["items"].as_array().is_some_and(|a| a.len() <= 1000 && a.len() > m["index"].as_u64().unwrap_or(u64::MAX) as usize)
                );
                let mut waiting = m.clone();
                waiting["playing"] = json!(false);
                *self.queue.lock().unwrap() = waiting;
                self.revision.fetch_add(1, Ordering::Relaxed);
                if !matches!(fault, Some(Fault::LoseReply)) {
                    self.send(json!({"t":"ok","n":n}));
                }
                self.send(self.state(n, true));
                match self.log.step("start").await {
                    Some(Fault::Drop) => anyhow::bail!("before playback"),
                    Some(Fault::Refuse) => return Ok(()),
                    _ => {}
                }
                *self.queue.lock().unwrap() = m;
                self.send(self.state(n, false));
            }
            "cmd" => {
                if m["moved"] == true {
                    self.watch(true);
                    *self.queue.lock().unwrap() = Value::Null;
                } else {
                    let mut q = self.queue.lock().unwrap();
                    match m["k"].as_str() {
                        Some("pause") if q.is_object() => q["playing"] = json!(false),
                        Some("play") if q.is_object() => q["playing"] = json!(true),
                        Some("seek") if q.is_object() => q["pos"] = m["pos"].clone(),
                        _ => {}
                    }
                }
                if !matches!(fault, Some(Fault::LoseReply)) {
                    self.send(json!({"t":"ok","n":n}));
                }
                self.send(self.state(n, false));
            }
            _ => {}
        }
        Ok(())
    }
}
