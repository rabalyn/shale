"""A TeX Live for the LaTeX points, copied out of the local test image once (#1448, DEV-221): `memory.py tex`.

This machine has no `lualatex` of its own, but the image `localhost/shale-tex-env:latest` (tests/tex-env: Containerfile, install-texlive.sh) holds a self-contained TeX Live in `/opt/texlive` with the
packages of assets/tex/packages.txt, the font names database built (install-texlive.sh builds it so that no compile has to) and `biber`. `prepare` copies that tree out with a container of OUR name
and label that is never started (`podman create --pull=never`, `podman cp`, `podman rm`), into the state folder on disk (`<state>/texlive`), checks it, and records which image it came from
(`<state>/texlive.json`). It never builds an image and never downloads: no image, no tree, and the message says what to do. A second call with the same image id and a tree that still checks is a no-op.

Where the tree can live (read from the source, not run): kpathsea finds its trees from the place of the program (`SELFAUTOPARENT`, texmf.cnf), and Shale itself installs its managed TeX Live to
`texlive.partial` and renames it (`src/pdf/tex/install.rs`), so a TeX Live is movable; `check` proves it for this copy (`kpsewhich -var-value SELFAUTOPARENT` must name the copy, and a lualatex
must start). The helper and the confined compile read what `kpsewhich` names as trees (`src/pdf/tex/confine.rs`, `trees`, `engine_read`), so any place works for the sandbox. The font names database
is found in the tree's `texmf-var/luatex-cache` (`shared_cache`, confine.rs): the compile works on a private copy of the cache below its scratch folder, so the tree is only read.
"""
import datetime
import json
import os
import re
import shutil

import checks
import drivers
import fence

IMAGE = "localhost/shale-tex-env:latest"
TREE_IN_IMAGE = "/opt/texlive"
PROGRAMS = ("lualatex", "biber", "kpsewhich")


class TexError(Exception):
    """The tree cannot be made or does not check: the reason, in words."""


def paths(state_dir):
    return os.path.join(state_dir, "texlive"), os.path.join(state_dir, "texlive.json")


def bin_dir(root):
    """`<root>/bin/<system>` that has lualatex (the platform folder of the image's CPU); None when there is none."""
    try:
        for d in sorted(os.listdir(os.path.join(root, "bin"))):
            if os.path.isfile(os.path.join(root, "bin", d, "lualatex")):
                return os.path.join(root, "bin", d)
    except OSError:
        pass
    return None


def check(root, run):
    """Raises `TexError` unless `root` is a working TeX Live: the programs, `texmf-dist`, a font names database, a `kpsewhich` that names this very folder as its root (so it works at this place),
    a `lualatex` that starts. Returns {bin, size_bytes}. `run(cmd, env, timeout)` is the runner of programs (a test puts a fake)."""
    b = bin_dir(root)
    if not b:
        raise TexError("the tree has no bin/<system>/lualatex")
    missing = [n for n in PROGRAMS if not os.path.isfile(os.path.join(b, n))]
    if missing or not os.path.isdir(os.path.join(root, "texmf-dist")):
        raise TexError("the tree lacks " + ", ".join(missing + ([] if os.path.isdir(os.path.join(root, "texmf-dist")) else ["texmf-dist"])))
    names = os.path.join(root, "texmf-var", "luatex-cache", "generic", "names")
    if not (os.path.isdir(names) and any(f.startswith("luaotfload-names") for f in os.listdir(names))):
        raise TexError("the tree has no font names database (texmf-var/luatex-cache/generic/names): every compile would build it")
    env = {"PATH": b + ":/usr/bin:/bin", "HOME": os.path.join(root, ".no-home")}
    rc, out, err = run([os.path.join(b, "kpsewhich"), "-var-value", "SELFAUTOPARENT"], env, 60)
    if rc != 0 or os.path.realpath(out.strip()) != os.path.realpath(root):
        raise TexError(f"kpsewhich names {out.strip() or err.strip()[-80:] or 'nothing'} as the root of the tree, not the folder it was copied to: it does not work at this place")
    rc, out, err = run([os.path.join(b, "lualatex"), "--version"], env, 60)
    if rc != 0 or "LuaTeX" not in out:
        raise TexError("lualatex does not start from the copied tree: " + err.strip()[-120:])
    return {"bin": os.path.relpath(b, root), "size_bytes": drivers.dir_size(root)}


