# Installation

PrismBridge runs as a per-user daemon (`prismbridge daemon`) that bridges playback and controls between Prism Music on Android and Aeri on Linux.

> **Status:** Pairing and moving music work on real devices, with the versions named in [compatibility](compatibility.md). The systemd unit was started with real pairings from a real keyring, connected to both, and came back by itself after being killed. The package was built and looked into, but not installed.

## Arch Linux (PKGBUILD)

`packaging/arch/PKGBUILD` is provided for review, and isn't on the AUR. It builds the default branch of the repository, so it needs this code to be there. Put your name into its first line before publishing it.

Then:

```sh
cd packaging/arch
makepkg -si
```

The package installs:

- `/usr/bin/prismbridge`
- `/usr/lib/systemd/user/prismbridge.service`
- docs under `/usr/share/doc/prismbridge/`

Optional dependency: `libsecret` (provides `secret-tool` for storing pairing keys in the desktop keyring).

## Install script (single user, no root)

Builds in release mode with `--locked`, installs the binary to `~/.local/bin/prismbridge`, and installs the user unit to `${XDG_CONFIG_HOME:-~/.config}/systemd/user/prismbridge.service` with `ExecStart` pointing to the installed binary:

```sh
scripts/install.sh
```

Options:

- `--yes`: overwrite differing existing files without prompting.
- `--enable`: run `systemctl --user daemon-reload` and `systemctl --user enable --now prismbridge.service`.
- `--no-build`: skip `cargo build` and reuse `target/release/prismbridge`.

Without `--enable`, the script prints the commands to start the service manually:

```sh
systemctl --user daemon-reload
systemctl --user enable --now prismbridge.service
```

Make sure `~/.local/bin` is in your `PATH`.

## First pairing

1. Start the daemon if it is not running yet:

   ```sh
   systemctl --user enable --now prismbridge.service
   ```

2. Pair with Aeri (in Aeri, open **Settings › Connections › Aeri on your phone** and choose to pair a phone):

   ```sh
   prismbridge pair aeri
   ```

3. Pair with Prism on Android (in Prism, enable **Settings › Speakers & TVs › "Available for handoff"** on the same Wi-Fi):

   ```sh
   prismbridge pair phone
   ```

   If discovery cannot find the phone, pass its IP address directly:

   ```sh
   prismbridge pair phone 192.168.1.20
   ```

4. Optional — enable the live view and two-way control:

   ```sh
   prismbridge pair phone --live
   ```

   Enter the printed address and code in Prism under **Settings › Speakers & TVs › Pair a device** (choose "Type the code instead"), then switch on **"Show what plays on your other device"** on the same page. PrismBridge does not sync your library, so Prism will say that it couldn't sync, and that it will try again. That is expected. Do not send your sign-in credentials. If you use a VPN on the phone, read [this](troubleshooting.md#the-phone-doesnt-show-what-aeri-plays) first.

5. Check the setup:

   ```sh
   prismbridge doctor
   ```

## Updating

- **Script install:** pull the new commit and re-run `scripts/install.sh` (pass `--yes` to replace the existing binary/unit without prompting), then restart the service:

  ```sh
  systemctl --user restart prismbridge.service
  ```

- **Arch package:** rebuild and reinstall with `makepkg -si`, then run `systemctl --user restart prismbridge.service`.

Existing pairings and settings are kept across updates.

## Removing

To remove what `scripts/install.sh` installed while keeping settings and pairings:

```sh
scripts/uninstall.sh
```

To also delete `${XDG_CONFIG_HOME:-~/.config}/prismbridge` and `${XDG_STATE_HOME:-~/.local/state}/prismbridge`:

```sh
scripts/uninstall.sh --purge
```

If pairings were stored in the desktop keyring, remove them with:

```sh
secret-tool clear application prismbridge type pairings
```

For a package install, remove with `sudo pacman -R prismbridge-git` (stop/disable the user unit first with `systemctl --user disable --now prismbridge.service`).
