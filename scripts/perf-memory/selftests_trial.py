"""Self tests of the try-outs beside builds and tests (`--trial`, DEV-236)."""

import argparse
import json
import os
import subprocess
import sys

import accounts
import fence
import forgeview
import memdata
import memory
import memsample
import syncwatch
from selftests import Tmp, test

FACTS = {"builders": ["cargo", "rustc"], "lock": "yes", "slots": "2", "free_gb": 500.0, "mem_mb": 16000, "other_shales": 0, "psi": 0.0}


@test
def a_try_out_runs_beside_builds_but_keeps_six_gb():
    """spec: DEV-236"""
    assert memory.trial_refusal(FACTS, 50, 4000) is None
    assert "too big" in memory.trial_refusal(FACTS, 50, 16000 - 6144 + 1)
    assert "GB are free" in memory.trial_refusal({**FACTS, "free_gb": 1.0}, 50, 100)
    import guards

    real = guards.gather
    guards.gather = lambda *a, **k: dict(FACTS)
    try:
        cfg = {"guards": {"min_free_gb": 50, "busy_wait_s": 0, "clear_wait_s": 0}}
        args = argparse.Namespace(trial=True, run_dir=".")
        assert memory.wait_ready(args, cfg, {"need_mem_mb": 4000}, lambda why: None) is None
        args.trial = False
        assert "stayed busy" in memory.wait_ready(args, cfg, {"need_mem_mb": 4000}, lambda why: None)
    finally:
        guards.gather = real


@test
def a_try_out_does_not_take_the_test_lock():
    """spec: DEV-236"""
    seen, real = [], memory.subprocess.Popen

    class Done:
        def __init__(self, cmd, **kw):
            seen.append(cmd)

        def wait(self, timeout=None):
            return 0

        def poll(self):
            return 0

    memory.subprocess.Popen = Done
    try:
        memory.child_run("s", "r", 5, "unshare", True)
        memory.child_run("s", "r", 5, "unshare", False)
    finally:
        memory.subprocess.Popen = real
    assert seen[0][0] == "unshare" and seen[1][:3] == [memory.LOCK_SCRIPT, "run", "--"], seen


@test
def the_records_of_a_try_out_never_count():
    """spec: DEV-236"""
    rec = {"point": "A2", "run": 1, "outcome": "ok", "trial": True}
    assert "trial" in memdata.OPTIONAL
    assert memdata.done_keys([rec]) == set() and memdata.usable([rec]) == ([], {})


@test
def a_stage_is_never_started_as_a_try_out():
    """spec: DEV-236"""
    assert memory.cmd_start(argparse.Namespace(trial=True), []) == 2


@test
def ui_env_is_told_it_runs_in_podman_unshare():
    """spec: DEV-209"""
    import acctrun

    real = dict(os.environ)
    os.environ.update({"_CONTAINERS_USERNS_CONFIGURED": "done", "_CONTAINERS_ROOTLESS_UID": "1000", "SECRET_THING": "x"})
    try:
        env = acctrun.harness_env()
    finally:
        os.environ.clear()
        os.environ.update(real)
    assert env["_CONTAINERS_USERNS_CONFIGURED"] == "done" and env["_CONTAINERS_ROOTLESS_UID"] == "1000" and "SECRET_THING" not in env


@test
def an_ui_env_that_ends_early_says_why():
    """spec: DEV-209"""
    import fence

    with Tmp() as tmp:
        log = os.path.join(tmp, "l")
        with open(log, "w") as f:
            f.write("a\n\nError: no such thing\n")
        f = fence.Fence.__new__(fence.Fence)
        f.log_path = log
        assert f.last_words() == "a / Error: no such thing"


@test
def xrig_brings_its_missing_libraries_into_the_container():
    """spec: DEV-209"""
    import acctrun
    import winsize

    with Tmp() as tmp:
        for lib in acctrun.xrig_libs(winsize.measure.build_xrig()):
            assert os.path.isfile(lib), lib
        seen = []
        import fence

        os.makedirs(os.path.join(tmp, "out"))
        fence.Window(lambda cmd, *a: (seen.append(cmd), (0, "", ""))[1], "podman", "c", "/xrig/xrig", tmp, 1, display=":99").xr([])
        assert "LD_LIBRARY_PATH=/xrig" in seen[0]


