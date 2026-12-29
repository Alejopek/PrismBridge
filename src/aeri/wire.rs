//! Aeri Link's messages, as JSON on one side and the bridge's own model on the other.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::model::{Command, MAX_MS, Named, Player, Queue, Repeat, Track, art, is_order, is_video_id};
use crate::util::shown;

pub type Said = Map<String, Value>;

/// Where Aeri listens, unless something else has the port.
pub const PORT: u16 = 26541;
/// The largest message once there are keys, and before.
pub const LARGE: usize = 1 << 20;
pub const SMALL: usize = 4096;
/// How much of a queue goes across, as Aeri's own phone app has it.
pub const BEFORE: usize = 50;
pub const AFTER: usize = 500;
/// The most songs Aeri takes, or sends, in one message.
const SONGS: usize = 1000;
/// The most songs a whole queue is taken to have.
const COUNT: usize = 100_000;

#[derive(Serialize, Deserialize)]
struct WLink {
    name: String,
    id: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct WThumb {
    url: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
}

/// Aeri's `Track`. Its optional fields may be missing, `artists` and `thumbs` may not.
#[derive(Serialize, Deserialize)]
struct WTrack {
    id: String,
    title: String,
    artists: Vec<WLink>,
    album: Option<WLink>,
    duration: Option<u32>,
    thumbs: Vec<WThumb>,
    track_nr: Option<u16>,
    plays: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    video: bool,
    #[serde(default, skip_serializing)]
    music_video: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    explicit: bool,
}

impl From<WLink> for Named {
    fn from(l: WLink) -> Self {
        Self { name: l.name, id: l.id }
    }
}

fn link(n: &Named) -> WLink {
    WLink { name: n.name.clone(), id: n.id.clone() }
}

/// A song from Aeri. `None` if it isn't one that can be found by its id.
fn track(v: Value) -> Option<Track> {
    let t: WTrack = serde_json::from_value(v).ok().filter(|t: &WTrack| is_video_id(&t.id))?;
    Some(Track {
        id: t.id,
        title: t.title,
        artists: t.artists.into_iter().map(Named::from).collect(),
        album: t.album.map(Named::from),
        duration: t.duration,
        art: art(t.thumbs.into_iter().max_by_key(|t| u64::from(t.width) * u64::from(t.height)).map(|t| t.url)),
        video: t.video || t.music_video,
        explicit: t.explicit,
        ..Default::default()
    })
}

fn track_value(t: &Track) -> Value {
    let thumbs = t.art.iter().map(|url| WThumb { url: url.clone(), width: 544, height: 544 }).collect();
    json!(WTrack {
        id: t.id.clone(),
        title: t.title.clone(),
        artists: t.artists.iter().map(link).collect(),
        album: t.album.as_ref().map(link),
        duration: t.duration.filter(|d| *d > 0),
        thumbs,
        track_nr: None,
        plays: None,
        video: t.video,
        music_video: false,
        explicit: t.explicit,
    })
}

fn repeat(said: &Said, key: &str) -> Option<Repeat> {
    match said.get(key)?.as_str()? {
        "off" => Some(Repeat::Off),
        "all" => Some(Repeat::All),
        "one" => Some(Repeat::One),
        _ => None,
    }
}

fn number(said: &Said, key: &str) -> Option<u64> {
    said.get(key)?.as_u64()
}

fn index(said: &Said, key: &str) -> Option<usize> {
    number(said, key)?.try_into().ok()
}

fn flag(said: &Said, key: &str) -> Option<bool> {
    said.get(key)?.as_bool()
}

fn ms(said: &Said, key: &str) -> Option<u64> {
    said.get(key)?.as_f64().filter(|ms| *ms >= 0.0).map(|ms| (ms as u64).min(MAX_MS))
}

/// Part of a queue, each song with its place in the whole of it.
pub type Songs = Vec<(usize, Track)>;

/// What Aeri says.
#[derive(Debug, PartialEq)]
pub enum In {
    Hello {
        version: String,
        name: String,
        caps: Vec<String>,
    },
    /// What it plays, and the last of our commands that's in it.
    State(Box<Player>, u64),
    Tick(u64),
    /// Its queue, or the part around what plays.
    Queue {
        number: u64,
        songs: Songs,
    },
    Ok(u64),
    No(Option<u64>, String),
    /// The answer to our `take` with this number.
    Given(u64, Box<Queue>),
    Ask(Ask),
    /// Something with this number that isn't understood.
    Bad(u64),
    /// Nothing to act on: a ping, or something this version doesn't know.
    Other,
}

/// What Aeri asks of the phone, which is what it takes the bridge for.
#[derive(Debug, PartialEq)]
pub enum Ask {
    /// The phone was picked under "Play on": take over what plays here.
    Come,
    /// The music is wanted back.
    Take(u64),
    /// Play this there.
    Play(u64, Box<Queue>),
    Command(u64, Command),
    /// The music now plays here, so the phone can stop.
    Moved(u64),
    Queue,
    /// Whether it shows what the phone plays.
    Watch(bool),
}

pub fn read(mut said: Said) -> In {
    let n = number(&said, "n");
    let t = said.remove("t");
    let known = match t.as_ref().and_then(Value::as_str).unwrap_or_default() {
        "hello" => Some(In::Hello {
            version: shown(said.get("ver").and_then(Value::as_str).unwrap_or_default(), 40),
            name: shown(said.get("name").and_then(Value::as_str).unwrap_or_default(), 40),
            caps: said
                .get("caps")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(64)
                .map(str::to_owned)
                .collect(),
        }),
        "state" => state(said),
        "tick" => ms(&said, "pos").map(In::Tick),
        "queue" if said.contains_key("items") => songs(said),
        "queue" => Some(In::Ask(Ask::Queue)),
        "ok" => n.map(In::Ok),
        "no" => Some(In::No(n, shown(said.get("code").and_then(Value::as_str).unwrap_or_default(), 40))),
        "give" => match (number(&said, "re"), n) {
            // One that can't be read is as good as none, and whoever waits is to hear so.
            (Some(re), _) => Some(give(said).map_or_else(|| In::No(Some(re), "bad".into()), |q| In::Given(re, Box::new(q)))),
            (None, Some(n)) => give(said).map(|q| In::Ask(Ask::Play(n, Box::new(q)))),
            _ => None,
        },
        "come" => Some(In::Ask(Ask::Come)),
        "take" => n.map(|n| In::Ask(Ask::Take(n))),
        "watch" => flag(&said, "on").map(|on| In::Ask(Ask::Watch(on))),
        "cmd" => n.and_then(|n| command(said, n)).map(In::Ask),
        _ => return In::Other,
    };
    known.or(n.map(In::Bad)).unwrap_or(In::Other)
}

fn state(mut said: Said) -> Option<In> {
    let track = match said.remove("track") {
        None | Some(Value::Null) => None,
        // A file on this computer has no id to be found by: something plays, but nothing that can move.
        Some(v) => track(v),
    };
    let player = Player {
        track,
        index: index(&said, "index").unwrap_or(0),
        count: index(&said, "count").unwrap_or(0).min(COUNT),
        playing: flag(&said, "playing")?,
        loading: flag(&said, "loading").unwrap_or(false),
        pos_ms: ms(&said, "pos").unwrap_or(0),
        dur_ms: ms(&said, "dur").unwrap_or(0),
        at: Instant::now(),
        repeat: repeat(&said, "repeat").unwrap_or_default(),
        shuffle: flag(&said, "shuffle").unwrap_or(false),
        volume: said.get("volume").and_then(Value::as_f64).filter(|v| (0.0..=1.0).contains(v)).map(|v| v as f32),
        speed: said.get("speed").and_then(Value::as_f64).filter(|v| (0.1..=4.0).contains(v)).unwrap_or(1.0),
        liked: flag(&said, "liked").unwrap_or(false),
        disliked: flag(&said, "disliked").unwrap_or(false),
        queue: number(&said, "queue").unwrap_or(0),
    };
    Some(In::State(Box::new(player), number(&said, "cmd").unwrap_or(0)))
}

fn songs(mut said: Said) -> Option<In> {
    let (number, first) = (number(&said, "queue")?, index(&said, "first")?);
    let Value::Array(all) = said.remove("items")? else { return None };
    if all.len() > SONGS || first > COUNT {
        return None;
    }
    Some(In::Queue { number, songs: all.into_iter().enumerate().filter_map(|(i, v)| Some((first + i, track(v)?))).collect() })
}

fn give(mut said: Said) -> Option<Queue> {
    let at = index(&said, "index")?;
    let Value::Array(all) = said.remove("items")? else { return None };
    if all.len() > SONGS || at >= all.len() {
        return None;
    }
    let (mut tracks, mut index) = (Vec::with_capacity(all.len()), None);
    for (i, v) in all.into_iter().enumerate() {
        let Some(t) = track(v) else { continue };
        if i == at {
            index = Some(tracks.len());
        }
        tracks.push(t);
    }
    let original = match said.remove("order") {
        Some(Value::Array(ids)) => places(&tracks, ids.iter().filter_map(Value::as_str)),
        _ => None,
    };
    Some(Queue {
        index: index?,
        tracks,
        pos_ms: ms(&said, "pos")?,
        playing: flag(&said, "playing")?,
        repeat: repeat(&said, "repeat")?,
        original,
        title: said.get("title").and_then(Value::as_str).map(|t| shown(t, 200)).filter(|t| !t.is_empty()),
    })
}

/// The ids of an order as places in `tracks`, the same song queued twice taking the first place
/// that's left. `None` if they aren't the same songs.
fn places<'a>(tracks: &[Track], ids: impl Iterator<Item = &'a str>) -> Option<Vec<usize>> {
    let mut at: std::collections::HashMap<&str, std::collections::VecDeque<usize>> = Default::default();
    for (i, t) in tracks.iter().enumerate() {
        at.entry(&t.id).or_default().push_back(i);
    }
    let order: Vec<usize> = ids.map_while(|id| at.get_mut(id)?.pop_front()).collect();
    is_order(&order, tracks.len()).then_some(order)
}

