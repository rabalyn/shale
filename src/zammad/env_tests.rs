//! Tests of the Zammad client against a real Zammad 7.2.2 (`tests/zammad-env/`, ZAM-088, ZAM-089,
//! DEV-005, DEV-011) with its fictional seed. They are ignored unless asked for, because they need
//! the containers:
//!
//! ```text
//! tests/zammad-env/zammad-env.sh up
//! cargo test -- --ignored zammad::env_tests --test-threads=1
//! ```
//!
//! What this file covers is the client of phase D (ADR-0054): paging, the range query of the
//! incremental sync, a merged and a deleted ticket, attachments and their cap, tags, users and
//! organisations, the probe of the search index, a token without `ticket.agent` and a `429` through a
//! throttling proxy. The sync of phase H is in `env_sync_tests.rs` (a child of this module): the seed
//! run, an incremental rewrite, a new article, a change of state, title, tag and owner, a ticket out of
//! its query, the six-month window and a throttled run. The cases of later phases (a vanished ticket
//! marked in its note, a merge in the note, contacts) come with them.
//!
//! The tokens are the ones `zammad-env.sh up` made for this stack (`tests/zammad-env/.work/tokens.env`,
//! ZAM-090): the tests never read or write Shale's settings or keyring (DEV-047) and never print a
//! token. The tests share one server, so they take turns (`TURN`); those that change it make their own
//! scratch ticket (its title starts with `env-scratch`) and delete it again, and the next run first
//! deletes what a failed one left.

use crate::http_curl;
use crate::secret::Secret;
use crate::zammad::client::{iso_utc, parse_iso_utc, Client, Error, Ticket};
use crate::zammad::query;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PORT: u16 = 18095;
const SCRATCH_PREFIX: &str = "env-scratch";
/// every seeded ticket the token may read (a state always matches); the scratch tickets that tests make and delete are left out, so
/// a count does not depend on which test ran before or on how far the search index is
const ALL: &str = "state.name:* AND NOT title:env-scratch*";
const TITLE_OLD: &str = "Wiederkehrender Druckerfehler im Lager";
const TITLE_MERGE_SOURCE: &str = "Drucker PRN01 druckt leere Seiten (Doppelmeldung)";
const TITLE_MERGE_TARGET: &str = "Drucker im 2. OG druckt nur leere Seiten";
const TITLE_BIG: &str = "Festplatte fileserver01 zu 95% voll";
/// the ticket whose first mail has a picture between two paragraphs (ZAM-058)
const TITLE_PICTURE: &str = "Neuer Mitarbeiter: Zugänge einrichten";
const TITLE_VPN: &str = "VPN bricht nach 5 Minuten ab";
const TITLE_NETWORK: &str = "DNS-Auflösung intern sporadisch langsam";
const HELP: &str = "Start the environment first: tests/zammad-env/zammad-env.sh up";

static TURN: Mutex<()> = Mutex::new(());

fn server() -> String {
    format!("http://127.0.0.1:{PORT}")
}

struct Tokens {
    agent: String,
    noagent: String,
    customer: String,
    admin: String,
}

/// The tokens `zammad-env.sh up` made, from the stack's own folder.
fn tokens() -> Tokens {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("zammad-env").join(".work").join("tokens.env");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("no {}: {e}. {HELP}", path.display()));
    let get = |name: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{name}=")).map(|v| v.trim().to_string())).unwrap_or_else(|| panic!("no {name} in the token file. {HELP}"));
    Tokens { agent: get("AGENT_TOKEN"), noagent: get("NOAGENT_TOKEN"), customer: get("CUSTOMER_TOKEN"), admin: get("ADMIN_TOKEN") }
}

/// Polls until `f` gives a value (the search index follows a change a few seconds later).
fn wait_until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn ids(t: &[Ticket]) -> Vec<u64> {
    t.iter().map(|t| t.id).collect()
}

/// One test at a time; holds the lock of the stacks; removes the scratch tickets an earlier run left.
struct Env {
    _turn: MutexGuard<'static, ()>,
    tokens: Tokens,
}

impl Env {
    fn start() -> Env {
        crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let env = Env { _turn: turn, tokens: tokens() };
        env.agent().me().unwrap_or_else(|e| panic!("Zammad does not answer: {e}. {HELP}"));
        env.remove_scratch();
        env
    }

