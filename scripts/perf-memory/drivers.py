"""What the harness does for a measuring point (#1448, DEV-202, DEV-204): vaults, profile, Shale in the private display, the work of the point.

Used by memory.py, inside `unshare -rn` and under the test lock. The work is done like this:
  * settle / settle-open (A, B): Shale on a copy of the vault, one ordinary note open, then the settled value; A5 and A6 then open the
    note `Bilderwand` (many pictures) and settle again (phase `picture-note-open`). B switches one feature on in the settings file as
    Shale stores it (`enabled_addons`, DEV-204) with its helper beside the Shale binary (where a shipped helper is found, EXT-083).
  * export (D1-D6): the command line `shale export pdf|docx` as a second root of the sampler, not the window's export dialog:
    the export is `Placement::Cli` (it runs in the command's own process, src/cli/table.rs), so the dialog and the command run the
    same code, and the dialog's buttons cannot be found from outside without running Shale.
  * video (D7, D8): a clip made by the local ffmpeg at run time is shown by the note `Video`; playing is judged by an ffmpeg process.
  * tabs (D9, D10) and graph (D11-D13): the tabs are written into `.shale/state.json` before the start (NAV-026, NAV-044) and Shale restores them;
    the graph tab carries the switch `show_all` (LINK-029, SavedGraph), so the limit of 500 nodes and all nodes are two rows each. For tabs every
    restored tab is also shown once with Ctrl+PageDown. After the work the harness checks that it happened (Shale's own state file, the output file,
    an ffmpeg process, the push to the remote) and takes pictures of the display for the dry run.
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, os.path.join(ROOT, "scripts", "perf-window"))
import measure  # noqa: E402  (the window rig: Rig, xr_run, build_xrig, keysym)
import winsize  # noqa: E402


ADDON_POINTS = ("typst", "latex", "xwiki", "dokuwiki", "caldav", "zammad", "forge", "matrix")
ACCOUNT_DRIVERS = ("acct-sync", "acct-cli", "acct-archive", "acct-joint")
# where the one-run process of a driver runs (DEV-209): the old drivers under `unshare -rn` (no network, the PSS of the undumpable Shale is readable there), the account
# drivers under `podman unshare` (the container of ui-env lies in a child user namespace of it, and podman works inside it)
# `unshare-kwin` (H4): kwin starts its Xwayland only when /tmp/.X11-unix belongs to root or to it, and the machine's folder of root is nobody's in a user namespace: a folder of its own
PLACES = {"unshare": ["unshare", "-rn"], "podman": ["podman", "unshare"],
          "unshare-kwin": ["unshare", "-rnm", "sh", "-c", 'mount -t tmpfs -o mode=1777 tmpfs /tmp/.X11-unix && exec "$@"', "sh"]}
SAFE_PATH = "/usr/local/bin:/usr/bin:/bin"
EDITOR_BODY = (700, 330)  # the body of the editor in the 1360 x 840 window (scenarios_ui.EDITOR_BODY)
GRAPH_BUTTON = (22, 207)  # the ribbon's graph button of the 1360 x 840 window (scenarios_ui.RIBBON)
GIT_ENV = {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_TERMINAL_PROMPT": "0", "PATH": SAFE_PATH}


class Skipped(Exception):
    """The point cannot be measured here: the reason becomes the record's reason."""


def place_of(p):
    """The namespace the run of this point's driver is made in: `unshare` (the old drivers; `unshare-kwin` with a window of kwin) or `podman` (the account drivers)."""
    if p["driver"] in ACCOUNT_DRIVERS:
        return "podman"
    return "unshare-kwin" if p.get("display") == "kwin" else "unshare"


def point_addons(p):
    """The add-on ids whose helper the point needs: the feature of a B point, the engine of an export and the add-ons of an account point."""
    return [x for x in (p.get("feature"), p.get("engine"), *p.get("addons", [])) if x in ADDON_POINTS]


