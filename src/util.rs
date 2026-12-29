//! Small helpers shared by both protocol adapters.

use std::net::SocketAddr;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio::task::JoinSet;

pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    // The kernel's generator only fails on systems this program can't run on anyway.
    getrandom::fill(&mut out).expect("the system has no random number generator");
    out
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

pub fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    STANDARD.decode(s).ok()
}

/// Compares two secrets in a time that doesn't depend on where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && std::hint::black_box(a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y))) == 0
}

/// Text from another device, fit for a terminal or a log: no control or direction characters.
pub fn shown(s: &str, most: usize) -> String {
    let turns = |c: char| matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    s.chars().filter(|&c| !c.is_control() && !turns(c)).take(most).collect::<String>().trim().to_owned()
}

/// Tries `at` in turn until one gets through. The next has its turn once the one before failed or
/// takes longer than usual, as what answers at an address may be somebody else, keeping still.
pub async fn first_of<T: 'static, E: 'static, F>(at: &[SocketAddr], attempt: impl Fn(SocketAddr) -> F) -> Result<T, Vec<E>>
where
    F: Future<Output = Result<T, E>> + 'static,
{
    let (mut left, mut tries, mut failed) = (at.iter(), JoinSet::new(), Vec::new());
    loop {
        if let Some(a) = left.next() {
            tries.spawn_local(attempt(*a));
        }
        tokio::select! {
            done = tries.join_next() => match done {
                Some(Ok(Ok(through))) => return Ok(through),
                Some(Ok(Err(e))) => failed.push(e),
                Some(Err(_)) => {}
                None => return Err(failed),
            },
            () = tokio::time::sleep(Duration::from_secs(1)), if left.len() > 0 => {}
        }
    }
}

pub fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Does `f` when dropped, so also when a task is given up on half-way.
pub fn defer<F: FnMut()>(f: F) -> impl Drop {
    struct Defer<F: FnMut()>(F);
    impl<F: FnMut()> Drop for Defer<F> {
        fn drop(&mut self) {
            self.0();
        }
    }
    Defer(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips_and_refuses_junk() {
        assert_eq!(unhex(&hex(&[0, 15, 255])).unwrap(), [0, 15, 255]);
        assert!(unhex("abc").is_none() && unhex("zz").is_none() && unhex("+1").is_none() && unhex("é").is_none());
    }

    #[test]
    fn secrets_compare_whole() {
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
    }

    #[tokio::test(start_paused = true)]
    async fn who_keeps_still_is_passed_over() {
        let at = [1, 2, 3].map(|n| SocketAddr::from(([192, 168, 1, n], 1)));
        let real = async |real: Option<SocketAddr>| {
            let attempt = move |a| async move {
                match real {
                    Some(r) if a == r => Ok(a),
                    // The first says nothing for long, and whoever is after it hangs up.
                    _ if a == at[0] => {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        Err(a)
                    }
                    _ => Err(a),
                }
            };
            tokio::task::LocalSet::new().run_until(first_of(&at, attempt)).await
        };
        let began = tokio::time::Instant::now();
        for a in at {
            assert_eq!(real(Some(a)).await, Ok(a));
        }
        assert!(began.elapsed() < Duration::from_secs(5));
        assert_eq!(real(None).await, Err(vec![at[1], at[2], at[0]]));
    }

    #[test]
    fn names_lose_what_could_disturb_a_terminal() {
        assert_eq!(shown(" a\u{1b}[31m\u{202e}b\n ", 40), "a[31mb");
        assert_eq!(shown("abcdef", 3), "abc");
    }
}