    fn client(token: &str) -> Client {
        Client::new(&server(), Secret::new(token)).unwrap()
    }

    /// The client under test: Julia Agent's token, `ticket.agent` only.
    fn agent(&self) -> Client {
        Env::client(&self.tokens.agent)
    }

    /// A request as the administrator (seeding and changes: the client never writes).
    fn admin(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = admin_call(&self.tokens.admin, method, path, body).unwrap_or_else(|e| panic!("{method} {path}: {e}"));
        assert!(status < 300, "{method} {path} answered {status}");
        answer
    }

    /// The ids a search as the administrator finds (a list of tickets, or `{tickets: [ids]}`).
    fn admin_search(&self, query: &str) -> Vec<u64> {
        admin_search(&self.tokens.admin, query).unwrap_or_else(|e| panic!("search {query}: {e}"))
    }

    /// Deletes the scratch tickets an earlier run left. The search index forgets a deleted ticket a little
    /// later, so one it still names may be gone already: that is no error.
    fn remove_scratch(&self) {
        for id in self.admin_search(&format!("title:{SCRATCH_PREFIX}*")) {
            let _ = admin_call(&self.tokens.admin, "DELETE", &format!("/api/v1/tickets/{id}"), None);
        }
    }

    /// A ticket of the test's own, deleted when the guard goes (also when the test fails).
    fn scratch(&self, name: &str) -> Scratch<'_> {
        let title = format!("{SCRATCH_PREFIX} {name}");
        let t = self.admin(
            "POST",
            "/api/v1/tickets",
            Some(json!({"title": title, "group": "2nd Level", "customer": "max.mustermann@kunde.de",
                "article": {"subject": title, "body": "Ein Testticket.", "type": "note", "internal": true}})),
        );
        Scratch { env: self, id: t["id"].as_u64().expect("the scratch ticket has an id"), title }
    }

    fn by_title(&self, title: &str) -> Ticket {
        let all = self.agent().search_all(ALL, 50).unwrap();
        all.tickets.into_iter().find(|t| t.title == title).unwrap_or_else(|| panic!("the seed has no ticket {title:?}. Is the stack seeded? {HELP}"))
    }
}

struct Scratch<'a> {
    env: &'a Env,
    id: u64,
    title: String,
}

/// One request as the administrator: the status and the JSON answer (`Null` when it is none).
fn admin_call(token: &str, method: &str, path: &str, body: Option<Value>) -> Result<(u16, Value), String> {
    let auth = format!("Authorization: Token token={token}");
    let acct = http_curl::Account { url: server(), username: String::new(), password: Secret::default() };
    let text = body.map(|b| b.to_string()).unwrap_or_default();
    let r = http_curl::request_bytes(method, &format!("{}{path}", server()), &[&auth, "Content-Type: application/json", "Accept: application/json"], &text, &acct, 50_000_000)?;
    Ok((r.status, serde_json::from_slice(&r.body).unwrap_or(Value::Null)))
}

