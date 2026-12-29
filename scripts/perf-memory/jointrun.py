"""One run with several accounts in one profile (#1448, E2, F and G, DEV-216, DEV-217): called by `acctrun.work` for the driver `acct-joint`.

The profile holds the accounts of all the kinds of the point (mail, Matrix, Mastodon, calendar, Zammad, forge; E2: Matrix, calendar, Zammad, forge) and the add-ons that are only switched
on (XWiki, DokuWiki, Typst, LaTeX); the vault is a git repository with a local remote (git sync on). A run is one of

  * a joint first sync (run 1 of F, the first runs of E2 and of G7, G8): every kind until its OWN sign says done (`syncwatch`: a count in the store for mail, feeds and Zammad, the
    server's log and a quiet tree for the calendar and the forge, a quiet tree and a growing store for Matrix), the moment each was done in `durations.done_at_<kind>`; the stop time of
    2 hours applies to the whole. The window shows ONE tab at a time, so the views are used one after the other: it starts on the Feeds tab and presses the wheel until the post index has its
    count, then opens the forge view and in it the Issues list of the first favourite (forgeview.py) and scrolls it until no new page was asked, then the note again for settling;
  * E2 (`mode = "idle"`): after the joint first sync the accounts stay connected for `idle_minutes` with nothing new, and the processor time of each helper in the busiest 15 and 30 minutes
    of THAT stretch is in `phases.idle.cpu`;
  * a restart (the other runs of F, and G settled or with the book): a normal start from the profile of F's first sync, the forge list opened again, every kind proved by its store or the log;
  * G (`mode = "capped"`): the container has a memory cap and no swap; a process that the cap ends is a result (`CapEnded`, outcome `capped`), see `cap_result`.
The servers of the kinds all stand beside Shale (`stacks.ensure_many`), their CAs are in one bundle (`accounts.plan_joint`).
"""
import filecmp
import math
import os
import shutil
import subprocess
import time

import accounts
import acctrun
import checks
import drivers
import forgeview
import memdata
import memsample
import runone
import syncwatch
from runone import CapEnded, tick

PAGE_UP, PAGE_DOWN = "ff55", "ff56"  # xrig keysyms: Ctrl+PageUp and Ctrl+PageDown change the tab (global.next_tab, src/keys.rs)


# ---------------------------------------------------------------- the run folder


PROFILE_MARKER = ".shale-ui-env-profile"  # of tests/ui-env/ui-env.sh (--profile)


def merge_keyring(src, dest):
    """Mastodon's pretend keyring (files named by the checksum of the attributes) into the profile's own, so the other accounts' secrets stay: the joint run does not set FAKE_SECRET_DIR."""
    os.makedirs(dest, mode=0o700, exist_ok=True)
    for name in os.listdir(src):
        shutil.copyfile(os.path.join(src, name), os.path.join(dest, name))
        os.chmod(os.path.join(dest, name), 0o600)


def lay_book(src, vault):
    """G5, G6: the files of the book's vault `src` that the kept vault lacks, copied into it (never `.shale`, never `.git`, never over a kept file). The added paths.
    `RuntimeError`, with nothing copied, when a file is in both with other content or no file of the book is among the added ones."""
    add, differ = [], []
    for dp, dn, fn in os.walk(src):
        dn[:] = sorted(d for d in dn if d not in (".shale", ".git"))
        for name in sorted(fn):
            rel = os.path.relpath(os.path.join(dp, name), src)
            there = os.path.join(vault, rel)
            if not os.path.lexists(there):
                add.append(rel)
            elif not os.path.isfile(there) or not filecmp.cmp(os.path.join(src, rel), there, shallow=False):
                differ.append(rel)
    if differ:
        raise RuntimeError(f"the book cannot be laid over the kept vault: {len(differ)} file(s) are in both with other content, the first is {differ[0]}")
    if not any(r == "Buch-Einzelnote.md" or r.startswith("Buch" + os.sep) for r in add):
        raise RuntimeError("no file of the book was laid over the kept vault")
    for rel in add:
        os.makedirs(os.path.dirname(os.path.join(vault, rel)), exist_ok=True)
        shutil.copy2(os.path.join(src, rel), os.path.join(vault, rel))
    return add


