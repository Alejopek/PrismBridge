//! Independent peers. Only the child process links the bridge's protocol code.
//! All keys and peer identities here are synthetic and deterministic.
#![allow(dead_code)] // Each integration test compiles its own subset of the harness.

pub mod aeri;
pub mod prism;

use std::collections::VecDeque;
use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};
use std::time::Duration;

use anyhow::{Result, ensure};
use base64::prelude::{BASE64_STANDARD as B64, Engine};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio::sync::{Notify, watch};
use tokio::time::timeout;

pub const DESK: &str = "fedcba9876543210";
pub const PHONE: &str = "test-phone";
pub const PC: &str = "test-computer";
pub const MOBILE: &str = "0123456789abcdef";
pub const KEY: [u8; 32] = [0x42; 32];
pub const CODE: u32 = 271828;
pub const WAIT: Duration = Duration::from_secs(8);

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        write!(s, "{b:02x}").unwrap();
        s
    })
}

pub async fn frame(socket: &mut TcpStream, data: &[u8]) -> Result<()> {
    let mut packet = (data.len() as u32).to_be_bytes().to_vec();
    packet.extend(data);
    socket.write_all(&packet).await?;
    Ok(())
}

pub async fn read_frame(socket: &mut TcpStream, limit: usize) -> Result<Vec<u8>> {
    let n = socket.read_u32().await? as usize;
    ensure!(n <= limit);
    let mut bytes = vec![0; n];
    socket.read_exact(&mut bytes).await?;
    Ok(bytes)
}

#[derive(Clone)]
pub enum Fault {
    Drop,
    Refuse,
    Junk,
    Never,
    HeaderOnly,
    Wait(Arc<Notify>),
    LoseReply,
    /// Says that it did, and didn't.
    Pretend,
}

#[derive(Default, Clone)]
pub struct Trace {
    messages: Arc<Mutex<Vec<Value>>>,
    changed: Arc<Notify>,
    faults: Arc<Mutex<VecDeque<(&'static str, Fault)>>>,
}

impl Trace {
    pub fn record(&self, value: &Value) {
        self.messages.lock().unwrap().push(value.clone());
        self.changed.notify_waiters();
    }
    pub fn inject(&self, step: &'static str, fault: Fault) {
        self.faults.lock().unwrap().push_back((step, fault));
    }
    pub fn hold(&self, step: &'static str) -> Arc<Notify> {
        let gate = Arc::new(Notify::new());
        self.inject(step, Fault::Wait(gate.clone()));
        gate
    }
    pub async fn step(&self, name: &str) -> Option<Fault> {
        let fault = {
            let mut faults = self.faults.lock().unwrap();
            faults.iter().position(|(k, _)| *k == name).map(|i| faults.remove(i).unwrap().1)
        };
        match fault {
            Some(Fault::Never) => std::future::pending().await,
            Some(Fault::Wait(gate)) => {
                gate.notified().await;
                None
            }
            f => f,
        }
    }
    pub fn all(&self) -> Vec<Value> {
        self.messages.lock().unwrap().clone()
    }
    pub fn count(&self, pred: impl Fn(&Value) -> bool) -> usize {
        self.messages.lock().unwrap().iter().filter(|m| pred(m)).count()
    }
    pub fn clear(&self) {
        self.messages.lock().unwrap().clear();
    }
    pub async fn wait(&self, pred: impl Fn(&Value) -> bool) -> Value {
        timeout(WAIT, async {
            loop {
                let changed = self.changed.notified();
                if let Some(m) = self.messages.lock().unwrap().iter().find(|v| pred(v)).cloned() {
                    return m;
                }
                changed.await;
            }
        })
        .await
        .unwrap_or_else(|_| {
            panic!("missing peer message, received {:?}", self.all().iter().map(|m| (&m["t"], &m["op"])).collect::<Vec<_>>())
        })
    }
}

#[derive(Clone, Copy)]
pub enum Pairing {
    None,
    Handoff,
    /// As `Handoff`, with nothing in the settings about where the phone is, only where it last was.
    Remembered,
    Live,
}

pub struct Rig {
    pub desk: aeri::Desktop,
    pub phone: prism::Phone,
    pub child: Child,
    root: PathBuf,
    pub handoff: u16,
    pub live: u16,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // As systemd stops it, so that coverage gets written too.
        let _ = Command::new("kill").arg(self.child.id().to_string()).status();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while matches!(self.child.try_wait(), Ok(None)) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub struct Ipc(BufReader<UnixStream>);
impl Ipc {
    pub async fn send(&mut self, value: Value) {
        self.0.write_all(format!("{value}\n").as_bytes()).await.unwrap();
    }
    pub async fn read(&mut self) -> Value {
        let mut line = String::new();
        timeout(Duration::from_secs(40), self.0.read_line(&mut line)).await.unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }
    pub async fn ask(&mut self, value: Value) -> Value {
        self.send(value).await;
        self.read().await
    }
}

pub fn binary(root: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_prismbridge"));
    cmd.env_clear()
        .env("HOME", root)
        .env("XDG_RUNTIME_DIR", root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join("data"))
        .env("XDG_DATA_HOME", root.join("data"))
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|to| ("LLVM_PROFILE_FILE", to)));
    cmd
}

