//! The cryptography of Prism's links: proofs of a pairing, the code's rounds, session keys and
//! sealed messages.
//!
//! As with Aeri's, the primitives come from maintained crates and only their combination is here
//! (`LinkCrypto.kt`, `HandoffPeer.kt`, `SyncWire.kt` in Prism). The tests compare it with
//! RFC 7748's numbers and with a separate implementation written from the same sources.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use x25519_dalek::{X25519_BASEPOINT_BYTES, x25519};

use crate::util::{hex, random, same};

pub type Key = [u8; 32];

pub fn mac(key: &[u8], parts: &[&[u8]]) -> Key {
    let mut m = <Hmac<Sha256> as hmac::digest::KeyInit>::new_from_slice(key).expect("any length is a key");
    parts.iter().for_each(|p| m.update(p));
    m.finalize().into_bytes().into()
}

fn derive<const N: usize>(ikm: &[u8], salt: &[u8], info: &[&[u8]]) -> [u8; N] {
    let mut out = [0; N];
    hkdf::Hkdf::<Sha256>::new(Some(salt), ikm).expand_multi_info(info, &mut out).expect("a valid length");
    out
}

/// A connection's own key pair, used once.
pub struct Half {
    secret: Key,
    pub public: Key,
}

impl Half {
    pub fn new(secret: Key) -> Self {
        Self { secret, public: x25519(secret, X25519_BASEPOINT_BYTES) }
    }

    /// `None` for a key that makes the secret all zeros, whatever this side's is.
    pub fn agree(&self, theirs: &Key) -> Option<Key> {
        Some(x25519(self.secret, *theirs)).filter(|s| !same(s, &[0; 32]))
    }
}

/// The key a pairing leaves on both sides. `said`: everything both hellos said.
pub fn pair_key(shared: &Key, said: &str) -> Key {
    derive(shared, b"prism-pair", &[b"prism-pair|", said.as_bytes()])
}

/// One connection's keys: from the caller to who answers, and back.
pub fn session_keys(shared: &Key, pair_key: &Key, said: &str) -> (Key, Key) {
    let both: [u8; 64] = derive(shared, pair_key, &[b"prism-session|", said.as_bytes()]);
    let (to, back) = both.split_at(32);
    (to.try_into().expect("half of 64"), back.try_into().expect("half of 64"))
}

#[derive(Clone, Copy, PartialEq)]
pub enum End {
    Caller,
    Answerer,
}

impl End {
    fn letter(self) -> &'static [u8] {
        match self {
            End::Caller => b"c",
            End::Answerer => b"s",
        }
    }
}

/// Proof of holding the pairing's key on this very connection.
pub fn proof(pair_key: &Key, end: End, said: &str) -> String {
    hex(&mac(pair_key, &[b"prism-auth|", end.letter(), b"|", said.as_bytes()]))
}

pub fn proves(theirs: &[u8], pair_key: &Key, end: End, said: &str) -> bool {
    same(theirs, proof(pair_key, end, said).as_bytes())
}

/// How many rounds, each for one bit of the code.
pub const ROUNDS: u32 = 20;

/// What one side commits to in a round before it shows `nonce`: its bit of the code, and both keys.
pub fn commitment(nonce: &[u8], end: End, own: &Key, other: &Key, code: u32, round: u32) -> String {
    hex(&mac(nonce, &[end.letter(), b"|", own, other, &[(code >> round & 1) as u8]]))
}

/// One direction of a connection: AES-GCM with each message's number as its nonce.
pub struct Seal {
    cipher: Aes256Gcm,
    count: u64,
}

impl Seal {
    pub fn new(key: &Key) -> Self {
        Self { cipher: Aes256Gcm::new(key.into()), count: 0 }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut out = [0; 12];
        out[4..].copy_from_slice(&self.count.to_be_bytes());
        self.count += 1;
        out
    }

    pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        let nonce = self.nonce();
        self.cipher.encrypt(&nonce.into(), plain).expect("a message is never too long")
    }

    pub fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        let nonce = self.nonce();
        self.cipher.decrypt(&nonce.into(), sealed).ok()
    }
}

/// Six digits, the first of them never 0.
pub fn new_code() -> u32 {
    // The remainder leans towards some codes by less than one in four thousand.
    100_000 + u32::from_be_bytes(random()) % 900_000
}