def find_tool(name, tools, search_path=SAFE_PATH):
    """The folder of program `name`: from `--tool name=FILE_OR_FOLDER`, else the harness's own explicit PATH; None when it is not there."""
    given = tools.get(name)
    if given:
        path = given if os.path.isfile(given) else os.path.join(given, name)
        return os.path.dirname(path) if os.access(path, os.X_OK) and os.path.isfile(path) else None
    found = shutil.which(name, path=search_path)
    return os.path.dirname(found) if found else None


def missing_needs(p, addons_dir, tools, search_path=SAFE_PATH):
    """Why the point cannot run here (empty: it can). Nothing is ever downloaded."""
    why = []
    for add in sorted(set(point_addons(p)) | {n for n in p.get("needs", []) if n in ADDON_POINTS}):
        if not addons_dir or not os.path.isfile(os.path.join(addons_dir, f"shale-source-{add}")):
            why.append(f"the {add} add-on helper (shale-source-{add}) is not in the --addons folder")
    for name in p.get("needs", []):
        if name not in ADDON_POINTS and find_tool(name, tools, search_path) is None:
            why.append(f"{name} was not found (give --tool {name}=PATH; nothing is downloaded)")
    return why


# ---------------------------------------------------------------- vaults


def vault_args(p, run):
    """The arguments of make-vault.py for a point: the same words give the same vault."""
    notes = p["notes"]
    args = ["--notes", str(notes), "--links", str(int(notes * run["links_per_note"])), "--seed", str(run["vault_seed"])]
    for key, flag in (("pictures", "--pictures"), ("pdfs", "--pdfs"), ("book_pages", "--book-pages"), ("book_pictures", "--book-pictures")):
        if p.get(key):
            args += [flag, str(p[key])]
    if p.get("feature") == "git" or p.get("git"):
        args.append("--repo")
    return args


def make_vault(folders, args):
    """A vault made by scripts/perf-window/make-vault.py in a new folder of the harness: its path."""
    dest = folders.make()
    vault = os.path.join(dest, "vault")
    subprocess.run([sys.executable, os.path.join(ROOT, "scripts", "perf-window", "make-vault.py"), vault] + args, check=True, stdout=subprocess.DEVNULL, env={**GIT_ENV, "HOME": dest})
    return vault


def copy_tree(src, dst):
    subprocess.run(["cp", "-a", "--reflink=auto", src, dst], check=True)


def vault_key(args):
    return hashlib.sha256("\0".join(args).encode()).hexdigest()[:12]


# ---------------------------------------------------------------- the profile and the programs of a run


def config_text(p):
    """The settings file of the private profile, as Shale stores it: the add-ons that are switched on, and the system TeX for LaTeX."""
    lines = []
    ids = sorted(set(point_addons(p)))
    if ids:
        lines.append("enabled_addons = [" + ", ".join(f'"{i}"' for i in ids) + "]")
    if p.get("engine") == "latex":
        lines += ["", "[tex]", 'engine = "System"']
    return "\n".join(lines) + "\n" if lines else ""


def install_bin(run_dir, binary, addons_dir, p):
    """`<run>/bin/shale` (a copy: the program is found by its own folder) and, beside it, the helpers of the point with their files:
    `shale-source-<id>`, `shale-source-<id>.toml` and `shale-source-<id>.<dir>` (EXT-083, EXT-106, EXT-272). Returns the path of shale."""
    bin_dir = os.path.join(run_dir, "bin")
    os.makedirs(bin_dir)
    shale = os.path.join(bin_dir, "shale")
    copy_tree(binary, shale)
    for add in sorted(set(point_addons(p))):
        for name in sorted(os.listdir(addons_dir)):
            if name == f"shale-source-{add}" or name.startswith(f"shale-source-{add}."):
                copy_tree(os.path.join(addons_dir, name), os.path.join(bin_dir, name))
    return shale


def write_profile(run_dir, p):
    """The settings file in the private XDG_CONFIG_HOME (mode 0600) when the point needs one."""
    text = config_text(p)
    if text:
        folder = os.path.join(run_dir, "config", "shale")
        os.makedirs(folder, exist_ok=True)
        path = os.path.join(folder, "config.toml")
        with open(path, "w") as f:
            f.write(text)
        os.chmod(path, 0o600)


