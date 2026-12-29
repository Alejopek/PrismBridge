//! Playback as the bridge sees it, in neither application's terms.

use std::time::Duration;

use tokio::time::Instant;

/// The longest song or place either application accepts.
pub const MAX_MS: u64 = 7 * 24 * 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Prism Music on Android.
    Phone,
    /// Aeri on this computer.
    Desktop,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Side::Phone => Side::Desktop,
            Side::Desktop => Side::Phone,
        }
    }
}

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Side::Phone => "phone",
            Side::Desktop => "desktop",
        })
    }
}

/// An artist or an album: its name, and its id on YouTube Music if it's known.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Named {
    pub name: String,
    pub id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Track {
    /// The YouTube video id.
    pub id: String,
    pub title: String,
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    /// Seconds.
    pub duration: Option<u32>,
    pub art: Option<String>,
    pub video: bool,
    pub explicit: bool,
    pub live: bool,
    pub episode: bool,
    /// Uploaded by the listener: only their own account can play it.
    pub upload: bool,
}

impl Track {
    /// Whether the other device can play it too: a file only one of them has, or a live station
    /// (which Aeri has no mark for, so it would take it for a song), stays where it is.
    pub fn travels(&self) -> bool {
        is_video_id(&self.id) && !self.live
    }
}

/// A cover's address, if it's one both applications load: on YouTube's own image hosts.
pub fn art(url: Option<String>) -> Option<String> {
    url.filter(|u| {
        let host = u.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or_default();
        u.len() <= 600
            // Players read a backslash as the end of the host.
            && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            && ["ytimg.com", "googleusercontent.com", "ggpht.com"]
                .iter()
                .any(|h| host.strip_suffix(h).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
    })
}

/// Why something asked for wasn't done. What plays goes on playing where it does.
#[derive(Clone, Debug, PartialEq)]
pub enum No {
    /// Another move is under way.
    Busy,
    NothingPlaying(Side),
    /// What plays there is a file or a live station: the other device can't play it.
    StaysThere(Side),
    NotPaired(Side),
    Offline(Side),
    /// It said why, in its own words.
    Refused(Side, String),
    /// It took the music, but it never came to be heard there.
    NotStarted(Side),
    /// It didn't answer in time.
    Silent(Side),
    /// Its protocol has nothing for this.
    Unsupported(Side),
}

impl No {
    /// For programs: the same in every version.
    pub fn code(&self) -> &'static str {
        match self {
            No::Busy => "busy",
            No::NothingPlaying(_) => "nothing-playing",
            No::StaysThere(_) => "stays-there",
            No::NotPaired(_) => "not-paired",
            No::Offline(_) => "offline",
            No::Refused(..) => "refused",
            No::NotStarted(_) => "not-started",
            No::Silent(_) => "silent",
            No::Unsupported(_) => "unsupported",
        }
    }
}

impl std::error::Error for No {}

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            No::Busy => write!(f, "the music is already being moved"),
            No::NothingPlaying(s) => write!(f, "nothing is playing on the {s}"),
            No::StaysThere(s) => write!(f, "what is playing is a file or a live station that only the {s} can play"),
            No::NotPaired(Side::Phone) => write!(f, "no phone is paired. Run `prismbridge pair phone`"),
            No::NotPaired(Side::Desktop) => write!(f, "Aeri isn't paired. Run `prismbridge pair aeri`"),
            No::Offline(Side::Phone) => {
                write!(f, "the phone can't be reached. Is Prism running there, with \"Available for handoff\" on, in the same network?")
            }
            No::Offline(Side::Desktop) => write!(f, "Aeri can't be reached. Is it open, with Aeri Link on?"),
            No::Refused(s, why) if why.is_empty() => write!(f, "the {s} refused"),
            No::Refused(s, why) => write!(f, "the {s} says: {why}"),
            No::NotStarted(s) => write!(f, "the music didn't start on the {s}, so it stays where it was"),
            No::Silent(s) => write!(f, "the {s} didn't answer in time"),
            No::Unsupported(s) => write!(f, "the {s} offers no way to do that from here"),
        }
    }
}

/// Whether both applications can find this by itself: files on either device have other ids.
pub fn is_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// A queue on its way from one device to the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queue {
    /// In the order they play.
    pub tracks: Vec<Track>,
    /// The one playing.
    pub index: usize,
    pub pos_ms: u64,
    pub playing: bool,
    pub repeat: Repeat,
    /// Shuffled: the order to go back to, as places in `tracks`.
    pub original: Option<Vec<usize>>,
    /// What it's played from.
    pub title: Option<String>,
}

