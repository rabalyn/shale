//! A command that the running Shale runs for the command line (CLI-035): what crosses the socket as the
//! params and the answer of `actions/run` (CLI-016). The request names the action by its id (CLI-002) with
//! what was typed; the answer is the outcome the action returned, or the failure, in the shape of CLI-007.

use super::{Ctx, Env, Failure, Outcome};
use crate::busy::{Busy, Cancel, Job, Key};
use crate::cli::exit::Exit;
use crate::cli::parse::{Global, Invocation};
use crate::cli::table;
use crate::vault_lock::VaultLock;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, TryRecvError};

/// One command, as typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub args: Vec<String>,
    /// the options of the command by their long name; no value for a flag
    pub opts: Vec<(String, Option<String>)>,
    /// `--vault` as typed
    pub vault: Option<PathBuf>,
    pub dry_run: bool,
    pub wait: bool,
    /// the folder it was typed in: relative paths are read from it
    pub cwd: PathBuf,
    /// an AI tool sent it through `shale mcp` (CLI-029): the window asks the person before a tool that changes things runs
    pub mcp: bool,
}

impl Request {
    pub fn of(inv: &Invocation, cwd: &Path) -> Request {
        Request {
            id: inv.command.id.to_string(),
            args: inv.args.clone(),
            opts: inv.opts.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            vault: inv.global.vault.clone(),
            dry_run: inv.global.dry_run,
            wait: inv.global.wait,
            cwd: cwd.to_path_buf(),
            mcp: false,
        }
    }

    /// The command as it is typed, for the question that the window asks about it (CLI-029).
    pub fn describe(&self) -> String {
        let mut line = format!("shale {}", table::COMMANDS.iter().find(|c| c.id == self.id).map_or(self.id.clone(), |c| c.words.join(" ")));
        for a in &self.args {
            line.push_str(&format!(" {a:?}"));
        }
        for (k, v) in &self.opts {
            match v {
                Some(v) => line.push_str(&format!(" --{k} {v:?}")),
                None => line.push_str(&format!(" --{k}")),
            }
        }
        if let Some(v) = &self.vault {
            line.push_str(&format!(" --vault {:?}", v.display().to_string()));
        }
        if self.dry_run {
            line.push_str(" --dry-run");
        }
        line
    }

    pub fn to_json(&self) -> Value {
        json!({ "id": self.id, "args": self.args, "opts": self.opts.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(), "vault": self.vault, "dryRun": self.dry_run, "wait": self.wait, "cwd": self.cwd, "mcp": self.mcp })
    }