def commit_added(env, paths):
    """The added files are one commit in the copy's git, with the generator's fixed identity, so the measured start finds no new files to commit; what else is uncommitted stays so."""
    git = {**drivers.GIT_ENV, "HOME": env.dir, "GIT_AUTHOR_NAME": "Perf", "GIT_AUTHOR_EMAIL": "perf@example.invalid", "GIT_COMMITTER_NAME": "Perf", "GIT_COMMITTER_EMAIL": "perf@example.invalid",
           "GIT_AUTHOR_DATE": "2026-12-02T08:00:00Z", "GIT_COMMITTER_DATE": "2026-12-02T08:00:00Z"}
    for cmd in (["add", "--", *paths], ["-c", "commit.gpgsign=false", "commit", "-q", "-m", "the book", "--", *paths]):
        subprocess.run(["git", "-C", env.vault, *cmd], check=True, env=git, capture_output=True)


def system_tex(profile):
    """The kept profile is F2's, made without LaTeX: its settings get `[tex] engine = "System"`, as the other LaTeX points have it."""
    path = os.path.join(profile, "config", "shale", "config.toml")
    with open(path, encoding="utf-8") as f:
        text = f.read()
    if "[tex]" not in text:
        with open(path, "a", encoding="utf-8") as f:
            f.write('\n[tex]\nengine = "System"\n')


def prepare(env):
    """The vault (the point's, or the kept one of a restart; G5 and G6: the kept one with the book and the TeX set laid over it and committed), the profile (empty, or the kept one), the settings and the secrets, the git remote and its trust, the
    CA bundle, the program with its helpers and xrig."""
    spec, p = env.spec, env.p
    env.vault = os.path.join(env.dir, "vault")
    env.plan = accounts.plan_joint(p["kinds"], env.copies, p, env.cfg["run"] | {"post_index_keep": env.acct["post_index_keep"]}, os.path.join(env.dir, "seed"), extra_addons=p["addons"])
    fresh = env.first_run or p.get("work") == "first-sync"
    keep_vault = os.path.join(env.keep.get("dir", ""), "vault")
    drivers.copy_tree(spec["vault_src"] if fresh else keep_vault, env.vault)
    book = p.get("work") == "book"
    added = lay_book(spec["vault_src"], env.vault) if book and not fresh else []
    if fresh:
        drivers.write_requires(env.vault, env.plan.get("requires", ()))
        drivers.write_claims(env.vault, env.plan.get("claims", ()))
        drivers.write_grants(env.vault, env.plan.get("addons", ()))
        os.makedirs(env.profile, mode=0o700)
        open(os.path.join(env.profile, PROFILE_MARKER), "w").close()  # the harness fills the profile before the start: ui-env.sh refuses a filled one without its marker
    else:
        drivers.copy_tree(os.path.join(env.keep["dir"], "profile"), env.profile)
    if book and p.get("engine") == "latex":
        drivers.install_tex_set(env.vault)  # the template of the export (`--template thesis/thesis-book`)
        added += [os.path.relpath(os.path.join(dp, n), env.vault) for dp, _, fn in os.walk(os.path.join(env.vault, "templates", "tex", "thesis")) for n in fn]
        system_tex(env.profile)
    if added and p.get("git"):
        commit_added(env, added)
    drivers.write_state(env.vault, [drivers.pick_open_note(env.vault)], active=1, feeds=env.plan["feeds"])
    if fresh and env.plan["fake_secrets"]:
        merge_keyring(env.plan["fake_secrets"], os.path.join(env.profile, "data", "fake-secrets"))
    accounts.append_cas(env.plan["ca_bundle"], env.plan["ca_files"])
    if p.get("git"):
        drivers.local_remote(env.dir, env.vault)
        drivers.trust_repo(os.path.join(env.profile, "data"), env.vault, as_path="/vault")  # the trust names `.git` by device and inode: the copy has new ones every run
    acctrun.install_tools(env)
    env.expect = env.plan["parts"].get("mastodon", env.plan["expect"])  # (the feed's own count is in the message of a feed that does not grow)
    bad = [k for k, e in env.plan["parts"].items() if e["sign"] in syncwatch.COUNTED and e["count"] <= 0]
    if bad:
        raise RuntimeError(f"the expected count of {', '.join(bad)} is 0: a run that expects nothing would measure nothing, so it is not started")


