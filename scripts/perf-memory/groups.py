"""The control groups of a measurement (#1448, DEV-227): every measured Shale and its helpers in a group of their own with a hard limit and no swap,
first in the kernel's order when memory runs out; the test servers limited too, second in that order.

The stage runs in a unit of its own that the user's manager delegates to it (`Delegate=yes`): the harness itself moves into the subgroup `stage`
and makes one group per run beside it. A process joins its group by itself before it becomes Shale (`wrap`), so this also works from inside a
user namespace, and no environment of the owner's session is needed."""
import errno
import os
import time

import guards

UNIT_PREFIX = "shale-memory-"
STAGE = "stage"
SHALE_SCORE, SERVER_SCORE = 800, 500  # oom_score_adj: the desktop's programs stay below both (they are at 0 to 300)
RESERVE_MB, CEILING_MB, LEAST_MB = 4096, 16384, 1024
SERVER_FLOOR_MB = 2048
JOIN = 'echo "$1" > /proc/self/oom_score_adj; echo $$ > "$0/cgroup.procs" || exit 125; shift; exec "$@"'


class NoGroup(Exception):
    """A group cannot be made: a run without its limit is not started."""


def own_cgroup(proc="/proc", root="/sys/fs/cgroup"):
    with open(os.path.join(proc, "self", "cgroup")) as f:
        line = next(x for x in f.read().splitlines() if x.startswith("0::"))
    return os.path.join(root, line[3:].lstrip("/"))


def ours(path):
    """The unit group of the harness that `path` is (or is the `stage` subgroup of), else None."""
    if os.path.basename(path) == STAGE:
        path = os.path.dirname(path)
    name = os.path.basename(path)
    return path if name.startswith(UNIT_PREFIX) and name.endswith((".service", ".scope")) else None


def _write(path, text):
    with open(path, "w") as f:
        f.write(text)


def delegate(base):
    """Move what is in the unit's group into its subgroup `stage` (a group with processes cannot hand a controller to children) and hand them the memory controller."""
    try:
        os.makedirs(os.path.join(base, STAGE), exist_ok=True)
        with open(os.path.join(base, "cgroup.procs")) as f:
            pids = f.read().split()
        for pid in pids:
            try:
                _write(os.path.join(base, STAGE, "cgroup.procs"), pid)
            except OSError as e:
                if e.errno != errno.ESRCH:  # it ended meanwhile
                    raise
        _write(os.path.join(base, "cgroup.subtree_control"), "+memory")
    except OSError as e:
        raise NoGroup(f"the memory controller of the harness's unit could not be taken over ({e.strerror})") from e
    return base


def make(base, name, limit_mb):
    """A group for one run: `memory.max` = the limit, no swap."""
    path = os.path.join(base, name)
    try:
        os.mkdir(path)
        _write(os.path.join(path, "memory.max"), str(limit_mb * 1024 * 1024))
        _write(os.path.join(path, "memory.swap.max"), "0")
    except OSError as e:
        raise NoGroup(f"the group of the run could not be made ({e.strerror})") from e
    return path


def remove(path, sleep=time.sleep):
    """Remove the group of a run; its processes are gone by now, the kernel needs a moment."""
    for _ in range(50):
        try:
            os.rmdir(path)
            return True
        except FileNotFoundError:
            return True
        except OSError:
            sleep(0.1)
    return False


def wrap(cmd, group, score=SHALE_SCORE):
    """`cmd`, but in `group` and first to be ended; the same process (every step replaces it)."""
    return ["sh", "-c", JOIN, group, str(score), *cmd] if group else list(cmd)


# ---------------------------------------------------------------- the limit


def servers_need_mb(cfg, p):
    """What the servers of a point may use (the table's estimates; 0 for a point without servers)."""
    kinds = p.get("kinds") or ([p["kind"]] if p.get("kind") else [])
    return sum(cfg["servers_mb"].get(k, {}).get(p.get("size"), 0) for k in kinds)


def limit_for(available_mb, servers_now_mb, servers_need_mb):
    """The limit of Shale: what was available before the servers, less what they need, less 4 GB, at most 16 GB; None when under 1 GB would be left."""
    limit = min(CEILING_MB, available_mb + servers_now_mb - servers_need_mb - RESERVE_MB)
    return limit if limit >= LEAST_MB else None


def limit(cfg, p, servers_now_mb, available=guards.mem_available_mb):
    """The `limit` block of a record. The points of part G keep their own cap (`cap_mb`)."""
    have, need = available(), servers_need_mb(cfg, p)
    mb = p["cap_mb"] if p.get("cap_mb") else limit_for(have, servers_now_mb, need)
    return {"mb": mb, "available_mb": have, "servers_now_mb": servers_now_mb, "servers_need_mb": need, "swap_max_mb": 0}


# ---------------------------------------------------------------- the servers


def containers(run, podman, project):
    """[(name, first process's pid)] of the running containers of one stack copy, by the compose project label of OUR copy."""
    rc, out, _ = run([podman, "ps", "--filter", f"label=com.docker.compose.project={project}", "--format", "{{.Names}}"])
    found = []
    for name in out.split() if rc == 0 else []:
        rc, pid, _ = run([podman, "inspect", "--type", "container", "--format", "{{.State.Pid}}", name])
        if rc == 0 and pid.strip().isdigit():
            found.append((name, int(pid.strip())))
    return found


def cgroup_of(pid, proc="/proc", root="/sys/fs/cgroup"):
    try:
        with open(os.path.join(proc, str(pid), "cgroup")) as f:
            line = next((x for x in f.read().splitlines() if x.startswith("0::")), None)
    except OSError:
        return None
    return os.path.join(root, line[3:].lstrip("/")) if line else None


def read_kills(group):
    """`oom_kill` of a group's memory.events (the kernel counts every process it ended there, by the group's limit or because the machine was short)."""
    try:
        with open(os.path.join(group, "memory.events")) as f:
            return next((int(x.split()[1]) for x in f.read().splitlines() if x.startswith("oom_kill ")), None)
    except OSError:
        return None


def limit_servers(run, podman, project, need_mb, proc="/proc", root="/sys/fs/cgroup"):
    """After every start of the containers of one copy (a kept one is started, not made): each gets a memory limit of its own where podman allows it
    (twice the copy's estimate, at least 2 GB) and is second in the kernel's order. Returns [{service, limit_mb, limited, group, kills, current_kb}]."""
    mb, out = max(SERVER_FLOOR_MB, 2 * need_mb), []
    for name, pid in containers(run, podman, project):
        rc, _, _ = run([podman, "update", "--memory", f"{mb}m", name])
        group = cgroup_of(pid, proc, root)
        if group:
            run([podman, "unshare", "sh", "-c", f'for p in $(cat "$0/cgroup.procs"); do echo {SERVER_SCORE} > /proc/$p/oom_score_adj; done 2>/dev/null; true', group])
        current = None
        if group:
            try:
                with open(os.path.join(group, "memory.current")) as f:
                    current = int(f.read()) // 1024
            except (OSError, ValueError):
                pass
        out.append({"name": name, "limit_mb": mb, "limited": rc == 0, "group": group, "kills": read_kills(group) if group else None, "current_kb": current})
    return out
