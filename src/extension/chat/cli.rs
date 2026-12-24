//! The `shale matrix-*` commands (CHAT-006, CHAT-241, EXT-182), without a window and without the instance lock: `matrix-versions`, `matrix-signin`, `matrix-signout`,
//! `matrix-whoami` and `matrix-accounts`. The client is the Matrix add-on, so the command does what the window does and nothing else: it makes a host of the add-on's
//! helper of its own (the helper program behind the broker on Linux, in process on Windows and macOS, as the launchers of the window decide, EXT-178), and speaks the
//! protocol through the same [`ProtocolChatBackend`] as the settings do. The versions of a server are the helper's action `versions` (it asks the server). The list of
//! accounts and who they are come from the add-on's own `accounts.json`, so `matrix-whoami` reads the record and asks no server.

use super::accounts_file::FileBook;
use super::backend::{AccountBook, BackendEnv, ProtocolChatBackend, BROWSER_WAIT};
use super::inbox::ChatInbox;
use super::services::ChatServices;
use super::source::ChatLink;
use crate::chat::backend::{AccountCmd, AccountEvent, AccountRow, RealBackend, SignInStep};
use crate::extension::host::{Host, Pending, Status};
use crate::extension::services::device_state::DeviceStore;
use crate::extension::services::spool::Spool;
use crate::extension::services::ServiceHandler;
use serde_json::{json, Value};
use shale_source_protocol::{feature, methods, ChatSupport, InvokeParams};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const USAGE: &str = "usage: shale matrix-versions <server name or homeserver address>";

/// How long the server has to answer the question about its versions.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Read the arguments after `matrix-versions`: exactly one server.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<String, String> {
    let mut args: Vec<String> = args.into_iter().collect();
    match args.len() {
        1 if !args[0].starts_with("--") => Ok(args.remove(0)),
        1 => Err(format!("unknown option {}", args[0])),
        n => Err(format!("one server is needed, not {n} arguments")),
    }
}

pub const ACCOUNT_USAGE: &str = "usage: shale matrix-signin [--legacy] <user ID (@alice:example.org), server name or https address>\n       shale matrix-signout [--forget] <user ID of the account>\n       shale matrix-whoami <user ID of the account>\n       shale matrix-accounts [--restore]";

/// What an account command asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Account {
    SignIn {
        target: String,
        legacy: bool,
    },
    SignOut {
        account: String,
        forget: bool,
    },
    WhoAmI {
        account: String,
    },
    /// The accounts on this computer; `restore` brings them back from the keyring and the stores, as the window does at its start.
    List {
        restore: bool,
    },
}

/// Read the arguments after `matrix-signin`, `matrix-signout`, `matrix-whoami` or `matrix-accounts`.
pub fn parse_account(command: &str, args: impl IntoIterator<Item = String>) -> Result<Account, String> {
    let (mut flag, mut rest) = (false, Vec::new());
    for arg in args {
        match (command, arg.as_str()) {
            ("matrix-signin", "--legacy") | ("matrix-signout", "--forget") | ("matrix-accounts", "--restore") => flag = true,
            (_, option) if option.starts_with("--") => return Err(format!("unknown option {option}")),
            _ => rest.push(arg),
        }
    }
    if command == "matrix-accounts" {
        return if rest.is_empty() { Ok(Account::List { restore: flag }) } else { Err(format!("matrix-accounts takes no argument, not {}", rest.len())) };
    }
    if rest.len() != 1 {
        return Err(format!("one {} is needed, not {} arguments", if command == "matrix-signin" { "user ID or server" } else { "account" }, rest.len()));
    }
    let name = rest.remove(0);
    match command {
        "matrix-signin" => Ok(Account::SignIn { target: name, legacy: flag }),
        "matrix-signout" => Ok(Account::SignOut { account: name, forget: flag }),
        "matrix-whoami" => Ok(Account::WhoAmI { account: name }),
        other => Err(format!("unknown command {other}")),
    }
}

/// The helper's host of a command: one `Host`, with no window behind it.
struct HostLink {
    host: Host,
}

impl ChatLink for HostLink {
    fn request(&self, method: &str, params: Value) -> Pending {
        self.host.request(method, params)
    }

    fn start(&self) {
        self.host.ensure_started();
    }

    fn status(&self) -> Status {
        self.host.status()
    }

    /// (a command has no safe point: a grant that appears while it runs is for the next command)
    fn restart(&self) {}

    fn generation(&self) -> u64 {
        self.host.starts()
    }

