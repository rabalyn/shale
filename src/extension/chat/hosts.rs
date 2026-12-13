//! Run-time host grants of a chat add-on (EXT-172, ADR-0072 decision 2, ADR-0065): the hosts that appear while an account is open (a delegation
//! `.well-known`, the account service of the homeserver, a media host) are put on the account's list by a request of the add-on, `net/allow`
//! (protocol feature `net-allow`). The host checks each one with what it can check **without waiting** (the request is answered on the supervisor's
//! thread): the name must be a server name or an address in its usual form (SEC-073), an address must be a public one (SEC-065), the list has a
//! limit, and nothing else. The broker, which resolves, classifies and pins every address of a name again for **every connection** (SEC-065, SEC-066),
//! is the check that cannot be got round: a name that points inside the network is refused there, whatever this list says.
//!
//! **The broker's grant is fixed when the helper starts** (ADR-0065: the broker of a run is made with the grant of that run). A host that is put on the list
//! while the helper runs is therefore a **new grant**: [`RunHosts::allow`] notes that the list changed, the window stops the helper at a safe point (no
//! long task of the add-on is going, `AddonsApp::tick`) and the next start makes the broker again with the whole list ([`RunHosts::union`]); the helper
//! opens its accounts again with `account/open`. A host that is on the list already changes nothing and costs no restart.
//!
//! The list feeds the grant of the account's broker endpoint ([`RunHosts::grant`]: the account's grant, the hosts of this list and the hosts the person
//! approved when a redirect asked, `connector_hosts`). A redirect to a host that is not on the list is not followed and adds nothing: only this
//! request adds a host, never a redirect.

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The most hosts one account has on its list at run time.
pub const MAX_RUN_HOSTS: usize = 64;

