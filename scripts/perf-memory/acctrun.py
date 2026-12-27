"""One run of an account point (#1448, part C, DEV-209): called by `memory.py _one` inside `podman unshare`, under the machine's test lock.

The place of these drivers is `podman unshare` (a property of the driver, `drivers.PLACE`): Shale runs in the container of `ui-env.sh run` with its profile on
disk in the run folder, and the sampler reads it from inside the user namespace of podman (`fence.py`). A run is either

  * a first sync (run number 1 to `first_runs` of the row): an empty profile and the account, sampled from the start of Shale (Matrix: from there, the sign-in is
    driven by xrig through `podman exec` and its moment is in the record), until the kind's sign says Shale has everything it fetches (`syncwatch.py`) or the stop
    time has passed (`longer-than`, with the peak so far and the fraction reached); then settled. Run 1 keeps its profile and vault for the restarts, also when it
    was cut off (the record of each restart says so);
  * a restart (the runs after them): a normal start on a copy of the kept profile (`cp --reflink=auto`), then settled; the account must still show what the first
    sync fetched, or the run is `failed`. When the kept profile is gone (a resume after a crash) it is made again by a first sync that is not recorded, or the
    run fails with the reason;
  * a command (DokuWiki import, XWiki push): the command of Shale runs in the container as the root of the sampler; its end is its exit code and the notes it wrote;
  * the archive of a Matrix room (D14): a first sign-in that is not measured, the archive switched on in the settings file as Shale stores it, then Shale started
    and measured until the room's notes are written.
Every run proves its work (counts reached, files written) and a point never says `ok` for nothing done. Pictures of the display go to `--series`.
"""
import json
import os
import shlex
import shutil
import subprocess
import time

import accounts
import checks
import drivers
import fence
import groups
import forgeview
import memdata
import memsample
import runenv
import runone
import stacks
import syncwatch
import winsize
from runone import CapEnded, GuardStop, LongerThan, settle, tick

PLACE = "podman"


class AEnv(runone.Env):
    """Everything one account run holds, on top of the run's."""

    def __init__(self, spec):
        super().__init__(spec)
        self.acct = self.cfg["accounts"]
        self.copy, self.fence, self.fences, self.plan = spec.get("copy"), None, [], None
        self.profile = os.path.join(self.dir, "profile")
        self.out = os.path.join(self.dir, "out")
        self.fs = memsample.ProcFS()
        self.run = spec.get("runner") or stacks.default_runner
        self.podman = spec["podman"]
        self.first_run = spec["run_no"] <= self.p.get("first_runs", self.p["runs"])
        self.keep = spec.get("keep") or {}
        self.expect = {}
        self.forge_place = None
        self.copies, self.cap, self.on_tick, self.done_at = spec.get("copies"), None, None, {}
        self.watches = []  # one `CapWatch` per start of a container, on the limit of the run (DEV-227)
        self.cores = self.root_pid = None


# ---------------------------------------------------------------- the run folder


def prepare(env):
    """The run folder: a copy of the vault (the XWiki point: the seeded one), the profile (empty, or a copy of the kept one), the program with its helpers, xrig."""
    spec, p = env.spec, env.p
    env.vault = os.path.join(env.dir, "vault")
    env.plan = accounts.plan(p["kind"], env.copy, p, env.cfg["run"] | {"post_index_keep": env.acct["post_index_keep"]}, os.path.join(env.dir, "seed"))
    src = os.path.join(env.copy["dir"], "vault") if p["kind"] == "xwiki" else spec["vault_src"]
    if not env.first_run and p["driver"] == "acct-sync":
        drivers.copy_tree(os.path.join(env.keep["dir"], "vault"), env.vault)
        drivers.copy_tree(os.path.join(env.keep["dir"], "profile"), env.profile)
    else:
        drivers.copy_tree(src, env.vault)
        drivers.write_requires(env.vault, env.plan.get("requires", ()))
        drivers.write_claims(env.vault, env.plan.get("claims", ()))
        drivers.write_grants(env.vault, env.plan.get("addons", ()))
        os.makedirs(env.profile, mode=0o700)
        first = drivers.pick_open_note(env.vault) if p["kind"] != "xwiki" else None
        if first:
            drivers.write_state(env.vault, [first], active=1 if env.plan["feeds"] or env.plan["views"] else 0, feeds=env.plan["feeds"], views=env.plan["views"])
    install_tools(env)
    env.expect = env.plan["expect"]
    if p["kind"] == "xwiki":
        env.expect = {**env.expect, "space": own_space(env.vault, f"{env.expect['space']}{int(time.time())}")}
    if env.expect["sign"] in syncwatch.COUNTED and env.expect["count"] <= 0:
        raise RuntimeError(f"the expected count of the {env.p['kind']} sync is {env.expect['count']}: a run that expects nothing would measure nothing, so it is not started")


