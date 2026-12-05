//! What the core git service knows about git hosts, for every feature that talks to one (EXT-070,
//! EXT-093): the servers (`provider`), listing and creating repositories (`api`), SSH keys (`ssh`)
//! and host keys (`hostkey`), what a remote holds and the words for a failed or finished sync
//! (`test_sync`), and why a sign-in failed (`diagnose`, SYNC-077...). The git sync add-on's wizard and
//! the site publish both stand on them; neither draws UI from here.

pub mod api;
pub mod diagnose;
pub mod hostkey;
pub mod provider;
pub mod ssh;
pub mod test_sync;

// Linux only: its keyring is a pretend `secret-tool`, the one backend a separate process can fake.
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod diagnose_tests;
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod forgejo_fixture_tests;

/// Tests: a hermetic git (no user or system configuration, branch `main`, no git-lfs) for a test folder.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn ui_git(_root: &std::path::Path) -> crate::git::Git {
    use crate::git::Git;
    let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v))).collect() };
    crate::git::hide_lfs(&mut git);
    git
}
