# Aeri Link v1 on Linux — implementing the phone endpoint

Research date 2026-12-29. Static inspection only. No upstream builds, live pairing, packet captures or installed-binary tests. **Recommendation (inferred)** — connect directly to Aeri on loopback, pair under a new persistent phone ID, and offer only playback capabilities. Use Link for actual IDs, queue control and transfers. MPRIS can cover a subset of local transport controls. Whether Prism itself can supply every required operation is outside this Aeri-side verdict.

## Evidence key

Unless marked **inferred**, **recommendation** or **unknown**, the behavior below is confirmed by the cited source. Citations apply to the paragraph, table row or code block alongside them. These path aliases include the revision and resolve from the respective repository roots.

- **D** (default for Rust and desktop paths) = `aeri` tag `v0.5.1`, commit `9edd79e2eb8d21ddca6b1c97feac8d15ef797f75`. **N** = `aeri` HEAD `a5bff248e6b099e1e8a62af447431a650c0f5d40`. Both report package version 0.5.1, GPL-3.0-only (D/N `Cargo.toml:1–6`, package).
- **M** (all Kotlin paths) = `aeri-mobile` commit `c9af8ad12fbec2ef4bd1d4a78e0bb67cd267a416`, GPL-3.0 (M `README.md:303`, license).
- `L` = `src/aerilink.rs`, `C` = `src/airplay/pair.rs`, `T` = `src/aerilink/tests.rs`, `G` = `src/aerilink/ledger.rs`, `U` = `src/ui/aerilink.rs`, `P` = `src/ui/aerilink/place.rs`, `R` = `src/ui/aerilink/there.rs`. `N L` etc. refer to those paths at nightly.
- `M/Name` = `link/src/main/kotlin/io/github/grapedjuice/ytmrs/link/LinkName.kt`, `MT/Name` uses `test` instead of `main` and `LinkNameTest.kt`. `A/Name` = `player/src/main/kotlin/io/github/grapedjuice/ytmrs/player/link/LinkName.kt`. For example `A/Session` is the Android player integration.
- **Phone** means the connecting endpoint (PrismBridge), **desktop** the listening Aeri process. JSON examples show literal keys and types. Strings in angle brackets stand for substitutions. Omit comments and whitespace when reproducing test vectors.

## 1. Finding the desktop on this host

Enable Settings → Connections → Aeri Link (off by default), then use its Show code button for a new pairing (U:1380–1399 `settings`). Aeri gets its persistent desktop ID from its ledger. The IPv4 listener tries `0.0.0.0:26541` four times with 250 ms after each failure, then binds port 0. The GUI lists private addresses, adding `:port` only for a nondefault port. Listening and advertising are concurrent. (D `PRIVACY.md:20`, Aeri Link, U:409–443 `sync_phones`, L:58–65,804–840,887–900 `run/bind/advertise`.)

**Same host is accepted.** After TCP accept, the only IP check is `nearby(peer.ip())`. IPv4 loopback (including `127.0.0.1`), private (10/8, 172.16/12, 192.168/16) and link-local (169.254/16) pass. A connection sourced from the machine's own private LAN address passes too. There is no subnet comparison, adapter check or exclusion for self. Public IPv4 and CGNAT 100.64/10 including Tailscale addresses in that range fail and are dropped before greeting. The helper also handles IPv6 but this listener is IPv4 only. (L:832–840,968–990 `bind/accept`, D `src/sources.rs:382–389` `nearby`, T:121–131 `only_this_network_is_nearby`.)

mDNS service `_aeri._tcp.local.`, instance sanitized computer name truncated to ≤60 UTF-8 bytes, host `aeri-<desktopID>.local.`, actual TCP port, TXT `v=1`, `id=<desktopID>`, optional `a=<comma-separated IPv4s>` when nonempty. Aeri requests automatic address records and disables IPv6 and loopback V4 in the mDNS daemon. Exact records seen on a specific machine are **unknown**. The explicit TXT/UI list is rebuilt on changes checked every 5 s, up non-point-to-point IPv4 interfaces only, unique private addresses, at most eight. Main route IP (UDP connect to 192.0.2.1 port 9 for local address lookup) first. Exclude case-insensitive name prefixes `vethernet virtualbox vboxnet vmware vmnet virbr docker podman br- veth` unless main. (L:83–87,781–800,842–941 `computer_name/addresses/way_out/reachable/advertise/advert_says/Advert::new/drop`.)

Android checks TXT version and ID, combines resolved IPv4 and TXT `a`, filters to private addresses and takes eight distinct, prioritizing last success then nearby. Its manual parser accepts dotted IPv4 optionally followed by a port. Connection attempts stagger by 250 ms, 5 s connect timeout, first valid greeting wins. (A/Discovery:163–180 `computer`, M/Address:15–46 `parse/all/ordered`, M/Connection:147–152,171–220 `greet/first`.)

**Recommendation** — dial `127.0.0.1:26541` first, allow a configured port and use the advertised or UI port on loopback when available. No LAN advertisement is required to accept TCP. Authenticate the peer even locally. Automatic discovery of a changed port on a host without usable multicast or a listed address is **unknown**.

## 2. Connection envelope and pairing

On **each** TCP connection both sides write then read exactly `41 45 52 49 01` (ASCII AERI plus one binary byte). Each message is `u32_BE(json_byte_count) || UTF8(JSON object)`. No delimiter, BOM or newline needed. Desktop accepts 1–4096 bytes before encryption and 1–1,048,576 after, subject to valid object parsing (Android minimum 2). Binary JSON fields use standard padded Base64. The first phone object selects `pair` or `open` with numeric integer `v:1`. Bad preamble, version, malformed required fields, non-object, invalid lengths or failed authentication can simply end the stream. Plain `{"t":"no","code":"busy"}`, `closed`, `tries` or `unpaired` ends this attempt. These are unauthenticated, so retain existing credentials. (L:40–41,64–82,1010–1021,1079–1159,1287–1333 `turn_away/serve/frame/object/hear_plain/refuse/bytes/same_version/Ear/Mouth`, M/Connection:41–42,108–145,333–362 `PlainWire/fill/readNow`.)

IDs are exactly 16 lowercase ASCII hex digits. Generate a fresh identity once from eight random bytes. Desktop cleans phone names by stripping controls and directional marks, trimming and taking 40 characters, using `Phone` if absent, non-string or empty. Code is six ASCII decimal digits including leading zeros. Show the normal desktop pairing dialog and use its current code, valid for 120 s, five attempts per code. The initial lookup checks time. Tries are counted just before sending M1. Final consumption checks the same code serial, so closing/replacing the dialog or another successful pairing invalidates it. There is no second wall-clock expiry check at M2. (L:101–103,115–118,459–486,731–736,748–760,770–779,797–800,1152–1159 `valid_id/code/count_try/use_code/new_code/drop_code/digits/phone_name`, U:437–443 `sync_phones`, D `src/sources.rs:813–816` `shown`, M/Crypto:42–50 `newId`.)

### SRP-6a transcript

The phone is the **SRP server** and **TCP client**. Use RFC 5054 3072-bit N, generator 5. `min` is unsigned big-endian without sign or excess leading zeroes, `pad` left-pads to 384 bytes, `int` reads unsigned big-endian. `H` is SHA-512 over concatenated raw bytes. Quoted constants are ASCII. `HK` is HKDF-SHA512(ikm, salt, info) yielding 32 bytes, i.e. first 32 bytes of HMAC-SHA512(HMAC-SHA512(salt, ikm), info || 0x01). (C:69–139,160–165 `group/h/pad/srp_client/derive`, M/Crypto:18–100,138–162 `LinkCrypto/PairServer.prove`, L:62–63,1195–1226 `USER/pair_key/pair_phone`.)

N in hexadecimal, concatenate the eight rows (C:69–84 `N_3072/group`, M/Crypto:26–37 `N/G`).

```text
FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DD
EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED
EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F
83655D23DCA3AD961C62F356208552BB9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B
E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF6955817183995497CEA956AE515D2261898FA0510
15728E5A8AAAC42DAD33170D04507A33A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7
ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864D87602733EC86A64521F2B18177B200C
BBE117577A615D6C770988C0BAD946E208E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF
```

