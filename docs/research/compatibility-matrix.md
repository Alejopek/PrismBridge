# Compatibility matrix

What each statement rests on. One mark doesn't stand for another: a simulated peer shows that the bridge does what the source says, and only a real device shows that the application does.

| Mark | Means |
| --- | --- |
| **S** | Confirmed by the upstream source |
| **T** | Passes against the simulated peers in `tests/reliability.rs`, or as a unit test |
| **R** | Seen on the real devices on 2026-12-29 |
| **?** | Should work by the source, but wasn't seen on a real device |
| **no** | Not supported by the bridge |
| **up** | Not possible from outside, because of the application or the system it runs on |

**Sources.** Prism Music `v1.9.1`, commit `6a3a8ec90dea9a9e4d35672803aac067287731aa`. Its paths are below `app/src/main/java/com/prism/music`. Aeri `v0.5.1`, commit `9edd79e2eb8d21ddca6b1c97feac8d15ef797f75`. More detail in [prism-connect.md](prism-connect.md) and [aeri-link.md](aeri-link.md).

**Real devices.** Aeri 0.5.1 on Arch Linux, and Prism Music 1.9.1 on a Xiaomi 2312DRA50G with Android 16, in one Wi-Fi network. What the phone did was read from Android's own media session, and what Aeri did from its MPRIS player, not from the bridge.

## Pairing and connection

| | Marks | Source |
| --- | --- | --- |
| Pair with Aeri by its code | S T R | Aeri `src/airplay/pair.rs`, `src/aerilink.rs` |
| Pair with Prism by the code it shows, found without an address | S T R | `connect/HandoffPeer.kt:195-267`, `connect/Handoff.kt:690-769` |
| Pair with Prism by the bridge's code, for the live view | S T R (address and code typed) | `sync/link/SyncNode.kt:150-163`, `connect/HandoffPeer.kt:288-304` |
| The same by QR code | no | the bridge shows none |
| A wrong code is refused | S T R (by Aeri), T (by Prism, and by the bridge) | `connect/HandoffPeer.kt:195-267` |
| Reconnects after the bridge was restarted | T R | |
| Reconnects after Prism was closed and opened again | T R (1.3 s) | `sync/live/LiveLink.kt:247-340` |
| Reconnects after Aeri was quit and started again | T R (3.1 s, 1.5 s after Aeri listened again) | |
| Reconnects after the phone's Wi-Fi was off, while it played what came from Aeri | R (2 s after the connection was found dead) | |
| Reconnects after the computer slept | ? | |
| Unpairing here ends the connections | T | |
| Another protocol version is refused | S T | `connect/HandoffPeer.kt:195-267` |

## Moving the music

| | Marks | Source |
| --- | --- | --- |
| Phone to computer, from the command line, playing and paused | S T R | `connect/HandoffPeer.kt:268-281` |
| Computer to phone, from the command line, playing and paused | S T R | `connect/HandoffPeer.kt:410-436`, `connect/Handoff.kt:236-264` |
| Phone to computer, from Prism's "Play on" sheet | S T R | `ui/player/PlayerControls.kt:1670-1710` |
| Computer to phone, by "Bring here" in the same sheet | S T R | `ui/player/PlayerControls.kt:1706-1709` |
| Computer to phone, by "Play here" in Prism's player | S T R | `sync/live/LiveLink.kt:526-591` |
| Computer to phone and back, from Aeri's "Play on" | S T R (back in 0.9 s) | Aeri `src/ui/aerilink/place.rs:301-355,594-764` |
| The place in the song is kept | S T R | |
| The order of the queue is kept | S T R (the first four of 51 songs compared) | `connect/HandoffProtocol.kt:17-79` |
| The source stops only after the other one plays | S T R | `connect/HandoffPeer.kt:268-281` |
| A failed move leaves the music where it was | S T R (refused by Android) | |
| Files and stations are refused | S T ? | `connect/HandoffProtocol.kt:17-79` |
| Refused by Aeri during a jam | S T ? | Aeri `src/ui/aerilink.rs:713-744` |
| Playing music to a Prism in the background that's paused, or on a locked phone, by its Play button (`--live`) | S T R (2.1 s and 2.8 s) | refused as a move: `connect/Handoff.kt:236-264`; the button: `connect/Handoff.kt:617-640` |
| The same once Android has ended Prism's player, or without `--live` | up R (refused, and the music stayed) | `playback/PlaybackService.kt:480-485` |
| Prism's fade of 0.84 s as it gives the music away | up R | `connect/Handoff.kt:266-278` |
| Exactly one plays, whatever message gets lost | up | neither protocol answers the last one: `connect/HandoffPeer.kt:268-281` |

## Buttons

| | Marks | Source |
| --- | --- | --- |
| On the phone: play, pause, next, previous, seek, volume | S T R | `sync/live/LiveLink.kt:701-720`, `connect/Handoff.kt:615-655` |
| On the phone: shuffle, repeat | up | not in `sync/live/LiveWire.kt` or `connect/HandoffProtocol.kt:81-95` |
| On Aeri: play, pause, next, previous, seek, volume, shuffle, repeat | S T R | Aeri `src/aerilink.rs:1497-1526,1714-1734` |
| From Prism on Aeri: play, pause, next, previous, seek, volume, a song from the queue | S T R | `ui/player/live/LivePlayer.kt:671-709`, `ui/player/live/AwayPlayer.kt:72-119` |
| From Aeri on the phone: play, pause, next, seek | S T R | Aeri `src/ui/aerilink/there.rs` |
| From Aeri on the phone: previous, volume | S T ? | the same |
| From Aeri on the phone: shuffle, repeat, rating, changing the queue | up | Prism's protocols have none of it |
| With the phone's screen off, while it plays | R | |

## What's shown

| | Marks | Source |
| --- | --- | --- |
| In Prism: Aeri's song, place, volume and queue, and that it's on the computer | S T R | `sync/live/LiveWire.kt:119-160` |
| In Prism: at most 20 songs ahead | up | `sync/live/LiveWire.kt:69-116` |
| In Aeri: that the music is on the phone | S T R | Aeri `src/ui/aerilink/there.rs` |
| In Aeri: the phone under its own name | S T ? | Aeri `src/aerilink.rs:517-552` |
| On the command line and in widgets | T R | [ipc.md](../ipc.md) |
| A second player on MPRIS | no | [decision 5](../decisions/0005-no-mpris-player.md) |

## Networks

| | Marks | Source |
| --- | --- | --- |
| One home network, IPv4 | S T R | |
| Another address after a change of network | T ? | |
| Live view with a VPN on the phone that apps can't go around | up R (with Tailscale, works once Prism is left out of it) | `sync/link/AndroidSyncHome.kt:29-65` |
| Handoff over Tailscale by its IPv6 address | ? | `connect/HttpServer.kt:19-67` |
| Handoff over Tailscale by its IPv4 address | up | `connect/HttpServer.kt:19-67`: `100.64.0.0/10` doesn't count as private |
| Live view over Tailscale | up | `sync/link/AndroidSyncHome.kt:72-89` |
