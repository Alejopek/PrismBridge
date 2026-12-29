# Architecture

PrismBridge is one process for one user. To Aeri it's a phone, over Aeri Link. To Prism it's a computer, over Prism Connect. In between is a small core that knows neither protocol's messages. Audio never passes through it: what moves is the queue, the place in it and the commands, and each player fetches the music itself.

```mermaid
flowchart LR
    subgraph phone [Android]
        Prism[Prism Music]
    end
    subgraph pc [Linux]
        subgraph daemon [prismbridge daemon]
            PA[prism/ adapter] <--> Core[bridge.rs]
            Core <--> AA[aeri/ adapter]
            D[discovery.rs]
            I[ipc.rs]
            St[store.rs]
        end
        Aeri
        CLI[command line, widgets]
        K[(keyring)]
    end
    Prism <-- "handoff, TCP 47321\nsync link, TCP 47323" --> PA
    AA <-- "Aeri Link, TCP 26541" --> Aeri
    CLI <-- Unix socket --> I
    I --> Core
    St <--> K
    D -. mDNS .- Prism
```

## The parts

| File | What it does |
| --- | --- |
| `model.rs` | Tracks, queues, players and commands, as the core sees them. Which tracks can travel, and how a long queue is cut to what the other side takes. |
| `bridge.rs` | Who asked for what, and the moves between the two. |
| `aeri/` | Aeri Link: SRP pairing, sealed sessions, its messages, and `Desk`, the handle the core uses. |
| `prism/` | Prism Connect: pairing by code, the handoff, the sync link and its live view, and `Phones`, the handle the core uses. |
| `discovery.rs` | mDNS, and which addresses count as local. |
| `store.rs`, `config.rs` | Pairings in the keyring or a private file, and the optional settings. |
| `ipc.rs`, `daemon.rs`, `cli.rs` | The local socket, the process, and the command line. |

Only `aeri/wire.rs` and `prism/wire.rs` know what a message looks like. A new upstream version should change those, and leave the core alone.

## Two rules

**The source stops last.** The device giving its music up is told to stop only once the other one has said that the music is heard there. Taking the queue on isn't enough, as a song can still fail to load. So whatever goes wrong, the music stays where it was, and the price is that both play for a moment.

**Nothing is commanded because of what was seen.** A device is only asked for something because somebody asked for it, on a device or on the command line. State is only passed on to be shown. That is why the two can't set each other off.

```mermaid
sequenceDiagram
    participant P as Prism
    participant B as PrismBridge
    participant A as Aeri
    Note over A: playing
    B->>A: take
    A-->>B: the queue (it plays on)
    B->>P: move
    P->>P: loads and starts
    P-->>B: moved
    B->>A: pause, moved
    A-->>B: ok
```

If the source refuses to stop, the destination is paused again and the move counts as failed. If the source can't be reached, it's tried again for five seconds, and after that the music plays on at the destination: silence on both sides would be worse. The last word of a move can still get lost for good, and then both play until somebody pauses one.

## What is followed, and when

Aeri is connected to for as long as both run. That costs a ping every twenty seconds in each direction, as its protocol asks for. The phone is followed by a held request that it answers when something changes, and only while Aeri is connected or somebody is watching. A phone that stops answering is tried again after 1, 5, 15 and 60 seconds, and then every minute while it's announced on the network. Once it isn't, nothing is sent until it shows up again.

Everything runs on one thread. The answers of either device are only accepted within the session they were asked in.

## Limits

- One phone is in use at a time. More can be paired, and `prismbridge use` picks one.
- Queues are cut to what the other side takes, around the song that's playing: 50 songs before it and 500 after it for Aeri, 2,000 altogether for Prism.
- Connections, message sizes, waiting times and pairing tries are all bounded. See the constants at the top of each file.
