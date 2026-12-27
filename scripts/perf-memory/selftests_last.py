"""The tests of the last workloads of the memory harness (#1448, DEV-214 to DEV-219): the forge list, joint runs, the memory cap, the cores, the graphics card, the kernel's peaks.

Fakes only (no Shale, no container, no display, no clock): a fake `podman`, a folder of files for /proc and /sys, and stand-in functions for what starts a program.
"""
import json
import os
import struct

import accounts
import drivers
import forgeview
import memory
import syncwatch
from selftests import Tmp, test, write
from selftests_acct import FakeSampler, acct_env, seeded


def png(path, w, h):
    """A file with the header of a PNG of this size (all the harness reads)."""
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + struct.pack(">I", 13) + b"IHDR" + struct.pack(">II", w, h) + b"\x08\x02\x00\x00\x00")


# The labels of a real start of Shale in script mode on the demo of the forge view (1360x840): `--view forge --keys 'waitfor:@Forges: browse|click:@Forges: browse|waitfor:@ada/docs|click:@ada/docs|waitfor:@Issues|dump'`,
# cut to the tree, the header and the ribbon ("Forges" at 83,650 is a note of that vault).
DUMP = """script: "git.home.example.test (Forgejo)" at 423,336
script: "ada/notes-app" at 385,288
script: "Commits" at 385,264
script: "Actions" at 380,240
script: "Pull requests" at 397,216
script: "Issues" at 376,192
script: "ada/docs" at 369,168
script: "Favourites" at 357,144
script: "Forges" at 401,57
script: "Forges" at 339,21
script: "Forges" at 83,650
script: "Forges: browse the issues, pull requests, commits and CI run" at 22,640
"""
PLACES = [(22, 640), (369, 168), (376, 192)]


# spec: DEV-214
@test
def the_places_of_the_forge_click_are_found_from_the_dump_of_a_script_start_and_refused_when_they_are_not_in_the_tree():
    """places: the Forges icon of the ribbon, the row of the first favourite and its "Issues" row, the last two in the left half of the window; a missing one, or one elsewhere, is refused with the reason; png_size reads a header"""
    assert forgeview.places(DUMP, (1360, 840), "ada/docs") == PLACES
    cases = (
        (DUMP.replace("Forges: browse", "Elsewhere"), "no Forges icon"),
        (DUMP.replace('"ada/docs"', '"ada/other"'), "no row of the repository ada/docs"),
        (DUMP.replace('"Issues"', '"Other"'), 'no label "Issues"'),
        (DUMP.replace("376,192", "976,192"), "not where it belongs"),
        (DUMP.replace("376,192", "376,900"), "not where it belongs"),
    )
    for text, why in cases:
        try:
            forgeview.places(text, (1360, 840), "ada/docs")
            raise AssertionError(why)
        except ValueError as e:
            assert why in str(e), str(e)
    assert forgeview.window_size("1360x840") == (1360, 840)
    with Tmp() as tmp:
        png(os.path.join(tmp, "a.png"), 1360, 840)
        assert forgeview.png_size(os.path.join(tmp, "a.png")) == (1360, 840) and forgeview.png_size(os.path.join(tmp, "none.png")) is None
        write(tmp, "b.png", "not a png at all, not a png at all")
        assert forgeview.png_size(os.path.join(tmp, "b.png")) is None


# spec: DEV-214
@test
def the_opened_rows_of_the_trees_are_forgotten_before_the_start_that_finds_them():
    """forget_folds: `tree_folds` of the vault's state file goes (else a restart finds the repository open and its click closes it), the tabs stay; a missing or broken file is left alone"""
    with Tmp() as tmp:
        forgeview.forget_folds(tmp)
        os.makedirs(os.path.join(tmp, ".shale"))
        write(tmp, ".shale/state.json", '{"version": 2, "tabs": [{"view": "forge"}], "tree_folds": {"forge": ["x"]}}')
        forgeview.forget_folds(tmp)
        with open(os.path.join(tmp, ".shale", "state.json")) as f:
            assert json.load(f) == {"version": 2, "tabs": [{"view": "forge"}]}
        write(tmp, ".shale/state.json", "not json")
        forgeview.forget_folds(tmp)
        with open(os.path.join(tmp, ".shale", "state.json")) as f:
            assert f.read() == "not json"


class Proc:
    def __init__(self, rc):
        self.rc = self.returncode = rc

    def poll(self):
        return self.rc


class Fx:
    """A fence whose process has ended with `rc`, and a log with what the script start printed."""

    def __init__(self, rc, log):
        self.proc, self.log_path, self.stopped = Proc(rc), log, False

    def stop(self, grace=0):
        self.stopped = True


def locate_env(tmp, rc=0, dump=DUMP, size=(1360, 840)):
    acctrun, env = acct_env(tmp)
    env.plan = {"repo": "ada/docs"}
    env.out = os.path.join(tmp, "out")
    os.makedirs(env.out)
    write(tmp, "ui.log", dump)
    png(os.path.join(env.out, "locate.png"), *size)
    launched = []

    def launch(e, first, args, sampled=True, extra=()):
        launched.append((first, list(args), sampled, list(extra)))
        e.fence = Fx(rc, os.path.join(tmp, "ui.log"))

    return env, launch, launched


# spec: DEV-214
@test
def the_forge_click_comes_from_an_unsampled_start_of_the_same_window_size_and_not_from_a_guess():
    """locate: an unsampled script start with the window size of a normal start, the two clicks that open the tree to the "Issues" row, `waitfor:@Issues|dump`, the settings kept; the picture must have the window's size (pixel ratio 1); a failed start or a missing row is a failure naming the reason; the container is taken away"""
    with Tmp() as tmp:
        env, launch, launched = locate_env(tmp)
        assert forgeview.locate(env, True, launch, ["--env", "SHALE_KEEP_CONFIG=1"]) == PLACES
        first, args, sampled, extra = launched[0]
        assert first is True and sampled is False and extra == ["--env", "SHALE_KEEP_CONFIG=1"] and env.fence.stopped
        assert args[args.index("--size") + 1] == "1360x840" == env.acct["window"] and "click:@Forges: browse|waitfor:@ada/docs|click:@ada/docs|waitfor:@Issues|dump" in args[args.index("--keys") + 1] and args[args.index("--vault") + 1] == "/vault"
        assert args[:2] == ["--screenshot", "/out/locate.png"]
    for kw, why in (({"rc": 4}, "exit code 4"), ({"rc": None}, "did not end in time"), ({"size": (2720, 1680)}, "pixel ratio"), ({"dump": 'script: "Notes" at 1,1\n'}, "no Forges icon")):
        with Tmp() as tmp:
            env, launch, _ = locate_env(tmp, **kw)
            env.acct["locate_timeout_s"] = -61  # no waiting for the process that does not end
            try:
                forgeview.locate(env, False, launch, [])
                raise AssertionError(why)
            except RuntimeError as e:
                assert why in str(e), str(e)
            assert env.fence.stopped


class Win:
    def __init__(self):
        self.sent = []

    def xr(self, lines, *a, **k):
        self.sent.append(lines)


