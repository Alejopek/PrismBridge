# Prism Connect on Android and the computer role

Research date **2026-12-29** · GPL-3.0 (`LICENSE:1–2`, GNU General Public License). Read-only source review of Prism `v1.9.1` (`6a3a8ec90dea9a9e4d35672803aac067287731aa`) and `f464d22b5962cf17748a4556feefca74fdae970f` (HEAD). I read tagged files with `git show v1.9.1:<path>` and checked `git diff v1.9.1 HEAD -- app core desktop`, which is empty. The full diff changes documentation, images, an issue template and a Linux preview workflow. **Wire differences: none.** No build, device traffic, credential access or test execution. The installed APK's provenance, local network behavior and Aeri's capabilities are unknown from these sources.

### Reading the references

The detailed sections below are **confirmed by source** unless marked **inference**, **recommendation** or **unknown**. Examples are illustrative decoded payloads unless explicitly labeled as upstream test vectors. References are relative to the upstream tag, with these path prefixes. A range after a filename applies to the named symbols in that row or paragraph.

| Prefix | Directory |
|---|---|
| A | `app/src/main/java/com/prism/music` |
| H | `A/connect` |
| P | `A/playback/together` |
| L | `A/sync/link` |
| V | `A/sync/live` |
| C | `core/src/main/kotlin/com/prism/music` |
| D | `desktop/src/main/kotlin/desktop` |
| R | `D/signin/connect` |
| T | `app/src/test/java/com/prism/music` |
| DT | `desktop/src/test/kotlin/desktop` |
| CT | `core/src/test/kotlin/com/prism/music` |

In schemas `s` = string, `b` = boolean, `i` = signed 32-bit integer, `l` = signed 64-bit integer, `f` = float, `d` = double, `[X]` = array, `{s:X}` = string-keyed map. `?` permits null, `=` gives an omission default. Other fields are required, including nullable fields without a default. A message name before braces stands for the discriminator specified for that protocol. Literal names and string values are case-sensitive. Time fields suffixed `Ms` are milliseconds, `Sec` seconds, `Ns` nanoseconds. JVM string truncation counts UTF-16 code units. Use UTF-8 for JSON, MAC text and KDF text.

## Feasibility for PrismBridge — engineering inferences

| User action | Verdict and minimum path | Evidence |
|---|---|---|
| Phone controls computer | **Yes, with LiveLink.** Accept a user-approved Sync pairing as a computer, serve Sync sessions, `watch` and `do`. User enables live view. Ordinary Handoff implements `remote` but Android's output picker only offers that remote for a TV. Advertising an honest computer alone gives no such button. | `A/ui/player/PlayerControls.kt:1670–1710 PrismDevices`, `A/ui/components/TvRemote.kt:52–93 TvRemoteSheet`, `A/AppContainer.kt:1049–1070 liveLink`, `V/LiveLink.kt:439–450 press` |
| Computer controls phone | **Yes.** With Android's “Available for handoff” enabled, dial it and use Handoff `remote`, `now`, `add`. For continuous controls including absolute volume and picking upcoming songs use Sync + LiveLink. A separate opt-in HTTP browser remote is another way to control Android. | `H/Handoff.kt:615–655 remote/nowPlaying/addSongs`, `V/LiveLink.kt:701–720 pressed`, `A/ui/screens/settings/SpeakersTvsBrowserPage.kt:103–129 SpeakersTvsBrowserPage` |
| Phone → computer | **Yes for transferable queues.** Accept `move` from Android, or dial Android with `pull`. Live `take` from the computer also works. Actual playback requires independent access to the track. | `H/HandoffPeer.kt:268–281 serve,410–436 request`, `V/LiveLink.kt:526–565 playHere` |
| Computer → phone | **Yes.** Serve `pull` for Android's Bring here, or dial with `move`. A playing move to Android requires the app foreground or already playing. Live Play here pulls in the same direction. | `A/ui/player/PlayerControls.kt:1706–1709 PrismDevices`, `H/Handoff.kt:236–264 takeOver`, `V/PhoneLive.kt:91–92 takeOver` |
| Live state in either direction | **Yes, conditionally.** Marked, unsuspended Sync pair, home IPv4 subnet, session account check, enabled live view. The watching app must be visible. Handoff `now` is a one-shot fallback with fewer fields. | `L/SyncNode.kt:150–163 pairingOf`, `L/AndroidSyncHome.kt:85–89 homeOf`, `V/LiveLink.kt:175–205 start,599–621 onRequest`, `H/HandoffProtocol.kt:81–95 RemoteNow` |
| Audio relay, arbitrary URLs/files, guaranteed cross-service playback | **Unavailable through those paths.** They transport metadata and commands. Local/RSS IDs fail the transfer filter. A valid ID alone gives no assurance of playability, especially for uploads. | `C/data/model/Models.kt:18–61 Song`, `P/Protocol.kt:113–141 fromPeer`, `H/HandoffProtocol.kt:17–79 cleaned`, `V/LiveWire.kt:136–154 out` |

**Recommendation.** Implement the general Handoff client and server first. Add an explicit, short-lived Sync pairing mode on the computer for the Android live UI. A genuinely signed-out endpoint is a supported identity. Keep user consent for Sync separate because Prism can start library synchronization as soon as it marks the pair. Accept live messages and decline data replication explicitly. No package, signing-certificate, OS, vendor allow-list or Google login check appears in general Handoff authentication. The implemented checks are protocol version, device expectations, role consistency, pairing possession, network and local availability (`H/HandoffPeer.kt:195–267 serve,316–392 request`, `D/signin/SignInController.kt:79–87 pairingForSync,151–165 syncMark`, `C/sync/control/PhoneSyncPairings.kt:226–275 SyncAccountCheck`).

## Discovery and reachability

| Channel | Who listens / advertises / browses | Wire |
|---|---|---|
| General Handoff | Android when available or TV, desktop when available. Both browse while listing devices. Default Android and desktop switches off. | DNS-SD `_prismconnect._tcp.local.`, TCP 47321, fallback ephemeral, use actual SRV port. Instance `Prism · ` + first 40 characters of display name. TXT strings `id=<stable device>`, `v=2`, optional `a=<up to three comma-separated IPv4 literals>`. TV adds `tv=1`. Desktop sends one home IP and `k=computer`. Android phone sends neither role flag. `H/Handoff.kt:690–769 startServer/register/startDiscovery,1006–1010`, `A/AppContainer.kt:1164 handoff.setAvailable`, `A/data/prefs/Settings.kt:2055–2057 webRemote/handoffAvailable`, `D/connect/DesktopHandoff.kt:197–218 setAvailable`, `D/connect/DesktopConnect.kt:58–62,93–107 start/look`, `D/connect/Nearby.kt:106–114 PRISM/NAME_PREFIX/KIND` |
| Connect setup | Desktop sign-in/Sync page opens a different receiver, using an address and code or QR. | Also prefers TCP 47321, fallback ephemeral. `ConnectReceiver.start` creates no DNS-SD service. Use the port in the link. `R/ConnectReceiver.kt:161–195 start,513–530 pairingLink` |
| Sync and Live | Both advertise while paired on a home network. Desktop always browses when active, Android browses on demand. | `_prismsync._tcp.local.`, TCP 47323 or ephemeral, opaque TXT `n` and `t` below. Live shares this service. `L/SyncTransport.kt:88–135 SyncIds,322–327 SyncServer.start`, `L/SyncNode.kt:265–293 start,325–340 announce`, `D/sync/DesktopSyncLink.kt:78 browseAlways`, `L/SyncRounds.kt:127–148 handler` |

Android `lookUp` drops self by `id`, removes the prefix, reads `a` and `tv`, and marks a paired row by stored key. **It does not read `k` or `v` there.** The authenticated challenge determines the computer role. Resolution is serialized, 6 s, all host addresses on API ≥34, one on older Android. Lost names disappear. Desktop `prismOf` also drops self, rejects a parseable incompatible `v`, reads `k` and `tv` independently and accepts missing ID. JmDNS appends `.local.`, requests resolution for 3 s, checks port 1–65535, requires at least one local non-loopback non-wildcard non-multicast resolved address, strips control characters from names (63 max), retains 24 attributes with keys/values truncated to 256. `H/Handoff.kt:751–769 startDiscovery,795–838 lookUp/scopedToWifi`, `D/connect/Nearby.kt:48–71 look,88–98 prismOf`, `D/connect/ServiceFinder.kt:35–95 found/JmdnsFinder`, `H/HandoffPeer.kt:333–339,394–406 request`.

`LinkReach.order` merges resolved IPs and dotted decimal TXT literals, omits loopback, unspecified and multicast, ranks same-prefix IPv4, site-local IPv4, non-link-local IPv6, other IPv4, then link-local IPv6. Deduplicate, take five. Android tries to scope unscoped link-local IPv6 to Wi-Fi. Connect timeout 3 s per candidate, TCP_NODELAY. Android re-resolves once after connect failures, skips previously attempted host/port pairs, special link targets retry timeout/no-host up to three times (initial QR connect 5 s per try). Desktop tries listed hosts. A connected socket's protocol failure ends the attempt. After explicit `unpaired`, ordinary requests retry once via code pairing. Desktop restarts listeners on changed non-null home address. `H/LinkReach.kt:20–65 open/failure,76–105 order/literal`, `H/Handoff.kt:414–426 pairWith,889–959 ask/connect`, `D/connect/DesktopHandoff.kt:273–295 ask/attempt`, `D/connect/DesktopConnect.kt:127–143 keepOn`.

The desktop build also rewrites the shared HTTP listener to bind the selected address, falling back to loopback when absent. Adapter enumeration considers up, non-loopback, site-local IPv4. Ranking favors physical Wi-Fi then Ethernet, and the home network filter removes virtual interfaces such as VPN, Tailscale and ZeroTier. `desktop/build.gradle.kts:342–343 filesMatching`, `desktop/src/main/kotlin/com/prism/music/connect/DesktopBind.kt:17–29 DesktopBind.server`, `R/PairingQr.kt:32–65 DesktopLan.best/virtual/adapters`, `D/connect/NetworkCard.kt:13–29 home`.

**Address policy differs by path.** `Lan.isLocal` accepts loopback, Java site-local (including RFC1918), link-local, IPv6 ULA `fc00::/7` and mapped IPv4 recursively. `sameNetwork` compares positive prefix bits for equal address families against up non-loopback interfaces. CGNAT `100.64.0.0/10` is not site-local. Same-prefix checks can nevertheless admit it where an OR is used. `H/HttpServer.kt:19–67 Lan`.