def own_space(vault, space):
    """The XWiki sink of the run's vault pushes below `space`, a space of this run alone: the kept server still has the pages of the runs before, and Shale refuses to
    replace pages that this vault did not make. Returns the space."""
    path = os.path.join(vault, ".shale", "settings.json")
    with open(path) as f:
        cfg = json.load(f)
    cfg["sinks"]["xwiki"]["push"]["space"] = space
    with open(path, "w") as f:
        json.dump(cfg, f, indent=2)
    return space


def install_tools(env):
    """The output folder, the program with its helpers (a copy beside which a shipped helper is found) and xrig."""
    os.makedirs(env.out, exist_ok=True)
    env.shale = drivers.install_bin(env.dir, env.spec["binary"], env.spec["addons"], env.p)
    xr = os.path.join(env.dir, "xrig")
    os.makedirs(xr)
    xrig = drivers.measure.build_xrig()
    shutil.copy(xrig, os.path.join(xr, "xrig"))
    for lib in xrig_libs(xrig):
        shutil.copy(lib, os.path.join(xr, os.path.basename(lib)))


# xrig is built on this machine and runs in the container of ui-env, whose image has no libXdamage and no libXtst
XRIG_LIBS = ("libXdamage.so.", "libXtst.so.")


def xrig_libs(xrig, run=subprocess.run):
    """The libraries of xrig that the image lacks, as files of this machine (from `ldd`)."""
    out = run(["ldd", xrig], capture_output=True, text=True, check=True).stdout
    found = [line.split("=>")[1].split("(")[0].strip() for line in out.splitlines() if "=>" in line and line.strip().startswith(XRIG_LIBS)]
    if len(found) != len(XRIG_LIBS):
        raise RuntimeError(f"the libraries of xrig were not all found by ldd ({', '.join(XRIG_LIBS)})")
    return found


def seed_files(env):
    """The settings file and the secrets file of a first start (mode 0600, in the run folder, read-only in the container)."""
    folder = os.path.join(env.dir, "seed")
    os.makedirs(folder, mode=0o700, exist_ok=True)
    cfg = accounts.write_private(os.path.join(folder, "config.toml"), env.plan["config"])
    sec = accounts.write_private(os.path.join(folder, "secrets"), "\n".join(env.plan["secrets"]) + "\n") if env.plan["secrets"] else None
    return cfg, sec


def options(env, first):
    """A restart has no --config and no --secrets: the kept profile (a copy with the marker `.shale-ui-env-profile`, which `--profile` accepts) holds the settings file and the
    pretend keyring (`data/fake-secrets`), and the account of Mastodon's own `fake-secrets` folder is a mount of the plan, so it is there on a restart too.
    The options of `ui-env.sh run` for this start: the stacks, the vault, the output folder, the helpers beside the program, xrig, the mounts of the kind."""
    pl, opts = env.plan, []
    if pl["stacks"]:
        opts += ["--stacks", " ".join(pl["stacks"])] + pl["stack_args"]
    opts += ["--vault", env.vault, "--out", env.out, "--shale", env.shale, "--mount", f"{os.path.join(env.dir, 'xrig')}:/xrig:ro"]
    bin_dir = os.path.dirname(env.shale)
    for name in sorted(os.listdir(bin_dir)):
        if name != "shale":
            opts += ["--mount", f"{os.path.join(bin_dir, name)}:/usr/local/bin/{name}:ro"]
    for m in pl["mounts"]:
        src = m[0] if os.path.isabs(m[0]) else os.path.join(drivers.ROOT, m[0])
        opts += ["--mount", f"{src}:{m[1]}" + (":" + m[2] if len(m) > 2 else "")]
    for e in pl["env"]:
        opts += ["--env", e]
    if first:  # also a command point: the add-on must be on, and the XWiki push needs its password in the keyring
        cfg, sec = seed_files(env)
        opts += ["--config", cfg] + (["--secrets", sec] if sec else [])
    if pl["cli"]:
        opts += ["--no-display"]
    return opts


def harness_env():
    """What ui-env.sh and podman need (the programs, the home folder for podman's own storage and the runtime folder); nothing else is passed on. The `_CONTAINERS_*` variables are how podman knows, inside `podman unshare` (where the uid is 0), that it is
    still the rootless podman of this user; without them it looks for the storage of the system and every run fails."""
    keep = ("PATH", "HOME", "XDG_RUNTIME_DIR", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "SHALE_UI_ENV_PODMAN", "LANG", "TMPDIR")
    return {k: v for k, v in os.environ.items() if k in keep or k.startswith("_CONTAINERS_")}