impl Queue {
    /// Only what the other device can play, at most `before` songs before the current one and
    /// `after` behind it. `None`: the song playing can't go, and nothing is put in its place.
    pub fn portable(self, before: usize, after: usize) -> Option<Self> {
        if !self.current().is_some_and(Track::travels) {
            return None;
        }
        let (first, last) = (self.index.saturating_sub(before), self.index.saturating_add(after));
        // Where each song ends up, for the order to go back to.
        let mut place = vec![None; self.tracks.len()];
        let mut tracks = Vec::with_capacity(self.tracks.len().min(before + after + 1));
        for (i, t) in self.tracks.into_iter().enumerate() {
            if (first..=last).contains(&i) && t.travels() {
                place[i] = Some(tracks.len());
                tracks.push(t);
            }
        }
        let index = place[self.index]?;
        let original = self
            .original
            .map(|o| o.into_iter().filter_map(|i| place.get(i).copied().flatten()).collect::<Vec<_>>())
            .filter(|o| is_order(o, tracks.len()));
        Some(Self { tracks, index, original, pos_ms: self.pos_ms.min(MAX_MS), ..self })
    }

    pub fn current(&self) -> Option<&Track> {
        self.tracks.get(self.index)
    }
}

/// Whether `order` names each of `len` places exactly once.
pub fn is_order(order: &[usize], len: usize) -> bool {
    let mut seen = vec![false; len];
    order.len() == len && order.iter().all(|&i| i < len && !std::mem::replace(&mut seen[i], true))
}

/// The other way round: where in `order` each place is.
pub fn inverse(order: &[usize]) -> Vec<usize> {
    let mut out = vec![0; order.len()];
    for (at, &i) in order.iter().enumerate() {
        out[i] = at;
    }
    out
}

/// What a device plays, as it said at `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub track: Option<Track>,
    /// The song's place in the device's whole queue, and how many songs that has.
    pub index: usize,
    pub count: usize,
    pub playing: bool,
    pub loading: bool,
    pub pos_ms: u64,
    /// 0: not known.
    pub dur_ms: u64,
    pub at: Instant,
    pub repeat: Repeat,
    pub shuffle: bool,
    /// 0 to 1. `None`: it can't be told or set.
    pub volume: Option<f32>,
    pub speed: f64,
    pub liked: bool,
    pub disliked: bool,
    /// Another number whenever the queue is another.
    pub queue: u64,
}

impl Player {
    pub fn nothing(at: Instant) -> Self {
        Self {
            track: None,
            index: 0,
            count: 0,
            playing: false,
            loading: false,
            pos_ms: 0,
            dur_ms: 0,
            at,
            repeat: Repeat::Off,
            shuffle: false,
            volume: None,
            speed: 1.0,
            liked: false,
            disliked: false,
            queue: 0,
        }
    }

    /// Where the song is by `now`, counted on from what was last said.
    pub fn pos_at(&self, now: Instant) -> u64 {
        let on = if self.playing && !self.loading {
            now.saturating_duration_since(self.at).mul_f64(self.speed.clamp(0.0, 4.0))
        } else {
            Duration::ZERO
        };
        let pos = self.pos_ms.saturating_add(on.as_millis() as u64);
        if self.dur_ms == 0 { pos } else { pos.min(self.dur_ms) }
    }

    /// Whether this is `then` with nothing but time gone by.
    pub fn is_still(&self, then: &Self) -> bool {
        const DRIFT_MS: u64 = 1500;
        self.pos_ms.abs_diff(then.pos_at(self.at)) < DRIFT_MS && *self == Self { pos_ms: self.pos_ms, at: self.at, ..then.clone() }
    }
}

