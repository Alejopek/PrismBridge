# Final review (commit `82c11ac`)

Independent review of PrismBridge at commit `82c11ac` in a clean clone (`/tmp/prismbridge-review`). Upstream comparisons used Aeri `v0.5.1` (`9edd79e2eb8d21ddca6b1c97feac8d15ef797f75`) and Prism `v1.9.1` (`6a3a8ec90dea9a9e4d35672803aac067287731aa`). Performance numbers in `docs/performance.md` and benchmarks were excluded by scope.

No critical or high-severity issues were found in the reviewed commit. The two medium and three low findings below are small, concrete gaps.

## Verification run

All cargo commands were serialized with `flock /tmp/prismbridge-cargo.lock` on the clean clone at `82c11ac`:

- `cargo test --locked --lib -j 4`: **34 passed, 0 failed** (0.65s).
- `tests/isolated.sh test --locked --test reliability -- --test-threads=8`: **57 passed, 0 failed** (27.79s).
- `tests/isolated.sh test --locked --test soak`: **1 passed, 0 failed, 1 ignored** (1.39s).
- `cargo clippy --locked --all-targets -j 4 -- -D warnings`: **passed with 0 warnings** (13.10s).
- Mutation checks in `/tmp/prismbridge-review` (`src/bridge.rs` offer ID check, `Refused` rollback, and `src/prism/link.rs` window cancellation) were started but **timed out at 60s** waiting on `/tmp/prismbridge-cargo.lock`; they did not complete and `src/bridge.rs` was restored cleanly (`git status --short` empty).

## Findings

### Medium — `to_phone` and `Msg::Pull` leave stale `playing: true` state after desktop refuses release

- **Where:** `src/bridge.rs:124-126`, `src/bridge.rs:145-154`, `src/bridge.rs:412-417`, `src/prism/phone.rs:278-306`.
- **Evidence:** Read only (not reproduced). `desktop_rejects_stop_after_phone_started` (`tests/reliability.rs:397-404`) checks `r.phone.playing()` on the simulated peer, not `phones.playing` in daemon status or the state sent back to Aeri.
- **What happens:** `to_phone` and `answer_phone` (`Msg::Pull`) call `self.phones.expect(&queue)` (setting `phones.playing` to `playing: true`) and `self.tell_aeri().await` before calling `self.desk.release(queue.playing).await`. When the desktop explicitly refuses (`Err(No::Refused(..))`, such as during a jam or if playback moved), `stopped()` calls `self.phones.press(&Command::Pause).await` to prevent both devices from playing. Neither `stopped()` nor `Phones::press()` calls `self.phones.expect_quiet()` or notifies `self.poke`. For a Handoff-only phone (no live watch stream), `phones.playing` stays `playing: true`, `active()` can pick the wrong device, and Aeri retains stale playing state for the phone.
- **Smallest fix:** In `Bridge::stopped()` on `Side::Desktop` rollback after pausing the phone (or in `to_phone` and `Msg::Pull` when `stopped()` returns `Err`), call `self.phones.expect_quiet()` and `self.tell_aeri().await`.

### Medium — Local socket is bound before `store.load()` completes, so CLI calls hang while keyring is locked

- **Where:** `src/daemon.rs:100-111`, `src/daemon.rs:144`.
- **Evidence:** Read only (not reproduced).
- **What happens:** `claim().await?` binds `$XDG_RUNTIME_DIR/prismbridge.sock` at line 100 before the retry loop around `store.load().await` (each attempt waits up to 60s for `secret-tool`, retrying every 10s indefinitely on error). `accept_askers` is not spawned until line 144. While the keyring is locked or failing, `prismbridge status` and `prismbridge doctor` connect successfully and block waiting for a line with no error or timeout.
- **Smallest fix:** Keep the socket claimed for single-instance locking, but either spawn a minimal responder during loading that returns `{"ok":false,"code":"failed","error":"pairings cannot be read yet"}` or document the hang in `docs/troubleshooting.md`.

### Low — `SECURITY.md` lists `HKDF-SHA256` for Aeri Link instead of `HKDF-SHA512`

