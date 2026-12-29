#!/usr/bin/env python3
"""Makes the icon pack of the KitchenOwl add-on (#1782, KOW-020, KOW-021, EXT-572 to EXT-575).

    python3 -I icon_pack.py import <archive>   # Tabler drawings -> tabler.json, LICENSE-tabler
    python3 -I icon_pack.py pack               # table, own/, tabler.json -> pack/

The archive is fetched by hand with curl from URL below, never with `npm install`,
and nothing of it is run: two files are read from it in memory.
"""

import base64
import hashlib
import io
import json
import math
import re
import sys
import tarfile
import xml.etree.ElementTree as ET
from pathlib import Path

PACKAGE = "@tabler/icons"
VERSION = "3.53.0"
URL = "https://registry.npmjs.org/@tabler/icons/-/icons-3.53.0.tgz"
INTEGRITY = ("sha512-7V77PESErZob7+Ie4ibDs9tjRoMmZyjr3RpxRK3KLJejwggzxrkhVunbQ7xGYewjwdUyPc6d"
             "HpMvvft0prkkzQ==")
SOURCE = f"{PACKAGE} {VERSION}"

HERE = Path(__file__).resolve().parent
TABLE_NAMES = 404
MAX_PICTURES, MAX_COMMANDS, MAX_BYTES, MAX_PACK = 1000, 200, 4096, 512 * 1024

# arguments of each command: all of SVG when reading, the part a pack may use
ARITY = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6, "S": 4, "Q": 4, "T": 2, "A": 7, "Z": 0}
PACK_COMMANDS = "MLHVCZ"
NUMBER = re.compile(r"[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?")
SEPARATOR = re.compile(r"[\s,]*")


class Bad(Exception):
    pass


def parse(data):
    """Path data as (letter, arguments), one entry for each repetition of a command."""
    pos, letter, out = 0, None, []

    def skip():
        nonlocal pos
        pos = SEPARATOR.match(data, pos).end()

    def number(flag):
        nonlocal pos
        skip()
        if flag:  # a flag of an arc is one character and needs no separator after it
            if data[pos:pos + 1] not in ("0", "1"):
                raise Bad(f"bad arc flag at {pos}: {data!r}")
            pos += 1
            return int(data[pos - 1])
        found = NUMBER.match(data, pos)
        if not found:
            raise Bad(f"number expected at {pos}: {data!r}")
        pos = found.end()
        return float(found.group())

    skip()
    while pos < len(data):
        if data[pos].isascii() and data[pos].isalpha():
            letter = data[pos]
            pos += 1
            if letter.upper() not in ARITY:
                raise Bad(f"unknown command {letter!r}: {data!r}")
        elif letter is None or letter in "Zz":
            raise Bad(f"command expected at {pos}: {data!r}")
        upper = letter.upper()
        out.append((letter, [number(upper == "A" and i in (3, 4)) for i in range(ARITY[upper])]))
        if upper == "M":  # further pairs after a move are lines
            letter = "l" if letter == "m" else "L"
        skip()
    if out and out[0][0] not in "Mm":
        raise Bad(f"does not start with a move: {data!r}")
    return out


def arc(x1, y1, rx, ry, degrees, large, sweep, x2, y2):
    """An arc as cubic curves of at most 90 degrees (SVG 1.1 appendix F.6)."""
    if (x1, y1) == (x2, y2):
        return []
    rx, ry = abs(rx), abs(ry)
    if rx == 0 or ry == 0:
        return [("L", [x2, y2])]
    phi = math.radians(degrees % 360)
    cos, sin = math.cos(phi), math.sin(phi)
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    px, py = cos * dx + sin * dy, -sin * dx + cos * dy
    scale = (px / rx) ** 2 + (py / ry) ** 2
    if scale > 1:
        rx, ry = rx * math.sqrt(scale), ry * math.sqrt(scale)
    below = (rx * py) ** 2 + (ry * px) ** 2
    factor = math.sqrt(max(0.0, ((rx * ry) ** 2 - below) / below))
    if large == sweep:
        factor = -factor
    pcx, pcy = factor * rx * py / ry, -factor * ry * px / rx
    cx = cos * pcx - sin * pcy + (x1 + x2) / 2
    cy = sin * pcx + cos * pcy + (y1 + y2) / 2
    start = math.atan2((py - pcy) / ry, (px - pcx) / rx)
    turn = math.atan2((-py - pcy) / ry, (-px - pcx) / rx) - start
    if sweep and turn < 0:
        turn += 2 * math.pi
    elif not sweep and turn > 0:
        turn -= 2 * math.pi
    count = max(1, math.ceil(abs(turn) / (math.pi / 2) - 1e-6))
    step = turn / count
    handle = 4 / 3 * math.tan(step / 4)

    def point(u, v):
        return [cx + rx * u * cos - ry * v * sin, cy + rx * u * sin + ry * v * cos]

    out = []
    for i in range(count):
        a, b = start + i * step, start + (i + 1) * step
        first = point(math.cos(a) - handle * math.sin(a), math.sin(a) + handle * math.cos(a))
        second = point(math.cos(b) + handle * math.sin(b), math.sin(b) - handle * math.cos(b))
        end = [x2, y2] if i == count - 1 else point(math.cos(b), math.sin(b))
        out.append(("C", first + second + end))
    return out


