//! The cryptography of Aeri Link, phone side: SRP-6a pairing, session keys and sealed blocks.
//!
//! The primitives come from maintained crates. What is spelled out here is only how Aeri combines
//! them (`src/aerilink.rs`, `src/airplay/pair.rs` in Aeri; `LinkCrypto.kt` in aeri-mobile), and the
//! tests hold it to the numbers both of those apps test against.

use std::sync::LazyLock;

use chacha20poly1305::ChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use num_bigint::BigUint;
use sha2::{Digest, Sha512};

use crate::util::same;

const USER: &[u8] = b"aeri-link";
/// Length of the group's prime, and so of a padded public number.
pub const PUBLIC: usize = 384;
pub const BLOCK: usize = 1024;
pub const TAG: usize = 16;

/// RFC 5054's 3072-bit group, generator 5.
const N_HEX: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DD",
    "EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F",
    "83655D23DCA3AD961C62F356208552BB9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B",
    "E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF6955817183995497CEA956AE515D2261898FA0510",
    "15728E5A8AAAC42DAD33170D04507A33A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7",
    "ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864D87602733EC86A64521F2B18177B200C",
    "BBE117577A615D6C770988C0BAD946E208E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF",
);

static N: LazyLock<BigUint> = LazyLock::new(|| BigUint::parse_bytes(N_HEX.as_bytes(), 16).expect("a valid prime"));

fn g() -> BigUint {
    BigUint::from(5u32)
}

fn h(parts: &[&[u8]]) -> Vec<u8> {
    let mut d = Sha512::new();
    parts.iter().for_each(|p| d.update(p));
    d.finalize().to_vec()
}

fn number(bytes: &[u8]) -> BigUint {
    BigUint::from_bytes_be(bytes)
}

fn pad(n: &BigUint) -> Vec<u8> {
    let b = n.to_bytes_be();
    let mut out = vec![0; PUBLIC.saturating_sub(b.len())];
    out.extend_from_slice(&b);
    out
}

fn derive(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    hkdf::Hkdf::<Sha512>::new(Some(salt), ikm).expand(info, &mut out).expect("32 bytes is a valid length");
    out
}

/// The phone's half of a pairing: SRP-6a's server side, the code on Aeri's screen its password.
pub struct PairServer {
    b: BigUint,
    v: BigUint,
    pub salt: [u8; 16],
    pub public: Vec<u8>,
}

/// The computer has the code too: what proves the same to it, and the key both now share.
pub struct Proven {
    pub m2: Vec<u8>,
    pub key: Vec<u8>,
}

impl PairServer {
    pub fn new(code: &str, salt: [u8; 16], secret: [u8; 32]) -> Self {
        let k = number(&h(&[&N.to_bytes_be(), &pad(&g())]));
        let x = number(&h(&[&salt, &h(&[USER, b":", code.as_bytes()])]));
        let v = g().modpow(&x, &N);
        let b = number(&secret);
        let public = ((k * &v + g().modpow(&b, &N)) % &*N).to_bytes_be();
        Self { b, v, salt, public }
    }

    /// `None`: another code was typed, or a number that would give the key away.
    pub fn prove(&self, a_pub: &[u8], m1: &[u8]) -> Option<Proven> {
        let a = number(a_pub);
        if a_pub.len() > PUBLIC || &a % &*N == BigUint::ZERO {
            return None;
        }
        let u = number(&h(&[&pad(&a), &pad(&number(&self.public))]));
        if u == BigUint::ZERO {
            return None;
        }
        let s = (&a * self.v.modpow(&u, &N)).modpow(&self.b, &N);
        let key = h(&[&s.to_bytes_be()]);
        let (hn, hg) = (h(&[&N.to_bytes_be()]), h(&[&g().to_bytes_be()]));
        let both: Vec<u8> = hn.iter().zip(&hg).map(|(a, b)| a ^ b).collect();
        let a = a.to_bytes_be();
        let expected = h(&[&both, &h(&[USER]), &self.salt, &a, &self.public, &key]);
        same(&expected, m1).then(|| Proven { m2: h(&[&a, m1, &key]), key })
    }
}

/// What both keep of a pairing.
pub fn pair_key(srp_key: &[u8], phone: &str, desktop: &str) -> [u8; 32] {
    derive(srp_key, format!("{phone}{desktop}").as_bytes(), b"aeri-link pair")
}

/// One side of a session's one-time Diffie-Hellman exchange.
pub struct OneTime {
    r: BigUint,
    pub public: Vec<u8>,
}

impl OneTime {
    pub fn new(secret: [u8; 32]) -> Self {
        let r = number(&secret);
        Self { public: pad(&g().modpow(&r, &N)), r }
    }

