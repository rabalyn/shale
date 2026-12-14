//! What the sandbox of the LaTeX add-on's helper really keeps (EXT-269, the owner decision of 2026-12-14, ADR-0078): the policy the host builds for the helper of a `latex` engine
//! (`ProcessLauncher::policy` over `Confinement::latex`, the one the helper's process is started under) is applied by the real Landlock sandbox to a probe, and the probe
//! is refused what the claim says it cannot reach. The claim has three parts: it **reads** only the TeX installation, the font cache and the export's input folder; it **writes** only its
//! scratch and output folders; it has **no network**. A shell is the probe (its builtins read and write through the shell's own redirections), started through [`crate::program::confined`] like the
//! helper, so the policy is the same one. Linux only (Landlock); a kernel without it skips, as `sandbox::policies_tests::real` does.
#![cfg(target_os = "linux")]

use super::folder::{Confinement, InputFolder};
use crate::proc_run;
use crate::sandbox::Policy;
use shale_source_protocol::LatexOptions;
use std::path::{Path, PathBuf};
use std::time::Duration;
use test_dir::TestDir;

const ADDON: &str = "latex";

/// The places of one run, with a file in each place and one outside every place.
struct Rig {
    _dir: TestDir,
    _folder: InputFolder,
    policy: Policy,
    input: PathBuf,
    output: PathBuf,
    scratch: PathBuf,
    tree: PathBuf,
    outside: PathBuf,
}

fn rig(tag: &str) -> Rig {
    let dir = TestDir::new(tag);
    let mut folder = InputFolder::create(&dir.join("data")).unwrap().with_scratch().unwrap();
    folder.put_text("main.tex", b"SHALE-INPUT\n").unwrap();
    let (tree, bin, outside) = (dir.join("texmf"), dir.join("tex-bin"), dir.join("outside"));
    for d in [&tree, &bin, &outside] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(tree.join("tree.txt"), b"SHALE-TREE\n").unwrap();
    std::fs::write(outside.join("secret.txt"), b"SHALE-SECRET\n").unwrap();
    let latex = LatexOptions { tex_trees: vec![tree.display().to_string()], ..LatexOptions::new(&bin.display().to_string()) };
    let c = Confinement::latex(folder.dirs(), crate::pdf::tex::confine::engine_read(&latex));
    let mut launcher = crate::extension::launch::ProcessLauncher::new(ADDON, PathBuf::from("shale-source-testengine"), dir.join("data")).unwrap().capabilities(c.capabilities);
    for read in c.read {
        launcher = launcher.reads(read);
    }
    for write in c.write {
        launcher = launcher.writes(write);
    }
    let policy = launcher.policy(&dir.join("data").join("work"));
    let absolute = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
    let dirs = folder.dirs();
    let (input, output, scratch) = (absolute(dirs.input()), absolute(dirs.output()), absolute(dirs.scratch()));
    Rig { _dir: dir, _folder: folder, policy, input, output, scratch, tree: absolute(tree), outside: absolute(outside) }
}

fn landlock() -> bool {
    if !crate::sandbox::support().files {
        eprintln!("skipping: this kernel has no Landlock");
    }
    crate::sandbox::support().files
}

/// Whether `path` is inside one of `set` (both made canonical, so a link or `/tmp` against `/private/tmp` does not hide it).
fn inside(set: &[PathBuf], path: &Path) -> bool {
    let path = crate::known_vaults::canonical(path);
    set.iter().any(|p| path.starts_with(crate::known_vaults::canonical(p)))
}

/// Runs the shell `script` with `args` under `policy`; what it printed.
fn probe(policy: &Policy, cwd: &Path, script: &str, args: &[&Path]) -> String {
    let mut cmd = crate::program::confined("/bin/sh", policy);
    cmd.arg("-c").arg(script).arg("sh").args(args).current_dir(cwd);
    let run = proc_run::run(cmd, Duration::from_secs(60), None, |_| {}).unwrap();
    run.tail_text()
}

