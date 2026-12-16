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
OUTCOMES = ("ok", "did-not-settle", "longer-than", "failed", "skipped")
ROLES = ("Shale", "Chat", "Source", "Importer", "Sink", "Engine", "Other helper", "program")
TOP = {
    "schema": int, "point": str, "part": str, "stage": int, "run": int, "title": str, "params": dict, "shale": dict, "machine": dict, "date": str,
    "outcome": str, "reason": str, "pss_ok": bool, "settled": (dict, type(None)), "peak": (dict, type(None)), "kernel_peaks": dict, "cpu": dict,
    "roles": dict, "profile_disk": dict, "durations": dict, "disturbances": list,
}
OPTIONAL = {"phases": dict, "longer_than_s": (int, float)}
SHALE_KEYS = ("version", "commit", "profile")
MACHINE_KEYS = ("cpu", "cores", "memory_kb", "kernel", "renderer")
# an absolute path in a text: a slash that starts the text or follows a space, a quote, `=`, `(` or `:` and is followed by a name; `~/`; a drive
PATH_RE = re.compile(r"(?:^|[\s\"'=(:])/[A-Za-z0-9_.~-]|~/|\b[A-Za-z]:\\")


SCRUB_RE = re.compile(r"(?:(?<=\s)|^|(?<=[\"'=(:]))(/[A-Za-z0-9_.~-][^\s\"')]*|~/[^\s\"')]*)")


def scrub(text):
    """A text with every absolute path replaced by `<path>` (for the reason of a failure, which may name the run folder)."""
    return SCRUB_RE.sub("<path>", text)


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
    if rec["outcome"] == "ok":
        if not rec["pss_ok"] or rec["settled"] is None or rec["peak"] is None:
            problems.append("an ok run needs readable PSS, a settled value and a peak")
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


def done_keys(records, retry_failed=False):
    """The keys of the runs that need not be made again: every recorded one, except the failed ones with `retry_failed`."""
    return {resume_key(r) for r in records if not (retry_failed and r["outcome"] == "failed")}