# biber of the TeX tree is linked against the old libcrypt, which the test image (Arch) does not have
LIBCRYPT = "/usr/lib/libcrypt.so.1"


def tex_options(env):
    """The options that give the container a TeX tree (G5, G6): the folder of the `lualatex` of `--tool lualatex=` (by default the tree of `memory.py tex`), which must be a self-contained TeX Live
    (`<root>/bin/<system>/lualatex` and `<root>/texmf-dist`). A tree inside a dot folder of the home folder (the state folder is one) is copied into the run's own folder first, because the fence
    refuses to mount those (`deny_mount_source`); it is mounted read-only at its own place and its programs are put on PATH. The compile makes a private copy of the font cache and only reads the tree
    (`src/pdf/tex/confine.rs`). A skipped point with the reason when there is none."""
    tool = drivers.find_tool("lualatex", env.spec["tools"])
    if not tool:
        raise drivers.Skipped("lualatex was not found: run `memory.py tex` (it copies the TeX Live of the local test image; nothing is downloaded) or give --tool lualatex=PATH")
    real = os.path.realpath(os.path.join(tool, "lualatex"))
    root = os.path.dirname(os.path.dirname(os.path.dirname(real)))  # <root>/bin/<system>/lualatex
    if root in env.acct["tex_refused_roots"] or not os.path.isdir(os.path.join(root, "texmf-dist")):
        raise drivers.Skipped("the TeX of this machine is not a TeX Live in a folder of its own (it is in the system's folders), so the container cannot be given it: run `memory.py tex` or give --tool lualatex= the lualatex of such a tree")
    home = os.path.realpath(os.path.expanduser("~"))
    if root.startswith(os.path.join(home, ".")):
        copy = os.path.join(env.dir, "texlive")
        drivers.copy_tree(root, copy)
        real, root = os.path.join(copy, os.path.relpath(real, root)), copy
    lib = []
    if os.path.isfile(LIBCRYPT):  # a copy of the machine's own, in the run folder (the fence mounts nothing of the system's)
        shutil.copyfile(LIBCRYPT, os.path.join(env.dir, "libcrypt.so.1"))
        lib = ["--mount", f"{os.path.join(env.dir, 'libcrypt.so.1')}:/usr/lib/libcrypt.so.1:ro"]
    return ["--mount", f"{root}:{root}:ro", "--env", f"PATH={os.path.dirname(real)}:/usr/local/bin:/usr/bin:/bin", *lib]


def run_options(env):
    """The options of the sampled start that are not the plan's: the cap, the git remote, the TeX tree."""
    p, extra = env.p, []
    if p.get("cap_mb"):
        extra += ["--memory", f"{p['cap_mb']}m"]
    if p.get("git"):
        remote = os.path.join(env.dir, "remote.git")
        extra += ["--mount", f"{remote}:{remote}"]
    if p.get("work") == "book":
        extra += tex_options(env)
    return extra


# ---------------------------------------------------------------- the cap


def start_cap(env):
    """After the container runs: the cgroup of its first process is watched at every look (`on_tick`); a capped run ends when the container is gone or `cap_after_s` have passed since the
    first kill; any run ends with a reason when the container is gone."""
    env.cap_t0 = env.sampler.run_time()  # (the watch itself was made in `acctrun.launch`, as soon as the container ran)
    env.on_tick = on_tick


def on_tick(env):
    t = env.sampler.run_time() if env.sampler else 0.0
    if env.cap:
        env.cap.poll(t)
    gone = env.fence is not None and env.fence.proc is not None and env.fence.proc.poll() is not None
    killed = env.cap is not None and env.cap.first_kill is not None
    if env.cap and (gone or (killed and t - env.cap.first_kill >= env.acct["cap_after_s"])):
        raise CapEnded("the container ended" if gone else f"{env.acct['cap_after_s']} s after the first process was ended by the cap")
    if gone:
        raise RuntimeError(f"the container ended (exit code {env.fence.proc.returncode}) before the run was over")


