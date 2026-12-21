"""Small generated pictures for the seeds of the feeds stack (standard library only): a PNG made of two colour gradients."""
import struct
import zlib


def png(width, height, hue):
    """A PNG of `width` x `height`: a diagonal gradient whose colours depend on `hue` (0 to 255)."""
    rows = []
    for y in range(height):
        row = bytearray([0])
        for x in range(width):
            t = (x + y) * 255 // (width + height - 2 or 1)
            row += bytes(((hue + t // 2) % 256, (255 - t + hue // 3) % 256, (hue * 2 + t) % 256))
        rows.append(bytes(row))
    raw = b"".join(rows)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