# ---------------------------------------------------------------- starting and sampling


def launch(env, first, args, sampled=True, extra=()):
    """Starts the container, proves it, finds Shale in it and, when `sampled`, starts the sampler on it (a root of the second form of proof). `extra`: more options of `ui-env.sh run`."""
    token = env.spec["token"] + ("" if sampled else "-prep")
    env.fence = fence.Fence(env.spec["ui_env"], env.podman, env.run, token, env.profile, env.spec.get("popen") or subprocess.Popen)
    env.fences.append(env.fence)
    shale_args = ["sh", "-c", f"sleep {env.acct['cli_pre_s']}; exec shale {shlex.join(args)}"] if env.plan["cli"] else args
    if env.p.get("cpus"):  # H1: the container is held to 4 separate performance cores by a cpuset (an affinity, DEV-218), also for the starts that are not sampled
        env.cores = env.cores or checks.pick_cores(env.p["cpus"])
        extra = list(extra) + ["--cpuset-cpus", env.cores]
    limit = (env.spec.get("limit") or {}).get("mb")
    if limit:  # DEV-227: first in the kernel's order; a capped point has its own `--memory` (its limit is the cap)
        extra = list(extra) + ["--oom-score-adj", str(groups.SHALE_SCORE)] + ([] if env.p.get("cap_mb") else ["--memory", f"{limit}m"])
    env.launched = time.time() - 1  # a server's log counts from here: a calendar asks its server as soon as Shale starts, before the window is seen
    env.fence.start(options(env, first) + list(extra), shale_args, harness_env(), os.path.join(env.dir, f"ui-env-{token[-4:]}.log"))
    env.reg.add(env.fence.proc, "infra")
    env.fence.wait_running(env.g["start_timeout_s"])
    if sampled and env.p.get("cap_mb"):  # as soon as the container runs: a process the cap ends in its first seconds is counted by the cgroup (DEV-217)
        env.cap = checks.CapWatch(env.p["cap_mb"], env.fence.info["State"]["Pid"])
        env.cap.poll(0.0)
    elif limit:
        env.watches.append(checks.CapWatch(limit, env.fence.info["State"]["Pid"]))
        env.watches[-1].poll(0.0)
    pid = env.fence.wait_shale(env.fs, env.g["start_timeout_s"], poll_s=0.1 if env.plan["cli"] else 0.5)
    env.win = fence.Window(env.run, env.podman, env.fence.name, "/xrig/xrig", env.dir, fence.inner_pid(env.fs, pid))
    if sampled:
        init, init_start = env.fence.init_key(env.fs)
        env.sampler = memsample.Sampler([pid], fence.PROFILE, env.cfg["sampler"], harness_pid=os.getpid(), members_file=os.path.join(env.dir, "members.json"),
                                        root_check=memsample.container_root_check(init, init_start, by_cgroup=env.p.get("work") == "book"), home_ok=lambda h: h == fence.HOME_IN or h.startswith(fence.PROFILE + "/"), fs=env.fs)
        env.sampler.start()
        env.root_pid = pid
        if env.cores:
            env.rec.setdefault("notes", []).append(f"run on 4 cores by affinity (a cpuset of the container, the list {env.cores}: separate performance cores); `Cpus_allowed_list` of Shale and of every process below it is checked at every look of the run, "
                                                   "a different one fails the run; the limit of EXT-368 counts online cores, which an affinity does not change")
            env.on_tick = pinned_tick
    return pid


def pinned_tick(env):
    """H1: every process of Shale's tree must run on exactly the cores that were asked for; a failure ends the run (`checks.CheckFailed` becomes the reason)."""
    try:
        checks.check_affinity(env.fs, [env.root_pid], env.cores)
    except checks.CheckFailed as e:
        raise RuntimeError(str(e)) from e


def wait_window(env):
    """The window of Shale (xrig finds it by pid; Esc leaves a question)."""
    t = time.monotonic()
    try:
        first = env.win.xr(["4000 K ff1b 0"], 1, wait=env.g["start_timeout_s"], focus=True)
    except fence.FenceError as e:
        raise RuntimeError(f"the Shale window did not appear within {env.g['start_timeout_s']} s ({e})") from e
    env.rec["durations"]["start_s"] = round(time.monotonic() - t, 1)
    winsize.note(env, winsize.size_of(first))


# ---------------------------------------------------------------- the work of a kind


