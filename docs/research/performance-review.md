# Performance review (commit 2435d29)

Reviewed in a separate clone at commit `2435d29` on 2026-12-29, inside `tests/isolated.sh` with `CARGO_BUILD_JOBS=3` and `flock /tmp/prismbridge-cargo.lock`. All peers are the simulated ones in `tests/common/` over loopback. No code, `Cargo.toml`, or service files were modified.

## 1. Benchmark runs vs `docs/performance.md`

Two full runs of `scripts/benchmark.sh` (default settings: `BENCH_MODE=full`, `BENCH_IDLE_SECS=20`, `BENCH_PLAY_SECS=15`, `BENCH_SOAK_BATCHES=10`):

| Metric | `docs/performance.md` | Run 1 | Run 2 |
| --- | --- | --- | --- |
| Binary size | 2.10 MiB | 2.10 MiB (2,206,232 B) | 2.10 MiB (2,206,232 B) |
| Startup to socket (n=5) | 2.4 ms | 2.6 ms (2.5–2.7) | 2.6 ms (2.5–3.2) |
| PSS unpaired | 2.19 MiB | 2.19 MiB (thr=2, pd=2228 KiB) | 2.28 MiB (thr=2, pd=2316 KiB) |
| PSS both connected & idle | 2.33 MiB | 2.28 MiB (thr=2, pd=2324 KiB) | 2.27 MiB (thr=2, pd=2312 KiB) |
| PSS playing + live view | 2.33 MiB | 2.29 MiB (thr=2, pd=2336 KiB) | 2.28 MiB (thr=2, pd=2324 KiB) |
| PSS after 10k queue | 3.21 MiB | 3.18 MiB (thr=2, pd=3240 KiB) | 3.16 MiB (thr=2, pd=3220 KiB) |
| PSS after soak | 3.21 MiB | 2.60 MiB (thr=2, fds=24) | 2.58 MiB (thr=2, fds=24) |
| PSS after second 10k queue | (not in table) | 3.19 MiB | 3.16 MiB |
| Idle CPU (20 s) | 0.05% (1 tick) | 0.050% (1 tick) | 0.000% (0 ticks) |
| Idle wakeups (20 s) | (not in table) | 19 (0.95/s) | 17 (0.85/s) |
| Idle net `lo` TX (20 s) | (not in table) | 1,573 B / 17 pkts | 1,521 B / 16 pkts |
| Idle net `lan0` TX (20 s) | (not in table) | 70 B / 1 pkt | 140 B / 2 pkts |
| Idle disk `write_bytes` (20 s) | 0 B | 0 B (`wchar=104`) | 0 B (`wchar=88`) |
| Playing CPU (15 s) | 0 ticks | 0.000% (0 ticks) | 0.067% (1 tick) |
| Playing wakeups (15 s) | (not in table) | 14 (0.93/s) | 12 (0.80/s) |
| Playing net `lo` TX (15 s) | (not in table) | 2,706 B / 24 pkts | 2,706 B / 24 pkts |
| `status` IPC p95 (3x300) | 0.04 ms (0.03–0.05) | 0.05 ms (0.03–0.08) | 0.03 ms (0.01–0.07) |
| btn -> desktop p95 (3x200) | 0.20 ms (0.09–0.32) | 0.14 ms (0.04–0.18) | 0.14 ms (0.04–0.22) |
| btn -> phone p95 (3x200) | 0.32 ms (0.22–0.35) | 0.32 ms (0.11–0.34) | 0.11 ms (0.10–0.17) |
| move -> phone p95 (3x30) | 1.12 ms (0.39–1.24) | 0.73 ms (0.48–0.92) | 0.40 ms (0.36–0.59) |
| move -> desktop p95 (3x30) | 0.32 ms (0.26–0.45) | 0.23 ms (0.12–0.54) | 0.31 ms (0.19–0.37) |
| Reconnect Aeri (n=3) | 0.51 s | 505.7 ms (504.8–508.1) | 505.0 ms (504.4–506.7) |
| Reconnect Phone (n=3) | 1.25 s | 1,252.5 ms (1,252.0–1,252.5) | 1,251.7 ms (1,251.6–1,252.5) |
| Soak leak (1000c/100m) | no growth | `dFD=+0, dPSS=+0 KiB` | `dFD=+0, dPSS=+0 KiB` |

