"""The data file of the memory harness (#1448, DEV-203): `docs/perf/memory.jsonl`, one JSON record per run, schema 1.

A record holds numbers and plain words and nothing that identifies a computer's owner: no host name, user name, home folder or
other absolute path. `validate` refuses a record that breaks the schema or leaks one; `append` and `load` call it, so a bad
record never gets into the file. The time series of a run is not here: it stays in the run folder or in `--series DIR`.

Memory is in kB (what /proc says), processor time in seconds, durations in seconds. `kinds` are the process kinds of
memsample.py: `shale`, `helper:<add-on id>`, `program:<name>`; `roles` maps each kind to its role (Shale, Chat, Source, Importer,
Sink, Engine, program), which gives the colour in the charts.
"""
import getpass
import json
import os
import platform
import re
import socket

SCHEMA = 1
# `capped`: a process of a run under a memory cap was ended by the cap (DEV-217): a result, not a failed run
# `void`: the run says nothing about Shale's memory (DEV-229)
# `more-than` (Shale reached its limit: it needs more than that) and `not-measurable` (void twice) are never a number (DEV-230)
OUTCOMES = ("ok", "did-not-settle", "longer-than", "failed", "skipped", "capped", "void", "more-than", "not-measurable")
ROLES = ("Shale", "Chat", "Source", "Importer", "Sink", "Engine", "Other helper", "program")
TOP = {
    "schema": int, "point": str, "part": str, "stage": int, "run": int, "title": str, "params": dict, "shale": dict, "machine": dict, "date": str,
    "outcome": str, "reason": str, "pss_ok": bool, "settled": (dict, type(None)), "peak": (dict, type(None)), "kernel_peaks": dict, "cpu": dict,
    "roles": dict, "profile_disk": dict, "durations": dict, "disturbances": list,
}
# `servers`: the real memory of the stack copies' containers at the end of an account run (DEV-220, so `[servers_mb]` can be replaced by measured values)
# `limit`: the hard limit of Shale's group and what the kernel counted there, `servers_ended`: servers it ended (DEV-227)
# `cap`: the memory cap of a G point and what the kernel said (DEV-217); `kernel_only`: a run without a sampler, only the kernel's peaks at the end (H5, DEV-219)
OPTIONAL = {"phases": dict, "longer_than_s": (int, float), "attempt": dict, "harness": dict, "notes": list, "cap": dict, "kernel_only": bool, "servers": dict, "limit": dict, "servers_ended": list, "swap_kb": int, "largest": list, "tries": list, "prefilled": dict, "window": dict, "trial": bool}
SHALE_KEYS = ("version", "commit", "profile")
MACHINE_KEYS = ("cpu", "cores", "memory_kb", "kernel", "renderer")
# an absolute path in a text: a slash that starts the text or follows a space, a quote, `=`, `(` or `:` and is followed by a name; `~/`; a drive
PATH_RE = re.compile(r"(?:^|[\s\"'=(:])/[A-Za-z0-9_.~-]|~/|\b[A-Za-z]:\\")


SCRUB_RE = re.compile(r"(?:(?<=\s)|^|(?<=[\"'=(:]))(/[A-Za-z0-9_.~-][^\s\"')]*|~/[^\s\"')]*)")


def scrub(text):
    """A text with every absolute path replaced by `<path>` (for the reason of a failure, which may name the run folder)."""
    return SCRUB_RE.sub("<path>", text)


def redact(text, values):
    """A text with every value of `values` (the secrets of a run's secrets file, 4 characters or more) replaced by `<secret>`: nothing a failed run says may carry a token."""
    for v in sorted({v for v in values if v and len(v) >= 4}, key=len, reverse=True):
        text = text.replace(v, "<secret>")
    return text


def unname(text):
    """A text with every forbidden word replaced by `<name>`, for a text that has to be kept whatever it held."""
    for w in forbidden_words():
        text = re.sub(re.escape(w), "<name>", text, flags=re.I)
    return text


def forbidden_words():
    """What must not appear in a record: this computer's host name and this user's name and home folder name (words of 3 letters or more)."""
    words = {socket.gethostname(), getpass.getuser(), os.path.basename(os.path.expanduser("~").rstrip("/"))}
    return sorted(w for w in words if len(w) >= 3)