def chat_book(env):
    """The text of the Matrix add-on's list of accounts: the core's store of the add-on (`addon-state/matrix/none.none/accounts.json`, EXT-486, #1395), else the add-on's
    own file of before it (src/extension/chat/accounts_file.rs reads them in this order). Empty when there is neither."""
    shale = os.path.join(env.profile, "data", "shale")
    for parts in (("addon-state", "matrix", "none.none"), ("addons", "matrix")):
        try:
            with open(os.path.join(shale, *parts, "accounts.json"), encoding="utf-8") as f:
                return f.read()
        except OSError:
            pass
    return ""


def cli_signin(env):
    """Matrix: Shale signs in through the browser, and in the fence the pretend browser is `xdg-open` (mounted by ui-env for the stack). The sign-in is made before the measured
    start, not sampled, by the command `shale matrix-signin --legacy <address>` (src/extension/chat/cli.rs:230: the same helper, the same add-on folder `accounts_root`, the same
    keyring layer, no window), in the same fence and profile. `--legacy` skips the question for an account service (MAS) which this Synapse has not: without it the helper falls
    back to single sign-on by itself (crates/shale-addon-matrix/src/signin.rs:84, `is_not_supported`), with it the probe is not made. Proof: exit code 0 and the account in the
    add-on's list (`chat_book`). The command only signs in (client, session in the keyring, an SDK store): no sync of rooms runs after it (its helper ends with it), so the first
    sync, the room list and the messages are what the sampled start does. Raises `RuntimeError` with the reason and a picture's name when it did not work."""
    args = ["matrix-signin", "--legacy", env.plan["address"]]
    launch(env, True, args, sampled=False)
    end = time.monotonic() + env.acct["signin_timeout_s"]
    while env.fence.proc.poll() is None and time.monotonic() < end:
        tick(env)
        time.sleep(0.5)
    rc = env.fence.proc.poll()
    if rc != 0:
        env.fence.stop(env.g["quit_timeout_s"])
        raise RuntimeError(f"`shale matrix-signin` {'did not end within ' + str(env.acct['signin_timeout_s']) + ' s' if rc is None else 'ended with exit code ' + str(rc)}: {fence.Fence.last_words(env.fence)}")
    if "@anna:shale.test" not in chat_book(env):
        raise RuntimeError("`shale matrix-signin` ended 0 but the add-on's list of accounts has no @anna:shale.test")
    env.fence.stop(env.g["quit_timeout_s"])
    # what the sign-in itself put into the store: the first sync may be over before the first sample of the measured start (syncwatch.Watch.base)
    env.base_rows = syncwatch.growth("matrix", data_dir(env), env.vault)
    env.rec["durations"]["store_rows_before"] = env.base_rows


def wait_chat_entry(env):
    """D14: the window at its start restores the account of the add-on (`AccountCmd::Restore`, src/chat/state.rs:304) and the settings file gets its `[[chat_accounts]]` entry
    from the result (src/app/chat.rs:92); the archive's consent and room go into that entry, so a start that is not sampled waits for it."""
    path = os.path.join(env.profile, "config", "shale", "config.toml")
    end = time.monotonic() + env.acct["signin_timeout_s"]
    while time.monotonic() < end:
        tick(env)
        try:
            if "chat_accounts" in open(path, encoding="utf-8").read():
                return
        except OSError:
            pass
        time.sleep(1.0)
    runone.shot(env, "chat-entry-missing")
    raise RuntimeError(f"the window did not write the chat account into the settings within {env.acct['signin_timeout_s']} s after its start")


def data_dir(env):
    return os.path.join(env.profile, "data")


def observe(env, watch, expect, kind, since, tag=""):
    """One look at the sign of one kind: feeds `watch` with the processor time of the tree, the store and the count, reads the server's log for a kind that has no store and
    returns the distinct pages of the list requests seen (the record gets the number of requests, of pages and the last page)."""
    rows = env.sampler.rows_since()
    cpu_s = (rows[-1]["cpu"] / memsample.CLK) if rows else 0.0
    count = syncwatch.read_count(expect, data_dir(env), env.vault)
    counted = expect["sign"] in syncwatch.SQL or expect["sign"] in ("notes", "cli-notes", "server-log")
    watch.feed(env.sampler.run_time(), cpu_s, 0 if counted else syncwatch.growth(kind, data_dir(env), env.vault), count)
    pages = []
    if expect["sign"] == "server-log":
        hits, pages = syncwatch.log_seen(env.run, env.podman, expect["project"], expect["service"], since, expect["patterns"], expect.get("pages_of"))
        watch.proof = all(n >= 1 for n in hits.values())
        d, suffix = env.rec["durations"], ("_" + tag if tag else "")
        d["requests_seen" + suffix] = sum(hits.values())
        if expect.get("pages_of"):
            d["pages_seen" + suffix], d["last_page" + suffix] = len(pages), max(pages, default=0)
    return count, pages


