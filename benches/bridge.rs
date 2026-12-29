//! Performance measurements for the PrismBridge daemon against simulated peers.
//! Run in release mode inside `tests/isolated.sh`:
//!   tests/isolated.sh bench --bench bridge

#[path = "../tests/common/mod.rs"]
mod common;

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{Pairing, Rig};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::timeout;

const DEFAULT_IDLE_SECS: u64 = 20;
const DEFAULT_PLAY_SECS: u64 = 15;
const DEFAULT_SOAK_BATCHES: usize = 10;

#[derive(Debug, Clone, Copy, Default)]
struct Mem {
    pss_kib: u64,
    private_dirty_kib: u64,
    rss_kib: u64,
    threads: u64,
    fds: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct CpuIo {
    utime_ticks: u64,
    stime_ticks: u64,
    vol_ctxt: u64,
    nonvol_ctxt: u64,
    write_bytes: u64,
    wchar: u64,
    lo_rx_bytes: u64,
    lo_rx_pkts: u64,
    lo_tx_bytes: u64,
    lo_tx_pkts: u64,
    lan_tx_bytes: u64,
    lan_tx_pkts: u64,
}

#[derive(Debug, Clone, Copy)]
struct Stats {
    n: usize,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
}

impl Stats {
    fn from_micros(mut v: Vec<u128>) -> Self {
        v.sort_unstable();
        let n = v.len();
        let at = |q: f64| -> f64 {
            if n == 0 {
                return 0.0;
            }
            let idx = ((n as f64 - 1.0) * q).round() as usize;
            v[idx.min(n - 1)] as f64 / 1000.0
        };
        Self { n, p50_ms: at(0.50), p95_ms: at(0.95), p99_ms: at(0.99), max_ms: at(1.0) }
    }

