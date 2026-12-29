# Playback reliability review

Reviewed on 2026-12-29. The locations below refer to PrismBridge `a563b2f` unless a different revision is named. They describe the code that produced each failure, so line numbers stay useful as fixes land. The tests in `tests/reliability.rs` exercise the daemon executable through its Unix socket, CLI and both encrypted TCP protocols.

## Reproduction

Run these commands from the repository root on Linux with dependencies already cached. The script uses a temporary network namespace. It needs unprivileged user namespaces, `unshare`, and `ip`. The daemon inherits only the test's temporary home and XDG paths. It uses loopback, synthetic pairings and `no-keyring = true`. Each test binds its three peer sockets before spawning a daemon. If those ports are occupied, direct test runs fail before opening a connection to a peer.

```sh
tests/isolated.sh test --test reliability
tests/isolated.sh test --test soak -- --nocapture
tests/isolated.sh test --test soak -- --ignored --nocapture
```

The peers are based on Aeri `v0.5.1` and Prism `f464d22b5`. They log decrypted test messages and simulate playback. Aeri reports a numbered state with the requested track, playing and no longer loading. Prism confirms a successful start with `moved` or `taken`. A paused transfer needs only acceptance of the right queue. Live Play Here explicitly starts even a paused queue. These checks establish protocol ordering, not audio output on hardware.

## Findings

### High — a revoked Handoff connection could still replace the queue

`6ed501c`, `src/daemon.rs:263–269`, `src/bridge.rs` in `answer_phone`. Authenticate a phone and leave its connection open. Unpair it via the CLI, then send a sealed move. The handler used the phone captured during authentication and replied `moved`. Race serving the connection against a change of the stored device and key, including while waiting for the first operation. Test `revoked_handoff_cannot_move`. The coordinator addressed this in `342f379`.

### High — disabling info logs silently skipped phone pairing

`6ed501c`, `src/daemon.rs:324–331`. Set the log level to warn, complete the code exchange and inspect status. Both pairing directions returned success but the new phone was absent. The only await of the save future was an argument to a disabled log macro. Await the change before logging its result. Tests `pair_by_aeri_and_phone_codes` and `pair_by_computer_code_and_mark_live` now pass with warn logging.

### High — a cancelled pairing can register a phone in a later dialog

`src/daemon.rs:276–283,439–470`, `src/prism/link.rs:315–330,376–420`. Finish code verification, close the IPC dialog before sending the Sync mark, then open another dialog. The old connection can finish marking and register its phone. Taking the displayed code replaces it with None, which also means no dialog exists. Neither the pending proof nor the completion notification identifies its owning dialog. Bind each attempt to a dialog generation, cancel it on closure and verify ownership again before saving, renewing a code or waking a waiter. Test `cancelled_pairing_cannot_be_finished_later`.

### High — source refusal or disconnect can leave two players and report success

`src/bridge.rs:106–131,362–366,438–446`, `src/aeri/desk.rs:199–208`. Let Prism start, then make Aeri refuse the moved pause, or break its session between the snapshot and the stop. Both devices keep playing and IPC reports success. On explicit refusal, pause the new destination and report the refusal. For a disconnect, reconnect within a bounded interval, verify that the old source still owns the same song and reconcile its state. A lost answer alone does not establish refusal. Tests `desktop_rejects_stop_after_phone_started` and `desktop_disconnected_before_moved`.

### High — an early Handoff close can be mistaken for delivery

`src/prism/phone.rs:214–225`, `src/prism/link.rs:79–96`, `src/bridge.rs:326–345`. Send a snapshot and close the phone socket while Aeri starts. In the opposite direction, push a move and disconnect the caller during loading. In both cases a successful local write of `moved` can follow a peer FIN. The phone never hears the instruction to stop. Check for an already closed socket before committing. If the source is known to be playing, use its authenticated pause operation or roll back the destination. Tests `source_disconnect_after_snapshot` and `phone_push_cancelled_during_desktop_load`.

### High — a playing state can be ignored when give has no answer

`src/aeri/desk.rs:174–195`. Let the desktop accept a give and publish the matching audible state, but omit the application-level ok. After five seconds the bridge reports a timeout and leaves both devices playing. Treat a matching state and command watermark as independent confirmation, race it against refusal, and remove the pending request on every exit including cancellation. Test `desktop_give_reply_lost_after_start`. This fault models an omitted response, not a missing byte in an ordered TCP stream.

### High — an old live offer can pause a different queue

`src/bridge.rs:408–413,438–446`. Return a snapshot, change the desktop queue and current song, then claim the old offer. The claim pauses the replacement song. Check the source revision and current track before releasing, and invalidate the offer when local playback moves. Test `old_live_offer_cannot_pause_new_queue`.

Two successive offers to the same device follow Prism `LiveLink.kt:722–746`. The latest replaces the earlier one, which permits recovery after a lost reply. Test `only_the_latest_live_offer_can_stop_the_desktop` checks both claims. Overlapping active moves still require a busy response, covered by `never_release_while_loading_and_competing_move_is_busy`.

### Medium — a stale claim discards the current offer

`src/bridge.rs:438–440`. Request a take, send a taken for an older ID, then claim the correct ID. Both claims return gone because the first call removes the offer before comparing it. Match by device, ID and age before removing. Test `stale_taken_must_not_consume_the_valid_offer`.

### High — work from one Aeri session answers the next

