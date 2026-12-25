//! The launcher of a chat helper that reaches its servers through the connection broker (EXT-173, EXT-178, ADR-0072 decision 2 "own limited network", ADR-0065,
//! SEC-071; the way the spike of EXT-160 ran). The helper keeps **no network and no resolver**: its sandbox is the one of every add-on helper
//! (`extension_helper`, EXT-031) plus one unix socket of its own in its data folder, the socket of the forwarder that its HTTP client dials, and the broker's
//! endpoint, which is its only way out. The broker is made for the run with the **grant** of the add-on's accounts: the homeserver and the account service
//! as the accounts' own servers (a homeserver may be on a private network, which an extra host may not be; an orchestrator decision the owner still has to
//! confirm) and the hosts that were put on the list at run time (EXT-172, [`hosts_for`](super::hosts::hosts_for)). The broker resolves, classifies, pins
//! and checks the TLS server name of every connection, and refuses every other host.
//!
//! The command that started the helper is **kept** with the launcher for as long as the helper runs: the broker ends with it. The grant is fixed when the
//! helper starts, so a host that appears later makes the window stop the helper and start it again (EXT-172). Linux and macOS only: on Windows the helper runs in
//! process (EXT-178) and the same limit is a connector of its own.

use super::hosts::{hosts_for, refresh_own, RunHosts};
use crate::extension::launch::{exchange_dir, work_dir, Launcher, Link};
use crate::extension::services::spool::{make_folder, IN, OUT};
use crate::grant::Grant;
use shale_source_protocol::Capabilities;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

/// The add-ons whose helper is started behind the broker: the chat add-ons that are handed their own session (the Matrix one).
pub fn brokered(id: &str) -> bool {
    super::services::SESSION_ADDONS.contains(&id)
}

/// What the helper calls the forwarder's socket in the exchange folder's `out` (it is not one of the files of `[storage]`, EXT-490).
pub const FORWARD_SOCKET: &str = "f.sock";
/// The variable that gives the helper the broker's endpoint.
pub const BROKER_VARIABLE: &str = "SHALE_BROKER_SOCKET";
/// The variable that names the exchange folder to the helper (EXT-481); the helper's crate has its own constant of the same name.
pub const EXCHANGE_VARIABLE: &str = "SHALE_EXCHANGE";

/// The grant of a run: each host at its port as an own server of the accounts.
pub fn grant_for(hosts: &[(String, u16)]) -> Grant {
    hosts.iter().fold(Grant::new().named("the chat add-on"), |grant, (host, port)| grant.own(host, &[*port]))
}

/// Starts the helper of a chat add-on behind the broker.
pub struct BrokeredLauncher {
    id: String,
    exe: PathBuf,
    data_root: PathBuf,
    hosts: Arc<RunHosts>,
    /// The manifest has a `[storage]` (EXT-490): the helper may write its data folder.
    storage: bool,
    /// The command keeps the broker of the run alive until it is dropped.
    kept: Option<Command>,
}

impl BrokeredLauncher {
    pub fn new(id: &str, exe: PathBuf, data_root: PathBuf) -> BrokeredLauncher {
        BrokeredLauncher { id: id.to_string(), exe, data_root, hosts: hosts_for(id), storage: false, kept: None }
    }

    /// The helper has a `[storage]` or not.
    pub fn storage(mut self, storage: bool) -> BrokeredLauncher {
        self.storage = storage;
        self
    }
}

impl Launcher for BrokeredLauncher {
    fn launch(&mut self) -> io::Result<Link> {
        // the broker of the run that ended goes first
        self.kept = None;
        let dir = work_dir(&self.data_root, &self.id);
        std::fs::create_dir_all(&dir)?;
        let mut policy = crate::extension::sandbox::policy(&self.exe, &dir, &Capabilities { storage: self.storage, ..Capabilities::default() });
        // the exchange folder (EXT-481): the helper reads `in` and writes `out`; it cannot remove or replace `out` itself (on macOS by name, on Linux Landlock gives no right in the folder above)
        let exchange = std::path::absolute(exchange_dir(&self.data_root, &self.id))?;
        let (read, write) = (exchange.join(IN), exchange.join(OUT));
        for folder in [&exchange, &read, &write] {
            make_folder(folder)?;
        }
        policy.read.push(read);
        policy.write.push(write.clone());
        let forward = std::path::absolute(write.join(FORWARD_SOCKET))?;
        policy.unix_sockets.push(forward.clone());
        // the helper's forwarder listens on that socket, in the exchange folder, for the connections of its own client (EXT-173): on macOS the profile names `bind` and
        // `accept` for that one socket (without it: `deny(1) network-bind <folder>/f.sock`, macOS 27.2 arm64, #1046); Landlock does not restrict a bind there
        #[cfg(target_os = "macos")]
        {
            policy.listen_sockets.push(forward);
            policy.pinned.push(write);
            // its client checks the servers' certificates itself, with the system's verifier: the trust services of EXT-079
            policy.macos_tls = true;
        }
        // the accounts that are there already have their hosts from the start, not only after a sign-in of this run (EXT-173)
        refresh_own(&self.hosts, &dir);
        let hosts = self.hosts.union();
        let link = crate::program::Link::new(format!("addon/{}/helper", self.id), grant_for(&hosts));
        let (mut cmd, endpoint) = crate::program::confined_net(&self.exe, &policy, &link).map_err(io::Error::other)?;
        cmd.env_clear().current_dir(&dir).env(BROKER_VARIABLE, endpoint).env(EXCHANGE_VARIABLE, &exchange).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = crate::program::spawn(&mut cmd)?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("the helper has no stdio pipes"));
        };
        // this grant is what the helper's broker has: a host that comes later is a change
        self.hosts.mark_started();
        self.kept = Some(cmd);
        Ok(Link { reader: Box::new(stdout), writer: Box::new(stdin), process: Some(child) })
    }
}

