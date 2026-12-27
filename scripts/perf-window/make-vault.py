#!/usr/bin/env python3
"""A synthetic vault of the shape of the owner's (#1104, DEV-127): about 1500 notes and about 2000 links, about 60 % of
them ticket notes in the exact format of the Zammad add-on (front matter, `## n. who, date, kind` headings with a
`zammad-article` block, attachments as files next to the note), the rest ordinary notes of mixed length (one of about
2000 lines), tasks, tags and folders. Much of the text is German with umlauts (a fast path of the code that only
holds for ASCII must not be the one that is measured).

Everything is generated from a seed: the same arguments give the same bytes. Nothing of a real vault, mail or ticket
is read or used. Python 3 standard library only.

    make-vault.py OUT_DIR [--seed N] [--notes N] [--repo] [--tickets-share 0.6]
                  [--pictures N] [--pdfs N] [--book-pages N] [--book-pictures N]    (the memory harness, #1448, DEV-204)

`--pictures N` and `--pdfs N` add N pictures (PNG of 1600 x 1200, made from four generated base images with other bytes in each file)
and N PDFs of 6 pages of text below `Anhang/`, one note `Bilderwand` that shows up to 200 of the pictures and one note `Dokumente` that
links the PDFs. `--book-pages N` adds a book of about N pages as the folder `Buch/` (a folder note, chapters of about five pages with
headings, tables, formulas and footnotes, and `--book-pictures N` pictures) and the same text as the one note `Buch-Einzelnote`
(for the exports that take one note). These files are made after everything else from a random generator of their own, so a vault
made without the options is byte for byte the vault made before they existed.

OUT_DIR must not exist or must be empty. With --repo the folder is a git repository with one commit (no global git
configuration is read; the author is a fixed pretend one).
"""
import argparse
import hashlib
import os
import random
import struct
import subprocess
import sys
import zlib
from datetime import datetime, timedelta, timezone

WORDS = """Drucker Netzwerk Zugang Passwort Rechner Bildschirm Tastatur Anmeldung Fehlermeldung Rückmeldung Störung Übertragung
Verbindung Größe Änderung Öffnungszeiten Überweisung Rechnung Angebot Lieferung Bestellung Müller Schäfer Jürgen Käse Brötchen
Erklärung Prüfung Zählerstand Sicherheit Berechtigung Konfiguration Aktualisierung Datensicherung Wiederherstellung Löschung
Termin Besprechung Auftrag Kunde Mitarbeiter Abteilung Büro Gebäude Straße Wärme Kälte Fenster Tür Schlüssel Maßnahme Gruß
Server Backup Update Lizenz Vertrag Monitor Laptop Drucken Scannen Telefon Headset Kamera Mikrofon Freigabe Ordner Datei
Projekt Planung Umsetzung Ergebnis Auswertung Bericht Protokoll Entscheidung Frage Antwort Problem Lösung Idee Notiz
Küche Garten Reise Urlaub Wochenende Einkauf Rezept Zwiebel Kartoffel Äpfel Birnen Mühle Bäcker Fleischer Löffel Gabel""".split()
SMALL = """und oder aber weil dass nicht wir sie ich er es das die der den dem ein eine einen für über unter mit ohne nach vor bei
auch noch schon sehr ganz gerade heute morgen gestern bitte danke leider gerne müssen können würde wäre hätte ist sind war
wurde wird wurden hat haben kann soll muss darf zum zur vom im am""".split()
VERBS = ["prüfen", "klären", "bestellen", "anrufen", "schreiben", "aufräumen", "erledigen", "einrichten", "testen", "lesen",
         "planen", "ändern", "löschen", "sichern", "übertragen", "überprüfen", "zurücksetzen", "freischalten"]
FIRST = ["Anna", "Max", "Jürgen", "Sabine", "Jörg", "Ümit", "Käthe", "Björn", "Thomas", "Petra", "Stefan", "Lena", "Özlem",
         "Matthias", "Renate", "Hans", "Claudia", "Markus", "Ines", "Volker"]
