//! `shale matrix-versions <server>` (CHAT-006): asks a Matrix server which versions of the protocol it speaks,
//! through the Matrix thread, without a window. It is the first command that uses the thread end to end, a
//! quick check of a homeserver and of this build's TLS, and a way to try the client against the test stack.

use super::services::host_config;
use shale_addon_matrix::{Command, Config, Event, MatrixHandle, SignInStep};
use std::io::Write;
use std::time::{Duration, Instant};

pub const USAGE: &str = "usage: shale matrix-versions <server name or homeserver address>";

/// How long the server has to answer.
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

/// The command: the exit code (0 the versions are printed, 1 the server did not answer, 2 wrong arguments).
pub fn run(args: impl IntoIterator<Item = String>) -> i32 {
    run_to(args, &mut std::io::stdout(), &mut std::io::stderr(), TIMEOUT)
}

/// [`run`] with its output and patience given.
fn run_to(args: impl IntoIterator<Item = String>, out: &mut dyn Write, err: &mut dyn Write, timeout: Duration) -> i32 {
    let server = match parse(args) {
        Ok(server) => server,
        Err(message) => {
            let _ = writeln!(err, "shale: {message}\n{USAGE}");
            return 2;
        }
    };
    let handle = match MatrixHandle::spawn(host_config(), || {}) {
        Ok(handle) => handle,
        Err(message) => {
            let _ = writeln!(err, "shale: {message}");
            return 1;
        }
    };
    handle.send(Command::ServerVersions { server });
    match handle.recv_timeout(timeout) {
        Some(Event::ServerVersions { server, versions }) => {
            let _ = writeln!(out, "{server} speaks Matrix {}", versions.join(", "));
            0
        }
        Some(Event::Failed { message, .. }) => {
            let _ = writeln!(err, "shale: {message}");
            1
        }
        _ => {
            let _ = writeln!(err, "shale: the server did not answer");
            1
        }
    }
}

// ---------------------------------------------------------------- accounts (CHAT-241)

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

/// The command: the exit code (0 done, 1 it did not work, 2 wrong arguments).
pub fn run_account(command: &str, args: impl IntoIterator<Item = String>) -> i32 {
    let config = host_config();
    let patience = config.signin_timeout + Duration::from_secs(60);
    run_account_to(command, args, config, &mut std::io::stdout(), &mut std::io::stderr(), patience)
}

