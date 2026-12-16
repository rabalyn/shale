//! An action of the person belongs to the vault it was started in (EXT-411, #1517), the whole way: a real [`Host`] with a scripted in-process add-on and the
//! real [`Services`]. The add-on gets `invoke`, tells the test that it has it, waits for the test (the pretend server of the add-on), then asks the host for
//! the vault (`vault/propose`), waits for the host's answer and only then answers the `invoke`. The test binds another vault while it waits. Nothing waits
//! for a clock: the test learns that the add-on has the action and lets it go, and where it polls it polls a condition with a long deadline.

use super::run_tests::{grant, notes_in, services};
use super::*;
use crate::addons::layout_note::zammad_fixture::item;
use crate::extension::app::testkit::{wait_for, waker};
use crate::extension::host::{Config, Host, Pending, Status};
use crate::extension::launch::InProcessLauncher;
use crate::extension::services::binding::STALE_ACTION;
use crate::extension::supervise::Timing;
use serde_json::json;
use shale_source_protocol::framing::{Id, Message, MAX_LINE, MESSAGE_TOO_LONG, METHOD_NOT_FOUND};
use shale_source_protocol::{ExtensionInfo, Hello, ProtocolVersion};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;
use test_dir::TestDir;

/// The id the add-on asks the host with, so the answer to it is told from the answers to the pings.
const PROPOSAL: i64 = 900;

/// What the test tells the pretend add-on once it has the action.
enum Step {
    /// The server answered: ask the host for the vault.
    Go,
    /// The add-on ends without an answer.
    Die,
}