def local_remote(run_dir, vault):
    """B1: a bare repository in the run folder as the vault's `origin` (an absolute folder path is a valid remote, SYNC-004), holding the vault's history already: a first
    push of the whole generated vault is stopped by Shale's check for personal data (SYNC-092), as it should be. The tip that was put there."""
    remote = os.path.join(run_dir, "remote.git")
    env = {**GIT_ENV, "HOME": run_dir}
    subprocess.run(["git", "init", "-q", "--bare", "-b", "main", remote], check=True, env=env)
    if subprocess.run(["git", "-C", vault, "remote", "add", "origin", remote], env=env, capture_output=True).returncode != 0:  # a vault that was kept from an earlier run has an origin already
        subprocess.run(["git", "-C", vault, "remote", "set-url", "origin", remote], check=True, env=env)
    if subprocess.run(["git", "-C", vault, "rev-parse", "-q", "--verify", "HEAD"], env=env, capture_output=True).returncode == 0:  # a vault without a commit has nothing to put there
        subprocess.run(["git", "-C", vault, "push", "-q", "--set-upstream", "origin", "HEAD:main"], check=True, env=env)
    return remote_tip(run_dir)


def remote_tip(run_dir):
    """The commit of `main` in the run's bare remote ("" when it has none)."""
    out = subprocess.run(["git", "--git-dir", os.path.join(run_dir, "remote.git"), "rev-parse", "-q", "--verify", "refs/heads/main"], capture_output=True, text=True, env={**GIT_ENV, "HOME": run_dir})
    return out.stdout.strip()


def dir_size(path):
    """Bytes below a folder, links not followed."""
    total = 0
    for dp, dn, fn in os.walk(path, followlinks=False):
        for f in fn:
            try:
                total += os.lstat(os.path.join(dp, f)).st_size
            except OSError:
                pass
    return total


def profile_sizes(run_dir):
    """The disk size of the parts of the profile and the vault, by name only."""
    parts = {n: dir_size(os.path.join(run_dir, n)) for n in ("home", "config", "data", "cache", "state", "tmp", "vault")}
    return {"parts_bytes": parts}


# ---------------------------------------------------------------- the window


def type_lines(text, t0):
    """xrig lines that type `text` from time t0 (ms), 45 ms apart."""
    return [f"{t0 + 45 * i} K {measure.keysym(ch):x} 0" for i, ch in enumerate(text)]


class Window:
    """Keys and clicks for the window of one Shale, through xrig (the rig's helper); xrig is registered as the harness's own process."""

    def __init__(self, rig, pid, run_dir, registry):
        self.rig, self.pid, self.dir, self.reg, self.n = rig, pid, run_dir, registry, 0
        self.xrig = measure.build_xrig()

    def measure(self):
        """The window's size now, `WxH` (an xrig script with no action)."""
        return winsize.size_of(self.xr([], 0, wait=15, focus=False))

    def xr(self, lines, tail=1, wait=60, focus=True):
        self.n += 1
        return measure.xr_run(self.xrig, self.rig, self.pid, self.dir, lines, tail, f"xr{self.n}", wait, focus, run=self.reg.run_infra)

    def open_note(self, stem, wait=2.5):
        """Ctrl+O, the name, Enter: the quick switcher."""
        lines = ["0 K 6f 2"] + type_lines(stem, 700)
        self.xr(lines + [f"{int(lines[-1].split()[0]) + 500} K ff0d 0"])
        time.sleep(wait)

    def next_tab(self, times):
        """Ctrl+PageDown `times` times (global.next_tab, src/keys.rs): every tab is shown once."""
        self.xr([f"{300 * i} K ff56 2" for i in range(times)] or [])
        time.sleep(1.0)

    def screenshot(self, path):
        """A small picture of the virtual display as a PNG, for a person to look at (xrig `P`, then the rig's ppm_to_png)."""
        ppm = path[:-4] + ".ppm"
        self.xr([f"0 P {ppm}"], 0, focus=False)
        if os.path.exists(ppm):
            measure.ppm_to_png(ppm, path)
            return path
        return None