@test
def the_matrix_copy_is_reached_on_port_443():
    """spec: DEV-209. `shale matrix-signin` is granted port 443 of the typed host only."""
    import accounts
    import stacks

    env = stacks.Stacks("/r", None, runner=lambda *a, **k: (0, "", ""), kept=None).env_of("matrix", "tiny", "/f")
    assert env["SHALE_MATRIX_ENV_PUBLIC_PORT"] == "443" and accounts.MATRIX_ADDRESS == "https://matrix.shale.test"


@test
def a_sync_that_is_over_before_the_first_sample_is_still_seen_as_done():
    """spec: DEV-209. The Matrix sign is the store going quiet after it grew: it grew before the first sample when the sync was short."""
    import syncwatch

    for base, want in ((None, "going"), (100, "done"), (164, "going")):
        w = syncwatch.Watch({"sign": "quiet", "count": 20}, 60, 0.05)
        w.base = base
        for t in range(0, 80, 10):
            w.feed(float(t), 1.0, 164)
        assert w.state() == want, (base, w.state())


@test
def the_dry_run_can_reach_the_quiet_sign():
    """spec: DEV-209. Its window has to be shorter than the time at which the run is stopped."""
    import memory

    cfg = memory.load_cfg()
    out, _ = memory.apply_dry(cfg, [])
    quiet_s = out["accounts"]["quiet_min"] * 60
    assert quiet_s * 2 <= out["run"]["stop_s"]
    import syncwatch

    # polls as they come (the poll plus the time of one look): the window has to fill
    w = syncwatch.Watch({"sign": "quiet", "count": 1}, quiet_s, 0.05)
    w.base = 0
    t = 5.0
    while t < out["run"]["stop_s"] and w.state() != "done":
        w.feed(t, 1.0, 100)
        t += out["accounts"]["sync_poll_s"] + 0.02
    assert w.state() == "done"


@test
def the_logs_of_a_failed_run_outlive_its_run_folder():
    """spec: DEV-236"""
    with Tmp() as tmp:
        run = os.path.join(tmp, "run")
        os.makedirs(os.path.join(run, "out"))
        os.makedirs(os.path.join(run, "vault"))
        for rel, data in (("locate.log", b"x" * 100), ("out/shot.png", b"p"), ("vault/note.log", b"v"), ("spec.json", b"{}")):
            with open(os.path.join(run, rel), "wb") as f:
                f.write(data)
        dest = os.path.join(tmp, "kept")
        memory.keep_logs(run, dest, cap=10)
        assert sorted(os.listdir(dest)) == ["locate.log", "shot.png"]
        assert os.path.getsize(os.path.join(dest, "locate.log")) == 10


@test
def a_forge_vault_records_the_add_on_so_its_icon_is_drawn():
    """spec: FRG-301"""
    with Tmp() as tmp:
        import drivers

        os.makedirs(os.path.join(tmp, ".shale"))
        with open(os.path.join(tmp, ".shale", "settings.json"), "w") as f:
            f.write('{"keep": 1, "requires": ["xwiki"]}')
        plan = accounts.plan("forgejo", {"port": 1, "project": "x", "dir": tmp, "seed": {"counts": {"issues": 1}, "repos": ["a/b"]}}, {}, {}, os.path.join(tmp, "s"), token_of=lambda _: "t")
        drivers.write_requires(tmp, plan["requires"])
        with open(os.path.join(tmp, ".shale", "settings.json")) as f:
            got = json.load(f)
        assert got == {"keep": 1, "requires": ["forge", "xwiki"]}


@test
def each_click_of_the_forge_list_has_a_time_of_its_own():
    """spec: DEV-236"""
    assert forgeview.click_lines([(1, 2), (3, 4), (5, 6)]) == ["1000 C 1 2", "2500 C 3 4", "4000 C 5 6"]


@test
def a_command_that_is_the_first_process_of_its_container_is_found_and_accepted():
    """spec: DEV-209"""

    class FS:
        def stat(self, pid):
            return ({"start": 5}, None) if pid == 60 else (None, "gone")

        def children(self, pid):
            return []

        def exe_name(self, pid):
            return "shale"

        def home(self, pid):
            return fence.HOME_IN

    info = {"State": {"Pid": 60}}
    assert fence.root_of(FS(), info) == 60
    assert memsample.container_root_check(60, 5)(FS(), 60) == (60, 5)