impl Rig {
    pub async fn new(pairing: Pairing, desk_queue: Value, phone_queue: Value) -> Self {
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let root = std::env::temp_dir().join(format!("pb-{pid}-{serial}"));
        let i = pid.wrapping_mul(257).wrapping_add(serial);
        let ip = Ipv4Addr::new(127, 1 + (i >> 16) as u8 % 253, (i >> 8) as u8, i as u8);
        let bind = async |port| {
            TcpListener::bind((ip, port)).await.unwrap_or_else(|e| panic!("cannot bind {ip}:{port} ({e}), run tests/isolated.sh test"))
        };
        let desk = bind(26541).await;
        let handoff = bind(47321).await;
        let live = bind(47323).await;
        fs::create_dir(&root).unwrap();
        let cfg = root.join("config/prismbridge");
        let data = root.join("data/prismbridge");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&data).unwrap();
        let remembered = matches!(pairing, Pairing::Remembered);
        let fixed = if remembered { String::new() } else { format!("phone = \"{ip}\"") };
        let last = remembered.then(|| format!("{ip}:47321"));
        fs::write(
            cfg.join("config.toml"),
            format!(
                r#"name = "Test-{serial}"
no-keyring = true
interfaces = ["lo"]
aeri = "{ip}:26541"
{fixed}
log = "warn"
"#
            ),
        )
        .unwrap();
        let live_pair = matches!(pairing, Pairing::Live);
        let (aeri, phones) = match pairing {
            Pairing::None => (Value::Null, json!([])),
            _ => (
                json!({"id":DESK,"name":"Desktop","key":B64.encode(KEY)}),
                json!([{"device":PHONE,"name":"Phone","key":hex(&KEY),"live":live_pair,"last":last}]),
            ),
        };
        fs::write(data.join("pairings.json"), json!({"aeri_id":MOBILE,"prism_id":PC,"aeri":aeri,"phones":phones}).to_string()).unwrap();
        let desk = aeri::Desktop::listen(desk, desk_queue);
        let phone = prism::Phone::listen(ip, handoff, live, phone_queue);
        let child = binary(&root).arg("daemon").spawn().unwrap();
        let mut r = Self { desk, phone, child, root, handoff: 0, live: 0 };
        let status = timeout(WAIT, async {
            loop {
                if let Ok(s) = UnixStream::connect(r.root.join("prismbridge.sock")).await {
                    break Ipc(BufReader::new(s)).ask(json!({"do":"status"})).await;
                }
                assert!(r.child.try_wait().unwrap().is_none(), "daemon exited");
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        r.handoff = status["ports"]["handoff"].as_u64().unwrap() as u16;
        r.live = status["ports"]["live"].as_u64().unwrap() as u16;
        if !matches!(pairing, Pairing::None) {
            r.ready(live_pair).await;
        }
        r
    }

    pub async fn ipc(&self) -> Ipc {
        Ipc(BufReader::new(UnixStream::connect(self.root.join("prismbridge.sock")).await.unwrap()))
    }
    pub async fn ask(&self, request: Value) -> Value {
        self.ipc().await.ask(request).await
    }
    pub async fn status(&self, pred: impl Fn(&Value) -> bool) -> Value {
        let mut ipc = self.ipc().await;
        timeout(WAIT, async {
            loop {
                let state = ipc.ask(json!({"do":"status"})).await;
                if pred(&state) {
                    return state;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("daemon state never converged")
    }
    pub async fn ready(&self, live: bool) {
        let q = self.desk.queue();
        let has_track = !q.is_null() && q["file"] != true;
        self.status(|s| {
            s["aeri"]["state"] == "connected"
                && (!live || s["phone"]["connected"] == true)
                && (!has_track || s["aeri"]["playing"].is_object())
        })
        .await;
        self.desk.log.wait(|m| m["t"] == "hello").await;
    }
    pub async fn cli(&self, args: &[&str], input: &str) -> (bool, String) {
        let mut cmd = tokio::process::Command::from(binary(&self.root));
        let mut child =
            cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).await.unwrap();
        let out = timeout(Duration::from_secs(40), child.wait_with_output()).await.unwrap().unwrap();
        (out.status.success(), String::from_utf8(if out.status.success() { out.stdout } else { out.stderr }).unwrap())
    }
}