/// [`run_account`] with its files, output and patience given.
fn run_account_to(command: &str, args: impl IntoIterator<Item = String>, config: Config, out: &mut dyn Write, err: &mut dyn Write, patience: Duration) -> i32 {
    let request = match parse_account(command, args) {
        Ok(request) => request,
        Err(message) => {
            let _ = writeln!(err, "shale: {message}\n{ACCOUNT_USAGE}");
            return 2;
        }
    };
    let handle = match MatrixHandle::spawn(config, || {}) {
        Ok(handle) => handle,
        Err(message) => {
            let _ = writeln!(err, "shale: {message}");
            return 1;
        }
    };
    handle.send(match request {
        Account::SignIn { target, legacy } => Command::SignIn { account: None, target, legacy },
        Account::SignOut { account, forget: false } => Command::SignOut { account },
        Account::SignOut { account, forget: true } => Command::ForgetLocally { account },
        Account::WhoAmI { account } => Command::WhoAmI { account },
        Account::List { restore: false } => Command::ListAccounts,
        Account::List { restore: true } => Command::Restore,
    });
    let deadline = Instant::now() + patience;
    let mut restore_failed = false;
    while let Some(event) = deadline.checked_duration_since(Instant::now()).and_then(|left| handle.recv_timeout(left)) {
        match event {
            Event::SignInProgress { step } => {
                let _ = match step {
                    SignInStep::Discovering => writeln!(out, "Looking for the server …"),
                    SignInStep::ClientRegistered { reused: true } => writeln!(out, "Shale is known to the account service."),
                    SignInStep::ClientRegistered { reused: false } => writeln!(out, "Shale registered itself at the account service."),
                    SignInStep::WaitingForBrowser { url } => writeln!(out, "Your browser was asked to open the sign-in page. If it did not open, open this address yourself:\n{url}"),
                    SignInStep::Finishing => writeln!(out, "Finishing the sign-in …"),
                };
            }
            Event::SignedIn { account, restored: true } => {
                let _ = writeln!(out, "Restored {} (device {}) from the keyring and its store", account.user_id, account.device_id);
            }
            Event::RestoreFailed { account, message } => {
                restore_failed = true;
                let _ = writeln!(err, "shale: {} could not be restored: {message}", account.user_id);
            }
            Event::Accounts(accounts) => {
                if accounts.is_empty() {
                    let _ = writeln!(out, "No Matrix account on this computer.");
                }
                for account in &accounts {
                    let _ = writeln!(out, "{} (device {}) on {}, signed in with {}", account.user_id, account.device_id, account.homeserver, if account.oauth { "OAuth 2.0" } else { "single sign-on" });
                }
                return i32::from(restore_failed);
            }
            Event::SignedIn { account, restored: false } => {
                let _ = writeln!(out, "Signed in as {} (device {}) on {}", account.user_id, account.device_id, account.homeserver);
                return 0;
            }
            Event::WhoAmI { user_id, device_id, .. } => {
                let _ = writeln!(out, "{user_id} on device {device_id}");
                return 0;
            }
            Event::SignedOut { account } => {
                let _ = writeln!(out, "Signed out {}: its device was ended on the server and removed here.", account.user_id);
                return 0;
            }
            Event::Forgotten { account } => {
                let _ = writeln!(out, "Removed {} from this computer. Its device still exists on the server.", account.user_id);
                return 0;
            }
            Event::Failed { message, .. } => {
                let _ = writeln!(err, "shale: {message}");
                return 1;
            }
            _ => {}
        }
    }
    // nobody answered: a sign-in that still waits for the browser is given up, so that nothing of it is left
    handle.send(Command::CancelSignIn);
    let _ = writeln!(err, "shale: no answer in time");
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-241
    #[test]
    fn chat_241_the_account_commands_read_their_arguments() {
        assert_eq!(parse_account("matrix-signin", args(&["@alice:example.org"])), Ok(Account::SignIn { target: "@alice:example.org".into(), legacy: false }));
        assert_eq!(parse_account("matrix-signin", args(&["--legacy", "example.org"])), Ok(Account::SignIn { target: "example.org".into(), legacy: true }));
        assert_eq!(parse_account("matrix-signout", args(&["--forget", "@a:b.c"])), Ok(Account::SignOut { account: "@a:b.c".into(), forget: true }));
        assert_eq!(parse_account("matrix-signout", args(&["@a:b.c"])), Ok(Account::SignOut { account: "@a:b.c".into(), forget: false }));
        assert_eq!(parse_account("matrix-whoami", args(&["@a:b.c"])), Ok(Account::WhoAmI { account: "@a:b.c".into() }));
        assert_eq!(parse_account("matrix-accounts", args(&[])), Ok(Account::List { restore: false }));
        assert_eq!(parse_account("matrix-accounts", args(&["--restore"])), Ok(Account::List { restore: true }));
        assert!(parse_account("matrix-accounts", args(&["x"])).unwrap_err().contains("takes no argument"));
        assert!(parse_account("matrix-signin", args(&[])).unwrap_err().contains("one user ID or server is needed"));
        assert!(parse_account("matrix-whoami", args(&["a", "b"])).unwrap_err().contains("one account is needed"));
        assert_eq!(parse_account("matrix-whoami", args(&["--legacy", "a"])), Err("unknown option --legacy".to_string()), "a flag of another command");
        assert_eq!(parse_account("matrix-signin", args(&["--forget", "a"])), Err("unknown option --forget".to_string()));
        assert!(parse_account("matrix-other", args(&["a"])).unwrap_err().contains("unknown command"));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_account_to("matrix-signin", args(&[]), host_config(), &mut out, &mut err, Duration::from_secs(1)), 2);
        assert!(String::from_utf8(err).unwrap().contains(ACCOUNT_USAGE) && out.is_empty());
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    // spec: CHAT-006
    #[test]
    fn chat_006_one_server_is_the_only_argument() {
        assert_eq!(parse(args(&["matrix.org"])), Ok("matrix.org".to_string()));
        assert!(parse(args(&[])).unwrap_err().contains("one server is needed"));
        assert!(parse(args(&["a", "b"])).unwrap_err().contains("one server is needed"));
        assert_eq!(parse(args(&["--x"])), Err("unknown option --x".to_string()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_to(args(&[]), &mut out, &mut err, Duration::from_secs(1)), 2);
        assert!(String::from_utf8(err).unwrap().contains(USAGE));
        assert!(out.is_empty());
    }
}