def sync_loop(env, watch, step=None, since=None):
    """Polls the sign of the kind about every `sync_poll_s` until it says done (and the scrolling `step`, when there is one, has ended); `LongerThan` at the stop time;
    `RuntimeError` when it is stuck. `since`: the time from which the server's log counts (before the click that opens a list)."""
    a, end = env.acct, time.monotonic() + env.cfg["run"]["stop_s"]
    since = since or time.time()
    while True:
        tick(env)
        count, pages = observe(env, watch, env.expect, env.p["kind"], since)
        state = watch.state()
        if state == "nothing":
            runone.shot(env, "nothing")  # what Shale shows: a source's error is in its view, not in a log
            raise RuntimeError(f"the server's log showed none of the requests of the add-on within {a['proof_wait_min']} min (seen: {env.rec['durations'].get('requests_seen', 0)}): nothing was fetched, so this run measured nothing")
        if state == "done" and (step is None or step.finished):
            return
        if step:
            step.round(count, pages)
        if state == "stuck":
            raise RuntimeError(f"the first sync stopped at {watch.count} of {env.expect['count']}: nothing was added for {watch.stuck_s} s")
        if time.monotonic() > end:
            frac = watch.reached()
            env.rec["durations"]["sync_reached_pct"] = round(100 * frac, 1) if frac is not None else None
            raise LongerThan()
        time.sleep(a["sync_poll_s"])


FORGE_NOTE = ("Forge: the forge view and the issue list of the FIRST favourite repository (clicks on its row and its Issues row in the tree, whose places an unsampled start of Shale in script mode printed) "
              "scrolled with the wheel until no new page was asked for `forge_stall_rounds` rounds; the forge cache is in memory only, so a restart opens and scrolls the list the same way "
              "(a restart that only showed the tree would measure an empty cache); `pages_seen` of the record is how many pages of the list the server's log shows")


def first_sync(env, names=("first-sync", "after-sync")):
    """A first sync until its end, then settling; the peak of the sync and the time it took are in the record. A forge start (first sync or restart) opens its list and scrolls it."""
    rec, a = env.rec, env.acct
    wait_window(env)
    env.first = {"state": "none", "values": None}
    watch = syncwatch.Watch(env.expect, a["quiet_min"] * 60, env.cfg["sampler"]["settle_cpu_low_cores"], stuck_s=a["stuck_min"] * 60, proof_wait_s=a["proof_wait_min"] * 60)
    watch.base = getattr(env, "base_rows", None)
    runone.shot(env, "start")
    since, step = getattr(env, "launched", None) or time.time() - 1, None
    if env.plan["workload"] == "forge":
        step = forgeview.ForgeScroll(env, env.forge_place)
        runone.shot(env, "forge-list")
    if env.plan["workload"] == "scroll":
        step = forgeview.FeedScroll(env)
    t0 = env.sampler.run_time()
    sync_loop(env, watch, step, since)
    t1 = env.sampler.run_time()
    rec["durations"]["sync_s"] = round(t1 - t0, 1)
    if watch.reached() is not None:
        rec["durations"]["sync_reached_pct"] = round(100 * watch.reached(), 1)
        rec["durations"]["sync_count"] = watch.count
    runone.shot(env, "after-sync")
    require_helper(env)
    rows = env.sampler.rows_since(t0)
    after = settle(env, since=t1)
    rec["phases"] = {names[0]: {"peak": memsample.peak_of(rows)}, names[1]: runone.phase_record(after, env.sampler.rows_since(t1))}
    env.first = after


def require_helper(env):
    """An add-on's account is served by its helper: when none was seen below Shale, nothing was fetched and the run is `failed` (the forge helper only works when a view asks
    it, and keeps its cache in memory only, crates/shale-addon-forge/src/cache.rs, so there is no store to count: the helper's own process is the proof)."""
    kind = env.expect.get("helper")
    if kind and not env.sampler.has_kind(kind):
        raise RuntimeError(f"no {kind} process was seen below Shale: the add-on's account fetched nothing, so this run measured nothing")


