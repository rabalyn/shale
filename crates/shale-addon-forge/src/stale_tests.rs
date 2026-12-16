// spec: FRG-104
//! The tests of the cache against a read that was asked before a write (FRG-104): an answer that was asked before a drop of the account's entries (a write, a changed account) is
//! not kept after it, whether it is a read of the foreground, the details that came with a list page, a background refresh or a refresh that got a 304; the person's caller still
//! gets it, a refresh that was not kept tells the view, and an undisturbed fetch is kept. The write happens **inside** the request of the read, by a hook of the pretend host, so
//! no test sleeps or races (DEV-130).

use super::*;
use crate::fake_write::{Flavour, EARLY, OTHER};
use crate::req::Req;
use crate::testkit::{config, item_params, list_params, rig_with, write_rig, WriteRig, ACCOUNT};
use serde_json::Value;
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::{ForgeItemKind, ForgeTarget, HttpRequest, HttpResponse};
use std::sync::Mutex;
use std::time::Duration;

type Hook = Box<dyn FnOnce() + Send>;

/// The pretend host that answers from the pretend forge, then runs a hook once (the write that happens while the read is on its way), and records the notices.
struct HookNet {
    inner: Arc<crate::fake_write::WriteFake>,
    hook: Mutex<Option<Hook>>,
    notices: Mutex<Vec<String>>,
}

impl Net for HookNet {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let answer = self.inner.http(request);
        let hook = self.hook.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(hook) = hook {
            hook();
        }
        answer
    }

    fn notify(&self, method: &str, params: Value) {
        self.notices.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{method} {params}"));
    }

    fn wait(&self, _duration: Duration) {}
}

impl HookNet {
    fn told(&self) -> Vec<String> {
        self.notices.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// A host whose first answer is followed by `hook(engine, the plain net)`.
fn hooked(r: &WriteRig, hook: impl FnOnce(&Arc<Engine>, &Arc<dyn Net>) + Send + 'static) -> Arc<HookNet> {
    let (engine, plain) = (Arc::clone(&r.engine), Arc::clone(&r.net));
    Arc::new(HookNet { inner: Arc::clone(&r.fake), hook: Mutex::new(Some(Box::new(move || hook(&engine, &plain)))), notices: Mutex::new(vec![]) })
}

fn seeded() -> WriteRig {
    let r = write_rig(Flavour::Github, true);
    r.fake.seed_issue("Seed issue", "Seed body", OTHER, EARLY);
    r
}

fn comment_action() -> ForgeAction {
    ForgeAction::Comment { repo: crate::fake_server::REPO.into(), kind: ForgeItemKind::Issue, number: 1, body: "posted while the list was on its way".into() }
}

fn keys() -> (String, String) {
    (Req::List(list_params(ForgeItemKind::Issue, 1)).key(), Req::Detail(item_params(ForgeItemKind::Issue, "1")).key())
}

#[test]
fn frg_104_an_answer_asked_before_a_write_is_not_kept_after_it_but_an_undisturbed_one_is() {
    let (list_key, detail_key) = keys();
    let create = ForgeAction::CreateIssue { repo: crate::fake_server::REPO.into(), title: "Made while the list was on its way".into(), body: String::new(), labels: vec![] };
    for (name, action) in [("a comment", comment_action()), ("a new issue", create)] {
        let r = seeded();
        let net: Arc<dyn Net> = hooked(&r, move |e, plain| {
            e.act(plain, ACCOUNT, &action);
        });
        // the list is asked, the write happens inside its request: the caller gets the answer, the cache keeps neither the list nor the details that came with it
        let answer = r.engine.list(&net, list_params(ForgeItemKind::Issue, 1)).unwrap();
        assert!(!answer.items.is_empty(), "{name}: the caller still gets what it asked");
        assert_eq!(r.fake.writes().len(), 1, "{name}");
        assert!(!r.engine.cached(&list_key), "{name}: the list from before the write is not kept");
        assert!(!r.engine.cached(&detail_key), "{name}: nor the details that came with it");
        // the next ask is the forge's state, and an undisturbed fetch is kept (the list and its details)
        let next = r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
        assert!(next.items.len() > answer.items.len() || name == "a comment", "{name}: the new issue is there");
        assert!(r.engine.cached(&list_key) && r.engine.cached(&detail_key), "{name}: an undisturbed fetch is kept");
    }
    // a single item read on another thread of the server is the same: a read that began before the write ended
    let r = seeded();
    let net: Arc<dyn Net> = hooked(&r, |e, plain| {
        e.act(plain, ACCOUNT, &comment_action());
    });
    r.engine.item(&net, item_params(ForgeItemKind::Issue, "1")).unwrap();
    assert!(!r.engine.cached(&detail_key));
    let shown = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "1")).unwrap();
    assert_eq!(shown.comments.iter().map(|c| c.body_markdown.as_str()).collect::<Vec<_>>(), ["posted while the list was on its way"], "the comment that was just posted is in the view");
}