/// What one device, or the command line, asks of the other.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek(u64),
    SeekBy(i64),
    /// 0 to 1.
    Volume(f32),
    VolumeBy(f32),
    Repeat(Repeat),
    Shuffle,
    Like(bool),
    Dislike(bool),
    /// Only while the song `id` is at `index`, as for the next two.
    Jump {
        index: usize,
        id: String,
    },
    Remove {
        index: usize,
        id: String,
    },
    /// So it ends up at `to`.
    Move {
        from: usize,
        to: usize,
        id: String,
    },
    Add {
        tracks: Vec<Track>,
        next: bool,
    },
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn song(n: usize) -> Track {
        Track { id: format!("{n:011}"), ..Default::default() }
    }

    fn file() -> Track {
        Track { id: "local:7".into(), ..Default::default() }
    }

    #[tokio::test(start_paused = true)]
    async fn the_position_is_counted_on_while_it_plays() {
        let at = Instant::now();
        let p = Player { playing: true, pos_ms: 1000, dur_ms: 5000, ..Player::nothing(at) };
        assert_eq!(p.pos_at(at + Duration::from_secs(2)), 3000);
        assert_eq!(p.pos_at(at + Duration::from_secs(9)), 5000, "never past the end");
        assert_eq!(Player { playing: false, ..p.clone() }.pos_at(at + Duration::from_secs(2)), 1000);
        assert_eq!(Player { loading: true, ..p.clone() }.pos_at(at + Duration::from_secs(2)), 1000);
        assert_eq!(Player { speed: 2.0, ..p }.pos_at(at + Duration::from_secs(1)), 3000);
    }

    #[tokio::test(start_paused = true)]
    async fn time_going_by_is_no_news() {
        let at = Instant::now();
        let p = Player { playing: true, pos_ms: 1000, ..Player::nothing(at) };
        let later = Player { pos_ms: 6200, at: at + Duration::from_secs(5), ..p.clone() };
        assert!(later.is_still(&p));
        assert!(!Player { pos_ms: 60_000, ..later.clone() }.is_still(&p), "a seek is");
        assert!(!Player { playing: false, ..later }.is_still(&p), "so is a pause");
    }

    #[test]
    fn a_file_playing_isnt_swapped_for_another_song() {
        let q = Queue { tracks: vec![song(1), file(), song(2)], index: 1, ..Default::default() };
        assert_eq!(q.portable(50, 500), None);
        assert_eq!(Queue::default().portable(50, 500), None);
    }

    #[test]
    fn a_live_station_isnt_taken_for_a_song() {
        let q = Queue { tracks: vec![Track { live: true, ..song(1) }], ..Default::default() };
        assert_eq!(q.portable(50, 500), None);
    }

    #[test]
    fn covers_come_only_from_youtube() {
        for ok in ["https://i.ytimg.com/vi/x/hq.jpg", "https://lh3.googleusercontent.com/a=w544", "https://yt3.ggpht.com/x"] {
            assert_eq!(art(Some(ok.into())).as_deref(), Some(ok));
        }
        for no in [
            "http://i.ytimg.com/x",
            "https://evil.example/i.ytimg.com",
            "https://evilytimg.com/x",
            "https://i.ytimg.com@evil.example/",
            r"https://evil.example\.ytimg.com/x",
            "file:///etc/passwd",
        ] {
            assert_eq!(art(Some(no.into())), None, "{no}");
        }
    }

    #[test]
    fn files_stay_behind_and_the_song_playing_doesnt_change() {
        let q = Queue { tracks: vec![file(), song(1), file(), song(2)], index: 3, original: Some(vec![3, 2, 1, 0]), ..Default::default() };
        let p = q.portable(50, 500).unwrap();
        assert_eq!((p.tracks.len(), p.index, p.original), (2, 1, Some(vec![1, 0])));
    }

    proptest! {
        #[test]
        fn what_goes_across_keeps_its_order(kinds in prop::collection::vec(any::<bool>(), 1..200), index in any::<prop::sample::Index>(), before in 0usize..60, after in 0usize..60, seed in any::<u64>()) {
            let tracks: Vec<Track> = kinds.iter().enumerate().map(|(i, yt)| if *yt { song(i) } else { file() }).collect();
            let index = index.index(tracks.len());
            let mut original: Vec<usize> = (0..tracks.len()).collect();
            original.sort_by_key(|i| (*i as u64).wrapping_mul(seed | 1));
            let q = Queue { tracks: tracks.clone(), index, pos_ms: seed, original: Some(original.clone()), ..Default::default() };
            match q.portable(before, after) {
                None => prop_assert!(!kinds[index]),
                Some(p) => {
                    prop_assert_eq!(p.current(), tracks.get(index));
                    prop_assert!(p.index <= before && p.tracks.len() - p.index - 1 <= after);
                    prop_assert!(p.pos_ms <= MAX_MS);
                    // As they were, with some left out: the ids go up.
                    prop_assert!(p.tracks.windows(2).all(|w| w[0].id < w[1].id));
                    let back = p.original.unwrap();
                    prop_assert!(is_order(&back, p.tracks.len()));
                    let ids: Vec<&str> = back.iter().map(|i| p.tracks[*i].id.as_str()).collect();
                    let kept: Vec<&str> = original.iter().map(|i| tracks[*i].id.as_str()).filter(|id| p.tracks.iter().any(|t| t.id == *id)).collect();
                    prop_assert_eq!(ids, kept);
                }
            }
        }

        #[test]
        fn an_order_and_its_inverse_undo_each_other(len in 0usize..100, seed in any::<u64>()) {
            let mut order: Vec<usize> = (0..len).collect();
            order.sort_by_key(|i| (*i as u64).wrapping_mul(seed | 1));
            prop_assert!(is_order(&order, len));
            prop_assert_eq!(inverse(&inverse(&order)), order);
        }
    }
}