def restart(env):
    """A normal start on the kept profile: settled, and the account must still show what the first sync fetched. The forge (a cache in memory only) opens its list
    again and scrolls it as the first sync did, and its proof is the server's log of that start."""
    if env.plan["workload"] == "forge":
        if env.keep.get("cut_off"):
            env.rec["disturbances"].append("restart from a first sync that was cut off at the stop time")
        return first_sync(env, ("restart-list", "after-list"))
    since = getattr(env, "launched", None) or time.time()  # launch() sets it
    wait_window(env)
    runone.shot(env, "start")
    env.first = settle(env)
    count = syncwatch.read_count(env.expect, data_dir(env), env.vault)
    if env.expect["sign"] in syncwatch.SQL or env.expect["sign"] in ("notes", "cli-notes"):
        if (count or 0) < env.expect["count"] * env.acct["restart_min_fraction"]:
            raise RuntimeError(f"after the restart the store holds {count} of {env.expect['count']}: the kept profile is not what the first sync fetched")
        env.rec["durations"]["sync_count"] = count
    elif env.expect["sign"] == "server-log":
        hits = syncwatch.log_hits(env.run, env.podman, env.expect["project"], env.expect["service"], since, env.expect["patterns"])
        if not all(n >= 1 for n in hits.values()):
            raise RuntimeError("after the restart the server's log shows none of the requests of the add-on: the account fetched nothing, so this run measured nothing")
        env.rec["durations"]["requests_seen"] = sum(hits.values())
    elif syncwatch.store_bytes(data_dir(env), env.vault) <= env.acct["min_store_bytes"]:
        raise RuntimeError("after the restart the store on disk is empty: the account is not there")
    require_helper(env)
    if env.keep.get("cut_off"):
        env.rec["disturbances"].append("restart from a first sync that was cut off at the stop time")
    runone.shot(env, "after-start")


def run_command(env):
    """A command of Shale (DokuWiki import, XWiki push) as the root of the sampler: its end is its exit code, its work the notes it wrote. The settled value of such
    a point is the median of the last `settle_window_s` of the command (a command has no quiet time), the number that matters is the peak."""
    end = time.monotonic() + env.cfg["run"]["stop_s"]
    t0 = env.sampler.run_time()
    while env.fence.proc.poll() is None:
        tick(env)
        if time.monotonic() > end:
            raise LongerThan()
        time.sleep(0.2)
    env.rec["durations"]["work_s"] = round(env.sampler.run_time() - t0, 1)
    rc = env.fence.proc.returncode
    if rc != 0:
        raise RuntimeError(f"the command ended with exit code {rc}")
    if env.expect["sign"] == "cli-notes":
        got = syncwatch.count_notes(env.vault, env.expect["folder"])
        if got < env.expect["count"]:
            raise RuntimeError(f"the import wrote {got} notes, the source has {env.expect['count']} pages")
        env.rec["durations"]["sync_count"] = got
    if env.expect["sign"] == "cli-rest":
        got, asked = syncwatch.xwiki_pages(env.expect["port"], env.expect["space"], env.vault)
        if asked < env.expect["count"] or got < asked:
            raise RuntimeError(f"the server has {got} of the {asked} notes of the vault as pages below {env.expect['space']} (the seeding made {env.expect['count']})")
        env.rec["durations"]["sync_count"] = got
    rows = env.sampler.rows_since()
    window = [r for r in rows if rows[-1]["t"] - r["t"] <= env.cfg["sampler"]["settle_window_s"] and r["total"] is not None]
    env.first = {"state": "settled", "values": memsample.window_values(window) if window else None, "quiet_at_s": None}
    env.rec["phases"] = {"command": {"peak": memsample.peak_of(rows)}}


# ---------------------------------------------------------------- the run


def keep_profile(env):
    """After a first run 1 (also one that was cut off): its profile and vault are kept for the restarts of the point, once."""
    keep = env.keep
    if not keep.get("save") or not os.path.isdir(env.profile):
        return
    for name, src in (("profile", env.profile), ("vault", env.vault)):
        shutil.rmtree(os.path.join(keep["dir"], name), ignore_errors=True)  # a run 1 made again replaces the old copy
        drivers.copy_tree(src, os.path.join(keep["dir"], name))
    with open(os.path.join(keep["dir"], "state.json"), "w") as f:
        f.write('{"outcome": "%s"}' % env.rec["outcome"])


NOTE_WRITERS = ("zammad",)  # the add-ons of the points that write notes by proposals (the chat archive is written by the host: require_archived counts it)


def require_written(env):
    """A run whose work ended must have written every note that was accepted: a proposal still in the add-on's ledger is a note that does not exist. An add-on that
    writes notes leaves its ledger file behind (EXT-289): without the file the check looks at the wrong place, or no note was ever proposed."""
    for a in NOTE_WRITERS:
        if a in env.p.get("addons", []) and not os.path.isfile(os.path.join(env.vault, ".shale", "addon-ledger", a + ".jsonl")):
            raise RuntimeError(f"no ledger of {a} in the vault: no note was proposed, or the held notes cannot be seen")
    held = drivers.held_proposals(env.vault) if env.vault else {}
    if held:
        raise RuntimeError("accepted notes were not written (held or refused): " + ", ".join(f"{n} of {a}" for a, n in held.items()))


