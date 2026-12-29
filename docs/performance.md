# Performance

All measurements below are against simulated peers (`tests/common`) on one machine over loopback inside a private network namespace (`tests/isolated.sh`). Real-device LAN numbers (Wi-Fi latency, Android wakeups, real Aeri load) will be higher and are not reported here.

## How to run

```sh
scripts/benchmark.sh
```

Needs `unshare` and `ip` (for the isolated network namespace), plus `cargo` and `python3`. The script builds and runs `benches/bridge.rs` in release mode (`CARGO_BUILD_JOBS=2`, offline), prints a table against the project targets, and exits nonzero only if a measurement fails (missed targets are printed as `MISSED`).

Optional environment variables:

| Variable | Default | Purpose |
|---|---|---|
| `BENCH_MODE` | `full` | `full` runs every phase (~47 s after build); `profile` runs startup, idle memory, and single-round latencies |
| `BENCH_IDLE_SECS` | `20` | Idle CPU, wakeup, network, and disk I/O window |
| `BENCH_PLAY_SECS` | `15` | Playing + live-view CPU/wakeup window |
| `BENCH_SOAK_BATCHES` | `10` | Each batch: 10 live sessions, 100 commands, 10 round-trip moves |
| `KEEP_JSON` | unset | Save the raw JSON report to this path |

## Machine

- Date: 2026-12-29
- Commit: `4fe3faf` (`feat/bridge`)
- CPU: 12th Gen Intel(R) Core(TM) i7-1255U (10 cores / 12 threads)
- RAM: 15 GiB
- Kernel: `Linux arch-ale 7.2.14-arch1-1 x86_64`
- Toolchain: `rustc 1.101.0`, `cargo 1.101.0`
- Note: desktop in normal use; build and micro-latency spread reflect background load.

## Targets met and missed (Round 0 baseline)

| Metric | Measured | Target | Status |
|---|---|---|---|
| Binary size (default release) | 5.73 MiB (6,007,928 B) | info | INFO |
| Startup to socket (`n=5`) | 2.5 ms (2.5–2.6) | info | INFO |
| PSS unpaired | 3.86 MiB (thr=2, PD=408 KiB) | < 10 MiB | MET |
| PSS both connected & idle | 3.92 MiB (thr=2, PD=452 KiB) | < 10 MiB | MET |
| PSS playing + live view | 3.94 MiB (thr=2, PD=472 KiB) | < 25 MiB | MET |
| PSS after 10k queue | 4.88 MiB (thr=2, PD=1,384 KiB) | < 25 MiB | MET |
| PSS after soak (1,000 cmds / 100 moves / 100 live sessions) | 5.09 MiB (thr=2, 24 FDs) | < 25 MiB | MET |
| Idle CPU (20 s window) | 0.050% of a core (1 tick = 10 ms) | < 0.1% core | MET |
| Idle wakeups (20 s) | 17 vol ctxt switches (0.85/s), 0 nonvol | info | INFO |
| Idle net `lo` TX (20 s) | 1,573 B / 17 pkts | no needless | MISSED* |
| Idle net `lan0` TX (20 s) | 140 B / 2 pkts | no needless | MISSED* |
| Idle disk `write_bytes` (20 s) | 0 B (`wchar=88`) | 0 B | MET |
| Playing CPU (15 s window) | 0.000% of a core (0 ticks) | < 1.0% core | MET |
| Playing wakeups (15 s) | 16 vol ctxt switches (1.07/s), 0 nonvol | info | INFO |
| Playing net `lo` TX (15 s) | 3,423 B / 34 pkts | info | INFO |
| Reconnect Aeri (`n=3` fresh rigs) | 507.0 ms (504.8–507.2) | < 5,000 ms | MET |
| Reconnect Phone (`n=3` fresh rigs) | 1,251.9 ms (1,251.7–1,251.9) | < 5,000 ms | MET |
| Soak leak check | dFD = +0, dPSS = +856 KiB | no leaks | MET |