    /// `None` for a number that would settle the outcome whatever ours is.
    pub fn agree(&self, theirs: &[u8]) -> Option<Vec<u8>> {
        let (e, one) = (number(theirs) % &*N, BigUint::from(1u32));
        if theirs.len() != PUBLIC || e == BigUint::ZERO || e == one || e == &*N - &one {
            return None;
        }
        Some(pad(&e.modpow(&self.r, &N)))
    }
}

/// A side's random number and its half of the exchange.
pub struct Start<'a> {
    pub nonce: &'a [u8],
    pub public: &'a [u8],
}

/// The keys of a session: phone to desktop, desktop to phone.
pub fn session_keys(pair_key: &[u8], dh: &[u8], phone: &Start, desktop: &Start) -> ([u8; 32], [u8; 32]) {
    let ikm = [pair_key, dh].concat();
    let salt = [phone.nonce, desktop.nonce].concat();
    let key = |way: &[u8]| derive(&ikm, &salt, &[way, phone.public, desktop.public].concat());
    (key(b"aeri-link p2d"), key(b"aeri-link d2p"))
}

/// One way of the sealed stream: blocks of up to 1024 bytes, each its length (little-endian,
/// authenticated), ciphertext and tag. The nonce counts blocks.
pub struct Sealer {
    cipher: ChaCha20Poly1305,
    count: u64,
}

impl Sealer {
    pub fn new(key: [u8; 32]) -> Self {
        Self { cipher: ChaCha20Poly1305::new(&key.into()), count: 0 }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut out = [0; 12];
        out[4..].copy_from_slice(&self.count.to_le_bytes());
        self.count += 1;
        out
    }

    pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(plain.len() + plain.len().div_ceil(BLOCK) * (2 + TAG));
        for msg in plain.chunks(BLOCK) {
            let aad = (msg.len() as u16).to_le_bytes();
            let nonce = self.nonce();
            out.extend_from_slice(&aad);
            out.extend_from_slice(&self.cipher.encrypt(&nonce.into(), Payload { msg, aad: &aad }).expect("a block is never too long"));
        }
        out
    }

    /// Opens one block given its two length bytes and what followed them.
    pub fn open(&mut self, aad: [u8; 2], sealed: &[u8]) -> Option<Vec<u8>> {
        let nonce = self.nonce();
        self.cipher.decrypt(&nonce.into(), Payload { msg: sealed, aad: &aad }).ok()
    }
}

#[cfg(test)]
mod tests {
    use sha2::Sha256;

    use super::*;
    use crate::util::{hex, unhex};

    // The numbers aeri (`src/aerilink/tests.rs`) and aeri-mobile (`LinkCryptoTest.kt`) both test with.
    const PHONE: &str = "0011223344556677";
    const DESKTOP: &str = "8899aabbccddeeff";
    const PAIR_KEY: &str = "65fb1893de20b7f1cbc3d4d89b2bcd0f734ff969eea0aeebba23d8f51037062f";

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    /// The desktop's public number and proof, as Aeri's `srp_client` works them out.
    fn desktop(server: &PairServer, secret: [u8; 32], code: &str) -> (Vec<u8>, Vec<u8>) {
        let a = number(&secret);
        let a_pub = g().modpow(&a, &N);
        let b = number(&server.public);
        let k = number(&h(&[&N.to_bytes_be(), &pad(&g())]));
        let u = number(&h(&[&pad(&a_pub), &pad(&b)]));
        let x = number(&h(&[&server.salt, &h(&[USER, b":", code.as_bytes()])]));
        let base = (&b + &*N - (k * g().modpow(&x, &N)) % &*N) % &*N;
        let key = h(&[&base.modpow(&(a + u * x), &N).to_bytes_be()]);
        let both: Vec<u8> = h(&[&N.to_bytes_be()]).iter().zip(&h(&[&[5]])).map(|(a, b)| a ^ b).collect();
        let a_pub = a_pub.to_bytes_be();
        let m1 = h(&[&both, &h(&[USER]), &server.salt, &a_pub, &server.public, &key]);
        (a_pub, m1)
    }

