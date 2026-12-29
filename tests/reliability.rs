mod common;

use std::time::Duration;

use common::{
    Pairing::{Handoff, Live},
    *,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::time::timeout;

#[tokio::test]
async fn cli_round_trip() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let result = r.cli(&["transfer", "phone"], "").await;
    assert!(result.0, "{result:?}");
    assert!(r.phone.playing() && !r.desk.playing());
    let result = r.cli(&["transfer", "desktop"], "").await;
    assert!(result.0, "{result:?}");
    assert!(!r.phone.playing() && r.desk.playing());
}

#[tokio::test]
async fn revoked_handoff_cannot_move() {
    let r = Rig::new(Handoff, Value::Null, prism::snapshot(true)).await;
    let mut link = r.phone.caller(r.handoff, None).await.unwrap();
    r.desk.log.clear();
    assert!(r.cli(&["unpair", PHONE], "").await.0);
    // Aeri is connected to anew, under the bridge's own name. Until then nothing could move anyway.
    r.ready(false).await;
    let reply = link.request(json!({"t":"move","snapshot":r.phone.queue()})).await;
    assert!(reply.is_err() || reply.unwrap()["t"] == "denied", "revoked phone got moved");
    assert_eq!(r.desk.log.count(|m| m["t"] == "give"), 0);
}

fn check_queue(actual: &Value, expected: &Value) {
    let rows = if expected["songs"].is_array() { "songs" } else { "items" };
    let ids = |q: &Value| q[rows].as_array().unwrap().iter().map(|s| s["id"].clone()).collect::<Vec<_>>();
    assert_eq!(ids(actual), ids(expected));
    for field in ["order", "index", "playing", "repeat", "shuffle", "pos", "positionMs"] {
        assert_eq!(actual[field], expected[field], "{field} in {actual}");
    }
}
fn transfer(to: &str) -> Value {
    json!({"do":"transfer","to":to})
}
fn command(key: &str, id: &str) -> Value {
    json!({"op":"do","id":id,"key":key})
}
fn stopped(m: &Value) -> bool {
    m["k"] == "pause" || m["key"] == "PAUSE" || m["op"] == "taken" || m["t"] == "moved"
}

#[tokio::test]
async fn pair_by_aeri_and_phone_codes() {
    let r = Rig::new(Pairing::None, aeri::queue(true), Value::Null).await;
    assert!(!r.cli(&["pair", "aeri", "123456"], "").await.0);
    assert!(!r.cli(&["pair", "phone"], "123456\n").await.0);
    let status = r.ask(json!({"do":"status"})).await;
    assert!(status["phone"].is_null() && status["aeri"]["state"] == "unpaired");
    for (args, input) in [(&["pair", "aeri", "271828"][..], ""), (&["pair", "phone"][..], "271828\n")] {
        let result = r.cli(args, input).await;
        assert!(result.0, "{result:?}");
    }
    // Aeri lists the phone, and not the computer it runs on itself, once there is one.
    let first = r.desk.log.wait(|m| m["t"] == "hello").await;
    assert!(first["name"].as_str().unwrap().starts_with("Test-"), "{first}");
    r.desk.log.wait(|m| m["t"] == "hello" && m["name"] == "Phone").await;
    r.ready(false).await;
    assert_eq!(r.ask(transfer("phone")).await["ok"], true);
    check_queue(&r.phone.queue(), &prism::snapshot(true));
    assert_eq!(r.desk.log.count(stopped), 1);
    let (ok, stdout) = r.cli(&["status", "--json"], "").await;
    assert!(ok);
    let status: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(status["phone"]["live"], false);
    assert_eq!(status["ports"], json!({"handoff":r.handoff,"live":r.live}));
}

#[tokio::test]
async fn pair_by_computer_code_and_mark_live() {
    let r = Rig::new(Pairing::None, Value::Null, Value::Null).await;
    let mut ipc = r.ipc().await;
    let first = ipc.ask(json!({"do":"pair-phone","live":true})).await;
    assert_eq!(first["event"], "code", "{first}");
    let code = |m: &Value| m["code"].as_str().unwrap().parse::<u32>().unwrap();
    assert!(r.phone.caller(r.handoff, Some(code(&first) ^ 1)).await.is_err());
    let second = ipc.read().await;
    assert_eq!(second["event"], "code");
    let mut h = r.phone.caller(r.handoff, Some(code(&second))).await.unwrap();
    assert_eq!(h.request(json!({"t":"sync_mark","acct":"out","ack":true})).await.unwrap()["t"], "sync_marked");
    h.send(json!({"t":"ok"})).await.unwrap();
    assert_eq!(ipc.read().await["live"], true);
    let mut s = r.phone.live(r.live).await.unwrap();
    assert!(s.ask(json!({"op":"here"})).await.unwrap()["no"].is_null());
}

#[tokio::test]
async fn wrong_key_and_revoked_pairings() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    r.phone.key(Some([8; 32]));
    // Not only does it get nowhere: the bridge itself is who turns it away.
    assert!(r.phone.live(r.live).await.is_err());
    assert_eq!(r.phone.log.count(|m| m["t"] == "sync-proof" && m["to"] == "caller"), 0);
    assert!(r.phone.caller(r.handoff, None).await.is_err());
    assert_eq!(r.phone.log.count(|m| m["t"] == "denied" && m["unpaired"] == true), 1);
    r.phone.key(None);
    assert_eq!(r.ask(transfer("phone")).await["ok"], false);
    assert!(r.desk.playing() && !r.phone.playing());
    r.phone.key(Some(KEY));
    let mut live = r.phone.live(r.live).await.unwrap();
    assert!(r.cli(&["unpair", PHONE], "").await.0);
    assert!(live.ask(command("NEXT", "abcdef01")).await.is_err());
    assert!(r.phone.live(r.live).await.is_err());
    assert!(r.phone.caller(r.handoff, None).await.is_err());
    assert_eq!(r.desk.log.count(|m| m["t"] == "cmd"), 0);
}

#[tokio::test]
async fn desktop_forgets_bridge() {
    let r = Rig::new(Handoff, aeri::queue(true), Value::Null).await;
    r.desk.key(None);
    r.desk.restart();
    r.status(|s| s["aeri"]["state"] == "away" && s["aeri"]["detail"].as_str().is_some_and(|d| d.contains("Pair again"))).await;
    assert_eq!(r.ask(transfer("phone")).await["ok"], false);
    assert!(r.desk.playing() && !r.phone.playing());
}

#[tokio::test]
async fn strangers_that_send_too_much_are_hung_up_on() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    for (port, head) in [(r.handoff, vec![]), (r.live, (1u32 << 20).to_be_bytes().to_vec())] {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let _ = s.write_all(&[head, vec![b'x'; 40_000]].concat()).await;
        // At once, and not because time is up.
        let end = tokio::time::timeout(Duration::from_millis(1500), s.read(&mut [0; 64])).await;
        assert!(matches!(end, Ok(Ok(0) | Err(_))), "still listening on {port}: {end:?}");
    }
}

/// A connection from somebody else on the network.
async fn stranger(n: u8, port: u16) -> TcpStream {
    let s = TcpSocket::new_v4().unwrap();
    s.bind(([127, 66, 0, n], 0).into()).unwrap();
    s.connect(([127, 0, 0, 1], port).into()).await.unwrap()
}

/// What a stranger says to pair, up to its first try at the code.
fn wants_to_pair() -> String {
    let hello =
        json!({"t":"hello","name":"x","device":"stranger","version":2,"key":"09".repeat(32),"nonce":"00".repeat(16),"kind":"phone"});
    format!("{hello}\n{}\n", json!({"t":"pair_request"}))
}