The SRP inputs and outputs follow C:113–139 `srp_client`, M/Crypto:138–162 `PairServer.prove` and L:1195–1198 `pair_key`.

```text
I = "aeri-link"
salt = random(16)                 b = int(random(32))  [phone]
x = int(H(salt || H(I || ":" || six_digits)))
v = 5^x mod N                     k = int(H(min(N) || pad(5)))
B = (k*v + 5^b) mod N
a = int(random(32))               A = 5^a mod N        [desktop]
u = int(H(pad(A) || pad(B)))
S_phone   = (A * v^u)^b mod N
S_desktop = ((B - k*5^x) mod N)^(a + u*x) mod N
K = H(min(S))
M1 = H((H(min(N)) XOR H(min(5))) || H(I) || salt || min(A) || min(B) || K)
M2 = H(min(A) || M1 || K)
pairKey = HK(K, ASCII(phoneID || desktopID), "aeri-link pair")
```

Send in this order, all **plain**. Binary placeholders are Base64 of the bytes just defined. (L:1200–1241 `pair_phone`, M/Connection:237–294 `LinkPairing.pair`, M/Crypto:138–162 `PairServer`, C:113–139 `srp_client`.)

1. Phone → desktop `{"t":"pair","v":1,"id":"<phoneID>","name":"PrismBridge","salt":"<16 bytes>","B":"<min(B)>"}`. Desktop requires 1–384 bytes B, rejects B mod N = 0 or u = 0. `closed` means no available code, `tries` exhausted.
2. Desktop → phone `{"t":"pair","v":1,"id":"<desktopID>","name":"<computer>","A":"<min(A)>","M1":"<64 bytes>"}`. Check version and ID format, A length 1–384, A mod N ≠ 0, u ≠ 0. Verify all 64 bytes of M1 using a constant-time comparison. On failure close without sending a proof.
3. Phone → desktop `{"t":"pair","M2":"<64 bytes>"}`. Desktop verifies, consumes code, persists phone. Wrong proof or save failure ends without success. A superseded code can return `closed`.
4. Desktop → phone `{"t":"pair","ok":true}` then shutdown. Only now persist pairing. Start a fresh TCP session. Android retries unreachable addresses once after 1 s, never automatically retries a wrong proof.

Desktop vault entry `link` contains a list of `{id,name,key,added,last_seen,share_sources,sources_since}`, key Base64 of pairKey, added and sources_since Unix ms, last_seen Unix seconds, initially false/0 for sharing. Re-pairing replaces the matching ID and drops its session, rolling back the saved list on failure. Aeri uses a credential store with a private-file fallback. The phone keeps its own ID separately and stores computer ID/name, addresses, paired time, sharing flags/times and the 32-byte key in its own vault. **Recommendation** — use an independent credential store, erase transient secrets, never read Aeri's store. (L:120–136,434–457,490–511,1225–1239 `Phone/load_phones/save_phones/add_phone/known/pair_phone`, D `PRIVACY.md:20` Aeri Link, A/Store:28–48,90–115 `Computer/Kept/LinkStore`, A/Session:395–415 `pair`.)

## 3. Authenticated sessions

After the preamble send `{"t":"open","v":1,"id":"<phoneID>","n":"<nonce>","e":"<public>"}`. Desktop replies with the same shape and its own values, or `no/unpaired` for an unknown phone. Verify the saved desktop ID and version. Each side independently samples 32-byte `n` and 32-byte secret `r`. Use the same group and encoding as above. (L:1245–1277,1361–1384 `half/meet/session_keys/open`, M/Crypto:107–112,164–180 `sessionKeys/OneTime`, M/Connection:449–473 `open`.)

```text
e = pad(5^int(r) mod N)                     // exactly 384 bytes
E = int(peer_e) mod N                       // reject 0, 1, N-1
dh = pad(E^int(r) mod N)
ikm = pairKey || dh                         salt = phone_n || desktop_n
p2d = HK(ikm, salt, "aeri-link p2d" || phone_e || desktop_e)
d2p = HK(ikm, salt, "aeri-link d2p" || phone_e || desktop_e)
```

Use raw exchanged bytes in the KDF. From here encrypt **the entire framed stream including its four-byte length** with ChaCha20-Poly1305. Phone writes p2d, reads d2p. Split each frame into consecutive 1–1024 byte chunks. For each write `u16_LE(chunk_len) || ciphertext[chunk_len] || tag[16]`. AAD is exactly those two transmitted length bytes. Nonce = four zero bytes then `u64_LE(block counter)`. Independent per-direction counters start at zero for each new session and advance once per block including hello. No nonce on wire. Buffer incomplete blocks and parse concatenated verified plaintext as frames. Abort on tag failure. Android enforces 1–1024, desktop's reader accepts the u16 length without that explicit bound. (C:142–165,183–213 `Cipher::with/seal/open/nonce`, L:1287–1333 `Ear/Mouth`, M/Crypto:187–232 `BlockCipher`, M/Connection:312–361 `fill/read/readNow`.)

Each sends encrypted hello first, then reads. Example bridge offer for full playback support:

```json
{"t":"hello","app":"mobile","ver":"<bridge version>","name":"PrismBridge","now":1798502400000,"caps":["remote","play","speed","come","control"]}
```

Desktop uses `app:"desktop"`, package `ver` string, computer name, Unix ms `now` and those five caps followed by `sound`, `hidden` and, only if enabled for that phone, `sources`. Desktop waits for `t:"hello"` ignoring earlier objects, Android requires it first. Desktop ignores app/ver, defaults name as above, reads only string array members (default empty), `now` i64 default 0, and computes phone clock lead as phone now minus local Unix ms at receipt. Android defaults hello strings empty, now 0. Handshake success requires the encrypted hello. A proven new session supersedes an old session for the same ID. Forgetting, changing source sharing or disabling Link closes it. (L:514–540,609–630,696–729,1361–1425 `begin/end/forget/share_sources/open/talk`, G:46–75 `Kind`, M/Wire:235–241,464–473 `hello/read`, A/Session:860–882 `open/serve`.)

- Capabilities are an intersection. `remote` enables desktop state/tick, queue requests and commands from phone. `play` enables phone give/take. `speed` declares speed-aware extrapolation. `come` also needs play. `control` needs remote **and** play and enables reverse commands, phone state/tick, queue replies and answers. Offer just `["remote","speed"]` for a controller. Omit all ledger kinds. (L:1335–1349,1396–1403,1454–1488,1564–1596 `Caps/open/speak/ask`.)
- Desktop allows eight total connections, four still proving/pairing, one expensive computation at a time. Overflow gets preamble and plain `no/busy` with a 1 s drain budget while fewer than 16 tasks are open, else close. A single 10 s deadline covers greeting through pairing or both hellos. Desktop allows 30 s per encrypted write, 45 s per incoming complete message, up to 32 requests waiting for UI per phone and 32 MiB queued outgoing text before disconnection. Oversized UI sends are dropped. (L:67–100,192–196,591,653–662,968–1021,1079–1102,1182–1193,1326–1332,1438–1450 `Session::send/Link::send/accept/turn_away/serve/compute/Mouth::say/listen`.)
- Either direction sends `{"t":"ping"}` after 20 s without writing. Any complete valid object supplies traffic. No pong. Android sets a 45 s socket read timeout and also sends a due ping after waking on inbound traffic. There is a separate UI probe described below. (L:1438–1489,1564–1571,1623 `listen/speak/ask`, M/Connection:309–310,376–405 `Timing/run`.)

### Shared known-answer fixtures

D T:8–17,56–95 `pairing_comes_to_the_numbers_both_apps_test_with/a_sessions_keys_come_to_the_numbers_both_apps_test_with` and MT/Crypto:18–83 `aPairingComesToTheSharedNumbers/aSessionComesToTheSharedNumbers`. All byte values below are hex. `xx*32` means the byte repeated 32 times. Digest lines use SHA-256 of raw bytes. Prefixes are the first 32 bytes only. Fixtures transcribed, not executed.

