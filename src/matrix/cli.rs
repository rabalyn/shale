//! `shale matrix-versions <server>` (CHAT-006): asks a Matrix server which versions of the protocol it speaks,
//! through the Matrix thread, without a window. It is the first command that uses the thread end to end, a
//! quick check of a homeserver and of this build's TLS, and a way to try the client against the test stack.

use super::{Command, Event, MatrixHandle};
use std::io::Write;
use std::time::Duration;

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
    let handle = match MatrixHandle::spawn(|| {}) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::tests::PretendServer;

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

    // spec: CHAT-006
    #[test]
    fn chat_006_the_versions_of_a_server_are_printed_and_a_dead_server_is_an_error() {
        let server = PretendServer::start("{\"versions\":[\"v1.1\",\"v1.5\"]}");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_to(args(&[&server.address()]), &mut out, &mut err, Duration::from_secs(20)), 0, "{}", String::from_utf8_lossy(&err));
        let said = String::from_utf8(out).unwrap();
        assert!(said.contains(&server.address()) && said.contains("v1.1, v1.5"), "{said}");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_to(args(&[&PretendServer::closed_address()]), &mut out, &mut err, Duration::from_secs(20)), 1);
        assert!(out.is_empty() && String::from_utf8(err).unwrap().starts_with("shale: "));
    }

    // spec: CHAT-006
    #[test]
    fn chat_006_a_server_that_never_answers_ends_with_a_message() {
        let server = PretendServer::silent();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_to(args(&[&server.address()]), &mut out, &mut err, Duration::from_millis(300)), 1);
        assert!(String::from_utf8(err).unwrap().contains("the server did not answer"));
    }
}