/// Which of `files` the confined shell could read: the lines `R:<file>:<first line>` of the answer.
fn readable(r: &Rig, files: &[&Path]) -> Vec<String> {
    let script = r#"for f in "$@"; do if read -r l < "$f"; then echo "R:$l"; else echo "D"; fi; done"#;
    let out = probe(&r.policy, &r.scratch, script, files);
    out.lines().filter(|l| *l == "D" || l.starts_with("R:")).map(String::from).collect()
}

/// Which of `files` the confined shell could create: `W` or `N` per file, in order.
fn writable(r: &Rig, files: &[&Path]) -> Vec<String> {
    let script = r#"for f in "$@"; do if echo x > "$f"; then echo "W"; else echo "N"; fi; done 2>/dev/null"#;
    let out = probe(&r.policy, &r.scratch, script, files);
    out.lines().filter(|l| *l == "W" || *l == "N").map(String::from).collect()
}

// spec: EXT-269
#[test]
fn ext_269_the_sandbox_lets_the_latex_helper_read_the_input_the_tex_trees_and_nothing_outside() {
    if !landlock() {
        return;
    }
    let r = rig("engine-confine-read");
    let (main, tree, secret) = (r.input.join("main.tex"), r.tree.join("tree.txt"), r.outside.join("secret.txt"));
    // the test proves itself: the file outside is in no place of the policy the probe runs under, and the two allowed ones are
    assert!(!inside(&r.policy.read, &secret), "the file outside is in a read place of the policy: {:?}", r.policy.read);
    assert!(inside(&r.policy.read, &main) && inside(&r.policy.read, &tree), "the input file and the tree file are in the read set");
    let got = readable(&r, &[main.as_path(), tree.as_path(), secret.as_path()]);
    assert_eq!(got, ["R:SHALE-INPUT", "R:SHALE-TREE", "D"], "the input folder and the TeX tree are read; a file beside them is not");
}

// spec: EXT-269
#[test]
fn ext_269_the_sandbox_lets_the_latex_helper_write_its_scratch_and_output_folders_and_nothing_else() {
    if !landlock() {
        return;
    }
    let r = rig("engine-confine-write");
    let files = [r.scratch.join("a.aux"), r.output.join("out.pdf"), r.input.join("main.tex"), r.input.join("new.tex"), r.tree.join("new.sty"), r.outside.join("leak.txt")];
    // the files that must stay unwritten are in no write place of the policy the probe runs under, the two others are
    assert!(files[..2].iter().all(|f| inside(&r.policy.write, f)) && !files[2..].iter().any(|f| inside(&r.policy.write, f)), "write set: {:?}", r.policy.write);
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    assert_eq!(writable(&r, &refs), ["W", "W", "N", "N", "N", "N"], "scratch and output are written; the input folder (a file in it or a new one), the TeX tree and a folder outside are not (the first two in the same run are the control)");
    assert!(files[0].is_file() && files[1].is_file() && !files[5].exists());
    assert_eq!(std::fs::read(&files[2]).unwrap(), b"SHALE-INPUT\n", "the input file is as it was");
}

// spec: EXT-269
#[test]
fn ext_269_the_sandbox_gives_the_latex_helper_no_network_and_a_listener_sees_no_connection() {
    if !landlock() || !crate::sandbox::support().network {
        eprintln!("skipping: this kernel cannot refuse the network");
        return;
    }
    let Some(curl) = crate::program::find_in("curl", &crate::program::search_dirs(&[])) else {
        eprintln!("skipping: curl is not installed here");
        return;
    };
    let r = rig("engine-confine-net");
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    // the control: the listener takes a connection from outside the sandbox (so a refusal below is the sandbox's), and it is taken off the queue
    drop(std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap());
    listener.accept().expect("the control connection is queued");
    let mut cmd = crate::program::confined(&curl, &r.policy);
    cmd.args(["-sS", "-4", &url]).current_dir(&r.scratch);
    let run = proc_run::run(cmd, Duration::from_secs(60), None, |_| {}).unwrap();
    assert!(!run.success(), "the connection is refused: {run:?}");
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock, "the listener saw no connection from the sandbox");
}