```text
code "123456"  phone "0011223344556677"  desktop "8899aabbccddeeff"
salt 000102030405060708090a0b0c0d0e0f  a 11*32  b 22*32
SHA256(B) 40ac0da8f0a28cc6a3e360fee68f75a55b4ae8fdcf01531c54b3888850edd78d
SHA256(A) 554d1db9c9d367c73c139993a6aec6bc5f4d7ab233f954bb85067f7fdee8c4b2
K prefix  7b645c2a1bcbd67265c3f6139c197d7b621092d6b1302047627694d41b6aa64a
M1 prefix eb4f4e5fee9e7a138610df6520672548a5aee37c293923397d6298ffff5a84a6
M2 prefix 77daea6c7a090b32481bdf7a02be37b29d5b0c8419efdff2164d10558c10863b
pairKey   65fb1893de20b7f1cbc3d4d89b2bcd0f734ff969eea0aeebba23d8f51037062f
phone_n 33*32  desktop_n 44*32  phone_r 55*32  desktop_r 66*32
SHA256(phone_e)   c7ac69fd376724c8b5be30200a591214821fcf205b32f11efd219a6b8fad658a
SHA256(desktop_e) 8fb0520db914542a1febb9e0b2d93efdd4e96777d7b90260d71cc71bb730c291
SHA256(dh) 547672820450b3ece94457880bf94eba3e984af5956a06e582516eaa278666b1
p2d 2de1e1b60143289d2b32426a06a19f834a2a29271eed2560490cb06cc1040583
d2p fcc4c927693e988b5784fdb5a16281f3ea983d2dfc995af7bead11fbd012732b
framed {"t":"ping"} sealed at counter 0
p2d 100003e0afdc1310cbc3d601a372c994e6887ce6a49cf6ec0c7311d306b930a90e15
d2p 1000822af3d1730b69232d3143d1b8f49dc0bab9a7486d660211ac9debe74c785730
next p2d frame {"t":"x","p":"<1500 lowercase a characters>"} counters 1,2
1556 sealed bytes SHA256 476da677b2fb402ba5924d5ceb404b7945e14813cae7336a5f831dd2f8a10026
```


## 4. Application messages and track schema

Use one object per frame. `t` is a string. Extra keys are generally ignored. Unknown types, unnegotiated operations and missing request numbers usually disappear silently. Exceptions include overloads by field presence (`queue` with `items` and `give` with `n`), and malformed numbered `cmd` or `give` yielding `no/bad`. Invalid phone state or tick is ignored. A malformed `give` answer with valid `re` is treated by desktop as a refusal. Pings never reach the UI. (L:1564–1625 `ask`, U:671–745 `on_phone`, M/Wire:464–528 `read/ask/command`.)

Each direction numbers its **own** `cmd`, `give` requests and `take` from 1, incrementing per session. Use positive integers fitting a signed 64-bit Long (desktop parses u64 and also accepts zero, Android requires positive requests). Responses copy the request number, even when both directions have the same number in flight. `{"t":"ok","n":1}` = handled, `{"t":"no","n":1,"code":"bad"}` = refused. `take` success returns `give` with `re` instead. For `no`, n may be absent on read, missing code defaults empty. Desktop ignores unnumbered refusals, Android handoff also accepts an unnumbered refusal. Desktop limits received code to 40 sanitized characters. After answering including refusals advance `state.cmd` to max(previous, n) and force state when applicable. It is a processing watermark, never proof of sound. (U:78–83,241–260,636–641,708–745 `next_number/answered/news/on_phones/on_phone`, L:1566–1594 `ask`, A/Remote:87–105 `next/ask`, A/Answers:187–213 `hear/answer/dealtWith`, A/Moves:145–172 `give/toPhone`, M/Wire:483–504 `read/ask`.)

### Track

Minimal phone track and full shape (T:1021–1037 `song/a_song_is_the_same_to_both_apps`, D `src/model.rs:58–85` `Track`). A valid ID is case-sensitive `[A-Za-z0-9_-]{11}`. Use real metadata when available.

```json
{"id":"dQw4w9WgXcQ","title":"Example","artists":[],"thumbs":[]}
```

| Key | Wire type and rule |
|---|---|
| `id`, `title` | Required strings. ID is the YouTube video ID. |
| `artists` | Required array of objects `{"name":"<string>","id":null}`. Link name required, browse ID optional string or null. |
| `album` | Optional link object or null. |
| `thumbs` | Required array of `{"url":"<string>","width":120,"height":120}`. Dimensions required u32. |
| `duration` | Optional u32 **seconds** or null, capped at 86,400 by desktop for incoming tracks. |
| `track_nr`, `plays` | Optional u16 and u64 respectively or null. |
| `music_video`, `video`, `explicit` | Optional booleans, default false, omitted when false. |
| `stands_for` | Optional alternate video ID string or null, validated if present, omitted by desktop when absent. Android encoder omits it. |

D `src/model.rs:3–8,51–85` `Thumb/Link/Track`, L:1662–1665 `track`, D `src/jam.rs:339–364` `peer_track/is_video_id/youtube_image`, M `jam/src/main/kotlin/io/github/grapedjuice/ytmrs/jam/JamWire.kt:152–217` `encodeTrack/decodeTrack`. Desktop drops thumbnail URLs unless literal `https://` with ASCII alphanumeric/dot/hyphen host equal to or a subdomain of `ytimg.com`, `googleusercontent.com` or `ggpht.com`. Android emits at most two eligible images sorted by increasing area. A local-only track may be unavailable to the other side. Treat it as untransferable.

## 5. State, clocks and queue

With `remote`, desktop pushes a full state on connection, significant change or after answering. With `control` the phone can push its own state. No state poll or subscription message is required. Example state with the non-default speed field shown (L:208–225,1454–1489,1667–1700 `State::text/speak/or/there`, U:908–970 `tell_state/tell_nothing_plays`, M/Wire:308–329,539–557 `state/tick`):

```json
{"t":"state","track":{"id":"dQw4w9WgXcQ","title":"Example","artists":[],"thumbs":[]},"index":0,"count":1,"playing":true,"loading":false,"pos":12500,"dur":210000,"liked":false,"disliked":false,"repeat":"off","shuffle":false,"volume":0.7,"jam":null,"queue":17,"speed":1.25,"cmd":0}
```

