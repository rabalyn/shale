//! `update check` (CLI-023, UPD-001, UPD-002): ask whether a newer release exists, and change nothing.

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::update::{self, check as releases, UpdateMode};
use serde_json::json;
use std::sync::atomic::AtomicBool;

/// The newest release against the running version. With updates off (the setting or `SHALE_UPDATES=off`)
/// no request is made and the command is refused (exit 7).
pub fn check(ctx: &Ctx) -> Result<Outcome, Failure> {
    let env = ctx.env;
    if update::effective_mode(env.config.updates.mode, env.updates_off) == UpdateMode::Off {
        let why = if env.updates_off { format!("{} is off in the environment", update::ENV) } else { "updates are off in the settings".to_string() };
        return Err(Failure::new(Exit::Refused, format!("no request was made: {why} (UPD-002)")));
    }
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
}
