#!/usr/bin/env python3
"""The vault of the links table (#1673, DEV-238): one vault of about 10,100 notes for every case, so that its size is not a second variable.

    links_vault.py OUT_DIR

In the root are the case notes: `Links out N` (N links to N different notes), `Text only N` (the same text without the brackets), `Backlinks N` (a short text,
linked by N ordinary notes), `Links to one 01000`, `Links missing 01000` and `Embeds 00100`. Below `Notes/` are 10,000 ordinary notes: note i links to the hub
`Backlinks 10000`, and also to `Backlinks 01000`, `00100` and `00010` when i is below that number. `Single target.md` and 100 notes below `Embedded/` have no link.
No random numbers and no clock: two runs write the same bytes. OUT_DIR must not exist or must be empty. Python 3 standard library only.
"""
import os
import sys

ORDINARY = 10_000
COUNTS = (10, 100, 1000, 10000)
STEP = 7919  # a prime that shares no factor with ORDINARY: the first n targets are n different notes, spread over the vault
EMBEDS = 100
LINKS_PER_LINE = 10
FRONT = "---\ncreated: 2024-01-01T00:00:00+00:00\nmodified: 2024-01-01T00:00:00+00:00\n---\n"
HUB_TEXT = "Diese Notiz sammelt Verweise aus dem ganzen Ordner. Ihr eigener Text ist kurz und überall gleich.\n"
INTRO = "Hier steht eine Übersicht über das, was in den letzten Wochen besprochen wurde.\nDie Verweise folgen im Text, so wie man sie beim Schreiben setzt.\n"
END = "Damit ist die Zusammenfassung zu Ende, weitere Anmerkungen folgen später.\n"
OPENINGS = ("Gestern ging es um", "Danach haben wir über", "Für die Planung zählen", "Außerdem gehören dazu", "Offen sind noch die Punkte zu")
CLOSINGS = ("wie in der Besprechung vereinbart.", "und das bleibt so bis zum Monatsende.", "was Jürgen noch prüfen wollte.", "damit nichts verloren geht.")


def hub(n):
    return f"Backlinks {n:05d}"


def ordinary(i):
    return f"Note {i:05d}"


def case_name(kind, count):
    stem = {"out": "Links out", "text": "Text only", "back": "Backlinks", "one": "Links to one", "missing": "Links missing", "embed": "Embeds"}[kind]
    return f"{stem} {count:05d}"


# (kind, count): every case note of the vault
CASES = [(k, n) for n in COUNTS for k in ("out", "text", "back")] + [("one", 1000), ("missing", 1000), ("embed", EMBEDS)]


def prose(targets, bracket=True):
    """Ordinary prose with LINKS_PER_LINE of `targets` in every line, in paragraphs of five lines; without `bracket` the same words with no link."""
    out = [INTRO]
    for line, start in enumerate(range(0, len(targets), LINKS_PER_LINE)):
        if line % 5 == 0:
            out.append("\n")
        part = [f"[[{t}]]" if bracket else t for t in targets[start : start + LINKS_PER_LINE]]
        out.append(f"{OPENINGS[line % len(OPENINGS)]} {', '.join(part)} {CLOSINGS[line % len(CLOSINGS)]}\n")
    out.append("\n" + END)
    return "".join(out)


def targets_of(kind, count):
    if kind in ("out", "text"):
        return [ordinary(k * STEP % ORDINARY) for k in range(count)]
    if kind == "one":
        return ["Single target"] * count
    return [f"Missing {k:05d}" for k in range(count)]


def case_text(kind, count):
    if kind == "back":
        return HUB_TEXT
    if kind == "embed":
        return INTRO + "".join(f"\nAbschnitt {k + 1}:\n\n![[Embed {k:03d}]]\n" for k in range(count)) + "\n" + END
    return prose(targets_of(kind, count), bracket=kind != "text")


def notes():
    """(path with `/`, text) of every note, in a fixed order."""
    for kind, count in CASES:
        yield f"{case_name(kind, count)}.md", FRONT + case_text(kind, count)
    yield "Single target.md", FRONT + "Das Ziel, auf das viele Verweise zeigen.\n"
    for k in range(EMBEDS):
        yield f"Embedded/Embed {k:03d}.md", FRONT + f"Eingebetteter Absatz {k + 1}: Ein paar Sätze, die in einer anderen Notiz erscheinen.\n"
    for i in range(ORDINARY):
        links = [f"[[{hub(n)}]]" for n in COUNTS if i < n]
        yield f"Notes/{i // 1000:02d}/{ordinary(i)}.md", FRONT + f"{OPENINGS[i % len(OPENINGS)]} die Ablage, {CLOSINGS[i % len(CLOSINGS)]}\n\nSiehe {' und '.join(links)}.\n"


def write(out):
    if os.path.exists(out) and os.listdir(out):
        raise SystemExit(f"links_vault.py: {out} is not empty")
    made = set()
    count = 0
    for rel, text in notes():
        path = os.path.join(out, *rel.split("/"))
        folder = os.path.dirname(path)
        if folder not in made:
            os.makedirs(folder, exist_ok=True)
            made.add(folder)
        with open(path, "wb") as f:
            f.write(text.encode("utf-8"))
        count += 1
    return count


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    print(f"notes: {write(sys.argv[1])}")
