#!/usr/bin/env python3
"""The event of the meeting video (#1351) on the running CalDAV test stack. No argument: print it. `delete`: remove it, before
part 1 is recorded again. `replies`: the attendees answer (two decline), after part 1 and before part 2."""
import base64, re, ssl, sys, urllib.request
import os
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))  # the repository
CA = os.path.join(ROOT, "tests", "caldav-env", "certs", "ca.crt")
BASE = "https://localhost:15232"
CTX = ssl.create_default_context(cafile=CA)
CTX.verify_flags &= ~ssl.VERIFY_X509_STRICT  # the test CA has no key identifier; it is still checked
AUTH = "Basic " + base64.b64encode(b"shale:shale-test-pw").decode()  # the test stack's seeded user
def req(method, path, body=None, headers=None):
    r = urllib.request.Request(BASE + path, data=body, method=method, headers={"Authorization": AUTH, **(headers or {})})
    with urllib.request.urlopen(r, context=CTX) as f:
        return f.read().decode()
def events():
    listing = req("PROPFIND", "/shale/work/", headers={"Depth": "1"})
    for href in re.findall(r"<(?:\w+:)?href>([^<]+\.ics)</", listing):
        yield href, req("GET", href)
if sys.argv[1:] == ["replies"]:
    # the part-2 story: two people declined since the meeting note was made
    for href, ics in events():
        if "Room panel review" not in ics:
            continue
        for who in ("mira", "tom"):
            ics = re.sub(r"PARTSTAT=[A-Z-]+(:mailto:%s@)" % who, r"PARTSTAT=DECLINED\1", ics.replace("\r\n ", ""))
        for who in ("nora", "ben", "grace"):
            ics = re.sub(r"PARTSTAT=[A-Z-]+(:mailto:%s@)" % who, r"PARTSTAT=ACCEPTED\1", ics)
        ics = re.sub(r"(DTSTAMP|LAST-MODIFIED):\d{8}T\d{6}Z", r"\1:20261229T160000Z", ics)
        req("PUT", href, ics.encode(), {"Content-Type": "text/calendar"})
        print("replied", href)
    sys.exit()
for href, ics in events():
    if "Room panel review" in ics:
        if sys.argv[1:] == ["delete"]:
            req("DELETE", href)
            print("deleted", href)
        else:
            print(href)
            print(ics)
