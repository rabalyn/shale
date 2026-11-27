//! `update check` (CLI-023, UPD-001, UPD-002): ask whether a newer release exists, and change nothing;
//! `update install` (CLI-033): download, verify and install it as the window's Install does.

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::update::kind::{self, Capability, InstallKind};
use crate::update::{self, check as releases, UpdateMode};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

/// How this program was installed and where a download goes (CLI-033). The real one is found from
/// the running program; a test hands over another.
#[derive(Clone, Debug)]
pub struct Installing {
    pub kind: InstallKind,
    /// the folder of the downloads (`<cache>/shale/updates`)
    pub staging: PathBuf,
    /// the system and processor whose file is wanted
    pub platform: (&'static str, &'static str),
}

impl Installing {
    /// The running program on this computer.
    pub fn real() -> Installing {
        let exe = std::env::current_exe().and_then(|p| p.canonicalize()).unwrap_or_default();
        Installing { kind: kind::detect(&exe, &kind::Facts::gather(&exe)), staging: releases::staging_root(), platform: (std::env::consts::OS, std::env::consts::ARCH) }
    }
}

/// Why no request is made: updates are off in the environment or in the settings (UPD-002).
pub fn off_reason(mode: UpdateMode, env_off: bool) -> Option<String> {
    if update::effective_mode(mode, env_off) != UpdateMode::Off {
        return None;
    }
    let why = if env_off { format!("{} is off in the environment", update::ENV) } else { "updates are off in the settings".to_string() };
    Some(format!("no request was made: {why} (UPD-002)"))
}

/// No request is made with updates off (the setting or `SHALE_UPDATES=off`): the command is refused (exit 7, UPD-002).
fn refuse_when_off(ctx: &Ctx) -> Result<(), Failure> {
    match off_reason(ctx.env.config.updates.mode, ctx.env.updates_off) {
        Some(why) => Err(Failure::new(Exit::Refused, why)),
        None => Ok(()),
    }
}

/// `update install` (CLI-033): the newest release, if it is newer, is downloaded, verified (SHA-256 and
/// signature, UPD-006, UPD-022) and put in place for this install (UPD-014 to UPD-017). Refused (exit 7)
/// with updates off, and where Shale does not replace itself (a package manager's, a development build,
/// a folder that cannot be written). It takes `instance.lock` (CLI-014): a running Shale holds it, so
/// the command ends with exit 6 until the command goes to the window (CLI-035), or waits with `--wait`.
/// `--dry-run` says what would be installed and changes nothing.
pub fn install(ctx: &Ctx) -> Result<Outcome, Failure> {
    refuse_when_off(ctx)?;
    let env = ctx.env;
    let installing = env.installing.clone().unwrap_or_else(Installing::real);
    let writable = kind::is_writable(&kind::install_folder(&installing.kind));
    match kind::capability(&installing.kind, writable) {
        Capability::Install => {}
        Capability::DownloadOnly(why) | Capability::NotifyOnly(why) => return Err(Failure::new(Exit::Refused, why)),
    }
    let latest = releases::fetch_latest(&env.update_source, &AtomicBool::new(false)).map_err(|e| Failure::failed(format!("could not ask for the newest release: {e}")))?;
    let current = update::CURRENT;
    let Some(release) = latest.filter(|r| releases::is_newer(current, &r.version)) else {
        return Ok(Outcome::new(format!("Shale {current} is up to date."), json!({ "current": current, "installed": false })));
    };
    if ctx.global.dry_run {
        let text = format!("Shale {} would be downloaded and installed over {current}.", release.version);
        return Ok(Outcome::new(text, json!({ "current": current, "latest": release.version, "installed": false })));
    }
    // the program of the user is replaced: no Shale may run on it (CLI-014)
    let _lock = ctx.instance_lock("the program in use")?;
    (ctx.say)(&format!("downloading Shale {}", release.version));
    let cancel = AtomicBool::new(false);
    let staged = releases::stage(&env.update_source, &release, installing.platform.0, installing.platform.1, &installing.staging, &cancel).map_err(Failure::failed)?;
    if ctx.cancel.is_cancelled() {
        return Err(Failure::new(Exit::Interrupted, "interrupted"));
    }
    (ctx.say)("installing");
    let done = update::install::apply(&installing.kind, &staged, &cancel).map_err(Failure::failed)?;
    let text = format!("Updated to Shale {}. Start it again to use it.", done.version);
    Ok(Outcome::new(text, json!({ "current": current, "latest": done.version, "installed": true })))
}