@test
def the_volumes_of_a_copy_are_found_by_name_with_or_without_a_label():
    """spec: DEV-228. The XWiki stack makes its volumes with no compose label: with a filter on the label they were neither kept nor put back."""
    import prefill

    class Pool:
        podman = "podman"

        def run(self, cmd, *a, **k):
            assert "--filter" not in cmd
            return 0, "shale-xwiki-mem-kept-large-data\nshale-xwiki-mem-kept-large-db\nshale-xwiki-mem-kept-larger-db\nshale-xwiki-env-db\n", ""

    assert prefill.Kept.volumes(None, Pool(), "shale-xwiki-mem-kept-large") == ["shale-xwiki-mem-kept-large-data", "shale-xwiki-mem-kept-large-db"]


@test
def the_folder_the_zammad_sync_writes_to_is_not_one_the_generated_vault_has():
    """spec: DEV-209. Notes that the vault has before the sync count as synced, and the run ends at once."""
    import drivers

    cfg = memory.load_cfg()
    p = next(p for p in cfg["point"] if p["id"] == "C5-small")
    with Tmp() as tmp:
        vault = os.path.join(tmp, "vault")
        subprocess.run([sys.executable, os.path.join(memory.ROOT, "scripts", "perf-window", "make-vault.py"), vault] + drivers.vault_args(p, cfg["run"]), check=True, stdout=subprocess.DEVNULL, env={**drivers.GIT_ENV, "HOME": tmp})
        assert syncwatch.count_notes(vault, accounts.ZAMMAD_FOLDER) == 0, "the sync would count what was there before"


@test
def the_mail_sync_does_not_count_trash_and_junk():
    """spec: MAIL-031"""
    assert accounts.mail_synced({"counts": {"messages": 20}, "in_window": 20, "folders": {"INBOX": 19, "Trash": 1}}) == 19
    assert accounts.mail_synced({"counts": {"messages": 1000}, "in_window": 1000, "folders": {"INBOX": 919, "Trash": 42, "Junk": 39}}) == 919
    assert accounts.mail_synced({"counts": {"messages": 5}}) == 5


@test
def the_server_log_counts_from_the_start_of_shale_not_from_its_window():
    """spec: DEV-209. A calendar asks its server when Shale starts, before the window is seen and settled."""
    import inspect

    import acctrun
    import jointrun

    assert "env.launched = time.time()" in inspect.getsource(acctrun.launch)
    for fn in (acctrun.first_sync, acctrun.restart):
        assert 'getattr(env, "launched"' in inspect.getsource(fn)
    assert "since = env.launched" in inspect.getsource(jointrun)


@test
def a_process_that_is_just_exiting_is_no_unread_pss():
    """spec: DEV-200. Between giving up its memory and becoming a zombie a process answers ESRCH to smaps_rollup."""
    import types

    for why, problems in (("smaps_rollup: No such process", {}), ("smaps_rollup: Permission denied", {"shale: smaps_rollup: Permission denied": 1})):
        fake = types.SimpleNamespace(fs=types.SimpleNamespace(rollup=lambda pid, why=why: (None, why)), _ended=lambda m: False, problems={})
        memsample.Sampler._read_pss(fake, types.SimpleNamespace(key=(7, 1), kind="shale"))
        assert fake.problems == problems


@test
def the_zammad_point_claims_the_sync_of_its_add_on_for_the_container():
    """spec: DEV-209. The scheduler runs an add-on's accounts only on the computer the vault names (EXT-105); no name, no sync."""
    import drivers

    with Tmp() as tmp:
        os.makedirs(os.path.join(tmp, "z", ".work"))
        with open(os.path.join(tmp, "z", ".work", "tokens.env"), "w") as f:
            f.write("AGENT_TOKEN=t\n")
        plan = accounts.plan("zammad", {"dir": os.path.join(tmp, "z"), "seed": {}}, {}, {"post_index_keep": 1}, os.path.join(tmp, "s"))
        os.makedirs(os.path.join(tmp, "v", ".shale"))
        with open(os.path.join(tmp, "v", ".shale", "settings.json"), "w") as f:
            json.dump({"version": 1, "addons": {"zammad": {"other": 1}}}, f)
        drivers.write_claims(os.path.join(tmp, "v"), plan["claims"])
        with open(os.path.join(tmp, "v", ".shale", "settings.json")) as f:
            assert json.load(f) == {"version": 1, "addons": {"zammad": {"other": 1, "sync-device": "shale-ui"}}}
    with open(os.path.join(memory.ROOT, "tests", "ui-env", "ui-env.sh")) as f:
        assert "--hostname shale-ui" in f.read()


