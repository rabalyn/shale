#!/usr/bin/env python3
"""Seed of Shale's Paperless-ngx test stack (DMS-007): a fixed set of fictional documents through the REST API.

Usage: seed_paperless.py <base url>   (python 3 standard library only)

Everything here is made up: the names, the amounts and the texts. The seed is repeatable: every document has a fixed archive
serial number, which is its key; `seed` uploads only the documents whose number is not there yet, and creates only the
correspondents, document types and tags that are missing, so a second run changes nothing. The pair that is one file uploaded
twice (DMS-020, the duplicate check) is the one case where two documents hold the same bytes.

The calls are the ones Shale makes (API version 10, Paperless-ngx 3.x): basic authentication with the admin of the stack, which
is a test value (compose.yaml).
"""
import base64
import json
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

USER = "admin"
PASSWORD = "shale-test-pw"

CORRESPONDENTS = ["Müller & Söhne GmbH", "Finanzamt Mitte", 'Stadtwerke "Nord" AG', "O'Brien Ltd"]
DOCUMENT_TYPES = ["Rechnung", "Vertrag", "Bescheid", "Kontoauszug", "Quittung"]
TAGS = ["finanzen", "2024", "wichtig", "Wohnung", "<b>markup</b>"]

LONG_TITLE = ("Sehr langer Titel mit vielen Wörtern – " * 4)[:126] + "!"
assert len(LONG_TITLE) == 127, len(LONG_TITLE)  # the longest title Paperless keeps (it cuts a longer one to 127)

# (archive serial number, title, correspondent, document type, tags, created, file kind, text of the page)
# The title column is what the tests search for; a second line of text makes the bytes of every document its own.
DOCUMENTS = [
    (1, "Rechnung Müller & Söhne März 2024", "Müller & Söhne GmbH", "Rechnung", ["finanzen", "2024"], "2024-03-04", "pdf", "Rechnung 2024-0042, Betrag 119,00 EUR"),
    (2, "Café Zürich – Quittung", None, "Quittung", ["finanzen"], "2024-05-17", "pdf", "Quittung Cafe Zuerich, 2 Kaffee, 7,80 EUR"),
    (3, 'Vertrag "Hausmeisterdienst" – § 3 Abs. 2', 'Stadtwerke "Nord" AG', "Vertrag", ["wichtig", "Wohnung"], "2023-11-01", "pdf", "Vertrag Hausmeisterdienst, Laufzeit 12 Monate"),
    (4, "O'Brien's invoice #42", "O'Brien Ltd", "Rechnung", ["finanzen"], "2024-01-22", "pdf", "Invoice 42 from O'Brien Ltd, 300 GBP"),
    (5, LONG_TITLE, None, None, [], "2022-06-30", "pdf", "Ein Dokument mit sehr langem Titel"),
    (6, '<script>alert("x")</script> & <img src=x onerror=alert(1)>', None, None, ["<b>markup</b>"], "2024-02-29", "pdf", "Dokument mit HTML im Titel"),
    (7, "**Fett** [Link](https://evil.example/path) `Code` # Titel", None, None, [], "2024-07-07", "pdf", "Dokument mit Markdown im Titel"),
    (8, "[[Wikilink]] und ]] Klammern [[", None, None, [], "2024-08-08", "pdf", "Dokument mit Klammern im Titel"),
    (9, "Steuerbescheid 2023", "Finanzamt Mitte", "Bescheid", ["finanzen", "wichtig"], "2024-04-10", "pdf", "Einkommensteuerbescheid 2023, Erstattung 412,10 EUR"),
    (10, "Kontoauszug Dezember 2023", None, "Kontoauszug", ["finanzen"], "2024-01-03", "pdf", "Kontoauszug 12/2023, Endsaldo 1.234,56 EUR"),
    (11, "Mietvertrag Wohnung 3. OG", None, "Vertrag", ["Wohnung", "wichtig"], "2021-09-15", "pdf", "Mietvertrag Wohnung dritter Stock links"),
    (12, "請求書 2024 – Привет мир", None, "Rechnung", ["2024"], "2024-09-09", "pdf", "Invoice with CJK and Cyrillic title"),
    (13, "Notiz ohne Absender", None, None, [], "2024-10-01", "txt", "Eine Textdatei ohne Korrespondent, Typ und Etikett.\n"),
    # the first document again, byte for byte, under another title and number: the duplicate (DMS-020)
    (14, "Rechnung Müller (Zweitkopie)", "Müller & Söhne GmbH", "Rechnung", ["finanzen"], "2024-03-05", "pdf", None),
]
DUPLICATE_OF = {14: 1}

EXPECTED = {"documents": len(DOCUMENTS), "correspondents": len(CORRESPONDENTS), "document_types": len(DOCUMENT_TYPES), "tags": len(TAGS)}

BASE = ""
AUTH = "Basic " + base64.b64encode(f"{USER}:{PASSWORD}".encode()).decode()