- `playing` required bool. Desktop emits all other fields except `speed` at 1×. Desktop receiving phone state defaults missing/null `track` to none, `index,count,pos,dur,queue,cmd` to 0, `loading,liked,disliked,shuffle` false, `repeat` to `"off"`, `volume,speed` to 1, `jam` to none. Invalid non-null typed fields reject the whole phone state. `index,count` are unsigned whole-queue play-order index (zero-based) and count. Count ≤100,000 incoming, index < count except index = count = 0 with no track. `queue` opaque unsigned revision, `cmd` unsigned watermark. Jam is null, `"host"` or `"guest"`. Desktop flags only guest and treats other strings as non-guest. Android treats any string as a jam, host only for `"host"`. (L:1627–1700 `index/number/flag/or/there`, M/Wire:308–327,539–557 `state`.)
- `pos` and `dur` are elapsed and total **ms** (0 duration unknown). Send nonnegative integers. Desktop reads nonnegative numbers truncated and capped at 604,800,000 ms, including seek, give and tick. `volume` number 0–1, sent to hundredths. `repeat` one of `off/all/one`. Desktop accepts phone `speed` 0.5–2×, emits thousandths. Android emits hundredths, accepts 0.1–10× else 1, clamps received volume, defaults unknown repeat off, negative state times to zero, unreadable track to null. (L:1639–1659 `position/volume/speed/repeat`, D `src/audio/tempo.rs:22–23` `MIN_SPEED/MAX_SPEED`, U:936–960 `tell_state`, M/Wire:305–327,539–557 `state`.)
- Desktop uses paused resume point, buffering start point or current audio position. Playing excludes buffering. Loading includes buffering and a playing position stuck for ≥500 ms, so both flags can be true. Duration prefers audio status then track seconds ×1000. State publication compares body plus extrapolated drift (≥1000 ms), counting actual speed only if all phones support it. Play/pause and seek can wait up to 400 ms to settle. Updates coalesce with ≥100 ms between state sends. `{"t":"tick","pos":12500}` sends current audio position every 5 s while audio status says playing, reset by state. No track ID or timestamp in tick. (D `src/ui/playback.rs:984–996` `current_at/video_offset`, `src/ui/lyrics_ask.rs:22` `STALLED`, U:42–48,113–134,251–260,433–435,918–960 `Told::holds/Got::to/news/sync_phones/tell_state`, L:91–94,1454–1489 `speak`.)
- Anchor each state/tick at local monotonic receipt. Add elapsed ms × speed only while playing and not loading, cap at known duration. Hello wall clocks are for the ledger. While showing a phone, desktop reports **empty local state** (null track, zero index/count/pos/dur/queue, false flags, off, own volume, null jam, still per-connection cmd) and an empty queue. (R:84–98,173–177 `View::hear/tick/counted`, U:376–393,681–705,899–905,965–970 `nothing_plays/on_phone/queue_for_phones/tell_nothing_plays`.)
- `{"t":"queue"}` asks either way, no n. Answer `{"t":"queue","queue":17,"first":0,"items":[...]}` with revision matching state, unsigned absolute starting index and ordered Track array. No count in answer or paging parameters. Default window [max(0,index−50), min(count,index+501)), at most 551. Desktop cuts the serialized prefix to 983,040 bytes counting one extra byte per item. Android reserves 256 bytes. Desktop accepts ≤1000 phone rows, first ≤100,000. Skip invalid rows preserving each original absolute index. An absent `items` requests a queue. Without control, desktop treats even a queue containing items as a request if remote is active. (U:42–52,395–404,899–905 `songs/queue_for_phones`, D `src/ui/queue.rs:1151–1158` `around`, L:1588–1589,1702–1712 `ask/songs`, A/Answers:177–185 `tellQueue`, M/Wire:341–355,459,476–482 `queue/read`.)
- Desktop hashes ordered IDs with Rust DefaultHasher plus index/100 integer bucket when count >550, shifts right 11 to 53 bits. Android uses its own rolling hash with same bucket and width. **Inferred** — any stable nonnegative revision changing with order and window suffices. Request on change while visible. Desktop re-requests when revision/current ID disagree, throttling repeated or outstanding requests for 5 s, and defers while awaiting a queue edit's watermark. (U:360–373 `queue_number`, A/Places:40–52 `number`, A/Remote:182–187 `askQueue`, R:533–571 `hear/songs/wants_songs`, P:534–539 `sync_place`.)

## 6. Commands and answering the desktop

Both directions use `{"t":"cmd","n":1,"k":"play"}` plus fields below. `remote` permits phone → desktop. `control` permits desktop → phone. All fields below required unless marked optional. Desktop operations are in L:1497–1526,1714–1734 `cmd_message/probe_message/cmd`, U:713–745,767–841 `on_phone/on_phone_cmd`, D `src/ui/actions.rs:202–239` `apply` and `src/ui/seek_wheel.rs:206–209` `seek_length`. Android parallels these in M/Wire:248–305,509–529 `cmd/command` and A/ControlPart:166–296 `setVolume/run/act/ask/add/play/hand`.

| `k` | Other fields | Effect or refusal |
|---|---|---|
| `play`, `pause` | Pause optional `moved` bool default false | Set transport. Only with control does moved true mean transfer completed. |
| `next`, `prev` | none | Normal next/previous, previous can restart current. |
| `seek` | `pos` ms | Absolute, bounded by known length. Desktop `empty` if no current track or no positive length. |
| `volume` | `value` number 0–1 | Set player volume. Android reference targets cast or music stream. |
| `shuffle` | none | Toggle. No boolean setter. |
| `repeat` | `value` string `off/all/one` | Set mode. |
| `like`, `dislike` | `value` bool | Set/unset rating of current song, `empty` when unavailable. Potential library changes. |
| `jump` | `index` unsigned, `id` string | Play only if ID still there, no-op at current. |
| `remove` | `index` unsigned, `id` string | Must match and cannot be current. |
| `move` | `from,to` unsigned, `id` string | Source must match, destination within queue, final index. Stale/invalid queue operations above give `moved`. |
| `add` | `track` Track, optional `next` bool default false | True = play next. False = enqueue according to desktop's up-next preference, possibly starting an empty queue. Explicit-content policy can ignore an add even with ok. |
| `here` | none | Desktop liveness probe. Deliberately unknown command, immediately return `{"t":"no","n":1,"code":"bad"}` using its number. |

Desktop guest in a jam refuses shuffle, repeat, jump, remove and move with `jam`. While a phone is the active place, ordinary pause succeeds without effect and other ordinary commands get `empty`. There is no Link command for playback rate, text search, URL/file playback or queue replacement by ID alone. Use `give` for replacement. Android may also say `away` for unavailable player, concurrent move or background restrictions. (U:713–732,767–841 `on_phone/on_phone_cmd`, L:1715–1734 `cmd`, A/Answers:205–261 `answer/run/play/take/moved`, A/ControlPart:286–290 `play`.)

### Responsibilities with control

Serialize reverse commands in reception order. Desktop may send an immediate `add(next=true)` followed by `move` from current + 1 to the old count to append, reversing batches and filtering to at most 500 video tracks. It can also request FIFO insertion after manual additions. Android refuses adds with an empty queue or disallowed explicit track, maps indices through play order, and can seek with a track but no known duration. If the bridge cannot honor an operation, answer no and send truthful state. (P:89–107,257–288 `ask_phone/tell_phone/phone_adds`, R:375–414 `end_for_adds/adds_at_end/adds_in_order`, A/ControlPart:242–284 `starting/seek/at/move/add`, A/Answers:187–213 `hear/answer`.)

Push phone state immediately and on changes even before selection. Android suppresses it while controlling this desktop or moving, sends empty while controlling another, and explicitly sends actual state just before moved. Its normal throttle is 100 ms, drift threshold >1 s, play/pause settling 400 ms. Answer numbered requests promptly, force updated state with cmd watermark, including on rejection. `{"t":"watch","on":true}` from desktop marks the phone as selected, false ends watching. No numbered reply. While watched send `tick` every 10 s for the same playing, non-loading song. Watch false by itself does **not** mean pause. (A/Answers:108–213,255–270 `run/state/look/arrived/tick/hear/dealtWith`, A/Remote:108–116 `moved`, A/Session:882–886 `serve`, L:1522–1537 `probe_message/watch_message/take_message`.)

Desktop optimistically shows commands for 4 s, replacement queues for 10 s. While shown and playing/loading with no pending answer it probes after 7 s of UI silence. Normal commands/probes require signs of life within 3 s, replacement give within 5 s. Earliest outstanding deadline wins. Any parsed UI request/answer clears that deadline, even probe refusal. TCP ping is filtered out. A missed deadline closes the connection. During take-back a separate 5 s deadline applies. On loss Aeri normally allows 15 s to reconnect with the same ID, resets pending numbers and reissues watch. Forgotten or mid-take phones lose selection immediately. On giving up it keeps the known queue paused, removes unnamed tracks and resets within 1 s of end to zero. (R:13–38,84–98,109–131,306–340,438–440,508–522,780–817 `View/Away::heard/expect/pulse/command/gave/Where::closed/opened/given_up`, P:512–565,711–748 `sync_place/feel_pulse/phone_left`, U:636–645,671–680 `on_phones/on_phone`, L:1564–1625 `ask`.)

## 7. Handoff state machines

### Give format

Either sender can initiate with `n`, or answer a `{"t":"take","n":7}` by replacing **only** `"n":7` with `"re":7`. Never send both. Here is a single-track load at 12.5 s:

```json
{"t":"give","n":7,"items":[{"id":"dQw4w9WgXcQ","title":"Example","artists":[],"thumbs":[]}],"index":0,"pos":12500,"playing":true,"repeat":"off"}
```

Required `items` Track array, `index` zero-based **within these items**, `pos` ms, `playing` bool, `repeat` string. Optional `order` null/absent for unshuffled or ID string array in original unshuffled order, optional `title` source label (desktop sends sanitized ≤200 characters, ignores inbound). No volume, speed, absolute first or queue ID. Desktop accepts 1–1000 items and requires a valid selected row. It removes invalid others, remaps index, keeps up to 1000 matching order IDs. Android sends the 50/500 window, filters non-video IDs, respects duplicate counts and repeatedly halves trailing rows if too large. Android accepts desktop give requests up to 1000 items and order entries, but takes only 551 rows of replies and defaults reply pos/playing/repeat to 0/false/off. Desktop sends the window filtered to video IDs with byte budget as above and order filtered by membership. (L:1574–1586,1736–1761 `ask/give`, U:862–897 `give_to_phone/queue_to_give`, R:826–834 `playable`, D `src/ui/queue.rs:1165–1169` `order_of`, M/Wire:358–409,531–537,559–575 `give/answer/window/play/given/handed`.)

