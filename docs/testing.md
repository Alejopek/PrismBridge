# Testing

## What there is

| | Where | Run it with |
| --- | --- | --- |
| Unit and property tests | in `src/` | `cargo test --lib` |
| The daemon against simulated peers | `tests/reliability.rs` | `tests/isolated.sh test --test reliability` |
| A short resource check, with 10,000 songs in Aeri's queue, of which 551 go across | `tests/soak.rs` | `tests/isolated.sh test --test soak` |
| 10,000 commands, 1,000 moves, 1,000 connections | the same | `tests/isolated.sh test --release --test soak -- --ignored --nocapture` |
| Benchmarks | `benches/`, `scripts/benchmark.sh` | see [performance](performance.md) |

`tests/isolated.sh` runs cargo in a network namespace of its own. The simulated peers need Aeri's and Prism's real ports, which are taken on a computer where they run, and nothing in there can reach a real device. It needs `unshare`, `ip` and unprivileged user namespaces. Where the ports are free, as on CI, a plain `cargo test` does too.

The tests never touch your keyring, settings or pairings: every daemon they start has folders of its own, and `no-keyring = true`.

## Coverage

By lines, on 2026-12-29, unit tests and simulated peers together: 95% of the core that knows neither protocol (`bridge.rs`, `model.rs` and `util.rs`), and 87% of everything. The gaps are mostly in the command line (43%), whose real use is with a person at a terminal, and in the keyring (62%), which the tests stay out of.

CI measures it with `cargo-llvm-cov`. Here the daemon has to be stopped by SIGTERM to write down what it ran, which the tests do: `tests/isolated.sh llvm-cov --lib --test reliability`.

## How it's checked that the protocols are right

The simulated peers in `tests/common` were written from the upstream sources, separately from the bridge's own protocol code, and don't use it. Otherwise a misreading would cancel itself out. The cryptography is checked against vectors from elsewhere: Aeri's shared ones for Aeri Link, RFC 7748, and for Prism Connect a separate implementation in Python, `tests/reference/prism_vectors.py`.

A simulated peer only shows that the bridge does what the sources say. Whether the real applications do as well is in [compatibility](compatibility.md), where the two are kept apart.

## On real devices

To be gone through before a release, and again when Prism or Aeri has a new version. Use a queue of ten songs or more, and compare the order. The marks are those of 2026-12-29, with Aeri 0.5.1 and Prism 1.9.1.

- [x] `prismbridge pair aeri`, `prismbridge pair phone` without an address, and `prismbridge pair phone --live`
- [ ] A wrong code is refused, on both sides (Aeri did)
- [x] `prismbridge transfer`, both ways, playing and paused: same song, same place, same order, still paused if it was
- [x] Every button from the command line, on both devices
- [x] From Aeri: pick the phone under "Play on", press each button, take the music back (all but previous and volume)
- [x] From Prism: "Play here" for what Aeri plays, move the music to the computer, press each button, pick a song from the queue
- [ ] The phone locked, and Prism in the background, for five minutes: it still answers, or says why not (it did, for shorter)
- [x] Close Prism and open it again: it's back within five seconds
- [x] The systemd unit, with the keyring: `prismbridge doctor` finds nothing wrong. `systemctl --user kill -s ABRT prismbridge`: it's connected to both again within five seconds (3.8 s), and `coredumpctl` has no dump of it
- [ ] A song that's playing from a file, and a live station: refused, and it plays on
- [ ] Close Aeri during a move, and Prism: one of the two plays, and not both
- [x] Quit Aeri, not only its window, and start it again: it's back within five seconds, and music moves
- [x] Wi-Fi off and on again on the phone: it's back within a minute
- [ ] Suspend the computer and wake it up: both are back
- [ ] Remove the bridge in Aeri, and in Prism: `prismbridge doctor` says so
- [ ] `prismbridge unpair` both, and nothing is left in the keyring