    pub fn from_json(v: &Value) -> Result<Request, String> {
        let text = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
        let id = text("id").ok_or("id must be the id of an action")?;
        let args = v.get("args").and_then(Value::as_array).ok_or("args must be a list of strings")?.iter().map(|a| a.as_str().map(str::to_string).ok_or("args must be a list of strings")).collect::<Result<Vec<_>, _>>()?;
        let opts = v
            .get("opts")
            .and_then(Value::as_array)
            .ok_or("opts must be a list of [name, value]")?
            .iter()
            .map(|o| {
                let name = o.get(0).and_then(Value::as_str).ok_or("opts must be a list of [name, value]")?;
                Ok::<_, &str>((name.to_string(), o.get(1).and_then(Value::as_str).map(str::to_string)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let cwd = text("cwd").map(PathBuf::from).filter(|c| c.is_absolute()).ok_or("cwd must be an absolute folder")?;
        Ok(Request {
            id,
            args,
            opts,
            vault: text("vault").map(PathBuf::from),
            dry_run: v.get("dryRun").and_then(Value::as_bool).unwrap_or(false),
            wait: v.get("wait").and_then(Value::as_bool).unwrap_or(false),
            cwd,
            mcp: v.get("mcp").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    /// The invocation of the action this is: the command of the table, its options by their names there. The window
    /// runs it itself, so `--instance` is `never`.
    pub fn invocation(&self) -> Result<Invocation, String> {
        let command = table::COMMANDS.iter().find(|c| c.id == self.id).ok_or_else(|| format!("{} is not an action", self.id))?;
        let opts = self.opts.iter().map(|(k, v)| command.options.iter().find(|o| o.long == k).map(|o| (o.long, v.clone())).ok_or_else(|| format!("{} has no option --{k}", self.id))).collect::<Result<Vec<_>, _>>()?;
        if self.dry_run && !command.dry_run {
            return Err(format!("{} cannot do a dry run", self.id));
        }
        let global = Global { vault: self.vault.clone(), dry_run: self.dry_run, wait: self.wait, instance: crate::cli::parse::InstanceMode::Never, ..Default::default() };
        Ok(Invocation { command, global, args: self.args.clone(), opts })
    }
}

/// The answer of a command that was done: what the action returned.
pub fn reply_json(o: &Outcome) -> Value {
    json!({ "text": o.text, "data": o.data, "warnings": o.warnings, "failed": o.failed, "exit": o.exit().code() })
}

/// The outcome in an answer.
pub fn outcome_of(v: &Value) -> Result<Outcome, String> {
    let strings = |key: &str| v.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
    let code = v.get("exit").and_then(Value::as_i64).ok_or("the answer has no exit code")?;
    let exit = Exit::ALL.into_iter().find(|e| i64::from(e.code()) == code).ok_or("the answer has an exit code that is none of the documented ones")?;
    Ok(Outcome { text: v.get("text").and_then(Value::as_str).unwrap_or_default().to_string(), data: v.get("data").cloned().unwrap_or(Value::Null), warnings: strings("warnings"), failed: strings("failed"), exit: Some(exit) })
}

/// The failure in an answer (the `error` of JSON-RPC with the exit in its data, CLI-007).
pub fn failure_of(error: &Value) -> Failure {
    let code = error.pointer("/data/exit").and_then(Value::as_i64);
    let exit = Exit::ALL.into_iter().find(|e| Some(i64::from(e.code())) == code).unwrap_or(Exit::Failed);
    Failure::new(exit, error.get("message").and_then(Value::as_str).unwrap_or("the command failed"))
}

/// What the window tells the connection that sent a command, in order: lines of progress, then the end.
pub enum Event {
    Progress(String),
    Done(Result<Outcome, Failure>),
}

/// A command that waits for the window (CLI-035): what the thread of a connection hands over. `cancel` is set when
/// the connection ends before the answer (Ctrl-C of the command, CLI-018).
pub struct Call {
    pub request: Request,
    pub events: Sender<Event>,
    pub cancel: Cancel,
}

impl Call {
    pub fn progress(&self, line: &str) {
        let _ = self.events.send(Event::Progress(line.to_string()));
    }

    pub fn done(&self, result: Result<Outcome, Failure>) {
        let _ = self.events.send(Event::Done(result));
    }
}

/// What the window holds that a command sent to it must not meet as "busy" (CLI-013, CLI-014): its own handle of the
/// vault lock of the open vault. (`instance.lock` it holds as a whole, so a command in the window never waits for it.)
pub struct WindowHold {
    pub vault: Option<(PathBuf, VaultLock)>,
}

/// The commands that run in the window, off its frame, each as a task of the busy registry (CLI-018).
#[derive(Default)]
pub struct Runs {
    /// the action's id, where the end goes, and the job
    running: Vec<(&'static str, Sender<Event>, Job<Done>)>,
}

/// The actions that take the window's vault lock exclusive while they run.
pub const CHANGES_VAULT: [&str; 3] = ["import.files", "import.addon", "vault.check"];

/// What a command in the window returns.
type Done = Result<Outcome, Failure>;

/// The key of a command that the command line sent: one of the same command at a time. `publish site` is the
/// window's own publish task (CLI-035), so a publish from Settings and one from the command line never run together.
fn task_key(id: &str) -> Key {
    match id {
        "publish.site" => crate::site_export::job::PUBLISH,
        _ => Key::new("cli-command").with(id),
    }
}

impl Runs {
    /// Start the command of `call` in `env` on a thread. A command that is refused, or whose task runs already, is
    /// answered at once. `notify` wakes the window when it ends.
    pub fn start(&mut self, call: Call, env: Env, hold: WindowHold, busy: &Busy, notify: impl FnOnce() + Send + 'static) {
        let inv = match call.request.invocation() {
            Ok(inv) => inv,
            Err(message) => return call.done(Err(Failure::usage(message))),
        };
        if inv.command.id == "vault.check" && inv.flag("fix") {
            return call.done(Err(Failure::new(Exit::Refused, "vault check --fix renames files of the vault that the window has open: do it in Shale, Settings → Vault → Rename all.")));
        }
        let command_id = inv.command.id;
        let label = format!("Running “shale {}” from the command line…", inv.command.words.join(" "));
        let Some(mut task) = busy.begin(task_key(inv.command.id), label) else {
            return call.done(Err(Failure::new(Exit::Busy, format!("“shale {}” runs already: wait for it to end.", inv.command.words.join(" ")))));
        };
        // Cancel in the window and the end of the connection stop the same work (CLI-018)
        task.cancellable_with(call.cancel.clone());
        let (events, cancel) = (call.events, call.cancel);
        let progress = events.clone();
        let job = task.run(
            move || {
                let say = |line: &str| {
                    let _ = progress.send(Event::Progress(line.to_string()));
                };
                let ctx = Ctx { env: &env, global: &inv.global, say: &say, cancel, window: Some(&hold) };
                super::run(&inv, &ctx)
            },
            notify,
        );
        self.running.push((command_id, events, job));
    }

    /// Send the end of the commands that ended; their action ids.
    pub fn poll(&mut self) -> Vec<String> {
        let mut ended = Vec::new();
        self.running.retain(|(id, events, job)| {
            let result = match job.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(Ok(result)) => result,
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => Err(Failure::failed("the command stopped with an internal error")),
            };
            let _ = events.send(Event::Done(result));
            ended.push(id.to_string());
            false
        });
        ended
    }

    /// Whether a command runs.
    pub fn any(&self) -> bool {
        !self.running.is_empty()
    }

    /// Whether a command runs that holds the vault lock exclusive (`import files`, `vault check`): the window's own
    /// sync must not start beside it (CLI-035, CLI-013).
    pub fn changes_vault(&self) -> bool {
        self.running.iter().any(|(id, ..)| CHANGES_VAULT.contains(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::parse::{parse, Parsed};

    fn invocation(args: &[&str]) -> Invocation {
        match parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()) {
            Parsed::Command(i) => i,
            other => panic!("{other:?}"),
        }
    }

    // spec: CLI-035
    #[test]
    fn cli_035_a_request_carries_the_command_as_typed_and_comes_back_as_the_same_invocation() {
        let typed = invocation(&["import", "files", "a.eml", "b.md", "--folder", "In", "--tag", "x", "--tag", "y", "--vault", "v", "--dry-run", "--wait"]);
        let cwd = std::env::current_dir().unwrap();
        let sent = Request::of(&typed, &cwd);
        let back = Request::from_json(&sent.to_json()).unwrap();
        assert_eq!(back, sent);
        let again = back.invocation().unwrap();
        assert_eq!((again.command.id, &again.args, &again.opts, &again.global.vault), (typed.command.id, &typed.args, &typed.opts, &typed.global.vault));
        assert!(again.global.dry_run && again.global.wait);
        assert_eq!(again.global.instance, crate::cli::parse::InstanceMode::Never, "the window runs it itself");
    }

    // spec: CLI-035
    #[test]
    fn cli_035_a_request_that_names_no_action_or_an_option_it_does_not_have_or_a_relative_folder_is_refused() {
        let cwd = std::env::current_dir().unwrap();
        let mut r = Request::of(&invocation(&["vault", "check"]), &cwd);
        assert!(Request::from_json(&json!({ "id": "x" })).is_err());
        assert!(Request::from_json(&json!({ "id": "vault.check", "args": [], "opts": [], "cwd": "rel" })).is_err());
        r.id = "nonsense".into();
        assert!(r.invocation().unwrap_err().contains("is not an action"));
        r.id = "vault.check".into();
        r.opts = vec![("zzz".into(), None)];
        assert!(r.invocation().unwrap_err().contains("no option --zzz"));
        r.opts.clear();
        r.dry_run = true;
        assert!(r.invocation().unwrap_err().contains("cannot do a dry run"));
    }

    // spec: CLI-035, CLI-007
    #[test]
    fn cli_035_an_outcome_and_a_failure_survive_the_socket() {
        let o = Outcome { text: "t".into(), data: json!({ "n": 1 }), warnings: vec!["w".into()], failed: vec!["f".into()], exit: Some(Exit::Partly) };
        let back = outcome_of(&reply_json(&o)).unwrap();
        assert_eq!((back.text.as_str(), &back.data, &back.warnings, &back.failed, back.exit()), ("t", &json!({ "n": 1 }), &vec!["w".to_string()], &vec!["f".to_string()], Exit::Partly));
        assert!(outcome_of(&json!({ "exit": 99 })).is_err());
        let doc = crate::cli::output::error_doc(&Failure::new(Exit::Busy, "busy"));
        assert_eq!(failure_of(&doc["error"]), Failure::new(Exit::Busy, "busy"));
    }

    // spec: CLI-012, CLI-035, CLI-038
    #[test]
    fn cli_012_every_action_gives_the_same_stdout_stderr_and_exit_code_headless_and_through_a_window() {
        use crate::actions::test_support::{cli, env, FakeWindow};
        let d = test_dir::TestDir::new("cli-contract-all");
        let v = d.join("v");
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        std::fs::write(v.join("Note.md"), "# Note\n").unwrap();
        std::fs::write(d.join("In.md"), "# In\n").unwrap();
        std::fs::create_dir_all(d.join("wiki/data/pages")).unwrap();
        std::fs::write(d.join("wiki/data/pages/start.txt"), "====== Old ======\n").unwrap();
        let _window = FakeWindow::start(&d.join("data"));
        let (at, out, input) = (v.to_str().unwrap().to_string(), d.join("out").to_string_lossy().into_owned(), d.join("In.md").to_string_lossy().into_owned());
        let wiki = d.join("wiki").to_string_lossy().into_owned();
        // one run of each action that needs nothing of this computer (no network, no TeX, no account)
        let scenarios: Vec<(&str, Vec<&str>)> = vec![
            ("export.site", vec!["export", "site", &out, "--dry-run"]),
            ("export.pdf", vec!["export", "pdf", "Missing.md", "-o", &out]),
            ("export.docx", vec!["export", "docx", "Missing.md", "-o", &out]),
            ("publish.site", vec!["publish", "site"]),
            ("export.addon", vec!["export", "no-such-sink", &out, "--dry-run"]),
            ("publish.addon", vec!["publish", "no-such-sink", "--dry-run"]),
            ("push", vec!["push", "nothing/here", "--dry-run"]),
            ("import.files", vec!["import", "files", &input, "--folder", "Inbox", "--dry-run"]),
            ("import.addon", vec!["import", "no-such-importer", &wiki, "--folder", "Old wiki", "--dry-run"]),
            ("vault.check", vec!["vault", "check"]),
            ("mail.fetch", vec!["mail", "fetch"]),
            ("typst-template.install", vec!["typst-template", "install", "no-such-template"]),
            ("update.check", vec!["update", "check"]),
            ("update.install", vec!["update", "install"]),
            ("sync.now", vec!["sync", "now"]),
            ("sync.drop-folder", vec!["sync", "drop-folder", "Media"]),
            ("sync.status", vec!["sync", "status"]),
            ("capture", vec!["capture", "--list"]),
        ];
        let mut ids: Vec<&str> = scenarios.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let mut wanted: Vec<&str> = table::COMMANDS.iter().filter(|c| c.placement != table::Placement::Local).map(|c| c.id).collect();
        wanted.sort_unstable();
        assert_eq!(ids, wanted, "a new action needs its scenario here (CLI-030)");
        let world = || {
            let mut e = env(&d);
            e.updates_off = true;
            e
        };
        for (id, args) in &scenarios {
            for json in [false, true] {
                let run = |mode: &str| {
                    let mut a: Vec<&str> = args.clone();
                    a.extend(["--vault", &at, "--instance", mode]);
                    if json {
                        a.push("--json");
                    }
                    cli(&a, world())
                };
                let (headless, sent) = (run("never"), run("require"));
                assert_eq!(headless, sent, "{id} (json: {json})");
            }
        }
    }
}