fn command(mut said: Said, n: u64) -> Option<Ask> {
    let id = |said: &Said| said.get("id")?.as_str().map(str::to_owned);
    let command = match said.get("k")?.as_str()? {
        "play" => Command::Play,
        "pause" if flag(&said, "moved") == Some(true) => return Some(Ask::Moved(n)),
        "pause" => Command::Pause,
        "next" => Command::Next,
        "prev" => Command::Previous,
        "shuffle" => Command::Shuffle,
        "seek" => Command::Seek(ms(&said, "pos")?),
        "volume" => Command::Volume(said.get("value")?.as_f64().filter(|v| (0.0..=1.0).contains(v))? as f32),
        "like" => Command::Like(flag(&said, "value")?),
        "dislike" => Command::Dislike(flag(&said, "value")?),
        "repeat" => Command::Repeat(repeat(&said, "value")?),
        "jump" => Command::Jump { index: index(&said, "index")?, id: id(&said)? },
        "remove" => Command::Remove { index: index(&said, "index")?, id: id(&said)? },
        "move" => Command::Move { from: index(&said, "from")?, to: index(&said, "to")?, id: id(&said)? },
        "add" => Command::Add { next: flag(&said, "next").unwrap_or(false), tracks: vec![track(said.remove("track")?)?] },
        // "here" among them: Aeri asks whether the phone is there by a command no phone knows.
        _ => return None,
    };
    Some(Ask::Command(n, command))
}