/// The newest release against the running version. With updates off (the setting or `SHALE_UPDATES=off`)
/// no request is made and the command is refused (exit 7).
pub fn check(ctx: &Ctx) -> Result<Outcome, Failure> {
    refuse_when_off(ctx)?;
    let env = ctx.env;
    let latest = releases::fetch_latest(&env.update_source, &AtomicBool::new(false)).map_err(|e| Failure::failed(format!("could not ask for the newest release: {e}")))?;
    let current = update::CURRENT;
    let (text, newer) = match &latest {
        Some(r) if releases::is_newer(current, &r.version) => (format!("Shale {} is available; this is {current}. {}", r.version, releases::release_page(&r.version)), true),
        _ => (format!("Shale {current} is up to date."), false),
    };
    let data = json!({ "current": current, "latest": latest.as_ref().map(|r| r.version.clone()), "updateAvailable": newer });
    Ok(Outcome::new(text, data))
}

#[cfg(all(test, unix))]
mod tests {
    use crate::actions::test_support::{cli, env};
    use crate::update::fake_github::FakeGithub;

    // spec: CLI-023
    #[test]
    fn cli_023_update_check_says_whether_a_newer_release_exists_and_is_refused_when_updates_are_off() {
        let d = test_dir::TestDir::new("cli-update-check");
        let github = FakeGithub::start();
        let world = |off: bool| {
            let mut e = env(&d);
            e.update_source = crate::update::check::Source::pretend(&github.base());
            e.updates_off = off;
            e
        };
        github.publish("99.0.0", &[], false);
        let (code, out, err) = cli(&["update", "check"], world(false));
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(out.starts_with("Shale 99.0.0 is available; this is "), "{out}");
        let (_, out, _) = cli(&["update", "check", "--json"], world(false));
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!((&doc["result"]["outcome"]["latest"], &doc["result"]["outcome"]["updateAvailable"]), (&"99.0.0".into(), &true.into()));
        github.publish("0.0.1", &[], false);
        let (code, out, _) = cli(&["update", "check"], world(false));
        assert_eq!(code, 0);
        assert_eq!(out, format!("Shale {} is up to date.\n", crate::update::CURRENT));
        // off: no request at all (UPD-002), exit 7
        let asked = github.hits().len();
        let (code, out, err) = cli(&["update", "check"], world(true));
        assert_eq!((code, out.as_str()), (7, ""));
        assert!(err.contains("no request was made") && err.contains("SHALE_UPDATES"), "{err}");
        assert_eq!(github.hits().len(), asked);
        let mut off_in_settings = world(false);
        off_in_settings.config.updates.mode = crate::update::UpdateMode::Off;
        assert_eq!(cli(&["update", "check"], off_in_settings).0, 7);
        assert_eq!(github.hits().len(), asked);
        // a server that has no release: exit 1 with the reason
        let broken = FakeGithub::start();
        let mut e = env(&d);
        e.update_source = crate::update::check::Source::pretend(&broken.base());
        let (code, _, err) = cli(&["update", "check"], e);
        assert_eq!(code, 1);
        assert!(err.contains("could not ask for the newest release"), "{err}");
    }

