# PrismBridge

Moves music between [Prism Music](https://github.com/Yigder/Prism) on an Android phone and [Aeri](https://github.com/grapedjuice/aeri) on a Linux computer, and lets each see and control what the other plays.

Both apps already know how to do this with their own kind: Prism with another Prism, Aeri with its own phone app. PrismBridge is a small daemon that speaks both languages. To Aeri it's a phone, and to Prism it's a computer. Neither app is changed, no audio goes through it, and nothing leaves your network.

- Start a song on the phone and carry on at the computer, or the other way round: same song, same second, same queue, and still paused if it was.
- Do it from Prism, from Aeri, or from the command line.
- See in Prism what Aeri plays, with its buttons, and the reverse.
- The device you leave only stops once the other one plays. If something goes wrong, the music stays where it was.

It's independent of both projects, and new. What was tried on real devices and what wasn't is in [compatibility](docs/compatibility.md).

## Install

You need Linux with systemd, a current stable Rust, and Aeri with **Aeri Link** on. `libsecret` is recommended, so that the pairings are kept in your keyring.

```sh
scripts/install.sh --enable
```

That builds it, puts it into `~/.local/bin`, and starts it for your user. No root needed. There's also an [Arch package](docs/installation.md#arch-linux-pkgbuild).

## Pair

With Aeri: open **Settings › Connections › Aeri on your phone** there and let it show a code.

```sh
prismbridge pair aeri
```

With Prism, in one of two ways. Either needs **Settings › Speakers & TVs › Available for handoff** on in Prism.

```sh
prismbridge pair phone          # to move the music
prismbridge pair phone --live   # also to see and control each other
```

The second one shows a code to type into Prism, under **Pair a device** on the same page. Then switch **Show what plays on your other device** on. Prism will also offer to sync your library with the computer, and say that it couldn't: the bridge doesn't take it.

```sh
prismbridge doctor              # looks for what keeps it from working
```

## Use

In Prism, tap the output under the player and pick the computer, or **Play here** while the computer plays. In Aeri, pick the phone under **Play on**. Or:

```sh
prismbridge transfer            # to wherever the music isn't
prismbridge toggle              # play or pause, on the device that plays
prismbridge next --on phone
prismbridge volume +5
prismbridge status --watch
```

`prismbridge help` lists the rest. Widgets can use [the local socket](docs/ipc.md), with an example for Quickshell.

## Documentation

- [Installation](docs/installation.md), [configuration](docs/configuration.md), [troubleshooting](docs/troubleshooting.md)
- [Compatibility](docs/compatibility.md), and [what it rests on](docs/research/compatibility-matrix.md)
- [Architecture](docs/architecture.md), [decisions](docs/decisions/), [performance](docs/performance.md), [testing](docs/testing.md)
- [Security](SECURITY.md), [contributing](CONTRIBUTING.md), [changes](CHANGELOG.md), [project status](PROJECT_STATUS.md)

## License

[GPL-3.0-only](LICENSE), like Aeri. The protocols were written anew here from the sources of both projects. The test vectors for Aeri Link are Aeri's own.