\*Idle network notes:
- `lo` carries both the required Aeri Link keepalive (`PING = 20 s` in `src/aeri/desk.rs`, required because Aeri drops a silent link after `SILENT = 45 s`) and mDNS traffic caused by the isolated test config setting `interfaces = ["lo"]`.
- `lan0` is a fresh dummy interface inside the namespace; 2 × 70 B packets occurred on it even with `interfaces = ["lo"]` (consistent with kernel IPv6/multicast traffic after bringing the interface up, not daemon traffic).
- During the soak, `large_queue(9050)` runs between `soak_warm` (4,360 KiB PSS) and `soak_after` (5,216 KiB PSS), so the +856 KiB delta mostly reflects retained allocator arena pages from serializing a 10,000-song queue rather than per-command growth. FDs stayed exact (`24 -> 24`, delta `0`).

### Latency detail (3 repeated rounds)

| Operation | Samples | p50 med | p95 med (min–max) | p99 med | Max | Target | Status |
|---|---|---|---|---|---|---|---|
| `status` over Unix socket | 3 × 300 | 0.026 ms | 0.044 ms (0.031–0.149) | 0.130 ms | 0.232 ms | p95 < 10 ms | MET |
| Button `next` to Aeri and back | 3 × 200 | 0.056 ms | 0.110 ms (0.036–0.133) | 0.273 ms | 0.535 ms | p95 < 150 ms LAN | MET |
| Button `next` to phone and back | 3 × 200 | 0.026 ms | 0.063 ms (0.039–0.070) | 0.165 ms | 0.242 ms | p95 < 150 ms LAN | MET |
| Move to phone (instant peers) | 3 × 30 | 0.553 ms | 0.919 ms (0.392–1.467) | 1.172 ms | 1.504 ms | < 2,000 ms | MET |
| Move to desktop (instant peers) | 3 × 30 | 0.188 ms | 0.277 ms (0.218–0.706) | 0.776 ms | 0.816 ms | < 2,000 ms | MET |

### Reconnect backoff note

In a diagnostic run that restarted the same peer back-to-back on one daemon, reconnect times followed the configured backoff schedules:
- Aeri (`AGAIN = [500 ms, 1 s, 3 s, 10 s, 30 s]`, reset only after `began.elapsed() > PING` in `src/aeri/desk.rs:314`): `507.4 ms -> 1,008.5 ms -> 3,006.4 ms`.
- Phone (`GAP = 250 ms` + `AGAIN = [1 s, 5 s, 15 s, 60 s]` in `src/prism/phone.rs`): `250.6 ms -> 5,252.9 ms -> > 8,000 ms`.

The benchmark table uses a fresh `Rig` per run to measure a single disconnect without triggering rapid-restart backoff.

## Release profile comparison

Each profile was built cleanly with `--config` into an isolated `CARGO_TARGET_DIR` and measured in `BENCH_MODE=profile`:

| Profile | Clean build | Binary size | PSS (both idle) | `status` p95 | `btn->desk` p95 | `btn->phone` p95 | `move->phone` p95 | `move->desk` p95 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `default` | 55.9 s | 5.73 MiB (6,007,928 B) | 4.01 MiB | 0.047 ms | 0.362 ms | 0.029 ms | 0.239 ms | 0.358 ms |
| `strip="symbols"` | 73.0 s | 4.14 MiB (4,340,224 B) | 3.96 MiB | 0.175 ms | 0.342 ms | 0.039 ms | 1.019 ms | 0.293 ms |
| `lto="thin"` + `strip` | 76.8 s | 4.22 MiB (4,425,368 B) | 4.01 MiB | 0.133 ms | 0.166 ms | 0.060 ms | 1.301 ms | 0.297 ms |
| `lto=true`, `codegen-units=1`, `strip` | 65.4 s | 3.28 MiB (3,443,096 B) | 3.33 MiB | 0.087 ms | 0.070 ms | 0.025 ms | 0.402 ms | 0.211 ms |
| `opt-level="s"`, `lto=true`, `codegen-units=1`, `strip` | 46.2 s | 2.47 MiB (2,585,416 B) | 2.60 MiB | 0.062 ms | 0.119 ms | 0.192 ms | 0.859 ms | 0.420 ms |
| `opt-level="z"`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip` | 35.5 s | 1.91 MiB (2,005,920 B) | 2.01 MiB | 0.132 ms | 0.144 ms | 0.106 ms | 1.297 ms | 0.357 ms |

Notes:
- Latency differences in the 0.03–1.30 ms range are within desktop scheduling noise; all profiles stay orders of magnitude under the targets.
- `opt-level="z"` + fat LTO + `codegen-units=1` + `panic="abort"` + `strip="symbols"` cuts binary size by 66.6%, cuts idle PSS in half (4.01 MiB -> 2.01 MiB), and builds faster than `default` on this machine.
- Build times fluctuated with background desktop load (`default` 55.9 s vs `strip` 73.0 s), so treat them as rough orders of magnitude.

### What `panic = "abort"` changes

The daemon runs on a single `tokio::task::LocalSet` inside a `current_thread` runtime with `spawn_local(...)` for all long-lived loops (`weigh`, `desk.run`, `phones.follow`, `answer_aeri`, `keep_aeri_told`, `keep_phone_told`, `discover`, `accept_*`) and per-connection tasks. None of the `JoinHandle`s are stored or inspected, and there is no `catch_unwind` in `src/`.

- With `panic = "unwind"` (default): a panic in a per-connection task kills only that task; a panic in a core loop leaves the process running silently in a broken state without systemd restarting it.
- With `panic = "abort"`: any panic in any task aborts the whole process immediately, skipping the `gone.notify_one()` mDNS goodbye and leaving the Unix socket file until the next `claim()` removes it. Under systemd this produces a clean restart instead of a half-dead daemon.

## Optimization rounds

### Round 0: baseline (`4fe3faf`)

Measured as above. Every latency, CPU, memory, reconnect, disk I/O, and leak target is already met with wide margin. Only the two idle network rows were flagged (explained above).

### Recommended changes (best gain for code cost)

1. **Release profile in `Cargo.toml` (highest ROI)**
   - Add `lto = true`, `codegen-units = 1`, `opt-level = "s"` or `"z"`, `strip = "symbols"`, and optionally `panic = "abort"`.
   - Measured gain: binary 5.73 MiB -> 1.91–2.47 MiB (57–67% smaller), idle PSS 4.01 MiB -> 2.01–2.60 MiB (35–50% lower), clean build 35.5–46.2 s.
   - Cost: 5–6 lines in `Cargo.toml`, zero code changes.

2. **Cache interface lookup in `Daemon::accept` (`src/daemon.rs:248-250`)**
   - Currently calls `if_addrs::get_if_addrs()` on every accepted connection when `interfaces` is non-empty.
   - Refreshing a cached list on `DaemonEvent::IpAdd` / `IpDel` (already monitored in `src/discovery.rs:194`) removes a netlink/interface scan per incoming connection during reconnect bursts.
   - Cost: ~15 lines; small runtime win under connection churn.

3. **Avoid double-cloning `coming` tracks in `Bridge::coming` / `Bridge::look` (`src/bridge.rs:537-561`)**
   - `coming()` allocates and clones up to `prism::COMING` `Track` structs on every `playing.changed()` / `queue.changed()` inside `hold()`, and `look()` immediately allocates a second `Vec<Track>` stripping the indices.
   - Returning or borrowing tracks directly for `LiveNow::of` removes redundant allocations on every playback update.
   - Cost: ~15 lines; reduces transient heap churn when playing or holding large queues.

### Not worth optimizing right now

- IPC/button/handoff latency (0.04 ms / 0.06–0.11 ms / 0.28–0.92 ms p95): already 2–3 orders of magnitude below targets.
- Replacing `serde_json`, `tokio`, or `mdns-sd`: idle CPU is 0.050% of a core (1 tick / 20 s) and playing CPU is 0.000% (0 ticks / 15 s).
- Removing the 20 s Aeri `ping`: required by Aeri Link (`SILENT = 45 s`).
- Reworking the single-threaded `LocalSet` runtime: already uses only 2 threads total.
