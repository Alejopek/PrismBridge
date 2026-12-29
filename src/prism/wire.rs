//! What Prism says, as JSON on one side and the bridge's own model on the other: the handoff's
//! messages (`HandoffProtocol.kt`), and the live view's (`LiveWire.kt`).

use serde::{Deserialize, Serialize};

use crate::model::{Command, MAX_MS, Named, Player, Queue, Repeat, Track, art, inverse, is_order, is_video_id};
use crate::util::shown;

/// The most songs Prism takes in one queue, and how many before the one playing are worth sending.
pub const SONGS: usize = 2000;
pub const BEFORE: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Song {
    id: String,
    title: String,
    artists: Vec<Artist>,
    album: Option<Album>,
    duration_sec: i32,
    thumbnail: Option<String>,
    is_video: bool,
    explicit: bool,
    is_live: bool,
    is_episode: bool,
    podcast_id: Option<String>,
    is_upload: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Artist {
    name: String,
    id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Album {
    title: String,
    id: Option<String>,
}

impl From<Song> for Track {
    fn from(s: Song) -> Self {
        Self {
            id: s.id,
            title: s.title,
            artists: s.artists.into_iter().map(|a| Named { name: a.name, id: a.id }).collect(),
            album: s.album.map(|a| Named { name: a.title, id: a.id }),
            duration: u32::try_from(s.duration_sec).ok().filter(|d| *d > 0),
            art: art(s.thumbnail),
            video: s.is_video,
            explicit: s.explicit,
            live: s.is_live,
            episode: s.is_episode,
            upload: s.is_upload,
        }
    }
}

impl From<&Track> for Song {
    fn from(t: &Track) -> Self {
        Self {
            id: t.id.clone(),
            title: t.title.clone(),
            artists: t.artists.iter().map(|a| Artist { name: a.name.clone(), id: a.id.clone() }).collect(),
            album: t.album.as_ref().map(|a| Album { title: a.name.clone(), id: a.id.clone() }),
            duration_sec: t.duration.and_then(|d| d.try_into().ok()).unwrap_or(0),
            thumbnail: t.art.clone(),
            is_video: t.video,
            explicit: t.explicit,
            is_live: t.live,
            is_episode: t.episode,
            podcast_id: None,
            is_upload: t.upload,
        }
    }
}

/// A queue as Prism keeps it: in the order it was put together, with the order it plays in beside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    songs: Vec<Song>,
    index: usize,
    position_ms: i64,
    playing: bool,
    #[serde(default)]
    shuffle: bool,
    #[serde(default)]
    order: Vec<usize>,
    #[serde(default)]
    repeat: i32,
    #[serde(default)]
    title: String,
    #[serde(default)]
    left: i32,
}

impl From<Queue> for Snapshot {
    fn from(q: Queue) -> Self {
        let songs: Vec<Song> = q.tracks.iter().map(Song::from).collect();
        let (songs, index, order) = match &q.original {
            Some(original) => {
                let order = inverse(original);
                (original.iter().map(|i| songs[*i].clone()).collect(), order[q.index], order)
            }
            None => (songs, q.index, Vec::new()),
        };
        Self {
            songs,
            index,
            position_ms: q.pos_ms.min(MAX_MS) as i64,
            playing: q.playing,
            shuffle: !order.is_empty(),
            order,
            repeat: match q.repeat {
                Repeat::Off => 0,
                Repeat::One => 1,
                Repeat::All => 2,
            },
            title: q.title.unwrap_or_default(),
            left: 0,
        }
    }
}

impl Snapshot {
    /// `None`: not a queue any Prism sends.
    pub fn queue(self) -> Option<Queue> {
        if self.songs.len() > SONGS || self.index >= self.songs.len() {
            return None;
        }
        let tracks: Vec<Track> = self.songs.into_iter().map(Track::from).collect();
        let (tracks, index, original) = if self.shuffle && is_order(&self.order, tracks.len()) {
            let back = inverse(&self.order);
            (self.order.iter().map(|i| tracks[*i].clone()).collect(), back[self.index], Some(back))
        } else {
            (tracks, self.index, None)
        };
        Some(Queue {
            tracks,
            index,
            pos_ms: u64::try_from(self.position_ms).unwrap_or(0).min(MAX_MS),
            playing: self.playing,
            repeat: match self.repeat {
                1 => Repeat::One,
                2 => Repeat::All,
                _ => Repeat::Off,
            },
            original,
            title: Some(shown(&self.title, 200)).filter(|t| !t.is_empty()),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Key {
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    SeekTo,
    SeekBy,
    VolumeUp,
    VolumeDown,
}

/// The handoff's messages, one on a line. Those of a TV aren't among them: the bridge is none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    Hello(Hello),
    Challenge(Hello),
    Auth {
        mac: String,
    },
    AuthOk {
        mac: String,
    },
    PairRequest,
    EnterCode,
    Commit {
        c: String,
    },
    Reveal {
        n: String,
    },
    Paired,
    Ok,
    Denied {
        reason: String,
        #[serde(default)]
        unpaired: bool,
    },
    Move {
        snapshot: Snapshot,
    },
    Pull,
    Snapshot {
        snapshot: Snapshot,
    },
    Moved,
    Remote {
        key: Key,
        value: i64,
    },
    Now,
    NowIs {
        now: Option<Now>,
    },
    Add {
        songs: Vec<Song>,
        next: bool,
    },
    SyncMark {
        #[serde(default)]
        ack: bool,
    },
    SyncMarked,
    /// Anything else a Prism may ask of a device that isn't this kind.
    #[serde(other)]
    Unknown,
}

pub const VERSION: u32 = 2;
pub const COMPUTER: &str = "computer";
pub const PHONE: &str = "phone";

/// Who a device is, with this connection's own key and number. The answer's has no version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub name: String,
    pub device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub nonce: String,
    #[serde(default)]
    pub tv: bool,
    #[serde(default)]
    pub kind: String,
}

/// What a phone plays, as it tells a remote: enough to show, not to find the song by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    #[serde(default)]
    pub volume: i32,
}

/// A remote's buttons are all a phone takes without the live view.
pub fn remote(c: &Command) -> Option<Msg> {
    let (key, value) = match c {
        Command::Play => (Key::Play, 0),
        Command::Pause => (Key::Pause, 0),
        Command::Toggle => (Key::Toggle, 0),
        Command::Next => (Key::Next, 0),
        Command::Previous => (Key::Previous, 0),
        Command::Seek(at) => (Key::SeekTo, (*at).min(MAX_MS) as i64),
        Command::SeekBy(by) => (Key::SeekBy, *by),
        // One step of the phone's own volume, however far it was to go.
        Command::VolumeBy(by) => (if *by > 0.0 { Key::VolumeUp } else { Key::VolumeDown }, 0),
        Command::Add { tracks, next } => return Some(Msg::Add { songs: tracks.iter().map(Song::from).collect(), next: *next }),
        _ => return None,
    };
    Some(Msg::Remote { key, value })
}

// ---- the live view ----

/// How many of the songs coming up it tells.
pub const COMING: usize = 20;

/// What one side asks. Unset ones are left out, as Prism does.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    pub op: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub since: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub value: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song: Option<LiveSong>,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Say {
    pub seq: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<LiveNow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Snapshot>,
    pub idle: bool,
}

impl Say {
    pub fn no(why: &str) -> Self {
        Self { no: Some(why.to_owned()), ..Default::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveSong {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    title: String,
    artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover: Option<String>,
    kind: String,
}

impl From<&Track> for LiveSong {
    fn from(t: &Track) -> Self {
        let text = |s: &str, most| shown(s, most);
        Self {
            id: is_video_id(&t.id).then(|| t.id.clone()),
            title: text(&t.title, 300),
            artist: text(&t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "), 200),
            cover: t.art.clone(),
            kind: if t.live {
                "STATION"
            } else if t.episode {
                "EPISODE"
            } else if t.video {
                "VIDEO"
            } else {
                "SONG"
            }
            .to_owned(),
        }
    }
}

impl LiveSong {
    /// The same song, as far as can be told.
    pub fn is(&self, t: &Track) -> bool {
        match &self.id {
            Some(id) => *id == t.id,
            None => !is_video_id(&t.id) && *self == Self { cover: self.cover.clone(), kind: self.kind.clone(), ..Self::from(t) },
        }
    }
}

impl From<LiveSong> for Track {
    fn from(s: LiveSong) -> Self {
        Self {
            // A file on the phone: something to show, that can't be played or picked by its id.
            id: s.id.unwrap_or_else(|| "local:phone".to_owned()),
            title: shown(&s.title, 300),
            artists: Some(shown(&s.artist, 200)).filter(|a| !a.is_empty()).map(|name| Named { name, id: None }).into_iter().collect(),
            art: art(s.cover),
            video: s.kind == "VIDEO",
            live: s.kind == "STATION",
            episode: s.kind == "EPISODE",
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveNow {
    pub song: LiveSong,
    pub playing: bool,
    pub buffering: bool,
    pub position_ms: i64,
    /// By the sender's own steady clock, in ms from a start of its own.
    pub at: i64,
    pub speed: f64,
    pub duration_ms: i64,
    pub volume: i32,
    pub coming: Vec<LiveSong>,
}

impl Default for LiveNow {
    /// What Prism leaves out when it's so.
    fn default() -> Self {
        Self {
            song: LiveSong::default(),
            playing: false,
            buffering: false,
            position_ms: 0,
            at: 0,
            speed: 1.0,
            duration_ms: 0,
            volume: -1,
            coming: Vec::new(),
        }
    }
}

impl LiveNow {
    /// Whether all of it can be from a Prism.
    pub fn is_sane(&self) -> bool {
        let time = |ms: i64| (0..=MAX_MS as i64).contains(&ms);
        time(self.position_ms)
            && time(self.duration_ms)
            && (0..=1 << 52).contains(&self.at)
            && (0.1..=10.0).contains(&self.speed)
            && (-1..=100).contains(&self.volume)
            && self.coming.len() <= COMING
    }

    /// Whether this is more than time gone by since `then`: a seek or a stall is, too.
    pub fn is_news(&self, then: &Self) -> bool {
        let due =
            then.position_ms + if then.playing && !then.buffering { ((self.at - then.at).max(0) as f64 * then.speed) as i64 } else { 0 };
        let due = if then.duration_ms > 0 { due.min(then.duration_ms) } else { due };
        (self.position_ms - due).abs() > 1000 || *self != Self { position_ms: self.position_ms, at: self.at, ..then.clone() }
    }

    /// What the phone plays, as of `at`, and the songs coming up there.
    pub fn player(self, at: tokio::time::Instant) -> (Player, Vec<Track>) {
        let coming: Vec<Track> = self.coming.into_iter().map(Track::from).collect();
        let track = Track { duration: u32::try_from(self.duration_ms / 1000).ok().filter(|d| *d > 0), ..self.song.into() };
        let mut p = Player {
            // Only what comes up is told, so the queue starts with the song playing.
            count: 1 + coming.len(),
            playing: self.playing,
            loading: self.buffering,
            pos_ms: self.position_ms.max(0) as u64,
            dur_ms: self.duration_ms.max(0) as u64,
            volume: (self.volume >= 0).then_some(self.volume as f32 / 100.0),
            speed: self.speed,
            ..Player::nothing(at)
        };
        p.queue = number(std::iter::once(&track).chain(&coming));
        p.track = Some(track);
        (p, coming)
    }

    /// `None`: nothing plays. `coming`: the queue behind the song.
    pub fn of(p: &Player, coming: &[Track], now: tokio::time::Instant, at: i64) -> Option<Self> {
        Some(Self {
            song: p.track.as_ref()?.into(),
            playing: p.playing,
            buffering: p.playing && p.loading,
            position_ms: p.pos_at(now).min(MAX_MS) as i64,
            at,
            speed: p.speed,
            duration_ms: p.dur_ms.min(MAX_MS) as i64,
            volume: p.volume.map_or(-1, |v| (v * 100.0).round() as i32),
            coming: coming.iter().take(COMING).map(LiveSong::from).collect(),
        })
    }
}

/// Another number for another queue, small enough for either application to read it back whole.
pub fn number<'a>(songs: impl Iterator<Item = &'a Track>) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    songs.for_each(|t| t.id.hash(&mut h));
    h.finish() >> 11
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    fn track(n: usize) -> Track {
        Track { id: format!("{n:011}"), title: format!("Song {n}"), ..Default::default() }
    }

    #[test]
    fn messages_look_as_prism_writes_them() {
        let as_json = |m: &Msg| serde_json::to_value(m).unwrap();
        assert_eq!(as_json(&Msg::PairRequest), json!({ "t": "pair_request" }));
        assert_eq!(as_json(&Msg::NowIs { now: None }), json!({ "t": "now_is", "now": null }));
        assert_eq!(
            as_json(&Msg::Remote { key: Key::SeekBy, value: -10_000 }),
            json!({ "t": "remote", "key": "SEEK_BY", "value": -10_000 })
        );
        let q = Queue {
            tracks: vec![track(1), track(2)],
            index: 1,
            pos_ms: 4200,
            playing: true,
            original: Some(vec![1, 0]),
            title: Some("Mix".into()),
            ..Default::default()
        };
        let m = as_json(&Msg::Move { snapshot: q.into() });
        assert_eq!(m["t"], "move");
        assert_eq!(m["snapshot"]["songs"][0]["id"], "00000000002", "in the order it was put together");
        assert_eq!((&m["snapshot"]["index"], &m["snapshot"]["order"]), (&json!(0), &json!([1, 0])));
        assert_eq!((&m["snapshot"]["positionMs"], &m["snapshot"]["shuffle"]), (&json!(4200), &json!(true)));
    }

    #[test]
    fn what_a_later_prism_adds_is_passed_over() {
        let m: Msg = serde_json::from_str(r#"{"t":"denied","reason":"no","new":[1]}"#).unwrap();
        assert_eq!(m, Msg::Denied { reason: "no".into(), unpaired: false });
        assert_eq!(serde_json::from_str::<Msg>(r#"{"t":"sign_in","values":{"cookie":"x"},"account":"a"}"#).unwrap(), Msg::Unknown);
    }

    #[test]
    fn what_a_phone_leaves_out_isnt_taken_for_nought() {
        let n: LiveNow =
            serde_json::from_str(r#"{"song":{"id":"aaaaaaaaaaa","title":"Example"},"playing":true,"positionMs":4200,"at":12345}"#).unwrap();
        assert!(n.is_sane());
        let (p, coming) = n.player(tokio::time::Instant::now());
        assert_eq!((p.volume, p.speed, p.count, coming.len()), (None, 1.0, 1, 0));
    }

    #[test]
    fn a_queue_no_prism_sends_is_refused() {
        let q = |songs: usize, index| Snapshot {
            index,
            ..Snapshot::from(Queue { tracks: (0..songs).map(track).collect(), ..Default::default() })
        };
        assert!(q(0, 0).queue().is_none() && q(3, 3).queue().is_none() && q(SONGS + 1, 0).queue().is_none());
        let torn = Snapshot { shuffle: true, order: vec![0, 0, 1], position_ms: -5, repeat: 9, ..q(3, 2) }.queue().unwrap();
        assert_eq!(
            (torn.index, torn.original, torn.pos_ms, torn.repeat),
            (2, None, 0, Repeat::Off),
            "an order that isn't one leaves the queue's own"
        );
    }

    proptest! {
        #[test]
        fn a_queue_comes_back_as_it_went(len in 1usize..80, index in any::<prop::sample::Index>(), seed in any::<u64>(), shuffled: bool, pos_ms in 0..MAX_MS, playing: bool) {
            let mut original: Vec<usize> = (0..len).collect();
            original.sort_by_key(|i| (*i as u64).wrapping_mul(seed | 1));
            let q = Queue { tracks: (0..len).map(track).collect(), index: index.index(len), pos_ms, playing, repeat: Repeat::All, original: shuffled.then_some(original), title: None };
            let line = serde_json::to_string(&Msg::Snapshot { snapshot: q.clone().into() }).unwrap();
            let Msg::Snapshot { snapshot } = serde_json::from_str(&line).unwrap() else { panic!() };
            prop_assert_eq!(snapshot.queue(), Some(q));
        }

        #[test]
        fn nothing_said_makes_it_panic(line in ".{0,300}", index: usize, order in prop::collection::vec(any::<usize>(), 0..6), songs in 0usize..6) {
            let _ = serde_json::from_str::<Msg>(&line);
            let _ = serde_json::from_str::<Ask>(&line);
            let _ = serde_json::from_str::<Say>(&line);
            let s = Snapshot { index, order, shuffle: true, ..Snapshot::from(Queue { tracks: (0..songs).map(track).collect(), ..Default::default() }) };
            let _ = s.queue();
        }
    }
}
