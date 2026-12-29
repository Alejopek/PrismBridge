# Security

## What's protected, and how

- **Pairing** always takes a code that one device shows and that's typed on the other. The bridge has no way around it. A code is used for one try. Five wrong ones call the pairing off, and the command says so. Stopping the command does too.
- **Connections** to both sides are encrypted and authenticated by their own protocols: SRP-6a, HKDF-SHA512 and ChaCha20-Poly1305 for Aeri Link, X25519, HKDF-SHA256, HMAC-SHA256 and AES-256-GCM for Prism Connect. The primitives come from the RustCrypto and dalek crates. SRP-6a is put together here from big integers, as Aeri Link defines it, and checked against Aeri's own test vectors.
- **Keys** are kept in the desktop's keyring, or in a file that only you can read. They're never logged, and the systemd unit leaves no core dumps, which would have them inside. A daemon that's started by hand and crashes may.
- **Removing a pairing** ends its open connections at once. `prismbridge unpair` forgets it here, so remove the bridge on the other device too.
- **The network**: devices found over mDNS are only called at private addresses. Callers from any other address are hung up on, and so is everybody while no phone is paired or being paired. TCP 47321 and 47323 still listen on every interface, so keep your firewall. `interfaces` in the settings narrows down which ones are answered on.
- **Strangers on the network** can't do anything without a key or the code. There's only room for a few callers at a time, and those that haven't proved who they are make way for others. Somebody on your network who floods the bridge can still delay your phone, or spoil a pairing.
- **The local socket** can only be used by your own user. Any program that runs as you can use it, as it can your player.
- **Your library**: the bridge refuses Prism's library sync and its sign-in. It never asks for a YouTube account or cookies. It doesn't phone home, and has no telemetry.

Whoever holds a pairing key can control playback and read the queue, but not hear the music or reach the account.

The arithmetic of SRP isn't constant-time. An attacker would have to time it over the network within one use of a code that lasts two minutes.

## Reporting a problem

Please don't put something that can be exploited into a public issue. If the [repository](https://github.com/Alejopek/PrismBridge)'s Security tab offers to report privately, use that. If it doesn't, open an issue that only asks for a way to reach the maintainer.

Only the latest version gets fixes.
