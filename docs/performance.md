# Performance

Measured on 2026-12-29 at version 0.1.0, on a 12th Gen Intel Core i7-1255U with 16 GB, Linux 7.2.14 and Rust 1.101.0, a desktop in normal use. Other work on it shows in the latencies, so read them as orders of magnitude.

Unless it says otherwise, Aeri and the phone are the simulated ones of the tests, over loopback, and answer at once. So the times are what the bridge adds. What a move takes with real devices is [further down](#with-real-devices).

## Now

| | Measured | Target |
| --- | --- | --- |
| Binary | 2.15 MiB | |
| From start to answering on the socket | 2.5 ms | |
| Memory (PSS), nothing paired | 2.27 MiB | |
| Memory, both connected, idle | 2.31 MiB | < 10 MiB |
| Memory, playing, with the live view | 2.32 MiB | < 25 MiB |
| Memory after moving the longest queue Aeri sends, 551 songs | 3.19 MiB | < 25 MiB |
| The same again, after 1,000 commands, 100 moves and 100 connections | 3.20 MiB, as many open files as before | no growth |
| CPU, idle, 20 s | 0.05% of a core (1 tick) | < 0.1% |
| CPU, playing, news from Aeri passed on to the phone every second, 15 s | 0 ticks | < 1% |
| Written to the disk, idle, 20 s | 0 B | 0 B |
| Asking for the status, 95th percentile | 0.03 ms (0.02–0.15) | < 10 ms |
| A button on Aeri and its answer, 95th percentile | 0.07 ms (0.07–0.10) | < 150 ms |
| A button on the phone and its answer, 95th percentile | 0.30 ms (0.19–0.32) | < 150 ms |
| A move to the phone, 95th percentile | 0.69 ms (0.49–0.76) | < 2 s |
| A move to the desktop, 95th percentile | 0.44 ms (0.38–0.61) | < 2 s |
| Aeri restarted, until connected again | 0.51 s | < 5 s |
| Prism restarted, until connected again | 1.25 s | < 5 s |

Latencies are the median of three rounds, with the lowest and highest in brackets.

"Idle" starts a second after the start, when mDNS still asks its questions again after 1, 2, 4, … seconds, up to an hour. After two minutes, over 100 seconds, what's left is 20 packets: what the five pings that Aeri hangs up without come to, with their answers and the acknowledgements. The process then wakes up 0.4 times a second, uses no measurable CPU time (0 ticks of 10 ms) and writes nothing to the disk.

A tick is 10 ms, so less than that goes unseen in these short windows. With ten changes a second, the most either app sends while somebody drags a slider, and a widget watching too, the [performance review](research/performance-review.md) counted 98 ms in 15 seconds: 0.64% of a core.

The memory left after a long queue is the allocator's, kept for the next one. It doesn't grow with a second such queue, nor with 1,000 commands, 100 moves and 100 connections.

A lost connection is tried again after half a second for Aeri and after 1.25 seconds for the phone, which is what those two numbers are. One that keeps failing is tried less and less often, at most every 30 and 60 seconds, or as soon as the device shows up on the network.

## With real devices

Aeri 0.5.1 and Prism 1.9.1 on Android 16, over Wi-Fi, from the command to the music being heard and the other device stopped:

| | |
| --- | --- |
| To the desktop, playing | 1.0 s; 1.1 to 3.1 s with the phone's screen off |
| To the phone, playing | 0.6 to 1.1 s; 2.1 to 2.8 s with the phone locked |
| Prism closed and opened again | back after 1.3 s |
| Aeri quit and started again | back after 3.1 s |

Nearly all of it is the player fetching the song. Moves of locked phones miss the target of 2 seconds by a little: the bridge has to wait for Prism's refusal first, then presses its Play button and makes sure that it plays.

The daemon, connected to both for 19 minutes while music was playing and being moved, had used less than a second of CPU time in all, and 3.6 MiB (before round 1). After it, a few seconds after connecting: 2.4 MiB.

## Rounds

### Round 0: as it was

`82c11ac`, with cargo's default release profile. Every target was met already.

### Round 1: the release profile

Three runs of each, medians; the latencies are the range of the three 95th percentiles.

| Profile | Binary | Memory, idle | Move to the phone | Button to Aeri |
| --- | --- | --- | --- | --- |
| cargo's default | 5.73 MiB | 4.02 MiB | 0.42–1.06 ms | 0.07–0.16 ms |
| LTO, one codegen unit, stripped, abort on panic | 2.79 MiB | 2.97 MiB | 0.42–1.18 ms | 0.12–0.16 ms |
| the same with `opt-level = "s"` | 2.10 MiB | 2.30 MiB | 0.34–1.00 ms | 0.06–0.16 ms |
| the same with `opt-level = "z"` | 1.94 MiB | 2.03 MiB | 1.25–1.70 ms | 0.16–0.38 ms |

Kept: `"s"`. `"z"` saves another 0.3 MiB, and is slower in every one of its runs. The big integers of pairing stay at `opt-level = 3`.

Aborting on a panic isn't only smaller. The daemon is a handful of tasks that run for as long as it does. If one of them panicked, the rest would go on without it, and nobody would notice until the music doesn't move. Now the process ends and systemd starts a whole one after three seconds. The price is that a panic in a single connection ends it too. None is known.

| | Before | After |
| --- | --- | --- |
| Binary | 5.73 MiB | 2.10 MiB |
| Memory, idle | 4.02 MiB | 2.32 MiB |
| Memory after long queues and the soak | 5.14 MiB | 3.20 MiB |

### Round 2: what the allocator keeps

Tried with environment variables, two runs of each:

| | Idle | After a long queue |
| --- | --- | --- |
| glibc's defaults | 2.27–2.29 MiB | 3.16–3.19 MiB |
| `MALLOC_ARENA_MAX=1` | 2.20–2.25 MiB | 3.10–3.16 MiB |
| and `MALLOC_TRIM_THRESHOLD_=65536`, `MALLOC_TOP_PAD_=16384` | 2.26 MiB | 2.89 MiB |

Not kept: at most 0.3 MiB, only after a long queue, for three settings that somebody has to understand.

### Round 3: what wakes it up when nothing happens

Measured once it had settled, as above: six of the wakeups a minute are mDNS looking for new addresses, which `src/discovery.rs` had already set to every 10 seconds instead of the library's own pace, and the rest is Aeri's keepalive and its answers. Looking less often would save nothing measurable, and the bridge would notice a new network later. Nothing changed.

The soak's own number was wrong, though: it compared the memory before and after a second long queue, and showed growth that wasn't there. It's now read in between.

### Round 4: what the performance review found

An independent [review](research/performance-review.md) measured more than the benchmark did. What came of it:

| | Before | After |
| --- | --- | --- |
| A widget that watches and never reads | kept one of 32 places for good, and the phone followed | hung up on after 5 s |
| Calling an Aeri that's closed, every 30 s | 0.9 ms of key arithmetic each time | none until it answers |
| A stranger's call to the handoff port | two rounds of key arithmetic | one |
| A call with `interfaces` set | the list of interfaces read for each | only while a phone is paired or being paired |
| "Playing" in the benchmark | nothing changed while it measured | Aeri says something every second, and the phone is told |

None of it can be seen in the table above, which had room already. The first is a fix, and the last makes the number mean what it says. `if-addrs` is now in the binary once instead of twice.

### After the security review

Fixing what the [security review](research/security-review.md) found added 0.05 MiB to the binary. The other numbers stayed where they were, and the table at the top is from after it.

### Looked at and left alone

- `Bridge::look` copies up to 20 songs each time what Aeri plays changes while the phone looks: every few seconds, and up to ten times a second while somebody drags a slider. It's part of the 0.64% above.
- `status` compares a phone that isn't announced itself with every device that announces Prism's sync, 64 at most. That's microseconds.
- Replacing tokio, serde or mdns-sd: there's no CPU time to win.

## Run it

```sh
scripts/benchmark.sh
```

It takes a little over a minute, plus the build, and needs `unshare`, `ip` and `python3`. It fails if something can't be measured, not if a target is missed.

| Variable | Default | |
| --- | --- | --- |
| `BENCH_MODE` | `full` | `profile`: only the start, idle memory and latencies, to compare builds |
| `BENCH_IDLE_AFTER` | `1` | Seconds between connecting and measuring idle |
| `BENCH_IDLE_SECS`, `BENCH_PLAY_SECS` | `20`, `15` | How long to measure idle and playing |
| `BENCH_SOAK_BATCHES` | `10` | Each is 100 commands, 10 moves and 10 connections |
| `KEEP_JSON` | | A file for the raw numbers |

The numbers at rest above are from `BENCH_IDLE_AFTER=130 BENCH_IDLE_SECS=100`.
