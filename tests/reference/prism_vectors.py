#!/usr/bin/env python3
# Independent reference for Prism's link, written from HandoffPeer.kt, LinkCrypto.kt and SyncWire.kt with Python's
# standard hmac/hashlib and the `cryptography` package. Prints values for the Rust tests.
import hmac, hashlib
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
def mac(k, d): return hmac.new(k, d, hashlib.sha256).digest()
def hkdf(ikm, salt, info, n):
    prk = mac(salt or bytes(32), ikm); out = t = b''; i = 1
    while len(out) < n: t = mac(prk, t + info + bytes([i])); out += t; i += 1
    return out[:n]
a = X25519PrivateKey.from_private_bytes(bytes([0x11])*32); b = X25519PrivateKey.from_private_bytes(bytes([0x22])*32)
raw = lambda k: k.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
A, B = raw(a), raw(b); shared = a.exchange(X25519PublicKey.from_public_bytes(B))
cn, rn = bytes(range(16)), bytes(range(16, 32))
t = f"v2|caller-id|receiver-id|{A.hex()}|{B.hex()}|{cn.hex()}|{rn.hex()}|00|k:computer,phone".encode()
P = hkdf(shared, b"prism-pair", b"prism-pair|" + t, 32)
S = hkdf(shared, P, b"prism-session|" + t, 64)
print("caller_pub", A.hex()); print("receiver_pub", B.hex()); print("shared", shared.hex()); print("pair_key", P.hex())
print("c2r", S[:32].hex()); print("r2c", S[32:].hex())
print("proof_c", mac(P, b"prism-auth|c|" + t).hex()); print("proof_s", mac(P, b"prism-auth|s|" + t).hex())
print("commit_c_bit1", mac(bytes([0x33])*16, b"c|" + A + B + b"\x01").hex())
for n in (0, 1): print(f"sealed{n}", AESGCM(S[:32]).encrypt(bytes(4) + n.to_bytes(8, "big"), b'{"t":"ok"}', None).hex())
st = f"prism-sync|v1|caller-id|receiver-id|computer|phone|{A.hex()}|{B.hex()}|{cn.hex()}|{rn.hex()}".encode()
SS = hkdf(shared, P, b"prism-session|" + st, 64)
print("sync_proof_c", mac(P, b"prism-auth|c|" + st).hex()); print("sync_c2r", SS[:32].hex())
print("tag", mac(P, b"prism-sync-tag|computer|" + b"00112233445566778899aabbccddeeff").hex()[:12])