* Android Handoff binds wildcard and accepts local **or** same-prefix, so loopback qualifies, and CGNAT/global IPv6 can qualify by prefix. QR/typed setup resolves one host and requires local, excluding loopback and wildcard. `H/Handoff.kt:341–366 pairFromLink/localAddress,701–714 startServer`.
* Desktop Handoff requires both local and same home prefix. Home = nonvirtual site-local IPv4, prefix 8–30 or fallback /24. Setup receiver requires bound network when known, otherwise local or same-prefix. Both exclude production loopback. `D/connect/NetworkCard.kt:13–29 home`, `D/connect/DesktopHandoff.kt:325–330 admits`, `R/ConnectReceiver.kt:573–586 admits/networksOf`.
* Sync requires local **and** same selected prefix, excludes wildcard, multicast and loopback, port 1024–65535. Android selects Wi-Fi or Ethernet, no VPN or cellular, site-local IPv4 /8–/30. IPv6-only, CGNAT-only and typical VPN addresses therefore fail for Android Sync/Live. `L/AndroidSyncHome.kt:29–65 callback/publish,72–89 HomeNetworks.homeOf`, `L/SyncTransport.kt:138–154 SyncAddresses`, `L/SyncNode.kt:159–163 onHome`.

## Handoff v2 — implement both roles

### Framing and session primitives

Plain TCP, no HTTP headers, paths, TLS, timestamps or clock-skew check. Write one UTF-8 JSON object and LF (`0a`), flush. `HWire` uses discriminator `"t"`, encodes defaults, ignores extra JSON keys. Bad JSON, unknown variant/enum or missing required field yields no decoded message. `HLink` skips blank lines, returns null on invalid frames, timeout or EOF. Byte limit excluding LF is 16 KiB before sealing, 4 MiB **including the ASCII envelope** after. Reader accepts a final nonempty partial line at EOF. Desktop setup uses 64 KiB sealed and limits blank lines to 16. `H/HandoffProtocol.kt:307–375 HWire/HLink`, `P/Protocol.kt:177–204 LineReader`, `R/DesktopLink.kt:22–32,55–76,87 DesktopLink`, `R/ConnectReceiver.kt:545–555 SEALED_MAX_LINE`.

Use fresh RFC 7748 X25519 keys every connection, 32 random private bytes clamped by X25519, raw 32-byte little-endian public u-coordinate (base 9). Refuse all-zero shared secret `Z`. `hex` is lowercase, two digits/byte. `MAC(k,m)` is HMAC-SHA256, `HKDF(ikm,salt,info,n)` RFC 5869 SHA-256, `||` concatenates bytes, quoted strings are literal. Compare proofs in constant time. The following definitions are common to Handoff and Sync except for the transcript and how the persistent key is obtained (`H/LinkCrypto.kt:19–63 X25519,65–105 LinkKeys,126–145 SealedChannel`).

```text
P = HKDF(Z, "prism-pair", "prism-pair|" || T, 32)     # only on new code pairing
proof(side) = hex(MAC(P, "prism-auth|" || side || "|" || T))
K = HKDF(Z, P, "prism-session|" || T, 64)
Kcs = K[0..32)        Ksc = K[32..64)
IV(counter) = 00 00 00 00 || uint64_big_endian(counter)
sealed = AES-256-GCM(direction_key, IV, plaintext, AAD=empty) = ciphertext || tag[16]
```

Independent implicit counters start at **zero** each direction, increment per send and successful open. There is no nonce/counter prefix. Replays, gaps, reordering, wrong direction and corruption fail authentication. After `auth_ok` each Handoff line is ASCII `e:` + standard padded Base64 of sealed JSON bytes + LF. Never include LF in the plaintext. Refuse plaintext after switching. Sync instead frames the raw sealed bytes. `H/LinkCrypto.kt:130–144 SealedChannel`, `H/HandoffProtocol.kt:344–359 HLink.send/read`, `L/SyncWire.kt:230–262 SyncSession`.

### Connection chronology

C = TCP caller, S = receiver, independent of which one plays. Schema sources `H/HandoffProtocol.kt:160–200 HMsg` and `H/HandoffPeer.kt:186–267 transcript/serve,316–392 request,478–529 confirmCode/companion`.

1. C → S `hello{name:s,device:s,version:i=2,key:s="",nonce:s="",tv:b=false,kind:s=""}`. S → C `challenge{name:s,device:s,nonce:s,key:s="",tv:b=false,kind:s=""}`. Send all fields. `key` is fresh public key hex, `nonce` fresh random 16 bytes as hex. Device is a stable ID, preferably UUID. Use `kind:"computer",tv:false`, expect `kind:"phone",tv:false`. General receiver checks version 2, key decoding to 32 bytes, nonce length 32. Caller checks known expected ID and key. Reject TV + computer and changes from a stored nonempty kind without code pairing. Stored kind is `tv` for TV, otherwise lowercase ASCII letters retained up to 16. Names trim to 60 and do not enter proofs. `H/HandoffPeer.kt:10–21 HandoffLocal,195–225 serve,329–339 request,505–517 kindToken/contradicts`.
2. Construct `T` by literal substitution, with exactly two adjacent TV digits (1 true, 0 false), original hex strings and no whitespace or final newline. Append the last `|k:…` part **only if both kind strings are nonempty**. `H/HandoffPeer.kt:185–189 transcript`, `R/ConnectReceiver.kt:599–606 transcript`.

```text
v2|<C.device>|<S.device>|<C.key>|<S.key>|<C.nonce>|<S.nonce>|<C.tvDigit><S.tvDigit>|k:<C.kind>,<S.kind>
```

3. If already paired, fetch `P` by S.device and go to step 5. Otherwise C → S `pair_request{}`, S → C `enter_code{}` or `denied{reason:s,unpaired:b=false}`. S generates a **random decimal integer 100000–999999**, not a hash of the keys. Display locally and require user entry on C or explicit QR confirmation. Android presents dialogs/notification, uses a single shown code, and prevents a second different named requester. TV only permits an open pairing screen. Desktop Handoff ties its displayed code to one socket. Rotate on failed attempts and consume on success. `H/HandoffProtocol.kt:377–405 HandoffKeys/PairingCode`, `H/Handoff.kt:187–205 showCode,295–301 takesPairing,603–613 pairingCode`, `A/ui/components/HandoffDialogs.kt:34–103 HandoffDialogs`, `D/connect/DesktopHandoff.kt:91–114 pairingCode/cancelPairing`.
4. For rounds `r=0..19` in order, compute `bit=(decimal(code) >> r) & 1`. Each side generates an independent fresh random 16-byte `N` per round. Commitment = `hex(MAC(N, ASCII(side+"|") || ownRawPublic[32] || otherRawPublic[32] || byte(bit)))`. C → S `commit{c:s}` with side `c`, S → C same with side `s` and reversed pubkeys, C → S `reveal{n:s}` with hex N. S verifies C's commitment using its own bit **before** sending its reveal. C verifies S. Abort on any mismatch, no round index or code in these messages. After all 20, S → C `paired{}`. Both derive P from this connection as above. `H/LinkCrypto.kt:68 nonce,113–124 Passkey`, `H/HandoffPeer.kt:227–257 serve,350–376 request,478–501 confirmCode`.
5. C → S `auth{mac:s}` with `proof("c")`, S verifies and sends `auth_ok{mac:s}` with `proof("s")`, C verifies. These two messages are still clear. On bad existing proof, missing key or role mismatch S waits 400 ms and sends `denied` with `unpaired:true`. Do not erase keys based on this unauthenticated response. On bad proof right after pairing S can simply close. Code mismatch incurs 700 ms then denial. Switch to session keys as above. `H/HandoffPeer.kt:214–267 serve,377–392 request`.
6. C sends one sealed command. Pair-only sends `{"t":"ok"}` and closes, no response. Usually one connection per command. Unexpected commands can end silently. `denied.reason` is localized display text, not a stable enum. `H/HandoffPeer.kt:268–305 serve,393–469 request/answer`.

**Timing and persistence.** Server 15 s handshake deadline, 8 s initial read, resets deadline to 195 s and read to 180 s during code, then 15 s/10 s for proof, removes deadline after authentication, 20 s reads. Caller entire 240 s deadline, 8 s initial reads, UI waits 175 s, 30 s per code answer, 20 s afterwards. 5 pairing asks/address and 20 total per rolling minute. Handoff listeners gate 6 sockets total, 3/address. `H/HandoffPeer.kt:171–183 pairAllowed,195–267 serve,316–320,357–367,391–392 request,518–529`, `H/Handoff.kt:696–711 links,952–958 attempt,1017–1018`, `D/connect/DesktopHandoff.kt:317–320 MAX_LINKS/MAX_LINKS_PER_ADDRESS`.

Android `connect_handoff` stores `me` UUID, `k:<id>` hex P, `n:<id>` name, `t:<id>` kind. A new code pairing replaces old metadata and clears the Sync mark. General receiver saves before `paired`, caller on `paired` before proving. Setup receiver waits for proof. Desktop shares `connect-pairings.bin` (sealed file, default DPAPI protector, max 16 peers) with fields `me`, per-device name/key/kind/sync/suspended/account. No need to read Prism's files. **Recommendation** store the bridge's own generated pairing key securely and make revocation available. `H/Handoff.kt:66–68,88–98,111–148 savePairing/forget/pairedKind`, `H/HandoffPeer.kt:245–253,373–377 serve/request`, `R/ConnectReceiver.kt:381–389 pair`, `R/PairingStore.kt:23–52 Data,74–91 save/markSync,188–202 asSyncPairings`.

### Upstream known answers

Hex inputs and outputs from `T/connect/LinkSecurityTest.kt:29–46 x25519MatchesRfc7748`, including the zero peer rejection. The following are public test fixtures.

```text
scalar   a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4
u        e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c
out      c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552
Alice sk 77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a
Alice pk 8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a
Bob sk   5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb
Bob pk   de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f
Z        4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742
```