def strings(value, where="record"):
    """Every text in a value, with its place (keys too: a key can carry a name)."""
    if isinstance(value, str):
        yield where, value
    elif isinstance(value, dict):
        for k, v in value.items():
            yield from strings(str(k), f"{where}.key({k})")
            yield from strings(v, f"{where}.{k}")
    elif isinstance(value, list):
        for i, v in enumerate(value):
            yield from strings(v, f"{where}[{i}]")


def leaks(rec, words):
    """The places in a record that hold an absolute path or one of `words`."""
    out = []
    for where, text in strings(rec):
        if PATH_RE.search(text):
            out.append(f"{where}: holds an absolute path")
        low = text.lower()
        out += [f"{where}: holds {w!r} (a host, user or folder name)" for w in words if re.search(r"(?<![a-z0-9])" + re.escape(w.lower()) + r"(?![a-z0-9])", low)]
    return out


def check_values(block, what, problems):
    """`{total_kb, kinds_kb}` of a settled or peak block: numbers, kinds with a role-less name are fine."""
    if not isinstance(block.get("total_kb"), int) or not isinstance(block.get("kinds_kb"), dict):
        problems.append(f"{what}: needs total_kb (int) and kinds_kb (object)")
    elif not all(isinstance(v, int) and v >= 0 for v in block["kinds_kb"].values()):
        problems.append(f"{what}: kinds_kb values must be non-negative integers")


def validate(rec, words=None):
    """The list of problems of a record (empty: it is good)."""
    problems = []
    if not isinstance(rec, dict):
        return ["the record is not an object"]
    for key, typ in {**TOP, **OPTIONAL}.items():
        if key in rec and not isinstance(rec[key], typ):
            problems.append(f"{key}: wrong type")
    problems += [f"{key}: missing" for key in TOP if key not in rec]
    problems += [f"{key}: unknown key" for key in rec if key not in TOP and key not in OPTIONAL]
    if problems:
        return problems
    if rec["schema"] != SCHEMA:
        problems.append(f"schema must be {SCHEMA}")
    if rec["outcome"] not in OUTCOMES:
        problems.append(f"outcome must be one of {OUTCOMES}")
    if rec["outcome"] != "ok" and not rec["reason"].strip():
        problems.append("an outcome other than ok needs a reason")
    if rec["outcome"] == "longer-than" and "longer_than_s" not in rec:
        problems.append("outcome longer-than needs longer_than_s")
    problems += [f"shale.{k}: missing" for k in SHALE_KEYS if not isinstance(rec["shale"].get(k), str)]
    problems += [f"machine.{k}: missing" for k in MACHINE_KEYS if k not in rec["machine"]]
    if rec["outcome"] == "ok" and rec.get("kernel_only"):
        if not rec["kernel_peaks"] or rec["settled"] is not None or rec["peak"] is not None:
            problems.append("a kernel-only ok run needs the kernel's peaks and has no sampled value")
    elif rec["outcome"] == "ok":
        if not rec["pss_ok"] or rec["settled"] is None or rec["peak"] is None:
            problems.append("an ok run needs readable PSS, a settled value and a peak")
    if rec["outcome"] == "capped" and not isinstance(rec.get("cap"), dict):
        problems.append("outcome capped needs the cap block")
    for name in ("settled", "peak"):
        if rec[name] is not None:
            check_values(rec[name], name, problems)
    for name, block in rec.get("phases", {}).items():
        for part in ("settled", "peak"):
            if isinstance(block.get(part), dict):
                check_values(block[part], f"phases.{name}.{part}", problems)
    problems += [f"roles.{k}: {v!r} is not a role" for k, v in rec["roles"].items() if v not in ROLES]
    problems += leaks(rec, forbidden_words() if words is None else words)
    return problems


def machine_info(renderer="software drawing (Mesa) in Xvfb"):
    """The machine block: processor model, logical cores, memory, kernel, renderer. No host name."""
    cpu = ""
    try:
        with open("/proc/cpuinfo") as f:
            cpu = next((line.split(":", 1)[1].strip() for line in f if line.startswith("model name")), "")
    except OSError:
        pass
    mem = 0
    try:
        with open("/proc/meminfo") as f:
            mem = next((int(line.split()[1]) for line in f if line.startswith("MemTotal:")), 0)
    except OSError:
        pass
    return {"cpu": cpu or platform.machine(), "cores": os.cpu_count() or 0, "memory_kb": mem, "kernel": platform.release(), "renderer": renderer}