// ---- what the bridge says ----

/// `control`: Aeri may show and control what the phone plays, which takes knowing it all the time.
pub fn hello(name: &str, control: bool) -> Value {
    // No "sound", "hidden" or "sources": the bridge keeps no settings, so Aeri offers it none and
    // nothing here can change the listener's equalizer, hidden songs or sources.
    json!({ "t": "hello", "app": "prismbridge", "ver": env!("CARGO_PKG_VERSION"), "name": name, "now": crate::util::unix_ms(), "caps": &["remote", "play", "speed", "come", "control"][..if control { 5 } else { 4 }] })
}

/// The songs as they go into a message, up to where they'd be too much for one.
fn items<'a>(tracks: impl Iterator<Item = &'a Track>) -> Vec<Value> {
    let mut room = LARGE - 128 * 1024;
    tracks
        .take(SONGS)
        .map_while(|t| {
            let v = track_value(t);
            room = room.checked_sub(v.to_string().len() + 1)?;
            Some(v)
        })
        .collect()
}

/// `key`: "n" for a queue handed over, "re" for one that was asked for. `None` if the song to
/// play can't go.
pub fn give_message(key: &str, n: u64, queue: Queue) -> Option<Value> {
    let q = queue.portable(BEFORE, AFTER)?;
    let items = items(q.tracks.iter());
    if q.index >= items.len() {
        return None;
    }
    let mut m = json!({ "t": "give", "index": q.index, "pos": q.pos_ms, "playing": q.playing, "repeat": q.repeat });
    m[key] = n.into();
    if let Some(order) = q.original {
        m["order"] = order.iter().filter(|i| **i < items.len()).map(|i| q.tracks[*i].id.as_str()).collect::<Vec<_>>().into();
    }
    if let Some(title) = q.title {
        m["title"] = title.into();
    }
    m["items"] = items.into();
    Some(m)
}