Transcript fixture with caller non-TV, receiver TV, device/key/nonce pairs `cd/rd`, `ck/rk`, `cn/rn` gives `v2|cd|rd|ck|rk|cn|rn|01` with either kind absent, and `v2|cd|rd|ck|rk|cn|rn|01|k:phone,tv` with both present (`T/connect/ComputerKindTest.kt:175–185 aPeerWithoutAKindUsesTodaysTranscript`). The sealed ordering and commitment tests use fresh random inputs, no fixed expected ciphertext or MAC (`T/connect/LinkSecurityTest.kt:48–80 sealedMessagesOpenOnlyOnceAndInOrder/eachCodeBitIsCommittedBeforeItsShown`).

## Playback commands and metadata

These are sealed Handoff messages. All request/response fields below come from `H/HandoffProtocol.kt:16–28 HandoffSnapshot,81–95 RemoteNow/RemoteKey,196–230 HMsg` and `C/data/model/Models.kt:11–45 ArtistRef/AlbumRef/Song`.

```text
ArtistRef {name:s,id:s?=null}
AlbumRef  {title:s,id:s?=null}
Song {id:s,title:s,artists:[ArtistRef]=[],album:AlbumRef?=null,durationSec:i=0,
      thumbnail:s?=null,isVideo:b=false,explicit:b=false,isLive:b=false,isEpisode:b=false,
      podcastId:s?=null,isUpload:b=false,unavailable:b=false,hasVideo:b=false}
Snapshot {songs:[Song],index:i,positionMs:l,playing:b,shuffle:b=false,order:[i]=[],
          repeat:i=0,title:s="",left:i=0}
RemoteNow {title:s,artist:s,thumbnail:s?=null,playing:b,positionMs:l,durationMs:l,volume:i=0}
```

* `now{}` → `now_is{now:RemoteNow?}`, explicit null if no current song. Volume 0–100. No track ID, queue, timestamp or playback rate. `remote{key:s,value:l=0}` → `ok{}` or `denied`. Exact keys `TOGGLE PLAY PAUSE NEXT PREVIOUS SEEK_TO SEEK_BY VOLUME_UP VOLUME_DOWN`. Seek absolute nonnegative ms or signed delta ms, Android adjusts media stream one step, desktop adjusts 0.1. Android returns success after dispatch, no proof of audible effect. `add{songs:[Song],next:b}` → `ok` or `denied`, filter and take first 2000 survivors. Empty rejects, empty target queue starts at 0, otherwise insert next or append. `H/HandoffPeer.kt:282–287 serve,437–442 request`, `H/Handoff.kt:615–655 remote/nowPlaying/addSongs`, `D/connect/DesktopHandoff.kt:142–170 remote/nowPlaying/addSongs`.
* `move{snapshot:Snapshot}` pushes from C. C obtains and cleans snapshot before sending. S cleans again, calls takeover and answers `moved{}` on success or `denied`. Only receipt of `moved` causes C to step aside. `pull{}` requests the opposite direction. S answers `snapshot{snapshot:Snapshot}` with `left` recomputed or denies if nothing transferable. C checks, takes over, then sends `moved{}`. No final acknowledgment. S pauses only on that exact reply. On inability to start C can close without sending `moved`. Lost acknowledgment can leave both playing. `H/HandoffPeer.kt:268–281 serve,410–436 request`.
* Android samples Media3 queue, index, position and `playWhenReady`, source title, repeat 0 off / 1 one / 2 all, shuffle timeline. All entries must convert to Song. When `playing=true` Android requires foreground or already playing, then checks start at 100 ms intervals up to 12 s. A paused queue bypasses that wait. On step-aside it fades in 12 × 70 ms, pauses and restores volume, or pauses directly when casting. Desktop reorders physically into shuffle order, remaps current index, calls playQueue, sets repeat, pauses if requested, immediately returns success, and steps aside with pause. **Recommendation** only send `moved` after the destination confirms the intended playback or paused load. `H/Handoff.kt:209–278 snapshot/takeOver/stepAside,1015`, `D/connect/DesktopHandoff.kt:118–140,322–323 repeatModeOf`.
* `Song.fromPeer` accepts only IDs matching `[A-Za-z0-9_-]{11}`. Title and album title ≤300, first 10 artists with names ≤200, artist/album/podcast IDs ≤100, duration 0–604800 s, live flag requires original duration ≤0 and neither episode nor upload. Thumbnail ≤2000, scheme exactly `https`, lowercased host suffix `.googleusercontent.com`, `.ggpht.com` or `.ytimg.com`, else null. Snapshot further caps cover at 600. Reject invalid or removed current index. Keep at most 2000 valid songs, choose a window in valid play order starting at current play rank minus 200 clamped to [0,count−2000], retain original array order, renumber indices. Only keep shuffle when distinct surviving indices from `order` cover everything and original order length ≤ song count. Otherwise clear it. Position clamps to 0–604800000 ms, repeat 0–2, queue title 200. Left-out count = original count − cleaned count + clamp(left,0,100000). `index` and `order` are zero-based original array positions, never track IDs. `P/Protocol.kt:113–141 fromPeer`, `H/HandoffProtocol.kt:29–78 cleaned/leftOut/bounded`.

```jsonl
{"t":"move","snapshot":{"songs":[{"id":"aaaaaaaaaaa","title":"Example","durationSec":180}],"index":0,"positionMs":4200,"playing":true}}
{"t":"moved"}
{"t":"remote","key":"SEEK_BY","value":-10000}
{"t":"ok"}
{"t":"now"}
{"t":"now_is","now":{"title":"Example","artist":"Artist","playing":true,"positionMs":4200,"durationMs":180000,"volume":45}}
```

Each request/reply pair above represents a **different** authenticated connection (`H/HandoffPeer.kt:263–305 serve`).

### Other Handoff variants

A minimal computer can return a sealed `{"t":"denied","reason":"Unsupported on this computer","unpaired":false}` for these features. Ordinary desktop Handoff explicitly redirects sign-in to its setup page, inherits refusals for unsupported features, and regular Handoff refuses `sync_mark`. `H/HandoffPeer.kt:61–92 HandoffLocal,288–304 serve,462–469 answer`, `D/connect/DesktopHandoff.kt:174 signIn`.

* `look{code:s}` → `ok`/`denied`. A theme code truncated to 64000 characters, applied only by Android TV. `H/HandoffProtocol.kt:256–258 Look`, `H/HandoffPeer.kt:289,529 serve/MAX_LOOK_CODE`, `H/Handoff.kt:677–682 useLook`.
* Bring your Prism transfers a ZIP of personal library data to an already paired TV. `bring_begin{size:l,sha256:s,chunks:i}` → `ok`/`denied`. Positive bytes ≤64 MiB, SHA-256 hex, chunks = ceil(size/262144). Then `bring_chunk{n:i,data:s}` with sequential zero-based n and standard Base64 of ≤256 KiB → `bring_got{n:i}` per chunk, then `bring_end{}` → `ok`/`denied` after length, digest and merge checks. 15 min deadline, final wait 120 s. Invalid order/encoding can close silently. Never consent to the first chunk for a computer. `H/HandoffProtocol.kt:260–277 BringBegin…BringEnd`, `H/BringTransfer.kt:27–84 send,91–131 receive`, `H/Handoff.kt:547–568 bringStarting/bringArrived`, `H/HandoffPeer.kt:345–349 request`.
* TV speaker mode uses `follow_start{state:FollowState}` → `ok`/`denied`, then keeps the same encrypted connection. Phone sends `follow{state:FollowState}` including 3 s keepalives and `volume{level:i}` (0–100). TV sends `where{at:TvWhere}` every second and on updates, `act{act:TvAct}` on local changes. Either sends `follow_end{back:b=false}`, back indicates return to phone. Active follower stops on end. Phone requires `challenge.tv`. `H/HandoffProtocol.kt:97–154,279–304 FollowState/TvWhere/TvAct/HMsg`, `H/HandoffPeer.kt:295–300,452–457 serve/request`, `H/TvCast.kt:89–116 start/end,389`, `H/TvFollower.kt:37–62 run,78–90 end/apply,226`.

```text
FollowState {songs:[Song],index:i,playing:b,seekTo:l=-1,seq:l=0,repeatOne:b=false,title:s="",acts:l=0}
TvWhere {songId:s?,positionMs:l,playing:b,buffering:b=false,durationMs:l=0,volume:i=0,seq:l=0}
TvAct {kind:s,positionMs:l=0,index:i=-1,songId:s?=null,songs:[Song]=[],n:l=0}
```

Follow songs are in play order around the current item (one before, 24 ahead). On receipt consider at most the first 200, filter and remap, truncate title to 200, clamp seek to ≥−1 (`H/TvSync.kt:11–18 TvSync,148–165 FollowState.cleaned`). Index −1 means unavailable, `seekTo` ms −1 none. `seq` increases and is echoed. Acts `play/pause/seek/pick/replace` are numbered from 1, `acts` acknowledges the latest applied, stale phone updates are ignored. `H/HandoffProtocol.kt:97–154 FollowState/TvWhere/TvAct`, `H/TvFollower.kt:86–111 apply`.

## Computer setup, consent and account behavior

**Recommendation** expose the setup receiver only for explicit pairing. For LiveLink offer a Sync-only QR like `prism://pair?h=192.168.1.10&p=47321&n=PrismBridge&c=482913&y=1&sp=47323` with the actual fresh code, ports and address. Never log or publish it. Omit `s`. For ordinary Handoff, omit both `s` and `y` or let the user select the computer in the output picker. These are derived examples from `R/ConnectReceiver.kt:513–530 pairingLink,625 enc` and `H/Handoff.kt:341–366 pairFromLink,398–448 answerLinkPair/pairWith`.