LAST = ["Müller", "Schäfer", "Böhm", "Köhler", "Schröder", "Weiß", "Groß", "Hoffmann", "Wagner", "Becker", "Schulz", "Fuchs",
        "Jäger", "Lüders", "Ostermann", "Krüger", "Neumann", "Zimmermann", "Hartmann", "Brandt"]
PLAIN_NAMES = len(FIRST) * len(LAST)  # how many different people `person` can name
COMPANIES = ["Kunde GmbH", "Müller & Söhne", "Bäckerei Schröder", "Stadtwerke Süd", "Ärztehaus Nord", "Öko-Markt eG", "Fuchs Logistik"]
STATES = ["open", "new", "pending reminder", "closed"]
PRIOS = ["1 low", "2 normal", "3 high"]
GROUPS = ["1st Level", "2nd Level", "Support", "Buchhaltung"]
TAGS = ["projekt", "idee", "wichtig", "haushalt", "arbeit", "lesen", "reise", "technik", "übung", "später"]
FOLDERS = ["Projekte", "Wissen", "Haushalt", "Reisen", "Lesen", "Archiv/2024", "Archiv/2025", "Technik/Netzwerk", "Technik/Server"]


class Gen:
    def __init__(self, seed):
        self.r = random.Random(seed)

    def word(self):
        return self.r.choice(WORDS)

    def sentence(self):
        r = self.r
        n = r.randint(5, 16)
        out = []
        for i in range(n):
            out.append(self.word() if r.random() < 0.38 else r.choice(SMALL))
        s = " ".join(out)
        s = s[0].upper() + s[1:]
        if r.random() < 0.15:
            s += ", " + " ".join(r.choice(SMALL) for _ in range(2)) + " " + self.word()
        if r.random() < 0.1:
            s += " (" + self.word() + ")"
        return s + r.choice([".", ".", ".", ".", "!", "?"])

    def paragraph(self, lo=1, hi=5):
        return " ".join(self.sentence() for _ in range(self.r.randint(lo, hi)))

    def person(self):
        return f"{self.r.choice(FIRST)} {self.r.choice(LAST)}"

    def title(self):
        return " ".join(self.word() for _ in range(self.r.randint(2, 4)))


def iso(dt):
    return dt.strftime("%Y-%m-%dT%H:%M:%SZ")


def write(root, rel, text, when=None):
    p = os.path.join(root, *rel.split("/"))
    os.makedirs(os.path.dirname(p), exist_ok=True)
    mode = "wb" if isinstance(text, bytes) else "w"
    with open(p, mode, **({} if mode == "wb" else {"encoding": "utf-8", "newline": "\n"})) as f:
        f.write(text)
    if when is not None:
        t = when.timestamp()
        os.utime(p, (t, t))
    return p


def png(r):
    """A small valid PNG (16x16, one colour), generated."""
    raw = b"".join(b"\x00" + bytes([r.randint(0, 255)] * 3) * 16 for _ in range(16))
    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 16, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def scalar(s):
    """A plain YAML scalar when it can be, else quoted (what the add-on's `scalar` does, in short)."""
    if s and s == s.strip() and not any(c in s for c in ':#[]{},"\'`') and not s[0] in "-?:&*!|>%@" and s.lower() not in ("true", "false", "null", "yes", "no"):
        try:
            float(s)
        except ValueError:
            return s
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


# ---------------------------------------------------------------- pictures, PDFs and a book (#1448): added after everything else, own random generator


_BASES = {}


def _chunk(tag, data):
    c = struct.pack(">I", len(data)) + tag + data
    return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)


NOISE = (0.02, 0.05, 0.10, 0.20)  # the share of rows of base image k that are random bytes: files of about 0.1, 0.3, 0.6 and 1.2 MB