/// The pretend add-on `zammad`: it answers the `hello` and the pings; on `invoke` it sends `has_it`, waits for a [`Step`], sends `proposal` as `vault/propose`,
/// waits for the host's answer, hands that to `outcomes` and answers the `invoke`.
fn pretend_addon(proposal: Value, has_it: Sender<()>, steps: Receiver<Step>, outcomes: Sender<Result<Value, RpcError>>) -> InProcessLauncher {
    let mut hello = Hello::new(vec![ProtocolVersion::CURRENT], &[feature::VAULT_LAYOUT]);
    hello.extension = Some(ExtensionInfo { id: "zammad".into(), version: "1".into(), manifest_hash: String::new() });
    let (has_it, steps, outcomes) = (Mutex::new(has_it), Mutex::new(steps), Mutex::new(outcomes));
    InProcessLauncher::new(move |mut end| loop {
        let r = match end.recv() {
            Ok(Some(Message::Request(r))) => r,
            Ok(None) | Err(_) => return,
            Ok(Some(_)) => continue,
        };
        let reply = match r.method.as_str() {
            methods::HELLO => Message::ok(r.id, &hello),
            methods::PING => Message::ok(r.id, json!({})),
            methods::INVOKE => {
                let _ = lock(&has_it).send(());
                if !matches!(lock(&steps).recv(), Ok(Step::Go)) {
                    return;
                }
                let _ = end.send(&Message::request(PROPOSAL, methods::VAULT_PROPOSE, &proposal));
                let outcome = loop {
                    match end.recv() {
                        Ok(Some(Message::Response(answer))) if answer.id == Id::Number(PROPOSAL) => break answer.outcome,
                        Ok(Some(_)) => {}
                        Ok(None) | Err(_) => return,
                    }
                };
                let _ = lock(&outcomes).send(outcome);
                Message::ok(r.id, json!("done"))
            }
            other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        if end.send(&reply).is_err() {
            return;
        }
    })
}

/// The services bound to vault `a`, a host over the pretend add-on that uses them, and the channels to the add-on.
struct Rig {
    s: Arc<Services>,
    host: Host,
    has_it: Receiver<()>,
    steps: Sender<Step>,
    outcomes: Receiver<Result<Value, RpcError>>,
    a: TestDir,
    b: TestDir,
}

fn rig(tag: &str) -> Rig {
    rig_with(tag, Duration::from_millis(20), |_| waker())
}

/// [`rig`] whose add-on is started again `backoff` after it ended (the longest pause is ten times that), and whose host wakes the window with the waker that
/// `make_waker` makes of the services.
fn rig_with(tag: &str, backoff: Duration, make_waker: impl FnOnce(&Arc<Services>) -> crate::chat::Waker) -> Rig {
    let (a, b) = (TestDir::new(&format!("{tag}-a")), TestDir::new(&format!("{tag}-b")));
    let s = services(&a);
    s.bind(Some(&a), "addons");
    let (has_it_tx, has_it) = channel();
    let (steps, steps_rx) = channel();
    let (outcomes_tx, outcomes) = channel();
    let proposal = json!({"account": "Work", "id": "7", "layout": item(7, "Printer")});
    let launcher = pretend_addon(proposal, has_it_tx, steps_rx, outcomes_tx);
    let mut config = Config::new("zammad", make_waker(&s));
    // (the add-on is not pinged while the test holds it, and it is started again quickly after it died)
    config.timing = Timing { heartbeat: Duration::from_secs(600), heartbeat_timeout: Duration::from_secs(600), backoff_base: backoff, backoff_max: backoff * 10, ..Timing::default() };
    config.services = Some(Arc::clone(&s) as Arc<dyn ServiceHandler>);
    config.features = vec![feature::VAULT_LAYOUT.to_string()];
    let host = Host::new(config, Box::new(launcher)).expect("the host starts its thread");
    host.allow_account("Work");
    Rig { s, host, has_it, steps, outcomes, a, b }
}

impl Rig {
    /// The person starts an action of `Work` in the vault that is bound now; returns when the add-on has it.
    fn start(&self) -> Pending {
        let pending = self.host.request(methods::INVOKE, json!({"account": "Work"}));
        self.has_it.recv_timeout(Duration::from_secs(60)).expect("the add-on has the action");
        pending
    }

    /// The pretend server answers: the add-on asks for the vault, and this is what the host answered it.
    fn go(&self) -> Result<Value, RpcError> {
        self.steps.send(Step::Go).expect("the add-on is there");
        self.outcomes.recv_timeout(Duration::from_secs(60)).expect("the add-on tells the answer to its proposal")
    }
}

/// The answer to an action: `done`.
fn finished(pending: &Pending) -> Value {
    pending.wait(Duration::from_secs(60)).expect("an answer in time").expect("an answer that is not an error")
}

/// The add-on's proposal was refused because its action belongs to a vault that is not open any more.
fn refused_for_the_action(answer: Result<Value, RpcError>) {
    let e = answer.unwrap_err();
    assert_eq!((e.code, e.message.as_str()), (INTERNAL_ERROR, STALE_ACTION));
}

// spec: EXT-411
#[test]
fn ext_411_a_proposal_of_an_action_that_waits_for_its_server_while_another_vault_is_bound_is_refused_and_the_next_action_in_that_vault_is_served() {
    let r = rig("e2e-switch");
    let pending = r.start();
    // another vault is bound while the add-on waits for its server
    r.s.bind(Some(&r.b), "addons");
    refused_for_the_action(r.go());
    assert_eq!(finished(&pending), json!("done"));
    let mut vb = Vault::open(&r.b).unwrap();
    assert!(r.s.apply(&mut vb, grant()).is_empty(), "nothing was queued for the vault that is open");
    assert!(notes_in(&r.b).is_empty() && notes_in(&r.a).is_empty(), "no note in either vault");
    // the action has ended: the next one, in the vault that is open, is served
    let second = r.start();
    assert!(r.go().is_ok());
    assert_eq!(finished(&second), json!("done"));
    assert_eq!(r.s.apply(&mut vb, grant()).len(), 1);
    assert_eq!(notes_in(&r.b).len(), 1);
}

// spec: EXT-411
#[test]
fn ext_411_an_action_that_nobody_waits_for_any_more_still_refuses_its_proposal_and_ends_with_its_answer() {
    let r = rig("e2e-dropped");
    // the window dropped its `Pending` (the person left the page): the host still remembers the request until the add-on answers it
    drop(r.start());
    r.s.bind(Some(&r.b), "addons");
    refused_for_the_action(r.go());
    let mut vb = Vault::open(&r.b).unwrap();
    assert!(r.s.apply(&mut vb, grant()).is_empty() && notes_in(&r.b).is_empty());
    // the add-on answers the first action before it reads the second one, and the host handles its lines in order
    let second = r.start();
    assert!(r.go().is_ok(), "the first action was answered, so it is not remembered any more");
    assert_eq!(finished(&second), json!("done"));
    assert_eq!(r.s.apply(&mut vb, grant()).len(), 1);
}

// spec: EXT-411
#[test]
fn ext_411_an_add_on_that_ends_in_the_middle_of_an_action_frees_the_table_and_the_restarted_add_on_serves_the_next_action_in_the_new_vault() {
    let r = rig("e2e-died");
    let pending = r.start();
    r.s.bind(Some(&r.b), "addons");
    r.steps.send(Step::Die).expect("the add-on is there");
    assert!(pending.wait(Duration::from_secs(60)).expect("an answer in time").is_err(), "the add-on stopped");
    wait_for("the add-on to be started again", || r.host.starts() >= 2 && r.host.status() == Status::Running);
    let second = r.start();
    assert!(r.go().is_ok(), "nothing of the action that ended with the add-on is remembered");
    assert_eq!(finished(&second), json!("done"));
    let mut vb = Vault::open(&r.b).unwrap();
    assert_eq!(r.s.apply(&mut vb, grant()).len(), 1);
    assert_eq!(notes_in(&r.b).len(), 1);
}

// spec: EXT-411, EXT-201
#[test]
fn ext_411_an_action_whose_request_is_too_long_is_answered_at_once_with_the_hosts_error_and_forgotten_so_the_next_action_in_the_next_vault_is_served() {
    let r = rig("e2e-too-long");
    // the person starts an action of vault A whose params are over one line: the host cannot send it, and the add-on never gets it
    let too_long = r.host.request(methods::INVOKE, json!({"account": "Work", "pad": "x".repeat(MAX_LINE)}));
    // the break: in the `Unsent::TooLong` arm of `send_request` (host.rs) keep the reply (`self.pending.insert(id, reply)`) instead of `reply.answer(...)`: nothing answers, and this wait ends after 60 s without an answer
    let e = too_long.wait(Duration::from_secs(60)).expect("an answer in time").unwrap_err();
    assert_eq!(e.code, MESSAGE_TOO_LONG, "{}", e.message);
    assert!(r.has_it.try_recv().is_err(), "the add-on never got the action");
    // the request is forgotten at once: vault B is bound, and an ordinary action there is served
    r.s.bind(Some(&r.b), "addons");
    let second = r.start();
    assert!(r.go().is_ok(), "nothing of the request that was not sent is remembered");
    assert_eq!(finished(&second), json!("done"));
    let mut vb = Vault::open(&r.b).unwrap();
    assert_eq!(r.s.apply(&mut vb, grant()).len(), 1);
    assert!(notes_in(&r.b).len() == 1 && notes_in(&r.a).is_empty(), "one note in B, none in A");
}

/// What the window was woken with: for each wake, whether the services still remembered a request of the host at that moment (the services are unbound, so every open
/// request counts as an earlier one, `Services::earlier_open`).
type Wakes = Arc<Mutex<Vec<bool>>>;

fn wakes_seeing_open_requests(log: &Wakes) -> impl FnOnce(&Arc<Services>) -> crate::chat::Waker {
    let log = Arc::clone(log);
    move |s| {
        let s = Arc::clone(s);
        Arc::new(move || log.lock().unwrap().push(s.earlier_open()))
    }
}

/// The window was woken at last when no request of the host was open any more.
fn wait_for_a_wake_after_the_requests_are_forgotten(log: &Wakes) {
    wait_for("a wake after the host forgot the open requests", || log.lock().unwrap().last() == Some(&false));
}

// spec: EXT-412, EXT-411
#[test]
fn ext_412_the_window_is_woken_after_the_open_requests_of_an_add_on_that_ended_are_forgotten() {
    let log = Wakes::default();
    // (the pause after the end is long: no later wake can stand in for a missing one)
    let r = rig_with("wake-died", Duration::from_secs(3600), wakes_seeing_open_requests(&log));
    let pending = r.start();
    // another vault is bound while the add-on holds the action: its request is an earlier one
    r.s.bind(Some(&r.b), "addons");
    assert!(r.s.earlier_open());
    log.lock().unwrap().clear();
    r.steps.send(Step::Die).expect("the add-on is there");
    assert!(pending.wait(Duration::from_secs(60)).expect("an answer in time").is_err(), "the add-on stopped");
    // the break: in `answer_open` (host.rs) take out the wake after the requests were answered: the wake of the failure's status comes before them
    wait_for_a_wake_after_the_requests_are_forgotten(&log);
    assert!(!r.s.earlier_open());
}

// spec: EXT-412, EXT-411
#[test]
fn ext_412_the_window_is_woken_after_a_request_that_is_refused_in_the_pause_after_a_crash_is_forgotten() {
    let log = Wakes::default();
    let r = rig_with("wake-pause", Duration::from_secs(3600), wakes_seeing_open_requests(&log));
    let pending = r.start();
    // (another vault is bound, so the action's request is an earlier one while it is open)
    r.s.bind(Some(&r.b), "addons");
    r.steps.send(Step::Die).expect("the add-on is there");
    assert!(pending.wait(Duration::from_secs(60)).expect("an answer in time").is_err(), "the add-on stopped");
    wait_for("the add-on to be in its pause", || matches!(r.host.status(), Status::Restarting { .. }));
    // (the wake that goes with the end of the add-on's request is in the log before it is cleared, or it could be taken for the one of the refusal)
    wait_for_a_wake_after_the_requests_are_forgotten(&log);
    // the services are unbound: every open request is an earlier one for them, and the only one is the one that is refused now
    r.s.bind(None, "addons");
    log.lock().unwrap().clear();
    let refused = r.host.request(methods::INVOKE, json!({"account": "Work"}));
    assert!(refused.wait(Duration::from_secs(60)).expect("an answer in time").is_err(), "refused: the add-on is restarting");
    // the break: in `on_request` (host.rs) answer the request of the `Phase::Waiting` arm with `reply.answer(..)` and no wake: nothing wakes the window in the pause
    wait_for_a_wake_after_the_requests_are_forgotten(&log);
}

// spec: EXT-412, EXT-411, EXT-201
#[test]
fn ext_412_the_window_is_woken_after_a_request_that_could_not_be_sent_is_forgotten() {
    let log = Wakes::default();
    let r = rig_with("wake-too-long", Duration::from_millis(20), wakes_seeing_open_requests(&log));
    // the services are unbound: the one open request is the one that is too long
    r.s.bind(None, "addons");
    let too_long = r.host.request(methods::INVOKE, json!({"account": "Work", "pad": "x".repeat(MAX_LINE)}));
    assert_eq!(too_long.wait(Duration::from_secs(60)).expect("an answer in time").unwrap_err().code, MESSAGE_TOO_LONG);
    // the break: in the `Unsent::TooLong` arm of `send_request` (host.rs) answer with `reply.answer(..)` and no wake: the wakes of the add-on's start saw the request open
    wait_for_a_wake_after_the_requests_are_forgotten(&log);
}
