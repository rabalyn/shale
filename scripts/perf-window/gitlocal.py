"""A local git remote and the answer to "Use git sync?" for a measured vault (#1448, #1668), shared by perf-window and perf-memory. No network."""
import hashlib
import json
import os
import subprocess

SAFE_PATH = "/usr/local/bin:/usr/bin:/bin"
GIT_ENV = {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_TERMINAL_PROMPT": "0", "PATH": SAFE_PATH}


def local_remote(run_dir, vault):
    """A bare repository in the run folder as the vault's `origin` (an absolute folder path is a valid remote, SYNC-004), holding the vault's history already: a first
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


def committed_files(run_dir, since, tip):
    """The files the commits `since..tip` of the bare remote changed."""
    out = subprocess.run(["git", "--git-dir", os.path.join(run_dir, "remote.git"), "log", "--format=", "--name-only", "-z", f"{since}..{tip}"], capture_output=True, text=True, env={**GIT_ENV, "HOME": run_dir}, check=True)
    return [x.strip("\n") for x in out.stdout.split("\0") if x.strip("\n")]


def trust_repo(data_dir, vault, as_path=None, trusted=True):
    """The answer "Use git sync" (or, with `trusted=False`, "do not") for the vault's `.git`, as Shale stores it (SYNC-076, src/git/known.rs): `<data>/shale/git-trust/<sha256 of the
    canonical path, 16 bytes in hex>.json` = path, identity of `.git` (`unix:<dev>:<inode>`), trusted, and the digest of the risky settings
    (SHA-256 of the empty list: a repository made by `git init` with a remote has none). Without it Shale asks and runs no sync."""
    path = as_path or os.path.realpath(vault)  # `as_path`: where Shale sees the vault (`/vault` in a container); the identity of `.git` is read where the harness sees it
    st = os.stat(os.path.join(vault, ".git"))
    folder = os.path.join(data_dir, "shale", "git-trust")
    os.makedirs(folder, exist_ok=True)
    name = hashlib.sha256(path.encode()).hexdigest()[:32]
    with open(os.path.join(folder, name + ".json"), "w") as f:
        json.dump({"path": path, "git": f"unix:{st.st_dev}:{st.st_ino}", "trusted": trusted, "risk": hashlib.sha256(b"").hexdigest()}, f)