@test
def the_archive_room_is_found_by_the_start_of_its_name():
    """spec: DEV-209. The seeding calls the rooms `Mem Room 0000 <words>`."""
    import io
    import subprocess as sp
    import unittest.mock

    names = {"!a": "Mem Room 00001 x", "!b": "Mem Room 0000 Repeat invoice"}

    class Reply(io.BytesIO):
        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

    def opener(req, timeout, context):
        url = req.full_url
        if url.endswith("/joined_rooms"):
            return Reply(json.dumps({"joined_rooms": list(names)}).encode())
        room = "!a" if "%21a" in url else "!b"
        return Reply(json.dumps({"name": names[room]}).encode())

    with Tmp() as tmp, unittest.mock.patch.object(sp, "run", lambda *a, **k: sp.CompletedProcess(a, 0, "tok", "")), unittest.mock.patch("ssl.create_default_context", lambda **k: None):
        assert accounts.matrix_room({"root": tmp, "env": {}, "dir": tmp, "port": 1}, "Mem Room 0000", opener) == "!b"


@test
def the_vault_allows_every_addon_of_a_point_to_write():
    """spec: DEV-209. Without the grant Shale holds the proposals (EXT-120) and writes no note."""
    import drivers

    with Tmp() as tmp:
        v = os.path.join(tmp, "v")
        os.makedirs(os.path.join(v, ".shale"))
        with open(os.path.join(v, ".shale", "settings.json"), "w") as f:
            json.dump({"version": 1}, f)
        drivers.write_grants(v, ["zammad", "matrix"])
        with open(os.path.join(v, ".shale", "settings.json")) as f:
            assert json.load(f) == {"version": 1, "addon_grants": {"zammad": {"folders": ["addons"]}, "matrix": {"folders": ["addons"]}}}
    for name in ("acctrun.py", "jointrun.py"):
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), name)) as f:
            assert 'drivers.write_grants(env.vault, env.plan.get("addons", ()))' in f.read(), name


@test
def a_run_with_held_notes_or_a_short_archive_is_not_a_pass():
    """spec: DEV-209. The ledger names what was accepted and not written; D14 counts the messages of its notes."""
    import acctrun
    import drivers
    import types

    with Tmp() as tmp:
        v = os.path.join(tmp, "v")
        os.makedirs(os.path.join(v, ".shale", "addon-ledger"))
        with open(os.path.join(v, ".shale", "addon-ledger", "zammad.jsonl"), "w") as f:
            f.write('{"add":true,"a":"x","i":"1"}\n{"add":true,"a":"x","i":"2"}\n{"add":false,"a":"x","i":"1"}\n{"add":tr')
        assert drivers.held_proposals(v) == {"zammad": 1}
        env = types.SimpleNamespace(vault=v, rec={"durations": {}}, p={"archive_room": "Mem Room 0000"}, copy={"seed": {"counts": {"messages": 20, "rooms": 2}}})
        try:
            acctrun.require_written(env)
        except RuntimeError as e:
            assert "1 of zammad" in str(e)
        else:
            raise AssertionError("held notes passed")
        chat = os.path.join(v, "addons", "Chat", "Mem Room 0000 x")
        os.makedirs(chat)
        with open(os.path.join(chat, "a.md"), "w") as f:
            f.write("---\ntype: chat-archive\nmessages: 9\n---\n")
        try:
            acctrun.require_archived(env)
        except RuntimeError as e:
            assert "9 of the 10" in str(e)
        else:
            raise AssertionError("a short archive passed")
        with open(os.path.join(chat, "b.md"), "w") as f:
            f.write("---\nmessages: 1\n---\n")
        acctrun.require_archived(env)
        assert env.rec["durations"]["archive_messages"] == 10
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "acctrun.py")) as f:
        s = f.read()
    assert "work(env)\n        require_written(env)" in s and "Chat of the vault\")\n    require_archived(env)" in s


@test
def the_archive_growth_counts_from_before_the_start():
    """spec: DEV-209. A small room is archived before the first sample, and the quiet sign needs growth."""
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "acctrun.py")) as f:
        s = f.read()
    body = s[s.index("def archive_run(env):"):s.index("ENCRYPTED_NOTE = (")]
    assert body.index("before = syncwatch.growth(") < body.rindex("launch(env, False") and "watch.base = before" in body


