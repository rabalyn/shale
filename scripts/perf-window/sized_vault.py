#!/usr/bin/env python3
"""A copy of a generated vault with its longest ordinary note replaced by a generated one of N lines (#1104, PERF-070).

    sized_vault.py SRC_VAULT DST_VAULT --lines N [--links M] [--seed S]

The note keeps the name and place of the longest ordinary note of the vault (the one the `type-big` scenario of
measure.py types into), so the window rig and the headless harness measure it without changes. Its lines are single short
sentences of the same German word lists as make-vault.py (umlauts included), in paragraphs of 3 to 6 lines with a blank line
between, a heading every 40 lines, and about one line in 25 a task. `--links M` writes M `[[wiki links]]` to notes of the
vault into M different lines. Nothing of a real vault is read: SRC_VAULT is a vault made by make-vault.py.
"""
import argparse
import importlib.util
import os
import random
import shutil

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("make_vault", os.path.join(HERE, "make-vault.py"))
mv = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mv)


def longest_plain(vault):
    best = None
    for dp, dn, fn in os.walk(vault):
        dn[:] = [d for d in dn if not d.startswith(".") and d != "addons"]
        for f in fn:
            if f.endswith(".md"):
                p = os.path.join(dp, f)
                with open(p, encoding="utf-8") as fh:
                    n = sum(1 for _ in fh)
                if best is None or n > best[0]:
                    best = (n, p)
    return best[1]


def line(g):
    r = g.r
    words = [g.word() if r.random() < 0.38 else r.choice(mv.SMALL) for _ in range(r.randint(4, 9))]
    s = " ".join(words)
    return s[0].upper() + s[1:] + r.choice([".", ".", ".", "!", "?"])


def note(lines, links, targets, seed):
    g = mv.Gen(seed)
    out = ["---", "title: Messnotiz", "created: 2025-05-17", "tags: [haushalt, technik]", "---", "", "# Messnotiz", ""]
    body = []
    while len(out) + len(body) < lines:
        n = len(out) + len(body)
        if n % 40 < 4:
            body.append("## " + g.title())
            body.append("")
            continue
        for _ in range(g.r.randint(3, 6)):
            body.append(("- [ ] " if g.r.random() < 0.04 else "") + line(g))
        body.append("")
    all_lines = (out + body)[:lines]
    free = [i for i, l in enumerate(all_lines) if i > 7 and l and not l.startswith(("#", "- ["))]
    for i in random.Random(seed).sample(free, min(links, len(free))):
        t = random.Random(seed + i).choice(targets)
        all_lines[i] = all_lines[i].rstrip(".!?") + f" siehe [[{t}]]."
    return "\n".join(all_lines) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst")
    ap.add_argument("--lines", type=int, required=True)
    ap.add_argument("--links", type=int, default=0)
    ap.add_argument("--seed", type=int, default=1104)
    a = ap.parse_args()
    shutil.copytree(a.src, a.dst, symlinks=True)
    big = longest_plain(a.dst)
    targets = sorted(f[:-3] for f in os.listdir(a.dst) if f.endswith(".md"))[:300]
    # the note is the longest ordinary one, which is how the rig finds it: the others are cut to fewer lines
    for dp, dn, fn in os.walk(a.dst):
        dn[:] = [d for d in dn if not d.startswith(".") and d != "addons"]
        for f in fn:
            p = os.path.join(dp, f)
            if f.endswith(".md") and p != big:
                with open(p, encoding="utf-8") as fh:
                    rows = fh.read().split("\n")
                if len(rows) >= a.lines:
                    with open(p, "w", encoding="utf-8") as fh:
                        fh.write("\n".join(rows[: a.lines - 1]) + "\n")
    with open(big, "w", encoding="utf-8") as fh:
        fh.write(note(a.lines, a.links, targets, a.seed))
    print(os.path.relpath(big, a.dst))


if __name__ == "__main__":
    main()