* Android reads `h`, `p` (1–65535), `c` (filter digits, exactly six), optional `n` (trim, max 60), `s=1` sign-in offer, `y=1` Sync, `sp` optional Sync port 1024–65535. UTF-8 URL encoding, spaces `%20`. The user confirms the link on Android. Desktop QR is UTF-8, error correction M, encoder margin zero (`R/PairingQr.kt:16–22 QrModules.of`). Typed Settings → Sync takes address and six digits, trims address ≤60 with no whitespace, slash or @, parses a single colon as port separator, default 47321. Sync forces a new code pairing, including with an existing ID. QR has no expected ID. `H/Handoff.kt:341–382 pairFromLink/pairForSync,398–426 pairWith`, `C/sync/control/PhoneSyncPairings.kt:159–175 SyncTyping`, `A/ui/components/HandoffDialogs.kt:48–61 HandoffDialogs`.
* Setup receiver uses the same Handoff v2 cryptography, requires phone kind (trim/lowercase ASCII 1–20), non-TV and no contradictory saved kind. Requires nonblank device ≤64 without `|` or ISO controls, 32 hex nonce chars, 32-byte key. One pairing in progress, same 5/20 rate limits, 6/3 sockets. Consumed code reopens after 20 s when needed. After proof, 30 s deadline and 20 s reads, finish window 15 s, account-switch question 90 s, caller waits 110 s for sign-in reply. Accepts only `ok`, `sign_in`, `sync_mark` after proof, denies other recognized commands. `R/ConnectReceiver.kt:215–232 freshCodeLater,279–354 serve,360–397 pair,498–511 pairAllowed,545–560,589–611 isNonce/isDevice/kindOf`, `H/HandoffPeer.kt:443–448,525 request/COMPUTER_SIGN_IN_MS`.
* With `y=1` and either no sign-in request or phone signed out, Android sends **on this fresh sealed session** `sync_mark{acct:s="",ack:b=false}` with caller proof below and `ack:true`. Computer checks fresh pairing, an open setup page (sign-in or Sync), phone identity and acceptable account verdict, marks locally and answers `sync_marked{}` or `denied`. Caller sends `ok{}` after `sync_marked` and marks its own side. With `ack=true` remove a newly added mark if the final `ok` is lost. Legacy false needs no receipt. A noncomputer gets pair-only `ok`. Ordinary Android Handoff server never marks on inbound requests. `C/sync/control/PhoneSyncPairings.kt:125–147 syncPairNow/accountsAllow`, `H/HandoffPeer.kt:290–291,398–409 serve/request`, `R/ConnectReceiver.kt:333–350 serve,405–409 answered`, `D/signin/SignInController.kt:79–87 pairingForSync,151–165 syncMark`.
* With `s=1` and a logged-in phone, the first connection completes pairing only. After separate user approval (`A/ui/components/TvRemote.kt:228–240 TvSignInAsk`), Android opens another proved connection and sends `sign_in{values:{s:s},account:s,sync:b=false,ack:b=false}`. Only a previously paired TV or computer is eligible. Values are backup-tagged strings (`s:` text, `i:`/`l:` decimal), allow-list `cookie,visitor_data,data_sync_id,auth_user,account_name,account_email,account_avatar`. `account` is email or name. Desktop validates the session, asks before switching account, saves, optionally marks Sync, answers `ok` or `denied` and expects `ok` back for acknowledged Sync. Android marks only on success. The bridge should **never request this flow**, decline without retaining the body. `H/HandoffProtocol.kt:232–254 SignIn/SyncMark`, `H/Handoff.kt:424–478 pairWith/sendSignIn,998–1013 afterPair/SIGN_IN_KEYS`, `H/HandoffPeer.kt:340–344,443–449 request`, `D/signin/SignInStore.kt:52–76 from,94–118 sameAccount/untag`, `R/ConnectReceiver.kt:411–458 takeSignIn/askSwitch`.
* Phone persists `y:<id>="1"`, suspension `ys:<id>` and account binding `ya:<id>` when known. Binding is hex SHA-256 of `prism-sync-marks|` + normalized account key. Marking clears suspension. Known account change can drop marks. A marked, unsuspended pairing is needed for `keyFor`. Setup queues eligibility for a one-time copy offer, an optional mirror prompt and first sync. `C/sync/control/PhoneSyncPairings.kt:26–91 mark/accountChanged/keyFor,107–115,182–197 SyncAccount`, `C/sync/control/SyncControl.kt:110–122 SyncSetup.paired`, `H/Handoff.kt:178 syncSetup,434–440 pairWith`.

### Account proof

Use the **caller → receiver session key** Kcs even for the receiver's account proof, fresh per session. Known identity = YouTube `dataSyncId` split on literal `||`, trim segments, remove empties, rejoin with `||`. For a known identity send `hex(MAC(MAC(Kcs,"prism-sync-account-check"), side || "|" || normalizedKey))`. Side `c` for caller and `s` for server. For a truly signed-out endpoint send literal `"out"`. Signed in with still unknown ID sends `"hold"`. Phone may try for 10 s to obtain its own ID. No raw account identifier in this exchange. `C/sync/control/PhoneSyncPairings.kt:182–208 SyncAccount/SyncIdentity,226–275 SyncAccountCheck`, `H/Handoff.kt:155–169 ensureSyncAccount`, `H/HandoffPeer.kt:401–403 request`, `L/SyncWire.kt:309–311,356–358 SyncHandshake`.

Evaluation in order: either signed out → PENDING → GO, else local unknown or remote proof not 64 lowercase hex → HOLD → defer, else equal proof → SAME → GO, else OTHER → suspend Sync until re-paired. Pairing itself rejects only OTHER. **Inference** a daemon with no YouTube session can honestly participate without handling cookies even when the phone is signed in. Never claim a different account state to override a refusal. `C/sync/control/PhoneSyncPairings.kt:142–147 accountsAllow,246–265 verify/settle`, `L/SyncRounds.kt:257–278 SyncAccountGate`.

## Sync link — separate binary TCP service

### Discovery, reconnection and session establishment

`SyncIds.announcement` generates `n=hex(random16)` and instance `prism-` + first 12 characters of n. For each of up to 20 eligible pairing keys compute first 12 lowercase hex characters of `MAC(P,"prism-sync-tag|" || advertiserKind || "|" || n)`. Pad with random 12-hex tags to a positive multiple of four, shuffle and concatenate **without separators** as TXT `t`. No clear device ID. Receiver accepts `n` of 16–64 lowercase hex chars, `t` length multiple of 12 up to 240, matches a whole chunk for the opposite role. Only `phone` ↔ `computer`. Android reads only these TXT fields (255 char cap), normal/patient resolve 6/10 s, network-scoped on API ≥33. `L/SyncTransport.kt:88–135 SyncIds`, `L/AndroidSyncDiscovery.kt:30–99 announce/browse/resolve`.

`SyncNode` rotates announcements every 6 h, reopens on home change, shuts on loss of home or last pairing. Tracks up to 32 found services with two hosts each, newest first, prioritizes last successful endpoint among up to eight distinct usable addresses. A saved address book holds up to 32 `device IP port` lines. Seeds come from approved QR `sp` or default, a successful dial updates address and port, authenticated inbound traffic updates IP with known/default listener port, never the ephemeral source port. Android binds outgoing Sync sockets to the chosen network. No dedicated HTTP health check. Data sync bundles traffic with 3 s idle, tries saved address if undiscovered, waits 15 s for discovery (forced 30 s), backoff doubles 30 s to 30 min and can reset on location change. `L/SyncNode.kt:53–101 SyncAddressBook,125–142,169–201 remember/cameIn/lastKnown,265–293 start,305–376 announce/heard,389–423 match`, `A/AppContainer.kt:1131–1154 syncLink`, `L/SyncTransport.kt:195–228 open,261`, `L/SyncRounds.kt:284–313 SyncBackoff,480–497 start,529–580 find/carry`.

Every record including each handshake step is `len:u32be || payload[len]`. Length excludes itself, reject high bit set, over limit or incomplete. Flush each frame. Max handshake payload 512 bytes. Sequence and validation from `L/SyncWire.kt:78–182 SyncWire/Hello/transcript,282–364 SyncHandshake.call/answer`.

```text
C → S  frame("PSYN" || 01 || u8(idLen) || device || u8(kindLen) || kind || raw_pub32 || raw_nonce16)
S → C  frame(same format, server's own fresh values)
T = prism-sync|v1|<C.device>|<S.device>|<C.kind>|<S.kind>|<hex(C.pub)>|<hex(S.pub)>|<hex(C.nonce)>|<hex(S.nonce)>
C → S  frame(ASCII(proof("c")))       # 64 hex characters
S → C  frame(ASCII(proof("s")))
C → S  frame(seal_Kcs(01 || requestBody))
S → C  frame(seal_Ksc(02 || answerBody)) or frame(seal_Ksc(03 || errorText))
```

Here `01`, `02`, `03` denote single bytes. ID UTF-8 bytes 1–64 matching `[A-Za-z0-9-]+`, kind ≤16 lowercase ASCII, enforce partner role, no trailing bytes. Reject self, absent/suspended/unmarked pairing, contradictory role, wrong expected ID, wrong key length, all-zero shared secret or failed proof. Failure normally closes without error. Derive Kcs/Ksc with the **existing P**, new Z and Sync T as above, counters reset on each connection. Sequential requests and replies, no unsolicited push, no Base64 or LF. Recheck pairing per exchange. `L/SyncNode.kt:150–156 pairingOf`, `L/SyncWire.kt:142–182,230–262,287–358 Hello/SyncSession/SyncHandshake`, `L/SyncTransport.kt:195–198 keyOf,230–259 exchange,351–378 serve`.

Default body ≤12 MiB, encrypted frame ≤12 MiB + 17, total simultaneous receiving budget 24 MiB. Connect 4 s, initial inbound hello 2 s, handshake 5 s overall, idle server 30 s, body 60 s, exchange 60 s, handler 45 s. 16 sockets, four/address, 20 handshakes/address/min, 60 total/min. Wrong type, bad seal, empty decrypted payload or excess budget closes. Transport error type 3 has UTF-8 plain text **inside** seal, `unavailable` (no handler), `failed` (exception/timeout), `too-big` (oversize result), client retains first 40 chars. `L/SyncWire.kt:36–90 SyncLimits/SyncWire,230–273 SyncSession`, `L/SyncTransport.kt:230–259 Conversation,268–286 HandshakeLimiter,338–399 SyncServer`.

### Body selector and data refusal

First exchange on **each** session is bare UTF-8 JSON with no selector. Send `{"op":"account","proof":"out"}` for a signed-out caller, answer `{"proof":"out"}` for a signed-out server. Use the genuine identity formula above in each role. `Request{op:s,hello:SyncHello?=null,batch:SyncBatch?=null,proof:s?=null}` → `Answer{batch:SyncBatch?=null,hello:SyncHello?=null,refused:b=false,proof:s?=null,reason:s?=null}`. Unknown keys ignored, defaults omitted. Only once, both peers must settle GO before other operations. The actual app then requires **one selector byte inside** the body, echoed in the reply. `00` denotes data, `01` Live. Example plaintext bytes `01 01 7b … 7d` for a live request, `02 01 7b … 7d` for its answer. `L/SyncRounds.kt:43–71 Request/Answer,127–168 handler/accountAnswer,257–278 SyncAccountGate,543–564 carry,587–604 plug`, `A/AppContainer.kt:1050–1059 phoneSyncLazy`.

