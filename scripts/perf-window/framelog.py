"""Reads the frame log of `shale --frame-log FILE` (#1668, PERF-081, DEV-237): the frame cost as the program sees it. A header line
`# shale-frame-log 1 clock=<monotonic|start> columns=start_ns,app_us,prev_frame_us`, then one line per drawn frame; `prev_frame_us` (eframe's time of the
whole frame) belongs to the frame of the line BEFORE and may be empty."""
from metrics import dist

VERSION = "1"
COLUMNS = "start_ns,app_us,prev_frame_us"


class BadLog(Exception):
    pass


def parse(text):
    """(clock, [(start_ns, app_us, whole_us or None)]): the whole-frame time is shifted to the frame it belongs to; a line cut off at the end is left out."""
    lines = text.split("\n")
    head = lines[0].split()
    if len(head) < 3 or head[0:2] != ["#", "shale-frame-log"]:
        raise BadLog("the file is no frame log (no `# shale-frame-log` header)")
    if head[2] != VERSION:
        raise BadLog(f"frame log version {head[2]}, this reader knows version {VERSION}")
    fields = dict(w.split("=", 1) for w in head[3:] if "=" in w)
    if fields.get("columns") != COLUMNS or fields.get("clock") not in ("monotonic", "start"):
        raise BadLog(f"unknown columns or clock in the header: {lines[0]!r}")
    rows = []
    body = lines[1:]
    complete = body[:-1]  # the last element is what follows the last newline: empty, or a line cut off
    for n, line in enumerate(complete, 2):
        p = line.split(",")
        try:
            rows.append((int(p[0]), int(p[1]), int(p[2]) if p[2] else None))
        except (ValueError, IndexError):
            raise BadLog(f"line {n} is not `start_ns,app_us,prev_frame_us`: {line!r}") from None
    frames = [(s, app, rows[i + 1][2] if i + 1 < len(rows) else None) for i, (s, app, _) in enumerate(rows)]
    return fields["clock"], frames


def cut(frames, spans):
    """The frames that start inside one of the phases [(t0_ns, t1_ns)]."""
    return [f for f in frames if any(a <= f[0] <= b for a, b in spans)]


def cost(frames):
    """The frame cost of the frames (ms): the app's own part and the whole frame."""
    return {"frames": len(frames), "app_ms": dist([f[1] / 1000 for f in frames]), "frame_ms": dist([f[2] / 1000 for f in frames if f[2] is not None])}


def read(path, spans):
    with open(path, encoding="utf-8", errors="replace") as f:
        clock, frames = parse(f.read())
    if clock != "monotonic":
        raise BadLog(f"the frame log's clock is `{clock}`: the frames cannot be cut to a phase")
    return cost(cut(frames, spans))