# ---------------------------------------------------------------- the session state of the vault (NAV-026), the git trust, the TeX set


def write_state(vault, files, active=0, graph=None, feeds=(), views=()):
    """`<vault>/.shale/state.json` with these tabs open: note files (vault-relative, '/'), then a graph tab when `graph` is a dict of its
    switches (`{"show_all": bool}`, NAV-047, LINK-029), then a tab of a source's view per `views` entry (`{"view": "forge"}`: the key of `view_sources/builtin.rs`; the tab shows no list until a click chooses a repository, a ForgeRef is not saved), a Feeds tab per `feeds` entry (`{"account": id, "feed": "home"}`, `FeedRef`, src/social/mod.rs; version 2 of the file, src/vault_state.rs). Shale restores them on start (NAV-026, NAV-044): the one reliable way to open notes."""
    tabs = [{"file": f} for f in files] + ([{"view": "graph", "graph": dict(graph)}] if graph is not None else []) + [{"feed": dict(f)} for f in feeds] + [{"view": v} for v in views]
    state = {"version": 2, "tabs": tabs, "panes": [{"tabs": tabs, "active": min(active, max(0, len(tabs) - 1)), "weight": 1.0}], "focused_pane": 0}
    os.makedirs(os.path.join(vault, ".shale"), exist_ok=True)
    with open(os.path.join(vault, ".shale", "state.json"), "w") as f:
        json.dump(state, f)


def write_claims(vault, ids, computer="shale-ui"):
    """`addons.<id>.sync-device` in `<vault>/.shale/settings.json` (EXT-105): the computer that syncs add-on `id` in this vault, which is what adding the account in the window writes.
    Without it the scheduler runs no sync. `shale-ui` is the host name of the container of `ui-env.sh run`. The rest of the file is kept."""
    if not ids:
        return
    path = os.path.join(vault, ".shale", "settings.json")
    try:
        with open(path) as f:
            settings = json.load(f)
    except (OSError, ValueError):
        settings = {}
    for i in ids:
        settings.setdefault("addons", {}).setdefault(i, {})["sync-device"] = computer
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        json.dump(settings, f, indent=2)


def held_proposals(vault):
    """{add-on: n} of the notes the host accepted and has not written (`.shale/addon-ledger/<id>.jsonl`, EXT-289: a line `add` when a proposal is taken, a line without it when
    the note is written). After a run that ended, a non-empty answer means the run did not do its work: held for a grant, refused or never written."""
    out = {}
    folder = os.path.join(vault, ".shale", "addon-ledger")
    for name in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
        if not name.endswith(".jsonl"):
            continue
        held = set()
        with open(os.path.join(folder, name), errors="replace") as f:
            for line in f:
                try:
                    x = json.loads(line)
                    key = (x["a"], x.get("f", ""), x["i"])
                except (ValueError, KeyError, TypeError):
                    continue  # a line torn by the stop of Shale
                held.add(key) if x.get("add") else held.discard(key)
        if held:
            out[name[: -len(".jsonl")]] = len(held)
    return out


def archived_messages(vault):
    """The messages in the chat notes below any folder `Chat` of the vault: the sum of `messages:` of their front matter (CHAT-400)."""
    total = 0
    for dp, dn, fn in os.walk(vault):
        dn[:] = [d for d in dn if d not in (".shale", ".git")]
        if "Chat" not in os.path.relpath(dp, vault).split(os.sep):
            continue
        for name in fn:
            if name.endswith(".md"):
                with open(os.path.join(dp, name), errors="replace") as f:
                    m = re.search(r"^messages: (\d+)$", f.read(4096), re.M)
                total += int(m.group(1)) if m else 0
    return total