@test
def the_b1_remote_holds_the_vaults_history_and_the_proof_is_a_new_commit():
    """spec: DEV-199. Shale holds back the first push of the whole generated vault (SYNC-092), so the remote is filled before."""
    import subprocess as sp

    import drivers
    import runone

    with Tmp() as tmp:
        v = os.path.join(tmp, "vault")
        os.makedirs(v)
        env = {**drivers.GIT_ENV, "HOME": tmp, **{f"GIT_{who}_{key}": "t@example.invalid" for who in ("AUTHOR", "COMMITTER") for key in ("NAME", "EMAIL")}}
        sp.run(["git", "init", "-q", "-b", "main", v], check=True, env=env)
        with open(os.path.join(v, "a.md"), "w") as f:
            f.write("a\n")
        sp.run(["git", "-C", v, "add", "-A"], check=True, env=env)
        sp.run(["git", "-C", v, "commit", "-q", "-m", "x"], check=True, env=env)
        tip = drivers.local_remote(tmp, v)
        assert tip and tip == drivers.remote_tip(tmp) == sp.run(["git", "-C", v, "rev-parse", "HEAD"], capture_output=True, text=True, env=env, check=True).stdout.strip()
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "runone.py")) as f:
        s = f.read()
    assert "env.git_seed = drivers.local_remote(" in s and "drivers.remote_tip(env.dir) == env.git_seed" in s


@test
def a_point_with_a_note_writing_addon_fails_without_its_ledger_file():
    """spec: DEV-199. The held-notes check must not pass because the ledger folder has another name or was never made."""
    import types

    import acctrun

    with Tmp() as tmp:
        v = os.path.join(tmp, "v")
        os.makedirs(os.path.join(v, ".shale"))
        env = types.SimpleNamespace(vault=v, p={"addons": ["zammad"]})
        try:
            acctrun.require_written(env)
        except RuntimeError as e:
            assert "no ledger of zammad" in str(e)
        else:
            raise AssertionError("a run without a ledger passed")
        env.p = {"addons": ["mail"]}
        acctrun.require_written(env)
        env.p = {"addons": ["zammad"]}
        os.makedirs(os.path.join(v, ".shale", "addon-ledger"))
        open(os.path.join(v, ".shale", "addon-ledger", "zammad.jsonl"), "w").close()  # compacted: every note written
        acctrun.require_written(env)


@test
def the_kwin_point_runs_where_the_x11_socket_folder_is_its_own():
    """spec: DEV-199. kwin refuses a /tmp/.X11-unix that is neither root's nor its own, and root's is nobody's in a user namespace: no Xwayland, no window (H4)."""
    import subprocess as sp

    import drivers

    place = drivers.place_of(next(p for p in memory.load_cfg()["point"] if p["id"] == "H4"))
    if sp.run(["unshare", "-rn", "true"], capture_output=True).returncode != 0 or not os.path.isdir("/tmp/.X11-unix"):
        return "no user namespaces or no /tmp/.X11-unix here"
    out = sp.run([*drivers.PLACES[place], "stat", "-c", "%u", "/tmp/.X11-unix"], capture_output=True, text=True, timeout=30)
    assert out.stdout.strip() == "0", (out.stdout, out.stderr)


@test
def a_series_folder_named_on_the_command_line_is_made():
    """spec: DEV-199. A missing --series folder made every run end without a result."""
    import types

    with Tmp() as tmp:
        a = types.SimpleNamespace(deadline=None, run_root=None, run_dir=None, state_dir=tmp, data=None, series=os.path.join(tmp, "s", "deep"), trial=False, cmd="run", points="A1", stage=None, prefilled=None, tool=[])
        orig = memory.use_prepared_tex, memory.use_prefilled, memory.runenv.refuse_volatile
        memory.use_prepared_tex = memory.use_prefilled = lambda *x: None
        memory.runenv.refuse_volatile = lambda p: None
        try:
            memory.prepare(a)
        finally:
            memory.use_prepared_tex, memory.use_prefilled, memory.runenv.refuse_volatile = orig
        assert os.path.isdir(a.series)


@test
def the_joint_profile_that_the_harness_fills_carries_the_marker_of_ui_env():
    """spec: DEV-199. ui-env.sh refuses a --profile folder that is not empty and has no marker: no F or G point started."""
    import jointrun

    with open(os.path.join(memory.ROOT, "tests", "ui-env", "ui-env.sh")) as f:
        assert f'PROFILE_MARKER="{jointrun.PROFILE_MARKER}"' in f.read()
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "jointrun.py")) as f:
        s = f.read()
    body = s[s.index("def prepare(env):"):s.index("def tex_options(")]
    assert body.index("os.makedirs(env.profile") < body.index("open(os.path.join(env.profile, PROFILE_MARKER)") < body.index("merge_keyring(")