def absolute(data):
    """Any SVG path data as absolute M L H V C Z."""
    x = y = start_x = start_y = 0.0
    cubic = quad = None  # last control point, for S and T
    out = []
    for letter, args in parse(data):
        upper = letter.upper()
        if letter != upper:
            if upper == "H":
                args = [args[0] + x]
            elif upper == "V":
                args = [args[0] + y]
            elif upper == "A":
                args = args[:5] + [args[5] + x, args[6] + y]
            else:
                args = [v + (x, y)[i % 2] for i, v in enumerate(args)]
        next_cubic = next_quad = None
        if upper in ("M", "L"):
            out.append((upper, args))
            x, y = args
            if upper == "M":
                start_x, start_y = x, y
        elif upper == "H":
            out.append(("H", args))
            x = args[0]
        elif upper == "V":
            out.append(("V", args))
            y = args[0]
        elif upper in ("C", "S"):
            if upper == "S":
                first = [2 * x - cubic[0], 2 * y - cubic[1]] if cubic else [x, y]
                args = first + args
            out.append(("C", args))
            next_cubic = args[2:4]
            x, y = args[4:]
        elif upper in ("Q", "T"):
            if upper == "T":
                args = ([2 * x - quad[0], 2 * y - quad[1]] if quad else [x, y]) + args
            qx, qy, ex, ey = args
            out.append(("C", [x + 2 / 3 * (qx - x), y + 2 / 3 * (qy - y),
                              ex + 2 / 3 * (qx - ex), ey + 2 / 3 * (qy - ey), ex, ey]))
            next_quad = [qx, qy]
            x, y = ex, ey
        elif upper == "A":
            out.extend(arc(x, y, *args))
            x, y = args[5:]
        else:
            out.append(("Z", []))
            x, y = start_x, start_y
        cubic, quad = next_cubic, next_quad
    return out


def on_grid(value):
    return 0 <= round(value, 3) <= 24


def split_outside(commands):
    """Halves each curve that has a control point off the grid: the same line, with nearer
    control points. A curve that itself leaves the grid stays as it is found by the check."""
    x = y = start_x = start_y = 0.0
    out = []

    def curve(p0, args, depth):
        p1, p2, p3 = args[:2], args[2:4], args[4:]
        if all(map(on_grid, p1 + p2)) or depth == 4:
            out.append(("C", args))
            return

        def mid(a, b):
            return [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]

        a, b, c = mid(p0, p1), mid(p1, p2), mid(p2, p3)
        d, e = mid(a, b), mid(b, c)
        middle = mid(d, e)
        curve(p0, a + d + middle, depth + 1)
        curve(middle, e + c + p3, depth + 1)

    for letter, args in commands:
        if letter == "C":
            curve([x, y], args, 0)
        else:
            out.append((letter, args))
        if letter == "H":
            x = args[0]
        elif letter == "V":
            y = args[0]
        elif letter == "Z":
            x, y = start_x, start_y
        else:
            x, y = args[-2:]
        if letter == "M":
            start_x, start_y = x, y
    return out


def text_of(number):
    text = f"{number:.3f}".rstrip("0").rstrip(".")
    return "0" if text == "-0" else text


def write_path(commands):
    return "".join(letter + " ".join(map(text_of, args)) for letter, args in commands)


GEOMETRY = {
    "path": ({"d"}, set()),
    "circle": ({"cx", "cy", "r"}, set()),
    "ellipse": ({"cx", "cy", "rx", "ry"}, set()),
    "line": ({"x1", "y1", "x2", "y2"}, set()),
    "rect": ({"width", "height"}, {"x", "y", "rx", "ry"}),
    "polyline": ({"points"}, set()),
    "polygon": ({"points"}, set()),
}