def current(state_dir, image_id, run):
    """The recorded meta when the tree is there for this image and still checks, else None."""
    root, meta = paths(state_dir)
    try:
        with open(meta, encoding="utf-8") as f:
            m = json.load(f)
        if m.get("image_id") == image_id:
            check(root, run)
            return m
    except (OSError, ValueError, TexError):
        pass
    return None


def prepare(state_dir, run, podman="podman", image=IMAGE, say=print, token="tex"):
    """Copies the tree out of `image` into `<state>/texlive` (once: a second call with the same image says so and changes nothing). Returns the meta. `TexError` with the reason."""
    rc, out, _ = run([podman, "image", "inspect", "--format", "{{.Id}}", image], None, 60)
    image_id = out.strip()
    if rc != 0 or not image_id:
        raise TexError(f"the image {image} is not here, and this command never builds or downloads one: build it with tests/tex-env/tex-env.sh build (or give --image NAME of an image that has {TREE_IN_IMAGE})")
    have = current(state_dir, image_id, run)
    if have:
        say(f"the TeX Live of {image} ({image_id[:12]}) is in {paths(state_dir)[0]} already ({have['size_bytes'] // 2**20} MB); nothing to do")
        return have
    root, meta = paths(state_dir)
    partial = root + ".partial"
    name = f"{fence.NAME_PREFIX}{token}-{os.getpid()}"
    for old in (partial,):
        shutil.rmtree(old, ignore_errors=True)
    rc, _, err = run([podman, "create", "--pull=never", "--name", name, "--label", f"{fence.LABEL}={token}", image, "/bin/true"], None, 120)
    if rc != 0:
        raise TexError("the container for copying could not be made: " + err.strip()[-160:])
    try:
        rc, _, err = run([podman, "cp", f"{name}:{TREE_IN_IMAGE}", partial], None, 3600)
        if rc != 0:
            raise TexError(f"copying {TREE_IN_IMAGE} out of the image failed: " + err.strip()[-160:])
    finally:
        run([podman, "rm", "-f", "-t", "0", name], None, 120)
    found = partial if bin_dir(partial) else os.path.join(partial, "texlive") if bin_dir(os.path.join(partial, "texlive")) else None
    if not found:
        shutil.rmtree(partial, ignore_errors=True)
        raise TexError(f"the copy has no bin/<system>/lualatex: {image} has no TeX Live in {TREE_IN_IMAGE}")
    try:
        info = check(found, run)
    except TexError:
        shutil.rmtree(partial, ignore_errors=True)
        raise
    shutil.rmtree(root, ignore_errors=True)
    os.replace(found, root)
    if found != partial:
        shutil.rmtree(partial, ignore_errors=True)
    meta_data = {"image": image, "image_id": image_id, "size_bytes": info["size_bytes"], "bin": info["bin"], "date": datetime.date.today().isoformat(), "source": TREE_IN_IMAGE}
    with open(meta + ".tmp", "w", encoding="utf-8") as f:
        json.dump(meta_data, f, indent=1, sort_keys=True)
    os.replace(meta + ".tmp", meta)
    say(f"copied the TeX Live of {image} ({image_id[:12]}) to {root}: {info['size_bytes'] // 2**20} MB, programs in {info['bin']}")
    return meta_data


def tool_dir(state_dir):
    """The folder of the prepared tree's programs (what `--tool lualatex=` takes), or None when `memory.py tex` has not been run."""
    root, meta = paths(state_dir)
    b = bin_dir(root)
    return b if b and os.path.isfile(meta) else None


def needs_latex(points):
    """The ids of the selected points that need a lualatex."""
    return [p["id"] for p in points if "lualatex" in p.get("needs", [])]


def main(args, run, state_dir, say=print):
    try:
        prepare(state_dir, run, args.podman, args.image, say)
    except TexError as e:
        say("memory.py: " + re.sub(r"\s+", " ", str(e)))
        return 1
    return 0

