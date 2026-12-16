//! The policies around the connection broker (SEC-067, SEC-071, SEC-072, ADR-0065 section 5.4): the broker's own sandbox, and
//! what a program that connects through the broker keeps of its policy. Pure functions, built and tested on every system.
//!
//! The broker (`shale --broker`) reads the system, its own program and nothing of the person's home, writes only in the folder of
//! its endpoint, has the network (it makes the connections) and the name resolver (it resolves), and gets none of Shale's
//! environment. A program that connects through it has **no network and no resolver**: an empty network namespace on Linux, no network
//! rule on macOS, and the one socket of its endpoint to connect to.

use super::{install_dirs, system_read};
use crate::sandbox::curl::resolver_sockets_where;
use crate::sandbox::{Budget, Env, Policy, Target};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder of the system's own resolver, which `/etc/resolv.conf` is a link into on a system with `systemd-resolved`.
const RESOLVER_FOLDER: &str = "/run/systemd/resolve";

/// The variables of Shale's environment that the broker gets: what Windows and the locale need to start a program, nothing
/// of Shale's own (no token, no proxy: the system's proxy comes in the broker's spec, ADR-0065 5.9).
const BROKER_ENV: [&str; 6] = ["SystemRoot", "windir", "SystemDrive", "TEMP", "TMP", "LANG"];

/// The sandbox of `shale --broker` (`exe` is Shale's own program) with its endpoint folder `dir`.
pub fn policy(exe: &Path, dir: &Path) -> Policy {
    let mut read = system_read();
    read.push(PathBuf::from(RESOLVER_FOLDER));
    read.extend(install_dirs(exe));
    let mut unix_sockets = resolver_sockets_where(&|p| p.exists());
    unix_sockets.push(dir.to_path_buf());
    Policy {
        read,
        write: vec![PathBuf::from("/dev/null"), dir.to_path_buf()],
        network: true,
        ports: vec![],
        unix_sockets,
        #[cfg(any(target_os = "macos", test))]
        listen_sockets: vec![dir.to_path_buf()],
        budget: Budget::default(),
        env: Env::Clean(BROKER_ENV.iter().map(OsString::from).collect()),
        desktop: false,
        target: Target::Public,
        ..Policy::default()
    }
}

/// `policy` for a program that connects through the broker whose endpoint is the socket `endpoint`: no network (so no port),
/// no resolver file or socket (the program never looks up a name), and the endpoint as the one unix socket added. Everything
/// else, the files and the budget, is the program's own. The endpoint is named as such too, for the Windows AppContainer.
pub fn through(policy: &Policy, endpoint: &Path) -> Policy {
    let resolver = resolver_sockets_where(&|_| true);
    let mut p = policy.clone();
    p.network = false;
    p.ports.clear();
    p.read.retain(|r| r != Path::new(RESOLVER_FOLDER));
    p.unix_sockets.retain(|s| !resolver.contains(s));
    p.unix_sockets.push(endpoint.to_path_buf());
    p.broker_endpoint = Some(endpoint.to_path_buf());
    p
}

#[cfg(test)]
#[path = "broker_tests.rs"]
mod tests;