    fn support(&self) -> ChatSupport {
        self.host.negotiated().map(|n| ChatSupport::of(&n)).unwrap_or_default()
    }

    fn allow_account(&self, id: &str) {
        self.host.allow_account(id);
    }
}

/// What a command runs on: the helper's link, the add-on's folder and the list of accounts.
pub struct Env {
    /// The id of the add-on: the keyring layer and the list of hosts of its accounts.
    pub addon: String,
    pub link: Arc<dyn ChatLink>,
    pub dir: PathBuf,
    /// The core's own folder for the files of a command (EXT-480): account commands put none there.
    pub spool: PathBuf,
    pub book: Arc<dyn AccountBook>,
    /// Where the sign-in's browser address goes (the system browser).
    pub open_url: super::backend::OpenUrl,
    pub patience: Duration,
}

/// The environment of the real commands: the helper of the installed Matrix add-on, started the way the window starts it. `Err` says why there is none.
fn real_env() -> Result<Env, String> {
    let data = crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir);
    let installer = crate::extension::app::system_installer(&data);
    let helper = installer.helper(super::MATRIX).ok_or_else(|| "The Matrix add-on is not installed: install it in Settings → Add-ons of the window first.".to_string())?;
    let manifest = installer.manifest(super::MATRIX);
    crate::extension::takeover::before_start(&data, super::MATRIX, manifest.as_ref()).map_err(|e| format!("The Matrix add-on is not started: {e}"))?;
    let services = ChatServices::new(super::MATRIX);
    services.keep_state(DeviceStore::new(&data, super::MATRIX, manifest.as_ref().map_or(&[], |m| &m.state)));
    let caps = manifest.map(|m| m.granted()).unwrap_or_default();
    let storage = caps.storage;
    let launcher = crate::extension::app::system_launchers(&data).launcher(super::MATRIX, helper, caps).map_err(|e| format!("The Matrix add-on cannot be started: {e}"))?;
    let mut config = crate::extension::host::Config::new(super::MATRIX, Arc::new(|| {}));
    config.timing = config.timing.allowing_storage(storage);
    config.features = feature::V1_2.iter().chain([&feature::DEVICE_STATE]).map(|f| (*f).to_string()).collect();
    config.services = Some(services as Arc<dyn ServiceHandler>);
    let host = Host::new(config, launcher).map_err(|e| format!("The Matrix add-on cannot be started: {e}"))?;
    let dir = super::accounts_root();
    Ok(Env {
        spool: crate::extension::launch::host_dir(&data, super::MATRIX).join("spool-command"),
        addon: super::MATRIX.to_string(),
        link: Arc::new(HostLink { host }),
        book: Arc::new(FileBook::new(dir.clone())),
        dir,
        open_url: Arc::new(|url: &str| crate::opener::open_signin_url(url, false).map_err(|e| format!("The browser could not be opened: {e}"))),
        patience: BROWSER_WAIT + Duration::from_secs(60),
    })
}

/// `shale matrix-versions <server>`: the exit code (0 the versions are printed, 1 the server did not answer, 2 wrong arguments).
pub fn run(args: impl IntoIterator<Item = String>) -> i32 {
    match real_env() {
        Ok(env) => run_to(args, &env, &mut std::io::stdout(), &mut std::io::stderr(), TIMEOUT),
        Err(message) => {
            let (mut err, parsed) = (std::io::stderr(), parse(args));
            let _ = writeln!(err, "shale: {message}");
            if parsed.is_err() {
                2
            } else {
                1
            }
        }
    }
}