def write_grants(vault, ids):
    """`addon_grants.<id>.folders` in `<vault>/.shale/settings.json` (EXT-033, EXT-120): what "Allow" writes. Without it the add-on's notes are accepted and held, so no note
    is written and the run measures a waiting queue. The grant covers the addons folder of the generated vault. The rest of the file is kept."""
    if not ids:
        return
    path = os.path.join(vault, ".shale", "settings.json")
    try:
        with open(path) as f:
            settings = json.load(f)
    except (OSError, ValueError):
        settings = {}
    for i in ids:
        settings.setdefault("addon_grants", {})[i] = {"folders": ["addons"]}
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        json.dump(settings, f, indent=2)


def write_requires(vault, ids):
    """`ids` in the `requires` list of `<vault>/.shale/settings.json` (EXT-088), the rest of the file kept: a vault in which these add-ons have been used. The ribbon icon of the forge view
    is drawn only in such a vault (FRG-301), and the start that finds the places of its clicks comes before anything has recorded it."""
    if not ids:
        return
    path = os.path.join(vault, ".shale", "settings.json")
    try:
        with open(path) as f:
            settings = json.load(f)
    except (OSError, ValueError):
        settings = {}
    settings["requires"] = sorted(set(settings.get("requires", [])) | set(ids))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        json.dump(settings, f)


def read_state(vault):
    """(the files of the first pane's tabs, its view tabs, its active index) from state.json as Shale wrote it, or None."""
    try:
        with open(os.path.join(vault, ".shale", "state.json")) as f:
            pane = json.load(f)["panes"][0]
    except (OSError, ValueError, KeyError, IndexError):
        return None
    tabs = pane.get("tabs", [])
    return [t["file"] for t in tabs if "file" in t], [t["view"] for t in tabs if "view" in t], pane.get("active", 0)


def note_files(vault, n):
    """The first n notes of the vault (vault-relative, sorted, '/'), without the add-on folders and the special notes of the points."""
    out = []
    for dp, dn, fn in os.walk(vault):
        dn[:] = sorted(d for d in dn if not d.startswith(".") and d not in ("addons", "templates", "Anhang", "Buch", "Video"))
        for f in sorted(fn):
            if f.endswith(".md") and not f.startswith(("Bilderwand", "Dokumente", "Buch", "Video")):
                out.append(os.path.relpath(os.path.join(dp, f), vault).replace(os.sep, "/"))
                if len(out) >= n:
                    return out
    return out


def trust_repo(data_dir, vault, as_path=None):
    """The answer "Use git sync" for the vault's `.git`, as Shale stores it (SYNC-076, src/git/known.rs): `<data>/shale/git-trust/<sha256 of the
    canonical path, 16 bytes in hex>.json` = path, identity of `.git` (`unix:<dev>:<inode>`), trusted, and the digest of the risky settings
    (SHA-256 of the empty list: a repository made by `git init` with a remote has none). Without it Shale asks and runs no sync."""
    path = as_path or os.path.realpath(vault)  # `as_path`: where Shale sees the vault (`/vault` in a container); the identity of `.git` is read where the harness sees it
    st = os.stat(os.path.join(vault, ".git"))
    folder = os.path.join(data_dir, "shale", "git-trust")
    os.makedirs(folder, exist_ok=True)
    name = hashlib.sha256(path.encode()).hexdigest()[:32]
    with open(os.path.join(folder, name + ".json"), "w") as f:
        json.dump({"path": path, "git": f"unix:{st.st_dev}:{st.st_ino}", "trusted": True, "risk": hashlib.sha256(b"").hexdigest()}, f)