def cap_block(env, ended):
    """The `cap` block of the record: the limit, what the cgroup said (or why it could not be read), the processes that ended, whether Shale lived on, the exit code of the container's command."""
    p = env.p
    out = {"limit_mb": p["cap_mb"], "swap": "none (memory plus swap are the same size)", **(env.cap.record() if env.cap else {"readable": False, "why": "no cap"})}
    rows = env.sampler.rows_since() if env.sampler else []
    out.update({"ended": [{"kind": k, "at_s": t} for k, t in ended], "shale_lived": bool(env.sampler and env.sampler.root_alive() and env.fence.proc.poll() is None),
                "last_total_kb": next((r["total"] for r in reversed(rows) if r["total"] is not None), None), "exit_code": env.fence.proc.poll() if env.fence and env.fence.proc else None,
                "last_kinds_kb": rows[-1].get("kinds", {}) if rows else {}})
    out["counts_against_the_cap"] = "Shale, its helpers and programs, the virtual X server with Mesa's software drawing, the memory disk for temporary files (512 MB) and the page cache of what the container writes; the servers are other containers"
    return out


def capped_run(rec):
    """Whether the cap ended a process in this run: outcome `capped`, or any outcome whose `cap` block saw the kernel end one (a second run of a capped point is made for either)."""
    return rec["outcome"] == "capped" or bool((rec.get("cap") or {}).get("oom_kill"))


def cap_settle(env):
    """At the end of every run of a capped point, whatever ended it: the cgroup is read once more (the last good read when it is gone). When the kernel ended a process, or the container ended by
    a signal (137), a run that came to a RuntimeError or a FenceError first ("no helper process", stuck, the container gone) is recorded `capped` with that text kept in the reason; a run that
    thrashed until the stop time (`longer-than`) or did not settle keeps its outcome and gets the `cap` block; a failed run without a kill is left alone."""
    if env.cap is None or env.rec["outcome"] in ("skipped", "capped"):
        return
    env.cap.poll(env.sampler.run_time() if env.sampler else 0.0)
    rc = env.fence.proc.poll() if env.fence and env.fence.proc else None
    killed = env.cap.killed() or rc in (137, -9)
    out, why = env.rec["outcome"], env.rec["reason"]
    if out == "ok" or not (killed or out in ("longer-than", "did-not-settle")):
        return
    if out == "failed":
        cap_result(env, CapEnded("another error ended the run first"), prior=why)
        return
    env.rec["cap"] = cap_block(env, ended_of(env))


def ended_of(env):
    """The processes that ended after the cap was watched: Shale and helpers, and anything within 5 s before the first kill."""
    t0 = getattr(env, "cap_t0", 0.0)
    if not env.sampler:
        return []
    return [(k, t) for k, t in env.sampler.ended_since(t0) if k.startswith(("shale", "helper:")) or (env.cap and env.cap.first_kill is not None and t >= env.cap.first_kill - 5)]


def cap_result(env, exc, prior=None):
    """A run that the cap ended is a RESULT: the outcome `capped`, the reason in words, the `cap` block, a picture. Called by `acctrun.execute`."""
    ended = ended_of(env)
    try:
        runone.shot(env, "capped")
    except Exception:  # noqa: BLE001  (a picture of a window that the cap may have ended: never a reason to lose the result)
        pass
    block = cap_block(env, ended)
    env.rec["cap"], env.rec["outcome"] = block, "capped"
    first = ", ".join(f"{k} at {t} s" for k, t in ended[:4]) or "no process was seen to end (see the cgroup's numbers)"
    env.rec["reason"] = f"the memory cap of {env.p['cap_mb']} MB ended the run ({exc.why}); ended: {first}; Shale {'lived on' if block['shale_lived'] else 'did not live on'}" + (f"; first seen as: {prior}" if prior else "")
    log = env.fence.log_path if env.fence else None
    try:
        tail = [x for x in open(log, errors="replace").read().strip().splitlines()[-3:]] if log else []
        env.rec["cap"]["container_log_tail"] = [memdata.scrub(x)[:160] for x in tail]
    except OSError:
        pass


