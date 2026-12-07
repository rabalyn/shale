#!/usr/bin/env python3
"""A synthetic vault of the shape of the owner's (#1104, DEV-124): about 1500 notes and about 2000 links, about 60 % of
them ticket notes in the exact format of the Zammad add-on (front matter, `## n. who, date, kind` headings with a
`zammad-article` block, attachments as files next to the note), the rest ordinary notes of mixed length (one of about
2000 lines), tasks, tags and folders. Much of the text is German with umlauts (a fast path of the code that only
holds for ASCII must not be the one that is measured).

Everything is generated from a seed: the same arguments give the same bytes. Nothing of a real vault, mail or ticket
is read or used. Python 3 standard library only.

    make-vault.py OUT_DIR [--seed N] [--notes N] [--repo] [--tickets-share 0.6]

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


def make(out, seed=1104, notes=1500, tickets_share=0.6, link_target=2000, repo=False):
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
    a = ap.parse_args()
    st = make(a.out, a.seed, a.notes, a.tickets_share, a.links, a.repo)
    for k, v in st.items():
        print(f"{k}: {v}")


if __name__ == "__main__":
    main()
