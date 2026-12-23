"""Writes `account-v1.bin`, a sign-in sealed in the first format.

XChaCha20-Poly1305 is written out here from RFC 8439 and draft-irtf-cfrg-xchacha,
so the fixture does not depend on the crate it tests. The key is a dummy.

    python3 tests/fixtures/generate/account_v1.py
"""

import struct
from pathlib import Path

KEY = bytes([1]) * 32
NONCE = bytes(range(24))
CONTEXT = b"kisa account:ana@kisa.example"
TEXT = '{"kind":"password","password":"abcd-\\"efgh\\"-\\\\ijkl-mnöp"}'.encode()

MASK = 0xFFFFFFFF
CONSTANTS = struct.unpack("<4I", b"expand 32-byte k")
ROUND = [
    (0, 4, 8, 12), (1, 5, 9, 13), (2, 6, 10, 14), (3, 7, 11, 15),
    (0, 5, 10, 15), (1, 6, 11, 12), (2, 7, 8, 13), (3, 4, 9, 14),
]


def rounds(state):
    x = list(state)

    def step(a, b, d, turn):
        x[a] = (x[a] + x[b]) & MASK
        x[d] ^= x[a]
        x[d] = ((x[d] << turn) | (x[d] >> (32 - turn))) & MASK

    for _ in range(10):
        for a, b, c, d in ROUND:
            step(a, b, d, 16)
            step(c, d, b, 12)
            step(a, b, d, 8)
            step(c, d, b, 7)

    return x


def hchacha20(key, nonce):
    x = rounds((*CONSTANTS, *struct.unpack("<8I", key), *struct.unpack("<4I", nonce)))
    return struct.pack("<8I", *x[:4], *x[12:])


def block(key, counter, nonce):
    state = (*CONSTANTS, *struct.unpack("<8I", key), counter, *struct.unpack("<3I", nonce))
    return struct.pack("<16I", *((a + b) & MASK for a, b in zip(state, rounds(state))))


def poly1305(key, message):
    r = int.from_bytes(key[:16], "little") & 0x0FFFFFFC0FFFFFFC0FFFFFFC0FFFFFFF
    total = 0

    for start in range(0, len(message), 16):
        total += int.from_bytes(message[start:start + 16] + b"\x01", "little")
        total = total * r % ((1 << 130) - 5)

    return ((total + int.from_bytes(key[16:], "little")) % (1 << 128)).to_bytes(16, "little")


def padded(data):
    return data + bytes(-len(data) % 16)


key = hchacha20(KEY, NONCE[:16])
nonce = bytes(4) + NONCE[16:]
stream = b"".join(block(key, 1 + n, nonce) for n in range(len(TEXT) // 64 + 1))
ciphertext = bytes(a ^ b for a, b in zip(TEXT, stream))
lengths = struct.pack("<QQ", len(CONTEXT), len(ciphertext))
tag = poly1305(block(key, 0, nonce)[:32], padded(CONTEXT) + padded(ciphertext) + lengths)

(Path(__file__).parent.parent / "account-v1.bin").write_bytes(b"KISA1" + NONCE + ciphertext + tag)