def append(path, rec):
    """Validate and append one record as a line. Raises ValueError with the problems when it is bad; the file is not touched then."""
    problems = validate(rec)
    if problems:
        raise ValueError("the record is refused: " + "; ".join(problems))
    with open(path, "a", encoding="utf-8") as f:
        f.write(json.dumps(rec, sort_keys=True, separators=(",", ":")) + "\n")
        f.flush()
        os.fsync(f.fileno())  # a finished run is on disk at once (DEV-207)


def load(path):
    """All records of a data file; a line that does not validate is an error that names its number."""
    out = []
    with open(path, encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            if not line.strip():
                continue
            rec = json.loads(line)
            problems = validate(rec)
            if problems:
                raise ValueError(f"{path} line {n}: " + "; ".join(problems))
            out.append(rec)
    return out


def repair(path):
    """A crash can leave half a last line: drop it (the file is cut after its last newline; no earlier line is touched). True when it cut."""
    try:
        with open(path, "rb+") as f:
            data = f.read()
            if not data or data.endswith(b"\n"):
                return False
            f.truncate(data.rfind(b"\n") + 1)
            f.flush()
            os.fsync(f.fileno())
            return True
    except FileNotFoundError:
        return False


def resume_key(rec):
    """What makes two runs the same run: point, run number, parameters and the build, so the results of two builds are never mixed."""
    return (rec["point"], rec["run"], json.dumps(rec["params"], sort_keys=True), rec["shale"]["version"], rec["shale"]["commit"])


# ---------------------------------------------------------------- attempts: the point is the unit (DEV-212)


def group_key(rec):
    """The runs that belong together: the point, its parameters and the build."""
    return (rec["point"], json.dumps(rec["params"], sort_keys=True), rec["shale"]["version"], rec["shale"]["commit"])


def attempts_of(recs):
    """The attempts of one group in the order they began: [(id, [records])]. A record without an attempt (a file of before) is an attempt of its own, id ''."""
    out = {}
    for r in recs:
        out.setdefault((r.get("attempt") or {}).get("id", ""), []).append(r)
    return list(out.items())


def complete(recs):
    """An attempt is complete when every run of the point is there (a failed or skipped one counts, it was recorded) under the one id and one state of the harness
    (the sha256 of the binary, the reference date). A record without an attempt is complete (nothing says otherwise)."""
    a = recs[0].get("attempt")
    if not a:
        return True
    have = {r["run"] for r in recs}
    states = {json.dumps(r.get("harness"), sort_keys=True) for r in recs}
    return all(n in have for n in range(1, a["runs"] + 1)) and len(states) == 1


def by_group(records):
    out = {}
    for r in records:
        if not r.get("trial"):  # a try-out beside builds shows that a point works; its numbers never count (DEV-236)
            out.setdefault(group_key(r), []).append(r)
    return out


def usable(records):
    """(the records of the newest complete attempt of each group, in file order; {point: why} for groups that have no complete attempt). Nothing is deleted: the
    file keeps every attempt, only the ones that count are chosen here (status, estimate, charts, medians)."""
    keep, incomplete = [], {}
    for key, recs in by_group(records).items():
        done = [a for a in attempts_of(recs) if complete(a[1])]
        if done:
            keep.extend(done[-1][1])
        else:
            a = recs[-1].get("attempt") or {}
            incomplete[key[0]] = f"interrupted: {len({r['run'] for r in attempts_of(recs)[-1][1]})} of {a.get('runs', '?')} runs of the newest attempt"
    order = {id(r): i for i, r in enumerate(records)}
    return sorted(keep, key=lambda r: order[id(r)]), incomplete


def point_done(recs, retry_failed):
    """Whether a group needs no more work: it has a complete attempt, and with `retry_failed` the newest complete one has no failed run; a point whose newest attempt skipped a run and failed in none is
    done (the second run of a capped point is skipped when the first was not capped, also when the first failed: that one is not done)."""
    last = [r["outcome"] for r in attempts_of(recs)[-1][1]] if recs else []
    if "skipped" in last and not (retry_failed and "failed" in last):
        return True
    done = [a for a in attempts_of(recs) if complete(a[1])]
    if not done:
        return False
    return not (retry_failed and any(r["outcome"] == "failed" for r in done[-1][1]))


def done_keys(records, retry_failed=False):
    """The keys of the runs that need not be made again: every recorded one, except the failed ones with `retry_failed`."""
    return {resume_key(r) for r in records if not r.get("trial") and not (retry_failed and r["outcome"] == "failed")}