    #[test]
    fn a_pairing_comes_to_the_shared_numbers() {
        let salt = std::array::from_fn(|i| i as u8);
        let server = PairServer::new("123456", salt, [0x22; 32]);
        assert_eq!(sha(&server.public), "40ac0da8f0a28cc6a3e360fee68f75a55b4ae8fdcf01531c54b3888850edd78d");
        let (a, m1) = desktop(&server, [0x11; 32], "123456");
        assert_eq!(sha(&a), "554d1db9c9d367c73c139993a6aec6bc5f4d7ab233f954bb85067f7fdee8c4b2");
        assert_eq!(hex(&m1[..32]), "eb4f4e5fee9e7a138610df6520672548a5aee37c293923397d6298ffff5a84a6");
        let proven = server.prove(&a, &m1).unwrap();
        assert_eq!(hex(&proven.key[..32]), "7b645c2a1bcbd67265c3f6139c197d7b621092d6b1302047627694d41b6aa64a");
        assert_eq!(hex(&proven.m2[..32]), "77daea6c7a090b32481bdf7a02be37b29d5b0c8419efdff2164d10558c10863b");
        assert_eq!(hex(&pair_key(&proven.key, PHONE, DESKTOP)), PAIR_KEY);
    }

    #[test]
    fn another_code_or_a_number_that_gives_the_key_away_proves_nothing() {
        let server = PairServer::new("123456", [1; 16], [2; 32]);
        let (a, m1) = desktop(&server, [3; 32], "654321");
        assert!(server.prove(&a, &m1).is_none());
        assert!(server.prove(&N.to_bytes_be(), &m1).is_none());
        assert!(server.prove(&[], &m1).is_none());
        assert!(server.prove(&[1; 385], &m1).is_none());
    }

    #[test]
    fn a_session_comes_to_the_shared_numbers() {
        let (mine, theirs) = (OneTime::new([0x55; 32]), OneTime::new([0x66; 32]));
        assert_eq!(sha(&mine.public), "c7ac69fd376724c8b5be30200a591214821fcf205b32f11efd219a6b8fad658a");
        assert_eq!(sha(&theirs.public), "8fb0520db914542a1febb9e0b2d93efdd4e96777d7b90260d71cc71bb730c291");
        let dh = mine.agree(&theirs.public).unwrap();
        assert_eq!(sha(&dh), "547672820450b3ece94457880bf94eba3e984af5956a06e582516eaa278666b1");
        assert_eq!(dh, theirs.agree(&mine.public).unwrap());
        let key = unhex(PAIR_KEY).unwrap();
        let (p2d, d2p) = session_keys(
            &key,
            &dh,
            &Start { nonce: &[0x33; 32], public: &mine.public },
            &Start { nonce: &[0x44; 32], public: &theirs.public },
        );
        assert_eq!(hex(&p2d), "2de1e1b60143289d2b32426a06a19f834a2a29271eed2560490cb06cc1040583");
        assert_eq!(hex(&d2p), "fcc4c927693e988b5784fdb5a16281f3ea983d2dfc995af7bead11fbd012732b");

        let ping = [&12u32.to_be_bytes()[..], br#"{"t":"ping"}"#].concat();
        let mut out = Sealer::new(p2d);
        assert_eq!(hex(&out.seal(&ping)), "100003e0afdc1310cbc3d601a372c994e6887ce6a49cf6ec0c7311d306b930a90e15");
        assert_eq!(hex(&Sealer::new(d2p).seal(&ping)), "1000822af3d1730b69232d3143d1b8f49dc0bab9a7486d660211ac9debe74c785730");
        // Two blocks, so the count goes on.
        let text = format!(r#"{{"t":"x","p":"{}"}}"#, "a".repeat(1500));
        let long = out.seal(&[&(text.len() as u32).to_be_bytes()[..], text.as_bytes()].concat());
        assert_eq!(long.len(), 1556);
        assert_eq!(sha(&long), "476da677b2fb402ba5924d5ceb404b7945e14813cae7336a5f831dd2f8a10026");
    }

    #[test]
    fn a_half_that_settles_the_outcome_is_refused() {
        let mine = OneTime::new([7; 32]);
        for bad in [BigUint::ZERO, BigUint::from(1u32), &*N - BigUint::from(1u32), N.clone()] {
            assert!(mine.agree(&pad(&bad)).is_none());
        }
        assert!(mine.agree(&[9; 383]).is_none());
    }

    #[test]
    fn a_block_opens_once_and_in_order() {
        let (mut ours, mut theirs) = (Sealer::new([5; 32]), Sealer::new([5; 32]));
        let (one, two) = (ours.seal(b"one"), ours.seal(b"two"));
        let head = |b: &[u8]| [b[0], b[1]];
        assert_eq!(theirs.open(head(&one), &one[2..]).unwrap(), b"one");
        assert!(theirs.open(head(&one), &one[2..]).is_none(), "played again");
        let mut theirs = Sealer::new([5; 32]);
        assert!(theirs.open(head(&two), &two[2..]).is_none(), "out of order");
    }
}
