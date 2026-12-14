"""Recompute the public v1 vectors from the wire document using only Python."""

from hashlib import sha256
from hmac import digest
from ipaddress import IPv4Address
from pathlib import Path
from struct import pack


SPEC = Path(__file__).resolve().parents[2] / "docs/technical/runtime/device-links-wire.md"
KD = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
KA = bytes.fromhex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c")
ATTEMPT = bytes(range(16))
G = bytes(range(16, 32))
SECRET = bytes(range(32, 48))
D = bytes(range(32))
A = bytes(range(32, 64))


def s8(value):
    return pack(">B", len(value)) + value


def s16(value):
    return pack(">H", len(value)) + value


def mac(key, data):
    return digest(key, data, "sha256")


def fresh(alpn, context_id, exporter):
    c = sha256(b"device-link/1" + s8(alpn) + KD + KA + context_id + D + A).digest()
    return {
        "C": c,
        "connection": mac(exporter, b"connection" + c)[:16],
        "03": b"\x03" + mac(exporter, b"fresh/d" + c),
        "04": b"\x04" + mac(exporter, b"fresh/a" + c),
    }


def pairing(alpn, exporter, bd, ba):
    rows = fresh(alpn, ATTEMPT, exporter)
    c = rows["C"]
    rows["invitation"] = (
        b"DL\x01" + s8(alpn) + KA + ATTEMPT + SECRET
        + pack(">QBB", 1_799_999_880 + 120, 1, 4)
        + IPv4Address("192.168.1.2").packed + pack(">H", 54682)
    )
    t = sha256(b"pair" + c + rows["connection"] + b"\x01" + bd + ba).digest()
    rows["T"] = t
    rows["05"] = b"\x05" + bd + mac(SECRET, b"invitation" + exporter + c + bd)
    rows["06"] = b"\x06" + ba + mac(exporter, b"host" + t)
    for i in range(16):
        block = mac(exporter, b"compare" + t + pack(">I", i))
        if i == 0:
            rows["number_block(0)"] = block
        value = int.from_bytes(block[:4], "big")
        if value < 4_294_000_000:
            rows["number"] = f"{value % 1_000_000:06d}"
            break
    else:
        raise ValueError("Comparison exhausted")
    for sender in ("d", "a"):
        rows["07/" + sender] = b"\x07" + mac(exporter, b"approve/" + sender.encode() + t)
    labels = (b"pending", b"stored", b"commit", b"receipt", b"saved")
    for tag, label in enumerate(labels, start=8):
        rows[f"{tag:02x}"] = bytes([tag]) + G + t + mac(exporter, label + G + t)
    return rows


def link(alpn, exporter, fd, fa):
    rows = fresh(alpn, G, exporter)
    prefaces = sha256(s16(fd.encode()) + s16(fa.encode())).digest()
    transcript = sha256(b"link" + rows["C"] + rows["connection"] + prefaces).digest()
    rows["L"] = transcript
    for sender in ("d", "a"):
        tag = mac(exporter, b"accept/" + sender.encode() + transcript)
        rows["11/" + sender] = b"\x11" + tag
    # The document gives these inputs only in the encoded examples.
    receive_a = bytes(range(128, 160))
    rows["12/a"] = b"\x12" + receive_a
    rows["13/d"] = b"\x13" + receive_a + rows["connection"] + pack(">BB", 1, 0)
    return rows


def main():
    bd = b"\x01" + s8(b"Camera") + s16(b"\x00\x01")
    ba = b"\x02" + s8(b"Receiver") + s16(b"\x02")
    pair_alpn, pair_e = b"example/dev/1/pair", bytes(range(64, 96))
    link_alpn, link_e = b"example/dev/1/link", bytes(range(96, 128))
    inputs = {"Kd": KD, "Ka": KA, "attempt": ATTEMPT, "secret": SECRET,
              "G": G, "d": D, "a": A, "Bd": bd, "Ba": ba}
    pair = pairing(pair_alpn, pair_e, bd, ba)
    admitted = link(link_alpn, link_e, "cam", "rx")
    sections = {"inputs": inputs, pair_alpn.decode(): {"E": pair_e, **pair},
                link_alpn.decode(): {"E": link_e, "Fd": "cam", "Fa": "rx", **admitted}}

    # Only now read expected outputs. Require an exact set of sections and fields.
    text = SPEC.read_text(encoding="utf-8").split("## Test vectors", 1)[1]
    fixture = text.split("```text\n", 1)[1].split("```", 1)[0]
    current = "inputs"
    published = {current: {}}
    for line in fixture.splitlines():
        if not line:
            continue
        if line in sections and line not in published:
            current = line
            published[current] = {}
            continue
        key, value = line.split(" = ", 1)
        if key in published[current]:
            raise ValueError(f"Repeated {current} {key}")
        published[current][key] = value
    failures = []
    for group, rows in sections.items():
        expected = published.get(group, {})
        for key in sorted(set(rows) | set(expected)):
            value = rows.get(key)
            actual = value.hex() if isinstance(value, bytes) else value
            if actual != expected.get(key):
                failures.append(f"{group} {key}")
    if failures:
        raise SystemExit("Mismatches: " + ", ".join(failures))
    print(f"Match: {len(inputs) + 4} explicit inputs, {len(pair)} pairing rows, "
          f"{len(admitted)} link rows (including 2 reconstructed encodings)")
    print("First comparison word:", int.from_bytes(pair["number_block(0)"][:4], "big"))
    print("Number:", pair["number"])


if __name__ == "__main__":
    main()
