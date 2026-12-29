//! Linux resource checks for the daemon process, independent of test runner RSS.
mod common;

use common::{Pairing::Live, *};
use serde_json::{Value, json};
use std::fs;

#[derive(Debug)]
struct Usage {
    files: usize,
    rss_kib: usize,
}
fn usage(r: &Rig) -> Usage {
    let proc = format!("/proc/{}", r.child.id());
    let files = fs::read_dir(format!("{proc}/fd")).unwrap().count();
    let status = fs::read_to_string(format!("{proc}/status")).unwrap();
    let rss_kib = status.lines().find_map(|line| line.strip_prefix("VmRSS:")).unwrap().split_whitespace().next().unwrap().parse().unwrap();
    Usage { files, rss_kib }
}

async fn round_trip(r: &Rig, ipc: &mut Ipc) {
    for to in ["phone", "desktop"] {
        let response = ipc.ask(json!({"do":"transfer","to":to})).await;
        assert_eq!(response["ok"], true, "{response}");
        assert_eq!((r.desk.playing(), r.phone.playing()), (to == "desktop", to == "phone"));
    }
}

async fn large_queue(r: &Rig, ipc: &mut Ipc, index: usize) {
    // Aeri keeps the full queue locally and publishes a window around the cursor.
    let items: Vec<_> =
        (0..10_000).map(|i| json!({"id":format!("{i:011}"),"title":"Test","artists":[],"thumbs":[],"duration":180})).collect();
    r.desk.set(json!({"t":"give","items":items,"index":index,"pos":12345,"playing":true,"repeat":"off"}));
    let id = format!("{index:011}");
    r.status(|s| s["aeri"]["playing"]["id"] == id).await;
    round_trip(r, ipc).await;
    let q = r.phone.queue();
    assert_eq!(q["songs"].as_array().unwrap().len(), 551);
    assert_eq!(q["index"], 50);
    for (i, song) in q["songs"].as_array().unwrap().iter().enumerate() {
        assert_eq!(song["id"], format!("{:011}", index - 50 + i));
    }
    let q = r.desk.queue();
    assert_eq!(q["items"][50]["id"], id);
    r.desk.set(aeri::queue(true));
    r.status(|s| s["aeri"]["playing"]["id"] == "aaaaaaaaaaa").await;
}

async fn batch(r: &Rig, ipc: &mut Ipc, n: usize) {
    for _ in 0..n {
        let mut session = r.phone.live(r.live).await.unwrap();
        assert!(session.ask(json!({"op":"here"})).await.unwrap()["no"].is_null());
        drop(session);
        for _ in 0..10 {
            let answer = ipc.ask(json!({"do":"press","command":"next","on":"desktop"})).await;
            assert_eq!(answer["ok"], true, "{answer}");
        }
    }
    for _ in 0..n / 2 {
        round_trip(r, ipc).await;
    }
    assert_eq!(r.desk.log.count(|m| m["k"] == "next"), n * 10);
    assert_eq!(r.phone.log.count(|m| m["t"] == "move"), n / 2);
    assert_eq!(r.desk.log.count(|m| m["t"] == "give"), n / 2);
    r.desk.log.clear();
    r.phone.log.clear();
    r.phone.effects.clear();
}

async fn exercise(times: usize) {
    let r = Rig::new(Live, aeri::queue(true), Value::Null).await;
    let mut ipc = r.ipc().await;
    large_queue(&r, &mut ipc, 800).await;
    r.desk.log.clear();
    r.phone.log.clear();
    batch(&r, &mut ipc, 20).await;
    let warm = usage(&r);
    for _ in 0..times {
        batch(&r, &mut ipc, 20).await;
    }
    large_queue(&r, &mut ipc, 9050).await;
    let after = usage(&r);
    eprintln!("warm {warm:?}, final {after:?}");
    // A closing client may still be queued for EOF. Allow allocator arenas to retain
    // a bounded amount of the transient memory used to serialize a queue.
    assert!(after.files <= warm.files + 1, "{warm:?} -> {after:?}");
    assert!(after.rss_kib <= warm.rss_kib + 8192, "{warm:?} -> {after:?}");
}

#[tokio::test]
async fn queue_windows_and_resource_smoke() {
    exercise(1).await;
}

// tests/isolated.sh test --test soak -- --ignored --nocapture
#[tokio::test]
#[ignore = "10,000 commands, 1,000 moves and 1,000 authenticated connection lifecycles"]
async fn sustained_playback() {
    exercise(50).await;
}