#[test]
fn frg_104_a_background_refresh_that_began_before_a_write_is_not_kept_and_tells_the_view() {
    let (list_key, _) = keys();
    let r = seeded();
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    r.clock.advance(Duration::from_secs(61));
    // the list changed on the forge, so the refresh gets a new answer (200); a comment is posted while it is on its way
    r.fake.seed_issue("Another", "", OTHER, EARLY);
    let net = hooked(&r, |e, plain| {
        e.act(plain, ACCOUNT, &comment_action());
    });
    let dynamic: Arc<dyn Net> = net.clone();
    let stale = r.engine.list(&dynamic, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert!(stale.stale && stale.items.len() == 1, "the old list is served at once, with a refresh queued");
    r.engine.exec().run_pending();
    assert!(!r.engine.cached(&list_key), "the refresh that began before the write put nothing back");
    let told = net.told();
    assert!(told.iter().any(|t| t.starts_with("forge/changed") && t.contains(&format!("{ACCOUNT}/"))), "the view is told to ask again: {told:?}");
    let fresh = r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert!(!fresh.stale && fresh.items.len() == 2 && r.engine.cached(&list_key), "the next ask is the forge's state");
    // an undisturbed refresh of the same kind is kept and tells the view that it changed
    r.clock.advance(Duration::from_secs(61));
    r.fake.seed_issue("A third", "", OTHER, EARLY);
    let calm = hooked(&r, |_, _| {});
    let dynamic: Arc<dyn Net> = calm.clone();
    r.engine.list(&dynamic, list_params(ForgeItemKind::Issue, 1)).unwrap();
    r.engine.exec().run_pending();
    assert!(r.engine.cached(&list_key));
    assert_eq!(calm.told().len(), 1, "told once, because the list changed, not because it was thrown away");
    assert_eq!(r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap().items.len(), 3);
}

#[test]
fn frg_104_a_304_that_began_before_a_write_does_not_renew_the_entry() {
    let (list_key, _) = keys();
    let react = |e: &Arc<Engine>, plain: &Arc<dyn Net>| {
        // a reaction changes nothing in the list: the refresh gets a 304, and the write still moved the counter
        e.act(plain, ACCOUNT, &ForgeAction::React { repo: crate::fake_server::REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "+1".into(), remove: false });
    };
    // disturbed
    let r = seeded();
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    r.clock.advance(Duration::from_secs(61));
    let net = hooked(&r, react);
    let dynamic: Arc<dyn Net> = net.clone();
    r.engine.list(&dynamic, list_params(ForgeItemKind::Issue, 1)).unwrap();
    r.engine.exec().run_pending();
    assert!(r.fake.log().iter().any(|l| l.method == "GET" && l.target.starts_with("/repos/") && l.target.contains("/issues?")), "the refresh asked");
    assert!(!net.told().is_empty(), "the view is told to ask again");
    assert!(r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap().stale, "the entry was not renewed by the 304 that was asked before the write");
    // undisturbed: the 304 renews it, and nobody is told
    let r = seeded();
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    r.clock.advance(Duration::from_secs(61));
    let calm = hooked(&r, |_, _| {});
    let dynamic: Arc<dyn Net> = calm.clone();
    r.engine.list(&dynamic, list_params(ForgeItemKind::Issue, 1)).unwrap();
    r.engine.exec().run_pending();
    assert!(calm.told().is_empty(), "{:?}", calm.told());
    assert!(!r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap().stale, "the 304 renewed the entry");
    assert!(r.engine.cached(&list_key));
}

#[test]
fn frg_104_a_read_that_began_before_a_change_of_the_account_is_not_kept_after_it() {
    let (list_key, detail_key) = keys();
    let r = seeded();
    let net: Arc<dyn Net> = hooked(&r, |e, _| {
        let mut changed = config(ACCOUNT);
        changed.write = true;
        changed.repos = vec!["labowner/other".into()];
        e.set_account(changed);
    });
    let answer = r.engine.list(&net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert!(!answer.items.is_empty());
    assert!(!r.engine.cached(&list_key) && !r.engine.cached(&detail_key), "what was asked under the old settings is not kept under the new");
    // asked again under the new settings it is kept; the account being removed is the same
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert!(r.engine.cached(&list_key));
    let r = seeded();
    let net: Arc<dyn Net> = hooked(&r, |e, _| e.forget_account(ACCOUNT));
    r.engine.item(&net, item_params(ForgeItemKind::Issue, "1")).ok();
    r.engine.set_account(config(ACCOUNT));
    assert!(!r.engine.cached(&detail_key), "a read in flight across the removal of the account is not kept");
}

#[test]
fn frg_104_an_answer_too_big_for_the_cache_is_not_told_as_outdated() {
    let r = rig_with(Limits { bytes: 1, ..Limits::default() });
    let req = Req::List(list_params(ForgeItemKind::Issue, 1));
    let fetch = || r.engine.fetch(&*r.net, &req, None).unwrap().expect("an answer with a body");
    // it is not kept, but it is the forge's state: a view told to ask again would get the same big answer and ask for ever
    let (_, current) = r.engine.store(&req, fetch(), r.clock.now_ms(), r.engine.seen(&req));
    assert!(current && !r.engine.cached(&req.key()));
    // after a drop the same answer is outdated
    let seen = r.engine.seen(&req);
    let got = fetch();
    r.engine.after_write(ACCOUNT, &comment_action());
    assert!(!r.engine.store(&req, got, r.clock.now_ms(), seen).1);
}