/// [`run`] with its environment, output and patience given.
pub fn run_to(args: impl IntoIterator<Item = String>, env: &Env, out: &mut dyn Write, err: &mut dyn Write, timeout: Duration) -> i32 {
    let server = match parse(args) {
        Ok(server) => server,
        Err(message) => {
            let _ = writeln!(err, "shale: {message}\n{USAGE}");
            return 2;
        }
    };
    // the add-on may ask to reach the server for this id, and the host answers only for an account it knows (#1604)
    env.link.allow_account("cli");
    let asked = InvokeParams { account: "cli".to_string(), action: "versions".to_string(), items: vec![], params: json!({"server": server}), record: None };
    let Ok(params) = serde_json::to_value(&asked) else { return 1 };
    match env.link.request(methods::INVOKE, params).wait(timeout) {
        Some(Ok(answer)) => {
            let versions: Vec<String> = answer["versions"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
            let _ = writeln!(out, "{server} speaks Matrix {}", versions.join(", "));
            0
        }
        Some(Err(e)) => {
            let _ = writeln!(err, "shale: {}", e.message);
            1
        }
        None => {
            let _ = writeln!(err, "shale: the server did not answer");
            1
        }
    }
}

/// An account command: the exit code (0 done, 1 it did not work, 2 wrong arguments).
pub fn run_account(command: &str, args: impl IntoIterator<Item = String>) -> i32 {
    match real_env() {
        Ok(env) => run_account_to(command, args, &env, &mut std::io::stdout(), &mut std::io::stderr()),
        Err(message) => {
            let (mut err, parsed) = (std::io::stderr(), parse_account(command, args));
            let _ = writeln!(err, "shale: {message}");
            if parsed.is_err() {
                2
            } else {
                1
            }
        }
    }
}

/// The account of `name` (a user ID or the id Shale gave it) among the rows.
fn find(rows: &[AccountRow], name: &str) -> Option<AccountRow> {
    rows.iter().find(|r| r.user_id == name || r.id == name).cloned()
}

fn list(out: &mut dyn Write, rows: &[AccountRow]) {
    if rows.is_empty() {
        let _ = writeln!(out, "No Matrix account on this computer.");
    }
    for account in rows {
        let _ = writeln!(out, "{} (device {}) on {}, signed in with {}", account.user_id, account.device_id, account.homeserver, if account.oauth { "OAuth 2.0" } else { "single sign-on" });
    }
}

/// [`run_account`] with its environment and output given.
pub fn run_account_to(command: &str, args: impl IntoIterator<Item = String>, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let request = match parse_account(command, args) {
        Ok(request) => request,
        Err(message) => {
            let _ = writeln!(err, "shale: {message}\n{ACCOUNT_USAGE}");
            return 2;
        }
    };
    let rows = env.book.rows();
    let cmd = match request {
        // (what is on this computer is in the add-on's list: no helper is started to read it)
        Account::List { restore: false } => {
            list(out, &rows);
            return 0;
        }
        Account::WhoAmI { account } => {
            return match find(&rows, &account) {
                Some(row) => {
                    let _ = writeln!(out, "{} on device {}", row.user_id, row.device_id);
                    0
                }
                None => {
                    let _ = writeln!(err, "shale: no account {account} on this computer");
                    1
                }
            };
        }
        Account::List { restore: true } => AccountCmd::Restore,
        Account::SignIn { target, legacy } => AccountCmd::SignIn { target, legacy },
        Account::SignOut { account, forget } => match find(&rows, &account) {
            Some(row) if forget => AccountCmd::ForgetLocally { account: row.id },
            Some(row) => AccountCmd::SignOut { account: row.id },
            None => {
                let _ = writeln!(err, "shale: no account {account} on this computer");
                return 1;
            }
        },
    };
    let spool = match Spool::new(&env.spool) {
        Ok(spool) => Arc::new(spool),
        Err(e) => {
            let _ = writeln!(err, "shale: {e}");
            return 1;
        }
    };
    let backend = ProtocolChatBackend::new(BackendEnv {
        addon: env.addon.clone(),
        link: Arc::clone(&env.link),
        inbox: Arc::new(ChatInbox::default()),
        spool,
        book: Arc::clone(&env.book),
        open_url: Arc::clone(&env.open_url),
        wake: Arc::new(|| {}),
        browser_wait: BROWSER_WAIT,
        dir: env.dir.clone(),
    });
    backend.account(cmd);
    wait_for_the_answer(&backend, env.patience, out, err)
}

/// The events of the command until it is answered (or `patience` is over): what is told to the person, and the exit code.
fn wait_for_the_answer(backend: &ProtocolChatBackend, patience: Duration, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let deadline = Instant::now() + patience;
    let mut restore_failed = false;
    while Instant::now() < deadline {
        for event in backend.poll_accounts() {
            match event {
                AccountEvent::Progress(step) => {
                    let _ = match step {
                        SignInStep::Discovering => writeln!(out, "Looking for the server …"),
                        SignInStep::ClientRegistered => writeln!(out, "Shale is known to the account service."),
                        SignInStep::WaitingForBrowser { url } => writeln!(out, "Your browser was asked to open the sign-in page. If it did not open, open this address yourself:\n{url}"),
                        SignInStep::Finishing => writeln!(out, "Finishing the sign-in …"),
                    };
                }
                AccountEvent::SignedIn { account, restored: true } => {
                    let _ = writeln!(out, "Restored {} (device {}) from the keyring and its store", account.user_id, account.device_id);
                }
                AccountEvent::KeyringSilent { account } => {
                    restore_failed = true;
                    let _ = writeln!(err, "shale: {} could not be restored: {}", account.user_id, super::session::Unread::Silent);
                }
                AccountEvent::RestoreFailed { account, message } => {
                    restore_failed = true;
                    let _ = writeln!(err, "shale: {} could not be restored: {message}", account.user_id);
                }
                AccountEvent::Accounts(rows) => {
                    list(out, &rows);
                    return i32::from(restore_failed);
                }
                AccountEvent::SignedIn { account, restored: false } => {
                    let _ = writeln!(out, "Signed in as {} (device {}) on {}", account.user_id, account.device_id, account.homeserver);
                    return 0;
                }
                AccountEvent::SignedOut(account) => {
                    let _ = writeln!(out, "Signed out {}: its device was ended on the server and removed here.", account.user_id);
                    return 0;
                }
                AccountEvent::Forgotten(account) => {
                    let _ = writeln!(out, "Removed {} from this computer. Its device still exists on the server.", account.user_id);
                    return 0;
                }
                AccountEvent::Failed { message, .. } => {
                    let _ = writeln!(err, "shale: {message}");
                    return 1;
                }
                AccountEvent::Panicked { .. } => {
                    let _ = writeln!(err, "shale: {}", crate::job_failure::Job::ChatAccounts.sentence());
                    return 1;
                }
                AccountEvent::SessionEnded { .. } | AccountEvent::MediaCacheCleared { .. } => {}
            }
        }
        // (a wait of the poll of a command line, which has no window to wake: the loop is bounded by the deadline, not by a count of turns)
        std::thread::sleep(Duration::from_millis(20));
    }
    // nobody answered: a sign-in that still waits for the browser is given up, so that nothing of it is left
    backend.account(AccountCmd::CancelSignIn);
    let _ = writeln!(err, "shale: no answer in time");
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::backend::AccountRow;
    use crate::extension::chat::testkit::Rig;
    use std::sync::Mutex;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_string()).collect()
    }

    /// The list of accounts in memory.
    struct Book(Mutex<Vec<AccountRow>>);

    impl AccountBook for Book {
        fn rows(&self) -> Vec<AccountRow> {
            self.0.lock().unwrap().clone()
        }

        fn save(&self, row: &AccountRow) {
            let mut rows = self.0.lock().unwrap();
            rows.retain(|r| r.id != row.id);
            rows.push(row.clone());
        }

        fn remove(&self, id: &str) {
            self.0.lock().unwrap().retain(|r| r.id != id);
        }
    }

    /// A command's environment over the fake chat add-on of the rig, with a browser that answers the sign-in.
    fn env(rig: &Rig, rows: Vec<AccountRow>) -> Env {
        let open_url: super::super::backend::OpenUrl = Arc::new(|url: &str| {
            let port: u16 = url.split("127.0.0.1%3A").nth(1).and_then(|r| r.split("%2F").next()).and_then(|p| p.parse().ok()).ok_or("no redirect address")?;
            let state = url.split("state=").nth(1).map(|s| s.split('&').next().unwrap_or(s).to_string()).ok_or("no state")?;
            std::thread::spawn(move || {
                use std::io::Read;
                if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                    let _ = s.write_all(format!("GET /?code=CLI-CODE&state={state} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes());
                    let mut sink = String::new();
                    let _ = s.read_to_string(&mut sink);
                }
            });
            Ok(())
        });
        Env { link: rig.link(), dir: rig._dir.join("addon"), spool: rig._dir.join("spool-command"), addon: rig.addon.clone(), book: Arc::new(Book(Mutex::new(rows))), open_url, patience: Duration::from_secs(60) }
    }

    fn row(id: &str) -> AccountRow {
        AccountRow { id: id.into(), user_id: "@ada:example.org".into(), device_id: "DEV7".into(), homeserver: "https://example.org".into(), oauth: true }
    }

    // spec: CHAT-006
    #[test]
    fn chat_006_one_server_is_the_only_argument() {
        assert_eq!(parse(args(&["matrix.org"])), Ok("matrix.org".to_string()));
        assert!(parse(args(&[])).unwrap_err().contains("one server"));
        assert!(parse(args(&["a", "b"])).unwrap_err().contains("2 arguments"));
        assert!(parse(args(&["--bogus"])).unwrap_err().contains("unknown option"));
    }

    // spec: CHAT-006, EXT-182
    #[test]
    fn chat_006_the_versions_of_a_server_are_asked_of_the_helper_and_printed_and_a_refusal_is_an_error() {
        let rig = Rig::new("cli-versions");
        let env = env(&rig, vec![]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_to(args(&[]), &env, &mut out, &mut err, Duration::from_secs(60)), 2, "wrong arguments");
        assert!(String::from_utf8_lossy(&err).contains(USAGE));
        // the fake add-on has no action `versions`: its refusal is the words of the error and the exit code 1
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_to(args(&["matrix.example.org"]), &env, &mut out, &mut err, Duration::from_secs(60)), 1);
        assert!(out.is_empty() && String::from_utf8_lossy(&err).starts_with("shale: "), "{}", String::from_utf8_lossy(&err));
        let asked = rig.fake.requests(methods::INVOKE);
        assert_eq!((asked[0]["action"].as_str(), asked[0]["params"]["server"].as_str()), (Some("versions"), Some("matrix.example.org")));
    }

    // spec: CHAT-241
    #[test]
    fn chat_241_the_account_commands_read_their_arguments() {
        assert_eq!(parse_account("matrix-signin", args(&["--legacy", "@a:b.org"])), Ok(Account::SignIn { target: "@a:b.org".into(), legacy: true }));
        assert_eq!(parse_account("matrix-signout", args(&["--forget", "@a:b.org"])), Ok(Account::SignOut { account: "@a:b.org".into(), forget: true }));
        assert_eq!(parse_account("matrix-whoami", args(&["@a:b.org"])), Ok(Account::WhoAmI { account: "@a:b.org".into() }));
        assert_eq!(parse_account("matrix-accounts", args(&["--restore"])), Ok(Account::List { restore: true }));
        assert!(parse_account("matrix-signin", args(&[])).is_err() && parse_account("matrix-whoami", args(&["--x", "a"])).is_err() && parse_account("matrix-accounts", args(&["a"])).is_err());
    }

    // spec: CHAT-241, EXT-182
    #[test]
    fn chat_241_sign_in_who_am_i_and_sign_out_run_from_the_command_line_through_the_helper() {
        let rig = Rig::new("cli-account");
        let env = env(&rig, vec![]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_account_to("matrix-signin", args(&["@ada:example.org"]), &env, &mut out, &mut err), 0, "{}", String::from_utf8_lossy(&err));
        let said = String::from_utf8_lossy(&out).to_string();
        assert!(said.contains("Looking for the server") && said.contains("Signed in as @ada:example.org (device DEV1)") && !said.contains("CLI-CODE"), "{said}");
        let account = env.book.rows().remove(0);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_account_to("matrix-accounts", args(&[]), &env, &mut out, &mut err), 0);
        assert!(String::from_utf8_lossy(&out).contains("@ada:example.org (device DEV1) on https://example.org, signed in with OAuth 2.0"));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_account_to("matrix-whoami", args(&["@ada:example.org"]), &env, &mut out, &mut err), 0);
        assert_eq!(String::from_utf8_lossy(&out), "@ada:example.org on device DEV1\n");
        assert_eq!(run_account_to("matrix-whoami", args(&["@nobody:example.org"]), &env, &mut Vec::new(), &mut err), 1);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_account_to("matrix-signout", args(&["@ada:example.org"]), &env, &mut out, &mut err), 0, "{}", String::from_utf8_lossy(&err));
        assert!(String::from_utf8_lossy(&out).contains("Signed out @ada:example.org"));
        assert!(env.book.rows().is_empty() && super::super::session::read(&rig.addon, &account.id).unwrap().is_none(), "the account and its session are gone");
        assert_eq!(rig.fake.requests(methods::INVOKE).iter().map(|p| p["action"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>(), ["sign_in", "sign_in", "sign_out"]);
    }

    // spec: CHAT-241
    #[test]
    fn chat_241_a_command_that_gets_no_answer_in_time_says_so_and_a_restore_names_the_account_that_lost_its_session() {
        let rig = Rig::new("cli-restore");
        let env = env(&rig, vec![row("cli-restore-a")]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_account_to("matrix-accounts", args(&["--restore"]), &env, &mut out, &mut err), 1, "one account could not be restored");
        assert!(String::from_utf8_lossy(&err).contains("@ada:example.org could not be restored"), "{}", String::from_utf8_lossy(&err));
        assert!(String::from_utf8_lossy(&out).contains("@ada:example.org (device DEV7)"));
        let slow = Env { patience: Duration::ZERO, ..env };
        let mut err = Vec::new();
        assert_eq!(run_account_to("matrix-signin", args(&["@ada:example.org"]), &slow, &mut Vec::new(), &mut err), 1);
        assert!(String::from_utf8_lossy(&err).contains("no answer in time"));
    }
}