const TRIES_CODE: &str = "{\"t\":\"commit\",\"c\":\"00\"}\n";

async fn hung_up(s: &mut TcpStream) {
    let read = async { while matches!(s.read(&mut [0; 4096]).await, Ok(n) if n > 0) {} };
    timeout(WAIT, read).await.expect("a stranger is still listened to");
}

#[tokio::test]
async fn strangers_that_keep_still_dont_shut_the_phone_out() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut still = Vec::new();
    // As many as fit, from as few addresses as it takes.
    for (port, addresses, each) in [(r.handoff, 2, 3), (r.live, 4, 4)] {
        for n in 0..addresses * each {
            still.push(stranger(n / each + 1, port).await);
        }
    }
    let mut live = r.phone.live(r.live).await.unwrap();
    assert!(live.ask(json!({"op":"here"})).await.unwrap()["no"].is_null());
    assert!(r.phone.caller(r.handoff, None).await.is_ok());
    // The phone's own place isn't taken from it.
    for n in 0..20 {
        still.push(stranger(n + 1, r.live).await);
    }
    assert!(live.ask(json!({"op":"here"})).await.unwrap()["no"].is_null());
}

#[tokio::test]
async fn a_stranger_that_keeps_still_doesnt_hold_the_code() {
    let r = Rig::new(Pairing::None, Value::Null, Value::Null).await;
    let mut ipc = r.ipc().await;
    let first = ipc.ask(json!({"do":"pair-phone","live":true})).await;
    let mut s = stranger(1, r.handoff).await;
    s.write_all(wants_to_pair().as_bytes()).await.unwrap();
    let mut said = BufReader::new(&mut s).lines();
    while !said.next_line().await.unwrap().unwrap().contains("enter_code") {}
    let code = first["code"].as_str().unwrap().parse().unwrap();
    assert!(r.phone.caller(r.handoff, Some(code)).await.is_ok());
}

#[tokio::test]
async fn a_stranger_hung_up_on_during_its_try_doesnt_keep_the_code() {
    let r = Rig::new(Handoff, Value::Null, Value::Null).await;
    let mut ipc = r.ipc().await;
    assert_eq!(ipc.ask(json!({"do":"pair-phone","live":true})).await["event"], "code");
    let mut s = stranger(1, r.handoff).await;
    s.write_all((wants_to_pair() + TRIES_CODE).as_bytes()).await.unwrap();
    {
        let mut said = BufReader::new(&mut s).lines();
        while !said.next_line().await.unwrap().unwrap().contains("commit") {}
    }
    let mut others = Vec::new();
    for n in 2..8 {
        others.push(stranger(n, r.handoff).await);
    }
    hung_up(&mut s).await;
    assert_eq!(timeout(WAIT, ipc.read()).await.expect("no fresh code")["event"], "code");
}

#[tokio::test]
async fn pairing_called_off_by_strangers_tries_is_told() {
    let r = Rig::new(Pairing::None, Value::Null, Value::Null).await;
    let mut ipc = r.ipc().await;
    let mut said = ipc.ask(json!({"do":"pair-phone","live":true})).await;
    for _ in 0..5 {
        assert_eq!(said["event"], "code", "{said}");
        let mut s = stranger(1, r.handoff).await;
        s.write_all((wants_to_pair() + TRIES_CODE + "{\"t\":\"ok\"}\n").as_bytes()).await.unwrap();
        hung_up(&mut s).await;
        said = timeout(WAIT, ipc.read()).await.expect("nobody was told");
    }
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("five tries"), "{said}");
}

#[tokio::test]
async fn saying_the_phones_name_doesnt_draw_the_bridges_calls() {
    let r = Rig::new(Pairing::Remembered, aeri::queue(true), Value::Null).await;
    let trap = TcpListener::bind("127.66.0.9:47321").await.unwrap();
    let mut s = stranger(9, r.live).await;
    let hello = [b"PSYN\x01".as_slice(), &[PHONE.len() as u8], PHONE.as_bytes(), b"\x05phone", &[9; 32], &[0; 16]].concat();
    frame(&mut s, &hello).await.unwrap();
    let _ = read_frame(&mut s, 512).await;
    assert_eq!(r.ask(transfer("phone")).await["ok"], true);
    assert!(timeout(Duration::from_millis(100), trap.accept()).await.is_err(), "the stranger was called");
}

#[tokio::test]
async fn a_title_cant_command_the_terminal() {
    let mut q = aeri::queue(true);
    for t in q["items"].as_array_mut().unwrap() {
        t["title"] = json!("\u{1b}]0;mine\u{7}\u{1b}[2J");
    }
    let r = Rig::new(Live, q, Value::Null).await;
    for args in [&["status"][..], &["transfer", "phone"], &["status"]] {
        let (ok, out) = r.cli(args, "").await;
        assert!(ok && out.contains("]0;mine[2J") && !out.contains(['\u{1b}', '\u{7}']), "{args:?}: {out:?}");
    }
}

#[tokio::test]
async fn junk_ends_only_the_connection_it_came_over() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let hello = |device: &str| wants_to_pair().replace("stranger", device).lines().next().unwrap().to_owned() + "\n";
    let cases: Vec<Vec<u8>> = vec![
        vec![],
        b"\n\n\n".to_vec(),
        format!("{}\n", "[".repeat(15_000)).into_bytes(),
        b"{\"t\":\"hello\"}\n".to_vec(),
        hello(&"a".repeat(64)).into_bytes(),
        hello("\u{e9}").into_bytes(),
        [hello("x").as_bytes(), b"{\"t\":\"auth\",\"mac\":\"\xff\"}\n"].concat(),
        [hello(PHONE).as_bytes(), b"{\"t\":\"auth\",\"mac\":\"00\"}\n"].concat(),
        0xffff_ffffu32.to_be_bytes().to_vec(),
        [&512u32.to_be_bytes()[..], &[0; 512]].concat(),
        [&9u32.to_be_bytes()[..], b"PSYN\x01\xff\xff\xff\xff"].concat(),
        [&7u32.to_be_bytes()[..], b"PSYN\x01\x00\x00"].concat(),
    ];
    for port in [r.handoff, r.live] {
        for c in &cases {
            for cut in [c.len(), c.len() / 2] {
                let mut s = stranger(3, port).await;
                let _ = s.write_all(&c[..cut]).await;
                let _ = s.shutdown().await;
                hung_up(&mut s).await;
            }
        }
    }
    assert_eq!(r.ask(json!({"do":"status"})).await["aeri"]["state"], "connected");
    assert!(r.phone.live(r.live).await.is_ok());
}

#[tokio::test]
async fn the_same_song_playing_already_is_no_confirmation() {
    let r = Rig::new(Live, aeri::queue(true), prism::snapshot(true)).await;
    let gate = r.desk.log.hold("give");
    let mut ipc = r.ipc().await;
    ipc.send(transfer("desktop")).await;
    r.desk.log.wait(|m| m["t"] == "give").await;
    r.desk.send(json!({"t":"tick","pos":20_000}));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(r.phone.playing(), "the phone stopped before Aeri had its queue");
    gate.notify_one();
    assert_eq!(ipc.read().await["ok"], true);
    assert!(r.desk.playing() && !r.phone.playing());
}