def node_data(tag, attrs):
    """A drawing element as SVG path data; anything else (fill, transform...) is an error."""
    if tag not in GEOMETRY:
        raise Bad(f"unknown element {tag!r}")
    needed, optional = GEOMETRY[tag]
    if not needed <= attrs.keys() or attrs.keys() - needed - optional:
        raise Bad(f"unexpected attributes of {tag}: {sorted(attrs)}")
    if tag == "path":
        return attrs["d"]
    if tag in ("polyline", "polygon"):
        found = NUMBER.findall(attrs["points"])
        if len(found) < 4 or len(found) % 2:
            raise Bad(f"bad points: {attrs['points']!r}")
        return "M" + " ".join(found) + ("Z" if tag == "polygon" else "")
    v = {key: float(value) for key, value in attrs.items()}
    if tag == "line":
        return f"M{v['x1']} {v['y1']}L{v['x2']} {v['y2']}"
    if tag in ("circle", "ellipse"):
        cx, cy = v["cx"], v["cy"]
        rx, ry = v.get("rx", v.get("r")), v.get("ry", v.get("r"))
        half = f"A{rx} {ry} 0 0 1 "
        return f"M{cx + rx} {cy}{half}{cx - rx} {cy}{half}{cx + rx} {cy}Z"
    x, y, w, h = v.get("x", 0.0), v.get("y", 0.0), v["width"], v["height"]
    rx = min(v.get("rx", v.get("ry", 0.0)), w / 2)
    ry = min(v.get("ry", v.get("rx", 0.0)), h / 2)
    if rx <= 0 or ry <= 0:
        return f"M{x} {y}H{x + w}V{y + h}H{x}Z"
    corner = f"A{rx} {ry} 0 0 1 "
    return (f"M{x + rx} {y}H{x + w - rx}{corner}{x + w} {y + ry}V{y + h - ry}"
            f"{corner}{x + w - rx} {y + h}H{x + rx}{corner}{x} {y + h - ry}V{y + ry}"
            f"{corner}{x + rx} {y}Z")


def is_background(tag, attrs):
    return tag == "path" and "".join(attrs.get("d", "").split()) == "M00h24v24H0z"


def convert(nodes, split=None):
    """The path data of a picture; `split` collects the paths that needed split_outside."""
    paths = []
    for tag, attrs in nodes:
        if is_background(tag, attrs):
            continue
        commands = absolute(node_data(tag, attrs))
        inside = split_outside(commands)
        if split is not None and len(inside) != len(commands):
            split.append(write_path(inside))
        paths.append(write_path(inside))
    return paths


def check_picture(name, paths):
    """The limits of EXT-574 for one picture, on the data as it is written."""
    commands = 0
    for data in paths:
        parsed = parse(data)
        if not parsed:
            raise Bad(f"{name}: empty path")
        commands += len(parsed)
        for letter, args in parsed:
            if letter not in PACK_COMMANDS:
                raise Bad(f"{name}: command {letter!r} is not one of {PACK_COMMANDS}")
            for value in args:
                if not (math.isfinite(value) and 0 <= value <= 24):
                    raise Bad(f"{name}: number {value} outside 0 to 24")
    size = sum(len(data.encode()) for data in paths)
    if not paths or commands > MAX_COMMANDS or size > MAX_BYTES:
        raise Bad(f"{name}: {len(paths)} paths, {commands} commands, {size} bytes")


def read_table():
    lines = (HERE / "icons.tsv").read_text(encoding="utf-8").splitlines()
    if lines[0].split("\t") != ["name", "items", "source", "picture", "quality"]:
        raise Bad("icons.tsv: unexpected header")
    rows = [line.split("\t") for line in lines[1:]]
    for row in rows:
        if len(row) != 5:
            raise Bad(f"icons.tsv: not 5 columns: {row}")
        name, _, source, picture, quality = row
        if not re.fullmatch(r"[a-z0-9_-]{1,64}", name):
            raise Bad(f"icons.tsv: bad name {name!r}")
        if source not in ("own", "tabler", "-") or quality not in (
                "fits", "close", "stand_in", "none"):
            raise Bad(f"icons.tsv: {name}: bad source or quality")
        if not (source == "-") == (picture == "-") == (quality == "none"):
            raise Bad(f"icons.tsv: {name}: 'none' and a missing picture must go together")
    names = {row[0] for row in rows}
    if len(rows) != TABLE_NAMES or len(names) != TABLE_NAMES:
        raise Bad(f"icons.tsv: {len(rows)} rows, {len(names)} names, expected {TABLE_NAMES}")
    return rows


def used(rows, source):
    return {row[3] for row in rows if row[2] == source}


def block(entries):
    """A JSON object with one member a line, sorted."""
    lines = (f"  {json.dumps(key)}: {json.dumps(entries[key], ensure_ascii=False)}"
             for key in sorted(entries))
    return "{\n" + ",\n".join(lines) + "\n }"