- **Where:** `SECURITY.md:6`, `src/aeri/crypto.rs:12`, `src/aeri/crypto.rs:59`.
- **Evidence:** Read only.
- **What happens:** `SECURITY.md:6` states Aeri Link uses `HKDF-SHA256` and names Prism Connect's KDF/MAC simply as `HMAC`. Both `src/aeri/crypto.rs:59` and upstream Aeri `v0.5.1` use `HKDF-SHA512`, and Prism Connect uses `HKDF-SHA256` and `HMAC-SHA256`.
- **Smallest fix:** Update `SECURITY.md:6` to: "SRP-6a, HKDF-SHA512 and ChaCha20-Poly1305 for Aeri Link, X25519, HKDF-SHA256, HMAC-SHA256 and AES-256-GCM for Prism Connect."

### Low — No read timeout on the local IPC socket allows 32 idle same-user connections to block `ASKERS`

- **Where:** `src/daemon.rs:34`, `src/daemon.rs:504-535`.
- **Evidence:** Read only.
- **What happens:** Up to `ASKERS` (32) same-user connections can stay open indefinitely without sending a request because `wire.hear()` has no timeout. (Note: `watch` clients stay open without writing after sending `{"do":"watch"}`, so any timeout would need to apply only before the first request.)
- **Smallest fix:** Apply a short read timeout before the first request on each accepted Unix socket connection, or document this as out of scope for the same-user threat model.

### Low — `claim()` binds the Unix socket before `set_permissions(0o600)`

- **Where:** `src/daemon.rs:167-168`.
- **Evidence:** Read only.
- **What happens:** Under `systemd/prismbridge.service` (`UMask=0077`) the socket is created `0600`. When launched manually with a typical `022` umask, there is a brief window between `UnixListener::bind` and `set_permissions(0o600)` where the socket has default permissions. `accept_askers` still rejects non-owner connections via `wire.is_ours()` (`peer_cred().uid()`), so no request can be executed.
- **Smallest fix:** Accept as mitigated by `$XDG_RUNTIME_DIR` (`0700`) and `is_ours()`, or note that manual runs rely on `is_ours()` until `set_permissions` completes.

## Checked and fine

- **Aeri Link crypto and wire:** `src/aeri/crypto.rs` matches Aeri `v0.5.1:src/airplay/pair.rs:113-140` (`srp_client`) and `src/aerilink.rs:1196-1425`, including `a % N == 0`, `u == 0`, and `OneTime::agree` checks (`0`, `1`, `N-1`, exact length). `src/aeri/wire.rs` matches `aerilink.rs:1565-1760` message parsing and bounds.
- **Prism Connect crypto, pairing, and live view:** `src/prism/link.rs:423-428` cancels stale pairing attempts on `codes.window` change without calling `codes.again()`. `src/prism/sync.rs` drops unauthenticated callers silently and enforces single-deadline `exchange()`.
- **Reliability fixes spot-check:** Revoked handoff cancellation (`src/daemon.rs:277-281`), pairing save evaluated before logging (`src/daemon.rs:357-358`), dialog generation cancellation (`src/prism/link.rs:423-428`), `held` drop guard (`src/bridge.rs:571`), and Aeri session generation checks (`src/aeri/desk.rs:129-137`, `src/bridge.rs:308-310`) are all in place and passing in `tests/reliability.rs`.
- **Key storage and modes:** `src/store.rs:90-98` removes any stale `pairings.new`, creates with `create_new(true)` and `mode(0o600)`, calls `sync_all()`, and atomically renames; `load()` never treats a locked keyring or corrupt file as empty.
- **Discovery and network bounds:** `src/discovery.rs` rejects non-local and loopback resolved addresses, skips own service names, caps tracked services (`MOST = 64`), and restarts mDNS after 10s on failure.
- **IPC and docs alignment:** `src/ipc.rs` enforces the 64 KiB line cap, `deny_unknown_fields`, and `peer_cred().uid()`. `docs/ipc.md` matches `No::code()` values and status/request fields. `docs/configuration.md` matches `src/config.rs`.
- **Compatibility matrix references:** `docs/research/compatibility-matrix.md:14` matches `git rev-parse 'v0.5.1^{commit}'` and `git rev-parse v1.9.1`. Spot-checked citations (`sync/link/SyncNode.kt`, `connect/HttpServer.kt:19-67`, `sync/link/AndroidSyncHome.kt:29-89`) match upstream source.
- **Packaging, systemd, scripts, CI:** `systemd/prismbridge.service` applies strict sandboxing (`UMask=0077`, `ProtectSystem=strict`, `ProtectHome=read-only`, `StateDirectoryMode=0700`, `MemoryMax=64M`, `TasksMax=16`). `scripts/install.sh` and `scripts/uninstall.sh` refuse root and preserve state unless `--purge`. `packaging/arch/PKGBUILD` matches `docs/installation.md`. `.github/workflows/ci.yml` pins action SHAs and checks fmt/check/clippy/test/coverage/audit.