#[tokio::test]
async fn sync_replay_and_alteration_end_the_session() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let bytes = s.encode(command("NEXT", "abcd1234"), false);
    s.raw(&bytes).await.unwrap();
    assert!(s.read(false).await.unwrap()["no"].is_null());
    s.raw(&bytes).await.unwrap();
    assert!(s.read(false).await.is_err());
    let mut s = r.phone.live(r.live).await.unwrap();
    let mut bytes = s.encode(command("PREVIOUS", "abcd1235"), false);
    bytes[5] ^= 1;
    s.raw(&bytes).await.unwrap();
    assert!(s.read(false).await.is_err());
    assert_eq!(r.desk.log.count(|m| m["t"] == "cmd"), 1);
}

#[tokio::test]
async fn paused_and_playing_queues_survive_both_transports() {
    for pairing in [Handoff, Live] {
        for playing in [true, false] {
            let r = Rig::new(pairing, aeri::queue(playing), Value::Null).await;
            assert_eq!(r.ask(transfer("phone")).await["ok"], true);
            check_queue(&r.phone.queue(), &prism::snapshot(playing));
            assert_eq!(r.ask(transfer("desktop")).await["ok"], true);
            check_queue(&r.desk.queue(), &aeri::queue(playing));
            assert!(!r.phone.playing());
            assert_eq!(r.phone.log.count(|m| m["t"] == "pull" || m["op"] == "take"), 1);
        }
    }
}

#[tokio::test]
async fn aeri_come_then_take_waits_for_moved() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let gate = r.phone.log.hold("start");
    r.desk.send(json!({"t":"come"}));
    r.phone.log.wait(|m| m["t"] == "move").await;
    assert!(r.desk.playing() && !r.phone.playing());
    assert_eq!(r.desk.log.count(stopped), 0);
    gate.notify_one();
    r.status(|s| s["aeri"]["shows_phone"] == true).await;
    assert_eq!(r.desk.log.count(stopped), 1);
    check_queue(&r.phone.queue(), &prism::snapshot(true));
    r.desk.send(json!({"t":"take","n":1}));
    let reply = r.desk.log.wait(|m| m["t"] == "give" && m["re"] == 1).await;
    check_queue(&reply, &aeri::queue(true));
    assert!(r.phone.playing() && !r.desk.playing());
    assert_eq!(r.phone.log.count(stopped), 0);
    r.desk.set(reply);
    r.desk.moved(2);
    r.desk.log.wait(|m| m["t"] == "ok" && m["n"] == 2).await;
    assert_eq!(r.phone.log.count(stopped), 1);
    assert!(r.desk.playing() && !r.phone.playing());
}

#[tokio::test]
async fn aeri_give_and_buttons_while_watching() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(false)).await;
    r.desk.watch(true);
    let mut q = aeri::queue(true);
    q["n"] = json!(1);
    r.desk.send(q);
    r.desk.log.wait(|m| m["t"] == "ok" && m["n"] == 1).await;
    check_queue(&r.phone.queue(), &prism::snapshot(true));
    for (i, (k, key, value)) in [
        ("pause", "PAUSE", 0),
        ("play", "PLAY", 0),
        ("next", "NEXT", 0),
        ("prev", "PREVIOUS", 0),
        ("seek", "SEEK_TO", 1234),
        ("volume", "VOLUME", 37),
    ]
    .into_iter()
    .enumerate()
    {
        let n = i + 2;
        r.desk.send(json!({"t":"cmd","k":k,"n":n,"pos":1234,"value":0.37}));
        r.desk.log.wait(|m| m["t"] == "ok" && m["n"] == n).await;
        let effect = r.phone.effects.wait(|m| m["key"] == key).await;
        assert_eq!(effect["value"].as_u64().unwrap_or(0), value);
    }
    assert_eq!(r.phone.effects.all().len(), 6);
    assert_eq!(r.desk.log.count(|m| m["t"] == "cmd"), 0);
}

#[tokio::test]
async fn handoff_caller_moves_then_pulls() {
    for playing in [true, false] {
        let r = Rig::new(Handoff, Value::Null, prism::snapshot(playing)).await;
        let mut h = r.phone.caller(r.handoff, None).await.unwrap();
        assert_eq!(h.request(json!({"t":"move","snapshot":r.phone.queue()})).await.unwrap()["t"], "moved");
        check_queue(&r.desk.queue(), &aeri::queue(playing));
        r.phone.play(false);
        drop(h);
        let mut pull = r.phone.caller(r.handoff, None).await.unwrap();
        let answer = pull.request(json!({"t":"pull"})).await.unwrap();
        check_queue(&answer["snapshot"], &prism::snapshot(playing));
        assert_eq!(r.desk.log.count(stopped), 0);
        r.phone.set(answer["snapshot"].clone());
        pull.send(json!({"t":"moved"})).await.unwrap();
        assert!(pull.read().await.is_err());
        assert_eq!(r.desk.log.count(stopped), usize::from(playing));
        assert_eq!((r.desk.playing(), r.phone.playing()), (false, playing));
    }
}

#[tokio::test]
async fn live_take_and_taken_only_release_once() {
    for playing in [true, false] {
        let r = Rig::new(Live, aeri::queue(playing), Value::Null).await;
        let mut s = r.phone.live(r.live).await.unwrap();
        let offer = s.ask(json!({"op":"take","id":"1234abcd"})).await.unwrap();
        check_queue(&offer["snapshot"], &prism::snapshot(playing));
        assert_eq!(r.desk.log.count(stopped), 0);
        r.phone.set(offer["snapshot"].clone());
        r.phone.play(true); // LiveLink.playHere always starts the chosen queue.
        for _ in 0..2 {
            assert!(s.ask(json!({"op":"taken","id":"1234abcd"})).await.unwrap()["no"].is_null());
        }
        assert_eq!(r.desk.log.count(stopped), 1);
        assert!(!r.desk.playing() && r.phone.playing());
    }
}

#[tokio::test]
async fn never_release_while_loading_and_competing_move_is_busy() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    let start = r.desk.log.hold("start");
    let mut ipc = r.ipc().await;
    ipc.send(transfer("desktop")).await;
    r.status(|s| s["aeri"]["playing"]["loading"] == true).await;
    assert_eq!(r.ask(transfer("phone")).await["code"], "busy");
    assert_eq!(r.phone.log.count(stopped), 0);
    assert!(r.phone.playing() && !r.desk.playing());
    start.notify_one();
    assert_eq!(ipc.read().await["ok"], true);
    assert_eq!(r.phone.log.count(stopped), 1);
    assert!(!r.phone.playing() && r.desk.playing());
}

#[tokio::test]
async fn lost_live_answers_do_not_repeat_buttons() {
    let r = Rig::new(Live, aeri::queue(true), prism::snapshot(false)).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let ask = command("NEXT", "ab123456");
    let gate = r.desk.log.hold("cmd");
    s.send(ask.clone()).await.unwrap();
    r.desk.log.wait(|m| m["k"] == "next").await;
    drop(s);
    let mut retry = r.phone.live(r.live).await.unwrap();
    retry.send(ask).await.unwrap();
    gate.notify_one();
    assert!(retry.read(false).await.unwrap()["no"].is_null());
    assert_eq!(r.desk.log.count(|m| m["k"] == "next"), 1);
    assert!(r.cli(&["play", "--on", "phone"], "").await.0);
    r.phone.log.inject("do", Fault::LoseReply);
    assert!(r.cli(&["next", "--on", "phone"], "").await.0);
    let attempts: Vec<_> = r.phone.log.all().into_iter().filter(|m| m["key"] == "NEXT").collect();
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0]["id"], attempts[1]["id"]);
    assert_eq!(r.phone.effects.count(|m| m["key"] == "NEXT"), 1);
}

