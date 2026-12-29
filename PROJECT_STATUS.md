# Project status

As of 2026-12-29. Version 0.1.0, not released: there's no published package and no tag. The [repository](https://github.com/Alejopek/PrismBridge) exists, and this work is on the branch `feat/bridge`, which hasn't been pushed to it.

## Where it stands

It works between a real Aeri 0.5.1 and a real Prism Music 1.9.1: pairing, moving the music both ways, controlling both ways, and showing each other's playback. What exactly was seen on real devices, what only passed against simulated ones, and what can't be done is in [the compatibility matrix](docs/research/compatibility-matrix.md).

## Phases

| Phase | |
| --- | --- |
| Research of both protocols | done: `docs/research/` |
| Feasibility | done: both protocols allow it without changing either app |
| Architecture and decisions | done: `docs/architecture.md`, `docs/decisions/` |
| Protocol adapters, moves, live view | done |
| Command line, socket, systemd unit, packaging | done |
| Automated tests | done: see [testing](docs/testing.md) |
| Real devices | mostly done: the list is in [testing](docs/testing.md#on-real-devices) |
| Performance | done, in four rounds: [performance](docs/performance.md) |
| Independent review | done: [playback](docs/research/reliability-review.md), [everything](docs/research/final-review.md), [performance](docs/research/performance-review.md) and [security](docs/research/security-review.md) |

## What was considered and left out

- **Being found by Prism as a TV or a speaker**, to get a remote control on the phone without the sync link: it would have meant claiming to be something else. The live view does it honestly.
- **Prism's browser remote** (HTTP) to control the phone: a second pairing, and nothing the handoff and the live view don't have.
- **Following Aeri over MPRIS**: no song ids, no queue, and no way to move anything.
- **Asking the phone over and over** what it plays, for a phone paired without the live view: it's asked when somebody looks.

## Not done yet

- On real devices: the computer sleeping, a phone left alone for hours, more than one paired phone, and either app being quit during a move. Restarts and lost connections pass against simulated peers.
- The systemd unit ran with real devices, but not for days yet. The Arch package was built from this branch and looked into, but not installed.
- Pairing for the live view by QR code. The address and the code have to be typed.

## Known limits

- The last message of a move isn't answered in either protocol. If exactly that one gets lost for good, both devices play until somebody pauses one.
- Unpairing the phone in the very second Aeri starts a song from it can leave that song playing in Aeri.
- One phone at a time.
- The rest follows from Android and from the two apps: see [compatibility](docs/compatibility.md#what-doesnt-and-why).

## Keeping it working

Neither protocol is documented or promised by its project, so an update of either app can break this one. `.github/workflows/upstream-check.yml` looks for new releases once a week and says so. What to do then is in [contributing](CONTRIBUTING.md). Only `src/aeri/wire.rs` and `src/prism/wire.rs`, and the pairing and link next to them, should have to change.

A new version that raises its protocol's number is refused with a clear message instead of being guessed at.

## Would be better upstream

Nothing was proposed to either project. These would make a bridge simpler or unnecessary:

- Prism: shuffle and repeat among the live view's buttons, and an answer to the last message of a move.
- Prism: a way to pair for the live view without offering library sync.
- Aeri: a documented Aeri Link. It's well made, and already has all that's needed.