fn admin_search(token: &str, query: &str) -> Result<Vec<u64>, String> {
    let (status, found) = admin_call(token, "GET", &format!("/api/v1/tickets/search?query={}&limit=50", crate::zammad::client::encode(query)), None)?;
    if status >= 300 {
        return Err(format!("status {status}"));
    }
    let list = found.as_array().or_else(|| found["tickets"].as_array()).cloned().unwrap_or_default();
    Ok(list.iter().filter_map(|t| t.as_u64().or_else(|| t["id"].as_u64())).collect())
}

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        // already gone is fine (a test that deletes it itself); then wait until the search index has forgotten
        // it too, or the next test would count it (this must not panic: it may run while another panic unwinds)
        let token = &self.env.tokens.admin;
        let _ = admin_call(token, "DELETE", &format!("/api/v1/tickets/{}", self.id), None);
        let end = Instant::now() + Duration::from_secs(90);
        while Instant::now() < end && admin_search(token, &format!("title:{SCRATCH_PREFIX}*")).is_ok_and(|ids| ids.contains(&self.id)) {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

// spec: ZAM-088
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_088_the_stack_answers_with_its_seeded_people_and_tickets() {
    let env = Env::start();
    let me = env.agent().me().unwrap();
    assert_eq!(me.login, "j.agent@example.com");
    assert_eq!(me.name, "Julia Agent");
    assert!(me.can_read_tickets(), "roles {:?}", me.roles);
    // the seed: 22 tickets (and Zammad's own welcome ticket in the group Users), 4 of them in a group Julia is not in
    let admin = env.admin("GET", "/api/v1/tickets/search?query=state.name%3A*&only_total_count=true", None);
    assert_eq!(admin["total_count"], 23, "the seed makes 22 tickets, Zammad one more");
    assert_eq!(env.agent().count(ALL).unwrap(), 18, "Julia sees the tickets of 1st and 2nd Level");
    let groups = env.admin("GET", "/api/v1/groups", None);
    let names: Vec<&str> = groups.as_array().unwrap().iter().filter_map(|g| g["name"].as_str()).collect();
    for g in ["1st Level", "2nd Level", "Netzwerk"] {
        assert!(names.contains(&g), "group {g} in {names:?}");
    }
    let orgs = env.admin("GET", "/api/v1/organizations", None);
    let org_names: Vec<&str> = orgs.as_array().unwrap().iter().filter_map(|o| o["name"].as_str()).collect();
    for o in ["Kunde GmbH", "Stadtwerke Musterstadt", "Beispiel AG"] {
        assert!(org_names.contains(&o), "organisation {o} in {org_names:?}");
    }
}

// spec: ZAM-089, ZAM-007
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_paging_walks_the_seeded_tickets_once_in_id_order() {
    let env = Env::start();
    let c = env.agent();
    let all = c.search_all(ALL, 7).unwrap();
    assert_eq!(all.tickets.len() as u64, c.count(ALL).unwrap(), "every ticket once, as many as the server counts");
    let got = ids(&all.tickets);
    assert!(got.windows(2).all(|w| w[0] < w[1]), "ascending ids, no repeat: {got:?}");
    assert!(all.tickets.iter().all(|t| t.raw["group"] != "Netzwerk"), "a ticket of a group the token is not in is not found");
    // page by page the same as the whole
    for (page, from) in [(1, 0), (2, 5), (3, 10)] {
        let p = c.search_page(ALL, page, 5).unwrap();
        assert_eq!(ids(&p.tickets), got[from..from + 5], "page {page}");
    }
    // the clock of the server comes with every answer, and is this computer's within a few minutes
    let t = all.server_time.expect("a Date header");
    assert!((t - now()).abs() < 300, "server clock {t}, ours {}", now());
    assert_eq!(c.search_first(ALL, 4).unwrap().len(), 4);
}

// spec: ZAM-089, ZAM-040
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_the_range_query_finds_the_reopened_old_ticket() {
    let env = Env::start();
    let c = env.agent();
    let old = env.by_title(TITLE_OLD);
    // it was created 9 months ago and is open now: the range query on `updated_at` finds it, by the new article
    let created = parse_iso_utc(old.raw["created_at"].as_str().unwrap()).unwrap();
    assert!(now() - created > 250 * 86_400, "created {} days ago", (now() - created) / 86_400);
    assert_eq!(old.state, "open");
    let q = query::since(ALL, now() - 3 * 86_400);
    let found = wait_until("the reopened ticket in the index", || {
        let f = c.search_all(&q, 50).ok()?;
        f.tickets.iter().any(|t| t.id == old.id).then_some(f)
    });
    assert_eq!(ids(&found.tickets), vec![old.id], "the other seeded tickets were last touched longer ago");
    // a range in the future finds nothing, a range from before everything finds all of them (the form works to the second)
    assert!(c.search_all(&query::since(ALL, now() + 86_400), 50).unwrap().tickets.is_empty());
    assert_eq!(c.search_all(&query::since(ALL, now() - 800 * 86_400), 50).unwrap().tickets.len(), 18);
}

// spec: ZAM-089, ZAM-032
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_ticket_changed_after_a_recorded_point_is_found_by_the_range_query_from_that_point() {
    let env = Env::start();
    let c = env.agent();
    let scratch = env.scratch("range");
    // indexed, and the point is later than its last change: the clocks tick in seconds, so wait one out
    std::thread::sleep(Duration::from_millis(2100));
    let point = wait_until("the new ticket in the index", || {
        let f = c.search_page(&format!("title:{SCRATCH_PREFIX}*"), 1, 10).ok()?;
        f.tickets.iter().any(|t| t.id == scratch.id).then_some(f.server_time)?
    });
    std::thread::sleep(Duration::from_millis(2100));
    let q = query::since(&format!("title:{SCRATCH_PREFIX}*"), point);
    assert!(c.search_all(&q, 50).unwrap().tickets.is_empty(), "not changed since the point yet");
    env.admin("PUT", &format!("/api/v1/tickets/{}", scratch.id), Some(json!({"title": format!("{} (geändert)", scratch.title)})));
    let found = wait_until("the changed ticket in the range query", || {
        let f = c.search_all(&q, 50).ok()?;
        (!f.tickets.is_empty()).then_some(f)
    });
    assert_eq!(ids(&found.tickets), vec![scratch.id]);
    assert!(found.tickets[0].title.ends_with("(geändert)"));
    assert!(parse_iso_utc(&found.tickets[0].updated_at).unwrap() >= point, "updated at or after the point {}", iso_utc(point));
}

// spec: ZAM-089, ZAM-043
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_merged_ticket_names_the_ticket_it_went_into() {
    let env = Env::start();
    let c = env.agent();
    let (source, target) = (env.by_title(TITLE_MERGE_SOURCE), env.by_title(TITLE_MERGE_TARGET));
    let got = c.fetch(source.id).unwrap();
    assert_eq!(got.ticket.state, "merged");
    assert!(got.ticket.is_merged());
    assert_eq!(got.merged_into, Some(target.id), "the parent link of the merged ticket");
    let into = c.fetch(target.id).unwrap();
    assert_eq!(into.merged_into, None, "the target is not merged");
    // the articles of the source moved into the target (findings, section 4)
    let articles = c.articles(target.id).unwrap();
    assert!(articles.iter().any(|a| a.body.contains("druckt nur leere Seiten, bitte dringend")), "the merged message is in the target");
}

// spec: ZAM-089, ZAM-042
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_deleted_ticket_and_one_the_token_may_not_read_are_both_removed() {
    let env = Env::start();
    let c = env.agent();
    let scratch = env.scratch("delete");
    assert_eq!(c.fetch(scratch.id).unwrap().ticket.id, scratch.id);
    env.admin("DELETE", &format!("/api/v1/tickets/{}", scratch.id), None);
    assert_eq!(c.fetch(scratch.id), Err(Error::Removed));
    assert_eq!(c.articles(scratch.id), Err(Error::Removed));
    // a ticket in a group the token is not in is the same answer (findings, section 4: not told apart)
    let net = env.admin_search("group.name:Netzwerk");
    assert_eq!(net.len(), 4, "the seed has four tickets in the group Netzwerk");
    for id in net {
        assert_eq!(c.fetch(id), Err(Error::Removed), "ticket {id}");
        assert_eq!(c.articles(id), Err(Error::Removed), "the articles of ticket {id}");
    }
    // and the administrator, who is in every group, finds the DNS ticket of that group
    let dns = env.admin_search(&format!("title:\"{TITLE_NETWORK}\""));
    assert_eq!(dns.len(), 1);
}

// spec: ZAM-089, ZAM-053
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_attachments_come_with_their_bytes_and_a_cap_stops_a_big_one() {
    let env = Env::start();
    let c = env.agent();
    // the log of the VPN ticket: a small file, byte for byte
    let vpn = env.by_title(TITLE_VPN);
    let first = &c.articles(vpn.id).unwrap()[0];
    let log = first.attachments.iter().find(|a| a.filename == "vpn-client.log").expect("the log is attached");
    let bytes = c.attachment(vpn.id, first.id, log.id, 25_000_000).unwrap();
    assert_eq!(bytes.len() as u64, log.size);
    assert!(String::from_utf8(bytes).unwrap().contains("TLS handshake failed"));
    // the signature logo is an inline image: tiny, and not the log
    assert!(first.attachments.iter().any(|a| a.filename != "vpn-client.log" && a.size < 10_000), "an inline logo: {:?}", first.attachments);
    // the big one: 1.2 MB, refused under a 1 MB cap, given under the default one of 25 MB
    let big = env.by_title(TITLE_BIG);
    let first = &c.articles(big.id).unwrap()[0];
    let csv = first.attachments.iter().find(|a| a.filename == "monitoring-export.csv").expect("the CSV is attached");
    assert!(csv.size > 1_000_000, "{} bytes", csv.size);
    match c.attachment(big.id, first.id, csv.id, 1_000_000) {
        Err(Error::Network(m)) => assert!(m.contains("bigger than"), "{m}"),
        other => panic!("expected the cap to stop the download, got {other:?}"),
    }
    assert_eq!(c.attachment(big.id, first.id, csv.id, 25_000_000).unwrap().len() as u64, csv.size);
}

// spec: ZAM-089, ZAM-055
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_tags_are_one_more_request_per_ticket() {
    let env = Env::start();
    let c = env.agent();
    let mut vpn = env.by_title(TITLE_VPN);
    assert!(vpn.tags.is_empty(), "a search does not carry the tags");
    c.fill_tags(&mut vpn).unwrap();
    let mut tags = vpn.tags.clone();
    tags.sort();
    assert_eq!(tags, vec!["vpn", "zertifikat"]);
    assert!(c.tags(env.by_title(TITLE_MERGE_TARGET).id).unwrap().contains(&"drucker".to_string()));
}

// spec: ZAM-089, ZAM-061
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_people_and_organisations_come_with_their_department_and_org_user_number() {
    let env = Env::start();
    let c = env.agent();
    let vpn = env.by_title(TITLE_VPN);
    let customer = c.user(vpn.raw["customer_id"].as_u64().expect("a customer id")).unwrap();
    assert_eq!(customer["email"], "max.mustermann@kunde.de");
    assert_eq!(customer["department"], "Einkauf");
    assert_eq!(customer["org_user_number"], "KD-1001", "the attribute made with the object manager");
    let org = c.organization(customer["organization_id"].as_u64().expect("an organisation")).unwrap();
    assert_eq!(org["name"], "Kunde GmbH");
    // an agent reads every user (findings, section 1)
    let agent = c.user(c.me().unwrap().id).unwrap();
    assert_eq!(agent["email"], "j.agent@example.com");
}

// spec: ZAM-089, ZAM-019
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_zam_019_a_server_with_a_search_index_passes_the_probe() {
    let env = Env::start();
    assert_eq!(env.agent().has_search_index(), Ok(true));
    // the other side (a Zammad whose search has no index) cannot be made in this stack: it stays untested on a real server
}

// spec: ZAM-089, ZAM-002
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_wrong_token_is_refused_a_token_without_ticket_agent_sees_nothing_and_a_customer_is_no_agent() {
    let env = Env::start();
    // a token the server does not know
    assert_eq!(Env::client("0123456789abcdef").me(), Err(Error::Unauthorized));
    assert!(Error::Unauthorized.to_string().contains("ticket.agent"));
    // the agent's token WITHOUT the permission `ticket.agent` (measured here, a finding for the check of the
    // account, ZAM-002): the user is an agent by role, `users/me` works, and a search is no error, it finds
    // nothing; a ticket, its articles, its tags and every other user are `403`
    let weak = Env::client(&env.tokens.noagent);
    let me = weak.me().unwrap();
    assert!(me.can_read_tickets(), "the roles still say Agent: {:?}", me.roles);
    assert!(weak.search_all(ALL, 10).unwrap().tickets.is_empty());
    assert_eq!(weak.count(ALL).unwrap(), 0);
    let ticket = env.by_title(TITLE_VPN).id;
    assert_eq!(weak.fetch(ticket), Err(Error::Removed));
    assert_eq!(weak.articles(ticket), Err(Error::Removed));
    for r in [weak.tags(ticket).map(|_| ()), weak.user(1).map(|_| ())] {
        match r {
            Err(Error::Status { code: 403, message }) => assert!(!message.is_empty(), "Zammad says why"),
            other => panic!("expected a 403, got {other:?}"),
        }
    }
    // so the probe that tells the two apart is a user other than the token's own: an agent's token reads it
    assert!(env.agent().user(1).is_ok());
    assert_eq!(weak.user(me.id).unwrap()["login"], "j.agent@example.com", "its own user is readable");
    // a customer's token: the user is no agent, which the check of the account shows before any sync
    let customer = Env::client(&env.tokens.customer);
    let me = customer.me().unwrap();
    assert_eq!(me.roles, vec!["Customer"]);
    assert!(!me.can_read_tickets());
    // and what it finds is its own organisation's tickets only
    assert_eq!(customer.count(ALL).unwrap(), 8);
}

/// A small proxy in front of the stack that answers the first `refuse` requests with `429` (and
/// `Retry-After` when given) and forwards the rest, one request per connection.
struct Throttle {
    port: u16,
    refused: Arc<AtomicUsize>,
    forwarded: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Throttle {
    fn start(refuse: usize, retry_after: Option<&'static str>) -> Throttle {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (refused, forwarded, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (r, f, s) = (refused.clone(), forwarded.clone(), stop.clone());
        std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((conn, _)) => {
                        let (r, f) = (r.clone(), f.clone());
                        std::thread::spawn(move || Throttle::serve(conn, refuse, retry_after, &r, &f));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Throttle { port, refused, forwarded, stop }
    }

    fn serve(mut conn: TcpStream, refuse: usize, retry_after: Option<&str>, refused: &AtomicUsize, forwarded: &AtomicUsize) {
        conn.set_nonblocking(false).unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 4096];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            match conn.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
        }
        if refused.load(Ordering::SeqCst) < refuse {
            refused.fetch_add(1, Ordering::SeqCst);
            let extra = retry_after.map(|s| format!("Retry-After: {s}\r\n")).unwrap_or_default();
            let _ = conn.write_all(format!("HTTP/1.1 429 Too Many Requests\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            return;
        }
        forwarded.fetch_add(1, Ordering::SeqCst);
        // the request again, asking the server to close the connection when it has answered
        let text = String::from_utf8_lossy(&head).into_owned();
        let mut request: Vec<&str> = text.split("\r\n").filter(|l| !l.to_ascii_lowercase().starts_with("connection:")).collect();
        let at = request.iter().position(|l| l.is_empty()).unwrap_or(request.len());
        request.insert(at, "Connection: close");
        let Ok(mut upstream) = TcpStream::connect(("127.0.0.1", PORT)) else { return };
        if upstream.write_all(request.join("\r\n").as_bytes()).is_err() {
            return;
        }
        let _ = std::io::copy(&mut upstream, &mut conn);
    }
}

impl Drop for Throttle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

// spec: ZAM-089, ZAM-006
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_429_with_retry_after_is_waited_out_and_the_request_then_goes_through() {
    let env = Env::start();
    let proxy = Throttle::start(2, Some("3"));
    let waits: Arc<Mutex<Vec<u64>>> = Arc::default();
    let w = waits.clone();
    let c = Client::new(&format!("http://127.0.0.1:{}", proxy.port), Secret::new(&env.tokens.agent)).unwrap().with_pause(move |d| w.lock().unwrap().push(d.as_secs()));
    let me = c.me().unwrap();
    assert_eq!(me.login, "j.agent@example.com");
    assert_eq!(*waits.lock().unwrap(), vec![3, 3], "Retry-After honoured, once per refusal");
    assert_eq!((proxy.refused.load(Ordering::SeqCst), proxy.forwarded.load(Ordering::SeqCst)), (2, 1));
    // a whole search under a throttle: no page lost, no page twice
    let proxy = Throttle::start(1, None);
    let waits: Arc<Mutex<Vec<u64>>> = Arc::default();
    let w = waits.clone();
    let c = Client::new(&format!("http://127.0.0.1:{}", proxy.port), Secret::new(&env.tokens.agent)).unwrap().with_pause(move |d| w.lock().unwrap().push(d.as_secs()));
    let all = c.search_all(ALL, 9).unwrap();
    assert_eq!(ids(&all.tickets), ids(&env.agent().search_all(ALL, 9).unwrap().tickets));
    assert_eq!(*waits.lock().unwrap(), vec![1], "no Retry-After: the first back-off");
}

// spec: ZAM-089, ZAM-006
#[test]
#[ignore = "needs tests/zammad-env/zammad-env.sh up"]
fn zam_089_a_429_that_never_ends_is_an_error_after_the_retries() {
    let env = Env::start();
    let proxy = Throttle::start(usize::MAX, Some("1"));
    let c = Client::new(&format!("http://127.0.0.1:{}", proxy.port), Secret::new(&env.tokens.agent)).unwrap().with_pause(|_| {});
    assert_eq!(c.me().map(|m| m.id), Err(Error::Status { code: 429, message: String::new() }));
    assert_eq!(proxy.refused.load(Ordering::SeqCst), 6, "the first try and five retries");
    assert_eq!(proxy.forwarded.load(Ordering::SeqCst), 0);
}

#[path = "env_sync_tests.rs"]
mod sync_cases;