#[tokio::test]
async fn empty_file_and_station_do_not_replace_the_other_queue() {
    let r = Rig::new(Live, Value::Null, Value::Null).await;
    for to in ["phone", "desktop"] {
        assert_eq!(r.ask(transfer(to)).await["code"], "nothing-playing");
    }
    let mut file = aeri::queue(true);
    file["file"] = json!(true);
    r.desk.set(file);
    // The numbered command is a barrier after publishing the file state.
    assert_eq!(r.ask(json!({"do":"press","on":"desktop","command":"volume","value":"50"})).await["ok"], true);
    assert_eq!(r.ask(transfer("phone")).await["code"], "stays-there");
    assert!(r.desk.playing() && !r.phone.playing());
    r.desk.set(Value::Null);
    let mut q = prism::snapshot(true);
    q["file"] = json!(true);
    r.phone.set(q);
    assert_eq!(r.ask(transfer("desktop")).await["code"], "stays-there");
    let mut q = prism::snapshot(true);
    q["songs"][0]["isLive"] = json!(true);
    q["songs"][0]["durationSec"] = json!(0);
    r.phone.set(q);
    assert_eq!(r.ask(transfer("desktop")).await["code"], "stays-there");
    assert!(r.phone.playing() && !r.desk.playing());
    assert_eq!(r.desk.log.count(|m| m["t"] == "give"), 0);
    assert_eq!(r.phone.log.count(|m| m["t"] == "move"), 0);
}

#[tokio::test]
async fn idle_watch_here_and_live_control() {
    let r = Rig::new(Live, aeri::queue(false), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let first = s.ask(json!({"op":"watch"})).await.unwrap();
    assert_eq!(first["now"]["playing"], false);
    assert_eq!(first["now"]["positionMs"], 12345);
    assert_eq!(first["idle"], true);
    r.desk.set(aeri::queue(true));
    r.phone.log.wait(|m| m["op"] == "here").await;
    let now = s.ask(json!({"op":"watch","since":first["seq"]})).await.unwrap();
    assert_eq!(now["now"]["playing"], true);
    assert_ne!(now["seq"], first["seq"]);
    let mut buttons = r.phone.live(r.live).await.unwrap();
    s.send(json!({"op":"watch","since":now["seq"]})).await.unwrap();
    assert!(buttons.ask(command("PAUSE", "fe123456")).await.unwrap()["no"].is_null());
    let update = s.read(false).await.unwrap();
    assert_eq!(update["now"]["playing"], false);
    assert!(buttons.ask(json!({"op":"here"})).await.unwrap()["no"].is_null());
    assert_eq!(r.desk.log.count(stopped), 1);
}

#[tokio::test]
async fn what_an_idle_phone_was_made_to_do_is_shown() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(false)).await;
    r.status(|s| s["phone"]["playing"].is_object()).await;
    // Told that it's idle, the bridge asks no more.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(r.phone.log.count(|m| m["op"] == "watch"), 1);
    assert_eq!(r.ask(json!({"do":"press","on":"phone","command":"seek","value":"61"})).await["ok"], true);
    r.status(|s| s["phone"]["playing"]["position"] == 61_000).await;
}

#[tokio::test]
async fn stale_taken_must_not_consume_the_valid_offer() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let offer = s.ask(json!({"op":"take","id":"11112222"})).await.unwrap();
    check_queue(&offer["snapshot"], &prism::snapshot(true));
    assert_eq!(s.ask(json!({"op":"taken","id":"11111111"})).await.unwrap()["no"], "gone");
    assert!(r.desk.playing());
    r.phone.set(offer["snapshot"].clone());
    let response = s.ask(json!({"op":"taken","id":"11112222"})).await.unwrap();
    assert!(response["no"].is_null(), "valid offer was consumed by a stale claim: {response}");
    assert!(r.phone.playing() && !r.desk.playing());
}

#[tokio::test]
async fn old_live_offer_cannot_pause_new_queue() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let offer = s.ask(json!({"op":"take","id":"11112222"})).await.unwrap();
    let mut next = aeri::queue(true);
    next["items"][0]["id"] = json!("eeeeeeeeeee");
    next["order"][2] = json!("eeeeeeeeeee");
    next["index"] = json!(2);
    r.desk.set(next);
    r.status(|s| s["aeri"]["playing"]["id"] == "ddddddddddd").await;
    r.phone.set(offer["snapshot"].clone());
    let back = s.ask(json!({"op":"taken","id":"11112222"})).await.unwrap();
    if back["no"] == "gone" {
        r.phone.play(false);
    }
    assert_eq!(r.desk.log.count(stopped), 0, "stopped an unrelated queue");
    assert!(r.desk.playing() && !r.phone.playing());
}

#[tokio::test]
async fn only_the_latest_live_offer_can_stop_the_desktop() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let a = s.ask(json!({"op":"take","id":"11112222"})).await.unwrap();
    let b = s.ask(json!({"op":"take","id":"11113333"})).await.unwrap();
    check_queue(&a["snapshot"], &prism::snapshot(true));
    check_queue(&b["snapshot"], &prism::snapshot(true));
    assert_eq!(s.ask(json!({"op":"taken","id":"11112222"})).await.unwrap()["no"], "gone");
    assert!(r.desk.playing());
    assert_eq!(r.desk.log.count(stopped), 0);
    r.phone.set(b["snapshot"].clone());
    assert!(s.ask(json!({"op":"taken","id":"11113333"})).await.unwrap()["no"].is_null());
    assert_eq!(r.desk.log.count(stopped), 1);
    assert!(r.phone.playing() && !r.desk.playing());
}

#[tokio::test]
async fn an_offer_from_before_a_move_no_longer_counts() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    assert!(s.ask(json!({"op":"take","id":"11112222"})).await.unwrap()["snapshot"].is_object());
    assert_eq!(r.ask(transfer("phone")).await["ok"], true);
    assert_eq!(r.ask(transfer("desktop")).await["ok"], true);
    assert_eq!(s.ask(json!({"op":"taken","id":"11112222"})).await.unwrap()["no"], "gone");
    assert!(r.desk.playing());
}

#[tokio::test]
async fn desktop_rejects_stop_after_phone_started() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    r.desk.log.inject("cmd", Fault::Refuse);
    let result = r.ask(transfer("phone")).await;
    assert_eq!(r.desk.log.count(stopped), 1);
    assert!(r.desk.playing() && !r.phone.playing(), "both devices playing after explicit refusal: {result}");
    assert_eq!(result["ok"], false);
}

#[tokio::test]
async fn a_phone_that_had_to_give_way_is_not_the_one_playing() {
    let r = Rig::new(Handoff, aeri::queue(true), Value::Null).await;
    r.desk.log.inject("cmd", Fault::Refuse);
    assert_eq!(r.ask(transfer("phone")).await["ok"], false);
    assert!(r.desk.playing() && !r.phone.playing());
    assert_eq!(r.ask(json!({"do":"press","command":"pause"})).await["on"], "desktop");
    r.status(|s| s["aeri"]["playing"]["playing"] == false).await;
    assert_eq!(r.ask(json!({"do":"status"})).await["active"], "desktop");
}