**Recommendation for a playback-only bridge.** Handle account check normally. For selector `00` answer with selector `00` and `{"error":"refused"}` for data, `{"error":"bad-request"}` for the one-time copy probe. Do not request any pages or process their contents. This is an application answer (outer type 2), not a transport error. The first is surfaced as SyncFailure.OTHER and interrupts that data round, the second makes OnceSender report an old/unsupported peer and skip sending. A successful live connection is independently authenticated. There is no advertised live-only Sync mode, so failed sync status and future retries are expected. **Unknown** how often a particular installed phone will notify its user. `C/sync/SyncRunner.kt:731–739,766–784,1006–1019,1071–1080 failureOf`, `C/sync/once/OnceCopy.kt:167–194 can/send`, `V/LiveLink.kt:392–418 session/exchange`.

**Data channel field reference.** These envelopes identify what to decline. No implementation of personal library merge is required to transport live commands. Production `SyncRunner` uses UTF-8 JSON with defaults emitted, unknown keys ignored. `device` in replication is a store identity (`engine.store.device`), separate from the authenticated pairing lookup. `C/sync/SyncRunner.kt:191–196 SyncRequest/SyncReply,735–785,825–878 serveNow,1058–1068 encode`, `C/sync/Change.kt:26–41 Change,76–138 SyncHello/SyncBatch/Head`, `C/sync/Clock.kt:12–25 Stamp`.

```text
SyncRequest {device:s,hello:SyncHello?=null,batch:SyncBatch?=null,yields:b=false,page:i=0}
SyncReply   {batch:SyncBatch?=null,hello:SyncHello?=null,error:s?=null,yields:b=false}
SyncHello   {device:s,seen:{s:l},protocol:i=2,retired:{s:s}={}}
SyncBatch   {device:s,changes:[Change],seen:{s:l},protocol:i=2,answers:s?=null,more:b=false,yourHead:Head?=null}
Change      {seq:l,kind:s,id:s,stamp:Stamp,value:s?=null}
Stamp       {wall:l,counter:i,device:s}
Head        {seq:l,stamp:Stamp,digest:s=""}
```

* Caller sends hello → batch + hello, repeats updated hello with incremented page while more, then sends batches using peer's latest hello → hello when more, empty success reply on last. `yields` resolves whose settings win when seeding. `seen` maps origin to sequence. Null value means deletion, otherwise opaque kind-specific text. Stamp ordering is wall ms, counter, device. Hello fingerprint = first 12 bytes SHA-256 hex over `protocol|device` + sorted `|device=seq` entries + sorted `|r:device=hash` retired entries. Although nullable on decode, `answers` must reference a remembered hello fingerprint to apply a batch (`C/sync/SyncStore.kt:363–385 batchFor,423–444 apply`). Head digest = first 8 SHA-256 bytes hex over kind, NUL, id, NUL, value (single 0x01 if deleted). Errors `not-paired newer older data bad-request other refused full account-pending`. `C/sync/Change.kt:26–68 Change/Merge,76–138 fingerprint/Head.of`, `C/sync/SyncRunner.kt:735–785,827–878,1006–1045 errorFor`.
* Typical page targets 5000 changes/2 MiB, 200 pages, inbound 20000 changes/16 MiB accounting (transport cap still applies), 1000 devices plus 32 retired. Incoming nonempty kind and ID ≤4096, seq >0, origin nonblank ≤64, value JSON size ≤8000000. Clock floor 1796083200000 ms, hybrid clock ignores remote drift >5 min or counter >1073741823, change validity separately allows nonnegative wall up to 366 days ahead. These are data rules, **no wall-clock tolerance in pairing/AEAD**. `C/sync/SyncStore.kt:365,428,786–790 wellFormed,908–949 limits`, `C/sync/Clock.kt:44–69,86–110 HybridClock`.
* The other `SyncRounds.handler(engine,gate)` speaks bare `Request`/`Answer` after account, `pull` with hello → batch, `hello` → hello, `push` with batch → empty or refused with reason `STORE_FULL TOO_MANY_PAGES TOO_MANY_DEVICES PAGE_TOO_BIG NEWER_PROTOCOL OLDER_PROTOCOL OTHER`. **Do not select this overload for Android production.** `L/SyncRounds.kt:79–118 exchange/handler,587–604 plug`, `C/sync/Change.kt:144–160 SyncRefusedException`.
* One-time copy shares selector 00, identified by exact initial bytes `{"once":`. `OnceAsk{once:s,lastFm:Last?=null,spotify:Spotify?=null,settings:{s:s}?=null}`, `Last{user:s,key:s,app:s,over:s?=null}`, `Spotify{clientId:s?=null}`. `{"once":"can"}` precedes `send`. `OnceAnswer{once:s?=null,about:About?=null,lastFm:s?=null,spotify:s?=null,settings:i?=null,error:s?=null}`, `About{lastFmApp:s?=null,lastFmUser:s?=null,spotifyApp:b=false,spotifyWeb:b=false,spotifyUser:s?=null,settings:b=false}`. Success `once:"ok"`, about on probe, `DONE/TAKEN/NO` per integration and count for settings on send. 64 KiB ask, 45 s exchange, errors `not-paired`/`bad-request`. Last.fm can include a real session key. Android supplies a sender, desktop plugs in the answerer. `C/sync/once/OnceCopy.kt:25–100 OnceWire,114–137 OnceAnswerer,150–205 OnceSender`, `A/AppContainer.kt:1089–1110 onceMine`, `D/sync/DesktopSyncLink.kt:99–107 plug`.

## LiveLink in Prism v1.9.1 — state, controls and Play here

Live view defaults off and the Android switch appears only with Sync peers. The UI watches unsuspended peers while enabled and visible (1 s hide debounce). Serving requires enabled live view, not foreground visibility. Both sides can open sessions, so support concurrent inbound and outbound sockets. Local playback takes priority, with a remote “also” state, otherwise retain current playing peer or choose most recently started. A previously playing remote can remain displayed paused for up to 10 min. `A/data/prefs/Settings.kt:550 liveView`, `A/ui/screens/settings/SpeakersTvsBrowserPage.kt:119–129 SpeakersTvsBrowserPage`, `A/AppContainer.kt:1064–1070 liveLink`, `V/LiveLink.kt:175–205 start,365–381 settle,599–621 onRequest`.

### JSON inside selector 01

`V/LiveWire.kt:16–108 LiveWire/Ask/Say/SongOut/NowOut`, `V/LiveRemote.kt:76–97 LiveKind/LiveSong`. Unknown fields ignored, defaults normally omitted, no `t` field.

```text
Ask {op:s,since:l=0,id:s="",key:s="",value:l=0,song:SongOut?=null}
Say {seq:l=0,now:NowOut?=null,no:s?=null,snapshot:Snapshot?=null,idle:b=false}
SongOut {id:s?=null,title:s="",artist:s="",cover:s?=null,kind:s="SONG"}
NowOut {song:SongOut,playing:b,buffering:b=false,positionMs:l=0,at:l=0,speed:f=1,
        durationMs:l=0,volume:i=-1,coming:[SongOut]=[]}
```

* Ask JSON ≤8192 bytes. `do/take/taken` need an id matching `[0-9a-f]{8,40}`, Prism generates 16 random bytes as 32 hex. Validate `VOLUME` 0–100, `SEEK_TO` 0–604800000 even before dispatch. Answers ≤256 KiB except `take` ≤4 MiB. Reject negative seq, idle+playing, position/duration outside 0–604800000, `at` outside [0,2^52], speed outside 0.1–10, volume outside −1–100 (−1 unknown), more than 20 coming. Ignore snapshot except for take, where size ≤2000, order length ≤song count, index in bounds and position valid before cleaning. Bad ask triggers `LiveBadMessage`, transport `failed` and session end. `V/LiveWire.kt:69–116 ask/say/queue/now`, `V/LiveLink.kt:594 newId`, `L/SyncRounds.kt:137–144 handler`, `L/SyncTransport.kt:367–387 answerOf`.
* Kind `SONG VIDEO EPISODE STATION FILE`, unknown defaults SONG. Strip ISO controls, limit title 300/artist 200 without splitting surrogate pairs. Null ID keeps title and artist but drops cover, including files and RSS. Non-null ID must pass `fromPeer`, cover ≤600 and approved suffix. On phone `playing` includes buffering with play requested. `coming` is the first 20 upcoming items in play order. `V/LiveWire.kt:119–160 song/out/same`, `V/PhoneLive.kt:38–45 plays,60–87 coming/now/setVolume`, `T/sync/live/LiveWireTest.kt:36–53 aFileLeavesNothingOfItself/aFeedsEpisodeLeavesOnlyTitleAndArtist`.

```jsonl
{"op":"watch"}
{"seq":1,"now":{"song":{"id":"aaaaaaaaaaa","title":"Example"},"playing":true,"positionMs":4200,"at":12345,"durationMs":180000,"volume":45}}
{"op":"watch","since":1}
{"seq":2,"now":{"song":{"id":"aaaaaaaaaaa","title":"Example"},"playing":false,"positionMs":6100,"at":14245}}
{"op":"do","id":"12345678","key":"SEEK_TO","value":50000}
{}
{"op":"do","id":"12345679","key":"PICK","value":0,"song":{"id":"bbbbbbbbbbb"}}
{"no":"gone"}
```

These are successive decoded examples. Put controls on their own session so a held watch cannot block them (`V/LiveLink.kt:312–340 watch,469–521 post/carry`).

### Server and client behavior

