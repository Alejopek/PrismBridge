//! Small helpers shared by both protocol adapters.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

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

    #[test]
    fn names_lose_what_could_disturb_a_terminal() {
        assert_eq!(shown(" a\u{1b}[31m\u{202e}b\n ", 40), "a[31mb");
        assert_eq!(shown("abcdef", 3), "abc");
    }
}