/// What the phone plays. `cmd`: Aeri's last command that's in it.
pub fn state_message(p: &Player, cmd: u64, now: Instant) -> Value {
    let count = p.count.min(COUNT);
    let track = p.track.as_ref().filter(|t| is_video_id(&t.id) && p.index < count);
    let hundredths = |v: f64| (v * 100.0).round() / 100.0;
    json!({
        "t": "state",
        "track": track.map(track_value),
        "index": p.index.min(count.saturating_sub(1)),
        "count": count,
        "playing": p.playing,
        "loading": p.loading,
        "pos": p.pos_at(now),
        "dur": p.dur_ms,
        "liked": p.liked,
        "disliked": p.disliked,
        "repeat": p.repeat,
        "shuffle": p.shuffle,
        "volume": hundredths(f64::from(p.volume.unwrap_or(1.0).clamp(0.0, 1.0))),
        "jam": null,
        "queue": p.queue,
        "cmd": cmd,
    })
}

pub fn queue_message(number: u64, first: usize, tracks: &[Track]) -> Value {
    json!({ "t": "queue", "queue": number, "first": first, "items": items(tracks.iter()) })
}

/// A command for Aeri. `None`: Aeri Link has nothing for it.
pub fn command_message(n: u64, c: &Command) -> Option<Value> {
    let mut m = match c {
        Command::Play => json!({ "k": "play" }),
        Command::Pause => json!({ "k": "pause" }),
        Command::Next => json!({ "k": "next" }),
        Command::Previous => json!({ "k": "prev" }),
        Command::Shuffle => json!({ "k": "shuffle" }),
        Command::Seek(at) => json!({ "k": "seek", "pos": at }),
        Command::Volume(v) => json!({ "k": "volume", "value": (f64::from(*v).clamp(0.0, 1.0) * 100.0).round() / 100.0 }),
        Command::Like(on) => json!({ "k": "like", "value": on }),
        Command::Dislike(on) => json!({ "k": "dislike", "value": on }),
        Command::Repeat(mode) => json!({ "k": "repeat", "value": mode }),
        Command::Jump { index, id } => json!({ "k": "jump", "index": index, "id": id }),
        Command::Remove { index, id } => json!({ "k": "remove", "index": index, "id": id }),
        Command::Move { from, to, id } => json!({ "k": "move", "from": from, "to": to, "id": id }),
        Command::Add { tracks, next } => json!({ "k": "add", "track": track_value(tracks.first()?), "next": next }),
        // Relative ones are worked out from what Aeri last said before they get here.
        Command::Toggle | Command::SeekBy(_) | Command::VolumeBy(_) => return None,
    };
    m["t"] = "cmd".into();
    m["n"] = n.into();
    Some(m)
}

/// The music plays on the phone now: Aeri stops, and shows the phone as the place.
pub fn moved_message(n: u64) -> Value {
    json!({ "t": "cmd", "n": n, "k": "pause", "moved": true })
}