Raw JSON outputs were saved to `/tmp/pb-perf-out/run1.json` and `/tmp/pb-perf-out/run2.json`.

### Statements in `docs/performance.md` that do not hold

- Line 16 ("Memory after a queue of 10,000 songs | 3.21 MiB"): The daemon never receives 10,000 songs. `tests/common/aeri.rs:289-290` slices the simulated Aeri queue to `[index.saturating_sub(50)..all.len().min(index + 501)]` (551 tracks) before sending `give`. Upstream Aeri v0.5.1 also caps `SONGS` at 1,000 (`src/aerilink.rs:105`: "A phone sends 551 at most"), and PrismBridge caps `src/aeri/wire.rs:21` at `SONGS = 1000`. The ~0.9 MiB PSS jump (2.28 -> 3.18 MiB) is caused by handling 551 minimal JSON tracks, not 10,000.
- Line 17 ("The same after 1,000 commands, 100 moves and 100 connections | 3.21 MiB"): In both runs, PSS dropped from 3.16–3.18 MiB after the 10k queue down to 2.58–2.60 MiB during the soak (both `soak_warm` and `soak_after` read 2,646–2,666 KiB). glibc trimmed part of the heap back.
- Line 19 ("CPU, playing, with the live view, 15 s | 0 ticks"): In run 2 it measured 1 tick (0.067% core). More importantly, the benchmark sends zero playback updates during the 15 s window (see Finding 1 below). With real 10 Hz updates, a live watcher, and an IPC watcher, measured CPU is 97.64 ms (0.643% core), 115x more loopback bytes, and 55.39 wakeups/s.
- Line 92 ("five of the wakeups a minute are mDNS looking for new addresses, which `src/discovery.rs` had already set to every 10 seconds"): 60 s / 10 s is 6 wakeups a minute, not 5.
- Line 98 ("`Bridge::look` copies up to 20 songs each time what Aeri plays changes. That's once per song or button."): `Bridge::hold` (`src/bridge.rs:574-578`) calls `self.look(false)` on every `playing.changed()` and every `queue.changed()`. During seeking, volume dragging, or frequent state pushes, it runs on every update (up to 10+/s).
- Line 99 ("With `interfaces` set, each incoming connection reads the list of network interfaces. That's once per call from the phone."): In `src/daemon.rs:280-286`, `if_addrs::get_if_addrs()` runs before `expected` and before `gate.pass(ip)`. Any TCP connection to ports 47321 or 47323 triggers it, including unpaired floods and non-local IPs.

## 2. Findings

### 1. High: "Playing + live view" benchmark measures an idle daemon

- **Where:** `benches/bridge.rs:453-474`
- **Measured or read:** Read and measured.
- **Cost:** The benchmark sets `queue(true)` once, then loops for 15 s calling `timeout(5s, watch_conn.ask({"op":"watch","since":view["seq"]}))` while the simulated Aeri sends zero `state` or `tick` messages. When each 5 s timeout fires, the read future is cancelled on the same `TcpStream`, leaving the stale request in flight, and the next iteration immediately sends another `watch` with the same `since`. The benchmark records `0 ticks` (run 1) or `1 tick` (run 2), `12–14` wakeups, and `2,706 B / 24 pkts`. In contrast, Experiment 2 below (real 10 Hz state updates with one reading `status --watch` client and one reading `LiveLink` watcher over 15.18 s) measured **97.64 ms CPU (0.643% core)**, **841 wakeups (55.39/s)**, and **310,644 B / 1,685 pkts** on `lo` (still under the `< 1%` target, but ~115x more traffic and ~60x more wakeups than the benchmark reports).
- **Reproduce:** Read `benches/bridge.rs:453-474` or run `exp2_state_changes_10hz_15s` below.
- **Smallest fix:** In `benches/bridge.rs`, have the simulated desktop emit `tick` (and periodic `state`) messages during the playing window, and cancel/re-open or use a proper 25 s hold timeout matching `HOLD` in `src/bridge.rs:33` instead of cancelling `watch_conn.ask` every 5 s. This makes the playing row reflect actual playback load instead of an idle hold.

