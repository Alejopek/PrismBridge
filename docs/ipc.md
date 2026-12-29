# The local interface

The command line and desktop widgets talk to the daemon over a Unix socket, `$XDG_RUNTIME_DIR/prismbridge.sock`. Only your user can open it: its mode is `0600`, and the daemon also checks the uid at the other end. There is no network interface for this.

Both sides write one JSON object per line. A line can be at most 64 KiB. A connection may carry several requests, one after another, and up to 32 connections are served at once.

## Requests

| Request | What it does |
| --- | --- |
| `{"do":"status"}` | How things are now. |
| `{"do":"watch"}` | The status now, and again whenever something in it changes, until you hang up. |
| `{"do":"transfer","to":"phone"}` | Moves the music. `to` is `phone` or `desktop`. Without it the music goes to wherever it isn't. |
| `{"do":"press","command":"play","value":null,"on":"desktop"}` | Presses a button. Without `on`, on the device that is playing. |
| `{"do":"pair-aeri","code":"123456"}` | Pairs with Aeri by the code it shows. |
| `{"do":"pair-phone","address":"192.168.1.20"}` | Pairs with Prism by the code it shows. `address` is optional. Answers `{"event":"code-wanted"}` first, and then waits for `{"do":"code","code":"123456"}`. |
| `{"do":"pair-phone","live":true}` | Pairs by a code of the bridge's own. Sends `{"event":"code","code":"…","address":"…"}`, and again whenever the code changes. Hang up to stop. |
| `{"do":"unpair","what":"aeri"}` | Forgets a pairing: `aeri`, or a phone by its id or name. |
| `{"do":"use","phone":"…"}` | The phone to use, by its id or name. |

`command` is one of `play`, `pause`, `toggle`, `next`, `previous`, `seek`, `volume`, `shuffle` and `repeat`. `value` is always a string: seconds for `seek` and percent for `volume`, or a step with its sign (`"+10"`, `"-5"`), and `off`, `all` or `one` for `repeat`. Prism's protocol has no shuffle or repeat, so those only work on the desktop.

## Answers

What was asked and done is answered with `"ok": true`. Otherwise:

```json
{"ok":false,"code":"offline","error":"Aeri can't be reached. Is it open, with Aeri Link on?"}
```

`error` is for people, and may change. `code` is for programs: `busy` (a move is under way), `nothing-playing`, `stays-there` (a file or a live station, which the other device can't play), `not-paired`, `offline`, `refused`, `not-started` (it took the music, but never came to play it), `silent` (no answer in time), `unsupported`, and `failed` for anything else.

## The status

```json
{
  "ok": true,
  "version": "0.1.0",
  "active": "desktop",
  "aeri": {
    "state": "connected",
    "detail": "0.5.1",
    "shows_phone": false,
    "playing": {
      "id": "aaaaaaaaaaa", "title": "A song", "artist": "Somebody", "album": "An album", "art": "https://…",
      "playing": true, "loading": false, "position": 61000, "duration": 180000,
      "volume": 90, "repeat": "off", "shuffle": false
    }
  },
  "phone": { "id": "…", "name": "My phone", "near": true, "live": true, "connected": true, "playing": null },
  "phones": [ { "id": "…", "name": "My phone", "live": true, "near": true } ],
  "unpaired": [ { "name": "Another phone", "address": "192.168.1.21" } ],
  "ports": { "handoff": 47321, "live": 47323 }
}
```

- `active` is the device meant when a request names none.
- `aeri.state` is `unpaired`, `away` or `connected`. `detail` is the reason it's away, or Aeri's version.
- `phone` is the one in use, or `null`. `near` says that it's on the network. `connected` says that its live view answers.
- `playing` is `null` when nothing plays or it isn't known. `position` and `duration` are in milliseconds, and `position` was right when the line was sent: add the time since then yourself while `playing` is true. It isn't sent again every second.
- A phone paired without `--live` isn't followed. `status` asks it then, and gets only the title, artist, position, duration, volume and whether it plays. `watch` doesn't ask it.
- A phone paired with `--live` is followed while Aeri is connected or somebody watches.
- Any field may be missing or `null`, and later versions may add more.

## From a Quickshell widget

```qml
import QtQuick
import Quickshell
import Quickshell.Io

Socket {
    property var status: null

    path: Quickshell.env("XDG_RUNTIME_DIR") + "/prismbridge.sock"
    connected: true
    onConnectedChanged: if (connected) { write('{"do":"watch"}\n'); flush() }
    parser: SplitParser { onRead: line => status = JSON.parse(line) }
}
```

Press buttons over a second connection, or run `prismbridge transfer`, `prismbridge toggle` and the like. The daemon doesn't add a player to MPRIS, because Aeri has its own there already.

From a shell:

```sh
prismbridge status --json --watch
```