    fn to_json(self) -> Value {
        json!({
            "n": self.n,
            "p50_ms": self.p50_ms,
            "p95_ms": self.p95_ms,
            "p99_ms": self.p99_ms,
            "max_ms": self.max_ms,
        })
    }
}

fn read_kib(content: &str, key: &str) -> u64 {
    content
        .lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn read_mem(pid: u32) -> Mem {
    let proc = format!("/proc/{pid}");
    let rollup = fs::read_to_string(format!("{proc}/smaps_rollup")).unwrap_or_default();
    let status = fs::read_to_string(format!("{proc}/status")).unwrap_or_default();
    let fds = fs::read_dir(format!("{proc}/fd")).map(|d| d.count()).unwrap_or(0);
    Mem {
        pss_kib: read_kib(&rollup, "Pss:"),
        private_dirty_kib: read_kib(&rollup, "Private_Dirty:"),
        rss_kib: read_kib(&status, "VmRSS:"),
        threads: read_kib(&status, "Threads:"),
        fds,
    }
}

fn mem_json(m: Mem) -> Value {
    json!({
        "pss_mib": m.pss_kib as f64 / 1024.0,
        "pss_kib": m.pss_kib,
        "private_dirty_kib": m.private_dirty_kib,
        "rss_kib": m.rss_kib,
        "threads": m.threads,
        "fds": m.fds,
    })
}

fn read_cpu_io(pid: u32) -> CpuIo {
    let proc = format!("/proc/{pid}");
    let stat = fs::read_to_string(format!("{proc}/stat")).unwrap_or_default();
    // Skip past "(comm)" because comm can contain spaces or parens.
    let (utime_ticks, stime_ticks) = stat
        .rfind(')')
        .map(|i| {
            let fields: Vec<&str> = stat[i + 2..].split_whitespace().collect();
            // After ") ", field 3 (state) is index 0; utime=14 -> index 11, stime=15 -> index 12.
            let u = fields.get(11).and_then(|s| s.parse().ok()).unwrap_or(0);
            let s = fields.get(12).and_then(|s| s.parse().ok()).unwrap_or(0);
            (u, s)
        })
        .unwrap_or((0, 0));
    let status = fs::read_to_string(format!("{proc}/status")).unwrap_or_default();
    let io = fs::read_to_string(format!("{proc}/io")).unwrap_or_default();
    let net = fs::read_to_string(format!("{proc}/net/dev")).unwrap_or_default();

    let parse_iface = |name: &str| -> (u64, u64, u64, u64) {
        net.lines()
            .find_map(|l| {
                let (ifname, rest) = l.split_once(':')?;
                if ifname.trim() != name {
                    return None;
                }
                let cols: Vec<u64> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
                Some((*cols.first()?, *cols.get(1)?, *cols.get(8)?, *cols.get(9)?))
            })
            .unwrap_or((0, 0, 0, 0))
    };

    let (lo_rx_bytes, lo_rx_pkts, lo_tx_bytes, lo_tx_pkts) = parse_iface("lo");
    let (_, _, lan_tx_bytes, lan_tx_pkts) = parse_iface("lan0");

    CpuIo {
        utime_ticks,
        stime_ticks,
        vol_ctxt: read_kib(&status, "voluntary_ctxt_switches:"),
        nonvol_ctxt: read_kib(&status, "nonvoluntary_ctxt_switches:"),
        write_bytes: read_kib(&io, "write_bytes:"),
        wchar: read_kib(&io, "wchar:"),
        lo_rx_bytes,
        lo_rx_pkts,
        lo_tx_bytes,
        lo_tx_pkts,
        lan_tx_bytes,
        lan_tx_pkts,
    }
}

fn delta_cpu_io(a: CpuIo, b: CpuIo, wall: Duration, clk_tck: f64) -> Value {
    let dt = wall.as_secs_f64();
    let ticks = b.utime_ticks.saturating_sub(a.utime_ticks) + b.stime_ticks.saturating_sub(a.stime_ticks);
    let cpu_secs = ticks as f64 / clk_tck;
    let cpu_pct = (cpu_secs / dt) * 100.0;
    let vol = b.vol_ctxt.saturating_sub(a.vol_ctxt);
    let nonvol = b.nonvol_ctxt.saturating_sub(a.nonvol_ctxt);
    json!({
        "window_s": dt,
        "cpu_ticks": ticks,
        "cpu_pct_core": cpu_pct,
        "vol_ctxt": vol,
        "vol_ctxt_per_s": vol as f64 / dt,
        "nonvol_ctxt": nonvol,
        "write_bytes": b.write_bytes.saturating_sub(a.write_bytes),
        "wchar": b.wchar.saturating_sub(a.wchar),
        "lo_rx_bytes": b.lo_rx_bytes.saturating_sub(a.lo_rx_bytes),
        "lo_rx_pkts": b.lo_rx_pkts.saturating_sub(a.lo_rx_pkts),
        "lo_tx_bytes": b.lo_tx_bytes.saturating_sub(a.lo_tx_bytes),
        "lo_tx_pkts": b.lo_tx_pkts.saturating_sub(a.lo_tx_pkts),
        "lan_tx_bytes": b.lan_tx_bytes.saturating_sub(a.lan_tx_bytes),
        "lan_tx_pkts": b.lan_tx_pkts.saturating_sub(a.lan_tx_pkts),
    })
}

fn env_u64(key: &str, default: u64) -> u64 {
    env::var(key).ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

fn spread_f64(vals: &[f64]) -> (f64, f64, f64) {
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let min = *s.first().unwrap_or(&0.0);
    let max = *s.last().unwrap_or(&0.0);
    let med = if s.is_empty() { 0.0 } else { s[s.len() / 2] };
    (min, med, max)
}

async fn bench_startup(runs: usize) -> Value {
    let bin = Path::new(env!("CARGO_BIN_EXE_prismbridge"));
    let mut ms = Vec::with_capacity(runs);
    for i in 0..runs {
        let root = env::temp_dir().join(format!("pb-start-{}-{i}", std::process::id()));
        let cfg = root.join("config/prismbridge");
        let data = root.join("data/prismbridge");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(cfg.join("config.toml"), "name = \"Bench\"\nno-keyring = true\ninterfaces = [\"lo\"]\nlog = \"warn\"\n").unwrap();
        fs::write(data.join("pairings.json"), r#"{"aeri_id":"0123456789abcdef","prism_id":"bench-pc","aeri":null,"phones":[]}"#).unwrap();

        let t0 = Instant::now();
        let mut child = Command::new(bin)
            .env_clear()
            .env("HOME", &root)
            .env("XDG_RUNTIME_DIR", &root)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_STATE_HOME", root.join("data"))
            .env("XDG_DATA_HOME", root.join("data"))
            .arg("daemon")
            .spawn()
            .unwrap();

        let sock = root.join("prismbridge.sock");
        timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(stream) = UnixStream::connect(&sock).await {
                    let mut br = BufReader::new(stream);
                    br.write_all(b"{\"do\":\"status\"}\n").await.unwrap();
                    let mut line = String::new();
                    br.read_line(&mut line).await.unwrap();
                    let v: Value = serde_json::from_str(&line).unwrap();
                    assert!(v["ok"] == true);
                    break;
                }
                assert!(child.try_wait().unwrap().is_none(), "daemon exited during startup");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();

        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_dir_all(&root);
    }
    let (min, med, max) = spread_f64(&ms);
    json!({
        "runs": runs,
        "samples_ms": ms,
        "min_ms": min,
        "median_ms": med,
        "max_ms": max,
    })
}

async fn bench_status_latency(r: &Rig, samples: usize) -> Stats {
    let mut ipc = r.ipc().await;
    // Warmup
    for _ in 0..10 {
        assert_eq!(ipc.ask(json!({"do":"status"})).await["ok"], true);
    }
    let mut times = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t0 = Instant::now();
        let res = ipc.ask(json!({"do":"status"})).await;
        let dt = t0.elapsed().as_micros();
        assert_eq!(res["ok"], true, "{res}");
        times.push(dt);
    }
    Stats::from_micros(times)
}

async fn bench_button_latency(r: &Rig, on: &str, samples: usize) -> Stats {
    let mut ipc = r.ipc().await;
    for _ in 0..5 {
        let res = ipc.ask(json!({"do":"press","on":on,"command":"next"})).await;
        assert_eq!(res["ok"], true, "{res}");
    }
    let mut times = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t0 = Instant::now();
        let res = ipc.ask(json!({"do":"press","on":on,"command":"next"})).await;
        let dt = t0.elapsed().as_micros();
        assert_eq!(res["ok"], true, "{res}");
        times.push(dt);
    }
    r.desk.log.clear();
    r.phone.log.clear();
    r.phone.effects.clear();
    Stats::from_micros(times)
}

async fn bench_move_latency(r: &Rig, to: &str, samples: usize) -> Stats {
    let mut ipc = r.ipc().await;
    let from = if to == "phone" { "desktop" } else { "phone" };
    // Ensure music starts on `from`.
    let _ = ipc.ask(json!({"do":"transfer","to":from})).await;
    let mut times = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t0 = Instant::now();
        let res = ipc.ask(json!({"do":"transfer","to":to})).await;
        let dt = t0.elapsed().as_micros();
        assert_eq!(res["ok"], true, "{res}");
        times.push(dt);
        // Move back without timing.
        let back = ipc.ask(json!({"do":"transfer","to":from})).await;
        assert_eq!(back["ok"], true, "{back}");
    }
    r.desk.log.clear();
    r.phone.log.clear();
    r.phone.effects.clear();
    Stats::from_micros(times)
}

async fn round_trip(ipc: &mut common::Ipc) {
    for to in ["phone", "desktop"] {
        let response = ipc.ask(json!({"do":"transfer","to":to})).await;
        assert_eq!(response["ok"], true, "{response}");
    }
}

async fn large_queue(r: &Rig, ipc: &mut common::Ipc, index: usize) {
    let items: Vec<_> =
        (0..10_000).map(|i| json!({"id":format!("{i:011}"),"title":"Test","artists":[],"thumbs":[],"duration":180})).collect();
    r.desk.set(json!({"t":"give","items":items,"index":index,"pos":12345,"playing":true,"repeat":"off"}));
    let id = format!("{index:011}");
    r.status(|s| s["aeri"]["playing"]["id"] == id).await;
    round_trip(ipc).await;
    r.desk.set(common::aeri::queue(true));
    r.status(|s| s["aeri"]["playing"]["id"] == "aaaaaaaaaaa").await;
}

async fn soak_batch(r: &Rig, ipc: &mut common::Ipc, n: usize) {
    for _ in 0..n {
        let mut session = r.phone.live(r.live).await.unwrap();
        assert!(session.ask(json!({"op":"here"})).await.unwrap()["no"].is_null());
        drop(session);
        for _ in 0..10 {
            let answer = ipc.ask(json!({"do":"press","command":"next","on":"desktop"})).await;
            assert_eq!(answer["ok"], true, "{answer}");
        }
    }
    for _ in 0..n / 2 {
        round_trip(ipc).await;
    }
    r.desk.log.clear();
    r.phone.log.clear();
    r.phone.effects.clear();
}

async fn bench_reconnect_aeri(runs: usize) -> Value {
    let mut ms = Vec::with_capacity(runs);
    for _ in 0..runs {
        let r = Rig::new(Pairing::Live, common::aeri::queue(true), Value::Null).await;
        let t0 = Instant::now();
        r.desk.restart();
        r.status(|s| s["aeri"]["state"] == "away").await;
        r.ready(true).await;
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (min, med, max) = spread_f64(&ms);
    json!({"runs": runs, "samples_ms": ms, "min_ms": min, "median_ms": med, "max_ms": max})
}

async fn bench_reconnect_phone(runs: usize) -> Value {
    let mut ms = Vec::with_capacity(runs);
    for _ in 0..runs {
        let r = Rig::new(Pairing::Live, Value::Null, common::prism::snapshot(true)).await;
        let t0 = Instant::now();
        r.phone.restart();
        let mut q = common::prism::snapshot(true);
        q["index"] = json!(1);
        r.phone.set(q);
        r.status(|s| s["phone"]["playing"]["id"] == "bbbbbbbbbbb" && s["phone"]["connected"] == true).await;
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (min, med, max) = spread_f64(&ms);
    json!({"runs": runs, "samples_ms": ms, "min_ms": min, "median_ms": med, "max_ms": max})
}

fn main() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mode = env::var("BENCH_MODE").unwrap_or_else(|_| "full".to_owned());
    let clk_tck = env_u64("BENCH_CLK_TCK", 100) as f64;
    let idle_secs = env_u64("BENCH_IDLE_SECS", DEFAULT_IDLE_SECS);
    let play_secs = env_u64("BENCH_PLAY_SECS", DEFAULT_PLAY_SECS);
    let soak_batches = env_u64("BENCH_SOAK_BATCHES", DEFAULT_SOAK_BATCHES as u64) as usize;
    let bin_bytes = fs::metadata(env!("CARGO_BIN_EXE_prismbridge")).map(|m| m.len()).unwrap_or(0);

    let report = rt.block_on(async {
        let startup = bench_startup(5).await;

        // 1. Memory: nothing paired
        let mem_unpaired = {
            let r = Rig::new(Pairing::None, Value::Null, Value::Null).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            read_mem(r.child.id())
        };

        if mode == "profile" {
            let r = Rig::new(Pairing::Live, common::aeri::queue(true), Value::Null).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            let mem_idle = read_mem(r.child.id());
            let status_lat = bench_status_latency(&r, 200).await;
            let desk_btn = bench_button_latency(&r, "desktop", 100).await;
            let move_to_phone = bench_move_latency(&r, "phone", 20).await;
            let move_to_desk = bench_move_latency(&r, "desktop", 20).await;
            drop(r);

            let r2 = Rig::new(Pairing::Live, Value::Null, common::prism::snapshot(true)).await;
            let phone_btn = bench_button_latency(&r2, "phone", 100).await;
            drop(r2);

            return json!({
                "mode": "profile",
                "binary_bytes": bin_bytes,
                "startup": startup,
                "memory": {
                    "unpaired": mem_json(mem_unpaired),
                    "both_idle": mem_json(mem_idle),
                },
                "latency": {
                    "status": status_lat.to_json(),
                    "button_desktop": desk_btn.to_json(),
                    "button_phone": phone_btn.to_json(),
                    "move_to_phone": move_to_phone.to_json(),
                    "move_to_desktop": move_to_desk.to_json(),
                },
            });
        }

        // 2. Full mode: both connected & idle
        let r = Rig::new(Pairing::Live, common::aeri::queue(false), Value::Null).await;
        let pid = r.child.id();
        tokio::time::sleep(Duration::from_secs(env_u64("BENCH_IDLE_AFTER", 1))).await;
        let mem_both_idle = read_mem(pid);

        // 3. Idle CPU, wakeups, network, disk I/O
        let idle_a = read_cpu_io(pid);
        let idle_t0 = Instant::now();
        tokio::time::sleep(Duration::from_secs(idle_secs)).await;
        let idle_wall = idle_t0.elapsed();
        let idle_b = read_cpu_io(pid);
        let idle_res = delta_cpu_io(idle_a, idle_b, idle_wall, clk_tck);

        // 4. Playing with live view (Aeri playing, phone watching via LiveLink)
        r.desk.set(common::aeri::queue(true));
        r.status(|s| s["aeri"]["playing"]["playing"] == true).await;
        let mut watch_conn = r.phone.live(r.live).await.unwrap();
        let view = watch_conn.ask(json!({"op":"watch"})).await.unwrap();
        let mem_playing = read_mem(pid);

        let play_a = read_cpu_io(pid);
        let play_t0 = Instant::now();
        // The phone asks again after each answer. Aeri says where it is every five seconds, here
        // every one, and always a little elsewhere, so that the phone has to be told each time.
        let watches = async {
            let mut since = view["seq"].clone();
            loop {
                since = watch_conn.ask(json!({"op":"watch","since":since})).await.unwrap()["seq"].clone();
            }
        };
        let plays = async {
            for n in 1..=play_secs {
                tokio::time::sleep_until((play_t0 + Duration::from_secs(n)).into()).await;
                r.desk.send(json!({"t":"tick","pos":n * 4000}));
            }
        };
        tokio::select! {
            () = watches => {}
            () = plays => {}
        }
        let play_wall = play_t0.elapsed();
        let play_b = read_cpu_io(pid);
        let play_res = delta_cpu_io(play_a, play_b, play_wall, clk_tck);
        drop(watch_conn);

        // 5. Latency (3 repeated rounds for spread)
        let mut status_rounds = Vec::new();
        let mut desk_btn_rounds = Vec::new();
        let mut phone_btn_rounds = Vec::new();
        let mut move_phone_rounds = Vec::new();
        let mut move_desk_rounds = Vec::new();

        for _ in 0..3 {
            status_rounds.push(bench_status_latency(&r, 300).await);
        }
        for _ in 0..3 {
            desk_btn_rounds.push(bench_button_latency(&r, "desktop", 200).await);
        }
        for _ in 0..3 {
            move_phone_rounds.push(bench_move_latency(&r, "phone", 30).await);
        }
        for _ in 0..3 {
            move_desk_rounds.push(bench_move_latency(&r, "desktop", 30).await);
        }

        // Switch music to phone for button->phone latency.
        let mut ipc = r.ipc().await;
        let _ = ipc.ask(json!({"do":"transfer","to":"phone"})).await;
        r.status(|s| s["phone"]["playing"].is_object()).await;
        for _ in 0..3 {
            phone_btn_rounds.push(bench_button_latency(&r, "phone", 200).await);
        }

        // 6. 10,000-song queue & soak
        eprintln!("[bench] 10k queue & soak ({soak_batches} batches)...");
        large_queue(&r, &mut ipc, 800).await;
        let mem_large_queue = read_mem(pid);
        r.desk.log.clear();
        r.phone.log.clear();
        soak_batch(&r, &mut ipc, 10).await;
        let mem_warm = read_mem(pid);
        for _ in 0..soak_batches {
            soak_batch(&r, &mut ipc, 10).await;
        }
        let mem_after_soak = read_mem(pid);
        large_queue(&r, &mut ipc, 9050).await;
        let mem_second_large_queue = read_mem(pid);

        // 7. Reconnect after peer restart (fresh Rig per run so rapid restarts don't trigger backoff)
        drop(ipc);
        drop(r);
        eprintln!("[bench] reconnect...");
        let reconn_aeri = bench_reconnect_aeri(3).await;
        let reconn_phone = bench_reconnect_phone(3).await;

        let summarize = |rounds: &[Stats]| {
            let p50s: Vec<f64> = rounds.iter().map(|s| s.p50_ms).collect();
            let p95s: Vec<f64> = rounds.iter().map(|s| s.p95_ms).collect();
            let p99s: Vec<f64> = rounds.iter().map(|s| s.p99_ms).collect();
            let maxs: Vec<f64> = rounds.iter().map(|s| s.max_ms).collect();
            let (p95_min, p95_med, p95_max) = spread_f64(&p95s);
            let (_, p50_med, _) = spread_f64(&p50s);
            let (_, p99_med, _) = spread_f64(&p99s);
            let (_, _, max_max) = spread_f64(&maxs);
            json!({
                "rounds": rounds.len(),
                "samples_per_round": rounds[0].n,
                "p50_med_ms": p50_med,
                "p95_min_ms": p95_min,
                "p95_med_ms": p95_med,
                "p95_max_ms": p95_max,
                "p99_med_ms": p99_med,
                "max_ms": max_max,
                "raw": rounds.iter().map(|s| s.to_json()).collect::<Vec<_>>(),
            })
        };

        json!({
            "mode": "full",
            "binary_bytes": bin_bytes,
            "startup": startup,
            "memory": {
                "unpaired": mem_json(mem_unpaired),
                "both_idle": mem_json(mem_both_idle),
                "playing_live": mem_json(mem_playing),
                "after_10k_queue": mem_json(mem_large_queue),
                "soak_warm": mem_json(mem_warm),
                "soak_after": mem_json(mem_after_soak),
                "after_second_10k_queue": mem_json(mem_second_large_queue),
            },
            "idle": idle_res,
            "playing": play_res,
            "latency": {
                "status": summarize(&status_rounds),
                "button_desktop": summarize(&desk_btn_rounds),
                "button_phone": summarize(&phone_btn_rounds),
                "move_to_phone": summarize(&move_phone_rounds),
                "move_to_desktop": summarize(&move_desk_rounds),
            },
            "reconnect": {
                "aeri": reconn_aeri,
                "phone": reconn_phone,
            },
            "soak": {
                "batches": soak_batches,
                "commands": soak_batches * 100,
                "moves": soak_batches * 10,
                "live_sessions": soak_batches * 10,
                "fd_delta": mem_after_soak.fds as isize - mem_warm.fds as isize,
                "pss_delta_kib": mem_after_soak.pss_kib as isize - mem_warm.pss_kib as isize,
                "rss_delta_kib": mem_after_soak.rss_kib as isize - mem_warm.rss_kib as isize,
            }
        })
    });

    let pretty = serde_json::to_string_pretty(&report).unwrap();
    if let Ok(path) = env::var("BENCH_JSON") {
        fs::write(&path, &pretty).unwrap();
    }
    println!("{pretty}");
}