### Phone pushes to desktop

1. Send `give(n)` with `play` negotiated. Desktop refuses active jam (`jam`), hidden explicit current (`empty`), malformed payload (`bad`). Otherwise it releases any displayed phone, pauses another active phone, adopts queue/index/order/repeat, drops hidden explicit rows, clears prior source and plays or holds at pos. It returns ok before asynchronous playback is proven. No prior phone state or desktop take is required. (U:713–744,844–858 `on_phone/take_from_phone`, P:685–701 `phone_gives_way/phone_let_go`, D `src/ui/playback.rs:783–815` `take_over/hold_at`, `src/ui/queue.rs:450–462` `adopt`.)
2. Keep source playing. Android waits up to 10 s for desktop `state.cmd >= n` **and** matching track ID **and**, for a playing transfer, `playing && !loading`. For paused transfer ID and watermark suffice. On success pause source. If same song and desktop behind by >1500 ms send one corrective seek. On refusal keep source. On timeout or lost connection with possible late start, Android tries ordinary desktop pause. No atomic rollback. (M/View:103–119 `LinkHandover`, A/Moves:126–157 `toComputer/give`.)

### Desktop plays on phone, or phone pulls

1. A phone can initiate `take(n)` directly. When the user picks the phone on desktop, Aeri can instead first send `{"t":"come"}` (play+come). Reply with take or `{"t":"stay"}` on refusal/failure. Desktop gives the call 15 s, reports failure on stay/expiry. With control, the call remains pending through take until moved. Without control it clears on successful give. Selecting a local destination meanwhile can suppress take and reverse a late moved for 15 s. (U:479–497,538–563,718–731 `phone_places/move_to_phone/on_phone`, R:13–18,704–775 `Where::call/stays/late/may_take/took/moved/picked`, A/Moves:196–201 `come`.)
2. Desktop answers `give(re)` and **continues playing**. It uses current position shifted by negative music-video offset and playing OR buffering. Active jam gives `jam`. Already away, canceled, empty, non-video current or current beyond byte budget gives `empty`. Android waits 10 s for reply, validates/filters queue, saves prior queue, loads paused, and if playing waits for actual sound of the requested song with a separate 15 s budget, advancing toward the desktop's moving position. On failure it restores its old paused queue or pauses, leaving desktop alone. (U:718–725,861–897 `on_phone/give_to_phone/queue_to_give`, A/Moves:77–81,164–265,272–293 `toPhone/starts/meets`, M/View:106–108 `WAIT_MS`.)
3. On success with control push actual phone state first, then `{"t":"cmd","n":8,"k":"pause","moved":true}` even for paused transfer. Desktop handles moved separately, stops local audio via StopAt, selects phone and sends watch true, then ok. A canceled move can elicit a reciprocal moved pause instead, and jam can refuse. Without control Android sends ordinary pause only for playing transfer. Android tracks an unconfirmed stop for up to 5 min, retrying once on reconnection if the same music still qualifies. (A/Remote:108–116 `moved`, A/Moves:91–119,191–193,295–296 `stop/heard/toPhone`, U:713–716,747–763 `on_moved`, P:357–400 `go_to_phone`.)
4. Alternate selection path — with control, a cached phone state having track, playing, loading **or** count >0 is sufficient to show an existing phone player when desktop has no song or that phone's paused leftover. A pristine restored desktop queue yields only to playing/loading. An owned desktop queue takes precedence. Selection can therefore go directly to watch true without come. A state alone does not select the phone. (R:179–205 `has_song/as_it_is`, U:479–497,519–558,681–691 `phone_places/shows_as_it_is/move_to_phone/on_phone`.)

### Desktop pulls back from a selected phone

1. On local/speaker selection Aeri sends `take(n)` if connected with a song and no pending unsent replacement. Reply within 5 s with `give(re)` and keep playing, or `no`. Wrong session/re is ignored. Refusal, unreadable answer, hidden explicit current, disconnect or timeout can leave desktop holding the last known queue paused. (P:594–648,711–764 `back_from_phone/on_given/phone_left/on_phone_refused`, R:758–817 `picked/closed/given_up`, A/Answers:236–244 `take`.)
2. Desktop adopts and starts or holds. Once playback actually starts or the song is waiting paused without failure, it sends numbered pause with moved true, then watch false. Acknowledge and pause phone. On load failure it can send watch false alone and let the phone continue. A pending stop can follow reconnect or later local playback for up to 5 min. Starting another song during return can also trigger a moved pause. (P:613–683 `phone_stays_behind/on_given/hand_over/pause_phone/phones_song_failed`, R:638–677,780–797 `Handing::step/Where::closed/opened`, A/Answers:246–253 `moved`.)
3. Distinct operation while phone is selected — desktop can choose new music for it, sending `give(n)` with playing true after waiting up to 3 s for radio or 1.2 s for playlist fill. Phone loads, answers ok/no and updates state. Refusal can restore the previous displayed queue. This is not a take response. (P:301–355 `play_on_phone/give_queue`, R:23–27,247–250,508–539,573–593 `Giving::ready/Away::gave/hear/refused`, A/Answers:187–213,227–234 `hear/play`, A/ControlPart:286–290 `play`.)


## 8. Declining synchronization safely

**Confirmed** — omit `sound`, `hidden`, `sources` and every other ledger kind from hello. Desktop offers some automatically but only the intersection populates `kinds` and `untold`. Both initial and subsequent outgoing lists require membership. Incoming list/get/put with an unnegotiated kind is discarded before UI handling. No missing-list timeout, negative acknowledgement or empty database is required. **Recommendation** — allowlist playback cap strings explicitly, never mirror received caps, never originate sync traffic and ignore unexpected sync traffic. This prevents ledger-driven changes or deletions on both revisions. (L:1385–1414,1594–1624 `open/talk/ask`, U:282–295,636–639,1040–1056,1108–1132 `send_times/tell_times/on_phones/tell_new_phones/on_put`, N L:1469–1499,1698–1728 `open/talk/ask`, N U:1514–1532 `sync_now`.)

**Scope of that guarantee** — Aeri still stores pairing, last-seen and local ledger bookkeeping. It scans local changes as soon as any phone is paired, independently of negotiated kinds. Pairing or forgetting can clear unused sync timestamps. These are not deletions of the user's sources or hidden content. A selected phone can change the saved playback session and Aeri copies the displayed phone's repeat into its queue. Accepting a give also assigns repeat. Aeri persists repeat and own volume. Likes/dislikes change ratings. **Inferred** — for a strict no-settings-change mode, avoid automatic volume, rating and repeat commands, preserve the desktop repeat on any give, and do not promise side-effect-free selection or handoff. A passive observer offering `["remote","speed"]` with no playback writes avoids those operations. (L:517–539,1410–1424 `begin/talk`, U:303–318,444–465,624–630,788–813 `forget_times/sync_phones/on_phones/on_phone_cmd`, P:435–453 `show_phone`, D `src/ui/playback.rs:783–805` `take_over`, `src/ui/mod.rs:3646–3659` `save_to`, `PRIVACY.md:20` Aeri Link.)

### Ledger wire reference, for recognizing traffic

Both directions, only for agreed `kind` strings. No request number. Desktop considers the first 5,000 entries per inbound message, skipping invalid items. Initial list (possibly empty) and changed subsets, then get for newer or missing items, then put. Updated items can propagate to other phones. Scans after 1.5 s of rest and every 5 min. Desktop splits outgoing list/get by 5,000, put by 983,040 bytes of items, skipping individually oversized items and stopping at 16 MiB cumulative per get. (L:104–113,1541–1562,1594–1622 `valid_item/ask`, U:33–52,282–295,444–465,1023–1157 `sync_phones/look_for_changes/tell_new_phones/on_times/put_to_phone/on_put/note_taken`, M/Sync:147–156,213–243 `join/hear/refresh`.)