1. `watch` starts `since=0` per session, reply with current state, first seq 1, no song means absent/null now. Next ask echoes seq. Hold equal seq for up to 25 s or until change, disable or superseding watch. Re-read before reply. Pace by ≥250 ms per peer after answers. Increment on first read, change to any state except `positionMs/at` or deviation **>1000 ms** from predicted position. Client allows 30 s, waits 250 ms between watches, drops after three consecutive fast unchanged answers (<12.5 s, excluding first). `idle:true` when first/no-news timeout, hidden and not playing lets watcher rest instead of polling. `V/LiveLink.kt:86–120 LiveTimes,312–340 watch,635–657 hold,672–685 look,752–757`, `V/LiveWire.kt:166–174 moved`.
2. `at` is monotonic **milliseconds since this LiveLink instance started**, independent clocks. Translate using `at + min(localReceiveMs − remoteAt)` over last eight samples per session. Advance by nonnegative elapsed × speed only when playing and not buffering, truncate to long, cap at positive duration. Reuse old clock for equal speed/duration and position delta <250 ms. Upstream fixture: for offsets −3600000, 0, +3600000, pairs (10000+offset,10020) and (12000+offset,12900) produce 10020 and 12020. Clock (50000,1000,1.5,60000) gives 53000 at 3000, 60000 at 100000, 50000 at 0. `V/LiveLink.kt:343–359 took,675–684 look`, `V/LiveWire.kt:187–196 LiveLag`, `V/LiveRemote.kt:104–115 LiveClock`, `T/sync/live/LiveWireTest.kt:130–142 thePlaceIsRightWhateverTheOtherClockSays`.
3. `do` accepts only `PLAY PAUSE NEXT PREVIOUS SEEK_TO VOLUME PICK`. VOLUME is absolute percent. PICK includes `song` and zero-based `value` into coming. Revalidate the item there, else find first equivalent among first 20, comparing ID if either has one, else title and artist. No current song or missing pick → `gone`. Success `{}`, errors `{"no":"off"}` (disabled or pairing lost), `unknown` (op/key), `gone`, `busy`, `stays` (untransferable), `failed` (player error). Cache results including in-flight work for `do` and `taken` by **(device,id)** across connections, last 128 entries. `take` is separate. Client coalesces pending seeks/volume, uses 5 s per exchange, two attempts with same ID, ordinary deadline 10 s, closes idle command session after 15 s. `V/LiveLink.kt:439–459 press/result,469–521 post/carry,599–621 onRequest,687–720 once/pressed/placeOf,748–757`.
4. `{"op":"take","id":"abcdef12"}` → `{"snapshot":…}` with cleaned queue and left count. Keep playing. Store latest offer per device with ID and monotonic time. Busy if simultaneous local Play here, gone if no snapshot, stays if current item invalid. Caller cleans and starts **playing=true** even for paused snapshot. Only on success send `{"op":"taken","id":"abcdef12"}`. Server consumes matching offer within 60 s, steps aside, answers `{}`, otherwise `gone`. Local Play here invalidates outstanding offers. Client retries notification within 12 s. A definite failure when remote not known paused makes caller step aside, uncertain delivery can leave local playback running. `V/LiveLink.kt:526–591 playHere/take/tell,722–746 give/handedOver`.
5. `{"op":"here"}` is a reverse wakeup for recent watchers (≤12 h) without an active hold when playback starts. Answer `{}` if following, `gone` otherwise, `off` if disabled. Here and initial watch clear quiet state. Watch sessions try listed or saved endpoint, then discovery up to 15 s. Failures keep stale state 5 s, back off 1/5/15/60 s, reset after 20 s healthy. Without listing, wait for a new signal after two initial or four previously connected failures. Watch `no:"failed"` retries, other non-null `no` or type-3 `failed` from older peer quiets for 10 min unless woken. `V/LiveLink.kt:86–120 LiveTimes,247–340 follow/rest/watch,392–419 session/exchange,599–610 onRequest,660–669 playsAgain`.

### What the Android user actually gets

Android's live player sends play or pause explicitly, converts seek-by to absolute seek, and sends volume changes and queue picks. The Next button depends on nonempty `coming`. Like operates on Android's own library. A visible Play here button invokes the live `take/taken` path. This explains why an authenticated `now_is` response alone does not enable this UI. `A/ui/player/live/AwayPlayer.kt:72–79,102–119 seekBy/togglePlay/playComing`, `A/ui/player/live/LivePlayer.kt:290 PlayHereButton,671–709 LiveLike/LiveTransport/LiveVolume`, `A/ui/player/live/LiveQueue.kt:29–46 LiveQueue`, `A/ui/player/live/LiveScreens.kt:75–110 follow/playHere`.

## HTTP browser remote

**Confirmed scope.** User enables “Control from a browser” on the host. Open its displayed `http://<address>:<port>/` manually, preferred TCP 47320, ephemeral fallback. This is browser → Prism, opt-in, a separate code and cookie. The host serves playback state, controls, partial queue edits, search, song playback, lyrics and artwork. No audio stream, whole-queue transfer, Handoff approval, Sync mark, remote endpoint registration, account export or mechanism for the phone's native UI to drive a computer through this API. `A/ui/screens/settings/SpeakersTvsBrowserPage.kt:103–108 SpeakersTvsBrowserPage`, `H/WebRemote.kt:75–121 WebRemote.start/address`, `H/RemoteServer.kt:129–168 RemoteApi/RemoteServer,179–223 handle,283–288`, `D/connect/DesktopConnect.kt:93–113 start/remoteAddress`.

### HTTP framing shared by browser APIs

* `HttpServer` takes one HTTP/1.x request per connection, request line and ISO-8859-1 headers terminated by CRLF CRLF. Methods uppercased, header names lowercased, last duplicate wins. Decode path as UTF-8 percent escapes preserving literal plus, query split on `&` then first `=` with URL decoding (plus becomes space). Body exactly Content-Length bytes, missing/unparseable length treated as zero, negative rejected, **any Transfer-Encoding rejected**. Send UTF-8 JSON, `Content-Type: application/json` and correct byte count. The handler reads text without validating that MIME. Unknown JSON keys are ignored. `H/HttpServer.kt:69–83 HttpRequest,249–302 read/readHead/parseQuery`, `H/RemoteServer.kt:179–195 handle,227–231 pair`.
* HTTP/1.1 response, `Connection: close`, Content-Length for fixed bodies, HEAD suppresses bytes. JSON `application/json; charset=utf-8` and no-store, text `text/plain; charset=utf-8`. Default 16 KiB headers and 24 connections, remote body 16 KiB, read timeout 15 s then disabled while handling. Bad framing 400, excess body 413, pool full 503, no handler response 404, unexpected exception before response 500, disallowed source or I/O failure may just close. 409 can have reason phrase `Status`, use numeric code. `H/HttpServer.kt:87–131 HttpResponse,145–176 start,193–246 acceptLoop/serve,278–292 readHead`, `H/RemoteServer.kt:160 http`.
* Browser remote accepts `Lan.isLocal` sources (includes loopback/ULA, excludes ordinary CGNAT), requires Host shaped like dotted IPv4, localhost, `*.local`, or bracketed IPv6-style address, otherwise 403 text. API accepts GET and POST only (405), every POST needs `X-Prism: 1` or 403 `{"error":"header"}`. Response headers include no-store, DENY framing, nosniff, no-referrer, same-origin CSP with permitted image hosts. Clear HTTP, no body encryption, message MAC, replay counter or timestamp check. **Recommendation** avoid this path for the daemon if browser bearer cookies are out of scope. `H/HttpServer.kt:19–43 Lan,145–151 HttpServer`, `H/RemoteServer.kt:160–195 security/handle`.

### Pairing and routes

`GET /api/hello` (also POST with header) → 200 `{"paired":false,"name":"Phone","version":1}`. `POST /api/pair` takes e.g. `{"code":"482 913","name":"Browser"}`, GET gives 405. Digits only are compared to a displayed random 100000–999999 code. Optional name trimmed to 60, blank → `A browser`. Success 200 `{"ok":true}` with `Set-Cookie: prism_remote=<64 lowercase hex>; Path=/; Max-Age=31536000; HttpOnly; SameSite=Strict`. New random 32-byte token, rotate code. Persist `b:` + hex SHA-256 of token text → name, pairedAt, lastSeen (epoch ms, U+0001 separators), refresh lastSeen at most once per minute. Bad code delays 700 ms then 403 `{"error":"code"}`. Five misses/address trigger 60 s lock, doubling up to ×64. Twenty within 10 min globally lock 60 s and rotate. Locked returns 429 `{"error":"locked","seconds":60}` and Retry-After in seconds. `H/RemoteServer.kt:35–124 RemoteAuth.pair/check/hash,179–195 handle,227–240 pair,283–288`, `H/WebRemote.kt:75–81 prefs`.

Other API paths require `Cookie: prism_remote=<token>` or 401 `{"error":"pair"}`. Authenticated unknown route or unsupported GET/POST combination gives 404 `{"error":"unknown"}`. Missing `action`/`song` gives 400 `{"error":"action"}`/`{"error":"song"}`. Malformed POST object generally becomes empty. Command result 200 `{"ok":true}` or 409 `{"ok":false}`. `H/RemoteServer.kt:194–225 handle/ok`.

| Method and path | Body, result and limits | Source |
|---|---|---|
| GET `/api/state` | 200 RState below | `H/WebRemote.kt:169–214 rsong/stateNow/volume` |
| GET `/api/events` | 200 `text/event-stream; charset=utf-8`, `X-Accel-Buffering: no`, no length. Write `retry: 3000` + two LFs, then `event: state` LF `data: <single-line RState>` LF LF immediately, on change (80 ms coalescing) and at 5 s heartbeat. Recheck auth each time. Beyond six streams 503 `{"error":"busy"}`. | `H/RemoteServer.kt:243–266 events,287–288` |
| GET `/api/search?q=…` | Query ≤200 characters, 15 s search, 200 `{songs:[RSong]}` up to 25, blank → empty, failure adds `error:s`. | `H/RemoteServer.kt:200 handle`, `H/WebRemote.kt:261–269 search` |
| GET `/api/lyrics` | 200 RLyrics, no song → `{"id":null,"synced":false,"lines":[]}`. Skip live/episode, 20 s fetch. | `H/WebRemote.kt:288–309 lyrics` |
| GET `/api/art?id=…` | Queue item with Android external album art URI only → 200 image/jpeg, max-age=3600, otherwise 404. Desktop returns no local art. | `H/RemoteServer.kt:201–204 handle`, `H/WebRemote.kt:311–316 art`, `D/connect/WebRemoteDesktop.kt:264 art` |
| POST `/api/control` | `{action:s,value:l?=null}`, `play pause toggle next previous shuffle repeat seek volume`, seek needs nonnegative absolute ms (negative clamped), volume needs percent clamped 0–100 (cast or media stream). Example `{"action":"seek","value":4200}`. | `H/WebRemote.kt:216–242 control` |
| POST `/api/queue` | `{action:s,index:i=-1,to:i=-1}`, `jump remove move`. Valid absolute queue index required, cannot remove current, move requires valid to. | `H/RemoteServer.kt:209–212 handle`, `H/WebRemote.kt:244–259 queue` |
| POST `/api/play` | `{song:Song or RSong,mode:s="now"}`. Decode nested `s` if present then `fromPeer`. `next` inserts next, `later` appends, anything else plays immediately. | `H/RemoteServer.kt:213–216 handle`, `H/WebRemote.kt:271–283 play` |
| POST `/api/forget` | Empty object sufficient, revoke current token by hash prefix, return 200 ok, clear cookie with Max-Age=0. | `H/RemoteServer.kt:99–107 forget,217–220 handle` |
| Non-API pages | No pairing required. `/` maps to index.html, one filename only, no `..` or path separators. html/js/css/svg/png/json (manifest)/ttf assets, otherwise 404. | `H/RemoteServer.kt:182,268–278 page` |