`src/bridge.rs:134–151,168–216,241–265`, `src/aeri/desk.rs:101–122,243–266`. Hold a phone command or a live take, restart the desktop and then release the blocked answer. A numbered ok or give appears on the new session. Aeri numbers requests per session, so a delayed answer can settle a different command or supply an unrelated queue. Include a connection generation with each incoming request and reject stale work before sending replies, updating command watermarks or installing a pending return. Simply dropping the late give still leaves the move lock held for 19 seconds if the disconnect notification has already fired. Tests `aeri_request_must_not_answer_a_new_session` and `late_aeri_take_response_is_not_sent_to_a_new_session`.

### Medium — upcoming songs disappear after an Aeri restart

`src/bridge.rs:299–308,532–537`, `src/aeri/desk.rs:253–261`. Watch the desktop and obtain its upcoming songs. Restart Aeri with the same queue revision. The cached songs are cleared but the last requested revision remains, so the next watch never requests the missing queue. Reset the requested revision on disconnect and retry unanswered queue requests with a bounded delay. Test `queue_is_fetched_again_on_new_aeri_session`.

### High — a partial Sync response holds the command path

`src/prism/sync.rs:104–117,159–163,176–181`, `src/prism/phone.rs:141–161`. Send only the four-byte length of a live reply and hold the body. The five-second answer timeout applies only to the length. Reading the body gets another 60 seconds, while the command mutex excludes subsequent buttons and releases. Cover the entire exchange with one deadline. Discard the connection on expiry to avoid reusing a partially consumed frame or a counter. Test `live_header_alone_cannot_extend_a_command_deadline` still had no response after 12 seconds.

### High — Aeri can time out before the bridge answers

`src/bridge.rs:134–151,241–265`, `src/prism/phone.rs:23–30,141–161,189–210`. Hold a phone button response. Aeri has a three-second silence limit while the bridge waits five seconds before retrying. Hold a take instead and Aeri discards the request after five seconds, while the bridge may still try a fresh connection or Handoff. Publish a prompt state for a pending button without advancing the command watermark, and bound the complete queue fetch to less than five seconds. Tests `aeri_receives_sign_of_life_during_slow_button` and `aeri_take_must_answer_within_five_seconds`.

### Medium — Handoff status can report a player that already stopped

`src/prism/phone.rs:214–225,290–303`, `src/daemon.rs:532–545`, `src/bridge.rs:557–572`. Move to a phone paired only for Handoff and then back to Aeri. Pause Aeri. The phone has stopped, but the predicted state published on the first move still says playing. With a fixed address and no discovery record, status does not refresh that state. Default play then targets the wrong device. Clear or update the prediction after a confirmed release and distinguish it from a fresh live report. Test `handoff_round_trip_does_not_keep_a_phantom_player`.

### Medium — cancelling a watch could suppress later wakeups

`src/daemon.rs:291–302`, `src/bridge.rs:503–524,540–551`. A watch increments a held counter, then suspends. Revoking the phone drops the handler through the daemon's select branch. The decrement after the await never runs, so a later idle phone can miss the next here notification. Use a drop guard, and apply the same rule to the pending desktop request map in `src/aeri/desk.rs:132–141` if a competing state or cancellation ends a request. This was a code-review finding. Regression test `cancelling_a_held_watch_does_not_suppress_future_here` ran after the guard was added.

## Peer deadlines and limits of the checks

- Aeri `src/ui/aerilink/there.rs:14–38,306–328,440` and `place.rs:594–648` give come 15 seconds, take 5 seconds and ordinary button silence 3 seconds. Replacement give has a 5-second liveness check. The 20-second Link ping cannot satisfy the UI timer.
- Prism `connect/HandoffPeer.kt:263–282,391–436` uses 20-second reads after authentication. `connect/Handoff.kt:236–266,1015` waits up to 12 seconds for the local start. The bridge's 16-second desktop startup budget and 19-second return wait leave little room for writes or time spent queued. Aeri's 15-second come deadline can expire before a 25-second phone wait.
- Prism `sync/link/SyncWire.kt:47–75` has separate handshake, idle, message and exchange limits. `sync/live/LiveLink.kt:88–119,526–591,722–746` holds a watch for 25 seconds, retains an offer for 60 seconds and allows 12 seconds to report taken. Live retries reuse the command ID. The suite drops answers on both sides and checks the number of effects independently from the number of requests.
- A final Handoff moved has no acknowledgment. If a link fails after a successful write, neither endpoint can always know whether the other has stopped. The tests check observable disconnect points and recoverable faults. A permanent partition cannot guarantee exactly one audible player without further evidence from a peer.
- The resource test warms up the process before sampling `/proc/<pid>/fd` and `VmRSS`. It permits one transient closing descriptor and 8 MiB of allocator variation. Aeri's 10,000-song local queues produce 551-song wire windows around the selected tracks. The test verifies every ID in each window, plus the cursor on return.

## Verification after fixes

All 47 regression cases passed with the coordinator's fixes through `0a2f635`. The suite covers the disconnect points listed above. The outcome of a lost final acknowledgment and cancellation during an in-progress player start still depend on the peer. The tests do not establish recovery from a permanent partition or measure real audio output.

```text
$ tests/isolated.sh test --test reliability --test soak --no-fail-fast -- --test-threads=6
test result: ok. 47 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 27.18s
test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.79s

$ tests/isolated.sh test --test soak -- --ignored --nocapture
warm Usage { files: 22, rss_kib: 12248 }, final Usage { files: 22, rss_kib: 12460 }
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 16.86s
```

The sustained run exercised 10,000 buttons, 1,000 moves and 1,000 fresh Sync sessions in addition to warmup and the two large queue transfers. The descriptor count stayed at 22. RSS increased by 212 KiB, within the test's tolerance. Two endpoint samples cannot exclude slower growth.
