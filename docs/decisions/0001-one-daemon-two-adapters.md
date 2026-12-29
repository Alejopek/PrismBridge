# 1. One daemon with two adapters

Accepted, 2026-12-29.

Prism and Aeri each have a protocol for controlling and handing over playback. They are different ones, and neither application can be changed from here. Something has to speak both.

One Rust process does, with a core that doesn't know either's messages. It runs on one thread, as it only ever waits for the network.

- **Changing Prism or Aeri** would be simpler to use, but needs a fork of either, for good. Ruled out by the brief.
- **MPRIS on the desktop side** needs no pairing, but has no queue and no video ids, so nothing could be handed over.
- **A process for each side** would isolate crashes, and needs a third protocol between them. There is too little here to be worth it.

If a player gets a third protocol, a trait between core and adapters may be worth having. With one adapter for each side it would only be in the way.