def require_archived(env):
    """D14: the notes hold every message the seeding put into the room."""
    counts = env.copy["seed"]["counts"]
    room = int(env.p["archive_room"].split()[-1])
    want = seed_common_messages(counts["messages"], counts["rooms"], room)
    got = drivers.archived_messages(env.vault)
    if got < want:
        raise RuntimeError(f"the archive holds {got} of the {want} messages of {env.p['archive_room']}")
    env.rec["durations"]["archive_messages"] = got


def seed_common_messages(total, rooms, r):
    """The messages of room `r` (the split of seed/k_matrix.py `messages_for`)."""
    base, extra = divmod(total, rooms)
    return base + (1 if r < extra else 0)


def archive_run(env):
    """D14: sign in (a start that is not measured), switch the archive of the room on in the settings file as Shale stores it (the consent and the room,
    CHAT-400, CHAT-409, `since` 0: from the beginning), end Shale, start it again and measure until the room's notes are written and the store is quiet."""
    cli_signin(env)
    launch(env, False, ["--vault", "/vault"], sampled=False)
    wait_window(env)
    wait_chat_entry(env)
    env.fence.stop(env.g["quit_timeout_s"])
    path = os.path.join(env.profile, "config", "shale", "config.toml")
    accounts.switch_archive_on(path, accounts.matrix_room(env.copy, env.p["archive_room"]), env.acct["archive_consent_date"])
    env.expect = {**env.expect, "sign": "quiet"}
    before = syncwatch.growth("matrix", data_dir(env), env.vault)
    launch(env, False, ["--vault", "/vault"])
    wait_window(env)
    env.first = {"state": "none", "values": None}
    watch = syncwatch.Watch(env.expect, env.acct["quiet_min"] * 60, env.cfg["sampler"]["settle_cpu_low_cores"])
    watch.base = before  # a small room is archived before the first sample: the growth counts from before the start
    t0 = env.sampler.run_time()
    sync_loop(env, watch)
    t1 = env.sampler.run_time()
    notes = syncwatch.count_notes(env.vault, "Chat")
    if notes == 0:
        raise RuntimeError("the archive wrote no note below the folder Chat of the vault")
    require_archived(env)
    env.rec["durations"].update({"archive_s": round(t1 - t0, 1), "archive_notes": notes})
    runone.shot(env, "after-archive")
    after = settle(env, since=t1)
    env.rec["phases"] = {"archive": {"peak": memsample.peak_of(env.sampler.rows_since(t0))}, "after-archive": runone.phase_record(after, env.sampler.rows_since(t1))}
    env.first = after


ENCRYPTED_NOTE = ("the encrypted half of the rooms is listed but its messages are not readable: the new device is not verified and the key backup was not restored (no recovery was tried; "
                  "a fresh sign-in shows such a message as undecryptable with `Enter recovery key…`, src/chat/item_ui.rs), so the decrypted text of those rooms is not in memory")


def work(env):
    if env.p["driver"] == "acct-joint":
        import jointrun  # several accounts in one profile (DEV-216)

        return jointrun.work(env)
    if env.p["kind"] == "matrix" and env.p["driver"] == "acct-sync":
        env.rec.setdefault("notes", []).append("Matrix: the sign-in was made before the sampled start by `shale matrix-signin` (it syncs no room), no room is opened: this is the memory of the first sync with the room list; " + ENCRYPTED_NOTE)
    prepare(env)
    if env.p["driver"] == "acct-archive":
        return archive_run(env)
    args = env.plan["cli"] or ["--vault", "/vault"]
    first_start = env.first_run or bool(env.plan["cli"])
    if env.plan["workload"] == "cli-signin" and env.first_run:
        cli_signin(env)  # unsampled, in the same fence and profile
        first_start = False  # the profile holds the settings file the sign-in start copied
    if env.plan["workload"] == "forge":
        env.rec.setdefault("notes", []).append(FORGE_NOTE)
        env.forge_place = forgeview.locate(env, first_start, launch, ["--env", "SHALE_KEEP_CONFIG=1"])  # unsampled, same fence and profile; a start the profile has had
        first_start = False
    launch(env, first_start, args)
    if env.plan["cli"]:
        run_command(env)
    elif env.first_run:
        first_sync(env)
    else:
        restart(env)