# spec: DEV-214
@test
def the_forge_list_is_scrolled_until_no_new_page_was_asked_and_the_feed_rule_does_not_apply_to_it():
    """sync_loop with the forge scroll: no count (None) is no stall; the list is clicked once at the located place, scrolled while pages come, the scrolling ends after forge_stall_rounds rounds without a new page
    (or forge_rounds), and a quiet tree before that does not end the run; the record has the requests, the pages and the last page"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.p = {**env.p, "kind": "forgejo"}
        env.expect = {"sign": "server-log", "count": 50, "patterns": [syncwatch.FORGE_LIST], "pages_of": syncwatch.FORGE_LIST, "project": "p", "service": "forgejo"}
        env.win, env.forge_place = Win(), PLACES
        env.sampler = FakeSampler(lambda: None)
        seen = [0]
        asked = {1: [1], 2: [1, 2], 3: [1, 2, 3], 4: [1, 2, 3, 4]}

        def log_seen(run, podman, project, service, since, patterns, pages_of=None):
            seen[0] += 1
            pages = asked.get(seen[0], [1, 2, 3, 4])
            return {patterns[0]: len(pages) + 1}, pages

        real = syncwatch.log_seen
        syncwatch.log_seen = log_seen
        try:
            step = acctrun.forgeview.ForgeScroll(env, env.forge_place)
            assert env.win.sent == [["1000 C 22 640", "2500 C 369 168", "4000 C 376 192"]]
            acctrun.sync_loop(env, syncwatch.Watch(env.expect, 300, 0.1, proof_wait_s=300), step, 1.0)
        finally:
            syncwatch.log_seen = real
        wheels = [x for x in env.win.sent if len(x) == 2]
        a = env.acct
        assert step.finished and all(w == [f"0 M {a['forge_pointer']}", f"200 W d {a['feed_wheel_clicks']}"] for w in wheels)
        assert len(wheels) == 3 + a["forge_stall_rounds"], len(wheels)  # a round per poll: while a new page came (the first three), then the rounds without one
        assert seen[0] > 6, "a tree that was quiet at the 6th poll did not end the run while the scrolling went on"
        d = env.rec["durations"]
        assert d["pages_seen"] == 4 and d["last_page"] == 4 and d["requests_seen"] == 5
        env.acct["forge_rounds"] = 2  # forge_rounds ends the scrolling too
        s2 = acctrun.forgeview.ForgeScroll(env, PLACES)
        for i in range(5):
            s2.round(None, [1, 2, 3, 4][: i + 1])
        assert s2.finished and len([x for x in env.win.sent if len(x) == 2]) == len(wheels) + 2


# spec: DEV-214
@test
def the_forge_restart_opens_and_scrolls_the_list_like_the_first_sync_and_the_feed_still_must_grow():
    """restart (forge workload) runs the first-sync routine with its own phase names and notes a cut-off first sync; FeedScroll fails when the post count does not grow for feed_stall_rounds rounds"""
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.plan, env.keep = {"workload": "forge"}, {"cut_off": True}
        called = []
        real = acctrun.first_sync
        acctrun.first_sync = lambda e, names=("first-sync", "after-sync"): called.append(names)
        try:
            acctrun.restart(env)
        finally:
            acctrun.first_sync = real
        assert called == [("restart-list", "after-list")] and env.rec["disturbances"] == ["restart from a first sync that was cut off at the stop time"]
        env.win, env.expect = Win(), {"count": 100}
        feed = forgeview.FeedScroll(env)
        feed.round(10, [])
        feed.round(20, [])
        for _ in range(env.acct["feed_stall_rounds"] - 1):
            feed.round(20, [])
        try:
            feed.round(20, [])
            raise AssertionError("stalled")
        except RuntimeError as e:
            assert "did not grow" in str(e)
        p = {**env.p, "kind": "forgejo"}
        pl = accounts.plan("forgejo", seeded("forgejo", tmp, counts={"issues": 50}, issues_per_repo={"mem-repo-00": 50}), p, {"post_index_keep": 1}, tmp, token_of=lambda n: "tok")
        assert pl["expect"]["patterns"] == [syncwatch.FORGE_LIST] and pl["expect"]["pages_of"] == syncwatch.FORGE_LIST and pl["workload"] == "forge" and pl["views"] == ["forge"]


# ---------------------------------------------------------------- the checks of the system: cores, graphics, kernel peaks, the cap


def fake_cpus(tmp, spec):
    """A /sys/devices/system/cpu: spec = {cpu: (core id, max kHz)}."""
    root = os.path.join(tmp, "cpu")
    os.makedirs(root)
    write(root, "online", f"0-{max(spec)}")
    for cpu, (core, khz) in spec.items():
        d = os.path.join(root, f"cpu{cpu}")
        os.makedirs(os.path.join(d, "topology"))
        os.makedirs(os.path.join(d, "cpufreq"))
        write(os.path.join(d, "topology"), "core_id", str(core))
        write(os.path.join(d, "topology"), "physical_package_id", "0")
        write(os.path.join(d, "cpufreq"), "cpuinfo_max_freq", str(khz))
    return root


# spec: DEV-218
@test
def four_separate_performance_cores_are_picked_by_the_topology_and_every_process_must_have_them_and_no_others():
    """pick_cores: one logical processor of each of the n fastest physical cores (SMT siblings and efficiency cores left out), a machine with fewer is refused; check_affinity: Cpus_allowed_list of every process below the roots must equal the list"""
    import checks
    from selftests import FakeProc

    with Tmp() as tmp:
        # 6 performance cores with 2 threads each (cpus 0-11, 5.6 and 5.5 GHz) and 4 efficiency cores (12-15, 4.3 GHz)
        spec = {c: (c // 2, 5600000 if c < 4 else 5500000) for c in range(12)} | {c: (c, 4300000) for c in range(12, 16)}
        root = fake_cpus(tmp, spec)
        assert checks.pick_cores(4, root) == "0,2,4,6" and checks.pick_cores(6, root) == "0,2,4,6,8,10"
        try:
            checks.pick_cores(7, root)
            raise AssertionError("only 6")
        except checks.CheckFailed as e:
            assert "6 separate performance cores" in str(e)
    assert checks.expand("0-3,8,10-11") == {0, 1, 2, 3, 8, 10, 11} and checks.expand("") == set()
    with Tmp() as tmp:
        fp = FakeProc(os.path.join(tmp, "proc"))
        os.makedirs(fp.root)
        fp.add(10, 1, "shale", "shale", kids=(11, 12))
        fp.add(11, 10, "helper", "shale-source-matrix")
        fp.add(12, 10, "git", "git")
        for pid, lst in ((10, "0,2,4,6"), (11, "0,2,4,6"), (12, "0,2,4,6")):
            write(os.path.join(fp.root, str(pid)), "status", f"Name:\tx\nVmSize:\t1 kB\nCpus_allowed_list:\t{lst}\n")
        ms = __import__("memsample").ProcFS(fp.root)
        assert checks.check_affinity(ms, [10], "0,2,4,6") == 3
        write(os.path.join(fp.root, "11"), "status", "Name:\tx\nCpus_allowed_list:\t0-27\n")
        try:
            checks.check_affinity(ms, [10], "0,2,4,6", again_s=0)
            raise AssertionError("a helper on every core")
        except checks.CheckFailed as e:
            assert "1 of 3 processes" in str(e) and "helper:matrix" in str(e)
        write(os.path.join(fp.root, "11"), "status", "Name:\tx\n")  # unreadable list
        try:
            checks.check_affinity(ms, [10], "0,2,4,6", again_s=0)
            raise AssertionError("no list")
        except checks.CheckFailed as e:
            assert "unreadable" in str(e)
        # a program that sets its processors between the two looks (the `taskset` that starts the export) is not wrong
        real, checks.time.sleep = checks.time.sleep, lambda _s: write(os.path.join(fp.root, "11"), "status", "Name:\tx\nCpus_allowed_list:\t0,2,4,6\n")
        try:
            assert checks.check_affinity(ms, [10], "0,2,4,6") == 3
        finally:
            checks.time.sleep = real


# spec: DEV-219
@test
def the_renderer_is_the_card_only_when_a_render_node_is_open_and_no_software_driver_is_mapped_and_the_kernels_peaks_are_read_once():
    """renderer_of: hardware needs an open DRM node and no software library; lavapipe, llvmpipe or no node is software and the text has no path; kernel_peaks: per kind the largest values of the tree"""
    import checks
    import memsample
    from selftests import FakeProc

    with Tmp() as tmp:
        fp = FakeProc(os.path.join(tmp, "proc"))
        os.makedirs(fp.root)
        fp.add(10, 1, "shale", "shale", vm=(3000000, 3500000, 700000), kids=(11,))
        fp.add(11, 10, "helper", "shale-source-typst", vm=(1000000, 6000000, 250000))
        sysfs = os.path.join(tmp, "drm")
        os.makedirs(os.path.join(sysfs, "renderD128", "device"))
        write(os.path.join(sysfs, "renderD128", "device"), "uevent", "DRIVER=amdgpu\nPCI_ID=1002:7550\n")
        fs = memsample.ProcFS(fp.root)
        write(os.path.join(fp.root, "10"), "maps", "7f00-7f01 r-xp 0 0:0 0 /usr/lib/libvulkan_radeon.so\n7f02-7f03 r-xp 0 0:0 0 /usr/lib/libc.so.6\n")
        os.makedirs(os.path.join(fp.root, "10", "fd"))
        os.symlink("/dev/dri/renderD128", os.path.join(fp.root, "10", "fd", "9"))
        text, hardware = checks.renderer_of(fs, 10, sysfs)
        assert hardware and "amdgpu" in text and "renderD128" in text and "libvulkan_radeon" in text and "/" not in text
        write(os.path.join(fp.root, "10"), "maps", "7f00-7f01 r-xp 0 0:0 0 /usr/lib/libvulkan_lvp.so\n")
        text, hardware = checks.renderer_of(fs, 10, sysfs)
        assert not hardware and "libvulkan_lvp" in text
        os.unlink(os.path.join(fp.root, "10", "fd", "9"))
        write(os.path.join(fp.root, "10"), "maps", "7f00-7f01 r-xp 0 0:0 0 /usr/lib/libgallium-25.so\n")
        text, hardware = checks.renderer_of(fs, 10, sysfs)
        assert not hardware and "no DRM render node" in text
        peaks = checks.kernel_peaks(fs, [10])
        assert peaks == {"helper:typst": {"vmhwm_kb": 250000, "vmpeak_kb": 6000000, "vmsize_max_kb": 1000000, "procs": 1}, "shale": {"vmhwm_kb": 700000, "vmpeak_kb": 3500000, "vmsize_max_kb": 3000000, "procs": 1}}


def fake_cgroup(tmp, limit_bytes, events="low 0\nhigh 0\nmax 3\noom 1\noom_kill 1\noom_group_kill 0\n", peak=3900000000):
    """/proc/<pid>/cgroup and a cgroup folder (the scope has the limit, the container's own folder below it has none)."""
    proc, root = os.path.join(tmp, "p"), os.path.join(tmp, "cg")
    os.makedirs(os.path.join(proc, "50"))
    scope = os.path.join(root, "user.slice", "libpod-abc.scope")
    os.makedirs(os.path.join(scope, "container"))
    write(os.path.join(proc, "50"), "cgroup", "0::/user.slice/libpod-abc.scope/container\n")
    write(scope, "memory.max", str(limit_bytes))
    write(os.path.join(scope, "container"), "memory.max", "max")
    for name, text in (("memory.events", events), ("memory.peak", str(peak)), ("memory.current", "3800000000"), ("memory.swap.current", "0")):
        write(scope, name, text)
    return proc, root, scope


# spec: DEV-217
@test
def the_cap_is_read_from_the_cgroup_that_has_the_limit_and_the_first_kill_is_kept_when_the_cgroup_is_gone():
    """CapWatch: the scope (the container's folder has no limit) is found by memory.max; the last good read stays when the folder is removed; oom_kill rising is the first kill; an unreadable cgroup is said"""
    import checks

    with Tmp() as tmp:
        proc, root, scope = fake_cgroup(tmp, 4096 * 1024 * 1024)
        w = checks.CapWatch(4096, 50, proc, root)
        assert w.dir == scope
        w.poll(10.0)
        r = w.record()
        assert w.first_kill == 10.0 and r["readable"] and r["oom_kill"] == 1 and r["memory_events"]["max"] == 3 and r["memory_peak_kb"] == 3900000000 // 1024 and r["swap_current_kb"] == 0
        shutil_rmtree(scope)
        w.poll(20.0)
        assert w.record()["last_read_s"] == 10.0 and w.first_kill == 10.0  # the container is gone: what was read stays
        no = checks.CapWatch(4096, 99, proc, root)
        assert no.dir is None and no.record()["readable"] is False and "could not be found" in no.record()["why"]
        proc2, root2, _ = fake_cgroup(os.path.join(tmp, "x") if os.makedirs(os.path.join(tmp, "x")) is None else tmp, 8192 * 1024 * 1024)
        assert checks.CapWatch(4096, 50, proc2, root2).dir is None  # a limit that is not the cap's


def shutil_rmtree(path):
    import shutil

    shutil.rmtree(path)


# spec: DEV-217, DEV-219
@test
def a_capped_record_is_valid_with_its_cap_block_and_a_kernel_only_record_without_a_sampled_value():
    """memdata: outcome capped needs the cap block and a reason; a kernel_only ok run needs kernel peaks and no sampled value; a record with a path in the cap block is refused"""
    import memdata
    from selftests import sample_record

    r = sample_record(point="G3", part="G", outcome="capped", reason="the memory cap of 4096 MB ended the run")
    assert any("cap block" in x for x in memdata.validate(r, words=[]))
    r["cap"] = {"limit_mb": 4096, "ended": [{"kind": "helper:matrix", "at_s": 812.4}], "shale_lived": True}
    assert memdata.validate(r, words=[]) == []
    r["cap"]["container_log_tail"] = ["killed at /var/tmp/x"]
    assert any("absolute path" in x for x in memdata.validate(r, words=[]))
    k = sample_record(point="H5", part="H")
    k.update({"kernel_only": True, "settled": None, "peak": None, "pss_ok": False})
    assert memdata.validate(k, words=[]) == []
    k["kernel_peaks"] = {}
    assert any("kernel-only" in x for x in memdata.validate(k, words=[]))


# ---------------------------------------------------------------- several accounts in one profile


def joint_copies(tmp, kinds):
    """The seeded copies of a joint run: every kind with the files its plan reads."""
    out = {}
    for k in kinds:
        c = seeded(k, tmp, **{"mail": {"in_window": 900, "counts": {"messages": 1000}}, "calendar": {"in_window": 100, "calendars": {"cal-01": 100}}, "matrix": {"counts": {"messages": 1000}},
                              "zammad": {"tickets_made_here": 0, "counts": {"tickets": 22}}, "forgejo": {"issues_per_repo": {"mem-repo-00": 50}, "counts": {"issues": 50}}, "mastodon": {"counts": {"posts": 100}}}[k])
        c["port"] = 19448
        out[k] = c
    write(os.path.join(out["zammad"]["dir"], ".work"), "tokens.env", "AGENT_TOKEN=agt-secret\n") if "zammad" in out else None
    if "mastodon" in out:
        d = out["mastodon"]["dir"]
        os.makedirs(os.path.join(d, "out", "fake-secrets"))
        write(os.path.join(d, "out"), "accounts.toml", '[[social_accounts]]\nid = "mastodon:anna@social.shale.test"\nhandle = "anna"\n')
        write(os.path.join(d, "out", "fake-secrets"), "12345", "masto-secret")
    for k in ("matrix", "mastodon"):
        if k in out:
            os.makedirs(os.path.join(out[k]["dir"], "certs"), exist_ok=True)
            write(os.path.join(out[k]["dir"], "certs"), "ca.crt", f"-----BEGIN CERTIFICATE-----\n{k}\n-----END CERTIFICATE-----\n")
    write(os.path.join(out["matrix"]["dir"], "certs"), "ca-bundle.crt", "-----BEGIN CERTIFICATE-----\nsystem\n-----END CERTIFICATE-----\n")
    return out


ALL6 = ["mail", "matrix", "mastodon", "calendar", "zammad", "forgejo"]


# spec: DEV-216
@test
def a_joint_plan_merges_the_settings_the_secrets_and_the_stacks_and_uses_one_ca_bundle_and_one_keyring():
    """plan_joint: one enabled_addons with the helpers of the accounts and the switched-on add-ons, every block once (the forge's sidebar too), all secrets, one SSL_CERT_FILE and no CA or keyring mount of a single stack, the per-kind
    expectations, Matrix required; append_cas adds a certificate once"""
    import tomllib

    with Tmp() as tmp:
        copies = joint_copies(tmp, ALL6)
        p = {"kinds": ALL6}
        pl = accounts.plan_joint(ALL6, copies, p, {"post_index_keep": 10000}, tmp, extra_addons=["xwiki", "dokuwiki", "typst", "latex"], root=tmp, token_of=lambda n: "fj-secret")
        cfg = tomllib.loads(pl["config"])
        assert cfg["enabled_addons"] == ["caldav", "dokuwiki", "forge", "latex", "matrix", "typst", "xwiki", "zammad"], cfg["enabled_addons"]
        assert [a["id"] for a in cfg["mail_accounts"]] == ["mem-mail"] and cfg["social_accounts"][0]["id"].startswith("mastodon:anna") and "sidebars" not in cfg and pl["repo"] == "shale/mem-repo-00"
        assert cfg["addons"]["forge"]["accounts"][0]["id"] == "mem-forge" and cfg["addons"]["zammad"]["accounts"][0]["id"] == "mem-zammad" and cfg["addons"]["caldav"]["accounts"][0]["id"] == "mem-cal"
        assert len(pl["secrets"]) == 4 and all(x in "\n".join(pl["secrets"]) for x in ("fj-secret", "agt-secret", "shale-test-pw")) and "agt-secret" not in pl["config"]
        assert [e for e in pl["env"] if e.startswith(("SSL_CERT_FILE", "FAKE_SECRET"))] == ["SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt"]
        assert not [m for m in pl["mounts"] if m[1] in ("/etc/ssl/certs/ca-certificates.crt", "/fake-secrets")] and pl["fake_secrets"] == os.path.join(copies["mastodon"]["dir"], "out", "fake-secrets")
        assert pl["stacks"] == ["mail", "matrix", "feeds", "caldav", "zammad", "forgejo"] and [a for a in pl["stack_args"] if a == "--stack-project"] == ["--stack-project"] * 6
        assert set(pl["parts"]) == set(ALL6) and pl["parts"]["forgejo"]["pages_of"] == syncwatch.FORGE_LIST and pl["workloads"]["mastodon"] == "scroll" and pl["feeds"][0]["feed"] == "home" and pl["views"] == []
        assert pl["address"] == "https://matrix.shale.test" and pl["ca_bundle"].endswith(os.path.join("certs", "ca-bundle.crt"))
        names = sorted(os.path.basename(os.path.dirname(os.path.dirname(f))) if f.endswith("ca.crt") and "certs" in f else os.path.basename(f) for f in pl["ca_files"])
        assert len(pl["ca_files"]) == 4 and any(f.endswith(os.path.join("mastodon", "certs", "ca.crt")) for f in pl["ca_files"])
        for f in pl["ca_files"]:
            os.makedirs(os.path.dirname(f), exist_ok=True)
            if not os.path.exists(f):
                write(os.path.dirname(f), os.path.basename(f), f"-----BEGIN CERTIFICATE-----\n{f}\n-----END CERTIFICATE-----\n")
        assert accounts.append_cas(pl["ca_bundle"], pl["ca_files"]) == 4 and accounts.append_cas(pl["ca_bundle"], pl["ca_files"]) == 0
        assert open(pl["ca_bundle"]).read().startswith("-----BEGIN CERTIFICATE-----\nsystem")
        del names
        try:
            accounts.plan_joint(["mail"], {"mail": copies["mail"]}, p, {"post_index_keep": 1}, tmp)
            raise AssertionError("no matrix")
        except ValueError as e:
            assert "needs the Matrix copy" in str(e)


# spec: DEV-216
@test
def the_joint_points_of_the_table_are_consistent_and_a_point_that_does_not_fit_the_machine_is_skipped_with_the_numbers():
    """points.toml: E2 (stage 1, 4 kinds, large, idle 35 minutes, 2 runs), F1-F3 (stage 2, 1 + 3 runs), G1-G8 (the caps 4 and 8 GB, the works), H1-H5; need_mem_mb is shale_mb plus the servers; needs.fits: F3 fits 32 GB by the estimates; a smaller machine skips it with the numbers; the order of copies saves seeding"""
    import needs

    cfg = memory.load_cfg()
    by = {p["id"]: p for p in cfg["point"]}
    e2 = by["E2"]
    assert (e2["stage"], e2["kinds"], e2["size"], e2["mode"], e2["idle_minutes"], e2["runs"], e2["first_runs"]) == (1, ["matrix", "calendar", "zammad", "forgejo"], "large", "idle", 35, 2, 2)
    for i, size, n in (("F1", "small", 1000), ("F2", "medium", 10000), ("F3", "large", 50000)):
        f = by[i]
        assert (f["stage"], f["size"], f["notes"], f["kinds"], f["first_runs"], f["restart_runs"], f["git"]) == (2, size, n, ALL6, 1, 3, True) and set(f["addons"]) >= {"xwiki", "dokuwiki", "typst", "latex"}
    caps = {i: (by[i]["cap_mb"], by[i]["work"], by[i]["size"]) for i in ("G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8")}
    assert caps == {"G1": (4096, "settled", "small"), "G2": (8192, "settled", "small"), "G3": (4096, "settled", "medium"), "G4": (8192, "settled", "medium"), "G5": (4096, "book", "medium"), "G6": (8192, "book", "medium"),
                    "G7": (4096, "first-sync", "medium"), "G8": (8192, "first-sync", "medium")}
    assert by["G5"]["book_pages"] == 500 and by["G5"]["engine"] == "latex" and by["G3"]["profile_from"] == "F2" and by["G1"]["profile_from"] == "F1" and "profile_from" not in by["G7"] and all(by[f"G{i}"]["again_if_capped"] for i in range(1, 9))
    assert (by["H1"]["cpus"], by["H1"]["kind"], by["H1"]["size"], by["H1"]["stage"], by["H1"]["runs"]) == (4, "matrix", "medium", 1, 3) and by["H2"]["cpus"] == by["H3"]["cpus"] == 4 and by["H2"]["book_pages"] == 500
    assert (by["H4"]["display"], by["H4"]["stage"], by["H4"]["runs"]) == ("kwin", 2, 3) and (by["H5"]["kernel_only"], by["H5"]["hold_s"], by["H5"]["runs"]) == (True, 150, 3)
    for p in cfg["point"]:
        if needs.is_joint(p):
            assert p["need_mem_mb"] == p["shale_mb"] + needs.servers_mb(cfg, p) and p["seed_minutes"] == sum(p["seed_by_kind"].values()), p["id"]
    total = 32625664 // 1024
    assert needs.fits(cfg, by["F1"], total) == (True, "") and needs.fits(cfg, by["F2"], total)[0] and needs.fits(cfg, by["E2"], total)[0]
    assert needs.fits(cfg, by["F3"], total)[0] and by["F3"]["shale_mb"] == 10000 and by["F3"]["need_mem_mb"] == 21500
    ok, why = needs.fits(cfg, by["F3"], 20000)
    assert not ok and "21500" in why and "does not fit" in why and "20000" in why
    # the order of the table saves seeding: H1 stands on C2-medium's Matrix copy, C2-large on E2's, the G rows on F's
    order = [p for p in cfg["point"] if p["stage"] == 1 and p["id"] != "D14"]
    ids = [p["id"] for p in order]
    assert ids.index("C2-medium") + 1 == ids.index("H1") and ids.index("H1") + 1 == ids.index("E2") and ids.index("E2") + 1 == ids.index("C2-large")
    assert needs.seed_total([by["C2-medium"], by["H1"]]) == needs.seed_total([by["C2-medium"]]) and needs.seed_total([by["E2"], by["C2-large"]]) == 98
    assert needs.seed_total([by["F2"], by["G3"], by["G4"], by["G5"]]) == 26 and needs.seed_total([by["G3"], by["F2"]]) == 26
    assert [p["id"] for p in cfg["point"] if p["part"] == "G"] == [f"G{i}" for i in (1, 2, 3, 4, 5, 6, 7, 8)] and [p["id"] for p in cfg["point"] if p["stage"] == 2 and p["part"] in "FG"][:4] == ["F1", "G1", "G2", "F2"]


# spec: DEV-216
@test
def copies_of_the_next_point_are_kept_and_the_copies_of_a_joint_point_stand_side_by_side():
    """stacks: ensure_many makes every kind of a joint point without taking the others away; release_except keeps what is named; a copy of the same kind and another size is taken away"""
    import runenv
    import stacks as st
    from selftests_acct import FakeEngine

    with Tmp() as tmp:
        eng = FakeEngine()
        root = os.path.join(tmp, "checkout")
        os.makedirs(os.path.join(tmp, "runs"))
        pool = st.Stacks(root, runenv.RunFolders(os.path.join(tmp, "runs"), home="/nonexistent-home"), runner=eng)
        pool.check = lambda kind, size: None
        pool.up_steps = lambda copy, now, extra, limit: {"complete": True, "counts": {}}
        pool.release = lambda copy: pool.copies.pop(copy["key"], None) and eng.cmds.append((["release", copy["kind"], copy["size"]], {}))
        got = pool.ensure_many([("mail", "small", ()), ("calendar", "small", ())], "2026-12-01", {"mail": 10, "calendar": 10})
        assert set(got) == {"mail", "calendar"} and len(pool.copies) == 2
        pool.release_except({("mail", "small", ())})
        assert list(pool.copies) == [("mail", "small", ())]
        pool.ensure("mail", "medium", "2026-12-01", 10)
        assert list(pool.copies) == [("mail", "medium", ())], "a copy of the same kind and another size does not stand beside it"
        assert [c[0] for c in eng.cmds if c[0][0] == "release"] == [["release", "calendar", "small"], ["release", "mail", "small"]]


class FakeWatch:
    """What `sync_all` asks of a Watch: its state from a script, the arming of the wait for the proof, the fraction reached."""

    def __init__(self, expect, states):
        self.kind_expect, self.states, self.armed, self.count, self.stuck_s = expect, list(states), None, 0, 1200

    def state(self):
        return self.states.pop(0) if len(self.states) > 1 else self.states[0]

    def arm(self, t):
        self.armed = t

    def reached(self):
        return 0.5


# spec: DEV-216
@test
def the_window_shows_one_tab_at_a_time_so_the_feed_is_scrolled_first_then_the_forge_list_and_each_kind_is_done_by_its_own_sign():
    """sync_all: the feed is scrolled until the mastodon count is done, then the Issues row is clicked (the forge watch starts waiting for its proof then) and scrolled until no new page; every kind's done time is in the record; stuck or nothing names the kind; the stop time gives the fractions"""
    import jointrun
    import runone

    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.plan = {"parts": {"mastodon": {"sign": "posts-index", "count": 100}, "mail": {"sign": "mail-index", "count": 9}, "forgejo": {"sign": "server-log", "count": 50}}, "feeds": []}
        env.win, env.forge_place, env.t_sync0 = Win(), PLACES, 0.0
        env.sampler = FakeSampler(lambda: None)
        env.expect = env.plan["parts"]["mastodon"]
        mastodon_done, pages_asked = [False], [[]]
        calls = {"n": 0}

        def observe(e, w, expect, kind, since, tag=""):
            calls["n"] += 1
            if kind == "mastodon" and len(e.win.sent) >= 3:
                mastodon_done[0] = True
            if kind == "forgejo":
                pages_asked[0] = [1, 2, 3, 4] if len(e.win.sent) >= 6 else [1, 2] if len(e.win.sent) >= 5 else []
            return (None if kind == "forgejo" else calls["n"]), (pages_asked[0] if kind == "forgejo" else [])

        class W(FakeWatch):
            def state(self):
                kind = self.kind_expect["sign"]
                if kind == "posts-index":
                    return "done" if mastodon_done[0] else "going"
                if kind == "server-log":
                    return "done" if self.armed is not None and pages_asked[0] else "going"
                return "done"

        watches = {"mail": W(env.plan["parts"]["mail"], ["done"]), "mastodon": W(env.plan["parts"]["mastodon"], []), "forgejo": W(env.plan["parts"]["forgejo"], [])}
        real = acctrun.observe
        acctrun.observe = observe
        try:
            jointrun.sync_all(env, watches, env.forge_place, 1.0)
        finally:
            acctrun.observe = real
        a = env.acct
        click = [i for i, x in enumerate(env.win.sent) if x[0] == "1000 C 22 640"]
        assert len(click) == 1 and 0 <= watches["forgejo"].armed < float("inf") and watches["mail"].armed is None
        assert all(w == forgeview.feed_lines(a) for w in env.win.sent[: click[0]]), "the feed is scrolled with its pointer before the click"
        after = [x for x in env.win.sent[click[0] + 1 :] if len(x) == 2]
        assert after and all(w == [f"0 M {a['forge_pointer']}", f"200 W d {a['feed_wheel_clicks']}"] for w in after)
        d = env.rec["durations"]
        assert {"done_at_mail", "done_at_mastodon", "done_at_forgejo"} <= set(d) and d["done_at_mail"] <= d["done_at_mastodon"] <= d["done_at_forgejo"]
        # a kind that is stuck or that the server never showed is named; the stop time gives what was reached
        for state, word in (("stuck", "nothing was added"), ("nothing", "none of the requests")):
            acctrun2, env2 = acct_env(os.path.join(tmp, state)) if os.makedirs(os.path.join(tmp, state)) is None else (None, None)
            env2.plan, env2.win, env2.t_sync0, env2.sampler, env2.forge_place = {"parts": {"mail": {"sign": "mail-index", "count": 9}}, "feeds": []}, Win(), 0.0, FakeSampler(lambda: None), None
            acctrun2.observe = lambda e, w, expect, kind, since, tag="": (None, [])
            try:
                jointrun.sync_all(env2, {"mail": FakeWatch({"sign": "mail-index", "count": 9}, [state])}, None, 1.0)
                raise AssertionError(state)
            except RuntimeError as e:
                assert "mail: " in str(e) and word in str(e), str(e)
            finally:
                acctrun2.observe = real
        acctrun3, env3 = acct_env(os.path.join(tmp, "late")) if os.makedirs(os.path.join(tmp, "late")) is None else (None, None)
        env3.cfg["run"]["stop_s"] = -1
        env3.plan, env3.win, env3.t_sync0, env3.sampler = {"parts": {"mail": {"sign": "mail-index", "count": 9}}, "feeds": []}, Win(), 0.0, FakeSampler(lambda: None)
        acctrun3.observe = lambda e, w, expect, kind, since, tag="": (1, [])
        try:
            jointrun.sync_all(env3, {"mail": FakeWatch({"sign": "mail-index", "count": 9}, ["going"])}, None, 1.0)
            raise AssertionError("longer")
        except runone.LongerThan:
            assert env3.rec["durations"]["reached_pct_mail"] == 50.0
            assert env3.rec["durations"]["not_done"] == "mail" and env3.rec["durations"]["view_stage"] == "end", "a run that is too long says what it waited for"
        finally:
            acctrun3.observe = real


# spec: DEV-216
@test
def a_restart_waits_for_the_stores_and_the_log_and_not_for_matrix_and_the_wait_for_the_proof_counts_from_the_arming():
    """watches_for: a restart takes restart_min_fraction of every count and has no Matrix watch; a fresh run watches every kind; Watch.arm moves the start of the wait for the proof"""
    import jointrun

    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.plan = {"parts": {"mail": {"sign": "mail-index", "count": 1000}, "matrix": {"sign": "quiet", "count": 5}, "forgejo": {"sign": "server-log", "count": 50, "patterns": ["x"]}}}
        fresh, again = jointrun.watches_for(env, False), jointrun.watches_for(env, True)
        assert set(fresh) == {"mail", "matrix", "forgejo"} and set(again) == {"mail", "forgejo"} and fresh["mail"].kind_expect["count"] == 1000 and again["mail"].kind_expect["count"] == 980
    w = syncwatch.Watch({"sign": "server-log", "count": 0}, 300, 0.1, proof_wait_s=300)
    for t in (0, 200, 400):
        w.feed(t, 0, 0)
    assert w.state() == "nothing"
    w2 = syncwatch.Watch({"sign": "server-log", "count": 0}, 300, 0.1, proof_wait_s=300)
    w2.arm(350)
    for t in (0, 200, 400):
        w2.feed(t, 0, 0)
    assert w2.state() == "going"
    # a joint run opens the forge list after the feed: however long the feed is scrolled, the forge is not missing before the click, and `proof_wait_s` after it it is
    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.win, env.sampler, env.expect = Win(), FakeSampler(lambda: None), {"count": 1000}
        forge = syncwatch.Watch({"sign": "server-log", "count": 0}, 300, 0.1, proof_wait_s=300)
        views = jointrun.Views(env, PLACES, {"mastodon": None, "forgejo": forge})
        for i in range(40):
            forge.feed(i * 10.0, 0, 0)
            views.round({"mastodon": i}, {}, {})
            assert forge.state() == "going", f"the forge list was not opened yet, {i * 10} s"
        env.sampler.run_time = lambda: 400.0
        views.round({"mastodon": 1000}, {}, {"mastodon": 400.0})
        forge.feed(690.0, 0, 0)
        assert views.stage == "forge" and forge.state() == "going"
        forge.feed(700.0, 0, 0)
        assert forge.state() == "nothing"


class FakeFence:
    def __init__(self, rc=None, log=None):
        self.proc, self.log_path, self.name = Proc(rc), log, "shale-ui-run-mem-x"


class FakeCap:
    def __init__(self, first_kill=None, record=None):
        self.first_kill, self._record = first_kill, record or {"readable": True, "oom_kill": 1}
        self.polled = []

    def poll(self, t):
        self.polled.append(t)

    def record(self):
        return self._record


# spec: DEV-217
@test
def a_process_that_the_cap_ended_is_a_result_with_the_cgroups_words_and_a_container_that_is_gone_is_a_failure_without_a_cap():
    """on_tick: the cap's first kill ends the run after cap_after_s, a container that is gone ends a capped run as a result and an uncapped one as a failure; cap_result: outcome capped, the reason names what ended and whether Shale lived on, the cap block validates"""
    import jointrun
    import memdata
    import runone
    from selftests import sample_record

    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.sampler = FakeSampler(lambda: None)
        env.sampler.t = 100.0
        env.sampler.ended_since = lambda t0: [("helper:matrix", 95.0), ("program:git", 96.0)]
        env.sampler.root_alive = lambda: True
        env.sampler.run_time = lambda: 100.0
        env.p = {**env.p, "cap_mb": 4096, "id": "G3"}
        env.fence, env.cap, env.cap_t0 = FakeFence(None, os.path.join(tmp, "log")), FakeCap(None), 0.0
        write(tmp, "log", "a\nkilled /var/tmp/x\nthe last line\n")
        jointrun.on_tick(env)  # nothing happened
        assert env.cap.polled == [100.0]
        env.cap.first_kill = 95.0
        jointrun.on_tick(env)  # 5 s after the first kill: the run goes on to see whether Shale lives
        env.cap.first_kill = 100.0 - env.acct["cap_after_s"]
        try:
            jointrun.on_tick(env)
            raise AssertionError("ended")
        except runone.CapEnded as e:
            assert "after the first process was ended by the cap" in e.why
            env.rec = sample_record(point="G3", part="G", outcome="failed", reason="x")
            env.win = None
            jointrun.cap_result(env, e)
        r = env.rec
        assert r["outcome"] == "capped" and "4096 MB" in r["reason"] and "helper:matrix at 95.0 s" in r["reason"] and "Shale lived on" in r["reason"] and r["cap"]["shale_lived"] is True and r["cap"]["limit_mb"] == 4096
        assert r["cap"]["container_log_tail"][-1] == "the last line" and "<path>" in r["cap"]["container_log_tail"][-2] and "memory plus swap" in r["cap"]["swap"]
        r.update({"settled": None, "peak": None, "pss_ok": False})
        assert memdata.validate(r, words=[]) == [], memdata.validate(r, words=[])
        env.fence, env.cap = FakeFence(137), FakeCap(None)  # the container is gone
        try:
            jointrun.on_tick(env)
            raise AssertionError("gone")
        except runone.CapEnded as e:
            assert e.why == "the container ended"
        env.cap = None  # no cap: an unexpected end is a failure with the exit code
        try:
            jointrun.on_tick(env)
            raise AssertionError("gone")
        except RuntimeError as e:
            assert "exit code 137" in str(e)


# spec: DEV-217
@test
def the_options_of_the_sampled_start_carry_the_cap_the_git_remote_and_a_tex_tree_that_is_in_a_folder_of_its_own():
    """run_options: --memory in MB, the remote repository mounted at its own path; tex_options: a self-contained TeX Live is mounted read-only at the same path and put on PATH, a TeX in /usr or none is a skipped point with the reason"""
    import jointrun

    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        env.p = {**env.p, "cap_mb": 8192, "git": True, "work": "settled"}
        env.dir = os.path.join(tmp, "run")
        assert jointrun.run_options(env) == ["--memory", "8192m", "--mount", f"{env.dir}/remote.git:{env.dir}/remote.git"]
        tex = os.path.join(tmp, "texlive", "2025")
        os.makedirs(os.path.join(tex, "bin", "x86_64-linux"))
        os.makedirs(os.path.join(tex, "texmf-dist"))
        write(os.path.join(tex, "bin", "x86_64-linux"), "lualatex", "#!/bin/sh\n")
        os.chmod(os.path.join(tex, "bin", "x86_64-linux", "lualatex"), 0o755)
        env.spec["tools"] = {"lualatex": os.path.join(tex, "bin", "x86_64-linux")}
        root = os.path.realpath(tex)
        lib, jointrun.LIBCRYPT = jointrun.LIBCRYPT, os.path.join(tmp, "none")  # not the machine's own
        assert jointrun.tex_options(env) == ["--mount", f"{root}:{root}:ro", "--env", f"PATH={os.path.join(root, 'bin', 'x86_64-linux')}:/usr/local/bin:/usr/bin:/bin"]
        env.acct["tex_refused_roots"] = [root]
        try:
            jointrun.tex_options(env)
            raise AssertionError("refused")
        except drivers.Skipped as e:
            assert "not a TeX Live in a folder of its own" in str(e)
        env.acct["tex_refused_roots"] = []
        env.spec["tools"] = {}
        real = drivers.find_tool
        drivers.find_tool = lambda n, t, search_path=None: None
        try:
            jointrun.tex_options(env)
            raise AssertionError("none")
        except drivers.Skipped as e:
            assert "lualatex was not found" in str(e)
        finally:
            drivers.find_tool = real
        env.p = {**env.p, "work": "book"}
        env.spec["tools"] = {"lualatex": os.path.join(tex, "bin", "x86_64-linux")}
        assert jointrun.run_options(env)[-4:-2] == ["--mount", f"{root}:{root}:ro"]
        jointrun.LIBCRYPT = lib


def bare_sampler(members, t_first=1000.0, t_last=1000.0 + 4000.0):
    """A Sampler that holds only members (no /proc): what `cpu_since`, `ended_since` and `root_alive` read."""
    import threading

    import memsample

    s = object.__new__(memsample.Sampler)
    s.members, s.lock, s.t_first, s.t_last, s.p, s.roots = members, threading.Lock(), t_first, t_last, {"cpu_windows_min": [15, 30]}, [("root", 1)]
    return s


# spec: DEV-216
@test
def the_processor_time_of_a_stretch_is_counted_from_its_start_and_who_ended_and_whether_the_root_lives_is_known():
    """cpu_since: the busy time before the stretch is taken off, a window longer than the stretch gives the total and not filled; ended_since lists the kinds that ended after a time; root_alive follows the first root"""
    import memsample

    m = memsample.Member(("root", 1), "helper:matrix", 1000.0)
    # busy for the first 1000 s (1 s of processor time a second), then 0.02 s a second until 4000 s
    m.cpu = [(1000.0, 0.0), (2000.0, 1000.0)] + [(2000.0 + 100 * i, 1000.0 + 2.0 * i) for i in range(1, 21)]
    s = bare_sampler({("root", 1): m})
    whole = s.cpu_since(0.0)["helper:matrix"]
    idle = s.cpu_since(1500.0)["helper:matrix"]
    assert whole["max_15min_s"] > 800.0 and idle["max_15min_s"] < 25.0 and idle["window_15min_filled"] is True and idle["total_s"] < 600.0
    shorter = s.cpu_since(3500.0)["helper:matrix"]
    assert shorter["window_15min_filled"] is False and shorter["total_s"] == shorter["max_15min_s"]
    assert s.root_alive() is True
    m.ended, m.last = True, 3000.0
    other = memsample.Member(("x", 2), "program:git", 1000.0)
    other.ended, other.last = True, 1500.0
    s.members[("x", 2)] = other
    assert s.root_alive() is False and s.ended_since(2000.0) == [("helper:matrix", 2000.0)] and [k for k, _ in s.ended_since(0.0)] == ["program:git", "helper:matrix"]


# spec: DEV-217
@test
def a_capped_point_is_made_again_only_when_the_first_run_was_capped_and_a_point_that_does_not_fit_is_skipped_and_the_profile_of_f_is_kept_for_g():
    """Stage.one_joint: skipped with the numbers when it does not fit; run 2 of a capped point only after a capped run 1; profile_of: the kept profile of F, or F's first sync made and not recorded, or a reason; end_row keeps F's profile and the next point's copies"""
    import needs
    from selftests_acct import FakeEngine, stage_with

    with Tmp() as tmp:
        st, cfg, folders, pts = stage_with(tmp, FakeEngine(), "F3,G1,F1")
        by = {p["id"]: p for p in pts}
        stub = lambda p, n: memory.runone.skeleton(memory.make_spec(st.a, cfg, p, n, "", "", {"version": "0.9.0", "commit": "abc", "profile": "release"}))  # noqa: E731
        build = {"version": "0.9.0", "commit": "abc", "profile": "release"}
        real_mi = memory.memdata.machine_info
        memory.memdata.machine_info = lambda *a, **k: {"memory_kb": 16 * 1024 * 1024}
        try:
            rec, _ = st.one_joint(folders, by["F3"], 1, {}, build, stub(by["F3"], 1))
        finally:
            memory.memdata.machine_info = real_mi
        assert rec["outcome"] == "skipped" and "does not fit" in rec["reason"] and "21500" in rec["reason"] and "<path>" not in rec["reason"]
        st.outcomes[("G1", 1)] = "ok"
        rec, _ = st.one_joint(folders, by["G1"], 2, {}, build, stub(by["G1"], 2))
        assert rec["outcome"] == "skipped" and "not ended by the cap" in rec["reason"]
        # the profile of F1: kept by the stage (no run is made), or made by a first sync that is not recorded, or a reason
        keep = st.keeps.setdefault("F1", folders.make())
        os.makedirs(os.path.join(keep, "profile"))
        got, why = st.profile_of(folders, by["G1"], "", build, {})
        assert why is None and got == {"dir": keep, "save": False, "cut_off": False}
        import shutil

        shutil.rmtree(os.path.join(keep, "profile"))
        made = []

        def fake_one_record(a, c, f, p, n, vault, b, extra=None):
            made.append((p["id"], n, extra["keep"]))
            if extra["keep"]["save"]:
                os.makedirs(os.path.join(extra["keep"]["dir"], "profile"))
            return {"outcome": "ok", "reason": ""}, None

        real_one, real_seed = memory.one_record, memory.seed_vault
        memory.one_record, memory.seed_vault = fake_one_record, lambda *a, **k: "/vault-src"
        try:
            got, why = st.profile_of(folders, by["G1"], "", build, {"mail": 1})
            assert why is None and made == [("F1", 1, {"dir": keep, "save": True})] and got["dir"] == keep
            shutil.rmtree(os.path.join(keep, "profile"))
            memory.one_record = lambda *a, **k: ({"outcome": "failed", "reason": "no mail"}, None)
            got, why = st.profile_of(folders, by["G1"], "", build, {})
            assert got == {} and "could not be made (failed: no mail)" in why
        finally:
            memory.one_record, memory.seed_vault = real_one, real_seed
        # F1 and G1 stand on the same copies and G1 restarts from F1's profile: F1's row end keeps both, G1's row end (no later user) takes the profile away
        os.makedirs(os.path.join(keep, "profile"))
        st.pool.release_except = lambda keys: made.append(("release_except", sorted(keys)))
        made.clear()
        st.end_row(folders, by["F1"], [by["G1"]])
        assert os.path.isdir(keep) and made == [("release_except", sorted(needs.copy_keys(by["G1"])))]
        st.end_row(folders, by["G1"], [])
        assert not os.path.exists(keep) and made[-1] == ("release_except", [])


@test
def the_dry_run_makes_one_run_of_every_joint_point_with_tiny_accounts_and_shortened_waits_and_a_capped_run_is_no_failure():
    """apply_dry: F one first sync and one restart, E2 and G one run, tiny sizes, idle_minutes and cap_after_s from [dry_run]; the dry summary names a capped run as a result"""
    import io
    import contextlib

    import memdata
    from selftests import sample_record

    cfg = memory.load_cfg()
    dry, small = memory.apply_dry(cfg, memory.select(cfg, None, None))
    by = {p["id"]: p for p in small}
    assert (by["F1"]["runs"], by["F1"]["first_runs"], by["F1"]["restart_runs"], by["F1"]["size"]) == (2, 1, 1, "tiny")
    assert (by["E2"]["runs"], by["E2"]["first_runs"], by["E2"]["idle_minutes"]) == (1, 1, 1) and (by["G3"]["runs"], by["G3"]["first_runs"], by["G3"]["restart_runs"]) == (1, 0, 1) and (by["G7"]["runs"], by["G7"]["first_runs"]) == (1, 1)
    assert dry["accounts"]["cap_after_s"] == 20 and cfg["accounts"]["cap_after_s"] == 60 and by["H1"]["size"] == "tiny" and by["H5"]["hold_s"] == 150
    with Tmp() as tmp:
        path = os.path.join(tmp, "d.jsonl")
        r = sample_record(point="G1", part="G", outcome="capped", reason="the cap ended it")
        r["cap"] = {"limit_mb": 4096}
        memdata.append(path, r)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = memory.print_dry_summary(path)
        assert code == 0 and out.getvalue().startswith("capped ")


# spec: DEV-218, DEV-219
@test
def the_cores_the_card_and_the_kernel_only_run_are_checked_by_the_run_itself():
    """acctrun.launch asks for the cpuset of 4 cores and pinned_tick fails a run whose process has another list; runone: the renderer check fails a software window and gives the text of a card, the export is wrapped in taskset, the kernel-only run has no sampled value"""
    import checks
    import runone
    from selftests import FakeProc

    with Tmp() as tmp:
        acctrun, env = acct_env(tmp)
        fp = FakeProc(os.path.join(tmp, "proc"))
        os.makedirs(fp.root)
        fp.add(10, 1, "shale", "shale", kids=(11,))
        fp.add(11, 10, "helper", "shale-source-matrix")
        for pid, lst in ((10, "0,2,4,6"), (11, "0,2,4,6")):
            write(os.path.join(fp.root, str(pid)), "status", f"Name:\tx\nVmHWM:\t5 kB\nCpus_allowed_list:\t{lst}\n")
        env.fs, env.root_pid, env.cores = __import__("memsample").ProcFS(fp.root), 10, "0,2,4,6"
        acctrun.pinned_tick(env)
        write(os.path.join(fp.root, "11"), "status", "Name:\tx\nCpus_allowed_list:\t0-27\n")
        try:
            acctrun.pinned_tick(env)
            raise AssertionError("not pinned")
        except RuntimeError as e:
            assert "do not run on exactly the cores 0,2,4,6" in str(e)
        # the cpuset option of every start of an H1 run
        env.p = {**env.p, "cpus": 4}
        env.cores = None
        real = checks.pick_cores
        checks.pick_cores = lambda n, root=checks.SYS_CPU: "1,3,5,7"
        launched = []
        try:
            env.plan = {"cli": None, "stacks": [], "stack_args": [], "mounts": [], "env": [], "secrets": [], "config": ""}
            env.fence = None

            class F:
                def __init__(self, *a, **k):
                    self.proc = Proc(None)

                def start(self, options, args, e, log):
                    launched.append(options)
                    raise RuntimeError("stop after the options")

            real_fence = acctrun.fence.Fence
            acctrun.fence.Fence = F
            env.vault, env.out, env.shale = tmp, tmp, os.path.join(tmp, "bin", "shale")
            os.makedirs(os.path.join(tmp, "bin"))
            try:
                acctrun.launch(env, False, ["--vault", "/vault"], sampled=False)
            except RuntimeError as e:
                assert "stop after the options" in str(e)
            finally:
                acctrun.fence.Fence = real_fence
        finally:
            checks.pick_cores = real
        assert launched and launched[0][-2:] == ["--cpuset-cpus", "1,3,5,7"]
        # H4: the card is read from the process; software drawing fails the run
        real_r = checks.renderer_of
        env.fs = None
        checks.renderer_of = lambda fs, pid: ("software drawing: no DRM render node is held open", False)
        try:
            runone.check_renderer(env, 10)
            raise AssertionError("software")
        except RuntimeError as e:
            assert "does not draw on the graphics card" in str(e) and "no DRM render node" in str(e)
        checks.renderer_of = lambda fs, pid: ("graphics card (amdgpu), node renderD128, libraries: libvulkan_radeon", True)
        try:
            assert runone.check_renderer(env, 10).startswith("graphics card (amdgpu)")
        finally:
            checks.renderer_of = real_r
        # H5: no sampler, the kernel's peaks once
        e5 = runone.Env({"point": {**env.p, "kernel_only": True, "hold_s": 0, "driver": "settle"}, "cfg": env.cfg, "run_dir": tmp})
        e5.fs, e5.proc, e5.rec = __import__("memsample").ProcFS(fp.root), type("P", (), {"pid": 10})(), {"durations": {}}
        write(os.path.join(fp.root, "11"), "status", "Name:\tx\nVmHWM:\t5 kB\nCpus_allowed_list:\t0,2,4,6\n")
        real_cs, real_p = runone.check_start, runone.pause
        runone.check_start, runone.pause = lambda e: None, lambda e, s: None
        try:
            runone.read_kernel_only(e5)
        finally:
            runone.check_start, runone.pause = real_cs, real_p
        r = e5.rec
        assert r["outcome"] == "ok" and r["kernel_only"] is True and r["settled"] is None and r["peak"] is None and "shale" in r["kernel_peaks"] and r["roles"]["shale"] == "Shale"


def joint_env(tmp, point_id, run_no=1, keep=None):
    """An AEnv of a joint point of the table with seeded copies, a vault source with one note and a kept profile when asked."""
    import acctrun

    cfg = memory.load_cfg()
    p = next(q for q in cfg["point"] if q["id"] == point_id)
    src = os.path.join(tmp, "src")
    os.makedirs(src)
    write(src, "Note.md", "\n".join(["line"] * 20))
    __import__("subprocess").run(["git", "init", "-q", src], check=True, env={**drivers.GIT_ENV, "HOME": tmp})  # a vault of a git point is a repository
    spec = {"point": p, "run_no": run_no, "cfg": cfg, "run_dir": os.path.join(tmp, "run"), "podman": "podman", "token": "rabc", "ui_env": "/x/ui-env.sh", "build": {"version": "0.9.0", "commit": "abc", "profile": "release"},
            "binary": os.path.join(tmp, "shale"), "addons": None, "tools": {}, "vault_src": src, "series_dir": None, "copies": joint_copies(os.path.join(tmp, "copies"), p["kinds"]), "keep": keep or {}}
    os.makedirs(os.path.join(tmp, "run"))
    env = acctrun.AEnv(spec)
    env.rec = {"disturbances": [], "durations": {}}
    return acctrun, env


# spec: DEV-216
@test
def a_joint_run_folder_has_the_accounts_the_feed_tab_the_merged_keyring_the_bundle_and_a_git_remote_that_is_trusted_as_the_vault_in_the_container():
    """prepare: a first run starts from an empty profile with the merged keyring and the state file of the feed tab; the CA bundle has every CA; the git remote and its trust (path /vault); a restart copies the kept profile and vault, the book's run lays its book over the kept vault"""
    import json as js

    with Tmp() as tmp:
        acctrun, env = joint_env(tmp, "F1")
        import jointrun

        jointrun.acctrun.install_tools = lambda e: None
        for k in ("calendar", "forgejo", "mail"):  # the certificates the bundle gets (the checkout's own for these)
            ca = accounts.ca_file_of(k, env.copies[k], drivers.ROOT)
            assert ca and ca.startswith(drivers.ROOT)
        real_ca = accounts.ca_file_of
        accounts.ca_file_of = lambda kind, copy, root: os.path.join(tmp, f"{kind}-ca.crt") if kind in ("mail", "calendar", "forgejo") else real_ca(kind, copy, root)
        for k in ("mail", "calendar", "forgejo"):
            write(tmp, f"{k}-ca.crt", f"-----BEGIN CERTIFICATE-----\n{k}\n-----END CERTIFICATE-----\n")
        real_token, accounts.forgejo_token = accounts.forgejo_token, lambda port, **k: "fj-token"
        try:
            jointrun.prepare(env)
        finally:
            accounts.ca_file_of, accounts.forgejo_token = real_ca, real_token
        st = js.load(open(os.path.join(env.vault, ".shale", "state.json")))
        assert [t for t in st["tabs"] if "feed" in t] and st["panes"][0]["active"] == 1 and not [t for t in st["tabs"] if t.get("view")]
        assert os.stat(env.profile).st_mode & 0o777 == 0o700 and open(os.path.join(env.profile, "data", "fake-secrets", "12345")).read() == "masto-secret"
        bundle = open(env.plan["ca_bundle"]).read()
        assert all(f"\n{k}\n" in bundle for k in ("mastodon", "mail", "calendar", "forgejo")) and bundle.startswith("-----BEGIN CERTIFICATE-----\nsystem")
        assert os.path.isdir(os.path.join(env.dir, "remote.git"))
        trust = os.path.join(env.profile, "data", "shale", "git-trust")
        assert len(os.listdir(trust)) == 1 and js.load(open(os.path.join(trust, os.listdir(trust)[0])))["path"] == "/vault"
        assert env.expect == env.plan["parts"]["mastodon"] and env.first_run is True
        # a restart: the kept profile and vault (G settled), the book of the point's vault laid over it (G5), a new remote for the kept repository
        keep = os.path.join(tmp, "keep")
        os.makedirs(os.path.join(keep, "profile", "data"))
        write(os.path.join(keep, "profile", "data"), "marker", "kept")
        os.makedirs(os.path.join(keep, "profile", "config", "shale"))
        write(os.path.join(keep, "profile", "config", "shale"), "config.toml", "")
        os.makedirs(os.path.join(keep, "vault"))
        write(os.path.join(keep, "vault"), "Kept.md", "\n".join(["x"] * 20))
        __import__("subprocess").run(["git", "init", "-q", os.path.join(keep, "vault")], check=True, env={**drivers.GIT_ENV, "HOME": tmp})
        for pid, expect_note in (("G1", "Kept.md"), ("G5", "Buch-Einzelnote.md")):
            with Tmp() as t2:
                acctrun2, env2 = joint_env(t2, pid, 1, {"dir": keep, "save": False})
                accounts.forgejo_token = lambda port, **k: "fj-token"
                accounts.ca_file_of = lambda kind, copy, root: None if kind != "mastodon" else real_ca(kind, copy, root)
                write(env2.spec["vault_src"], "Buch-Einzelnote.md", "book\n")
                try:
                    jointrun.prepare(env2)
                finally:
                    accounts.ca_file_of, accounts.forgejo_token = real_ca, real_token
                assert env2.first_run is False and os.path.exists(os.path.join(env2.vault, expect_note)) and os.path.exists(os.path.join(env2.vault, "Kept.md")) and open(os.path.join(env2.profile, "data", "marker")).read() == "kept"
                assert not os.path.exists(os.path.join(env2.profile, "data", "fake-secrets"))


# spec: DEV-216
@test
def the_joint_work_signs_in_first_finds_the_click_then_starts_sampled_and_ends_by_its_mode():
    """jointrun.work: a first run signs Matrix in (unsampled), finds the Issues row, starts the sampled window and syncs; a restart does neither of the first; E2 waits idle after the sync; the book is exported only by G5 and G6; a cap that was not reached is in the record"""
    import jointrun
    import runone

    steps = []
    saved = {n: getattr(jointrun, n) for n in ("prepare", "sync_phase", "idle", "run_book", "start_cap")} | {"cli_signin": jointrun.acctrun.cli_signin, "launch": jointrun.acctrun.launch, "locate": jointrun.forgeview.locate, "settle": runone.settle}
    jointrun.prepare = lambda e: steps.append("prepare")
    jointrun.acctrun.cli_signin = lambda e: steps.append("signin")
    jointrun.forgeview.locate = lambda e, first, launch, extra: steps.append(f"locate first={first}") or PLACES
    jointrun.acctrun.launch = lambda e, first, args, sampled=True, extra=(): steps.append(f"launch first={first} extra={list(extra)}")
    jointrun.start_cap = lambda e: steps.append("start_cap")
    jointrun.sync_phase = lambda e, restart, names: steps.append(f"sync restart={restart} {names[0]}") or 7.0
    jointrun.idle = lambda e, t: steps.append("idle")
    jointrun.run_book = lambda e: steps.append("book")
    runone.settle = lambda e, since=None: {"state": "settled", "values": None}
    jointrun.run_options = lambda e: []
    try:
        for pid, run_no, keep, want in (("F1", 1, {}, ["prepare", "signin", "locate first=False", "launch first=False extra=[]", "start_cap", "sync restart=False first-sync"]),
                                         ("F1", 2, {"dir": "k"}, ["prepare", "locate first=False", "launch first=False extra=[]", "start_cap", "sync restart=True restart"]),
                                         ("E2", 1, {}, ["prepare", "signin", "locate first=False", "launch first=False extra=[]", "start_cap", "sync restart=False first-sync", "idle"]),
                                         ("G7", 1, {}, ["prepare", "signin", "locate first=False", "launch first=False extra=[]", "start_cap", "sync restart=False first-sync"]),
                                         ("G5", 1, {"dir": "k"}, ["prepare", "locate first=False", "launch first=False extra=[]", "start_cap", "sync restart=True restart", "book"])):
            with Tmp() as tmp:
                acctrun, env = joint_env(tmp, pid, run_no, keep)
                env.sampler = FakeSampler(lambda: None)
                env.sampler.root_alive = lambda: True
                env.sampler.rows_since = lambda t=None: [{"t": 1.0, "total": 5, "kinds": {"shale": 5}, "cpu": 0.0}]
                env.cap = FakeCap(None, {"readable": False, "why": "none"}) if env.p.get("cap_mb") else None
                env.fence = FakeFence(None)
                env.rec["phases"] = {}
                steps.clear()
                jointrun.work(env)
                assert steps == want, (pid, run_no, steps)
                assert ("cap" in env.rec) == bool(env.p.get("cap_mb")) and (not env.p.get("cap_mb") or "was not reached" in env.rec["cap"]["outcome"])
                assert any("One window shows one tab" in n for n in env.rec["notes"]) and any("undecryptable" in n for n in env.rec["notes"])
    finally:
        for n in ("prepare", "sync_phase", "idle", "run_book", "start_cap"):
            setattr(jointrun, n, saved[n])
        jointrun.acctrun.cli_signin, jointrun.acctrun.launch, jointrun.forgeview.locate, runone.settle = saved["cli_signin"], saved["launch"], saved["locate"], saved["settle"]
        del jointrun.run_options
    import importlib

    importlib.reload(jointrun)


# spec: DEV-216
@test
def the_idle_stretch_of_e2_is_waited_for_with_the_guards_and_has_its_own_processor_time():
    """idle: waits idle_minutes (guards looked at), every helper must live to the end, the phase `idle` has the processor time of the stretch only; a helper that is gone fails the run"""
    import jointrun
    import runone

    with Tmp() as tmp:
        acctrun, env = joint_env(tmp, "E2", 1)
        env.p = {**env.p, "idle_minutes": 0}
        env.plan = {"parts": {"matrix": {"helper": "helper:matrix"}, "forgejo": {"helper": "helper:forge"}}}
        env.rec["phases"] = {}
        kinds = {"helper:matrix", "helper:forge"}
        env.sampler = type("S", (), {"has_kind": lambda self, k: k in kinds, "run_time": lambda self: 2400.0, "rows_since": lambda self, t=None: [{"t": 2000.0, "total": 1000, "kinds": {"shale": 1000}, "cpu": 0.0, "n": 1, "unreadable": []}], "cpu_since": lambda self, t: {"helper:matrix": {"total_s": 3.0, "max_15min_s": 3.0, "window_15min_filled": True}}})()
        real_settle, real_shot = runone.settle, runone.shot
        runone.settle = lambda e, since=None: {"state": "settled", "values": {"total_kb": 1000, "kinds_kb": {"shale": 1000}}, "quiet_at_s": 5.0}
        runone.shot = lambda e, name: None
        try:
            jointrun.idle(env, 100.0)
            idle = env.rec["phases"]["idle"]
            assert idle["cpu"]["helper:matrix"]["max_15min_s"] == 3.0 and idle["settled"]["total_kb"] == 1000 and env.rec["durations"]["idle_s"] == 2300.0
            kinds.discard("helper:forge")
            try:
                jointrun.idle(env, 100.0)
                raise AssertionError("a helper is gone")
            except RuntimeError as e:
                assert "no helper:forge process after 0 minutes" in str(e)
        finally:
            runone.settle, runone.shot = real_settle, real_shot


# spec: DEV-217
@test
def the_charts_have_the_tables_of_the_cap_the_idle_helpers_and_the_checks_and_a_joint_first_sync_shows_its_peak_and_its_restarts_their_settled_value():
    """charts: G table (what ended, whether Shale lived on, the cgroup's words), E2 table (the busiest 15 and 30 minutes of the idle stretch), H table (renderer, kernel peak, no sampled value for H5); F's first run counts for the peak and its restarts for the settled value; H5 is not a bar"""
    import charts
    from selftests import sample_record

    g = sample_record(point="G3", part="G", outcome="capped", reason="the memory cap of 4096 MB ended the run")
    g.update({"settled": None, "peak": None, "pss_ok": False, "params": {"driver": "acct-joint", "kind": "joint", "kinds": ALL6, "size": "medium", "mode": "capped", "work": "settled", "cap_mb": 4096, "first_runs": 0}})
    g["cap"] = {"limit_mb": 4096, "ended": [{"kind": "helper:matrix", "at_s": 812.4}], "shale_lived": True, "memory_events": {"max": 9, "oom_kill": 1}, "memory_peak_kb": 4194304, "last_total_kb": 3000000}
    e2 = sample_record(point="E2", part="E", helpers={"helper:matrix": ("Chat", 1, 3000000)})
    e2["params"] = {"driver": "acct-joint", "kind": "joint", "kinds": ["matrix"], "size": "large", "mode": "idle", "first_runs": 2}
    e2["phases"] = {"idle": {"cpu": {"helper:matrix": {"max_15min_s": 12.5, "window_15min_filled": True, "max_30min_s": 20.0, "window_30min_filled": True}}}}
    h4 = sample_record(point="H4", part="H")
    h4["machine"]["renderer"] = "graphics card (amdgpu), node renderD128, libraries: libvulkan_radeon"
    h5 = sample_record(point="H5", part="H")
    h5.update({"kernel_only": True, "settled": None, "peak": None, "pss_ok": False})
    f1, f1r = sample_record(point="F1", part="F", run=1), sample_record(point="F1", part="F", run=2)
    for r in (f1, f1r):
        r["params"] = {"driver": "acct-joint", "kind": "joint", "kinds": ALL6, "size": "small", "mode": "first-restart", "first_runs": 1}
    f1["peak"]["total_kb"], f1r["settled"]["total_kb"] = 999999, 888888
    out = charts.make_all([g, e2, h4, h5, f1, f1r])
    cap = out["memory-small-computer.md"]
    assert "| G3 | 1 | 4096 MB | capped | helper:matrix at 812.4 s | yes | max 9, oom_kill 1 | 4,096 MB |" in cap and "the memory cap of 4096 MB ended the run" in cap
    assert "| matrix | 1 | 12.5 s | 20.0 s | yes |" in out["memory-idle.md"]
    chk = out["memory-checks.md"]
    assert "| H4 | 1 | ok |" in chk and "libvulkan_radeon" in chk and "| H5 | 1 | ok |" in chk
    assert "H5" not in out["memory-settled.md"] and "H5" not in out["memory-peak.md"] and "F1" in out["memory-peak.md"] and "F1" in out["memory-settled.md"]
    assert "| F1 |" in out["memory-peak.md"] and "977 MB" in out["memory-peak.md"] and "868 MB" in out["memory-settled.md"] and "G3" in out["memory-settled.md"] and "not measured" in out["memory-settled.md"]
    assert charts.short_of(g["params"]) == "settled 4 GB cap medium" and charts.short_of(e2["params"]) == "Helpers idle large" and charts.short_of(f1["params"]) == "All accounts small"


@test
def a_joint_point_that_cannot_fit_is_recorded_before_the_machine_is_waited_for_and_a_missing_helper_names_it():
    """Stage.one: F3 is skipped with the numbers and wait_ready is never called; with a helper missing from --addons the point is skipped naming the add-on (the eight helpers of the joint points)"""
    from selftests_acct import FakeEngine, stage_with

    with Tmp() as tmp:
        st, cfg, folders, pts = stage_with(tmp, FakeEngine(), "F3")
        build = {"version": "0.9.0", "commit": "abc", "profile": "release"}
        real_wait, real_miss = memory.wait_ready, drivers.missing_needs
        memory.wait_ready = lambda *a, **k: (_ for _ in ()).throw(AssertionError("the machine must not be waited for"))
        try:
            drivers.missing_needs = lambda p, a, t, search_path=None: []
            real_mi = memory.memdata.machine_info
            memory.memdata.machine_info = lambda *a, **k: {"memory_kb": 16 * 1024 * 1024}
            try:
                rec, _ = st.one(folders, pts[0], 1, {}, build)
            finally:
                memory.memdata.machine_info = real_mi
            assert rec["outcome"] == "skipped" and "does not fit" in rec["reason"]
            drivers.missing_needs = real_miss
            st.a.addons = os.path.join(tmp, "addons")
            os.makedirs(st.a.addons)
            for h in ("caldav", "zammad", "forge", "matrix", "xwiki", "dokuwiki", "typst"):  # no latex helper
                write(st.a.addons, f"shale-source-{h}", "x")
            rec, _ = st.one(folders, pts[0], 1, {}, build)
            assert rec["outcome"] == "skipped" and "latex add-on helper" in rec["reason"] and "typst" not in rec["reason"]
        finally:
            memory.wait_ready, drivers.missing_needs = real_wait, real_miss


@test
def a_kill_by_the_cap_is_the_result_whatever_error_came_first_and_a_run_that_thrashed_keeps_its_outcome_with_the_block():
    """cap_settle: failed + a kill (cgroup) or exit 137 = capped with the first error kept in the reason; longer-than and did-not-settle keep their outcome and get the cap block; a failed run without a kill is left alone; capped_run counts all that saw a kill; a kill before the cgroup was found is not lost"""
    import checks
    import jointrun
    from selftests import sample_record

    counter = [0]

    def make(tmp, outcome, reason, rc=None, kill=0):
        counter[0] += 1
        os.makedirs(os.path.join(tmp, f"e{counter[0]}"))
        acctrun, env = acct_env(os.path.join(tmp, f"e{counter[0]}"))
        env.p = {**env.p, "cap_mb": 4096, "id": "G3"}
        env.sampler = FakeSampler(lambda: None)
        env.sampler.ended_since, env.sampler.root_alive = (lambda t: [("helper:matrix", 50.0)]), (lambda: False)
        env.sampler.run_time = lambda: 100.0
        env.fence = FakeFence(rc, None)
        env.cap_t0 = 0.0
        env.cap = checks.CapWatch(4096, 99, "/nonexistent", "/nonexistent")
        if kill:
            env.cap.last = {"events": {"max": 4, "oom_kill": kill}, "peak_kb": 4194304, "current_kb": 100, "swap_current_kb": 0}
        env.rec = sample_record(point="G3", part="G", outcome=outcome, reason=reason)
        env.rec["settled"] = env.rec["peak"] = None
        env.rec["pss_ok"] = False
        return env

    with Tmp() as tmp:
        env = make(tmp, "failed", "RuntimeError: no helper:matrix process was seen below Shale", kill=1)
        jointrun.cap_settle(env)
        assert env.rec["outcome"] == "capped" and "first seen as: RuntimeError: no helper:matrix process" in env.rec["reason"] and env.rec["cap"]["oom_kill"] == 1 and jointrun.capped_run(env.rec)
        env = make(tmp, "failed", "FenceError: the container is gone", rc=137)
        jointrun.cap_settle(env)
        assert env.rec["outcome"] == "capped" and "first seen as: FenceError" in env.rec["reason"] and env.rec["cap"]["exit_code"] == 137 and env.rec["cap"]["readable"] is False
        env = make(tmp, "failed", "RuntimeError: log showed none")
        jointrun.cap_settle(env)
        assert env.rec["outcome"] == "failed" and "cap" not in env.rec and not jointrun.capped_run(env.rec)
        for outcome in ("longer-than", "did-not-settle"):
            env = make(tmp, outcome, "x", kill=2 if outcome == "longer-than" else 0)
            jointrun.cap_settle(env)
            assert env.rec["outcome"] == outcome and env.rec["cap"]["limit_mb"] == 4096 and jointrun.capped_run(env.rec) == (outcome == "longer-than")
        env = make(tmp, "ok", "")
        jointrun.cap_settle(env)
        assert env.rec["outcome"] == "ok" and "cap" not in env.rec  # `work` writes the block of an ok run
        assert memory.capped_run({"outcome": "longer-than", "cap": {"oom_kill": 1}}) and not memory.capped_run({"outcome": "longer-than", "cap": {"oom_kill": 0}})
    # the cgroup is found late: the counters are cumulative, so the kill is seen at the first read and said to be older than it
    with Tmp() as tmp:
        proc, root, scope = fake_cgroup(tmp, 4096 * 1024 * 1024)
        os.rename(os.path.join(proc, "50", "cgroup"), os.path.join(proc, "50", "later"))
        w = checks.CapWatch(4096, 50, proc, root)
        w.poll(1.0)
        assert w.dir is None and not w.killed()
        os.rename(os.path.join(proc, "50", "later"), os.path.join(proc, "50", "cgroup"))
        w.poll(2.0)
        assert w.dir == scope and w.killed() and w.first_kill == 2.0 and w.late is True and w.record()["kill_seen_at_first_read"] is True


@test
def a_just_started_root_is_waited_for_until_its_environment_can_be_read_and_the_seeding_waits_for_memory_before_each_server():
    """check_root: HOME that reads empty between fork and exec is tried again (the race that made a self-test and could make a run fail at its start); Stage.gate waits for MemAvailable and pressure, then StackFailed; ensure_many calls the gate for a copy that is not there yet"""
    import guards
    import memsample
    import stacks as st

    class Fs:
        def __init__(self):
            self.n = 0

        def stat(self, pid):
            return {"start": 5, "ppid": 77}, None

        def home(self, pid):
            self.n += 1
            return None if self.n < 3 else "/var/tmp/run"

    real = memsample.descends_from
    memsample.descends_from = lambda fs, pid, anc: True
    try:
        assert memsample.check_root(Fs(), 10, 77, "/var/tmp/run") == (10, 5)
    finally:
        memsample.descends_from = real
    from selftests_acct import FakeEngine, stage_with

    with Tmp() as tmp:
        stg, cfg, folders, pts = stage_with(tmp, FakeEngine(), "F1")
        stg.cfg["guards"]["clear_wait_s"] = -1
        real_m, real_p = guards.mem_available_mb, guards.psi_memory
        guards.mem_available_mb, guards.psi_memory = (lambda *a: 100), (lambda *a: 0.0)
        try:
            stg.gate(pts[0])("zammad", "small")
            raise AssertionError("tight")
        except st.StackFailed as e:
            assert "too tight to start the zammad server" in str(e)
        guards.mem_available_mb = lambda *a: 20000
        stg.gate(pts[0])("zammad", "small")
        guards.psi_memory = lambda *a: 99.0
        try:
            stg.gate(pts[0])("zammad", "small")
            raise AssertionError("pressure")
        except st.StackFailed:
            pass
        finally:
            guards.mem_available_mb, guards.psi_memory = real_m, real_p
        seen = []
        pool = st.Stacks("/x", folders, runner=FakeEngine())
        pool.ensure = lambda kind, size, now, limit, extra=(), tag=None, keep=(): (seen.append(kind), pool.copies.setdefault((kind, size, tuple(extra)), {}))
        pool.copies = {("mail", "small", ()): {}}
        pool.ensure_many([("mail", "small", ()), ("calendar", "small", ())], "d", {"mail": 1, "calendar": 1}, gate=lambda k, s: seen.append("gate " + k))
        assert seen == ["mail", "gate calendar", "calendar"]


# spec: DEV-220
@test
def the_servers_real_memory_is_read_from_the_containers_cgroups_of_our_copy_and_the_estimate_command_prints_measured_values_next_to_the_estimates():
    """server_memory: per container of the copy's compose project memory.current and memory.peak (the parent's when its own has none), summed; record_servers puts it in the record and never fails a run; estimate --measured: measured minutes, seeding minutes and the highest server peak per kind and size as [servers_mb] lines"""
    import json as js
    import io
    import contextlib

    import checks
    import memdata
    from selftests import sample_record

    with Tmp() as tmp:
        proc, root = os.path.join(tmp, "p"), os.path.join(tmp, "cg")
        infos = {}
        for name, pid, service, cur, peak in (("c1", 61, "forgejo", 300 * 1024 * 1024, 500 * 1024 * 1024), ("c2", 62, "tls", 20 * 1024 * 1024, 30 * 1024 * 1024)):
            os.makedirs(os.path.join(proc, str(pid)))
            scope = os.path.join(root, f"{name}.scope")
            os.makedirs(os.path.join(scope, "container"))
            write(os.path.join(proc, str(pid)), "cgroup", f"0::/{name}.scope/container\n")
            write(scope, "memory.current", str(cur))
            write(scope, "memory.peak", str(peak))  # only the parent has the files
            infos[name] = {"State": {"Pid": pid}, "Config": {"Labels": {"com.docker.compose.service": service}}}

        def run(cmd, env=None, timeout=None):
            if cmd[1] == "ps":
                assert "label=com.docker.compose.project=shale-forgejo-mem-large" in cmd
                return 0, "c1\nc2\n", ""
            return 0, js.dumps([infos[cmd[-1]]]), ""

        got = checks.server_memory(run, "podman", "shale-forgejo-mem-large", proc, root)
        assert got == {"containers": {"forgejo": {"current_kb": 300 * 1024, "peak_kb": 500 * 1024}, "tls": {"current_kb": 20 * 1024, "peak_kb": 30 * 1024}}, "current_kb": 320 * 1024, "peak_kb": 530 * 1024}
        assert checks.server_memory(lambda *a, **k: (1, "", ""), "podman", "x") == {"containers": {}, "current_kb": None, "peak_kb": None}
        acctrun, env = acct_env(os.path.join(tmp, "e")) if os.makedirs(os.path.join(tmp, "e")) is None else (None, None)
        env.copy, env.copies, env.run = {"project": "shale-forgejo-mem-large", "size": "large"}, None, run
        env.p = {**env.p, "kind": "forgejo"}
        real = checks.server_memory
        checks.server_memory = lambda r, p, project: got
        try:
            acctrun.record_servers(env)
            assert env.rec["servers"] == {"forgejo": {"size": "large", **got}}
            checks.server_memory = lambda *a, **k: (_ for _ in ()).throw(OSError("x"))
            env.rec.pop("servers")
            acctrun.record_servers(env)  # never a reason to fail
            assert "servers" not in env.rec
        finally:
            checks.server_memory = real
        assert memdata.validate({**sample_record(), "servers": {"forgejo": {"size": "large"}}}, words=[]) == []
    cfg = memory.load_cfg()
    pts = [p for p in cfg["point"] if p["id"] in ("C6-large", "F1")]
    recs = []
    for run_no in (1, 2):
        r = sample_record(point="C6-large", part="C", run=run_no)
        r["attempt"], r["harness"] = {"id": "a", "runs": 2}, {"binary_sha256": "x", "addons_sha256": "", "now": "2026-12-01"}
        r["durations"] = {"run_s": 600.0, "seed_s": 1200.0 if run_no == 1 else 0}
        r["servers"] = {"forgejo": {"size": "large", "peak_kb": (600 + run_no * 100) * 1024, "current_kb": 1}}
        r["params"] = {"driver": "acct-sync", "kind": "forgejo", "size": "large", "first_runs": 1}
        recs.append(r)
    rows, servers = memory.measured_rows(cfg, pts, recs)
    assert rows == [{"id": "C6-large", "runs": "2/6", "est_min": 18, "run_min": 20.0, "est_seed": 5, "seed_min": 20.0}] and servers == {("forgejo", "large"): 800}
    with Tmp() as tmp:
        path = os.path.join(tmp, "m.jsonl")
        for r in recs:
            memdata.append(path, r)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            assert memory.print_measured(cfg, pts, path) == 0
        text = out.getvalue()
        assert "C6-large" in text and "servers_mb.forgejo.large = 800   # estimate 500" in text


# spec: DEV-220
@test
def the_seconds_of_making_a_copy_go_into_the_record_of_the_point_that_made_it_once():
    """with_seed_time: the first record gets the seconds the new copies took, a copy that is kept for the next point is not counted twice"""
    c1, c2 = {"seed_s": 100.0}, {"seed_s": 20.5}
    rec = {"durations": {}}
    assert memory.Stage.with_seed_time((rec, None), [c1, c2])[0]["durations"]["seed_s"] == 120.5
    rec2 = {"durations": {}}
    assert "seed_s" not in memory.Stage.with_seed_time((rec2, None), [c1, c2])[0]["durations"]


class FakeTexEngine:
    """A runner of podman and of the copied TeX's programs: the image, the container that is made and removed, `cp` that makes a tree, kpsewhich and lualatex of that tree."""

    def __init__(self, image_id="sha256:abcdef0123456789", tree=True, names=True, biber=True, selfparent_wrong=False, nested=False):
        self.image_id, self.tree, self.names, self.biber, self.wrong, self.nested, self.cmds = image_id, tree, names, biber, selfparent_wrong, nested, []

    def __call__(self, cmd, env=None, timeout=None, cwd=None):
        self.cmds.append(list(cmd))
        if cmd[0] == "podman" and cmd[1:3] == ["image", "inspect"]:
            return (0, self.image_id + "\n", "") if self.image_id else (1, "", "no such image")
        if cmd[0] == "podman" and cmd[1] == "cp":
            dest = cmd[3]
            top = os.path.join(dest, "texlive") if self.nested else dest
            if self.tree:
                b = os.path.join(top, "bin", "x86_64-linux")
                os.makedirs(b)
                for n in ("lualatex", "kpsewhich") + (("biber",) if self.biber else ()):
                    write(b, n, "#!/bin/sh\n")
                os.makedirs(os.path.join(top, "texmf-dist"))
                if self.names:
                    os.makedirs(os.path.join(top, "texmf-var", "luatex-cache", "generic", "names"))
                    write(os.path.join(top, "texmf-var", "luatex-cache", "generic", "names"), "luaotfload-names.lua.gz", "x")
            return 0, "", ""
        if cmd[0].endswith("kpsewhich"):
            return 0, ("/elsewhere" if self.wrong else os.path.dirname(os.path.dirname(os.path.dirname(cmd[0])))) + "\n", ""
        if cmd[0].endswith("lualatex"):
            return 0, "This is LuaTeX, Version 1.22.0\n", ""
        return 0, "", ""


# spec: DEV-221
@test
def the_tex_live_is_copied_out_of_the_local_image_once_by_a_container_of_our_name_and_checked_where_it_lands():
    """texprep.prepare: no image = a message that says what to do and no copy; create with --pull=never, our name and label, cp, rm even when cp fails; the tree is checked (programs, texmf-dist, font names database, kpsewhich names the copy, lualatex starts) and
    the meta records the image id; a second call with the same image does nothing, a new image id copies again; a bad copy leaves nothing behind"""
    import json as js
    import texprep

    out = []
    with Tmp() as tmp:
        eng = FakeTexEngine(image_id="")
        try:
            texprep.prepare(tmp, eng, say=out.append)
            raise AssertionError("no image")
        except texprep.TexError as e:
            assert "never builds or downloads" in str(e) and "tex-env.sh build" in str(e) and not [c for c in eng.cmds if c[1] in ("create", "cp")]
        eng = FakeTexEngine()
        meta = texprep.prepare(tmp, eng, say=out.append)
        create = next(c for c in eng.cmds if c[1] == "create")
        assert "--pull=never" in create and create[create.index("--name") + 1].startswith("shale-ui-run-mem-tex-") and "shale.memory-harness=tex" in create and create[-2:] == ["localhost/shale-tex-env:latest", "/bin/true"]
        assert eng.cmds[-1][1:3] == ["rm", "-f"] or any(c[1] == "rm" for c in eng.cmds)
        assert meta["image_id"] == "sha256:abcdef0123456789" and meta["bin"] == os.path.join("bin", "x86_64-linux") and js.load(open(os.path.join(tmp, "texlive.json")))["image_id"] == meta["image_id"]
        assert texprep.tool_dir(tmp) == os.path.join(tmp, "texlive", "bin", "x86_64-linux") and not os.path.exists(os.path.join(tmp, "texlive.partial"))
        n = len(eng.cmds)
        texprep.prepare(tmp, eng, say=out.append)
        assert not [c for c in eng.cmds[n:] if c[1] in ("create", "cp")] and "nothing to do" in out[-1]
        eng.image_id = "sha256:new"
        texprep.prepare(tmp, eng, say=out.append)
        assert any(c[1] == "cp" for c in eng.cmds[n:]) and js.load(open(os.path.join(tmp, "texlive.json")))["image_id"] == "sha256:new"
    for kw, why in (({"biber": False}, "lacks biber"), ({"names": False}, "font names database"), ({"selfparent_wrong": True}, "does not work at this place"), ({"tree": False}, "no TeX Live")):
        with Tmp() as tmp:
            eng = FakeTexEngine(**kw)
            try:
                texprep.prepare(tmp, eng, say=out.append)
                raise AssertionError(why)
            except texprep.TexError as e:
                assert why in str(e), str(e)
            assert os.listdir(tmp) == [] and any(c[1] == "rm" for c in eng.cmds), (kw, os.listdir(tmp))
            assert texprep.tool_dir(tmp) is None
    with Tmp() as tmp:  # a podman that puts the tree one folder deeper (the copy of a folder into an existing one)
        texprep.prepare(tmp, FakeTexEngine(nested=True), say=out.append)
        assert texprep.tool_dir(tmp)


# spec: DEV-221
@test
def the_latex_points_say_run_memory_py_tex_first_and_use_the_prepared_tree_and_the_container_gets_a_copy_of_a_tree_in_a_dot_folder():
    """use_prepared_tex: no tool and no tree refuses the start naming the points (check-only, --skip-latex and a --tool do not); with the tree its programs become --tool lualatex=; tex_options copies a tree below a dot folder of the home folder into the run's folder and mounts the copy"""
    import argparse
    import texprep
    import jointrun

    cfg = memory.load_cfg()
    pts = memory.select(cfg, None, 1)
    assert texprep.needs_latex(pts) == ["D3", "D6", "H3"] and texprep.needs_latex(memory.select(cfg, "G5,G6,F1")) == ["G5", "G6"]
    with Tmp() as tmp:
        a = argparse.Namespace(cmd="run", tool=[], state_dir=tmp, skip_latex=False, check_only=False)
        try:
            memory.use_prepared_tex(a, pts)
            raise AssertionError("refused")
        except SystemExit as e:
            assert "D3, D6, H3" in str(e) and "run `memory.py tex` first" in str(e) and "nothing is built or downloaded" in str(e)
        for ns in ({"skip_latex": True}, {"check_only": True}, {"tool": ["lualatex=/x"]}, {"cmd": "list"}):
            b = argparse.Namespace(**{**vars(a), **ns})
            memory.use_prepared_tex(b, pts)
        texprep.prepare(tmp, FakeTexEngine(), say=lambda x: None)
        a2 = argparse.Namespace(cmd="run", tool=[], state_dir=tmp, skip_latex=False, check_only=False)
        memory.use_prepared_tex(a2, pts)
        assert a2.tool == [f"lualatex={os.path.join(tmp, 'texlive', 'bin', 'x86_64-linux')}"]
        # a tree in a dot folder of the home folder cannot be mounted (the fence refuses it): the run gets its own copy
        home = os.path.join(tmp, "h")
        real_home = os.environ.get("HOME")
        os.environ["HOME"] = home
        tree = os.path.join(home, ".local", "state", "tex")
        os.makedirs(os.path.join(tree, "bin", "x86_64-linux"))
        os.makedirs(os.path.join(tree, "texmf-dist"))
        write(os.path.join(tree, "bin", "x86_64-linux"), "lualatex", "x")
        os.chmod(os.path.join(tree, "bin", "x86_64-linux", "lualatex"), 0o755)
        acctrun, env = acct_env(os.path.join(tmp, "e")) if os.makedirs(os.path.join(tmp, "e")) is None else (None, None)
        env.spec["tools"] = {"lualatex": os.path.join(tree, "bin", "x86_64-linux")}
        env.dir = os.path.join(tmp, "e", "run2")
        os.makedirs(env.dir)
        lib, jointrun.LIBCRYPT = jointrun.LIBCRYPT, os.path.join(tmp, "libcrypt")
        write(tmp, "libcrypt", "lib")
        try:
            opts = jointrun.tex_options(env)
        finally:
            os.environ["HOME"] = real_home or ""
            jointrun.LIBCRYPT = lib
        # without it biber of the tree does not start in the test image and the export has no TeX
        assert opts[-2:] == ["--mount", f"{os.path.join(env.dir, 'libcrypt.so.1')}:/usr/lib/libcrypt.so.1:ro"], opts
        copy = os.path.join(env.dir, "texlive")
        assert opts[:2] == ["--mount", f"{copy}:{copy}:ro"] and os.path.isfile(os.path.join(copy, "bin", "x86_64-linux", "lualatex")) and opts[3].startswith(f"PATH={copy}/bin/x86_64-linux:")


def book_run(tmp, book_note=None):
    """A G5 run folder before `jointrun.prepare`: the kept F2 (vault with grants, a synced note and the ledger, in git; its profile) and the book's generated vault."""
    import subprocess

    import drivers

    keep, src = os.path.join(tmp, "keep"), os.path.join(tmp, "src")
    kept = os.path.join(keep, "vault")
    for root in (kept, src):
        os.makedirs(os.path.join(root, ".shale"))
        write(root, "Notiz.md", "x\n" * 20)
    write(os.path.join(kept, ".shale"), "settings.json", '{"addon_grants": {"zammad": {"folders": ["addons"]}}}')
    write(os.path.join(src, ".shale"), "settings.json", "{}")
    for folder, name, text in ((kept, "addons/ticket.md", "synced\n"), (kept, ".shale/addon-ledger/zammad.jsonl", "{}\n"), (src, "Buch/Buch.md", "# Das Buch\n"), (src, "Buch-Einzelnote.md", book_note or "# Das Buch\n")):
        os.makedirs(os.path.dirname(os.path.join(folder, name)), exist_ok=True)
        write(folder, name, text)
    env_git = {**drivers.GIT_ENV, "HOME": tmp, "GIT_AUTHOR_NAME": "Perf", "GIT_AUTHOR_EMAIL": "perf@example.invalid", "GIT_COMMITTER_NAME": "Perf", "GIT_COMMITTER_EMAIL": "perf@example.invalid"}
    for root in (kept, src):
        for cmd in (["init", "-q", "-b", "main"], ["add", "-A"], ["commit", "-q", "-m", "as made"]):
            subprocess.run(["git", "-C", root, *cmd], check=True, env=env_git)
    os.makedirs(os.path.join(keep, "profile", "config", "shale"))
    write(os.path.join(keep, "profile", "config", "shale"), "config.toml", 'enabled_addons = ["latex"]\n')
    acctrun, env = acct_env(os.path.join(tmp, "e")) if os.makedirs(os.path.join(tmp, "e")) is None else (None, None)
    env.dir, env.first_run, env.copies, env.keep = os.path.join(tmp, "run"), False, {}, {"dir": keep}
    os.makedirs(env.dir)
    env.profile = os.path.join(env.dir, "profile")
    env.spec, env.cfg, env.acct = {"vault_src": src, "tools": {}}, {"run": {}}, {"post_index_keep": 1}
    env.p = {"kinds": [], "addons": [], "work": "book", "engine": "latex", "git": True}
    return env


def with_stubs(run):
    import accounts
    import acctrun
    import jointrun

    real = accounts.plan_joint, accounts.append_cas, acctrun.install_tools
    accounts.plan_joint = lambda *a, **k: {"feeds": [], "fake_secrets": None, "ca_bundle": "", "ca_files": [], "parts": {}, "expect": {}}
    accounts.append_cas, acctrun.install_tools = lambda *a: None, lambda env: None
    try:
        run(jointrun.prepare)
    finally:
        accounts.plan_joint, accounts.append_cas, acctrun.install_tools = real


# spec: DEV-219
@test
def the_book_points_start_from_the_kept_vault_with_the_book_and_the_tex_set_laid_over_it_and_committed():
    """prepare of G5: grants, synced notes and ledger of the kept vault, the book and the TeX set of its template, all committed, `[tex]` in the kept settings; no kept file overwritten"""
    import subprocess

    def run(prepare):
        with Tmp() as tmp:
            env = book_run(tmp)
            prepare(env)
            for name in ("addons/ticket.md", ".shale/addon-ledger/zammad.jsonl", "Buch/Buch.md", "Buch-Einzelnote.md", "templates/tex/thesis/set.toml"):
                assert os.path.isfile(os.path.join(env.vault, name)), name
            assert "addon_grants" in open(os.path.join(env.vault, ".shale", "settings.json")).read()
            assert 'engine = "System"' in open(os.path.join(env.profile, "config", "shale", "config.toml")).read()
            left = subprocess.run(["git", "-C", env.vault, "status", "--porcelain", "--", "Buch", "Buch-Einzelnote.md", "templates", "addons"], capture_output=True, text=True, check=True).stdout
            assert left == "", left

    with_stubs(run)


# spec: DEV-219
@test
def a_book_that_cannot_be_laid_over_the_kept_vault_fails_the_run_with_a_reason():
    """prepare of G5: a file in both with other content, or a book's vault that adds no book file, is a failure with a reason and nothing copied"""
    import jointrun

    def run(prepare):
        with Tmp() as tmp:
            env = book_run(tmp)
            write(os.path.join(env.spec["vault_src"]), "Notiz.md", "other\n")
            try:
                prepare(env)
                raise AssertionError("refused")
            except RuntimeError as e:
                assert "in both with other content" in str(e) and "Notiz.md" in str(e), e
            assert not os.path.exists(os.path.join(env.vault, "Buch"))
        with Tmp() as tmp:
            src, dst = os.path.join(tmp, "a"), os.path.join(tmp, "b")
            os.makedirs(src)
            os.makedirs(dst)
            write(src, "Neu.md", "n\n")
            try:
                jointrun.lay_book(src, dst)
                raise AssertionError("refused")
            except RuntimeError as e:
                assert "no file of the book" in str(e) and not os.listdir(dst), e

    with_stubs(run)


# spec: DEV-219
@test
def an_export_in_the_container_that_wrote_no_file_is_a_failure_with_its_words_and_capped_when_the_cap_ended_it():
    """run_book: the exit code and the last words of the export are in the reason; after a kill of the cap it is the cap's result"""
    import jointrun
    import runone

    for cap, want in ((None, RuntimeError), (FakeCap(first_kill=3.0), runone.CapEnded)):
        with Tmp() as tmp:
            acctrun, env = acct_env(tmp)
            env.out, env.podman, env.p, env.cap = os.path.join(tmp, "o"), "podman", {"template": "thesis/thesis-book"}, cap
            os.makedirs(env.out)
            env.fence = FakeFence()
            env.sampler = type("Sampler", (), {"run_time": staticmethod(lambda: 1.0)})()

            def start(argv, *_):
                write(env.out, "export.rc", "2\n")
                write(env.out, "export.log", "template not found\n")
                return 0, "", ""

            env.run = start
            real = jointrun.tick, jointrun.exec_roots
            jointrun.tick, jointrun.exec_roots = lambda env: None, lambda env: []
            try:
                jointrun.run_book(env)
                raise AssertionError("failed")
            except want as e:
                assert cap or "exit code 2" in str(e) and "template not found" in str(e), e
            finally:
                jointrun.tick, jointrun.exec_roots = real
