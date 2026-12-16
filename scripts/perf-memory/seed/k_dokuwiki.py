"""DokuWiki import (DEV-198): a folder in the shape `crates/shale-addon-dokuwiki/src/source.rs` reads, no server needed.

`data/pages/<namespace>/<page>.txt` (DokuWiki syntax), `data/media/<namespace>/<file>.png`, `data/meta/<namespace>/<page>.changes` (one change
per line: `time TAB ip TAB type TAB id TAB user TAB summary`) and `conf/local.php`. Page ids are lower case letters, digits and `_`, namespaces
`area_NN:section_NN`, so the file names need no encoding (`fnencode` stays the default `url`). The import takes at most 20,000 pages
(MAX_PAGES), a page at most 2 MiB, a media file at most 100 MiB: the sizes are far below. Mean page about 3 KB with headings, lists, a table,
links to other pages, an external link, a code block and a picture."""
import datetime
from pathlib import Path

import common
import textgen

USERS = ["alma", "bruno", "cleo", "dario", "edda"]


def top_count(pages):
    return max(1, round(pages ** 0.5 / 3))


def location(seed, pages, i):
    """(namespace id, page name) of page `i`, from nothing but the seed and the number: a link to another page needs no file."""
    r = common.item_rng(seed, "dokuwiki", i, "name")
    tops = top_count(pages)
    area, section = i % tops, (i // tops) % 4
    name = "%s_%d" % (textgen.slug(textgen.title(r)), i)
    return "area_%02d:section_%02d" % (area, section), name


def page_id(seed, pages, i):
    ns, name = location(seed, pages, i)
    return "%s:%s" % (ns, name)


def make_page(seed, pages, media, i):
    r = common.item_rng(seed, "dokuwiki", i)
    ns, name = location(seed, pages, i)
    lines = ["====== %s ======" % textgen.title(r), "", textgen.paragraph(r), ""]
    for _ in range(r.randint(1, 4)):
        lines += ["===== %s =====" % textgen.title(r), "", textgen.text_of_size(r, r.randint(200, 1200)), ""]
        x = r.random()
        if x < 0.35:
            lines += ["  * " + textgen.sentence(r) for _ in range(r.randint(2, 6))] + [""]
        elif x < 0.55:
            lines += ["  - " + textgen.sentence(r) for _ in range(r.randint(2, 5))] + [""]
        elif x < 0.7:
            lines += ["^ Item ^ Amount ^ Owner ^"] + ["| %s | %d | %s |" % (textgen.word(r), r.randint(1, 500), r.choice(USERS)) for _ in range(r.randint(2, 6))] + [""]
        elif x < 0.8:
            lines += ["<code bash>", "run-%s --%s %d" % (textgen.word(r), textgen.word(r), r.randint(1, 99)), "</code>", ""]
    others = [r.randrange(pages) for _ in range(r.randint(1, 4))]
    lines += ["Related: " + ", ".join("[[%s|%s]]" % (page_id(seed, pages, j), textgen.title(common.item_rng(seed, "dokuwiki", j))) for j in others), ""]
    lines += ["See also [[https://example.org/%s|an outside page]] and **%s** with //%s//." % (textgen.word(r), textgen.word(r), textgen.word(r)), ""]
    if media and r.random() < 0.2:
        lines += ["{{%s?200|A picture}}" % media_id(seed, pages, r.randrange(media)), ""]
    return ns, name, "\n".join(lines)


def media_id(seed, pages, m):
    return "area_%02d:pic_%d.png" % (m % top_count(pages), m)


def make_media(seed, m):
    r = common.item_rng(seed, "dokuwiki", m, "media")
    return textgen.png(64, 48, textgen.base_rows(64, 48, r.randrange(256)), r.randbytes(r.randint(1500, 5000)))


def make_changes(seed, now, i, ns, name):
    r = common.item_rng(seed, "dokuwiki", i, "changes")
    t = now - datetime.timedelta(days=r.randint(30, 900))
    out = []
    for n in range(r.randint(1, 4)):
        out.append("%d\t127.0.0.1\t%s\t%s:%s\t%s\t%s\t" % (int(t.timestamp()), "C" if n == 0 else "E", ns, name, r.choice(USERS), "created" if n == 0 else textgen.title(r)))
        t += datetime.timedelta(days=r.randint(1, 60), hours=r.randint(0, 20))
        if t > now:
            break
    return "\n".join(out) + "\n"


def write_page(ctx, root, pages, media, i):
    ns, name, text = make_page(ctx.seed, pages, media, i)
    sub = Path(*ns.split(":"))
    common.atomic_write(root / "data" / "pages" / sub / (name + ".txt"), text, 0o644, 0o755)
    common.atomic_write(root / "data" / "meta" / sub / (name + ".changes"), make_changes(ctx.seed, ctx.now, i, ns, name), 0o644, 0o755)


def run(ctx):
    root = ctx.folder
    pages = ctx.counts["pages"]
    media = max(1, pages // 20)
    common.leftover_temp_files(ctx.folder)
    local = "<?php\n$conf['title'] = 'Invented Office Wiki';\n$conf['start'] = 'start';\n"
    common.atomic_write(root / "conf" / "local.php", local, 0o644, 0o755)
    common.atomic_write(root / "conf" / "interwiki.conf", "inv\thttps://example.org/{NAME}\n", 0o644, 0o755)
    todo = [i for i in range(pages) if not (root / "data" / "pages" / Path(*location(ctx.seed, pages, i)[0].split(":")) / (location(ctx.seed, pages, i)[1] + ".txt")).exists()]
    progress = common.Progress("dokuwiki pages", pages, pages - len(todo))
    partial = False
    try:
        common.run_parallel(todo, lambda i: write_page(ctx, root, pages, media, i), ctx.workers, ctx.budget, progress)
        for m in range(media):
            target = root / "data" / "media" / Path(*media_id(ctx.seed, pages, m).split(":"))
            if not target.exists() and ctx.budget.take():
                common.atomic_write(target, make_media(ctx.seed, m), 0o644, 0o755)
    except common.Partial:
        partial = True
    got_pages = sum(1 for _ in (root / "data" / "pages").rglob("*.txt"))
    got_media = sum(1 for _ in (root / "data" / "media").rglob("*.png")) if (root / "data" / "media").exists() else 0
    return {"pages": got_pages}, {"media": got_media, "media_expected": media, "import_folder": str(root)}, partial or got_media < media