| Shape | Meaning |
|---|---|
| `{"t":"list","kind":"hidden","items":{"s:dQw4w9WgXcQ":123}}` | String ID → i64 Unix ms, negative for deletion, 0 for baseline. Absence never means delete. |
| `{"t":"get","kind":"hidden","ids":["s:dQw4w9WgXcQ"]}` | String array of wanted IDs. |
| `{"t":"put","kind":"hidden","items":[{"id":"s:dQw4w9WgXcQ","at":123,"data":{"title":"Example"}}]}` | Each item requires ID string, u64 Unix ms and non-null data, or `"del":true` instead of data. True wins if both present. |

Desktop compares absolute timestamps, accepts strictly newer values or new live entries with room, does not request deletions for missing items, and does not request equal-zero conflicts. First scan is baseline 0. Older live values generally count as 0 relative to pairing (sources use later of pairing and mutual sharing). Pre-sharing propagating deletions are suppressed. Phone time also gets an own-clock stamp min(now, saturating at − clock lead). Timestamps >10 min in the future are reset to now on acceptance. Stable capacity for incoming new entries is 20,000 marks per kind. Only hidden and sources propagate deletions, remembered for 180 days. (L:138–148 `Since::of`, G:39–44,57–75,88–92,135–150,401–448,456–520 `Kind::deletes/When::told/Mark::counts/walk/times/wanted/accepts`.)

- `sound` data is a string. `eq` and `eq_no_clip` use `"1"`/`"0"`. `eq_gains` is exactly ten comma-separated finite f32 dB values clamped to ±12. `normalize` is `"0"` off, `"1"` normal, `"loud"` or `"quiet"`. These change usual EQ and live audio processing. (U:1172–1196,1304–1312,1605–1613 `take_sound/sound_values/the_sound_goes_over_as_its_saved`, D `src/ui/mod.rs:1396–1403` `parse_gains`, `src/audio/eq.rs:13` `MAX_DB`, `src/audio.rs:1386–1417` `Normalize::key`.)
- `hidden` ID `s:<videoID>` has `{"title":"<string>"}`, `a:<artistID>` has `{"name":"<string>","main":"<artistID>"}`. Artist IDs are 1–64 ASCII alphanumeric, hyphen or underscore. Incoming text cleaned to 200 characters, missing text empty, invalid main defaults to the ID suffix. Presence hides and deletion unhides the specific ID. (L:1541–1557 `valid_item/valid_artist`, U:1314–1343 `hidden_values/take_hidden`.)
- `sources` requires opt-in from both sides. ID = first eight SHA-256 bytes of UTF-8 URL in lowercase hex. Data `{"url":"<string>","name":"<string>"}` or special ID `order` with `{"ids":["<id>"]}`. Aeri checks URL hash, normalized form, ≤2048 bytes, nonlocal and not already present, queries new sources itself and uses returned metadata. At most 50, newly enabled with downloads off. Unreachable entries can be retried, deletion removes by hash and order only rearranges named slots. Do not log source URLs. (G:178–182 `hash`, D `src/sources.rs:513–515` `may_sync`, U:49–50,1200–1299,1345–1367 `take_sources/add_sources/source_values/put_in_order`, `PRIVACY.md:20` Aeri Link.)

## 9. Linux MPRIS on stable

D `I` = `vendor/souvlaki/src/platform/mpris/dbus/interfaces.rs` and `B` = `vendor/souvlaki/src/platform/mpris/dbus/controls.rs`. Aeri patches souvlaki locally, default feature `use_dbus`. Settings → Window → Media controls must be enabled and attach must succeed. Session bus name `org.mpris.MediaPlayer2.ytm_rs`, object `/org/mpris/MediaPlayer2`. Only the following two application interfaces are inserted. (D `Cargo.toml:41,177–197` souvlaki dependency/patch, `vendor/souvlaki/Cargo.toml:39–43` features, `src/media.rs:136–174` `set_enabled/attach`, B:180–200 `attach`, I:32–67,252–256 `register_methods`.)

- `org.mpris.MediaPlayer2` methods `Raise()` and `Quit()` go to show-window and quit. Read-only `Identity:s="Aeri"`, `DesktopEntry:s="ytm-rs"`, `CanQuit:b=true`, `CanRaise:b=true`, `HasTracklist:b=false` (literal lowercase **l** in list), `SupportedUriSchemes:as=[]`, `SupportedMimeTypes:as=[]`. No TrackList, Playlists or fullscreen interface/control. (I:32–67,252–256 `register_methods`, D `src/ui/responses.rs:102–104` `pump`.)
- `org.mpris.MediaPlayer2.Player` methods `Next()`, `Previous()`, `Pause()`, `PlayPause()`, `Stop()`, `Play()` work through media events. Stop is pause. Some transport events go straight to audio, otherwise the UI handles them including phone selection and guest behavior. `Seek(x offset)` is relative signed microseconds. `SetPosition(o trackId,x position)` is absolute microseconds, ignores track identity, silently ignores negative or beyond known metadata duration. UI needs a known length and clamps the target. `OpenUri(s uri)` returns success from the binding but its event falls through to an unsupported seek_target and does nothing. (I:67–137 `register_methods`, D `src/media.rs:56–77,160–174,413–425` `Direct::handle/attach/seek_target`, `src/ui/responses.rs:90–132` `pump`, `src/ui/mod.rs:2843–2859` `logic`.)
- Player read-only `PlaybackStatus:s` (Playing/Paused/Stopped), `Rate:d`, `MinimumRate:d`, `MaximumRate:d` all fixed 1.0 for the rates, `Metadata:a{sv}`, `Position:x` microseconds, and booleans `CanGoNext CanGoPrevious CanPlay CanPause CanSeek CanControl` hardcoded true. Position advances with monotonic elapsed time at 1× to known length, fixed paused, zero if no progress or stopped. (I:139–156,216–249 `register_methods`, B:59–96 `get_playback_status/position_at/position_micros_at`.)
- Player read/write `Volume:d` finite clamped 0–1 with immediate readback, `Shuffle:b`, `LoopStatus:s` exact `None/Track/Playlist` → off/one/all, invalid loop names error. Shuffle and loop update after app response and may be constrained by playback context. `org.freedesktop.DBus.Properties.PropertiesChanged` batches Metadata, PlaybackStatus, Volume, Shuffle and LoopStatus. `Seeked(x)` reports actual position in µs on jumps (>1 s drift outside loading). Read Position to resync, no periodic Position signal. (I:158–223 `register_methods`, B:295–366 `run_service`, D `vendor/souvlaki/src/lib.rs:82–101` `LoopStatus`, `src/media.rs:19–26,239–259,273–344,397–403` `sync/sync_volume/sync_modes/repeat_from_os/jumped`, `src/ui/responses.rs:105–120` `pump`.)
- Metadata dictionary always uses dummy `mpris:trackid:o="/"`. Optional `mpris:length:x` µs, `mpris:artUrl:s`, `xesam:title:s`, `xesam:artist:as` (single composed artist string), `xesam:album:s`. **No YouTube videoId, xesam:url, rating or queue.** Artwork is not a reliable ID. (B:99–157 `create_metadata_dict/OwnedMetadata::from`, D `src/media.rs:182–227` `set_track/set_cover/show`.)

## 10. Other local interfaces

**Separate opt-in Stream Deck remote.** Stable `ws://127.0.0.1:26540` accepts native clients without auth, rejects any Origin header with 403. Incoming frame/message max 4096 bytes. On connect and changes sends a JSON text snapshot. No Link preamble, pairing, per-command acknowledgements or handoff. Malformed commands ignored. (D `src/remote.rs:1–8,25–82,285–339,383–428` `PORT/Snapshot/QueueItem/run/socket_config/reject_browser_origin/handle`, `src/ui/integrations.rs:171–210` `sync_remote`.)