#[tokio::test]
async fn says_that_the_pairings_cannot_be_read() {
    let root = std::env::temp_dir().join(format!("pb-{}-damaged", std::process::id()));
    std::fs::create_dir_all(root.join("data/prismbridge")).unwrap();
    std::fs::write(root.join("data/prismbridge/pairings.json"), "{").unwrap();
    let mut daemon = common::binary(&root).arg("daemon").spawn().unwrap();
    while !root.join("prismbridge.sock").exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let asked = tokio::process::Command::from(common::binary(&root)).arg("status").output();
    let out = tokio::time::timeout(Duration::from_secs(8), asked).await;
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    assert_eq!(std::fs::read_to_string(root.join("data/prismbridge/pairings.json")).unwrap(), "{", "it was written over");
    std::fs::remove_dir_all(&root).unwrap();
    let out = out.expect("no answer").unwrap();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("is damaged"), "{out:?}");
}

#[tokio::test]
async fn desktop_give_reply_lost_after_start() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.desk.log.inject("give", Fault::LoseReply);
    let result = r.ask(transfer("desktop")).await;
    assert_ne!(r.phone.playing(), r.desk.playing(), "both devices playing after lost give reply: {result}");
    assert_eq!(r.desk.playing(), result["ok"] == true);
}

#[tokio::test]
async fn desktop_disconnected_before_moved() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let start = r.phone.log.hold("start");
    let mut ipc = r.ipc().await;
    ipc.send(transfer("phone")).await;
    r.phone.log.wait(|m| m["t"] == "move").await;
    r.desk.restart();
    r.status(|s| s["aeri"]["state"] == "away").await;
    start.notify_one();
    let result = ipc.read().await;
    r.ready(true).await;
    assert_ne!(r.phone.playing(), r.desk.playing(), "two players after disconnect: {result}");
    assert_eq!(r.phone.playing(), result["ok"] == true);
}

#[tokio::test]
async fn source_disconnect_after_snapshot() {
    let r = Rig::new(Handoff, Value::Null, prism::snapshot(true)).await;
    r.phone.log.inject("snapshot", Fault::Drop);
    let result = r.ask(transfer("desktop")).await;
    assert_ne!(r.phone.playing(), r.desk.playing(), "two players after snapshot socket closed: {result}");
    assert_eq!(r.desk.playing(), result["ok"] == true);
}

#[tokio::test]
async fn peer_restarts_restore_live_view() {
    let r = Rig::new(Live, aeri::queue(true), prism::snapshot(false)).await;
    r.desk.restart();
    r.status(|s| s["aeri"]["state"] == "away").await;
    r.ready(true).await;
    r.phone.restart();
    let mut changed = prism::snapshot(true);
    changed["index"] = json!(1);
    r.phone.set(changed);
    // On screen again it looks here itself, which shows that it's back.
    r.phone.live(r.live).await.unwrap().ask(json!({"op":"watch"})).await.unwrap();
    r.status(|s| s["phone"]["playing"]["id"] == "bbbbbbbbbbb").await;
    assert_eq!(r.ask(json!({"do":"press","on":"phone","command":"pause"})).await["ok"], true);
    assert!(!r.phone.playing());
}

#[tokio::test]
async fn aeri_replay_and_alteration_force_fresh_hello() {
    let r = Rig::new(Handoff, aeri::queue(true), Value::Null).await;
    r.desk.replay();
    r.status(|s| s["aeri"]["state"] == "away").await;
    r.ready(false).await;
    r.desk.log.inject("take", Fault::Junk);
    assert_eq!(r.ask(transfer("phone")).await["ok"], false);
    r.ready(false).await;
    assert_eq!(r.desk.log.count(|m| m["t"] == "hello"), 3);
    assert!(r.desk.playing() && !r.phone.playing());
}

#[tokio::test]
async fn phone_declines_or_drops_at_each_step() {
    for (step, fault) in [
        ("hello", Fault::Drop),
        ("auth", Fault::Drop),
        ("move", Fault::Drop),
        ("move", Fault::Refuse),
        ("move", Fault::Junk),
        ("start", Fault::Drop),
        ("start", Fault::Refuse),
        ("move", Fault::LoseReply),
    ] {
        let r = Rig::new(Handoff, aeri::queue(true), Value::Null).await;
        r.phone.log.inject(step, fault);
        assert_eq!(r.ask(transfer("phone")).await["ok"], false, "{step}");
        assert!(r.desk.playing() && !r.phone.playing(), "{step}");
        assert_eq!(r.desk.log.count(stopped), 0, "{step}");
    }
}

#[tokio::test]
async fn desktop_declines_or_drops_at_each_step() {
    for (step, fault) in [("give", Fault::Refuse), ("give", Fault::Drop), ("give", Fault::Junk), ("start", Fault::Drop)] {
        let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
        r.desk.log.inject(step, fault);
        let result = r.ask(transfer("desktop")).await;
        assert_eq!(result["ok"], false, "{step}");
        assert!(r.phone.playing() && !r.desk.playing(), "{step}");
        assert_eq!(r.phone.log.count(stopped), 0, "{step}");
    }
}

#[tokio::test]
async fn desktop_never_starts() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.desk.log.inject("start", Fault::Refuse);
    let result = r.ask(transfer("desktop")).await;
    assert_eq!(result["ok"], false);
    assert_eq!(r.phone.log.count(stopped), 0);
    assert!(r.phone.playing() && !r.desk.playing());
}

#[tokio::test]
async fn phone_never_answers() {
    let r = Rig::new(Handoff, aeri::queue(true), Value::Null).await;
    r.phone.log.inject("move", Fault::Never);
    assert_eq!(r.ask(transfer("phone")).await["ok"], false);
    assert!(r.desk.playing() && !r.phone.playing());
    assert_eq!(r.desk.log.count(stopped), 0);
}

#[tokio::test]
async fn cancelled_pairing_cannot_be_finished_later() {
    let r = Rig::new(Pairing::None, Value::Null, Value::Null).await;
    let mut ipc = r.ipc().await;
    let event = ipc.ask(json!({"do":"pair-phone","live":true})).await;
    let code = event["code"].as_str().unwrap().parse().unwrap();
    let mut h = r.phone.caller(r.handoff, Some(code)).await.unwrap();
    // Wait for the local pairing dialog to end, before sending the final mark.
    drop(ipc);
    let mut next = r.ipc().await;
    let other = next.ask(json!({"do":"pair-phone","live":true})).await;
    assert_eq!(other["event"], "code");
    let response = h.request(json!({"t":"sync_mark","acct":"out","ack":true})).await;
    if response.is_ok_and(|m| m["t"] == "sync_marked") {
        let _ = h.send(json!({"t":"ok"})).await;
        let _ = h.read().await;
    }
    let state = r.ask(json!({"do":"status"})).await;
    assert!(state["phone"].is_null(), "an operation from the cancelled pairing registered the phone");
}

#[tokio::test]
async fn queue_is_fetched_again_on_new_aeri_session() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    for pass in 0..2 {
        let view = s.ask(json!({"op":"watch"})).await.unwrap();
        let view = if view["now"]["coming"].as_array().is_some_and(|a| !a.is_empty()) {
            view
        } else {
            tokio::time::timeout(WAIT, s.ask(json!({"op":"watch","since":view["seq"]})))
                .await
                .expect("queue missing after reconnect")
                .unwrap()
        };
        assert_eq!(view["now"]["coming"][0]["id"], "ddddddddddd");
        if pass == 0 {
            r.desk.restart();
            r.status(|s| s["aeri"]["state"] == "away").await;
            r.ready(true).await;
        }
    }
    assert!(r.desk.log.count(|m| m["t"] == "queue") >= 2);
}