def base_png(k, w=1600, h=1200):
    """The IDAT of generated base image k: stripes of a colour ramp, brighter bands, and bands of random bytes (seeded: the same every time)
    that make the file as big as a photo's JPEG (the random bands do not compress); made once per process."""
    if k not in _BASES:
        r = random.Random(f"base-{k}")
        ramp = bytes(((i * (3 + k)) >> 1) & 255 for i in range(w * 3 + 256))
        flip = bytes(255 - i for i in range(256))
        noisy = set(r.sample(range(h), int(h * NOISE[k])))
        rows = []
        for y in range(h):
            row = ramp[(y * (k + 2)) % 256 :][: w * 3]
            rows.append(b"\x00" + (r.randbytes(w * 3) if y in noisy else row.translate(flip) if (y // 150) % 2 else row))
        _BASES[k] = zlib.compress(b"".join(rows), 6)
    return _BASES[k]


def photo(r, w=1600, h=1200):
    """A PNG of w x h: one of four base images, and a text chunk of random bytes (0 to 4 KB) so that no two files are alike."""
    k = r.randrange(4)
    note = bytes(r.randrange(256) for _ in range(r.randrange(64, 4096))).hex().encode()
    return b"\x89PNG\r\n\x1a\n" + _chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + _chunk(b"tEXt", b"Comment\0" + note) + _chunk(b"IDAT", base_png(k, w, h)) + _chunk(b"IEND", b"")


def pdf_bytes(g, pages=6, lines=42):
    """A PDF of `pages` pages of German text (Helvetica, WinAnsi), with a correct cross reference table."""
    def esc(t):
        return t.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")

    objs = ["<< /Type /Catalog /Pages 2 0 R >>", None, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"]
    kids = []
    for p in range(pages):
        text = ["BT /F1 11 Tf 14 TL 50 790 Td"] + [f"({esc(g.sentence()[:95])}) '" for _ in range(lines)] + ["ET"]
        stream = "\n".join(text).encode("cp1252", "replace")
        objs.append(b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream")
        objs.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents {4 + 2 * p} 0 R >>")
        kids.append(f"{5 + 2 * p} 0 R")
    objs[1] = f"<< /Type /Pages /Kids [{' '.join(kids)}] /Count {pages} >>"
    out, offs = bytearray(b"%PDF-1.4\n"), []
    for i, o in enumerate(objs, 1):
        offs.append(len(out))
        out += f"{i} 0 obj\n".encode() + (o if isinstance(o, bytes) else o.encode()) + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode() + b"".join(f"{o:010d} 00000 n \n".encode() for o in offs)
    return bytes(out) + f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()


def add_media(root, pictures, pdfs, seed, stats):
    """`pictures` PNGs and `pdfs` PDFs below Anhang/, the note Bilderwand with up to 200 of the pictures and the note Dokumente."""
    r = random.Random(f"{seed}-media")
    g = Gen(seed + 7)
    when = datetime(2026, 11, 1, 8, 0, 0, tzinfo=timezone.utc)
    pics = [f"Anhang/Bilder/bild-{i:05d}.png" for i in range(1, pictures + 1)]
    docs = [f"Anhang/PDF/dokument-{i:04d}.pdf" for i in range(1, pdfs + 1)]
    for rel in pics:
        write(root, rel, photo(r), when)
    for rel in docs:
        write(root, rel, pdf_bytes(g), when)
    if pics:
        shown = pics[:200]
        write(root, "Bilderwand.md", "---\ntitle: Bilderwand\n---\n\n# Bilderwand\n\n" + "\n\n".join(f"![[{p}]]" for p in shown) + "\n", when)
    if docs:
        write(root, "Dokumente.md", "---\ntitle: Dokumente\n---\n\n# Dokumente\n\n" + "\n".join(f"- [[{d}]]" for d in docs) + "\n", when)
    stats["pictures"], stats["pdfs"] = pictures, pdfs


def chapter_text(g, r, n, words, pics, foot):
    """One chapter of the book: headings, paragraphs with inline formulas and footnote marks, tables, display formulas, pictures."""
    body, count, notes = [f"# Kapitel {n}: {g.title()}", ""], 0, []
    while count < words:
        c = r.random()
        if c < 0.12:
            body += [f"## {g.title()}", ""]
        elif c < 0.2:
            body += ["| Name | Wert | Notiz |", "|---|---|---|"] + [f"| {g.word()} | {r.randint(1, 500)} | {g.word()} |" for _ in range(r.randint(3, 6))] + [""]
        elif c < 0.27:
            body += ["$$", f"x_{{{r.randint(1, 9)}}} = \\frac{{a + {r.randint(1, 9)}}}{{b^2}} + \\sum_{{i=1}}^{{n}} i", "$$", ""]
        else:
            para = g.paragraph(2, 5)
            if r.random() < 0.3:
                para += f" Es gilt $a_{r.randint(1, 9)}^2 + b^2 = c^2$."
            if r.random() < 0.25:
                notes.append(f"[^k{n}-{len(notes) + 1}]: {g.sentence()}")
                para += f"[^k{n}-{len(notes)}]"
            body += [para, ""]
            count += len(para.split())
        if pics and r.random() < 0.08:
            body += [f"![[{pics.pop(0)}|480]]", ""]
    body += [""] + notes
    return "\n".join(body) + "\n"


def add_book(root, pages, pictures, seed, stats):
    """The folder Buch/ (folder note, chapters of about five pages, pictures in Buch/Bilder/) and the one note Buch-Einzelnote."""
    r = random.Random(f"{seed}-book")
    g = Gen(seed + 11)
    when = datetime(2026, 11, 2, 8, 0, 0, tzinfo=timezone.utc)
    chapters = max(3, pages // 5)
    pics = [f"Buch/Bilder/bild-{i:03d}.png" for i in range(1, pictures + 1)]
    for rel in pics:
        write(root, rel, photo(r), when)
    left, texts = list(pics), []
    for n in range(1, chapters + 1):
        # the pictures are spread: this chapter takes its share first, the rest are placed by chance
        share = [left.pop(0) for _ in range(min(len(left), -(-len(pics) // chapters)))]
        text = chapter_text(g, r, n, 450 * pages // chapters, share, n)
        text += "".join(f"\n![[{p}|480]]\n" for p in share)  # the pictures that chance did not place
        texts.append(text)
        write(root, f"Buch/{n:02d} Kapitel.md", text, when)
    head = "---\ntitle: Das Buch\nauthor: Anna Müller\ndate: 2026-11-02\n---\n\n"
    write(root, "Buch/Buch.md", head + "# Das Buch\n\nEin erzeugtes Buch für die Messung.\n", when)
    write(root, "Buch-Einzelnote.md", head + "\n".join(texts), when)
    stats["book_pages"], stats["book_chapters"], stats["book_pictures"] = pages, chapters, pictures


def make(out, seed=1104, notes=1500, tickets_share=0.6, link_target=2000, repo=False, pictures=0, pdfs=0, book_pages=0, book_pictures=0):
    g = Gen(seed)
    r = g.r
    root = out
    os.makedirs(root, exist_ok=True)
    if os.listdir(root):
        sys.exit(f"{root} is not empty")
    base = datetime(2026, 12, 1, 8, 0, 0, tzinfo=timezone.utc)
    stats = {"notes": 0, "tickets": 0, "links": 0, "tasks": 0, "attachments": 0, "lines": 0, "umlaut_notes": 0}
    n_tickets = int(notes * tickets_share)
    n_contacts = max(7, notes * 40 // 1500)
    n_plain = notes - n_tickets - n_contacts
    acct = "addons/Zammad-Tickets"
    cont = "addons/Zammad-Kontakte/2026/09"

    def count(text, rel):
        stats["notes"] += 1
        stats["lines"] += text.count("\n") + 1
        stats["links"] += text.count("[[")
        stats["tasks"] += sum(1 for l in text.split("\n") if l.startswith(("- [ ]", "- [x]")))
        if any(c in text for c in "äöüÄÖÜß"):
            stats["umlaut_notes"] += 1

    # --- contacts (the second note family of the add-on)
    people = []
    seen = set()
    while len(people) < n_contacts:
        nm = g.person()
        if n_contacts > PLAIN_NAMES and len(people) >= PLAIN_NAMES // 2:
            nm += f"-{r.choice(LAST)}"  # a double name: a large vault has more people than the lists have plain names
        if nm in seen:
            continue
        seen.add(nm)
        people.append(nm)
        txt = f"---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: {len(people) + 10}\nname: {nm}\n---\n\n# {nm}\n\n## My notes\n"
        write(root, f"{cont}/{nm}.md", txt, base - timedelta(days=400))
        count(txt, nm)
    agents = people[:6]
    customers = people[6:]

    def pl(nm):
        return f'"[[{cont}/{nm}|{nm}]]"'

    # --- ordinary notes: names first, so that tickets and notes can link to them
    plain = []
    for i in range(n_plain):
        folder = r.choice([""] * 3 + FOLDERS)
        if r.random() < 0.15:
            d = base - timedelta(days=r.randint(0, 600))
            folder, name = f"Journal/{d.year}", d.strftime("%Y-%m-%d") + f"-{i}"
        else:
            name = f"{g.title()} {i}"
        plain.append((folder, name))

    def wl(k):
        folder, name = plain[k]
        return f"[[{(folder + '/' if folder else '') + name}|{name.rsplit(' ', 1)[0]}]]" if r.random() < 0.4 else f"[[{(folder + '/' if folder else '') + name}]]"

    # --- tickets
    ticket_links = []
    for t in range(n_tickets):
        number = 10000 + t
        created = base - timedelta(days=r.randint(5, 540), hours=r.randint(0, 23), minutes=r.randint(0, 59))
        title = g.title()
        owner = r.choice(agents)
        customer = r.choice(customers)
        n_art = r.choice([1, 2, 2, 3, 3, 4, 5, 6, 8, 12, 20, 35]) if r.random() > 0.04 else r.randint(60, 90)
        linked = r.random() < 0.25
        involved = [customer, owner] + ([r.choice(customers)] if r.random() < 0.3 else [])
        has_files = r.random() < 0.08
        rel_dir = f"{acct}/{created.year}/{created.month:02d}"
        fname = f"{number} {title}"
        files_dir = f"{acct}/data/{created.year}/{created.month:02d}/{fname} files"
        fm = ["---", "type: zammad-ticket", "zammad-account: Work", f"zammad-id: {t + 1}", f"zammad-url: https://zammad.example/#ticket/zoom/{t + 1}",
              f'number: "{number}"', f"title: {scalar(title)}", f"state: {r.choice(STATES)}", f"priority: {r.choice(PRIOS)}", f"group: {r.choice(GROUPS)}"]
        if linked:
            fm += [f"owner: {pl(owner)}", f"customer: {pl(customer)}", "people: [" + ", ".join(pl(p) for p in involved) + "]"]
        else:
            fm += [f"owner: {owner}", f"customer: {customer}", "people: [" + ", ".join(involved) + "]"]
        fm += [f"organization: {scalar(r.choice(COMPANIES))}", f"created: {iso(created)}", f"updated: {iso(created + timedelta(days=r.randint(0, 20)))}",
               f"articles: {n_art}", "zammad-queries: [alle]"]
        if r.random() < 0.5:
            fm.append("tags: [" + ", ".join("zammad/" + x for x in r.sample(["dringend", "hardware", "vpn", "drucker", "konto"], r.randint(1, 3))) + "]")
        fm += [f"zammad-updated-at: {iso(created)[:-1]}.000Z", f"zammad-hash: {hashlib.md5(f'{seed}-{t}'.encode()).hexdigest()}", "---", "", f"# {title}", ""]
        body = fm
        file_no = 0
        for a in range(1, n_art + 1):
            when = created + timedelta(hours=a * r.randint(1, 30))
            sender = r.choice(["Customer", "Customer", "Agent"])
            who = customer if sender == "Customer" else owner
            kind = r.choice(["mail", "mail", "note", "phone"])
            body.append(f"## {a}. {who}, {when.strftime('%Y-%m-%d %H:%M')}, {kind}")
            body.append("")
            body.append("```zammad-article")
            body += [f"id: {t * 100 + a}", f"sender: {sender}", "type: " + {"mail": "email", "note": "note", "phone": "phone"}[kind], f"internal: {'true' if kind == 'note' else 'false'}"]
            body += [f"from: {who} <{who.split()[0].lower()}@kunde.example>".replace("ü", "ue").replace("ö", "oe").replace("ä", "ae"), "to: support@example.com", f"subject: {scalar(title)}", f"date: {iso(when)}"]
            att = []
            if has_files and r.random() < 0.3:
                for _ in range(r.randint(1, 2)):
                    file_no += 1
                    att.append((file_no, r.choice(["Protokoll.txt", "Bildschirmfoto.png", "Fehlerprotokoll.log", "Übersicht.png"])))
            if att:
                body.append("attachments: [" + ", ".join(n for _, n in att) + "]")
            body += ["```", ""]
            paras = [g.paragraph(1, 4) for _ in range(r.choice([1, 1, 2, 3, 5]))]
            if r.random() < 0.3:
                paras.insert(1, "\n".join("> " + g.sentence() for _ in range(r.randint(2, 6))))
            if r.random() < 0.2:
                paras.append("\n".join(f"- {g.sentence()}" for _ in range(r.randint(2, 5))))
            if r.random() < 0.12:
                paras.append("```\n" + "\n".join(f"{g.word().lower()}={r.randint(1, 999)}" for _ in range(r.randint(3, 12))) + "\n```")
            paras.append(f"Mit freundlichen Grüßen\n{who}")
            body.append("\n\n".join(paras))
            body.append("")
            for n, nm in att:
                fn = f"{files_dir}/{t * 100 + a}-{n}-{nm}"
                data = png(r) if nm.endswith(".png") else (g.paragraph(5, 20) + "\n").encode()
                write(root, fn, data, when)
                stats["attachments"] += 1
                body.append(f"- {'!' if nm.endswith('.png') else ''}[[{fn}]]")
            if att:
                body.append("")
            ticket_links.append(None)
        body += ["## My notes", ""]
        if r.random() < 0.15 and plain:
            body.append(g.sentence() + " Siehe " + wl(r.randrange(len(plain))) + ".")
            body.append("")
        txt = "\n".join(body)
        write(root, f"{rel_dir}/{fname}.md", txt, created + timedelta(days=2))
        count(txt, fname)
        stats["tickets"] += 1

    # --- ordinary notes
    links_now = stats["links"]
    want_links = max(0, link_target - links_now)
    per_note = want_links / max(1, n_plain)
    big = r.randrange(n_plain)
    for i, (folder, name) in enumerate(plain):
        r.seed(seed * 100003 + i)
        kind = r.random()
        if i == big:
            n_par = 2000 // 3
            name_big = True
        else:
            name_big = False
            n_par = r.randint(1, 4) if kind < 0.6 else r.randint(8, 25) if kind < 0.92 else r.randint(100, 180)
        body = []
        tags = r.sample(TAGS, r.randint(0, 3))
        fm = ["---", f"title: {scalar(name.rsplit(' ', 1)[0])}", f"created: {iso(base - timedelta(days=r.randint(0, 600)))[:10]}"]
        if tags:
            fm.append("tags: [" + ", ".join(tags) + "]")
        fm += ["---", ""]
        body += fm + [f"# {name.rsplit(' ', 1)[0]}", ""]
        n_links = int(per_note) + (1 if r.random() < per_note - int(per_note) else 0)
        if kind > 0.92 and not name_big:
            n_links += 4
        for p in range(n_par):
            c = r.random()
            if c < 0.12:
                body += [f"{'#' * r.randint(2, 3)} {g.title()}", ""]
            elif c < 0.25:
                body += [f"- [{'x' if r.random() < 0.4 else ' '}] {r.choice(VERBS).capitalize()} {g.word()} {g.sentence()[:40]}" for _ in range(r.randint(1, 5))] + [""]
            elif c < 0.42:
                body += [f"- {g.sentence()}" for _ in range(r.randint(2, 6))] + [""]
            elif c < 0.46:
                body += ["| Name | Wert | Notiz |", "|---|---|---|"] + [f"| {g.word()} | {r.randint(1, 500)} | {g.word()} |" for _ in range(r.randint(2, 5))] + [""]
            elif c < 0.50:
                body += ["```text", g.sentence(), g.sentence(), "```", ""]
            elif c < 0.54:
                body += ["> " + g.sentence(), ""]
            else:
                para = g.paragraph(1, 4)
                if n_links > 0 and r.random() < 0.5 and len(plain) > 1:
                    k = r.randrange(len(plain))
                    para += " Siehe " + wl(k) + "."
                    n_links -= 1
                if r.random() < 0.08:
                    para += " #" + r.choice(TAGS)
                body += [para, ""]
        while n_links > 0:
            if r.random() < 0.3 and n_tickets:
                number = 10000 + r.randrange(n_tickets)
                body += [f"Ticket {number} dazu.", ""]  # plain text, so that the count of [[links]] stays about the target
            else:
                body += ["Mehr: " + wl(r.randrange(len(plain))), ""]
            n_links -= 1
        txt = "\n".join(body)
        write(root, f"{(folder + '/' if folder else '')}{name}.md", txt, base - timedelta(days=r.randint(1, 600)))
        count(txt, name)
        if name_big:
            stats["big_note"] = f"{(folder + '/' if folder else '')}{name}.md"
            stats["big_lines"] = txt.count("\n") + 1
    r = g.r
    if pictures or pdfs:
        add_media(root, pictures, pdfs, seed, stats)
    if book_pages:
        add_book(root, book_pages, book_pictures, seed, stats)
    if repo:
        env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull, "GIT_AUTHOR_NAME": "Perf", "GIT_AUTHOR_EMAIL": "perf@example.invalid",
               "GIT_COMMITTER_NAME": "Perf", "GIT_COMMITTER_EMAIL": "perf@example.invalid", "GIT_AUTHOR_DATE": "2026-12-01T08:00:00Z", "GIT_COMMITTER_DATE": "2026-12-01T08:00:00Z"}
        for cmd in (["init", "-q", "-b", "main"], ["add", "-A"], ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "synthetic vault"]):
            subprocess.run(["git", "-C", root] + cmd, check=True, env=env)
    return stats


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out")
    ap.add_argument("--seed", type=int, default=1104)
    ap.add_argument("--notes", type=int, default=1500)
    ap.add_argument("--tickets-share", type=float, default=0.6)
    ap.add_argument("--links", type=int, default=2000, help="about this many [[links]] in all")
    ap.add_argument("--repo", action="store_true", help="make the folder a git repository with one commit")
    ap.add_argument("--pictures", type=int, default=0, help="N pictures of 1600 x 1200 below Anhang/Bilder and the note Bilderwand")
    ap.add_argument("--pdfs", type=int, default=0, help="N PDFs of 6 pages below Anhang/PDF and the note Dokumente")
    ap.add_argument("--book-pages", type=int, default=0, help="a book of about N pages: the folder Buch/ and the note Buch-Einzelnote")
    ap.add_argument("--book-pictures", type=int, default=0, help="pictures in the book (with --book-pages)")
    a = ap.parse_args()
    st = make(a.out, a.seed, a.notes, a.tickets_share, a.links, a.repo, a.pictures, a.pdfs, a.book_pages, a.book_pictures)
    for k, v in st.items():
        print(f"{k}: {v}")


if __name__ == "__main__":
    main()
