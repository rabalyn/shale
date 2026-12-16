"""XWiki push (DEV-198): an invented vault that is pushed to an XWiki. Nothing is seeded on the server: the push of the measurement makes the pages.

A vault with `.shale/settings.json` (the sink `xwiki`/`push` of the add-on, the same shape as src/xwiki_env_tests.rs: `rules.all_notes`,
the address of the xwiki stack, the account `shale`, one space of its own), folders of notes (Markdown with headings, lists, a table, a code
block, wikilinks, a few pictures) and a `Media` folder. The password is NOT here: it goes into the keyring of the run (tests/ui-env `--secrets`).
One note becomes one page; a folder becomes nested pages (XWIKI-021), so `pages` is the number of notes. The push takes a page of at most 1 MB
(XWIKI-013), the notes are far below it."""
import json
from pathlib import Path

import common
import textgen

SPACE = "MemorySeed"
URL = "http://localhost:18190"  # how the xwiki stack is reached in the fence of tests/ui-env (it forwards the port the host publishes)


def location(seed, pages, i):
    r = common.item_rng(seed, "xwiki", i, "name")
    folders = max(1, round(pages ** 0.5 / 2))
    return "Section %02d" % (i % folders), "Part %d" % ((i // folders) % 5), "%s %d" % (textgen.title(r), i)


def make_note(seed, pages, pics, i):
    r = common.item_rng(seed, "xwiki", i)
    sec, part, name = location(seed, pages, i)
    lines = ["# %s" % name, "", textgen.paragraph(r), ""]
    for _ in range(r.randint(1, 4)):
        lines += ["## %s" % textgen.title(r), "", textgen.text_of_size(r, r.randint(200, 1500)), ""]
        x = r.random()
        if x < 0.35:
            lines += ["- " + textgen.sentence(r) for _ in range(r.randint(2, 6))] + [""]
        elif x < 0.55:
            lines += ["| Item | Amount |", "|---|---|"] + ["| %s | %d |" % (textgen.word(r), r.randint(1, 500)) for _ in range(r.randint(2, 6))] + [""]
        elif x < 0.65:
            lines += ["```", "run-%s --%s" % (textgen.word(r), textgen.word(r)), "```", ""]
    for j in {r.randrange(pages) for _ in range(r.randint(1, 3))}:
        lines.append("See [[%s]]." % location(seed, pages, j)[2])
    if pics and r.random() < 0.15:
        lines += ["", "![[pic-%d.png]]" % r.randrange(pics)]
    return sec, part, name, "\n".join(lines) + "\n"


def make_pic(seed, m):
    r = common.item_rng(seed, "xwiki", m, "pic")
    return textgen.png(64, 48, textgen.base_rows(64, 48, r.randrange(256)), r.randbytes(r.randint(1500, 5000)))


def settings():
    return {"version": 1, "sinks": {"xwiki": {"push": {"enabled": True, "rules": {"all_notes": True}, "url": URL, "user": "shale", "login": "basic", "space": SPACE, "home": ""}}}}


def write_note(ctx, vault, pages, pics, i):
    sec, part, name, text = make_note(ctx.seed, pages, pics, i)
    common.atomic_write(vault / sec / part / (name + ".md"), text, 0o644, 0o755)


def run(ctx):
    vault = ctx.folder / "vault"
    pages = ctx.counts["pages"]
    pics = max(1, pages // 25)
    common.make_dirs(vault, 0o755)
    common.leftover_temp_files(ctx.folder)
    common.atomic_write(vault / ".shale" / "settings.json", json.dumps(settings(), indent=2) + "\n", 0o644, 0o755)
    todo = []
    for i in range(pages):
        sec, part, name = location(ctx.seed, pages, i)
        if not (vault / sec / part / (name + ".md")).exists():
            todo.append(i)
    progress = common.Progress("xwiki notes", pages, pages - len(todo))
    partial = False
    try:
        common.run_parallel(todo, lambda i: write_note(ctx, vault, pages, pics, i), ctx.workers, ctx.budget, progress)
        for m in range(pics):
            target = vault / "Media" / ("pic-%d.png" % m)
            if not target.exists() and ctx.budget.take():
                common.atomic_write(target, make_pic(ctx.seed, m), 0o644, 0o755)
    except common.Partial:
        partial = True
    notes = sum(1 for _ in vault.rglob("*.md"))
    got_pics = sum(1 for _ in (vault / "Media").glob("*.png")) if (vault / "Media").exists() else 0
    return {"pages": notes}, {"pictures": got_pics, "pictures_expected": pics, "vault": str(vault), "space": SPACE}, partial or got_pics < pics
