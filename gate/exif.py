# Writes gps.jpg and rich.jpg from plain.jpg in the current directory: identifying metadata that
# no upload may keep. gps.jpg also carries Orientation 6.
import struct

rat = lambda *v: b"".join(struct.pack(">II", a, b) for a, b in v)
seg = lambda marker, data: b"\xff" + bytes([marker]) + struct.pack(">H", len(data) + 2) + data
plain = open("plain.jpg", "rb").read()


def ifd(entries, next_off, base):
    out = struct.pack(">H", len(entries))
    data = b""
    data_off = base + 2 + 12 * len(entries) + 4
    for tag, typ, count, value in entries:
        if isinstance(value, bytes) and len(value) > 4:
            out += struct.pack(">HHII", tag, typ, count, data_off + len(data))
            data += value
        elif isinstance(value, bytes):
            out += struct.pack(">HHI", tag, typ, count) + value.ljust(4, b"\0")
        else:
            out += struct.pack(">HHI", tag, typ, count) + (struct.pack(">HH", value, 0) if typ == 3 else struct.pack(">I", value))
    return out + struct.pack(">I", next_off) + data


make = b"SecretPhone\0"
entries = [(0x010F, 2, len(make), make), (0x0112, 3, 1, 6), (0x8825, 4, 1, 0)]
gps_off = 8 + len(ifd(entries, 0, 8))
entries[2] = (0x8825, 4, 1, gps_off)
gps = ifd([(1, 2, 2, b"N\0"), (2, 5, 3, rat((22, 1), (17, 1), (3000, 100))), (3, 2, 2, b"E\0"), (4, 5, 3, rat((114, 1), (10, 1), (1200, 100)))], 0, gps_off)
tiff = b"MM\0*" + struct.pack(">I", 8) + ifd(entries, 0, 8) + gps
open("gps.jpg", "wb").write(plain[:2] + seg(0xE1, b"Exif\0\0" + tiff) + plain[2:])


def ascii_entry(tag, s):
    return (tag, 2, s.encode() + b"\0")


def build(entries, base, pointers):
    n = len(entries) + len(pointers)
    data_off = base + 2 + n * 12 + 4
    out, data, at = struct.pack(">H", n), b"", {}
    items = sorted(list(entries) + [(t, 4, b"\0\0\0\0") for t in pointers], key=lambda x: x[0])
    for t, ty, v in items:
        count = len(v) if ty == 2 else (len(v) // 8 if ty == 5 else 1)
        if t in pointers:
            at[t] = len(out) + 8
            out += struct.pack(">HHI", t, 4, 1) + b"\0\0\0\0"
        elif len(v) <= 4:
            out += struct.pack(">HHI", t, ty, count) + v.ljust(4, b"\0")
        else:
            out += struct.pack(">HHII", t, ty, count, data_off + len(data))
            data += v + (b"\0" if len(v) % 2 else b"")
    return out + b"\0\0\0\0", data, at


ifd0 = [ascii_entry(0x010F, "SecretPhone"), ascii_entry(0x0110, "Model X9 SERIAL"), ascii_entry(0x0131, "SecretSoftware 1.0"),
        ascii_entry(0x013B, "Jane Private Artist"), ascii_entry(0x0132, "2024:01:02 03:04:05"), ascii_entry(0x010E, "Secret description")]
exif = [ascii_entry(0x9003, "2024:01:02 03:04:05"), ascii_entry(0xA431, "BODYSERIAL123456"), ascii_entry(0xA434, "SecretLens 50mm")]
gps = [(0x0001, 2, b"N\0"), (0x0002, 5, struct.pack(">6I", 22, 1, 17, 1, 3000, 100))]
ifd0_b, ifd0_d, at = build(ifd0, 8, [0x8769, 0x8825])
exif_off = 8 + len(ifd0_b) + len(ifd0_d)
exif_b, exif_d, _ = build(exif, exif_off, [])
gps_off = exif_off + len(exif_b) + len(exif_d)
gps_b, gps_d, _ = build(gps, gps_off, [])
ifd0_b = bytearray(ifd0_b)
ifd0_b[at[0x8769]:at[0x8769] + 4] = struct.pack(">I", exif_off)
ifd0_b[at[0x8825]:at[0x8825] + 4] = struct.pack(">I", gps_off)
tiff = b"MM\0*" + struct.pack(">I", 8) + bytes(ifd0_b) + ifd0_d + exif_b + exif_d + gps_b + gps_d
xmp = b"http://ns.adobe.com/xap/1.0/\0" + b'<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/" dc:creator="XmpSecretCreator"/></rdf:RDF></x:xmpmeta>'
iptc = b"\x1c\x02\x50" + struct.pack(">H", 15) + b"IptcSecretByln".ljust(15)
app13 = b"Photoshop 3.0\0" + b"8BIM\x04\x04\0\0" + struct.pack(">I", len(iptc)) + iptc
out = plain[:2] + seg(0xE1, b"Exif\0\0" + tiff) + seg(0xE1, xmp) + seg(0xED, app13) + seg(0xFE, b"CommentSecret") + plain[2:]
open("rich.jpg", "wb").write(out)
