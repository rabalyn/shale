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

use super::hosts::{hosts_for, RunHosts};
use crate::extension::launch::{work_dir, Launcher, Link};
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

/// What the helper calls the forwarder's socket in its data folder.
pub const FORWARD_SOCKET: &str = "f.sock";
/// The variable that gives the helper the broker's endpoint.
pub const BROKER_VARIABLE: &str = "SHALE_BROKER_SOCKET";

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
    /// The command keeps the broker of the run alive until it is dropped.
    kept: Option<Command>,
}

impl BrokeredLauncher {
    pub fn new(id: &str, exe: PathBuf, data_root: PathBuf) -> BrokeredLauncher {
        BrokeredLauncher { id: id.to_string(), exe, data_root, hosts: hosts_for(id), kept: None }
    }
}

impl Launcher for BrokeredLauncher {
    fn launch(&mut self) -> io::Result<Link> {
        // the broker of the run that ended goes first
        self.kept = None;
        let dir = work_dir(&self.data_root, &self.id);
        std::fs::create_dir_all(&dir)?;
        let mut policy = crate::extension::sandbox::policy(&self.exe, &dir, &Capabilities::default());
        policy.unix_sockets.push(std::path::absolute(dir.join(FORWARD_SOCKET))?);
        let hosts = self.hosts.union();
        let link = crate::program::Link::new(format!("addon/{}/helper", self.id), grant_for(&hosts));
        let (mut cmd, endpoint) = crate::program::confined_net(&self.exe, &policy, &link).map_err(io::Error::other)?;
        cmd.env_clear().current_dir(&dir).env(BROKER_VARIABLE, endpoint).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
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
    use super::*;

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
