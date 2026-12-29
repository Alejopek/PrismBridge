# Troubleshooting

Start with:

```sh
prismbridge doctor
prismbridge logs -f
```

> **Note:** Prism's menus are named here as in English. What was seen on real devices, and what is only known from the sources, is told apart in [the compatibility matrix](research/compatibility-matrix.md).

## Aeri not found

- Check that Aeri is running and listening on `127.0.0.1:26541` (or the address configured in `aeri`).
- If Aeri is not paired yet, `prismbridge doctor` reports it as unpaired. Run `prismbridge pair aeri`.
- If Aeri runs on a non-default address or another local machine, set `aeri = "IP:PORT"` in `config.toml` and restart the daemon.
- When `aeri` is unset, PrismBridge checks `127.0.0.1:26541` first, then `_aeri._tcp.local.` via mDNS.

## Phone not found

- In Prism on Android, turn on **Settings › Speakers & TVs › "Available for handoff"**.
- Confirm the phone and computer are on the same local Wi-Fi network.
- If discovery still misses the phone, pass its address during pairing (`prismbridge pair phone 192.168.1.20`) or set `phone = "192.168.1.20"` in `config.toml`.
- For the live view, Prism only answers while **Settings › Speakers & TVs › "Show what plays on your other device"** is on. It is off at first, and only listed once a device is paired; it sleeps while Prism is closed.

## Wi-Fi client isolation

Some routers and guest networks prevent devices on Wi-Fi from seeing each other's multicast traffic (or reaching each other at all).

- If only multicast/mDNS is blocked, setting `phone = "<phone-ip>"` in `config.toml` lets PrismBridge reach the phone directly.
- If the router blocks unicast traffic between clients too, disable client isolation on the router or move both devices onto a network that allows peer-to-peer traffic.

## Firewall ports

Allow these ports on the local network:

- **TCP `47321`** incoming — Prism Connect handoff (falls back to an ephemeral port if already in use; `prismbridge doctor` prints the active port).
- **TCP `47323`** incoming — Prism live view / sync link (falls back to an ephemeral port if already in use; `prismbridge doctor` prints the active port).
- **UDP `5353`** both ways — mDNS discovery.
- **TCP `26541`** — Aeri Link (loopback by default if Aeri runs on the same machine).

## Android refuses to start playback in the background

*Seen on a real phone (Android 16, Prism 1.9.1).*

Android only gives an app sound while it's on screen, or its player is still up. Prism is stricter, and turns music down whenever it isn't on screen or playing: *"Open Prism on … first"*. If the phone is paired with `--live`, the bridge then hands the music over paused, presses Play, and looks whether it plays. That works with the phone locked, for as long as Prism's notification is there.

Where it doesn't, the music stays on the computer. Aeri only says that it couldn't move it; `prismbridge transfer phone` and `prismbridge logs` say why. Open Prism on the phone and try again, or use "Play here" on the phone itself.

`prismbridge play --on phone` ends without an error in that case, and still nothing plays: Prism says that it took the button, not whether Android let it.

## Prism says that it couldn't sync

This is expected after running `prismbridge pair phone --live`. PrismBridge uses Prism's sync link only for the live view and playback control, and refuses library data replication requests. Do not send your sign-in credentials.

## Locked keyring

At startup, PrismBridge reads pairings from `secret-tool` (if `no-keyring` is `false` and `pairings.json` does not exist). If the keyring is locked or returns an error, the daemon does not treat it as empty (which would overwrite pairings); it logs the error and retries every 10 seconds. Until it works, every command answers that the pairings can't be read yet, and why.

- Unlock your desktop keyring session, or wait until the keyring prompt completes (timeout is 60 seconds).
- If you do not want to use the keyring at all, set `no-keyring = true` in `config.toml` and restart the daemon. Pairings will be stored in `${XDG_STATE_HOME:-~/.local/state}/prismbridge/pairings.json` with mode `0600`.
- Also make sure `secret-tool` (from `libsecret`) is installed and the session D-Bus socket is reachable from the user service.

## More than one network address

If the computer has several interfaces (for example Wi-Fi, Ethernet, VPN, or virtual bridges), PrismBridge excludes loopback and interfaces starting with `docker`, `veth`, `br-`, `virbr`, `vmnet`, `podman`, or `lxc` by default.

To restrict mDNS announcements and incoming connections to a specific interface, set `interfaces` in `config.toml`:

```toml
interfaces = ["wlan0"]
```

If more than one phone is found during `prismbridge pair phone`, pass the desired phone's IP address on the command line.

## The phone doesn't show what Aeri plays

*Seen on a real phone (Android 16, Prism 1.9.1), with Tailscale on.*

The computer can see and control the phone, but nothing appears in Prism, and "Sync now" says *"Your other device didn't answer"*. That is the call from the phone to the computer failing.

A VPN on the phone does this if it doesn't let apps go around it, and Tailscale is one of those. For this link Prism insists on the Wi-Fi itself, and Android then refuses the connection. In the VPN's own settings, leave Prism out of it (in Tailscale 1.70 or later: tap your avatar, **App split tunneling**, and tick Prism), or turn the VPN off while you use this.

To see whether that's the case: `adb shell dumpsys connectivity | grep -o 'bypassable=[a-z]*'` prints `bypassable=false`.

## Tailscale

*Not tested on a real device.* Use the home network if you can.

- **Handoff only** (`prismbridge pair phone`): Tailscale's IPv4 addresses (`100.64.0.0/10`) are refused, by the bridge and by Prism alike, because they aren't private addresses. Its IPv6 addresses (`fd7a:115c:a1e0::/48`) are accepted by both, going by their source. mDNS doesn't cross Tailscale, so name the phone's address in `config.toml`: `phone = "fd7a:115c:a1e0::…"`.
- **Live view** (`prismbridge pair phone --live`): doesn't work over Tailscale. Prism's sync link asks for a home network's IPv4 address.
