# Contributing

Read [the architecture](docs/architecture.md) first: the two rules there hold for every change.

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
tests/isolated.sh test --test reliability --test soak
```

- **Protocol changes** need the place in the upstream source they follow from: file, line and commit. Put it into `docs/research/`, and teach the simulated peers in `tests/common` the same from that source, not from the bridge's code.
- **A fix** comes with a test that fails without it.
- **Nothing with side effects goes into the arguments of a log macro.** They aren't evaluated when the level is off, and a pairing was once lost that way.
- **Not in here**: a real device's keys, names, addresses or recordings, not even in tests. No telemetry. No request to a server that isn't the user's own device.
- **Dependencies**: only for what would be foolish to write here, such as cryptographic primitives.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org/).

Upstream releases are watched by `.github/workflows/upstream-check.yml`, which only compares version numbers. To follow one, compare the sources named in `docs/research/` between the two tags, then go through the list for real devices in [testing](docs/testing.md), then raise the version in the workflow and in [compatibility](docs/compatibility.md).

By contributing you agree that your work is under the GPL-3.0-only, like the rest.