#[tokio::test]
async fn aeri_request_must_not_answer_a_new_session() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    let held = r.phone.log.hold("do");
    r.desk.watch(true);
    r.desk.send(json!({"t":"cmd","k":"next","n":1}));
    r.phone.log.wait(|m| m["key"] == "NEXT").await;
    r.desk.restart();
    r.status(|s| s["aeri"]["state"] == "away").await;
    r.ready(true).await;
    r.desk.log.clear();
    held.notify_one();
    r.desk.send(json!({"t":"cmd","k":"prev","n":2}));
    r.desk.log.wait(|m| m["t"] == "ok" && m["n"] == 2).await;
    assert_eq!(r.desk.log.count(|m| m["n"] == 1), 0, "reply from an earlier session");
}

#[tokio::test]
async fn late_aeri_take_response_is_not_sent_to_a_new_session() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    let held = r.phone.log.hold("take");
    r.desk.watch(true);
    r.desk.send(json!({"t":"take","n":1}));
    r.phone.log.wait(|m| m["op"] == "take").await;
    r.desk.restart();
    r.status(|s| s["aeri"]["state"] == "away").await;
    r.ready(true).await;
    held.notify_one();
    assert!(r.cli(&["next", "--on", "phone"], "").await.0);
    r.desk.send(json!({"t":"cmd","k":"here","n":2}));
    r.desk.log.wait(|m| m["n"] == 2).await;
    assert_eq!(r.desk.log.count(|m| m["re"] == 1), 0, "sent previous session's queue");
    assert_ne!(r.ask(transfer("phone")).await["code"], "busy", "abandoned return retained move lock");
    assert!(r.phone.playing() && !r.desk.playing());
}

#[tokio::test]
async fn aeri_take_cancelled_before_start() {
    for disconnect in [false, true] {
        let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
        r.desk.watch(true);
        r.desk.send(json!({"t":"take","n":1}));
        r.desk.log.wait(|m| m["re"] == 1).await;
        if disconnect {
            r.desk.restart();
            r.status(|s| s["aeri"]["state"] == "away").await;
            r.ready(true).await;
        } else {
            r.desk.watch(false);
            r.desk.send(json!({"t":"cmd","k":"here","n":2}));
            r.desk.log.wait(|m| m["n"] == 2).await;
        }
        assert_eq!(r.phone.log.count(stopped), 0);
        assert!(r.phone.playing() && !r.desk.playing());
    }
}

#[tokio::test]
async fn aeri_come_and_replacement_failure() {
    for step in ["hello", "auth", "move", "start"] {
        let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
        r.phone.log.inject(step, Fault::Drop);
        r.desk.send(json!({"t":"come"}));
        r.desk.log.wait(|m| m["t"] == "stay").await;
        assert_eq!(r.desk.log.count(stopped), 0);
        assert!(r.desk.playing() && !r.phone.playing());
        r.desk.set(Value::Null);
        r.phone.set(prism::snapshot(false));
        r.desk.watch(true);
        let mut give = aeri::queue(true);
        give["n"] = json!(1);
        r.phone.log.inject(step, Fault::Drop);
        r.desk.send(give);
        r.desk.log.wait(|m| m["t"] == "no" && m["n"] == 1).await;
        assert!(!r.desk.playing() && !r.phone.playing());
    }
}

#[tokio::test]
async fn phone_pull_aborted_before_moved_leaves_aeri_playing() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut h = r.phone.caller(r.handoff, None).await.unwrap();
    check_queue(&h.request(json!({"t":"pull"})).await.unwrap()["snapshot"], &prism::snapshot(true));
    drop(h);
    let mut h = r.phone.caller(r.handoff, None).await.unwrap();
    let reply = h.request(json!({"t":"pull"})).await.unwrap();
    check_queue(&reply["snapshot"], &prism::snapshot(true));
    assert!(r.desk.playing() && !r.phone.playing());
    assert_eq!(r.desk.log.count(stopped), 0);
}

#[tokio::test]
async fn phone_push_cancelled_during_desktop_load() {
    let r = Rig::new(Handoff, Value::Null, prism::snapshot(true)).await;
    let gate = r.desk.log.hold("start");
    let mut h = r.phone.caller(r.handoff, None).await.unwrap();
    h.send(json!({"t":"move","snapshot":r.phone.queue()})).await.unwrap();
    r.status(|s| s["aeri"]["playing"]["loading"] == true).await;
    drop(h);
    gate.notify_one();
    // A second accepted pull bounds the first move's critical section.
    let mut probe = r.phone.caller(r.handoff, None).await.unwrap();
    let _ = probe.request(json!({"t":"pull"})).await;
    assert!(r.phone.playing() && !r.desk.playing(), "both playing after caller gave up");
}

#[tokio::test]
async fn live_take_response_dropped_then_retried() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let take = json!({"op":"take","id":"abcdefab"});
    let hold = r.desk.log.hold("take");
    s.send(take.clone()).await.unwrap();
    r.desk.log.wait(|m| m["t"] == "take").await;
    drop(s);
    hold.notify_one();
    let mut s = r.phone.live(r.live).await.unwrap();
    let offer = s.ask(take).await.unwrap();
    check_queue(&offer["snapshot"], &prism::snapshot(true));
    assert_eq!(r.desk.log.count(stopped), 0);
    r.phone.set(offer["snapshot"].clone());
    let taken = json!({"op":"taken","id":"abcdefab"});
    s.send(taken.clone()).await.unwrap();
    drop(s);
    r.desk.log.wait(stopped).await;
    let mut retry = r.phone.live(r.live).await.unwrap();
    assert!(retry.ask(taken).await.unwrap()["no"].is_null());
    assert_eq!(r.desk.log.count(stopped), 1);
    assert!(r.phone.playing() && !r.desk.playing());
}

#[tokio::test]
async fn live_take_and_taken_connection_loss() {
    for (step, fault) in [("take", Fault::Drop), ("taken", Fault::Drop), ("taken", Fault::LoseReply)] {
        let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
        r.phone.log.inject(step, fault);
        let answer = r.ask(transfer("desktop")).await;
        assert_ne!(r.phone.playing(), r.desk.playing(), "{step}: {answer}");
        assert_eq!(r.desk.playing(), answer["ok"] == true);
        assert_eq!(r.phone.effects.count(stopped) + r.phone.log.count(|m| m["t"] == "moved"), usize::from(r.desk.playing()));
    }
}

#[tokio::test]
async fn live_header_alone_cannot_extend_a_command_deadline() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.phone.log.inject("do", Fault::HeaderOnly);
    let mut ipc = r.ipc().await;
    ipc.send(json!({"do":"press","on":"phone","command":"next"})).await;
    r.phone.log.wait(|m| m["op"] == "do").await;
    let answer = tokio::time::timeout(std::time::Duration::from_secs(12), ipc.read())
        .await
        .expect("incomplete Sync frame held the command beyond two five-second attempts");
    assert!(answer["ok"] == false || r.phone.effects.count(|m| m["key"] == "NEXT") == 1);
}

#[tokio::test]
async fn aeri_receives_sign_of_life_during_slow_button() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(false)).await;
    r.desk.watch(true);
    r.desk.send(json!({"t":"cmd","n":1,"k":"next"}));
    r.desk.log.wait(|m| m["n"] == 1).await;
    r.desk.log.wait(|m| m["t"] == "state" && m["cmd"] == 1).await;
    r.desk.log.clear();
    r.phone.log.inject("do", Fault::Never);
    r.desk.send(json!({"t":"cmd","n":2,"k":"next"}));
    tokio::time::timeout(std::time::Duration::from_secs(3), r.desk.log.wait(|m| m["t"] == "state" || m["t"] == "tick" || m["n"] == 2))
        .await
        .expect("Aeri would close the session after three seconds of silence");
}