# ---------------------------------------------------------------- the first sync of all the kinds


class Views:
    """The one window shows one tab: the Feeds tab is scrolled first, then the forge list is opened (clicks in the forge view, forgeview.py) and scrolled. `round` is called once per poll."""

    def __init__(self, env, place, watches):
        self.env, self.place, self.watches = env, place, watches
        self.feed = forgeview.FeedScroll(env) if "mastodon" in watches else None
        self.forge, self.stage = None, "feed" if self.feed else "forge" if "forgejo" in watches else "end"
        self.finished = "forgejo" not in watches and not self.feed
        if self.feed and "forgejo" in watches:
            watches["forgejo"].arm(math.inf)  # the forge list is opened only after the feed (minutes with 1,000 posts): until the click nothing can be missing

    def round(self, counts, pages, done_at):
        if self.stage == "feed":
            if "mastodon" in done_at:
                self.stage = "forge" if "forgejo" in self.watches else "end"
            else:
                self.feed.round(counts.get("mastodon"), [])
        if self.stage == "forge" and self.forge is None:
            self.forge = forgeview.ForgeScroll(self.env, self.place)
            self.watches["forgejo"].arm(self.env.sampler.run_time())  # the wait for the list's first request counts from the click
            runone.shot(self.env, "forge-list")
        elif self.stage == "forge":
            self.forge.round(None, pages.get("forgejo", []))
        self.finished = self.stage == "end" or (self.forge is not None and self.forge.finished)
        if self.forge is not None and self.forge.finished:
            self.stage = "end"


def watches_for(env, restart):
    """A `Watch` for every kind that has a sign to wait for. A restart waits for the stores to show what the first sync fetched (`restart_min_fraction` of the count) and for the log
    of the calendar and the forge; Matrix is proved by its store on disk (its sign, a growing store, cannot hold in a restart)."""
    a, out = env.acct, {}
    for kind, expect in env.plan["parts"].items():
        if restart and kind == "matrix":
            continue
        e = {**expect, "count": int(expect["count"] * a["restart_min_fraction"])} if restart and expect["sign"] in syncwatch.COUNTED else expect
        out[kind] = syncwatch.Watch(e, a["quiet_min"] * 60, env.cfg["sampler"]["settle_cpu_low_cores"], stuck_s=a["stuck_min"] * 60, proof_wait_s=a["proof_wait_min"] * 60)
        out[kind].kind_expect = e
        if kind == "matrix":
            out[kind].base = getattr(env, "base_rows", None)  # a small account is in the store before the first sample (acctrun.matrix_sign_in)
    return out


def sync_all(env, watches, place, since):
    """Polls every kind about every `sync_poll_s` until each is done and the scrolling has ended; `LongerThan` at the stop time (with the fraction of each count in the record), a
    `RuntimeError` naming the kind that is stuck or that the server's log never showed."""
    a, end = env.acct, time.monotonic() + env.p.get("stop_s", env.cfg["run"]["stop_s"])
    views, done = Views(env, place, watches), env.done_at
    while True:
        tick(env)
        counts, pages = {}, {}
        for kind, w in watches.items():
            counts[kind], pages[kind] = acctrun.observe(env, w, w.kind_expect, kind, since, tag=kind)
            state = w.state()
            if state in ("nothing", "stuck"):
                raise RuntimeError(f"{kind}: " + (f"the server's log showed none of the requests of the add-on within {a['proof_wait_min']} min" if state == "nothing" else f"stopped at {w.count} of {w.kind_expect['count']}: nothing was added for {w.stuck_s} s"))
            if state == "done" and kind not in done:
                done[kind] = round(env.sampler.run_time() - env.t_sync0, 1)
        views.round(counts, pages, done)
        if len(done) == len(watches) and views.finished:
            for kind, secs in done.items():
                env.rec["durations"][f"done_at_{kind}"] = secs
            return
        if time.monotonic() > end:
            for kind, w in watches.items():
                if w.reached() is not None:
                    env.rec["durations"][f"reached_pct_{kind}"] = round(100 * w.reached(), 1)
            for kind, secs in done.items():
                env.rec["durations"][f"done_at_{kind}"] = secs
            env.rec["durations"]["not_done"] = " ".join(k for k in watches if k not in done)
            env.rec["durations"]["view_stage"] = views.stage
            raise runone.LongerThan()
        time.sleep(a["sync_poll_s"])