/// Why a host is not put on the list, in words for the add-on and the log (the text names no secret).
fn refusal(host: &str, why: &str) -> String {
    format!("{host:?} is not put on the list of the account: {why}")
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// An open flow of the host with the add-on; the helper is not stopped for a new grant while one is.
pub struct FlowGuard(Arc<RunHosts>);

impl Drop for FlowGuard {
    fn drop(&mut self) {
        self.0.flows.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a `net/allow` asks for: the host and port, whether it is a redirect the helper did not follow (and where from), and the account.
pub struct Ask {
    pub account: String,
    pub host: String,
    pub port: u16,
    pub redirect: bool,
    /// `host:port` the request was sent on from.
    pub from: Option<String>,
    /// The redirect was of a request that has a body (a 307 or 308).
    pub with_body: bool,
}

/// What [`RunHosts::decide`] came to.
#[derive(Debug)]
pub enum Decision {
    /// The host is on the list now.
    Allowed,
    /// The person is asked (`connector_hosts::post`); until they answer the request is refused.
    NeedsApproval(crate::http_redirect::HttpError),
}

/// The hosts the add-on asked for, by account.
#[derive(Default)]
pub struct RunHosts {
    by_account: Mutex<BTreeMap<String, Vec<(String, u16)>>>,
    /// The hosts an account has from the start: its homeserver and the account service the homeserver names (granted as the account's own, EXT-173).
    own: Mutex<BTreeMap<String, Vec<(String, u16)>>>,
    /// A host was put on a list since the helper started: its broker has the old grant.
    changed: AtomicBool,
    /// The helper runs in this process (Windows and macOS, EXT-178): it has no broker and so no grant that a host could be missing from.
    in_process: AtomicBool,
    /// How many flows (a sign-in, any `invoke` of the host) are open: the helper is not stopped for a new grant while one is (EXT-172).
    flows: AtomicUsize,
}

impl RunHosts {
    /// The host in its usual form when it passes the checks that need no waiting: a server name or an address (SEC-073), a public address (SEC-065), a port.
    fn checked(host: &str, port: u16) -> Result<String, String> {
        if port == 0 {
            return Err(refusal(host, "port 0 is no port"));
        }
        // the usual form of the name: a number-like name, a zone id or a broken name is no host (SEC-073)
        let name = crate::http_curl::normalize_host(host).map_err(|e| refusal(host, &e))?;
        if let Ok(ip) = name.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
            if !crate::netguard::is_public(ip) {
                return Err(refusal(&name, "it is an address inside a network, and a chat server is reached on the public internet only"));
            }
        }
        Ok(name)
    }

    fn insert(&self, account: &str, name: String, port: u16) -> Result<(), String> {
        // a host that the broker has in its grant already (of another account, or an own host of this one) is no new grant
        let known = self.union().contains(&(name.clone(), port));
        let mut all = lock(&self.by_account);
        let list = all.entry(account.to_string()).or_default();
        if list.iter().any(|(h, p)| *h == name && *p == port) {
            return Ok(());
        }
        if list.len() >= MAX_RUN_HOSTS {
            return Err(refusal(&name, &format!("the account has {MAX_RUN_HOSTS} hosts on its list already")));
        }
        list.push((name, port));
        if !known {
            self.changed.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Puts `host` and `port` on the list of `account`, or says why not. Asking again for a host that is on it is no error.
    /// Built for tests only: the add-on's request goes through [`RunHosts::decide`].
    #[cfg(test)]
    pub fn allow(&self, account: &str, host: &str, port: u16) -> Result<(), String> {
        let name = RunHosts::checked(host, port)?;
        self.insert(account, name, port)
    }

    /// The answer to `net/allow` (EXT-172). A host that fails the checks that need no waiting is refused. For a **grant** (`redirect` false: the homeserver the
    /// person typed, the account service it names, a media host) the host goes on the list: the broker resolves, classifies and pins every address again for
    /// every connection. For a **redirect** to a host that is not on the list (`redirect` true) the person is asked, with the question of `connector_hosts`
    /// ("Allow redirects to ... for this connector", SEC-066): the host goes on the list only when `approved` (the entries the person approved) has it, and any
    /// other is a question and the request is refused for now; the helper has failed its own request already and asks again after a yes.
    pub fn decide(&self, ask: &Ask, approved: &[String], connector: &str) -> Result<Decision, String> {
        let name = RunHosts::checked(&ask.host, ask.port)?;
        let approved_here = approved.iter().filter_map(|e| crate::grant::Grant::entry(e).ok()).any(|(h, p)| h == name && p == ask.port);
        // the account's own server as its record says now: after "this is the new address of my server" (EXT-181) the record names the new host, which the helper's
        // list does not have until it starts again, and a redirect to it is the move the person said yes to
        let own_here = lock(&self.own).get(&ask.account).is_some_and(|hosts| hosts.iter().any(|(h, p)| *h == name && *p == ask.port));
        if !ask.redirect || approved_here || own_here {
            self.insert(&ask.account, name, ask.port)?;
            return Ok(Decision::Allowed);
        }
        let origin = |text: &str| crate::http_curl::Origin::parse(text).map_err(|e| refusal(&name, &e.to_string()));
        let to = origin(&format!("https://{}", if ask.port == 443 { name.clone() } else { format!("{name}:{}", ask.port) }))?;
        let from = match ask.from.as_deref().map(|f| origin(&format!("https://{f}"))) {
            Some(Ok(from)) => from,
            // no address of where it came from: the question names the new host twice
            _ => to.clone(),
        };
        Ok(Decision::NeedsApproval(crate::http_redirect::HttpError::NeedsApproval { connector: connector.to_string(), from: Box::new(from), to: Box::new(to), with_body: ask.with_body }))
    }

    /// Every host of every account, its own and the ones asked for at run time, once each, in a fixed order: the grant of the broker of the helper that starts now
    /// (one helper serves all accounts, EXT-178).
    pub fn union(&self) -> Vec<(String, u16)> {
        let mut all: Vec<(String, u16)> = lock(&self.own).values().chain(lock(&self.by_account).values()).flatten().cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    /// The helper starts with [`RunHosts::union`] as it is now: nothing is pending. (The in-process helper has no broker and no grant to take, `set_in_process`.)
    #[cfg(any(unix, test))]
    pub fn mark_started(&self) {
        self.changed.store(false, Ordering::SeqCst);
    }

    /// A host was put on a list after the helper took its grant, so it has to start again to reach it.
    pub fn grant_changed(&self) -> bool {
        !self.in_process.load(Ordering::SeqCst) && self.changed.load(Ordering::SeqCst)
    }

    /// The helper of this list runs in the process (EXT-178): the list is not a grant of a broker, so a new host is no reason to stop it.
    #[cfg(any(test, windows, target_os = "macos"))]
    pub fn set_in_process(&self) {
        self.in_process.store(true, Ordering::SeqCst);
    }

    /// The helper may be stopped for the new grant now: a host was added and **no flow is open** (EXT-172). A sign-in or any other `invoke` flow that is open
    /// makes the helper wait for the next safe point after it, so no flow is cut off in the middle.
    pub fn restart_due(&self) -> bool {
        self.grant_changed() && self.flows.load(Ordering::SeqCst) == 0
    }

    /// A flow is open until the guard is dropped.
    pub fn begin_flow(self: &Arc<Self>) -> FlowGuard {
        self.flows.fetch_add(1, Ordering::SeqCst);
        FlowGuard(Arc::clone(self))
    }

    /// The hosts of an account from the start (its homeserver and account service): what the launcher reads from the add-on's `accounts.json` when the helper
    /// starts and what a sign-in adds for the server the person typed; a change of them is a new grant like any.
    pub fn set_own(&self, account: &str, hosts: Vec<(String, u16)>) {
        let before = self.union();
        lock(&self.own).insert(account.to_string(), hosts);
        // a list that adds no host the broker lacks is no new grant
        if self.union().iter().any(|h| !before.contains(h)) {
            self.changed.store(true, Ordering::SeqCst);
        }
    }

    /// The account was closed or removed: what it asked for is forgotten, so the next run starts from the account's own hosts.
    pub fn forget(&self, account: &str) {
        lock(&self.by_account).remove(account);
        lock(&self.own).remove(account);
    }

    /// The hosts on the list of `account`, in the order they were asked for: what the UI shows next to the account (ADR-0072).
    /// Built for tests only until the broker's endpoint is made for an add-on's helper (EXT-173) and the page of an account shows the list.
    #[cfg(test)]
    pub fn entries(&self, account: &str) -> Vec<(String, u16)> {
        lock(&self.by_account).get(account).cloned().unwrap_or_default()
    }

    /// The grant of the account's broker endpoint: `base` (the account's own server and the hosts of its manifest), the hosts of this list and the hosts
    /// the person approved for redirects of the account (the question of `connector_hosts`, SEC-066), none of them with a login.
    /// Built for tests only until the broker's endpoint is made for an add-on's helper (EXT-173).
    #[cfg(test)]
    pub fn grant(&self, addon: &str, account: &str, base: crate::grant::Grant) -> crate::grant::Grant {
        use crate::extension::accounts::credential::redirect_key;
        let mut grant = base;
        for (host, port) in self.entries(account) {
            grant = grant.extra(&host, &[port]);
        }
        grant.approved(&crate::connector_hosts::approved(&redirect_key(addon, account)))
    }
}

/// The accounts of the add-on's own `accounts.json` (`<data>/shale/addons/<id>/`, the list the helper opens its accounts from) with the hosts each has from the start:
/// its homeserver and the servers of the account service that it recorded (EXT-173, EXT-181). A file that is not there or cannot be read is no accounts: the helper then
/// starts with what the person typed at the next sign-in. Only the host reads this file, on the supervisor's thread, and in the worker that ends a sign-in.
pub fn accounts_hosts(dir: &std::path::Path) -> Vec<(String, Vec<(String, u16)>)> {
    let Ok(text) = crate::fsutil::read_to_string(dir.join("accounts.json")) else { return Vec::new() };
    let Ok(file) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let origin = |url: &str| crate::http_curl::Origin::parse(url).ok().map(|o| (o.host, o.port));
    let mut out = Vec::new();
    for record in file["accounts"].as_array().into_iter().flatten() {
        let Some(id) = record["id"].as_str().filter(|i| !i.is_empty()) else { continue };
        let mut hosts: Vec<(String, u16)> = record["homeserver"].as_str().and_then(origin).into_iter().collect();
        // the account service's servers are `host` or `host:port`
        hosts.extend(record["hosts"].as_array().into_iter().flatten().filter_map(|h| h.as_str()).filter_map(|h| crate::grant::Grant::entry(h).ok()).filter(|(h, _)| !h.starts_with("*.")));
        hosts.sort();
        hosts.dedup();
        out.push((id.to_string(), hosts));
    }
    out
}

/// Reads the accounts of the add-on's folder again and makes each account's own hosts what its record says now (EXT-181): called when the helper starts, after a
/// sign-in has saved a record and after "this is the new address of my server" moved a homeserver. A host the broker of the running helper does not have is a new
/// grant (the helper starts again at the next safe point, EXT-172); a list that adds none is no change.
pub fn refresh_own(hosts: &RunHosts, dir: &std::path::Path) {
    for (account, own) in accounts_hosts(dir) {
        hosts.set_own(&account, own);
    }
}

/// The lists of the add-ons, one per add-on id for the whole run: the services that answer `net/allow` and the launcher that makes the grant of the next start
/// share one.
pub fn hosts_for(addon: &str) -> Arc<RunHosts> {
    Arc::clone(lock(registry()).entry(addon.to_string()).or_default())
}

/// Whether the helper of add-on `addon` is to be stopped now for a new grant: a host was added that its broker does not have, and no flow is open. An add-on
/// that never had a list has none (nothing is made).
pub fn restart_due(addon: &str) -> bool {
    lock(registry()).get(addon).is_some_and(|h| h.restart_due())
}

fn registry() -> &'static Mutex<HashMap<String, Arc<RunHosts>>> {
    static LISTS: OnceLock<Mutex<HashMap<String, Arc<RunHosts>>>> = OnceLock::new();
    LISTS.get_or_init(Default::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grant::Grant;

    // spec: EXT-172
    #[test]
    fn ext_172_a_host_that_appears_is_put_on_the_list_in_its_usual_form_and_once() {
        let hosts = RunHosts::default();
        hosts.allow("m1", "Matrix.Example.ORG.", 443).unwrap();
        hosts.allow("m1", "matrix.example.org", 443).unwrap();
        hosts.allow("m1", "auth.example.org", 8448).unwrap();
        hosts.allow("m2", "other.example.net", 443).unwrap();
        assert_eq!(hosts.entries("m1"), [("matrix.example.org".to_string(), 443), ("auth.example.org".to_string(), 8448)], "normalised, and asked for twice is on it once");
        assert_eq!(hosts.entries("m2").len(), 1, "the list of one account is not the list of another");
        hosts.forget("m1");
        assert!(hosts.entries("m1").is_empty() && hosts.entries("m2").len() == 1);
    }

    // spec: EXT-172
    #[test]
    fn ext_172_a_host_that_fails_the_checks_is_refused_with_the_reason() {
        let hosts = RunHosts::default();
        for (host, port, word) in [
            ("10.0.0.5", 443, "inside a network"),
            ("[::1]", 443, "inside a network"),
            ("127.0.0.1", 8008, "inside a network"),
            ("2130706433", 443, "bad server name"),
            ("a b", 443, "bad server name"),
            ("host.example", 0, "no port"),
            ("fe80::1%eth0", 443, "bad server name"),
        ] {
            let e = hosts.allow("m1", host, port).unwrap_err();
            assert!(e.contains(word), "{host}: {e}");
        }
        assert!(hosts.entries("m1").is_empty(), "nothing was added");
        hosts.allow("m1", "93.184.216.34", 443).unwrap();
        assert_eq!(hosts.entries("m1").len(), 1, "a public address is fine");
    }

    // spec: EXT-172, EXT-173
    #[test]
    fn ext_172_a_new_host_is_a_new_grant_and_the_helper_starts_again_to_have_it_and_a_known_host_costs_no_restart() {
        let hosts = RunHosts::default();
        hosts.set_own("m1", vec![("hs.example.org".into(), 443), ("mas.example.org".into(), 443)]);
        assert!(hosts.grant_changed(), "a first list is new to a helper that is not started yet");
        assert_eq!(hosts.union(), [("hs.example.org".to_string(), 443), ("mas.example.org".to_string(), 443)]);
        hosts.mark_started();
        assert!(!hosts.grant_changed(), "the helper started with this list");
        hosts.allow("m1", "hs.example.org", 443).unwrap();
        assert!(!hosts.grant_changed(), "the same host on the list again is not a change");
        hosts.set_own("m1", vec![("hs.example.org".into(), 443), ("mas.example.org".into(), 443)]);
        hosts.set_own("m2", vec![("hs.example.org".into(), 443)]);
        assert!(!hosts.grant_changed(), "nor is the same list of the account, or a host of it that another account has");
        hosts.allow("m1", "media.example.org", 443).unwrap();
        assert!(hosts.grant_changed(), "a host that appeared at run time: the broker has the old grant, so the helper has to start again");
        hosts.allow("m2", "media.example.org", 443).unwrap();
        assert_eq!(hosts.union().len(), 3, "one helper serves all accounts, so the grant holds a host once");
        hosts.mark_started();
        assert!(!hosts.grant_changed());
        assert!(!restart_due("hosts-test-never-asked"), "an add-on with no list has no change");
        hosts_for("hosts-test-a").allow("x", "a.example.org", 443).unwrap();
        assert!(restart_due("hosts-test-a") && Arc::ptr_eq(&hosts_for("hosts-test-a"), &hosts_for("hosts-test-a")));
    }

    fn ask(host: &str, redirect: bool, from: Option<&str>) -> Ask {
        Ask { account: "m1".into(), host: host.into(), port: 443, redirect, from: from.map(str::to_string), with_body: false }
    }

    // spec: EXT-172, SEC-066
    #[test]
    fn ext_172_a_grant_goes_on_the_list_and_a_redirect_is_a_question_unless_the_person_approved_it() {
        let hosts = RunHosts::default();
        assert!(matches!(hosts.decide(&ask("hs.example.org", false, None), &[], "Matrix (m1)").unwrap(), Decision::Allowed), "a grant: the broker checks every connection");
        assert!(matches!(hosts.decide(&ask("auth.elsewhere.net", false, None), &[], "Matrix (m1)").unwrap(), Decision::Allowed));
        let Decision::NeedsApproval(crate::http_redirect::HttpError::NeedsApproval { connector, from, to, with_body }) = hosts.decide(&ask("cdn.cdn.example", true, Some("hs.example.org:443")), &[], "Matrix (m1)").unwrap() else {
            panic!("a question")
        };
        assert_eq!((connector.as_str(), from.host.as_str(), to.host.as_str(), with_body), ("Matrix (m1)", "hs.example.org", "cdn.cdn.example", false));
        assert_eq!(hosts.entries("m1").len(), 2, "a question adds nothing");
        let approved = ["cdn.cdn.example".to_string()];
        assert!(matches!(hosts.decide(&ask("cdn.cdn.example", true, None), &approved, "c").unwrap(), Decision::Allowed), "after a yes the host goes on the list");
        assert_eq!(hosts.entries("m1").len(), 3);
        assert!(matches!(hosts.decide(&ask("93.184.216.34", true, None), &[], "c").unwrap(), Decision::NeedsApproval(_)), "a redirect without where it came from still asks");
        assert!(hosts.decide(&ask("10.1.1.1", true, None), &["10.1.1.1".to_string()], "c").is_err(), "no approval makes an address inside a network a host of a chat server");
        assert!(hosts.decide(&ask("10.1.1.1", false, None), &[], "c").is_err());
    }

    // spec: EXT-172, EXT-181
    #[test]
    fn ext_181_a_redirect_to_the_own_server_of_the_account_that_its_record_names_now_is_no_question_and_one_to_another_account_s_server_is() {
        let hosts = RunHosts::default();
        hosts.set_own("m1", vec![("new.example.org".into(), 443)]);
        assert!(matches!(hosts.decide(&ask("new.example.org", true, Some("old.example.org:443")), &[], "c").unwrap(), Decision::Allowed), "the moved homeserver");
        let other = Ask { account: "m2".into(), ..ask("new.example.org", true, None) };
        assert!(matches!(hosts.decide(&other, &[], "c").unwrap(), Decision::NeedsApproval(_)), "the own hosts are the account's own");
    }

    // spec: EXT-181
    #[test]
    fn ext_181_the_own_hosts_follow_the_records_of_the_add_on_after_a_sign_in_or_a_move_and_a_known_host_is_no_new_grant() {
        let dir = test_dir::TestDir::new("hosts-refresh");
        let hosts = RunHosts::default();
        hosts.mark_started();
        refresh_own(&hosts, &dir);
        assert!(!hosts.grant_changed() && hosts.union().is_empty(), "no list, no change");
        std::fs::write(dir.join("accounts.json"), serde_json::json!({"accounts": [{"id": "a1", "homeserver": "https://hs.example.org", "hosts": ["mas.example.org"]}]}).to_string()).unwrap();
        refresh_own(&hosts, &dir);
        assert_eq!(hosts.union(), [("hs.example.org".to_string(), 443), ("mas.example.org".to_string(), 443)]);
        assert!(hosts.grant_changed(), "a sign-in made a new grant");
        hosts.mark_started();
        refresh_own(&hosts, &dir);
        assert!(!hosts.grant_changed(), "the same list again changes nothing");
        std::fs::write(dir.join("accounts.json"), serde_json::json!({"accounts": [{"id": "a1", "homeserver": "https://new.example.org", "hosts": ["mas.example.org"]}]}).to_string()).unwrap();
        refresh_own(&hosts, &dir);
        assert!(hosts.grant_changed() && hosts.union().contains(&("new.example.org".to_string(), 443)), "a move of the homeserver is a new grant");
    }

    // spec: EXT-172
    #[test]
    fn ext_172_a_redirect_that_carried_a_body_is_a_question_that_says_so() {
        let hosts = RunHosts::default();
        let mut with_body = ask("new.example.org", true, Some("hs.example.org:443"));
        with_body.with_body = true;
        let Decision::NeedsApproval(crate::http_redirect::HttpError::NeedsApproval { with_body, .. }) = hosts.decide(&with_body, &[], "c").unwrap() else { panic!("a question") };
        assert!(with_body, "the window offers only \"this is the new address of my server\"");
    }

    // spec: EXT-172
    #[test]
    fn ext_172_no_open_flow_is_cut_off_by_a_new_grant_and_the_helper_is_stopped_at_the_next_safe_point() {
        let hosts = Arc::new(RunHosts::default());
        hosts.mark_started();
        let flow = hosts.begin_flow();
        let second = hosts.begin_flow();
        hosts.allow("m1", "new.example.org", 443).unwrap();
        assert!(hosts.grant_changed() && !hosts.restart_due(), "a flow is open: the helper keeps running");
        drop(flow);
        assert!(!hosts.restart_due(), "one flow is still open");
        drop(second);
        assert!(hosts.restart_due(), "the next safe point after the last flow");
        hosts.mark_started();
        assert!(!hosts.restart_due(), "the new grant is taken");
    }

    // spec: EXT-178, EXT-172
    #[test]
    fn ext_178_a_helper_in_process_has_no_broker_so_no_host_is_a_new_grant() {
        let hosts = RunHosts::default();
        hosts.mark_started();
        hosts.set_in_process();
        hosts.set_own("m1", vec![("hs.example.org".into(), 443)]);
        hosts.allow("m1", "media.example.org", 443).unwrap();
        assert!(!hosts.grant_changed() && !hosts.restart_due(), "nothing stops the helper that has no broker");
        assert!(hosts.union().contains(&("media.example.org".to_string(), 443)), "the list is kept all the same");
    }

    // spec: EXT-172
    #[test]
    fn ext_172_the_list_has_a_limit() {
        let hosts = RunHosts::default();
        for i in 0..MAX_RUN_HOSTS {
            hosts.allow("m1", &format!("h{i}.example.org"), 443).unwrap();
        }
        assert!(hosts.allow("m1", "one-more.example.org", 443).unwrap_err().contains("64 hosts"));
        hosts.allow("m1", "h3.example.org", 443).unwrap();
    }

    // spec: EXT-172, EXT-173
    #[test]
    fn ext_172_the_grant_of_the_account_has_its_own_server_and_the_hosts_of_the_list_and_nothing_else() {
        let hosts = RunHosts::default();
        let base = Grant::new().named("Ada").keyed("addon/matrix/grant-test").own_url("https://matrix.example.org").unwrap();
        hosts.allow("grant-test", "auth.example.org", 443).unwrap();
        hosts.allow("grant-test", "media.example.org", 8443).unwrap();
        let grant = hosts.grant("matrix", "grant-test", base);
        assert!(grant.permits("matrix.example.org", 443) && grant.is_own("matrix.example.org", 443));
        assert!(grant.permits("auth.example.org", 443) && !grant.is_own("auth.example.org", 443), "a listed host is reached, and gets no login");
        assert!(grant.permits("media.example.org", 8443));
        assert!(!grant.permits("media.example.org", 443), "the port is the one that was asked for");
        assert!(!grant.permits("evil.example.net", 443), "a redirect to a host that is not on the list is not followed (it is no entry)");
        assert!(grant.check("evil.example.net", 443).is_err());
    }
}