    /// A world with a pretend GitHub, a portable install in a folder of its own and a staging folder.
    fn install_world(d: &test_dir::TestDir, github: &FakeGithub, kind: crate::update::kind::InstallKind) -> crate::actions::Env {
        let mut e = env(d);
        e.update_source = crate::update::check::Source::pretend(&github.base());
        e.installing = Some(super::Installing { kind, staging: d.join("staging"), platform: ("linux", "x86_64") });
        e
    }

    // spec: CLI-033, UPD-014, CLI-014
    #[test]
    fn cli_033_update_install_replaces_the_program_under_instance_lock_and_a_running_shale_makes_it_busy() {
        use crate::update::logic_tests::{portable, tarball, NEW_PROGRAM, OLD_PROGRAM};
        let d = test_dir::TestDir::new("cli-update-install");
        let github = FakeGithub::start();
        github.publish("99.0.0", &[("shale-99.0.0-linux-x86_64.tar.gz", tarball(NEW_PROGRAM))], false);
        let (dir, kind) = portable("cli-install-dir");
        // a dry run says what it would do and downloads nothing
        let (code, out, err) = cli(&["update", "install", "--dry-run"], install_world(&d, &github, kind.clone()));
        assert_eq!(code, 0, "{err}");
        assert!(out.starts_with("Shale 99.0.0 would be downloaded and installed over "), "{out}");
        assert!(!github.hits().iter().any(|h| h.starts_with("/dl/")) && crate::fsutil::read(dir.join("shale")).unwrap() == OLD_PROGRAM);
        // a running Shale holds instance.lock: busy, and nothing is downloaded
        let running = crate::instance::acquire(&d.join("data"), std::time::Duration::ZERO).unwrap().expect("the lock is free");
        let (code, out, err) = cli(&["update", "install"], install_world(&d, &github, kind.clone()));
        assert_eq!((code, out.as_str()), (6, ""));
        assert!(err.contains("a Shale window is running") && err.contains("--wait"), "{err}");
        assert!(!github.hits().iter().any(|h| h.starts_with("/dl/")));
        drop(running);
        // free: it is downloaded, verified and put in place, and the old program is kept as the backup
        let (code, out, err) = cli(&["update", "install", "--json"], install_world(&d, &github, kind.clone()));
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!((&doc["result"]["outcome"]["installed"], &doc["result"]["outcome"]["latest"]), (&true.into(), &"99.0.0".into()));
        assert_eq!(crate::fsutil::read(dir.join("shale")).unwrap(), NEW_PROGRAM);
        assert_eq!(crate::fsutil::read(dir.join("shale.old")).unwrap(), OLD_PROGRAM);
        assert!(err.contains("downloading Shale 99.0.0"), "{err}");
        // nothing newer: said, and nothing is done
        github.publish("0.0.1", &[], false);
        let (code, out, _) = cli(&["update", "install"], install_world(&d, &github, kind));
        assert_eq!(code, 0);
        assert!(out.ends_with("is up to date.\n"), "{out}");
    }

    // spec: CLI-033, UPD-002, UPD-012, UPD-013
    #[test]
    fn cli_033_update_install_is_refused_with_updates_off_and_where_shale_does_not_replace_itself() {
        use crate::update::kind::InstallKind;
        let d = test_dir::TestDir::new("cli-update-install-refused");
        let github = FakeGithub::start();
        github.publish("99.0.0", &[], false);
        let mut off = install_world(&d, &github, InstallKind::PackageManaged);
        off.updates_off = true;
        let (code, out, err) = cli(&["update", "install"], off);
        assert_eq!((code, out.as_str()), (7, ""));
        assert!(err.contains("SHALE_UPDATES"), "{err}");
        assert!(github.hits().is_empty(), "no request with updates off");
        for kind in [InstallKind::PackageManaged, InstallKind::Development] {
            let (code, _, err) = cli(&["update", "install"], install_world(&d, &github, kind));
            assert_eq!(code, 7, "{err}");
            assert!(err.contains("package manager") || err.contains("development build"), "{err}");
        }
        assert!(github.hits().is_empty(), "nothing is asked where nothing can be installed");
    }
}