def go_to_note(env, tabs_right):
    """Back to the note tab (the first), for the settling: Ctrl+PageUp for every tab to its right."""
    if tabs_right:
        env.win.xr([f"{300 * i} K {PAGE_UP} 2" for i in range(tabs_right)], 1, wait=60, focus=False)


def sync_phase(env, restart, names):
    """The first sync of all the kinds (or the restart's proof), the settling and the phases of the record."""
    acctrun.wait_window(env)
    env.first = {"state": "none", "values": None}
    watches = watches_for(env, restart)
    runone.shot(env, "start")
    since = env.launched
    env.t_sync0 = t0 = env.sampler.run_time()
    sync_all(env, watches, env.forge_place, since)
    t1 = env.sampler.run_time()
    env.rec["durations"]["sync_s"] = round(t1 - t0, 1)
    if restart:
        prove_matrix(env)
    runone.shot(env, "after-sync")
    for kind, e in env.plan["parts"].items():
        if e.get("helper") and not env.sampler.has_kind(e["helper"]):
            raise RuntimeError(f"no {e['helper']} process was seen below Shale: the {kind} account fetched nothing, so this run measured nothing")
    go_to_note(env, ("mastodon" in env.plan["parts"]) + ("forgejo" in env.plan["parts"]))  # the tabs to the right of the note: the feed, the forge list
    rows = env.sampler.rows_since(t0)
    after = runone.settle(env, since=t1)
    env.rec["phases"] = {names[0]: {"peak": memsample.peak_of(rows)}, names[1]: runone.phase_record(after, env.sampler.rows_since(t1))}
    env.first = after
    return t1


def prove_matrix(env):
    """A restart of Matrix: the store of the kept profile is on disk and not empty (its first sync is not repeated)."""
    if "matrix" in env.plan["parts"] and syncwatch.store_rows(os.path.join(acctrun.data_dir(env), "shale", "addons", "matrix")) <= 0:
        raise RuntimeError("after the restart the Matrix store on disk is empty: the account is not there")


def idle(env, t_from):
    """E2: connected with nothing new for `idle_minutes`; the guards are looked at, the helpers must live to the end; the processor time of the stretch is its own number."""
    p, a = env.p, env.acct
    end = time.monotonic() + p["idle_minutes"] * 60
    while time.monotonic() < end:
        tick(env)
        time.sleep(min(a["idle_poll_s"], max(0.0, end - time.monotonic())))
    for kind, e in env.plan["parts"].items():
        if e.get("helper") and not env.sampler.has_kind(e["helper"]):
            raise RuntimeError(f"no {e['helper']} process after {p['idle_minutes']} minutes of waiting")
    runone.shot(env, "after-idle")
    env.rec["durations"]["idle_s"] = round(env.sampler.run_time() - t_from, 1)
    after = runone.settle(env, since=t_from)
    block = runone.phase_record(after, env.sampler.rows_since(t_from))
    block["cpu"] = env.sampler.cpu_since(t_from)
    env.rec["phases"]["idle"] = block
    env.first = after