### 2. High: Stuck `status --watch` clients pin all 32 IPC slots and cause total IPC DoS

- **Where:** `src/daemon.rs:34`, `src/daemon.rs:537-558`, `src/daemon.rs:578-583`, `src/daemon.rs:608-631`
- **Measured or read:** Measured (`exp3_stuck_watchers_no_read`).
- **Cost:** `keep_told` calls `wire.say(&now).await?` (`src/daemon.rs:617`) with no write timeout. If a watching widget stops reading its Unix socket, the kernel send buffer fills (~208 KiB on Linux) and the task blocks indefinitely while holding: (a) 1 of the `ASKERS = 32` slots, (b) 1 watcher count in `self.watchers` (keeping `phones.wanted = true` forever so the daemon never lets the phone's live view go idle), and (c) the socket FD + 8 KiB `BufReader` + last `Value`. In `exp3`, 32 non-reading watchers driven at 20 Hz for 13.33 s used 426.42 ms CPU (3.200% core), raised PSS from 3,051 to 3,283 KiB, held 54 FDs, and caused a 33rd `{"do":"status"}` connection to fail immediately with `ConnectionReset` (OS error 104) because `accept_askers` dropped it when `asking.get() >= ASKERS`.
- **Reproduce:** Open 32 Unix socket connections sending `{"do":"watch"}\n` without reading, push state updates, then send `{"do":"status"}\n` on a 33rd connection.
- **Smallest fix:** Wrap `wire.say(&now)` in `keep_told` (`src/daemon.rs:617`) with a short timeout (e.g. `timeout(Duration::from_secs(2), wire.say(&now))`) and drop the watcher on timeout or error. That frees the IPC slot, FD, and `self.watchers` reference automatically.

### 3. Medium: `accept_handoffs` runs X25519 keygen and agreement for unpaired strangers

- **Where:** `src/prism/link.rs:365-377`
- **Measured or read:** Measured (`exp4_stranger_connect_loop`).
- **Cost:** `src/prism/link.rs:365-374` calls `Half::new(random())` and `half.agree(&other)` before checking `known(&theirs.device)` at line 377. `src/prism/sync.rs:208-211` already checks `known(&caller.device)` first and explicitly avoids this cost. In `exp4`, 500 unauthenticated stranger connections on the handoff port took **60.45 ms CPU (0.121 ms/conn, 94.8% core)** and sent 476,751 B / 5,004 pkts, versus **17.45 ms CPU (0.035 ms/conn, 63.2% core)** and 252,257 B / 4,002 pkts on the live port (3.5x more CPU per connection on handoff).
- **Reproduce:** Send `Hello` with an unknown `device` to the handoff port in a loop and close (see `exp4`).
- **Smallest fix:** In `src/prism/link.rs`, check `known(&theirs.device)` (when not handling `PairRequest`) before `Half::new` / `half.agree`, or defer `half.agree` until `Msg::Auth` is received and `known(&theirs.device)` returns `Some`. That saves ~0.086 ms CPU per stranger connection (~70% reduction) and stops strangers from sending a `Challenge` when `auth` is the only valid next step.

### 4. Medium: `Desk::run` computes a 3072-bit DH `modpow` before `TcpStream::connect` on every failed Aeri retry

- **Where:** `src/aeri/link.rs:219-220`, `src/aeri/desk.rs:300-301`
- **Measured or read:** Measured (`exp1_absent_peers_70s`, `exp5_aeri_dh_modpow_cost`).
- **Cost:** `link::open` runs `OneTime::new(random())` (3072-bit `g.modpow(&r, &N)` with `num-bigint`) before calling `Plain::greet(at)` (`TcpStream::connect`). Measured in release mode (`num-bigint` at `opt-level = 3`), each `modpow` takes **0.906 ms** synchronously on the single-threaded Tokio runtime. In `exp1` with Aeri absent:
  - First 20 s (5 retries during backoff): **20.37 ms CPU (0.102% core)**, `vol_ctxt=34 (1.70/s)`, `lo_tx=4,650 B / 50 pkts`.
  - Steady state 20–70 s (1 retry at 30 s backoff): **6.28 ms CPU (0.013% core)**, `vol_ctxt=17 (0.34/s)`, `lo_tx=851 B / 12 pkts`, PSS flat (2,359 KiB).
  - Over 24 hours with Aeri closed and 1 address: 2,880 retries/day * 0.906 ms = **2.61 s/day** of wasted CPU (blocking the single-threaded event loop for ~0.9 ms per retry). With multiple candidate addresses in `Desk::places` or frequent mDNS `kick()` notifications, this multiplies by the number of addresses and kicks.
- **Reproduce:** Run `exp1_absent_peers_70s` and `exp5_aeri_dh_modpow_cost`.
- **Smallest fix:** Move `let (nonce, once) = (random(), OneTime::new(random()));` below `let mut s = Plain::greet(at).await?;` in `src/aeri/link.rs:219-220`. When Aeri is unreachable, TCP connect fails immediately with zero `modpow` cost.

### 5. Medium: Synchronous `if_addrs::get_if_addrs()` runs on every accepted TCP connection before `Gate`

- **Where:** `src/daemon.rs:280-286`
- **Measured or read:** Read (exercised during `exp4`, which ran with `interfaces = ["lo"]`).
- **Cost:** When `config.interfaces` is non-empty, every accepted TCP connection on ports 47321 and 47323 calls `if_addrs::get_if_addrs()` synchronously on the `current_thread` Tokio runtime before checking `expected` or `gate.pass(ip)`. That performs a netlink interface dump and allocates a `Vec<Interface>` per connection, bypassing both `Gate` limits (6/16 total, 3/4 per IP) and the `expected` check.
- **Reproduce:** Set `interfaces = ["lo"]` in `config.toml` and connect repeatedly to ports 47321 or 47323 from any address, even with no phone paired.
- **Smallest fix:** Check `expected` and `gate.pass(ip)` before checking `config.interfaces`, and cache the interface-to-IP map, refreshing it on `DaemonEvent::IpAdd` / `DaemonEvent::IpDel` from `Discovery`. That removes netlink syscalls from the accept path entirely.

### 6. Low: `soak` leak threshold in `scripts/benchmark.sh` hides leaks up to +8 MiB and +1 FD

- **Where:** `scripts/benchmark.sh:109`
- **Measured or read:** Read.
- **Cost:** `mark(sk["fd_delta"] <= 1 and sk["pss_delta_kib"] <= 8192)` marks a run `MET` ("no leaks") even if PSS grows by 8 MiB (3.5x the entire idle daemon) and 1 FD leaks per 1,000 commands.
- **Reproduce:** Read `scripts/benchmark.sh:109`.
- **Smallest fix:** Tighten the check to `sk["fd_delta"] == 0 and sk["pss_delta_kib"] <= 256` (both runs measured `dFD=+0, dPSS=+0 KiB`).

### 7. Low: `status()` runs repeated HMAC-SHA256 scans over up to 64 `_prismsync` mDNS entries

- **Where:** `src/daemon.rs:644,656`, `src/prism/phone.rs:105-107`, `src/discovery.rs:44-46`, `src/prism/sync.rs:281-288`
- **Measured or read:** Calculated by reading.
- **Cost:** `status()` calls `phones.is_near()` twice for the current phone and once for each other paired phone. When the phone is not in `found.handoff`, `sync_of` calls `sync::announces()` across up to `MOST = 64` entries, each doing `unhex` + HMAC-SHA256 + `hex` allocation + up to 20 constant-time tag comparisons. Worst case with 1 paired phone and 64 `_prismsync` services: **128 HMAC-SHA256 calls and 128 hex/unhex allocations per `status()`**. At 20 Hz across `keep_told` watchers, that is up to 2,560 HMACs/s (a few ms/s of CPU on modern x86_64, only triggered on a crowded network where the phone is absent from `_prismconnect`).
- **Reproduce:** Populate `Found.sync` with 64 non-matching entries and poll `status()` (or `watch` during frequent state updates).
- **Smallest fix:** Compute `is_near` once per phone in `status()` instead of twice for the current phone (halves the cost immediately). For the crowded-network case, cache the matched `sync` device name when `Found` changes in `Discovery::run`.

### 8. Low: `keep_told` treats every unrelated `found`/`standing` change as news during playback

- **Where:** `src/daemon.rs:614-630`, `src/daemon.rs:664-680`
- **Measured or read:** Read.
- **Cost:** `shown()` embeds `"position": p.pos_at(Instant::now())`. Because `keep_told` compares the entire serialized `Value` (`now != last`), whenever a track is playing, any change on `found`, `desk.standing`, `phones.playing`, or `phones.paired` guarantees `now != last` (since `position` advanced during the 50 ms debounce), triggering a full ~1–2 KiB JSON serialization and socket write to every watcher.
- **Reproduce:** Play a track on Aeri, attach `prismbridge status --watch --json`, and trigger mDNS updates.
- **Smallest fix:** Compare `now` against `last` without `position` (or round `position` / only emit when non-position fields change or `pos_at` jumped by more than drift).

### 9. Low: Duplicate `if-addrs` versions compiled in release build

- **Where:** `Cargo.toml:17`, `Cargo.lock` (from build log)
- **Measured or read:** Observed in cargo build output.
- **Cost:** `mdns-sd v0.23.1` pulls in `if-addrs v0.15.0`, while `Cargo.toml:17` depends on `if-addrs v0.16.0`. Both compile into the build graph. Small binary size/compile-time overhead.
- **Reproduce:** Run `cargo bench --bench bridge` and check the `Compiling if-addrs` lines (`v0.15.0` and `v0.16.0`).
- **Smallest fix:** Pin `if-addrs` to `0.15` to match `mdns-sd` once verified compatible.

## 3. Release profile and `systemd/prismbridge.service`

`Cargo.toml:37-46`:
```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
panic = "abort"
strip = "symbols"

[profile.release.package.num-bigint]
opt-level = 3
```

`systemd/prismbridge.service`:
- `Restart=on-failure`, `RestartSec=3`, `StartLimitIntervalSec=60`, `StartLimitBurst=5`.
- `MemoryMax=64M` (20x headroom over 3.19 MiB peak PSS after 551-track queue).
- `TasksMax=16` (daemon uses 2 threads: Tokio `current_thread` + `mdns-sd`, plus transient `secret-tool` on startup/save).
- `LimitNOFILE=1024` (daemon uses 21–24 FDs idle/active, 54 FDs with 32 stuck watchers).

Assessment of `panic = "abort"`:
- `SIGABRT` is treated as failure by `Restart=on-failure`, so systemd restarts the daemon after 3 s instead of leaving a process running with a dead background task. That matches the rationale in `docs/performance.md:70`.
- Two concrete downsides remain:
  1. **Crash-looping to stop:** Because every per-connection task runs in the same process (`accept_handoffs`, `accept_live`, `accept_askers`), a single reproducible panic in message parsing or handling can hit `StartLimitBurst=5` in 15 seconds (5 * 3 s) and leave the unit permanently stopped until manual restart.
  2. **Opaque crash reports:** Combining `panic = "abort"` with `strip = "symbols"` removes all symbol names from the binary, leaving only raw addresses on abort. Keep `strip = "debuginfo"` or ship separate debug symbols if post-crash diagnosis matters.

## 4. Experiment summary (added in `/tmp/pb-perf/tests/perf_experiments.rs`)

Ran with `tests/isolated.sh test --release --test perf_experiments -- --nocapture --test-threads=1`:

| Experiment | Wall | CPU (`schedstat`) | `vol_ctxt` | `lo` TX | PSS | FDs | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `exp1` absent peers (0–20 s) | 20.00 s | 20.37 ms (0.102%) | 34 (1.70/s) | 4,650 B / 50 pkts | 2,323 -> 2,359 KiB | 21 -> 21 | 5 Aeri connects, 0 phone connects |
| `exp1` absent peers (20–70 s) | 50.00 s | 6.28 ms (0.013%) | 17 (0.34/s) | 851 B / 12 pkts | 2,359 -> 2,359 KiB | 21 -> 21 | 1 Aeri connect (30 s backoff), 0 phone connects |
| `exp2` 10 Hz state + watchers | 15.18 s | 97.64 ms (0.643%) | 841 (55.39/s) | 310,644 B / 1,685 pkts | 2,363 -> 2,443 KiB | 25 -> 24 | 69 `ipc_watch`, 299 `live_watch` answers |
| `exp3` 32 stuck watchers | 13.33 s | 426.42 ms (3.200%) | 2,101 (157.67/s) | 109,421 B / 538 pkts | 3,051 -> 3,283 KiB | 54 -> 54 | 33rd IPC `status` got `ECONNRESET` (104) |
| `exp4` 500 strangers (handoff) | 0.06 s | 60.45 ms (94.849%) | 6 | 476,751 B / 5,004 pkts | 2,331 -> 2,347 KiB | 22 -> 22 | 0.121 ms/conn (runs X25519 before `known`) |
| `exp4` 500 strangers (live) | 0.03 s | 17.45 ms (63.164%) | 500 | 252,257 B / 4,002 pkts | 2,347 -> 2,351 KiB | 22 -> 22 | 0.035 ms/conn (checks `known` first) |
| `exp5` 3072-bit `modpow` | 45.32 ms | (50 runs) | — | — | — | — | 0.906 ms/op (`num-bigint` `opt-level = 3`) |

## 5. Looked at and left out

`Bridge::done` (bounded at 128 entries, stores only empty/error `Say`), `Ear::plain` (`shrink_to(4096)` prevents retaining 1 MiB after a large queue), `Phones::watch` when absent and not `near` (blocks on `kick.notified()` with 0 wakeups/packets), `answer_aeri` task spawning (guarded by `one_move()` `try_lock`), `Discovery::run` `MOST = 64` cap per service type, `Desk::waiting` cleanup via `defer`, and `frame()`/`Sealer::seal()` transient copies on rare 551-track transfers were checked and left out as bounded or negligible.

## 6. What came of it

Added by the coordinator.

| Finding | |
| --- | --- |
| 1. "Playing" measures an idle daemon | Confirmed and corrected: Aeri now says something every second and the phone is told each time. Aeri itself does every five seconds |
| 2. Watchers that don't read | Confirmed. `Wire::say` gives up after five seconds, for every answer: `one_that_never_reads_is_let_go` |
| 3. X25519 for strangers | The agreement now waits for the proof. The bridge's own half has to go into the challenge, which Prism's protocol sends before it's known who calls |
| 4. `modpow` before connecting | Done after connecting |
| 5. The list of interfaces | Read only while a phone is paired or being paired. Not cached: a phone calls a few times an hour. (At first it was read after the gate too, until callers began to [make way for others](security-review.md#what-came-of-it): one that isn't answered anyway shouldn't take a place) |
| 6. The soak's tolerance | Now 256 KiB and no open file |
| 7. HMACs in `status` | Left: 128 of them take well under a millisecond, and only on a network with 64 other Prisms |
| 8. `position` counts as news | Left: that's one more line for a widget whenever something else changes |
| 9. `if-addrs` twice | Now the version mdns-sd has |
| Statements in `docs/performance.md` | Corrected |
| A crash loop ends with the unit stopped | Left as it is: a bridge that dies five times in a minute has a reason that starting it again won't cure, and `systemctl --user status` shows it |