/// The marks a device leaves in its `_prismsync` announcement, one for each pairing. Only the other
/// end of a pairing can tell them from noise.
pub fn tag(pair_key: &Key, kind: &str, nonce: &str) -> String {
    hex(&mac(pair_key, &[b"prism-sync-tag|", kind.as_bytes(), b"|", nonce.as_bytes()]))[..TAG].to_owned()
}
pub const TAG: usize = 12;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::unhex;

    fn key(s: &str) -> Key {
        unhex(s).unwrap().try_into().unwrap()
    }

    // RFC 7748 §6.1, which is what Prism's own test holds its X25519 to (`LinkSecurityTest.kt`).
    #[test]
    fn keys_agree_as_in_the_rfc() {
        let alice = Half::new(key("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"));
        let bob = Half::new(key("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb"));
        assert_eq!(hex(&alice.public), "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
        let shared = "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742";
        assert_eq!(hex(&alice.agree(&bob.public).unwrap()), shared);
        assert_eq!(hex(&bob.agree(&alice.public).unwrap()), shared);
        assert!(alice.agree(&[0; 32]).is_none(), "a key that settles the outcome is refused");
    }

    // From tests/reference/prism_vectors.py, which shares no code with this file.
    #[test]
    fn a_connection_comes_to_the_reference_numbers() {
        let (a, b) = (Half::new([0x11; 32]), Half::new([0x22; 32]));
        let shared = a.agree(&b.public).unwrap();
        let hellos = |head: &str, tail: &str| {
            format!("{head}|{}|{}|000102030405060708090a0b0c0d0e0f|101112131415161718191a1b1c1d1e1f{tail}", hex(&a.public), hex(&b.public))
        };
        let said = hellos("v2|caller-id|receiver-id", "|00|k:computer,phone");
        let p = pair_key(&shared, &said);
        assert_eq!(hex(&p), "dd87a1636dbe06f8c0a133e7b34735a6fdbbd9f50c03189f8694173eaa117dfe");
        let (to, back) = session_keys(&shared, &p, &said);
        assert_eq!(hex(&to), "9f6d09de76e722c6a59f0b87ed3de57ed6c43d2320e66029b4b8c7f9e8807465");
        assert_eq!(hex(&back), "a9507cc7b006f3f1d928b5c35491e0e1ea8247624576507755e53ee3ea90f038");
        assert_eq!(proof(&p, End::Caller, &said), "621efdabeb650ac1e4404fcfeb1ef101897cc53c3022dcaa07a496a4a301f6ba");
        assert_eq!(proof(&p, End::Answerer, &said), "908e7b68ab48c21d5363d546ebbb80a695773c5b2ef311b8f9563ac86c9256c1");
        assert_eq!(
            commitment(&[0x33; 16], End::Caller, &a.public, &b.public, 0b100, 2),
            "f2fe91b3078a02e717d109ef0fae13c6f44d3c81f34025204793872a2649fd28"
        );
        let mut seal = Seal::new(&to);
        assert_eq!(hex(&seal.seal(br#"{"t":"ok"}"#)), "97694db49912f9dbf70a8c242a73134c5926728ee95d7024bcc0");
        assert_eq!(hex(&seal.seal(br#"{"t":"ok"}"#)), "3bf199793c94492f5f19805e10999266820e13b630eb2af00542");
        assert_eq!(tag(&p, "computer", "00112233445566778899aabbccddeeff"), "f6bed2b86aa3");

        let said = hellos("prism-sync|v1|caller-id|receiver-id|computer|phone", "");
        assert_eq!(proof(&p, End::Caller, &said), "3e45bfe5cc3c0c806c894ef903ec7814ebdb74bd472f39c7e3399369551b7b32");
        assert_eq!(hex(&session_keys(&shared, &p, &said).0), "9dda503c9707c269ba20b6aa580fd1b20b262d843d1a2fe1acc1802fa0a52c5f");
    }

    #[test]
    fn a_message_opens_once_in_order_and_whole() {
        let (mut out, mut one) = (Seal::new(&[7; 32]), Seal::new(&[7; 32]));
        let (first, second) = (out.seal(b"first"), out.seal(b"second"));
        assert_eq!(one.open(&first).unwrap(), b"first");
        assert!(one.open(&first).is_none(), "played again");
        let mut two = Seal::new(&[7; 32]);
        assert!(two.open(&second).is_none(), "one left out");
        let mut three = Seal::new(&[7; 32]);
        let mut bent = first;
        bent[2] ^= 1;
        assert!(three.open(&bent).is_none(), "altered");
    }

    #[test]
    fn codes_have_six_digits() {
        assert!((0..1000).all(|_| (100_000..1_000_000).contains(&new_code())));
    }
}