def run_book(env):
    """G5, G6: the book of about 500 pages exported by LaTeX in the same container, by `podman exec` (its process is a root of the sampler by its cgroup, `by_cgroup`); the export must have
    written its file, and the cap may end it (a result)."""
    argv = ["shale", "export", "pdf", "/vault/Buch", "--vault", "/vault", "--instance", "never", "--wait", "--replace", "-o", "/out/book.pdf", "--engine", "latex", "--template", env.p["template"]]
    rcfile, log, out = (os.path.join(env.out, n) for n in ("export.rc", "export.log", "book.pdf"))
    rc, _, err = env.run([env.podman, "exec", "-d", env.fence.name, "sh", "-c", '"$@" >/out/export.log 2>&1; echo $? >/out/export.rc', "sh", *argv], None, 120)
    if rc != 0:
        raise RuntimeError(f"the export could not be started in the container (exit {rc}): {err.strip()[-120:]}")
    end, root, gone = time.monotonic() + env.p.get("stop_s", env.cfg["run"]["stop_s"]), None, None
    t0 = env.sampler.run_time()
    while time.monotonic() < end:
        tick(env)
        root = root or next((pid for pid in exec_roots(env)), None)
        if os.path.exists(rcfile) and os.path.getsize(rcfile):
            break
        if root and not env.fs.stat(root)[0]:
            gone = gone or time.monotonic()
            if time.monotonic() - gone > 5:  # the shell around it was ended too, so there is no exit code
                break
        time.sleep(1.0)
    else:
        raise runone.LongerThan()
    code = open(rcfile).read().strip() if os.path.exists(rcfile) else ""
    if code != "0" or not os.path.isfile(out) or os.path.getsize(out) == 0:
        if env.cap:
            env.cap.poll(env.sampler.run_time())
            if env.cap.first_kill is not None:
                raise CapEnded("the export was ended by the cap")
        said = ""
        if os.path.isfile(log):
            with open(log, errors="replace") as f:
                said = " ".join(f.read()[-400:].split())
        raise RuntimeError(f"the export in the container wrote no file (exit code {code or 'unknown'}): {said[-200:]}")
    env.rec["durations"].update({"export_s": round(env.sampler.run_time() - t0, 1), "output_bytes": os.path.getsize(out)})


def exec_roots(env):
    """The pids (on the host) of a `shale export` below the container's cgroup that the sampler does not have yet; each is added as a root (checked by the cgroup of the container)."""
    init, _ = env.fence.init_key(env.fs)
    found = []
    for name in os.listdir(env.fs.root):
        if name.isdigit() and env.fs.exe_name(int(name)) == "shale" and "export" in env.fs.cmdline0(int(name)) and memsample.cgroup_of(env.fs, int(name)) == memsample.cgroup_of(env.fs, init):
            pid = int(name)
            if not getattr(env, "book_root", None):
                env.sampler.add_root(pid)
                env.book_root = pid
            found.append(pid)
    return found


# ---------------------------------------------------------------- the run


NOTE = ("Joint run: the accounts of {kinds} are in one profile, the add-ons XWiki, DokuWiki, Typst and LaTeX are switched on without an account, git sync is on. One window shows one tab: the Feeds tab "
        "is scrolled first, then the forge view is opened, in it the Issues list of its first favourite, and scrolled, then the note is shown for the settling. {extra}")


def work(env):
    """The run of a joint point (`acctrun.work` calls this): prepare, the Matrix sign-in and the start of the forge click place (both unsampled), the sampled start, and the work of the mode."""
    p = env.p
    env.fs = memsample.ProcFS()
    env.rec.setdefault("notes", []).append(NOTE.format(kinds=", ".join(p["kinds"]), extra=acctrun.ENCRYPTED_NOTE if "matrix" in p["kinds"] else ""))
    prepare(env)
    fresh = env.first_run or p.get("work") == "first-sync"
    first = fresh
    if fresh:
        acctrun.cli_signin(env)  # the first start of the profile: its settings and secrets are copied in, the account is signed in, nothing is sampled
        first = False
    env.forge_place = forgeview.locate(env, first, acctrun.launch, ["--env", "SHALE_KEEP_CONFIG=1"]) if "forgejo" in p["kinds"] else None
    acctrun.launch(env, False, ["--vault", "/vault"], extra=run_options(env))
    start_cap(env)
    t1 = sync_phase(env, restart=not fresh, names=("first-sync", "after-sync") if fresh else ("restart", "after-start"))
    if p["mode"] == "idle":
        idle(env, env.sampler.run_time())
    if p.get("work") == "book":
        run_book(env)
        env.rec["phases"]["book"] = {"peak": memsample.peak_of(env.sampler.rows_since(t1))}
        env.first = runone.settle(env, since=env.sampler.run_time())
    if env.cap:
        env.cap.poll(env.sampler.run_time())
        env.rec["cap"] = cap_block(env, [])
        env.rec["cap"]["outcome"] = "the cap was not reached: no process was ended by it"