#[cfg(test)]
mod tests {
    use super::super::hosts::accounts_hosts;
    use super::*;
    use serde_json::json;

    // spec: EXT-481
    #[test]
    fn ext_481_the_host_and_the_helper_agree_on_the_exchange_folder() {
        // the add-on's crate holds the same three texts (its net_tests): the host does not link it here (CHAT-001)
        assert_eq!((EXCHANGE_VARIABLE, IN, OUT), ("SHALE_EXCHANGE", "in", "out"));
    }

    // spec: EXT-173, EXT-178
    #[test]
    fn ext_173_the_helper_of_the_session_add_on_is_started_behind_the_broker_and_no_other() {
        assert!(brokered("matrix") && !brokered("zammad") && !brokered("caldav"));
    }

    // spec: EXT-173, EXT-172
    #[test]
    fn ext_173_the_grant_of_a_run_holds_the_hosts_of_the_accounts_at_their_ports_and_nothing_else() {
        let grant = grant_for(&[("hs.example.org".to_string(), 443), ("auth.example.org".to_string(), 8448), ("hs.example.org".to_string(), 8448)]);
        assert!(grant.is_own("hs.example.org", 443) && grant.is_own("hs.example.org", 8448) && grant.is_own("auth.example.org", 8448), "the accounts' servers are their own");
        assert!(!grant.permits("auth.example.org", 443), "the port that was granted only");
        assert!(!grant.permits("example.org", 443) && !grant.permits("1.1.1.1", 443), "every other host is refused");
        assert!(grant_for(&[]).check("hs.example.org", 443).is_err(), "no account, no host");
    }

    // spec: EXT-173
    #[test]
    fn ext_173_the_hosts_of_the_accounts_that_are_there_come_from_the_list_of_the_add_on_when_the_helper_starts() {
        let dir = test_dir::TestDir::new("brokered-accounts");
        assert!(accounts_hosts(&dir).is_empty(), "no list, no accounts");
        let list = json!({"accounts": [
            {"id": "a1", "homeserver": "https://matrix.example.org", "hosts": ["auth.example.org", "media.example.org:8443", "*.cdn.example.org"]},
            {"id": "a2", "homeserver": "https://other.example.net:8448/"},
            {"id": "", "homeserver": "https://nobody.example.org"},
            {"id": "a3", "homeserver": "not an address"}
        ]});
        std::fs::write(dir.join("accounts.json"), list.to_string()).unwrap();
        assert_eq!(
            accounts_hosts(&dir),
            [
                ("a1".to_string(), vec![("auth.example.org".to_string(), 443), ("matrix.example.org".to_string(), 443), ("media.example.org".to_string(), 8443)]),
                ("a2".to_string(), vec![("other.example.net".to_string(), 8448)]),
                ("a3".to_string(), vec![])
            ],
            "the homeserver and the account service's servers, a pattern left out"
        );
        std::fs::write(dir.join("accounts.json"), b"damaged").unwrap();
        assert!(accounts_hosts(&dir).is_empty());
    }

    // spec: EXT-173
    #[test]
    fn ext_173_a_start_of_the_launcher_fills_the_own_hosts_of_the_existing_accounts_before_it_makes_the_grant() {
        let data = test_dir::TestDir::new("brokered-own");
        let work = work_dir(&data, "brokered-own-test");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("accounts.json"), json!({"accounts": [{"id": "x1", "homeserver": "https://hs.example.org", "hosts": ["mas.example.org"]}]}).to_string()).unwrap();
        let mut launcher = BrokeredLauncher::new("brokered-own-test", data.join("no-such-helper"), data.to_path_buf());
        assert!(launcher.launch().is_err(), "there is no helper");
        // (the grant was made from the accounts before the helper was asked for)
        assert_eq!(launcher.hosts.union(), [("hs.example.org".to_string(), 443), ("mas.example.org".to_string(), 443)]);
    }

    // spec: EXT-173, EXT-031
    #[test]
    fn ext_173_a_helper_that_is_not_there_is_not_started_and_the_grant_stays_pending() {
        let dir = test_dir::TestDir::new("brokered-launch");
        let mut launcher = BrokeredLauncher::new("brokered-launch-test", dir.join("no-such-helper"), dir.to_path_buf());
        launcher.hosts.allow("m1", "hs.example.org", 443).unwrap();
        assert!(launcher.launch().is_err(), "no program, or no broker on this system: never a helper without its limit");
        assert!(launcher.hosts.grant_changed(), "the helper did not start, so the grant was not taken");
    }
}