```text
RSong {title:s,artist:s,album:s?=null,art:s?=null,durationMs:l,s:Song}
RItem {index:i,song:RSong,at:s}
RState {song:RSong?,positionMs:l,durationMs:l,playing:b,buffering:b,shuffle:b,smart:b,
        repeat:i,volume:i,output:s,source:s,lyricShift:l,lyricPicks:i,canNext:b,canPrevious:b,queue:[RItem]}
RLyrics {id:s?,synced:b,source:s?=null,lines:[RLine]}
RLine {t:l,e:l,x:s,w:[RWord]=[],bg:[RWord]=[],gap:b=false,end:b=false}
RWord {t:l,e:l,w:s}
```

`playing` on Android is playWhenReady. Queue has last 20 `played`, current `now` when indexed and first 150 `next` with original indices. Volume −1 unknown. Lyric start/end in ms, `bg` background words, `end` alignment. Desktop omits `lyricPicks`, sets shift 0 and uses player volume. `H/WebRemote.kt:34–68 RState/RLyrics,90 json,169–214 stateNow,288–305 lyrics`, `D/connect/WebRemoteDesktop.kt:35–55 RState,153–189 state,245–268 lyrics/repeatOf`. Browser authentication and SSE regression coverage in `T/connect/RemoteServerTest.kt:95–129 onlyPairedBrowsersGetIn,188–220 liveStateStream,235–273 aBrowserTakenOffTheListHearsNothingMore/switchingTheRemoteOffEndsOpenPages`.

## Listen Together, Party and adjacent services

### Native shared session

This is an explicitly hosted group with optional guest controls, distinct from durable pairings. Host advertises `_prismlisten._tcp.local.`, `Prism · <name>`, no application TXT, TCP 47312 or ephemeral. Visitors browse or enter a host. Android admits local or same-network, max 32 guests, 6 s resolution preferring IPv4 and 5 s dial. Desktop requires home subnet and local, max 16. `P/Together.kt:341–360 host,425–438 advertise,456–509 startDiscovery/resolve,567–577 dial/join,820–827`, `D/connect/DesktopTogether.kt:204–222 Hosted,411–423 look,690–693`.

Raw TCP UTF-8 JSON LF with `t`, defaults emitted and unknown fields ignored. **Plaintext**, including four-digit code (1000–9999). First line ≤4096 bytes and 8 s both directions. Host switches to max 64 KiB guest lines, guest default 512 KiB. Initial garbage closes, later undecodable lines count against bucket 30, refill 0.5/s. Server limits pending 6, delayed replies 6, 3/address waiting, wrong code delay 700 ms, blocks each five failures/address from 1 min doubling to 60 min, rotates code every ten total failures and blocks from 30 s doubling to 30 min. `P/Protocol.kt:161–204 Wire/LineReader,210–271 Link`, `P/PartyRoom.kt:26–45 PartyDoor,51–112 enter/knock,175–225 serve/atTheDoor,274–277`, `P/PartyVisit.kt:114–125 reach,317–320`.

All native fields from `P/Protocol.kt:15–111 Msg`.

```text
hello    {name:s,code:s,version:i=1,speaks:i=1,device:s=""}
welcome  {hostName:s,version:i=1,party:s="",you:i=0}
denied   {reason:s}
state    {songs:[Song],positionMs:l,playing:b,buffering:b=false,sentAt:l,title:s="",
          guests:[s]=[],canControl:b=false,addedBy:{s:s}={}}
ping     {t0:l}                         pong     {t0:l,hostTime:l}
add      {song:Song,next:b}             added    {song:Song,by:s}
control  {action:s,positionMs:l=0}      bye      {reason:s=""}
ping2    {t0:l}                         pong2    {t0:l,t1:l,t2:l}
schedule {rev:l,song:s,positionMs:d,at:l,playing:b,loading:b=false,lengthMs:l=0}
step     {step:s,note:s=""}             people   {people:[Person]}
Person   {id:i,name:s,step:s,note:s=""}
```

* Guest sends e.g. `{"t":"hello","name":"Guest","code":"4829","version":1,"speaks":2,"device":"guest-1"}`. Reject version outside 1–2, choose min(2,max(version,speaks)). Wrong code or version → denied, full can close. v2 welcome carries party UUID and integer seat ID, host seat 0. Device token ≤64 allows reconnect and replacement of previous seat. Guest retries six times at 1.5 s × attempt after loss, stops on denied/bye. `P/Protocol.kt:22–30 Hello.common`, `P/PartyRoom.kt:77–88 knock,175–225 serve`, `P/Party.kt:85–96 Seat,168–171 everyone`, `P/PartyVisit.kt:114–169 reach/seated,175–200 stay/again,317–320`, `P/Together.kt:518–521,824 Visiting/RETRY_MS`.
* Host sends current song first plus 24 upcoming, guest list, control flag, song ID → guest attribution. Receiver keeps up to 25 sanitized songs or empty if first fails, 50 guests with names ≤32, title ≤200, relevant attribution only. Guest add is filtered, host broadcasts added. Guest control when enabled `play pause next previous seek`, seek clamped to length for nonlive tracks. No per-control success message. Seat add/control buckets 60 burst +2/s and 10 +5/s. Outbound queue 64, excess closes. `P/Together.kt:314–330 control,407–423 snapshot`, `P/Protocol.kt:144–159 cleaned`, `P/PartyRoom.kt:197–207 serve,236–246 added`, `P/Party.kt:96–123 Seat,237`.
* v1 uses elapsed ms, guest ping every 300 ms for five samples then 5 s. Offset = hostTime − (t0 + RTT/2), prefer minimum RTT, stale after 60 s. Advance only playing and not buffering from `sentAt`. Host refreshes state at least every 3 s for older guests. `P/Protocol.kt:278–302 ClockSync`, `P/PartyVisit.kt:142–146 seated,204–214 listen`, `P/Party.kt:201–215 run,238–241`.
* v2 uses **ns** for ping2 t0 guest send, pong2 t1/t2 host receive/send relative to party start, t3 local receipt. RTT=(t3−t0)−(t2−t1), offset=((t1−t0)+(t2−t3))/2. Outstanding t0 required, reject negative or >10 s RTT/host turnaround, host times ordered within 366 days. Keep 40 samples, select up to 10 within 50 ms of best, median offset until ≥6 span 20 s then linear drift bounded ±500 ppm. Initial 20 probes every 50 ms, uncertain 250 ms, playing 1 s, idle 5 s. Six unanswered and >6 s silence closes guest, host drops silent v2 guests after 20 s during playback. `C/playback/together/PartyClock.kt:39–118 onPong/fitted`, `P/Party.kt:85–88 partyNow,119–130 take,226–241 run,398–427 ask/tell`.
* v2 host sends state for metadata changes and schedule for playback changes. Schedule position is ms at party-relative ns `at`, extrapolate +(partyNs−at)/1e6 while playing. Positive revision, song ID ≤64, position −10000 ms through 48 h, length 0–48 h, anchor within ±48 h of current party time. Guest sends step `in/catching/out`, notes empty or `loading host refused away adding rough lossless looking`. Unknown step ignored, unknown note maps to empty. Host sends people on changes at ≥500 ms intervals. `C/playback/together/PartyClock.kt:129–144 PartyPlace`, `C/playback/together/PartyFollow.kt:26–53 PartyStep/PartyNote`, `P/Party.kt:119–130 take,200–226 run,416–427 tell`.

### Browser guests

Optional, party lifetime only. HTTP TCP 47326 or ephemeral. IPv4 local on Android, desktop home checks. Host/GET/POST/X-Prism rules as above. Limits 48 connections, eight/address, headers 8 KiB, body 2 KiB, request read deadline 6 s, handler deadline 20 s. Separate six-digit WebDoor code or 16 random bytes as hex in `http://host:port/#<invite>`. No playback controls or audio. `P/Together.kt:269–279 setWeb,393–394 webAllows`, `D/connect/DesktopTogether.kt:279 PartyWeb`, `P/PartyWeb.kt:34–49 PartyWebView,59–115 WebDoor,128–137,165–179 http,254–286 handle,465–499 LIMITS`.

* GET `/api/hello` → `{in:b,lang:s,dir:s,words:{s:s}}`, dir `rtl/ltr`. POST `/api/join` takes `{name:s="",code:s="",invite:s=""}`, use either code or invite. Normalize name to 24 and disambiguate. 200 `{"ok":true}` sets `prism_party=<64 hex>; Path=/; Max-Age=86400; HttpOnly; SameSite=Strict`. Store hash in memory. Max 30 guests, three/address (evict oldest on that address), evict >600 s quiet at capacity. Same code lock constants as RemoteAuth. 403 code/full, 429 locked with Retry-After. `P/PartyWeb.kt:80–105 knock,302–353 hello/join,465–493,522–538 webGuestName`.
* Other routes require guest cookie, else 401 `{"error":"join"}`. GET `/api/state` → `{name:s,now?:Track,next:[Track],mine:[Track]}`. Track has title, artist (strings ≤300), optional art URL and optional by name for now/next, mine includes `fate:"waiting"|"added"|"no"`. Next and mine up to 20 each. POST `/api/search` `{"q":"example"}` up to 100 → `{songs:[Track with id:s]}` up to 20, 12 s timeout, three simultaneous, 2 s spacing. POST `/api/suggest` `{"id":"aaaaaaaaaaa"}` must match one of last 100 offered, 10 s spacing → `{"fate":"waiting"}` or added/no. Up to five outstanding each per guest/address and 100 total. POST `/api/leave` → 200 ok and clear cookie. Errors 404 search/unknown, 409 already/queued, 429 slow/waiting, 503 search, domain errors include `error:s,text:s`. `P/PartyWeb.kt:254–299 handle/no/page,362–385 state,391–461 search/suggest,465–493`.