def execute(spec):
    """Runs the point once; returns {record, guard}. Never raises for a failed run: the reason is in the record (as `runone.execute`)."""
    env = AEnv(spec)
    env.rec = runone.skeleton(spec)
    env.reg = runenv.Registry(memsample.ProcFS())
    try:
        work(env)
        require_written(env)
        winsize.look(env)
        env.sampler.stop()
        res = env.sampler.results()
        runone.finish(env, res)
    except drivers.Skipped as e:
        env.rec["outcome"], env.rec["reason"] = "skipped", memdata.scrub(str(e))
    except GuardStop as e:
        env.guard = e.kind
        env.rec["outcome"], env.rec["reason"] = "failed", memdata.scrub(str(e))
    except LongerThan:
        stop_s = env.p.get("stop_s", env.cfg["run"]["stop_s"])
        env.rec["outcome"], env.rec["reason"] = "longer-than", f"longer than {stop_s} s"
        env.rec["longer_than_s"] = stop_s
    except CapEnded as e:  # the memory cap ended a process: a result (DEV-217)
        import jointrun

        jointrun.cap_result(env, e)
    except (fence.FenceError, memsample.Refused, RuntimeError, OSError) as e:
        env.rec["outcome"], env.rec["reason"] = "failed", memdata.scrub(f"{type(e).__name__}: {e}")[:300]
    finally:
        if env.p.get("cap_mb") and not env.guard:
            import jointrun

            jointrun.cap_settle(env)  # before the container is taken away: the cgroup is read once more, and a kill that another exception came first of is still the result
        record_limit(env)
        record_servers(env)
        cleanup(env)
    return {"record": env.rec, "guard": env.guard}


def record_limit(env):
    """What the kernel counted in the groups of the containers of this run, before they are taken away (DEV-227). A container that ended by SIGKILL by itself after it had nearly filled its
    limit was ended for it, even when the kill came between two looks."""
    if not env.watches:
        return
    env.watches[-1].poll(time.monotonic() - env.t0)
    events = [w.last["events"] for w in env.watches if w.last]
    seen = {k: sum(e.get(k, 0) for e in events) for k in ("oom", "oom_kill")}
    peak = max((w.last["peak_kb"] or w.last["current_kb"] or 0 for w in env.watches if w.last), default=0)
    rc = env.fence.proc.poll() if env.fence and env.fence.proc else None
    if rc in (137, -9) and not env.guard and not seen["oom_kill"]:
        seen["oom_kill"] = 1
        seen["oom"] = seen["oom"] or int(peak >= 0.9 * env.watches[-1].limit_mb * 1024)
    env.rec["limit"] = {**seen, "peak_kb": peak or None}


def record_servers(env):
    """The real memory of the stack copies' containers (`checks.server_memory`), once, before the run's containers are taken away; never a reason to fail a run."""
    copies = env.copies or ({env.p["kind"]: env.copy} if env.copy else {})
    out = {}
    try:
        for kind, c in sorted(copies.items()):
            if c and c.get("project"):
                out[kind] = {"size": c.get("size"), **checks.server_memory(env.run, env.podman, c["project"])}
    except Exception:  # noqa: BLE001  (a read of the machine's own state that failed: the record just has none)
        pass
    if out:
        env.rec["servers"] = out


def cleanup(env):
    """Always: the sampler's results, the container taken away (by its name and label), the processes of the run, the pictures and the profile's size."""
    spec = env.spec
    if env.plan:  # no token in any reason or note (the values of the run's secrets file), whatever raised it
        values = [line.rsplit("|", 1)[-1] for line in env.plan["secrets"]]
        env.rec["reason"] = memdata.redact(env.rec["reason"], values)
        env.rec["disturbances"] = [memdata.redact(d, values) for d in env.rec["disturbances"]]
    if env.sampler is not None:
        env.sampler.stop()
        runone.fill_results(env, env.sampler.results())
        if spec.get("series_dir"):
            env.sampler.write_series(os.path.join(spec["series_dir"], f"{env.p['id']}-run{spec['run_no']}.jsonl"))
    for f in env.fences:
        f.stop(env.g["quit_timeout_s"])
    if env.reg is not None:
        env.reg.stop_all(timeout=env.g["quit_timeout_s"])
        runenv.reap(env.fs, os.getpid(), env.dir, os.path.join(env.dir, "members.json"), grace=2.0)
    if env.rec["outcome"] in ("ok", "longer-than", "did-not-settle") and env.first_run and spec["run_no"] == 1:
        keep_profile(env)
    if env.vault and os.path.isdir(env.profile):
        env.rec["profile_disk"] = {"parts_bytes": {n: drivers.dir_size(os.path.join(env.profile, n)) for n in ("home", "config", "data", "cache", "state", "tmp")} | {"vault": drivers.dir_size(env.vault)}}
