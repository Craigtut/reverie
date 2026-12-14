"""Recompute the published synthetic wire examples with Python's standard library."""

import hashlib
import hmac
import struct
from pathlib import Path

WIRE = Path(__file__).resolve().parents[2] / "docs/technical/runtime/device-links-wire.md"


def digest(data):
    return hashlib.sha256(data).digest()


def mac(key, data):
    return hmac.digest(key, data, "sha256")


def s8(data):
    return struct.pack(">B", len(data)) + data


def s16(data):
    return struct.pack(">H", len(data)) + data


def sequence(start, length=32):
    return bytes(range(start, start + length))


def number(exporter, transcript):
    for counter in range(16):
        block = mac(exporter, b"compare" + transcript + struct.pack(">I", counter))
        value = int.from_bytes(block[:4], "big")
        if value < 4_294_000_000:
            return f"{value % 1_000_000:06d}"
    raise ValueError("comparison exhausted")


def examples():
    kd = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
    ka = bytes.fromhex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
    attempt, grant, secret = (sequence(i, 16) for i in (0, 16, 32))
    d, a = sequence(0), sequence(32)
    bd = b"\x01" + s8(b"Camera") + s16(bytes([0, 1]))
    ba = b"\x02" + s8(b"Receiver") + s16(bytes([2]))
    shared = dict(Kd=kd, Ka=ka, attempt=attempt, secret=secret, G=grant, d=d, a=a, Bd=bd, Ba=ba)

    def freshness(alpn, identifier, exporter):
        context = digest(b"device-link/1" + s8(alpn) + kd + ka + identifier + d + a)
        return {
            "E": exporter,
            "C": context,
            "connection": mac(exporter, b"connection" + context)[:16],
            "03": b"\x03" + mac(exporter, b"fresh/d" + context),
            "04": b"\x04" + mac(exporter, b"fresh/a" + context),
        }

    protocol = b"example/dev/2/pair"
    e = sequence(64)
    pair = freshness(protocol, attempt, e)
    c = pair["C"]
    pair["invitation"] = (
        b"DL\x02" + s8(protocol) + ka + attempt + secret
        + struct.pack(">Q6BH", 1_799_999_880 + 120, 1, 4, 192, 168, 1, 2, 54682)
    )
    u = digest(b"enrollment/2" + c + pair["connection"] + b"\x01" + bd + ba)
    nd, na = sequence(160), sequence(192)
    t = digest(b"pair/2" + u + nd + na)
    pair.update({
        "U": u,
        "05": b"\x05" + bd + mac(secret, b"invitation/2" + e + c + bd),
        "06": b"\x06" + ba + mac(e, b"host/2" + u),
        "Nd": nd,
        "Na": na,
        "20": b"\x20" + mac(nd, b"commit/2/d" + u),
        "21": b"\x21" + mac(na, b"commit/2/a" + u),
        "22": b"\x22" + nd,
        "23": b"\x23" + na,
        "T": t,
        "number_block(0)": mac(e, b"compare" + t + bytes(4)),
        "number": number(e, t),
        "07/d": b"\x07" + mac(e, b"approve/d" + t),
        "07/a": b"\x07" + mac(e, b"approve/a" + t),
    })
    for tag, label in enumerate([b"pending", b"stored", b"commit", b"receipt", b"saved"], 8):
        pair[f"{tag:02x}"] = bytes([tag]) + grant + t + mac(e, label + grant + t)

    e = sequence(96)
    link = freshness(b"example/dev/1/link", grant, e)
    prefaces = digest(s16(b"cam") + s16(b"rx"))
    admission = digest(b"link" + link["C"] + link["connection"] + prefaces)
    receive = sequence(128)
    link.update({
        "Fd": "cam",
        "Fa": "rx",
        "L": admission,
        "11/d": b"\x11" + mac(e, b"accept/d" + admission),
        "11/a": b"\x11" + mac(e, b"accept/a" + admission),
        "12/d": bytes([0x12]) + bytes(range(0x60, 0x80)),
        "14/a": (
            bytes([0x14]) + bytes(range(0x60, 0x80)) + link["connection"]
            + bytes([2, 4, 192, 168, 1, 2]) + (54682).to_bytes(2, "big")
            + bytes([6, 0xFD]) + bytes(14) + bytes([2]) + (54682).to_bytes(2, "big")
        ),
        "12/a": b"\x12" + receive,
        "13/d": b"\x13" + receive + link["connection"] + bytes([1, 0]),
    })
    return {"": shared, protocol.decode(): pair, "example/dev/1/link": link}


def main():
    expected = examples()
    fixture = WIRE.read_text(encoding="utf-8").split("## Test vectors", 1)[1]
    block = fixture.split("```text", 1)[1].split("```", 1)[0]
    section = ""
    count = 0
    for line in block.splitlines():
        if not line:
            continue
        if line.startswith("example/"):
            section = line
            continue
        field, value = line.split(" = ")
        calculated = expected[section].pop(field)
        if isinstance(calculated, bytes):
            calculated = calculated.hex()
        if calculated != value:
            raise SystemExit(f"Mismatch in {section} {field}")
        count += 1
    for section, remaining in expected.items():
        if remaining:
            raise SystemExit(f"Missing rows in {section} {list(remaining)}")
    print(f"Verified {count} fixture rows including pairing v2 and link v1")


if __name__ == "__main__":
    main()