#[tokio::test]
async fn aeri_take_must_answer_within_five_seconds() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.desk.watch(true);
    r.phone.log.inject("take", Fault::Never);
    r.desk.send(json!({"t":"take","n":1}));
    tokio::time::timeout(std::time::Duration::from_secs(5), r.desk.log.wait(|m| m["re"] == 1 || m["t"] == "no" && m["n"] == 1))
        .await
        .expect("Aeri has already discarded the take request");
    assert!(r.phone.playing() && !r.desk.playing());
}

#[tokio::test]
async fn handoff_push_denied_or_interrupted() {
    for fault in [Fault::Refuse, Fault::Drop, Fault::Junk] {
        let r = Rig::new(Handoff, Value::Null, prism::snapshot(true)).await;
        r.desk.log.inject("give", fault);
        let mut caller = r.phone.caller(r.handoff, None).await.unwrap();
        let back = caller.request(json!({"t":"move","snapshot":r.phone.queue()})).await;
        assert!(back.is_err() || back.unwrap()["t"] == "denied");
        assert!(r.phone.playing() && !r.desk.playing());
    }
}

#[tokio::test]
async fn disconnect_before_queue_reply_leaves_source_intact() {
    for step in ["hello", "auth", "pull"] {
        let r = Rig::new(Handoff, Value::Null, prism::snapshot(true)).await;
        r.phone.log.inject(step, Fault::Drop);
        assert_eq!(r.ask(transfer("desktop")).await["ok"], false);
        assert!(r.phone.playing() && !r.desk.playing());
        assert_eq!(r.desk.log.count(|m| m["t"] == "give"), 0);
    }
    for request in ["cli", "pull", "take"] {
        let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
        r.desk.log.inject("take", Fault::Drop);
        match request {
            "cli" => assert_eq!(r.ask(transfer("phone")).await["ok"], false),
            "pull" => assert_eq!(r.phone.caller(r.handoff, None).await.unwrap().request(json!({"t":"pull"})).await.unwrap()["t"], "denied"),
            _ => assert!(r.phone.live(r.live).await.unwrap().ask(json!({"op":"take","id":"aabb3344"})).await.unwrap()["no"].is_string()),
        }
        assert!(r.desk.playing() && !r.phone.playing());
        assert_eq!(r.phone.log.count(|m| m["t"] == "move"), 0);
    }
}

#[tokio::test]
async fn cancelling_a_held_watch_does_not_suppress_future_here() {
    let r = Rig::new(Live, aeri::queue(false), Value::Null).await;
    let mut first = r.phone.live(r.live).await.unwrap();
    let mut view = first.ask(json!({"op":"watch"})).await.unwrap();
    if view["now"]["coming"].as_array().is_none_or(Vec::is_empty) {
        view = first.ask(json!({"op":"watch","since":view["seq"]})).await.unwrap();
    }
    let mut second = r.phone.live(r.live).await.unwrap();
    let watch = json!({"op":"watch","since":view["seq"]});
    first.send(watch.clone()).await.unwrap();
    second.send(watch).await.unwrap();
    // The newer watch wakes the earlier one, proving a watch is now held.
    tokio::time::timeout(WAIT, async {
        tokio::select! {a=first.read(false)=>a.unwrap(),b=second.read(false)=>b.unwrap()}
    })
    .await
    .unwrap();
    assert!(r.cli(&["unpair", PHONE], "").await.0);
    drop((first, second));
    let mut ipc = r.ipc().await;
    let event = ipc.ask(json!({"do":"pair-phone","live":true})).await;
    let code = event["code"].as_str().unwrap().parse().unwrap();
    let mut h = r.phone.caller(r.handoff, Some(code)).await.unwrap();
    assert_eq!(h.request(json!({"t":"sync_mark","acct":"out","ack":true})).await.unwrap()["t"], "sync_marked");
    h.send(json!({"t":"ok"})).await.unwrap();
    assert_eq!(ipc.read().await["live"], true);
    r.ready(true).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    assert_eq!(s.ask(json!({"op":"watch"})).await.unwrap()["idle"], true);
    r.desk.set(aeri::queue(true));
    r.phone.log.wait(|m| m["op"] == "here").await;
}

#[tokio::test]
async fn lost_live_offer_does_not_block_other_buttons() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let offer = s.ask(json!({"op":"take","id":"abcdef00"})).await.unwrap();
    check_queue(&offer["snapshot"], &prism::snapshot(true));
    drop(s);
    assert!(r.cli(&["next", "--on", "desktop"], "").await.0);
    assert_eq!(r.desk.log.count(stopped), 0);
    assert!(r.desk.playing() && !r.phone.playing());
}

#[tokio::test]
async fn handoff_round_trip_does_not_keep_a_phantom_player() {
    let r = Rig::new(Handoff, aeri::queue(true), Value::Null).await;
    for to in ["phone", "desktop"] {
        let result = r.ask(transfer(to)).await;
        assert_eq!(result["ok"], true, "{result}");
    }
    assert!(!r.phone.playing() && r.desk.playing());
    assert!(r.cli(&["pause", "--on", "desktop"], "").await.0);
    let status = r.status(|s| s["aeri"]["playing"]["playing"] == false).await;
    assert_ne!(status["phone"]["playing"]["playing"], true, "released Handoff phone is still reported as playing");
    assert_eq!(status["active"], "desktop");
    assert!(r.cli(&["play"], "").await.0);
    assert!(r.desk.playing() && !r.phone.playing());
}

#[tokio::test]
async fn every_button_of_prism_reaches_aeri() {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut s = r.phone.live(r.live).await.unwrap();
    let mut since = 0;
    while s.ask(json!({"op":"watch","since":since})).await.map(|w| (since = w["seq"].as_u64().unwrap(), w).1).unwrap()["now"]["coming"]
        .as_array()
        .is_none_or(Vec::is_empty)
    {}
    let d = json!({"id":"ddddddddddd","title":"ddddddddddd"});
    let b = json!({"id":"bbbbbbbbbbb","title":"bbbbbbbbbbb"});
    for (i, (ask, wanted)) in [
        (json!({"key":"PAUSE"}), json!({"k":"pause"})),
        (json!({"key":"PLAY"}), json!({"k":"play"})),
        (json!({"key":"NEXT"}), json!({"k":"next"})),
        (json!({"key":"PREVIOUS"}), json!({"k":"prev"})),
        (json!({"key":"SEEK_TO","value":61000}), json!({"k":"seek","pos":61000})),
        (json!({"key":"VOLUME","value":25}), json!({"k":"volume","value":0.25})),
        (json!({"key":"PICK","value":0,"song":d}), json!({"k":"jump","index":2,"id":"ddddddddddd"})),
        // The queue has moved on under the finger: the song counts, not the place.
        (json!({"key":"PICK","value":0,"song":b}), json!({"k":"jump","index":3,"id":"bbbbbbbbbbb"})),
    ]
    .into_iter()
    .enumerate()
    {
        r.desk.log.clear();
        let mut ask = ask;
        ask["op"] = json!("do");
        ask["id"] = json!(format!("abcd000{i}"));
        assert!(s.ask(ask.clone()).await.unwrap()["no"].is_null(), "{ask}");
        let cmd = r.desk.log.wait(|m| m["t"] == "cmd").await;
        for (k, v) in wanted.as_object().unwrap() {
            assert_eq!(&cmd[k], v, "{ask}");
        }
    }
    r.desk.log.clear();
    let gone = json!({"id":"eeeeeeeeeee","title":"eeeeeeeeeee"});
    assert_eq!(s.ask(json!({"op":"do","id":"abcd0010","key":"PICK","value":0,"song":gone})).await.unwrap()["no"], "gone");
    assert_eq!(s.ask(command("SHUFFLE", "abcd0011")).await.unwrap()["no"], "unknown");
    assert_eq!(s.ask(json!({"op":"dance"})).await.unwrap()["no"], "unknown");
    assert_eq!(r.desk.log.count(|m| m["t"] == "cmd"), 0);
    r.desk.log.inject("cmd", Fault::Refuse);
    assert_eq!(s.ask(command("NEXT", "abcd0012")).await.unwrap()["no"], "failed");
    r.desk.set(Value::Null);
    r.status(|s| s["aeri"]["playing"].is_null()).await;
    assert_eq!(s.ask(command("PLAY", "abcd0013")).await.unwrap()["no"], "gone");
}

