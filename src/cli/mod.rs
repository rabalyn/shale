//! The command line (CLI-001…CLI-008, ADR-0050): `shale <group> <verb> …`. `parse.rs` reads it
//! against the table of `table.rs` without any output, the actions of `actions/` do the work, and
//! this file prints what they return and ends with the exit code. A command line that is no
//! command (a vault folder, the window's own options) is none of its business.

pub mod exit;
pub mod legacy;
pub mod output;
pub mod parse;
pub mod table;
pub mod vault;

use crate::actions::{self, Ctx, Env};
use crate::busy::Cancel;
use exit::Exit;
use parse::{InstanceMode, Invocation, Parsed};
use std::cell::RefCell;
use std::io::Write;

/// Run the command of the arguments after the program name, with the real device and streams.
/// `None`: they are no command, and the window starts.
pub fn run(args: &[String]) -> Option<i32> {
    let (stdout, stderr) = (std::io::stdout(), std::io::stderr());
    run_in(args, Env::real, crate::update::CURRENT, &mut stdout.lock(), &mut stderr.lock())
}

/// [`run`] in a world of its own: `env` is made only when a command runs, `version` is the one that
/// decides whether the old forms still work (CLI-005).
pub fn run_in(args: &[String], env: impl FnOnce() -> Env, version: &str, out: &mut dyn Write, err: &mut dyn Write) -> Option<i32> {
    let json = args.iter().any(|a| a == "--json");
    let rewritten;
    let args = match legacy::rewrite(args, version) {
        None => args,
        Some(Err(message)) => return Some(fail(out, err, json, &actions::Failure::usage(message), None)),
        Some(Ok(rw)) => {
            let _ = writeln!(err, "shale: {}", rw.note);
            rewritten = rw.args;
            &rewritten
        }
    };
    match parse::parse(args) {
        Parsed::NotACommand => None,
        Parsed::Help(text) => {
            let _ = write!(out, "{text}");
            Some(Exit::Done.code())
        }
        Parsed::Usage(u) => Some(fail(out, err, json, &actions::Failure::usage(u.message), u.command)),
        Parsed::Command(inv) => Some(execute(&inv, &env(), out, err)),
    }
}

/// Print a failure: the message (and the usage that goes with it) on stderr, the error document on stdout with `--json`.
fn fail(out: &mut dyn Write, err: &mut dyn Write, json: bool, failure: &actions::Failure, usage: Option<&table::Command>) -> i32 {
    let _ = writeln!(err, "shale: {}", failure.message);
    if failure.exit == Exit::Usage {
        let _ = writeln!(err, "usage: {}", usage.map(|c| c.usage()).unwrap_or_else(|| "shale help".to_string()));
    }
    if json {
        let _ = writeln!(out, "{}", output::error_doc(failure));
    }
    failure.exit.code()
}

