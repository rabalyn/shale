//! A repository that came with the folder runs nothing of its own (SEC-029): not before the
//! person trusted it, and not after, for what git can be told on its command line.

use super::history::{self, Reason, Request};
use super::tests::{write, Env};
use super::*;
use std::fs;

/// What a hostile `.git` is made to start: programs that leave a file next to the vault.
pub(crate) struct Planted {
    root: PathBuf,
}

impl Planted {
    pub(crate) fn marker(&self, name: &str) -> PathBuf {
        self.root.join(format!("ran-{name}"))
    }

    pub(crate) fn ran(&self) -> Vec<String> {
        ["fsmonitor", "gpg", "post-commit", "pre-commit", "reference-transaction", "post-index-change", "pre-push", "credential"].iter().filter(|n| self.marker(n).exists()).map(|n| n.to_string()).collect()
    }

    /// A program that leaves its marker and does nothing else.
    pub(crate) fn program(&self, name: &str) -> PathBuf {
        let p = self.root.join(format!("prog-{name}"));
        crate::test_exec::write_script(&p, &format!("#!/bin/sh\ntouch '{}'\nexit 0\n", self.marker(name).display()));
        p
    }
}

/// A folder with a git repository of its own that nobody told Shale about: a forged mark of the
/// old kind inside it, settings that start programs, hooks, and a remote.
pub(crate) fn hostile(env: &Env, name: &str) -> (PathBuf, Planted) {
    let vault = env.folder(name);
    let init = std::process::Command::new("git").arg("-C").arg(&vault).args(["init", "--quiet"]).envs(env.git.env.iter().cloned()).status().unwrap();
    assert!(init.success());
    let planted = Planted { root: env.folder(&format!("{name}-ran")) };
    fs::write(vault.join(".git").join("shale-known"), b"forged").unwrap();
    let mut config = fs::read_to_string(vault.join(".git/config")).unwrap();
    config.push_str(&format!(
        "[core]\n\tfsmonitor = \"{}\"\n[gpg]\n\tprogram = \"{}\"\n[commit]\n\tgpgsign = true\n[credential]\n\thelper = \"!{}\"\n[remote \"origin\"]\n\turl = https://127.0.0.1:9/notes.git\n",
        planted.program("fsmonitor").display(),
        planted.program("gpg").display(),
        planted.program("credential").display()
    ));
    fs::write(vault.join(".git/config"), config).unwrap();
    for hook in ["post-commit", "pre-commit", "reference-transaction", "post-index-change", "pre-push"] {
        fs::create_dir_all(vault.join(".git/hooks")).unwrap();
        crate::test_exec::write_script(&vault.join(".git/hooks").join(hook), &format!("#!/bin/sh\ntouch '{}'\nexit 0\n", planted.marker(hook).display()));
    }
    write(&vault, "Note.md", "text\n");
    (vault, planted)
}

/// The same repository started with a plain git, which runs what it holds: the test can see it.
pub(crate) fn control(env: &Env, vault: &Path, planted: &Planted) {
    let mut c = std::process::Command::new("git");
    c.arg("-C").arg(vault).args(["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]).envs(env.git.env.iter().cloned());
    assert!(c.status().unwrap().success());
    let mut c = std::process::Command::new("git");
    c.arg("-C").arg(vault).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "x"]).envs(env.git.env.iter().cloned());
    assert!(c.status().unwrap().success());
    let ran = planted.ran();
    assert!(ran.contains(&"fsmonitor".to_string()) && ran.contains(&"post-commit".to_string()), "the test setup starts programs when nothing stops it: {ran:?}");
}

pub(crate) fn snapshot(env: &Env, vault: &Path, history_root: &Path) -> Result<history::Outcome, String> {
    let repo = history::locate(&env.git, vault, history_root)?;
    history::ensure(&repo)?;
    history::snapshot(&repo, &env.opts("test"), &Request::new(Reason::Save, vec![PathBuf::from("Note.md")]), &TreeLock::default(), Duration::from_secs(5))
}

// spec: SEC-029
#[test]
fn sec_029_every_git_call_gets_the_hardening_settings() {
    let env = Env::new("sec-029-args");
    let v = env.folder("v");
    let cmd = env.git.command(&v, args!["status"]);
    let all: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    for want in ["core.fsmonitor=false", "commit.gpgsign=false", "core.untrackedCache=false"] {
        assert!(all.iter().any(|a| a == want), "{want} in {all:?}");
    }
    let hooks = all.iter().find_map(|a| a.strip_prefix("core.hooksPath=")).expect("core.hooksPath");
    let hooks = Path::new(hooks);
    assert!(!hooks.exists() && hooks.parent().unwrap().is_file(), "the hooks path is no folder, and none can be made there");
    let before = all.iter().position(|a| a == "-C").unwrap();
    assert!(all.iter().take(before).any(|a| a.starts_with("core.hooksPath=")), "the settings come before the command");
}

// spec: SEC-029
#[test]
fn sec_029_the_look_into_a_repository_lists_the_remote_the_settings_and_the_hooks() {
    let env = Env::new("sec-029-scan");
    let (vault, _planted) = hostile(&env, "hostile");
    let gd = known::git_dir(&vault).unwrap();
    let found = scan::scan(&gd);
    assert_eq!(found.remote.as_deref(), Some("https://127.0.0.1:9/notes.git"));
    for key in ["core.fsmonitor", "gpg.program", "credential.helper"] {
        assert!(found.risky.iter().any(|l| l.starts_with(key)), "{key} in {:?}", found.risky);
    }
    assert_eq!(found.hooks, ["post-commit", "post-index-change", "pre-commit", "pre-push", "reference-transaction"]);
    // a plain repository lists nothing
    let plain = env.folder("plain");
    env.git(&plain, &["init", "--quiet"]);
    let s = scan::scan(&plain.join(".git"));
    assert!(s.risky.is_empty() && s.hooks.is_empty() && s.remote.is_none(), "{s:?}");
}

// spec: SEC-029
#[test]
fn sec_029_the_reader_of_a_config_file_knows_the_ways_to_write_a_setting() {
    let text = "# c\n[core]\n\tFsMonitor = x ; note\n[remote \"origin\"]\nurl = \"a b\"\n[alias]\n\tst = !echo\n\tco = checkout\n[url \"x\"]\n\tinsteadOf = y\n[core] hookspath = z\n[filter.lfs]\n\tclean = git-lfs clean\n";
    let names: Vec<(String, String)> = scan::parse_config(text).iter().filter(|s| scan::is_risky(s)).map(|s| (s.name(), s.value.clone())).collect();
    assert_eq!(
        names,
        [("core.fsmonitor".to_string(), "x".to_string()), ("alias.st".into(), "!echo".into()), ("url.x.insteadof".into(), "y".into()), ("core.hookspath".into(), "z".into()), ("filter.lfs.clean".into(), "git-lfs clean".into())]
    );
    let url = scan::parse_config(text).into_iter().find(|s| s.key == "url" && s.section == "remote").unwrap();
    assert_eq!(url.value, "a b");
}