@test
def a_joint_point_of_the_dry_run_has_time_for_six_kinds_and_two_views():
    """spec: DEV-199. F1 ended as longer-than 300 s while it was still working."""
    cfg = memory.load_cfg()
    _, small = memory.apply_dry(cfg, memory.select(cfg, None, None))
    by = {p["id"]: p for p in small}
    assert by["F1"]["stop_s"] == by["G1"]["stop_s"] == 900 and "stop_s" not in by["C1-medium"]
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "jointrun.py")) as f:
        assert 'env.p.get("stop_s", env.cfg["run"]["stop_s"])' in f.read()


@test
def the_matrix_watch_of_a_joint_run_counts_the_growth_from_before_the_start():
    """spec: DEV-216. Without it a small account that is stored before the first sample is never done."""
    import jointrun
    from selftests_last import acct_env

    with Tmp() as tmp:
        _, env = acct_env(tmp)
        env.plan = {"parts": {"matrix": {"sign": "quiet", "count": 5}}}
        env.base_rows = 10
        w = jointrun.watches_for(env, False)["matrix"]
        for t in range(0, 400, 10):
            w.feed(t, 0.0, 500)
        assert w.base == 10 and w.quiet()


@test
def the_cores_of_an_export_are_set_before_the_shell_of_the_group_runs():
    """spec: DEV-218. H2 and H3 failed: the first look found the group's shell, still with all cores."""
    import runone

    argv = runone.export_argv(["shale", "export"], "0,2", "/sys/fs/cgroup/g")
    assert argv[:4] == ["taskset", "-c", "0,2", "sh"] and argv[-2:] == ["shale", "export"]
    assert runone.export_argv(["shale"], None, None) == ["shale"]


@test
def a_restart_of_a_joint_run_is_done_at_once_when_the_stores_grow_by_nothing():
    """spec: DEV-216. Every kind has what the first sync fetched: no watch may wait for growth, or the restart runs to the stop time."""
    import jointrun
    from selftests_last import acct_env

    with Tmp() as tmp:
        _, env = acct_env(tmp)
        parts = {"mail": "mail-index", "mastodon": "posts-index", "zammad": "notes", "calendar": "server-log", "forgejo": "server-log", "matrix": "quiet"}
        env.plan = {"parts": {k: {"sign": s, "count": 100, "patterns": ["x"]} for k, s in parts.items()}}
        watches = jointrun.watches_for(env, True)
        for kind, w in watches.items():
            w.proof = True
            for t in range(0, 700, 10):
                w.feed(t, 0.0, 5000, w.kind_expect["count"] if parts[kind] in ("mail-index", "posts-index", "notes") else None)
            assert w.state() == "done", (kind, w.state())


@test
def the_runtime_folder_of_kwin_is_short_whatever_the_run_folder_is_and_goes_at_the_stop():
    """spec: DEV-218. H4: below a long run folder Xwayland did not start."""
    import winsize

    with Tmp() as tmp:
        long = os.path.join(tmp, "x" * 90)
        r = winsize.Rig("kwin", long, net=False)
        run = r.base_env()["XDG_RUNTIME_DIR"]
        assert len(run) < 40 and os.stat(run).st_mode & 0o777 == 0o700, run
        r.stop_all()
        assert not os.path.exists(run)
        assert winsize.Rig("xvfb", long, net=False).base_env()["XDG_RUNTIME_DIR"] == os.path.join(long, "runtime")


@test
def a_run_of_a_window_removes_the_short_runtime_folder_of_kwin():
    """spec: DEV-199. runone stops its processes by its register, not by the rig: the folder of /tmp stayed."""
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "runone.py")) as f:
        text = f.read()
    assert text.index("env.reg.stop_all(") < text.index("env.rig.remove_runtime()")


@test
def a_record_refused_for_the_name_of_the_owner_is_kept_and_does_not_end_the_stage():
    """spec: DEV-203. H4: a disturbance held the name of the owner's home, the refusal named it too, and the append failed a second time: the stage ended."""
    import getpass

    import memdata
    import memory
    from selftests import sample_record

    with Tmp() as tmp:
        path = os.path.join(tmp, "d.jsonl")
        r = sample_record()
        r["disturbances"] = [f"processes skipped: HOME {getpass.getuser()} is outside the run folder"]
        memory.safe_append(path, r)
        kept = memdata.load(path)
        assert kept[0]["outcome"] == "failed" and getpass.getuser() not in open(path).read()