def install_tex_set(vault):
    """Shale's own thesis set "Thesis (KOMA-Script)" (TEX-051; class scrbook) in the place a set lives, `templates/tex/thesis/` (TEX-005),
    from the assets of this checkout: `tex/shale-thesis.sty`, `kinds/thesis-book.toml` and `thesis-report.toml`, `set.toml`, `settings.toml`.
    The export is then `--template thesis/thesis-book`. TeX Live needs the packages of `assets/tex/packages.txt` (koma-script, xcharter, roboto,
    csquotes, microtype, babel and the rest of that list) and lualatex."""
    src, dst = os.path.join(ROOT, "assets", "tex", "sets", "thesis"), os.path.join(vault, "templates", "tex", "thesis")
    shutil.copytree(src, dst)
    with open(os.path.join(dst, "set.toml"), "w") as f:
        f.write('name = "Thesis (KOMA-Script)"\nversion = "1.0"\nimported_at = "2026-12-16"\n\n[source]\nkind = "builtin"\n')
    with open(os.path.join(dst, "settings.toml"), "w") as f:
        f.write('accent = "9c"\nlanguage = "en"\ndepartment = ""\ncitation_style = "authoryear"\ntable_caption = "above"\nfigure_caption = "below"\nfont = "XCharter"\nfont_sans = "Roboto"\n')


def pick_open_note(vault):
    """The file name of one ordinary note of the vault's root with 14 to 40 lines (the generator's shape), else any root note."""
    best = None
    for name in sorted(os.listdir(vault)):
        if name.endswith(".md") and not name.startswith(("Bilder", "Dokumente", "Buch", "Video")):
            with open(os.path.join(vault, name), encoding="utf-8") as f:
                n = sum(1 for _ in f)
            if 14 <= n <= 40:
                return name
            best = best or name
    if best is None:
        raise Skipped("the vault has no ordinary note in its root to open")
    return best


# ---------------------------------------------------------------- the work of a point


def make_clip(vault, height, ffmpeg_dir, seconds=60):
    """A video made by the local ffmpeg (H.264 in MP4, 30 frames a second, test pattern) in the vault, and the note `Video` that embeds it."""
    width = height * 16 // 9
    os.makedirs(os.path.join(vault, "Video"), exist_ok=True)
    clip = os.path.join(vault, "Video", "clip.mp4")
    cmd = [os.path.join(ffmpeg_dir, "ffmpeg"), "-v", "error", "-f", "lavfi", "-i", f"testsrc2=size={width}x{height}:rate=30", "-t", str(seconds), "-c:v", "libx264", "-pix_fmt", "yuv420p", "-y", clip]
    subprocess.run(cmd, check=True, env={"PATH": SAFE_PATH}, stdin=subprocess.DEVNULL)
    with open(os.path.join(vault, "Video.md"), "w", encoding="utf-8") as f:
        f.write("# Video\n\n![[Video/clip.mp4]]\n")


def export_command(shale, vault, p, out_dir):
    """The command line of an export point: `shale export pdf <folder> -o <file> --engine …` (a book folder), or `export docx <note>`."""
    out = os.path.join(out_dir, "book.docx" if p["engine"] == "docx" else "book.pdf")
    common = ["--vault", vault, "--instance", "never", "--wait", "--replace", "-o", out]
    if p["engine"] == "docx":
        return [shale, "export", "docx", os.path.join(vault, "Buch-Einzelnote.md")] + common
    cmd = [shale, "export", "pdf", os.path.join(vault, "Buch")] + common + ["--engine", p["engine"]]
    if p.get("template"):
        cmd += ["--template", p["template"]]
    return cmd


def build_info(binary, run_dir, given):
    """Version, commit and profile of the build: as given, else `shale --version` (its first line, without a path)."""
    info = {"version": given.get("version"), "commit": given.get("commit"), "profile": given.get("profile")}
    if not info["version"]:
        try:
            out = subprocess.run([binary, "--version"], capture_output=True, text=True, timeout=30, env={"PATH": SAFE_PATH, "HOME": run_dir}).stdout.strip().splitlines()
            info["version"] = out[0][:80] if out else "unknown"
        except (OSError, subprocess.SubprocessError):
            info["version"] = "unknown"
    return {k: v or "unknown" for k, v in info.items()}


def tool_path(tools_dirs):
    """PATH of the program: the folders of the tools given, then the explicit default."""
    return ":".join(list(dict.fromkeys(tools_dirs)) + [SAFE_PATH])
