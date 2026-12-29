"""What a point needs besides Shale (#1448, DEV-216): the stack copies it stands on, the minutes of seeding them, and the memory of the machine (the servers beside Shale).

A joint point (E2, F, G) runs several accounts in one profile, so the servers of all its kinds are up at once beside Shale. Every number is an estimate in points.toml
(`[servers_mb]`, `shale_mb`, `seed_by_kind`); a point whose servers and Shale do not fit the memory of the machine, with what the harness keeps free, is recorded as
skipped and never forced (`fits`). Copies are kept from one point to the next when the next one stands on the same kind and size (`copy_keys`), so the seeding is made once
(`seed_total` counts it that way).
"""
import drivers


def is_joint(p):
    return p.get("driver") == "acct-joint"


def copy_keys(p):
    """The keys `(kind, size, extra)` of the stack copies a point stands on, in the order they are made; none for a point without a server (and for the XWiki copy, which only restores a snapshot, the key is made all the same)."""
    if is_joint(p):
        return [(k, p["size"], ()) for k in p["kinds"]]
    if p.get("driver") in drivers.ACCOUNT_DRIVERS:
        return [(p["kind"], p["size"], tuple(p.get("seed_extra", [])))]
    return []


def seed_keys(p):
    """{(kind, size): minutes} of making and seeding the copies of a point: the row's own estimate for a single kind, `seed_by_kind` for a joint one."""
    if is_joint(p):
        return {(k, p["size"]): p["seed_by_kind"][k] for k in p["kinds"]}
    if p.get("driver") in drivers.ACCOUNT_DRIVERS:
        return {(p["kind"], p["size"]): p.get("seed_minutes", 0)}
    return {}


def seed_total(points):
    """Minutes of seeding for the points in this order: a copy that the point before stands on as well is not seeded again."""
    total, prev = 0, {}
    for p in points:
        keys = seed_keys(p)
        total += sum(m for k, m in keys.items() if k not in prev)
        prev = keys
    return total


def servers_mb(cfg, p):
    """The memory the servers of a joint point take beside Shale (the estimates of `[servers_mb]`); 0 for a point with a single kind (its `need_mem_mb` holds all)."""
    return sum(cfg["servers_mb"][k][p["size"]] for k in p["kinds"]) if is_joint(p) else 0


def need_mb(cfg, p):
    """Shale and the servers of a joint point together; `need_mem_mb` for the others."""
    return p["shale_mb"] + servers_mb(cfg, p) if is_joint(p) else p["need_mem_mb"]


def fits(cfg, p, total_mb):
    """(True, "") when the point fits the machine: its servers and Shale, and the `mem_floor_mb` that the harness keeps free, are not more than the memory the machine has. Else
    (False, the reason): the point is recorded as skipped, never forced."""
    need, floor = need_mb(cfg, p), cfg["guards"]["mem_floor_mb"]
    if need + floor <= total_mb:
        return True, ""
    return False, (f"the servers of {', '.join(p.get('kinds', []))} ({servers_mb(cfg, p)} MB, an estimate) and Shale ({p.get('shale_mb', need)} MB, an estimate) need about {need} MB, and the harness keeps {floor} MB free: "
                   f"this machine has {total_mb} MB, so the point does not fit and is not run")