### Scheduled party links

No continuous peer connection. `https://music.youtube.com/watch?v=<firstID>#prism-party=<packed>`. Packed = unpadded URL-safe Base64 of big-endian `version:u8=1,startEpochSeconds:u40,count:u8` followed by 2–50 repetitions of canonical 11-char Base64url video ID decoded to eight bytes and duration 1–65535 s as u16, then u32 CRC32 of preceding bytes. Start ≥1796083200 s, at most 366 days ahead. Exclude local, RSS, live, episode, upload, unavailable. Derive slot from elapsed time and cumulative durations. `C/playback/together/PartyLink.kt:28–43 PartyPlan.where,54–138 PartyLink.pack/read/of`, `P/Together.kt:691–724 partyNow/joinByLink`.

### Renderer discovery and file servers are separate

`Discovery.kt` searches UPnP renderers via UDP SSDP `239.255.255.250:1900`, M-SEARCH MX=2, targets MediaRenderer:1, AVTransport:1, ZonePlayer:1, three rounds 350 ms apart. Google Cast uses `_googlecast._tcp` with `id/md/fn` and announced port. `LanHttp` handles local literal HTTP renderer requests with Host, Content-Length and Connection close, 10 s default overall, reads chunked/length/EOF responses with 64 KiB header and 2 MiB body limits. Description fetch uses 3/4/6 s connect/read/call and 512 KiB. These are unrelated to Handoff and Sync framing. `H/Discovery.kt:14–45 SsdpSearch,49–71 Describe`, `H/Upnp.kt:150–164 Ssdp.search`, `H/GoogleCast.kt:124–144 GoogleCastDevices`, `H/LanHttp.kt:31–78 intercept/exchange,86–124 head/headers,145–179 body`.

The separate Cast media server prefers TCP 47322. GET/HEAD `/cast/<random 16-byte hex token>/<published key>` serves MIME-specific bytes, first byte range only, 200/206/416, unknown path/token/key 404, other method 405. TV installer prefers 47325 GET/HEAD `/` or `/Prism.apk`, APK MIME with range handling. **Inference** implement neither for the computer role. There is no Handoff, Live or Sync request for the bridge to fetch or serve audio. `H/MediaServer.kt:10–84 MediaServer.handle/newToken`, `H/HttpServer.kt:306–334 ByteRange.parse`, `H/TvInstall.kt:14–59 handle,77–79`, `H/HandoffProtocol.kt:160–305 HMsg`, `V/LiveWire.kt:16–67 LiveWire`, `L/SyncRounds.kt:127–148 handler`.


## Minimal endpoint and privacy boundary

**Engineering recommendation.** Start with Handoff client and server and a real local approval screen. Add the setup receiver and Sync transport only for LiveLink. Keep the following boundaries explicit in the UI. The effects in this table are source-derived. Actual playback by Aeri remains unverified.

| Input | Recommended behavior and visible consequence |
|---|---|
| General Handoff | Process the requested playback metadata and user-approved commands. Refuse unavailable tracks before success. Decline `look`, `follow_start` and `bring_begin` with sealed `denied`. Do not invite a ZIP upload. Omit TV, Party, Cast and browser services. `H/HandoffPeer.kt:268–305 serve,410–436 request`, `H/BringTransfer.kt:27–84 send`, `D/connect/DesktopHandoff.kt:142–174 remote/signIn`. |
| Account and setup | Offer `y=1` without `s`, present the real code, explicitly approve Sync and use `out` only when genuinely signed out. Decline unsolicited `sign_in` without retaining values. The incoming envelope itself can already contain account data. A refused sign-in cannot establish the combined sign-in/Sync mark. Refusing `sync_mark` leaves ordinary pairing insufficient for Live. `H/Handoff.kt:424–478 pairWith/sendSignIn`, `R/ConnectReceiver.kt:333–350 serve,411–458 takeSignIn`, `C/sync/control/PhoneSyncPairings.kt:107–147 keyFor/syncPairNow`. |
| Library replication | Reject selector 00 data at the first request as described above. Sync can carry `playlist playlist.song folder folder.of album saved_playlist tag best_part cover lyric_offset user_lyrics song_version like dislike exclusion favorite_artist kept_playlist play look setting` and opaque change values. Do not claim success or advance a watermark. Settings can show a failed Sync reason or no last sync. Live view eligibility depends on paired devices, and its service has a separate request path. **Inference** refusal of a data round need not prevent Live commands. `C/sync/SyncKinds.kt:11–57 SyncKinds`, `C/sync/SyncRunner.kt:735–739,1071–1080 failureOf`, `A/ui/screens/settings/SpeakersTvsBrowserPage.kt:119–129 SpeakersTvsBrowserPage,136–149 syncNowValue`, `L/SyncRounds.kt:127–148 handler`, `V/LiveLink.kt:192–199 start`. |
| One-time copy | Decline `can` with `bad-request`. Pairing records a waiting timestamp. The automatic probe needs a successful sync at or after that timestamp. Manual opening is available for an unsuspended peer, and sending requires a selection. Decline unsolicited `send` too. Do not record integration keys, settings, raw bodies or QR codes. `C/sync/once/OnceOffers.kt:65–103 paired/due/lookForDue,120–165 open/send`, `C/sync/once/OnceCopy.kt:167–194 can/send`, `A/ui/screens/settings/SpeakersTvsBrowserPage.kt:161–199 SyncRows`. |

## Additional upstream interoperability fixtures

* With caller and receiver IDs `a,b`, keys `ck,rk`, nonces `cn,rn`, flags false,true and kinds `"",computer`, expect `v2|a|b|ck|rk|cn|rn|01`. Setting the first kind to `phone` appends `|k:phone,computer`. These are synthetic transcript inputs. The same test maps `Phone` to `phone` and rejects `tv|x`, objects and malformed JSON as empty kind. `DT/signin/connect/ConnectSignInTest.kt:309–319 kindsAreReadOnlyAsPlainWords`.
* Let A, B, C, D denote eleven repetitions of the respective lowercase letters. Input songs `[A,local:42,B,C,D]`, index 2, order `[3,0,2,1,4]`, position 83000 ms, playing and shuffle true, repeat 2, title `Late night` produce `[A,B,C,D]`, index 1, order `[2,0,1,3]` with those other values unchanged. One item stays behind, sender steps aside once. A second transfer needs no code. At 2500 items and index 100, keep the first 2000 and index 100. `T/connect/HandoffTest.kt:52–99 queue/pairsOnceThenMovesAndPulls,148–165 aLongQueueMovesFromTheSongPlaying`.
* Account regression cases cover refusal of different known identities, acceptance of the same account, typed pairing with a signed-out computer and QR pairing with both sides signed out. `DT/signin/connect/SyncPairingTest.kt:445–467 differentAccountsAreRefusedAndTheSameAccountSyncs,471–483 theTypedCodeToASignedOutComputerPairsForSync,491–513 twoSignedOutDevicesPairForSyncFromEitherQr`.
* Sync regression tests change discovery tags between announcements and reject replay, reordering, alteration and oversized frames. Live tests cover a held watch concurrent with replication, duplicate commands, dropped replies and a failed takeover. `DT/sync/SyncLinkTest.kt:144–169 theNetworkHearsOnlyKeyedTagsThatChangeEachTime,408–492 aReplayedRequestIsRefused/reorderedRequestsAreRefused/anAlteredRequestIsRefused/replayedOrAlteredAnswersAreRefusedByTheCaller/oversizedFramesAreRefused`, `T/sync/live/LiveLinkTest.kt:277 aHeldWatchAndSyncNeverWaitForEachOther,419–445 aButtonAskedTwiceIsDoneOnce/aButtonWhoseSessionIsDroppedIsDoneAndAnswered,476–513 playHereBothWays/playHereThatDoesntStartLeavesItThere,582 playHereWhoseEveryAnswerIsLostPlaysOnHere`.

## Traps for an implementer

1. **Separate discovery, role and permission.** An mDNS row supplies candidates. The authenticated transcript binds the role. A saved Handoff key still needs a Sync mark for LiveLink. Android's TV remote polls every 1500 ms, doubled after failure, and is not the computer control UI. `H/Handoff.kt:824–826 lookUp`, `H/HandoffPeer.kt:333–339,394–406 request`, `A/ui/player/PlayerControls.kt:1670–1710 PrismDevices`, `A/ui/components/TvRemote.kt:52–93 TvRemoteSheet`, `C/sync/control/PhoneSyncPairings.kt:107–115 keyFor`.
2. **Keep codecs and connection lifetimes separate.** Handoff sends clear `auth_ok` before enabling sealed lines and normally serves one operation. Sync uses a length prefix, raw ciphertext and multiple sequential exchanges. The account prelude has no selector. Start fresh directional counters on every new session. `H/HandoffPeer.kt:263–305 serve`, `H/LinkCrypto.kt:126–145 SealedChannel`, `L/SyncWire.kt:230–273 SyncSession`, `L/SyncRounds.kt:127–168 handler/accountAnswer`.
3. **Keep control independent of a held watch.** A fresh encrypted retry of the same command still represents one button press. Deduplicate by device and command ID across connections. Never compare the sender's monotonic timestamp directly with local wall time. `V/LiveLink.kt:312–359 watch/took,469–521 post/carry,687–720 once/pressed`, `V/LiveWire.kt:187–196 LiveLag`.
4. **Treat acknowledgment as a playback decision.** Handoff `moved` and Live `taken` are different commitments. Check the destination result first. A lost confirmation can leave two players active, and no shared atomic transaction resolves it. `H/HandoffPeer.kt:268–281 serve,410–436 request`, `V/LiveLink.kt:526–591 playHere/tell,722–746 give/handedOver`.
5. **Check network eligibility before debugging crypto.** A successful QR connection or Handoff discovery does not prove that Sync can bind, advertise and reach the same home prefix. Test cold start, changed addresses, network loss and revocation independently. `H/Handoff.kt:341–366 pairFromLink/localAddress`, `L/AndroidSyncHome.kt:72–89 homeOf`, `L/SyncNode.kt:150–163 pairingOf/onHome,265–293 start`, `DT/sync/SyncLinkTest.kt:362–392 onlyTheHomeSubnetIsCalledOrAnswered/aPairingForgottenMidSessionGetsNoMoreAnswers`.