def request(method, path, body=None, headers=None):
    h = {"Authorization": AUTH, "Accept": "application/json; version=10"}
    h.update(headers or {})
    req = urllib.request.Request(BASE + path, data=body, method=method, headers=h)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read()
            return r.status, (json.loads(raw) if raw else None)
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")


def get(path):
    status, data = request("GET", path)
    if status != 200:
        sys.exit(f"GET {path}: {status} {data}")
    return data


def post_json(path, obj):
    status, data = request("POST", path, json.dumps(obj).encode(), {"Content-Type": "application/json"})
    if status not in (200, 201):
        sys.exit(f"POST {path}: {status} {data}")
    return data


def ensure(kind, names):
    """The ids of the named correspondents, document types or tags; makes the missing ones. No automatic matching."""
    ids = {}
    for name in names:
        found = get(f"/api/{kind}/?name__iexact={urllib.parse.quote(name)}")["results"]
        if found:
            ids[name] = found[0]["id"]
        else:
            ids[name] = post_json(f"/api/{kind}/", {"name": name, "match": "", "matching_algorithm": 0})["id"]
    return ids


def pdf(text):
    """A one-page PDF with the text on it (Helvetica, Latin-1), made by hand: no tool is needed and the bytes are fixed."""
    def esc(s):
        out = ""
        for ch in s:
            b = ch.encode("latin-1", "replace")[0]
            out += f"\\{b:03o}" if ch in "()\\" or b > 126 or b < 32 else ch
        return out
    stream = f"BT /F1 14 Tf 72 720 Td ({esc(text)}) Tj ET".encode("latin-1")
    objs = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length " + str(len(stream)).encode() + b" >>\nstream\n" + stream + b"\nendstream",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    ]
    out = b"%PDF-1.4\n"
    offsets = []
    for i, o in enumerate(objs, 1):
        offsets.append(len(out))
        out += f"{i} 0 obj\n".encode() + o + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n".encode()
    for off in offsets:
        out += f"{off:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return out


def multipart(fields, filename, content, mime):
    boundary = "----shale-seed-boundary-7c1e"
    body = b""
    for name, value in fields:
        body += f'--{boundary}\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n'.encode() + value.encode("utf-8") + b"\r\n"
    body += f'--{boundary}\r\nContent-Disposition: form-data; name="document"; filename="{filename}"\r\nContent-Type: {mime}\r\n\r\n'.encode()
    body += content + f"\r\n--{boundary}--\r\n".encode()
    return body, {"Content-Type": f"multipart/form-data; boundary={boundary}"}


def wait_task(task_id):
    end = time.time() + 180
    while time.time() < end:
        found = get(f"/api/tasks/?task_id={task_id}")
        task = (found if isinstance(found, list) else found.get("results", found))[0] if found else None
        if task and task["status"].lower() in ("success", "failure", "revoked"):
            return task
        time.sleep(1)
    sys.exit(f"task {task_id} did not finish within 180 s")


def main():
    global BASE
    BASE = sys.argv[1].rstrip("/")
    correspondents = ensure("correspondents", CORRESPONDENTS)
    types = ensure("document_types", DOCUMENT_TYPES)
    tags = ensure("tags", TAGS)
    uploaded = 0
    bytes_of = {}
    for asn, title, corr, dtype, doc_tags, created, kind, text in DOCUMENTS:
        if kind == "txt":
            content, name, mime = text.encode("utf-8"), f"seed-{asn:02d}.txt", "text/plain"
        else:
            content = bytes_of[DUPLICATE_OF[asn]] if asn in DUPLICATE_OF else pdf(f"Shale test seed {asn:02d}: {text}")
            name, mime = f"seed-{asn:02d}.pdf", "application/pdf"
        bytes_of[asn] = content
        if get(f"/api/documents/?archive_serial_number={asn}")["count"]:
            continue
        fields = [("title", title), ("created", created), ("archive_serial_number", str(asn))]
        if corr:
            fields.append(("correspondent", str(correspondents[corr])))
        if dtype:
            fields.append(("document_type", str(types[dtype])))
        fields += [("tags", str(tags[t])) for t in doc_tags]
        body, headers = multipart(fields, name, content, mime)
        status, task_id = request("POST", "/api/documents/post_document/", body, headers)
        if status != 200:
            sys.exit(f"upload of {name}: {status} {task_id}")
        task = wait_task(task_id)
        if task["status"].lower() != "success":
            sys.exit(f"upload of {name} failed: {task.get('result_message') or task.get('result')}")
        uploaded += 1
    counts = {
        "documents": get("/api/documents/?page_size=1")["count"],
        "correspondents": get("/api/correspondents/?page_size=1")["count"],
        "document_types": get("/api/document_types/?page_size=1")["count"],
        "tags": get("/api/tags/?page_size=1")["count"],
    }
    print(f"seed: {uploaded} document(s) uploaded now; " + ", ".join(f"{k} {v}" for k, v in counts.items()))
    if counts != EXPECTED:
        sys.exit(f"the stack holds {counts}, the seed expects {EXPECTED}: run 'paperless-env.sh reset' and 'up' for a clean stack")


main()
