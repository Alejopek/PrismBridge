# 2. The phone's live view goes over Prism's sync link

Accepted, 2026-12-29.

Prism 1.9.1 has three ways to see or control a phone from elsewhere:

| | What it gives | What it costs |
| --- | --- | --- |
| Handoff | Moving the music, single commands, and what plays when asked | A new connection for each |
| Remote for a browser | State as it changes, and control | A code and a cookie over plain HTTP. The phone still can't see or control the computer |
| Live view, over the sync link | State as it changes and control, both ways, in Prism's own player | A pairing meant for syncing a library |

The live view is used. The bridge does the pairing as the computer it is, says in the account check that it's signed out, which Prism allows, and refuses everything about the library. Prism therefore says that it couldn't sync, which looks like a fault and isn't one.

The remote for a browser was turned down for its unencrypted secret, and presenting the bridge as a television because it isn't one. Asking the handoff for the state every few seconds would keep the phone's radio awake.

Whoever doesn't want the sync pairing leaves out `--live`: music can still be moved both ways, and the phone controlled from the computer.