def write(path, content):
    path.write_bytes(content.encode() if isinstance(content, str) else content)


def import_tabler(archive):
    raw = Path(archive).read_bytes()
    digest = "sha512-" + base64.b64encode(hashlib.sha512(raw).digest()).decode()
    if digest != INTEGRITY:
        raise Bad(f"refused: {archive} is not {SOURCE} from {URL}\n  got {digest}")
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as tar:
        def read(name):
            member = tar.getmember(name)
            if not member.isreg():
                raise Bad(f"{name} is not a regular file")
            return tar.extractfile(member).read()

        licence = read("package/LICENSE")
        nodes = json.loads(read("package/tabler-nodes-outline.json"))
    if not licence.startswith(b"MIT License"):
        raise Bad("package/LICENSE does not start with 'MIT License'")
    wanted = used(read_table(), "tabler")
    missing = sorted(wanted - nodes.keys())
    if missing:
        raise Bad(f"not in {SOURCE}: {', '.join(missing)}")
    pictures, broken = {}, []
    for name in sorted(wanted):
        try:
            split = []
            pictures[name] = convert(nodes[name], split)
            if split:
                print(f"{name}: curves split to keep control points on the grid")
            check_picture(name, pictures[name])
        except Bad as error:
            broken.append(f"{name}: {error}")
    if broken:
        raise Bad("\n".join(broken))
    write(HERE / "tabler.json",
          f'{{\n "source": {json.dumps(SOURCE)},\n "integrity": {json.dumps(INTEGRITY)},\n'
          f' "pictures": {block(pictures)}\n}}\n')
    write(HERE / "LICENSE-tabler", licence)
    print(f"tabler.json: {len(pictures)} pictures; LICENSE-tabler copied")


def read_own(path):
    root = ET.parse(path).getroot()
    paths = []
    for child in root:
        if child.tag != "{http://www.w3.org/2000/svg}path" or set(child.attrib) != {"d"} or len(child):
            raise Bad(f"{path.name}: only <path d=...> elements are read")
        paths.append(child.get("d"))
    return paths


def make_pack():
    rows = read_table()
    tabler = json.loads((HERE / "tabler.json").read_text(encoding="utf-8"))
    if (tabler["source"], tabler["integrity"]) != (SOURCE, INTEGRITY):
        raise Bad("tabler.json is of another package: run the import again")
    drawings = {
        "tabler": tabler["pictures"],
        "own": {path.stem: read_own(path) for path in sorted((HERE / "own").glob("*.svg"))},
    }
    for source, found in drawings.items():
        wanted = used(rows, source)
        if wanted != found.keys():
            raise Bad(f"{source}: table and drawings differ: missing {sorted(wanted - found.keys())},"
                      f" unused {sorted(found.keys() - wanted)}")
        for name, paths in found.items():
            check_picture(f"{source}/{name}", paths)
    pictures = {}
    for name, _, source, picture, quality in rows:
        entry = {"paths": [] if source == "-" else drawings[source][picture]}
        if quality == "stand_in":
            entry["stand_in"] = True
        pictures[name] = entry
    content = f'{{"grid": 24, "line": 1.5, "pictures": {block(pictures)}}}\n'.encode()
    with_picture = sum(1 for entry in pictures.values() if entry["paths"])
    if len(content) >= MAX_PACK or with_picture > MAX_PICTURES:
        raise Bad(f"pack over the limit: {len(content)} bytes, {with_picture} pictures")
    licences = ("Own drawings and the table of names\n===================================\n\n"
                + (HERE / "LICENSE-MIT").read_text(encoding="utf-8")
                + f"\nTabler Icons ({SOURCE})\n" + "=" * len(f"Tabler Icons ({SOURCE})") + "\n\n"
                + (HERE / "LICENSE-tabler").read_text(encoding="utf-8"))
    (HERE / "pack").mkdir(exist_ok=True)
    write(HERE / "pack" / "icons.json", content)
    write(HERE / "pack" / "LICENSES.txt", licences)
    stand_in = sum(1 for entry in pictures.values() if entry.get("stand_in"))
    print(f"pack/icons.json: {len(pictures)} names, {with_picture} with a picture "
          f"({stand_in} stand-in), {len(pictures) - with_picture} without; "
          f"{len(drawings['own'])} own and {len(drawings['tabler'])} Tabler drawings; "
          f"{len(content)} bytes")


def main(argv):
    try:
        if len(argv) == 2 and argv[0] == "import":
            import_tabler(argv[1])
        elif argv == ["pack"]:
            make_pack()
        else:
            sys.exit("usage: icon_pack.py import <archive> | pack")
    except Bad as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main(sys.argv[1:])