fn execute(inv: &Invocation, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let (global, id) = (&inv.global, inv.command.id);
    if matches!(global.instance, InstanceMode::Require | InstanceMode::Start) {
        let failure = actions::Failure::new(Exit::NoInstance, "no running Shale to send the command to: this version cannot reach one yet");
        return fail(out, err, global.json, &failure, None);
    }
    let err = RefCell::new(err);
    let say = |line: &str| {
        if !global.quiet {
            let _ = writeln!(err.borrow_mut(), "shale: {line}");
        }
    };
    let ctx = Ctx { env, global, say: &say, cancel: Cancel::default() };
    let result = actions::run(inv, &ctx);
    let err = err.into_inner();
    match result {
        Ok(outcome) => {
            if !global.quiet {
                for w in &outcome.warnings {
                    let _ = writeln!(err, "shale: warning: {w}");
                }
            }
            if global.json {
                let _ = writeln!(out, "{}", output::result_doc(id, global.dry_run, &outcome));
            } else if !outcome.text.is_empty() {
                let _ = writeln!(out, "{}", outcome.text);
            }
            outcome.exit().code()
        }
        Err(failure) => fail(out, err, global.json, &failure, Some(inv.command)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::test_support::{cli, env};

    // spec: CLI-006
    #[test]
    fn cli_006_stdout_holds_the_result_and_stderr_the_rest() {
        let d = test_dir::TestDir::new("cli-streams");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        let long = "x".repeat(201) + ".md";
        std::fs::write(d.join("v").join(&long), "x").unwrap();
        let (code, out, err) = cli(&["vault", "check", "--vault", d.join("v").to_str().unwrap()], env(&d));
        assert_eq!(code, 3, "{err}");
        assert!(out.contains(&long) && out.ends_with("1 name would break on another system.\n"), "{out}");
        assert_eq!(err, "");
        // an error is on stderr, and stdout has nothing
        let (code, out, err) = cli(&["vault", "check", "--vault", d.join("none").to_str().unwrap()], env(&d));
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.starts_with("shale: ") && err.contains("is not a folder"), "{err}");
    }

    // spec: CLI-003
    #[test]
    fn cli_003_a_usage_error_names_the_usage_of_the_command_and_ends_with_2() {
        let d = test_dir::TestDir::new("cli-usage");
        let (code, out, err) = cli(&["export", "site"], env(&d));
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(err.contains("shale: export site needs <out>") && err.contains("usage: shale export site <out> [--dry-run]"), "{err}");
        let (code, _, err) = cli(&["export", "nonsense"], env(&d));
        assert_eq!(code, 2);
        assert!(err.contains("unknown command export nonsense") && err.contains("usage: shale help"), "{err}");
        // with --json the error is a document on stdout too
        let (code, out, _) = cli(&["export", "pdf", "--json"], env(&d));
        assert_eq!(code, 2);
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(doc["error"]["data"], serde_json::json!({ "kind": "usage", "exit": 2 }));
        // no vault anywhere
        let (code, _, err) = cli(&["vault", "check"], env(&d));
        assert_eq!(code, 2);
        assert!(err.contains("--vault <folder>"), "{err}");
    }

    // spec: CLI-002
    #[test]
    fn cli_002_help_prints_to_stdout_and_ends_with_0() {
        let d = test_dir::TestDir::new("cli-help");
        let (code, out, err) = cli(&["help", "export", "site"], env(&d));
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(out.starts_with("shale export site <out> [--dry-run]\n"), "{out}");
        let (code, out, _) = cli(&["help"], env(&d));
        assert!(code == 0 && out.contains("vault check") && out.contains("exit codes"), "{out}");
    }

    // spec: CLI-007
    #[test]
    fn cli_007_json_prints_one_document_on_stdout() {
        let d = test_dir::TestDir::new("cli-json");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        let (code, out, err) = cli(&["vault", "check", "--json", "--vault", d.join("v").to_str().unwrap()], env(&d));
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out.lines().count(), 1, "one document: {out}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(doc["result"]["action"], "vault.check");
        assert_eq!((doc["result"]["dryRun"].clone(), doc["result"]["outcome"]["findings"].clone()), (false.into(), serde_json::json!([])));
    }

    // spec: CLI-003
    #[test]
    fn cli_003_only_a_command_is_taken_and_a_folder_is_left_for_the_window() {
        let d = test_dir::TestDir::new("cli-window");
        let run = |a: &[&str]| run_in(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>(), || env(&d), "0.9.0", &mut Vec::new(), &mut Vec::new());
        assert_eq!(run(&["/some/vault"]), None);
        assert_eq!(run(&["--vault", "/v", "--screenshot", "a.png"]), None);
        assert_eq!(run(&[]), None);
    }

    // spec: CLI-011
    #[test]
    fn cli_011_require_without_a_running_shale_is_exit_5() {
        let d = test_dir::TestDir::new("cli-require");
        let (code, out, err) = cli(&["vault", "check", "--instance", "require"], env(&d));
        assert_eq!((code, out.as_str()), (5, ""));
        assert!(err.contains("no running Shale"), "{err}");
    }
}