- Snapshot keys `id` nullable video ID, `index` nullable unsigned, `title,artist` strings, `album,cover_url` nullable strings, `playing,liked,disliked,shuffle` bool, `repeat` off/all/one, `volume` 0–1, `position,duration` whole seconds (unknown duration 0), `up_next` ≤50 entries with `index,id,title,artist,cover_url,duration` (nullable seconds). Repaint requested each second during playback with clients. (D `src/remote.rs:38–98,254–274` `Snapshot/QueueItem/up_next`, `src/ui/integrations.rs:182–209` `sync_remote`.)
- Send `{"cmd":"toggle"}` or `next/prev/volume_up/volume_down/shuffle`. `set_volume` numeric `value`, `seek` numeric `value` in seconds including fractions, `like/dislike` optional bool `value` else toggle, `repeat` optional mode `value` else cycle. `jump/remove/move` unsigned index `value`, optional ID guard `id`, move adds unsigned `to`. `enqueue` takes bare video ID in `value` and optional bool `next` default false, resolved asynchronously. No one-shot queue replacement. (D `src/remote.rs:440–514` `video_id/parse_cmd`, `src/ui/responses.rs:198–270` `on_remote`.)

**Launch and IPC.** Aeri scans arguments for the first recognized whitespace-separated link, forwards to running instance or queues for UI. UI brings the window back and opens with enqueue false. Example `https://music.youtube.com/watch?v=dQw4w9WgXcQ&t=90`. HTTP(S) or bare YouTube/Music watch, playlist, shorts/live/embed, browse/channel, handles and youtu.be are parsed. Song `list` retained for PL, OLAK5uy_ and RDCLAK5uy_ prefixes. `t` positive u32 seconds or h/m/s notation, subject to known length, start less than length and jam restrictions. Other-service links include Spotify, Apple Music, Shazam and TikTok. `aeri://` and legacy `ytm-rs://` support `jam/CODE` or `jam/?c=CODE` and `theme/ID`. HTTP(S) jam pages include aerimusic.app/jam and grapedjuice.github.io/ytm-rs/jam. No custom play-queue scheme in this parser. (D `src/main.rs:152–162,268` `main`, `src/deeplink.rs:16–70,81–108` `parse/from_args/message`, `src/link.rs:37–71,97–119` `parse_one/seconds/song`, `src/elsewhere.rs:48–107` `parse`, `src/themes_site.rs:56–76` `theme_link_at`, `src/ui/mod.rs:2883–2897` `logic`, `src/ui/actions.rs:676–748` `open_link/play_from_link/link_start`.)

Linux uses `$XDG_RUNTIME_DIR/ytm-rs-jam.sock` or `<temp>/ytm-rs-<uid>/ytm-rs-jam.sock` if runtime directory unset/relative, with sibling .lock. Directory must be private, owned by uid, no symlink. `YTM_DATA_DIR` adds a hyphen and 16-digit DefaultHasher hex suffix before extension. One newline-terminated UTF-8 message per connection, 2 s read timeout, reads up to 2048+1 bytes, trims, accepts `show`, `here` (autostart, no action), normalized jam code or parseable link. No playback state reply. (D `src/deeplink.rs:26–41,92–108,129–140,155–177,207–249,261–331` `message/received/forward_show/profile_suffix/runtime_dir/private_dir/paths/forward_at/listen_at/serve`.)

No general transport CLI surfaced in the argument readers. `--autostart` and legacy `--relaunch` affect launch behavior. Internal flags include `--login`, `--login-spotify`, `--turnstile`, `--sing-worker`, `--apply-update`, `--after=<pid>`, `--renderer-retry=wgpu` or `opengl`. (D `src/main.rs:122–162` `main`, `src/autostart.rs:14,44–46` `FLAG/launched`, `src/deeplink.rs:41,129–140` `forward_show`, `src/login.rs:79–80` flags, `src/turnstile.rs:20` `FLAG`, `src/sing/worker.rs:20–30` `run_if_asked`, `src/update.rs:68–70,416,481–486` `wait_for_predecessor/apply_main`, `src/renderer.rs:20–39` `retry`.)

The proxy's ephemeral loopback CONNECT relay serves sign-in. D-Bus power inhibition is a client operation. Neither provides another player API. `server/` is the separate Jam relay (Cloudflare Worker), not required by Link. The stable `docs/` tree contains README media. The privacy statement explicitly excludes music bytes and sign-in from Link. Android's code-entry and destination UI delegate to the player module. (D `src/proxy.rs:763–780` `start_relay`, `src/awake.rs:269–349` `take/portal/ask_portal`, `server/README.md:1–7` Aeri Jam server, `server/src/lib.rs:21–42,173–192` `fetch/websocket_message`, `docs/readme/` tree at D, `PRIVACY.md:20` Aeri Link, M `app/src/main/kotlin/io/github/grapedjuice/ytmrs/ui/settings/ComputerPage.kt:311–339` `PairSheet` and `app/src/main/kotlin/io/github/grapedjuice/ytmrs/ui/PlayOnComputers.kt:56–93` `ComputerPlace`.)


Configurable global keys include toggle, next, previous, volume up/down, recognition, window and device switching. Aeri skips global registration in a Wayland session, including under XWayland. This is separate from MPRIS. (D `src/hotkeys.rs:15–34` `Cmd::GLOBAL`, `src/ui/hotkeys.rs:65–106` `poll`.)

## 11. Versioning and nightly wire differences

The requested D→N diff covers L, G, `src/aerilink/ledger/together.rs`, T, U and P. R is unchanged. **Confirmed** — no changes to Link discovery, preamble, version, SRP, stored key material, session KDF, framing, heartbeat, core playback caps, track format, state/tick, queue, command, error or give/take schemas. The package version string remains 0.5.1 (D/N `Cargo.toml:3` package version). Dispatch by negotiated caps. Different numeric handshake versions fail, unknown extensions are ignored. A pre-control phone can still control the desktop and transfer music. The old `themes` kind is ignored. (D vs N L:58–111 `constants`, D L:804–1241,1245–1493,1497–1761 vs N L:888–1325,1329–1581,1585–1865 `run/serve/pair_phone/session_keys/open/speak/cmd_message/ask/there/cmd/give`, D U:671–970 vs N U:718–1017 `on_phone/tell_state`, D/N C:69–213 `srp_client/Cipher`, D/N `src/model.rs:58–85` `Track`, D/N `src/jam.rs:344–364` `peer_track`, T:501–515,614–638,665–674,1331–1352 `another_versions_handshake_is_hung_up_on/whats_unknown_is_passed_over/an_older_phone_that_offers_themes_gets_nothing_for_them/a_phone_thats_not_controlled_only_asks`.)

### Changes within Link

1. **Hello** appends ledger keys in order `sound,hidden,[sources],[plays],settings` after the same five playback caps. Sources remains user-gated. `settings` is always offered by N desktop and requires phone opt-in. `plays` requires per-phone permission and desktop history enabled, plus phone agreement. Newly paired records have plays sharing false and time 0. Toggling sharing ends that phone's session. Changing history availability ends sessions of phones sharing plays. Mutual start time resets when not negotiated while history enabled, survives disabled history, and is bounded below by pairing for comparisons. Settings use pairing on desktop. Android tracks its own settings start separately. (N L:143–166,537–587,791–813,1314,1469–1499 `Phone/Since::of/known/keep_plays/begin/share_plays/pair_phone/open/talk`, N G:45–94 `Kind`, N T:697–755 `settings_are_for_a_phone_that_has_them_switched_on/plays_come_over_as_they_are/no_plays_while_the_history_is_off/switching_the_history_ends_only_what_shares_it`, A/Store:36–75 `Computer.since/met`.)
2. **Settings** extends `list/get/put` with kind `settings`. The following IDs carry data strings `"1"` or `"0"` — `autoplay`, `crossfade`, `crossfade_skips`, `gapless`, `hide_explicit`, `pause_fade`, `play_songs`, `ratings_dim_disliked`, `ratings_skip_disliked`, `shuffle_unplayed_albums`, `skip_silence` and `sponsorblock`. The thirteenth ID `crossfade_secs` is a decimal string 1–12. Unknown IDs filtered, invalid values ignored by settings application. Valid changes can affect live processing and propagate through a phone to other computers. (N L:112–118,1632–1642 `SETTINGS/valid_item`, N U:1341–1405,1546–1552 `shared_settings/take_settings/setting_values`, N `src/ui/mod.rs:1451` `CROSSFADE_MAX`, N `src/aerilink/ledger/together.rs:205–223` `a_phone_carries_settings_between_computers_that_never_meet`.)
3. **History** extends the same messages with kind `plays`. ID `p:<started_ms>:<video_id>` (unsigned decimal Unix ms and valid video ID). Item data must reconstruct that ID. Desktop hashes the ID alone and merges valid plays, marking unusable entries to avoid repeated requests. No deletion propagation for either new kind. Reading history can delay initial lists and incoming requests, off/unreadable history suppresses them. (N L:1638–1656 `valid_item/play_id/play_of`, N U:687–693,1069–1146,1282–1312,1554–1580 `on_phones/plays_known/look_for_changes/tell_new_phones/take_plays/play_hash/play_items`, N G:82–93 `deletes/limit`.)
   - N `src/history.rs:110–220` `Play/end_word/Play::value/of` defines the object. Required on read are `video_id` string, `started_ms` u64 and `artists` array of names (retain strings). Also emitted are `title` string (read default empty), `utc_offset_min` i64 (0, clamped ±1080 minutes), `heard_ms` u64 (0, capped at a week), `ended` string (`done/changed/stopped/quit/crash`, default or unknown stopped).
   - Optional `artist_ids` parallel array of nullable strings, `album` and `album_id` strings, `art` allowed YouTube image URL, `length_ms` u64 1–604800000, `ended_ms` u64, `context` nonempty string and `context_id` string, `account` string. Album/context IDs apply with their respective names. Names and auxiliary IDs sanitized to 200 characters. These history records are distinct from Track objects. (N `src/history.rs:147–219` `Play::value/of`.)