#[tokio::test]
async fn steps_and_toggles_are_worked_out_from_what_plays() {
    let r = Rig::new(Live, aeri::queue(false), prism::snapshot(false)).await;
    r.status(|s| s["phone"]["playing"].is_object()).await;
    let press =
        |on: &'static str, command: &'static str, value: &'static str| json!({"do":"press","on":on,"command":command,"value":value});
    for (command, value, k, field, wanted) in [
        ("toggle", "", "play", "k", json!("play")),
        ("toggle", "", "pause", "k", json!("pause")),
        ("seek", "+10", "seek", "pos", json!(22345)),
        ("seek", "-60", "seek", "pos", json!(0)),
        ("seek", "+9999", "seek", "pos", json!(180000)),
        ("volume", "-10", "volume", "value", json!(0.4)),
        ("volume", "+80", "volume", "value", json!(1.0)),
    ] {
        r.desk.log.clear();
        assert_eq!(r.ask(press("desktop", command, value)).await["ok"], true, "{command} {value}");
        let cmd = r.desk.log.wait(|m| m["t"] == "cmd").await;
        assert_eq!((&cmd["k"], &cmd[field]), (&json!(k), &wanted), "{command} {value}");
        r.status(|s| s["aeri"]["playing"]["playing"] == r.desk.playing()).await;
        if k == "seek" {
            r.status(|s| s["aeri"]["playing"]["position"] == wanted).await;
            r.desk.set(aeri::queue(false));
            r.status(|s| s["aeri"]["playing"]["position"] == 12345).await;
        }
    }
    for (command, value, key, wanted) in [("toggle", "", "PLAY", 0), ("volume", "+4", "VOLUME", 60), ("volume", "-99", "VOLUME", 0)] {
        r.phone.effects.clear();
        assert_eq!(r.ask(press("phone", command, value)).await["ok"], true, "{command} {value}");
        let effect = r.phone.effects.wait(|m| m["key"] == key).await;
        assert_eq!(effect["value"].as_u64().unwrap_or(0), wanted, "{command} {value}");
    }
    assert_eq!(r.ask(press("phone", "shuffle", "")).await["code"], "unsupported");
}

#[tokio::test]
async fn aeri_is_told_the_phones_queue_and_place() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.status(|s| s["phone"]["playing"].is_object()).await;
    r.desk.watch(true);
    r.desk.send(json!({"t":"queue"}));
    let queue = r.desk.log.wait(|m| m["t"] == "queue").await;
    let ids: Vec<_> = queue["items"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["aaaaaaaaaaa", "ddddddddddd", "bbbbbbbbbbb"]);
    let state = r.desk.log.wait(|m| m["t"] == "state" && m["queue"] == queue["queue"]).await;
    assert_eq!((&state["track"]["id"], &state["index"], &state["count"]), (&json!("aaaaaaaaaaa"), &json!(0), &json!(3)));
    // Nothing new to tell, and yet the place, every ten seconds.
    tokio::time::sleep(std::time::Duration::from_secs(9)).await;
    let tick = r.desk.log.wait(|m| m["t"] == "tick").await;
    assert!((21_000..26_000).contains(&tick["pos"].as_u64().unwrap()), "{tick}");
}

#[tokio::test]
async fn aeri_gets_its_queue_back_when_the_phone_is_lost() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.status(|s| s["phone"]["playing"].is_object()).await;
    r.desk.watch(true);
    r.status(|s| s["aeri"]["shows_phone"] == true).await;
    // Unpaired on the phone, so it's gone for good.
    r.phone.key(None);
    r.phone.restart();
    // The end of the connection is what makes Aeri take its own queue up again.
    r.status(|s| s["aeri"]["state"] == "away" && s["aeri"]["shows_phone"] == false).await;
    assert_eq!(r.desk.log.count(|m| m["t"] == "cmd"), 0);
}

#[tokio::test]
async fn phone_that_wont_stop_makes_aeri_give_way() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.phone.log.inject("taken", Fault::Refuse);
    r.phone.log.inject("do", Fault::Refuse);
    let result = r.ask(transfer("desktop")).await;
    assert_eq!((&result["ok"], &result["code"]), (&json!(false), &json!("refused")));
    assert!(r.phone.playing() && !r.desk.playing(), "{result}");
}

#[tokio::test]
async fn phone_that_cant_be_reached_to_stop_leaves_the_music_on_aeri() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    for step in ["taken", "taken", "do", "do"] {
        r.phone.log.inject(step, Fault::Drop);
    }
    assert_eq!(r.ask(transfer("desktop")).await["ok"], true);
    assert!(r.desk.playing());
}

#[tokio::test]
async fn aeris_moved_without_a_take_stops_the_phone() {
    let r = Rig::new(Live, Value::Null, prism::snapshot(true)).await;
    r.desk.moved(7);
    r.desk.log.wait(|m| m["t"] == "ok" && m["n"] == 7).await;
    assert!(!r.phone.playing());
}

/// A Prism in the background turns down music that plays, and starts by its button all the same.
#[tokio::test]
async fn phone_in_the_background_is_started_by_its_button() {
    let r = Rig::new(Live, aeri::queue(true), prism::snapshot(false)).await;
    r.phone.log.inject("move", Fault::Refuse);
    let result = r.ask(transfer("phone")).await;
    assert_eq!(result["ok"], true, "{result}");
    let mut wanted = prism::snapshot(true);
    let at = r.phone.queue()["positionMs"].as_u64().unwrap();
    assert!((12_345..14_000).contains(&at), "{at}");
    wanted["positionMs"] = json!(at);
    check_queue(&r.phone.queue(), &wanted);
    assert_eq!(r.phone.effects.all().iter().map(|m| m["key"].as_str().unwrap()).collect::<Vec<_>>(), ["PLAY"]);
    assert_eq!(r.desk.log.count(stopped), 1);
    assert!(r.phone.playing() && !r.desk.playing());
}

#[tokio::test]
async fn phone_that_only_says_it_plays_doesnt_get_the_music() {
    let r = Rig::new(Live, aeri::queue(true), prism::snapshot(false)).await;
    r.phone.log.inject("move", Fault::Refuse);
    r.phone.log.inject("do", Fault::Pretend);
    let result = r.ask(transfer("phone")).await;
    assert_eq!((&result["ok"], &result["code"]), (&json!(false), &json!("refused")));
    assert!(result["error"].as_str().unwrap().contains("unavailable"), "the phone's own reason: {result}");
    // It mustn't start later on beside the desktop.
    r.phone.effects.wait(|m| m["key"] == "PAUSE").await;
    assert_eq!(r.desk.log.count(stopped), 0);
    assert!(r.desk.playing() && !r.phone.playing());
}