## Mutation checks

Added by the coordinator from the reviewer's log. The reviewer changed one thing at a time in its clone of `82c11ac`, and ran the unit tests and the reliability suite each time. It stopped before the last one and before writing this down.

| Change | Noticed by |
| --- | --- |
| `bridge.rs`: no rollback when the source refuses to stop | 2 tests |
| `bridge.rs`: an offer's id isn't compared | 2 tests |
| `bridge.rs`: an offer counts although another queue plays | `old_live_offer_cannot_pause_new_queue` |
| `bridge.rs`: a cancelled watch keeps counting | 2 tests |
| `bridge.rs`: a late queue answers another Aeri session | `late_aeri_take_response_is_not_sent_to_a_new_session` |
| `bridge.rs`: an offer survives a move | nobody, then `an_offer_from_before_a_move_no_longer_counts` |
| `prism/phone.rs`: a phone the music left isn't marked as quiet | nobody: `keep_phone_told` does the same as soon as Aeri plays |
| `prism/phone.rs`: a phone that doesn't answer a move isn't paused | `phone_declines_or_drops_at_each_step` |
| `prism/link.rs`: a pairing goes on after its dialog was closed | `cancelled_pairing_cannot_be_finished_later` |
| `prism/link.rs`: a caller's proof isn't checked | nobody, then `wrong_key_and_revoked_pairings` |
| `prism/link.rs`: no limit to a line | nobody, then `strangers_that_send_too_much_are_hung_up_on` |
| `prism/sync.rs`: a caller's proof isn't checked | nobody, then `wrong_key_and_revoked_pairings` |
| `prism/sync.rs`: a removed phone's session goes on | `wrong_key_and_revoked_pairings` |
| `aeri/desk.rs`: an answer from another session counts | `aeri_request_must_not_answer_a_new_session` |
| `aeri/desk.rs`: the state from before a command confirms it | nobody, then `the_same_song_playing_already_is_no_confirmation` |
| `aeri/link.rs`: Aeri's id isn't compared | nobody: another Aeri doesn't have the key, and the next message fails |
| `aeri/wire.rs`: the order to go back to after shuffling is dropped | 12 tests |
| `daemon.rs`: a removed phone's handoff connection stays | nobody, then `revoked_handoff_cannot_move`, which had passed for another reason |
| `ipc.rs`: the socket's user isn't compared | not run: it takes a second user |

A caller without the key got nowhere even with its proof unchecked, as the session keys need the pairing's key too. The tests only saw that it failed, not that the bridge had turned it away.

## What came of it

| Finding | |
| --- | --- |
| Stale "playing" after a refused stop | Confirmed: `prismbridge status` then took the phone for the active one. Fixed, with `a_phone_that_had_to_give_way_is_not_the_one_playing` |
| Commands hang while the keyring is locked | Confirmed. After two seconds they're now told why there's no answer: `says_that_the_pairings_cannot_be_read` |
| HKDF-SHA256 in SECURITY.md | Corrected |
| 32 idle connections fill the socket | Left: only the user's own programs can, and they could as well stop the bridge |
| The socket's mode is set after it's bound | Left: the folder is the user's alone, and every connection's user is checked |

Seen while going through this: with `panic = "abort"`, a crash left a core dump with the pairing keys in it. The unit now forbids them, which was tried by crashing it.