4. **Traffic and limits** — manual Sync now can resend full `list` batches including empty maps for already-announced negotiated kinds. No new `t`. Capacity for new items now counts nondeleted holdings instead of all marks, 100,000 for plays and 20,000 for others. This can change get/put acceptance for old kinds too. The 5,000 per-message limit remains. N also preserves local queued flags across a phone view and handback and clears stale source context on replacement, without adding a queued field. (N U:1204–1229,1472–1495,1512–1532,1705–1715 `on_put/add_sources/sync_now/settings`, N G:44–47,87–93,496–552 `held/wanted/accepts`, N L:108–109 `NAMED`, N P:33–36,275–285,484–516,655–669,755–762 `Put/phone_adds/show_phone_queue/on_given/phone_left`.)

### Separate local-interface changes outside the Link diff

Nightly's loopback WebSocket adds requester-only playlist replies gated by playlist access. `{"cmd":"get_playlists"}` returns `{"event":"playlists","playlists":[{"id":"<id>","title":"<title>"}]}`. `{"cmd":"add_to_playlist","playlist_id":"<PL...>","video_id":"<videoID>"}` defaults omitted video_id to current, requires PL plus valid ID characters, total ≤128. Reply `{"event":"playlist_result","status":"success","playlist_id":"<id>","video_id":"<id>"}` with status `success/already_exists/error`. Both replies can include string `error`. Stable has neither. N media reporting also drops zero listed lengths and clears length/progress for live streams, suppressing Seeked without position. (N `src/remote.rs:131–181,452–473,506–512,580–588` `Reply/playlists_json/playlist_result_json/handle/playlist_id/parse_cmd`, N `src/ui/responses.rs:272–317` `on_remote`, D `src/remote.rs:446–514` `parse_cmd`, N `src/media.rs:185–217,246–276` `set_track/sync_length/sync/send`.)

## 12. Feasibility verdict (inferred from source)

| Feature | Independent Link phone | MPRIS alone | Evidence |
|---|---|---|---|
| Same-machine operation | Yes, direct IPv4 loopback, user pairing and port required | Yes, if media controls and session bus available | L:832–840,968–990 `bind/accept`, B:180–200 `attach` |
| Now playing, progress | Yes, video ID, loading, rating, speed, state + tick | Partial, metadata and progress, no reliable ID or actual speed | U:908–970 `tell_state`, B:59–137 `position_at/create_metadata_dict` |
| Play/pause, next/prev, seek | Yes, absolute seek needs known length | Yes, relative and absolute with length | U:767–801 `on_phone_cmd`, I:67–126 `register_methods` |
| Volume, repeat, shuffle | Yes, shuffle toggles, account for persistence | Yes, all three writable | U:787–790 `on_phone_cmd`, I:158–214 `register_methods` |
| Ratings | Yes, explicit user action only | No | U:802–813 `on_phone_cmd`, I:67–250 `register_methods` |
| Read and edit queue | Yes, window only, add/jump/move/remove, no random page request | No TrackList | U:814–839,899–905 `on_phone_cmd/queue_for_phones`, I:49–67,252–256 `register_methods` |
| Load video ID or queue at position | Yes via give with Track data, subject to validation, policy and playback availability | Blocked, OpenUri ignored | U:844–858 `take_from_phone`, D `src/ui/responses.rs:90–132` `pump` |
| Use phone as selected player, transfer either way | Yes if bridge can obtain real phone state, implement commands, load, verify and stop playback | No peer or transfer protocol | P:357–400,594–675 `go_to_phone/back_from_phone/hand_over`, I:32–256 `register_methods` |
| Avoid EQ, hidden, sources, history and settings sync | Yes, cap allowlist. Playback/session side effects remain | No ledger, playback writes still matter | L:1396–1403,1594–1624 `open/ask`, D `src/ui/mod.rs:3646–3659` `save_to` |
| Transfer audio bytes, credentials, arbitrary local files or guarantee availability | Blocked by metadata-only design and ID checks | No | D `PRIVACY.md:20` Aeri Link, R:826–834 `playable`, B:99–137 `create_metadata_dict` |

**Unknown** — whether the installed build differs from the tag, which port is currently available, and which Prism operations can complete with sufficient timing and fidelity. No live-device results are implied.

## Traps for an implementer

- Keep the SRP server role on the TCP initiator. Preserve zero-prefixed codes, minimal proof inputs, padded session DH, ASCII IDs and phone-first KDF order. The AirPlay constants and `Cipher::new` labels are unrelated. (L:62–65,1195–1226,1270–1277 `USER/pair_key/session_keys`, C:113–139,167–185 `srp_client/Cipher`.)
- Count blocks, not frames. Keep one serialized writer per direction. Test fragmentation, coalescing, fresh reconnect keys, a lost final pair acknowledgement and bad tags. Additional upstream checks include RFC 8439 test ciphertext prefix `d31a8d34648e60db7b86afbc53ef7ec2` and tag `1ae10b594f09e26a7e902ecbd0600691`, and ledger `hash("abc") = ba7816bf8f01cfea`. (MT/Crypto:86–97 `theCipherIsRfc8439s`, MT/Connection:48–124,224–280 `pairsAndTalks/connectsAgainWithNewKeys/aPairingTheComputerDoesNotConfirmIsNone/aTamperedBlockEndsIt`, G:593–595 `a_hash_is_the_start_of_the_values_sha_256`.)
- Preserve request direction, queue holes and revision. Track seconds, Link milliseconds, local WebSocket seconds and MPRIS microseconds are different units. Android ignores premature ticks while waiting for a command for up to 4 s. (M/View:22–49 `hear/tick/ask/settle/positionOf`, MT/Wire:24–65,92–155 `readsTheComputersState/queueItemsKeepTheirPlaces/nonsenseIsTurnedDownByItsNumber/controlNeedsTheOthersItIsMadeOf`, D `src/remote.rs:7–8` position, I:75–125 `register_methods`.)
- Never substitute ping for a probe answer, watch false for pause, or ok for successful playback. A forwarded desktop state must not become the bridge's own phone state. Keep an independent playback authority and avoid sending a change back to its origin. (U:671–716 `on_phone`, R:306–340 `pulse`, A/Answers:126–175,236–253 `state/tick/take/moved`, M/View:106–118 `LinkHandover`.)
- Use a new identity for PrismBridge and an explicit playback-only capability list on every reconnect. Do not attempt to clear sync by sending empty or deleted records. Do not infer features from `ver` alone. (L:490–505,1396–1403 `add_phone/open`, G:474–520 `wanted/accepts`, N T:697–711 `settings_are_for_a_phone_that_has_them_switched_on`.)

