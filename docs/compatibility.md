# Compatibility

| | Version | How it was checked |
| --- | --- | --- |
| Aeri | 0.5.1 | Real, on Arch Linux, December 2026 |
| Prism Music | 1.9.1 | Real, on a Xiaomi phone with Android 16, December 2026 |
| Aeri nightly (`a5bff24`) | reports 0.5.1 | By its source only |
| Anything else | | Not checked |

Both are used as they come, with nothing changed in them. Another version may well work: each protocol says its own version when a connection opens, and one that doesn't fit is refused rather than guessed at.

## What works

| | Paired with `pair phone` | Paired with `pair phone --live` |
| --- | --- | --- |
| Move the music from the phone to the computer, and back | from the command line, from Aeri, and from Prism's "Play on" sheet | the same, and "Play here" in Prism's player |
| Control the phone from the computer | play, pause, next, previous, seek, volume by steps | the same, and volume to a level |
| See on the computer what the phone plays | when asked | always |
| See in Prism what Aeri plays, and control it | no | yes |

Song, place, queue, order and paused or not go along. The queue is cut around the song that plays if the other side doesn't take all of it. The volume stays each device's own.

Each line's evidence, and the upstream source it rests on, is in [the matrix](research/compatibility-matrix.md). It keeps what was seen on real devices apart from what only passed against simulated ones.

## What doesn't, and why

- **Files on one device, and live stations.** The other device couldn't play them. The move is refused, and the music plays on.
- **Uploads to YouTube Music** may not play on the other side: all that goes along is their id, which only means something to the account they belong to. If they don't, the music stays where it was.
- **Starting the phone once Prism is really gone from it.** With Prism in the background or the phone locked, a move works while Prism's player is still up, which its notification shows, if the phone is paired with `--live`. Without its player, Android gives Prism no sound. The music then stays on the computer, waits on the phone, paused, and Prism's own explanation is shown on the command line; Aeri only says that it couldn't move the music. Paired without `--live`, Prism has to be open or playing. `prismbridge play --on phone` ends without an error even if nothing starts: Prism says that it took the button, not what came of it.
- **Shuffle and repeat on the phone**, from the computer. Prism's protocol has no such buttons.
- **More than about 20 songs ahead** in Prism's view of what Aeri plays. Prism doesn't take more. A move takes the whole queue.
- **Library sync.** Prism offers it to a computer it's paired with for the live view. The bridge refuses it, and Prism then says that syncing went wrong. Nothing is lost by that.
- **Live view with a VPN on the phone** that doesn't let apps go around it, such as Tailscale, unless Prism is left out of the VPN. See [troubleshooting](troubleshooting.md#the-phone-doesnt-show-what-aeri-plays).
- **Live view away from the home network.** Prism only takes the sync link on Wi-Fi or Ethernet with a private IPv4 address.
- **A jam in Aeri.** It refuses to give its queue away or take another while one is on.

## Both at once, for a moment

A device is only told to stop once the other one plays, so for a moment you hear both. Prism then fades out over 0.84 s (`Handoff.kt`, `stepAside`), which can't be made shorter from outside.
