"""Invented text and people for the seeding (#1448): words made of syllables, sentences, names. Nothing here is real: the people, firms and
addresses are made up (addresses end in .test or example.org). Every function takes the random generator of its item (common.item_rng)."""
import struct
import zlib

SYL = ["ba", "lo", "ri", "ven", "dar", "mi", "sol", "tan", "keo", "fru", "ply", "no", "ash", "ten", "ul", "mer", "quo", "zi", "har", "bel", "or", "wex", "fin", "gal", "dun"]
FIRST = ["Alma", "Bruno", "Cleo", "Dario", "Edda", "Falk", "Greta", "Hugo", "Ines", "Jonas", "Kira", "Lars", "Mona", "Nils", "Olga", "Pavel", "Rhea", "Sven", "Tilda", "Ugo", "Vera", "Wim", "Xenia", "Yann", "Zora"]
LAST = ["Aldermoor", "Brightwell", "Copperfield", "Dunmere", "Ellsworth", "Fairbanks", "Gantry", "Holloway", "Ironside", "Jessop", "Kestrel", "Lindqvist-Test", "Marlowe", "Northcott", "Oakhurst", "Pennywhistle", "Quillfeather", "Redfern", "Stonebridge", "Thistledown"]
TOPICS = ["budget", "schedule", "harbour", "library", "garden", "invoice", "workshop", "survey", "archive", "ferry", "roof", "newsletter", "inventory", "festival", "timetable"]
VERBS = ["review", "plan", "move", "check", "update", "prepare", "send", "cancel", "repeat", "approve"]


def word(r):
    return "".join(r.choice(SYL) for _ in range(r.randint(2, 4)))


def words(r, n):
    return " ".join(word(r) for _ in range(n))


def sentence(r):
    kind = r.randint(0, 3)
    if kind == 0:
        return "The %s of the %s needs a %s before %s." % (r.choice(TOPICS), word(r), r.choice(VERBS), word(r).capitalize())
    if kind == 1:
        return "%s will %s the %s on %s, and %s agrees." % (r.choice(FIRST), r.choice(VERBS), r.choice(TOPICS), r.choice(["Monday", "Tuesday", "Thursday", "Friday"]), r.choice(FIRST))
    if kind == 2:
        return "We still have %d %s to %s, so please %s %s." % (r.randint(2, 90), r.choice(TOPICS) + "s", r.choice(VERBS), r.choice(VERBS), words(r, r.randint(1, 3)))
    return "%s %s %s." % (word(r).capitalize(), words(r, r.randint(3, 9)), r.choice(TOPICS))


def paragraph(r, sentences=None):
    return " ".join(sentence(r) for _ in range(sentences or r.randint(2, 6)))


def text_of_size(r, size):
    """Paragraphs until the text is at least `size` characters long (then cut at the end of the last whole paragraph, or `size`)."""
    parts, total = [], 0
    while total < size:
        p = paragraph(r)
        parts.append(p)
        total += len(p) + 2
    return "\n\n".join(parts)


def title(r, extra=""):
    return ("%s %s %s" % (r.choice(VERBS).capitalize(), r.choice(TOPICS), word(r))).strip() + extra


def person(r):
    return r.choice(FIRST), r.choice(LAST)


def slug(text):
    out = "".join(c if c.isalnum() else "_" for c in text.lower())
    return "_".join(p for p in out.split("_") if p)


def base_rows(width, height, hue):
    """The scanlines of a diagonal gradient (filter byte 0, then RGB) made from `hue` (0..255): the base of a picture."""
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            t = (x + y) * 255 // (width + height - 2 or 1)
            rows += bytes(((hue + t // 2) % 256, (255 - t + hue // 3) % 256, (hue * 2 + t) % 256))
    return bytes(rows)


def png(width, height, rows, noise=b""):
    """A valid PNG of the scanlines `rows`; `noise` bytes replace the pixels of the first rows (never a filter byte), so that two
    pictures of one base differ and the file is about as large as the noise makes it."""
    rows = bytearray(rows)
    stride, row = 1 + width * 3, 0
    for pos in range(0, len(noise), width * 3):
        if row >= height:
            break
        part = noise[pos:pos + width * 3]
        rows[row * stride + 1:row * stride + 1 + len(part)] = part
        row += 1

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + chunk(b"IEND", b"")
