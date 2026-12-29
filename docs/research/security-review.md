# Security review of 654a2b8

By Claude Sonnet 5.6, on 2026-12-29, after the [final review](final-review.md) and asked only about what strangers and hostile peers can do. [What came of it](#what-came-of-it) is at the end, and written by the author of the bridge.

No way was found to get a command through, read a key or crash the daemon without a key. A stranger on the network can, however, keep the real phone out and block or spoil a pairing. Peer text and cover addresses are also not cleaned everywhere.

Reproductions ran against the daemon in a clone, in an isolated network namespace (`tests/isolated.sh`), with attackers bound to other 127.x addresses. The tests named here were the reviewer's own. Those that stayed, under other names, are listed at the end.

## Findings

### 1. Medium: a few silent connections lock the real phone out (reproduced)

`src/daemon.rs:299`, `src/daemon.rs:327`, `Gate::pass` at `src/daemon.rs:64`.

The handoff port has 6 places, 3 per address, so two addresses fill it. The live port has 16, 4 per address, so four fill it. One host can hold several addresses (IPv6 link-local and ULA pass `is_local`). Connect, send nothing, and reconnect when hung up on. No key is needed.

Tests `places_two_addresses_hold_every_one` and `places_on_the_live_port`:

```
RESULT handoff: real phone got in 0 of 50 tries in 25 s
RESULT live: real phone got in 0 of 30 tries in 15 s
```

Smallest fix: when the gate is full, drop the oldest connection that hasn't proved itself instead of refusing the new one. Proved connections keep their places. A very fast flood could still evict a real handshake, but silence would no longer be enough.

### 2. Medium: one stranger holds the pairing code for 180 s (reproduced)

`src/prism/link.rs:389` takes the code at `pair_request`, then `src/prism/link.rs:156` waits `CODE_WAIT` for the first commit.

While `pair phone --live` shows a code, send `hello` and `pair_request`, then nothing. The phone with the right code is turned away. After the wait a new code appears and the stranger can do it again. Four such rounds outlast the 600 s window.

Test `code_one_silent_stranger_holds_it`:

```
RESULT real phone while held: Some(Condition failed: `n > 0` (0 vs 0))
RESULT silent stranger held the code for 179.699534545s
```

Smallest fix: take the code when the first commit arrives, not at `pair_request`. Nothing about the code has been sent before that, so several callers may wait at once. The gate still limits how many.

### 3. Medium: five junk tries close the window, and the person pairing isn't told (reproduced)

`src/prism/link.rs:314`, `src/prism/link.rs:330`, `src/daemon.rs:498`.

Five times: `hello`, `pair_request`, then two `{"t":"ok"}` lines. This took 3.5 s. The window is then closed, but the pairing request keeps waiting up to 600 s and the command line still shows the last code.

Test `code_five_tries_burnt_and_nobody_told`:

```
RESULT five tries took 3.521345245s
RESULT events to the person pairing afterwards: 4 codes, then silence
```

Smallest fix: when the fifth try fails, end `pair_live` with an error that says so. Closing after five tries is right. Telling the user is what's missing.

### 4. Medium: an unproved hello redirects the bridge's calls to the phone (reproduced)

`src/daemon.rs:329`: `known` calls `phones.called(p, ip)` as soon as a hello names a paired device, before any proof, and also for a phone not paired for the live view. The device id is in the phone's own mDNS announcement. That address is then tried before the saved `last` one.

Send one `PSYN` hello with the phone's id to the live port and listen on 47321. When the phone isn't found by mDNS and `phone` isn't configured, the next transfer goes to the stranger. The stranger can't pass the proof, but the real phone is never tried.

Test `called_unproved_hello_redirects_the_bridge`:

```
RESULT poison=false: transfer -> {"ok":true,...,"to":"phone"}; attacker got 0 connections
RESULT poison=true: transfer -> {"code":"silent","error":"the phone didn't answer in time","ok":false}; attacker got 1 connections
```

Smallest fix: make `known` a plain `phones.find(id)`, and call `phones.called(phone, ip)` in the `live` closure, which only runs after the proof.

### 5. Medium: song titles reach the terminal with escape sequences (reproduced for Aeri)

Titles, artists and albums are taken as sent (`src/aeri/wire.rs`, `track`; `src/prism/wire.rs`, `From<Song>`). `src/cli.rs:135` and `src/cli.rs:212` print them raw. `src/daemon.rs:574` also passes a phone's `Now` title and artist through unchanged (read, not reproduced).

A hostile Aeri, a hostile paired phone, or a song with such a title can write any escape sequence into the user's terminal.

Test `escapes_from_aeri_reach_the_terminal`:

```
RESULT ok=true stdout="Desktop  \u{1b}]0;PWNED\u{7}\u{1b}[2J (playing, 0:12 of 3:00)\nPhone    Phone: nothing\n"
```

Smallest fix: run `util::shown` on these strings where they are read from a peer, including the `Now` path.

### 6. Medium: a cover address on any host passes the filter (reproduced)

`src/model.rs:71` (outside the listed files, found under question 6).

`art()` ends the host only at `/ ? #`. WHATWG parsers also end it at `\`. `https://evil.example\.ytimg.com/x.jpg` passes, and Node's `URL` reads its host as `evil.example`. A hostile paired phone can so make Aeri, or a widget that loads `art`, fetch from a host of its choice. What Aeri and the widgets actually do with it was not run.

Test `a_cover_on_another_host_passes`:

```
RESULT art("https://evil.example\\.ytimg.com/x.jpg") = Some("https://evil.example\\.ytimg.com/x.jpg")
```

Smallest fix: also require every byte of `host` to be ASCII alphanumeric, `.` or `-`.

### 7. Medium: forged mDNS announcements hide the real device (not reproduced, read only)

`src/discovery.rs:40` (`handoff_of` returns only the first match by name), `src/discovery.rs:232` (64 entries at most), `src/prism/link.rs:219` (the first address that accepts TCP wins).

Announce `_prismconnect` with the phone's id under a name that sorts first, and accept the connection. The bridge finds the wrong identity and gives up without trying the real phone. Or announce 64 services before the phone appears, and it is never listed. `sync_of` is not affected by the first case, since forging its mark needs the key.

Smallest fix: have `handoff_of` return the addresses of every match, and have `call` go on to the next address when the identity or proof fails. The 64 limit needs a separate rule, such as always keeping entries whose id is paired.

### 8. Low: the live port confirms a pairing to a stranger (read only, same as Prism)

A hello naming a paired, live phone is answered and any other is not. Anyone who reads the phone's id from mDNS learns that this computer is paired with it. Upstream `SyncHandshake.answer` does the same, and the caller needs that answer to make its proof. No fix is proposed.

## The questions

1. **Without a key.** Findings 1 to 4 and 7. Sent 52 connections of junk to both ports: empty, newlines, 15000 nested brackets, hellos with long and non-ASCII ids, invalid UTF-8, a wrong MAC, 100 kB without a newline, a 4 GB frame length, bad `PSYN` lengths, each also cut in half. The daemon still answered `status` and the real phone still got in (`junk_does_not_kill_it`). Slow input was tried only as silence. Every handshake read has a deadline (read). Beyond the announced name, the handoff challenge gives the device id and kind, which mDNS gives too.
2. **Pairing.** Findings 2 and 3. From the code: each try uses a fresh code and dies at the first wrong bit, so guessing is about 1 in 900000 per try and 5 tries per window. A commitment can't be reflected, as it binds the side and the order of the keys. A given-up pairing ends the try through `window.changed()` (read; the existing test for it was not run). When the bridge types the phone's code, a fake phone learns about one bit or more of it per try, as upstream. While a phone is trying a code, `shown` is empty, so a second local `pair phone --live` passes the "under way" check (read, local only).
3. **Replay and nonces.** Nothing found, by reading. Every handshake mixes both sides' fresh key and nonce, proofs carry the role letter, the handoff and sync transcripts start differently, each direction has its own key and counter, and no sealer is reused after a connection ends.
4. **Transcripts.** Compared with `HandoffPeer.transcript`, `SyncWire.transcript`, `LinkCrypto.kt` and Aeri's `session_keys`, `pair_key` and `srp_client`: field order and separators match. No two accepted handshakes were found with one transcript: ids can't contain `|`, keys are fixed-length hex, kinds are `""` or `phone` or `computer`. The bridge as caller doesn't check the answerer's nonce (Prism doesn't either), but the fields after it are fixed, so no collision follows. Device names are not bound, as upstream.
5. **What leaks.** By reading only, not by searching a run's logs: no key is logged or sent over the socket, `Phone`'s `Debug` leaves the key out, `secret-tool` gets it on standard input, the file is created 0600 and the socket is 0600 and checks the caller's uid. The network sees the name, device id, addresses and the sync marks.
6. **A hostile paired peer.** Findings 5 and 6. By reading, nothing from a peer reaches a command line or a file path, and the only programs run are `secret-tool` and `journalctl` with fixed arguments.

## What came of it

The first seven were right and are fixed. Each has a test that fails without its fix, in `tests/reliability.rs` unless it says otherwise.

| Finding | What was done | Test |
| --- | --- | --- |
| 1. Silent callers shut the phone out | With no place left, the oldest caller that hasn't proved who it is gets hung up on, from the address that has the most. Who has proved it stays | `strangers_that_keep_still_dont_shut_the_phone_out`, and `who_keeps_still_makes_way` in `src/daemon.rs` |
| 2. One holds the code | The code is taken when the first commitment arrives. However the try ends, hung up on included, there's a fresh code after it | `a_stranger_that_keeps_still_doesnt_hold_the_code`, `a_stranger_hung_up_on_during_its_try_doesnt_keep_the_code` |
| 3. Five tries end it in silence | The command ends and says that five tries went wrong, and that it may be somebody else on the network | `pairing_called_off_by_strangers_tries_is_told` |
| 4. A name is enough to draw calls | Where a phone called from is only remembered once it has proved itself | `saying_the_phones_name_doesnt_draw_the_bridges_calls` |
| 5. Escape sequences in titles | Taken out of all that `status`, `transfer` and the socket say. What goes from one player to the other stays as it was | `a_title_cant_command_the_terminal` |
| 6. Covers from any host | Only letters, digits, dots and hyphens in the host | `covers_come_only_from_youtube` in `src/model.rs` |
| 7. False announcements | Whatever says it's the device is tried, the first address of each before the second of any, and where the phone last was comes second of all. A new address gets its turn after a second even if the one before keeps still | `who_keeps_still_is_passed_over` in `src/util.rs`, `a_false_announcement_doesnt_hide_the_phone` in `src/discovery.rs`, `where_it_was_comes_before_what_else_is_announced` in `src/prism/phone.rs` |
| 8. The live port confirms a pairing | Nothing, as in Prism itself: the caller needs that answer for its proof | |

The reviewer's junk was kept too, as `junk_ends_only_the_connection_it_came_over`.

What remains, for somebody who is on the same network and means it:

- A fast flood of connections from many addresses can still push a phone out before it has proved itself. Connections that are open already aren't touched.
- Five wrong tries still call a pairing off. That's what keeps the code from being guessed.
- 64 false announcements before the phone's own keep it from being listed. The bridge then looks where it last was, and the phone can still call.

None of these gives anybody control, the queue or a key.
