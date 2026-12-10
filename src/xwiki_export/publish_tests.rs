//! XWIKI-003 to XWIKI-006, XWIKI-012: the decisions of a push, against a pretend XWiki that keeps versions as the real one does.

use super::client::{Client, Remote};
use super::names::PageRef;
use super::plan::{Attached, Page, Plan};
use super::publish::{decide, load_state, run, Decision, Outcome, Run, Stored};
use crate::busy::Cancel;
use crate::http_curl::tests::mock_http_with;
use crate::secret::Secret;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A pretend XWiki: a page is made by a `PUT` (version 1.1) and every change, also an attachment, makes the next version.
#[derive(Default)]
pub(crate) struct Fake {
    pages: Mutex<HashMap<String, u32>>,
    log: Mutex<Vec<String>>,
    /// while it is set, a request for a page waits (a test that looks at a push that is running)
    pub(crate) hold: std::sync::atomic::AtomicBool,
}

impl Fake {
    pub(crate) fn serve(self: &Arc<Self>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let me = self.clone();
        mock_http_with(200, move |method, path, _headers, _body| {
            let path = path.split('?').next().unwrap_or("").to_string();
            me.log.lock().unwrap().push(format!("{method} {path}"));
            while path != "/rest/" && me.hold.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let xml = |v: u32| format!("<page xmlns=\"http://www.xwiki.org\"><title>t</title><version>1.{v}</version><author>XWiki.ada</author><modified>2026-12-02T08:00:00Z</modified></page>");
            let mut pages = me.pages.lock().unwrap();
            if path == "/rest/" {
                return (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), "<xwiki xmlns=\"http://www.xwiki.org\"><version>17.10.15</version></xwiki>".into());
            }
            if let Some((page, _)) = path.split_once("/attachments/") {
                return match pages.get_mut(page) {
                    Some(v) => {
                        *v += 1;
                        (201, String::new(), String::new())
                    }
                    None => (404, String::new(), String::new()),
                };
            }
            match method {
                "GET" => pages.get(&path).map_or((404, String::new(), String::new()), |v| (200, String::new(), xml(*v))),
                "PUT" => {
                    let v = pages.entry(path).and_modify(|v| *v += 1).or_insert(1);
                    let created = *v == 1;
                    (if created { 201 } else { 202 }, String::new(), xml(*v))
                }
                _ => (405, String::new(), String::new()),
            }
        })
    }

    /// How many requests the server has seen.
    pub(crate) fn requests(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    pub(crate) fn put_count(&self) -> usize {
        self.log.lock().unwrap().iter().filter(|l| l.starts_with("PUT ") && !l.contains("/attachments/")).count()
    }

    pub(crate) fn deletes(&self) -> usize {
        self.log.lock().unwrap().iter().filter(|l| l.starts_with("DELETE")).count()
    }

    /// Somebody edits the page in the XWiki.
    pub(crate) fn edit(&self, page: &PageRef) {
        *self.pages.lock().unwrap().get_mut(&format!("/rest/wikis/xwiki{}", page.rest_path())).unwrap() += 1;
    }

    fn forget(&self, page: &PageRef) {
        self.pages.lock().unwrap().remove(&format!("/rest/wikis/xwiki{}", page.rest_path()));
    }
}

fn page(name: &str, text: &str) -> Page {
    Page { note: PathBuf::from(format!("{name}.md")), page: PageRef(vec!["Docs".into(), name.into()]), title: name.into(), content: text.into(), attachments: vec![] }
}

fn plan(pages: Vec<Page>) -> Plan {
    Plan { space: "Docs".into(), pages, ..Plan::default() }
}

struct World {
    dir: test_dir::TestDir,
    base: String,
    fake: Arc<Fake>,
}

impl World {
    fn new(tag: &str) -> World {
        let fake = Arc::new(Fake::default());
        let (base, _handle) = fake.serve();
        World { dir: test_dir::TestDir::new(tag), base, fake }
    }

    fn go(&self, plan: &Plan, dry_run: bool) -> Outcome {
        let client = Client::new(&self.base, "", "shale", Secret::new("pw")).unwrap().without_waiting();
        let r = Run { client: &client, root: &self.dir, server: &self.base, wiki: "xwiki", dry_run, cancel: &Cancel::default(), say: &|_| {} };
        run(plan, &r).unwrap()
    }
}

fn remote(v: &str) -> Remote {
    Remote { version: v.into(), author: "XWiki.ada".into(), modified: "2026-12-02T08:00:00Z".into() }
}

fn stored(v: &str, h: &str) -> Stored {
    Stored { version: v.into(), hash: h.into(), ..Stored::default() }
}

// spec: XWIKI-003
#[test]
fn xwiki_003_a_page_is_overwritten_only_when_its_version_is_the_one_shale_stored() {
    assert_eq!(decide(None, None, "h"), Decision::Create);
    assert!(matches!(decide(None, Some(&stored("1.1", "h")), "h"), Decision::Refuse(w) if w.contains("deleted in the XWiki")));
    assert!(matches!(decide(Some(&remote("1.1")), None, "h"), Decision::Refuse(w) if w.contains("did not make it")));
    let changed = decide(Some(&remote("1.3")), Some(&stored("1.2", "h")), "h");
    assert!(matches!(&changed, Decision::Refuse(w) if w.contains("changed in the XWiki") && w.contains("1.3") && w.contains("ada")), "{changed:?}");
    // the same text: nothing to send; another text: an update
    assert_eq!(decide(Some(&remote("1.2")), Some(&stored("1.2", "h")), "h"), Decision::Same);
    assert_eq!(decide(Some(&remote("1.2")), Some(&stored("1.2", "old")), "new"), Decision::Update);
}

// spec: XWIKI-003, XWIKI-004, XWIKI-005, XWIKI-006
#[test]
fn xwiki_003_a_changed_page_is_refused_and_reported_the_others_go_on_and_deleted_notes_are_only_reported() {
    let w = World::new("xwiki-publish");
    let (a, b) = (page("A", "one"), page("B", "two"));
    // the first push makes both
    let o = w.go(&plan(vec![a.clone(), b.clone()]), false);
    assert_eq!((o.created.len(), o.changed.len(), o.unchanged, o.refused.len(), o.server_version.as_str()), (2, 0, 0, 0, "17.10.15"));
    let state = load_state(&w.dir);
    assert_eq!(state.pages["Docs.A.WebHome"].version, "1.1");
    // XWIKI-006: the second one sends nothing
    let puts = w.fake.put_count();
    let o = w.go(&plan(vec![a.clone(), b.clone()]), false);
    assert_eq!((o.created.len(), o.changed.len(), o.unchanged), (0, 0, 2));
    assert_eq!(w.fake.put_count(), puts, "an unchanged page is not sent again");
    // a colleague edits A in the XWiki, the note changes too: A is refused and not touched, B is still handled
    w.fake.edit(&a.page);
    let a2 = page("A", "one, changed in Shale");
    let b2 = page("B", "two, changed in Shale");
    let o = w.go(&plan(vec![a2.clone(), b2.clone()]), false);
    assert_eq!(o.refused.len(), 1, "{o:?}");
    assert!(o.refused[0].0 == "Docs.A.WebHome" && o.refused[0].1.contains("changed in the XWiki"), "{:?}", o.refused);
    assert_eq!(o.changed, ["Docs.B.WebHome"]);
    assert_eq!(w.fake.pages.lock().unwrap()["/rest/wikis/xwiki/spaces/Docs/spaces/A/pages/WebHome"], 2, "the page of the colleague is as it was");
    assert_eq!(load_state(&w.dir).pages["Docs.A.WebHome"].version, "1.1", "the state of a refused page is kept");
    // it stays refused at the next run, there is no way to overwrite it
    let o = w.go(&plan(vec![a2, b2.clone()]), false);
    assert_eq!((o.refused.len(), o.changed.len(), o.unchanged), (1, 0, 1));
    // XWIKI-004: B's note is gone: its page is reported and stays, nothing is deleted
    let o = w.go(&plan(vec![]), false);
    let orphans: Vec<&str> = o.orphans.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(orphans, ["Docs.A.WebHome", "Docs.B.WebHome"]);
    assert_eq!(o.orphans[1].1, "B.md");
    assert_eq!(w.fake.deletes(), 0, "Shale never sends DELETE");
    assert!(w.fake.pages.lock().unwrap().contains_key("/rest/wikis/xwiki/spaces/Docs/spaces/B/pages/WebHome"));
}

// spec: XWIKI-003
#[test]
fn xwiki_003_a_page_that_is_there_and_not_shales_and_one_that_was_deleted_in_the_xwiki_are_refused() {
    let w = World::new("xwiki-publish-foreign");
    let a = page("A", "one");
    // a page of that name that Shale did not make
    w.fake.pages.lock().unwrap().insert("/rest/wikis/xwiki/spaces/Docs/spaces/A/pages/WebHome".into(), 4);
    let o = w.go(&plan(vec![a.clone()]), false);
    assert!(o.refused[0].1.contains("did not make it"), "{o:?}");
    assert_eq!(w.fake.put_count(), 0);
    // made by Shale, then deleted by somebody
    w.fake.forget(&a.page);
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!(o.created.len(), 1);
    w.fake.forget(&a.page);
    let o = w.go(&plan(vec![a]), false);
    assert!(o.refused[0].1.contains("deleted in the XWiki"), "{o:?}");
}

// spec: XWIKI-003, XWIKI-006
#[test]
fn xwiki_006_an_attachment_makes_a_version_too_and_that_is_not_taken_for_an_edit_of_somebody_else() {
    let w = World::new("xwiki-publish-attach");
    let file = w.dir.join("pic.bin");
    std::fs::write(&file, "PIC").unwrap();
    let mut a = page("A", "one");
    a.attachments = vec![Attached { name: "pic.png".into(), file: file.clone(), hash: "h1".into(), bytes: None }];
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!((o.created.len(), o.attachments), (1, 1));
    assert_eq!(load_state(&w.dir).pages["Docs.A.WebHome"].version, "1.2", "the version after the attachment");
    // nothing changed: nothing is sent, nothing is refused
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!((o.unchanged, o.refused.len(), o.attachments), (1, 0, 0), "{o:?}");
    // the file changed: only it is sent, the page is the same
    a.attachments[0].hash = "h2".into();
    let puts = w.fake.put_count();
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!((o.attachments, o.refused.len(), o.changed.len()), (1, 0, 0), "{o:?}");
    assert_eq!(w.fake.put_count(), puts);
    let o = w.go(&plan(vec![a]), false);
    assert_eq!((o.unchanged, o.refused.len()), (1, 0));
}

// spec: XWIKI-071, XWIKI-006
#[test]
fn xwiki_071_a_picture_made_in_memory_is_sent_once_and_again_only_when_its_hash_changed() {
    let w = World::new("xwiki-publish-diagram");
    let mut a = page("A", "one");
    a.attachments = vec![Attached { name: "mermaid-1.png".into(), file: PathBuf::new(), hash: "d1".into(), bytes: Some(b"PNG1".to_vec()) }];
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!((o.created.len(), o.attachments), (1, 1), "{o:?}");
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!((o.unchanged, o.refused.len(), o.attachments), (1, 0, 0), "an unchanged diagram is not sent again: {o:?}");
    // the diagram changed: the same name, another hash, so it is sent and replaces the file; the page text is the same
    a.attachments[0].hash = "d2".into();
    a.attachments[0].bytes = Some(b"PNG2".to_vec());
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!((o.attachments, o.refused.len(), o.changed.len()), (1, 0, 0), "{o:?}");
    let o = w.go(&plan(vec![a]), false);
    assert_eq!((o.unchanged, o.refused.len(), o.attachments), (1, 0, 0), "{o:?}");
}

// spec: XWIKI-041
#[test]
fn xwiki_041_a_dry_run_asks_the_server_and_changes_nothing_here_or_there() {
    let w = World::new("xwiki-publish-dry");
    let a = page("A", "one");
    let o = w.go(&plan(vec![a.clone()]), true);
    assert_eq!(o.created, ["Docs.A.WebHome"]);
    assert_eq!(w.fake.put_count(), 0);
    assert!(!w.dir.join(".shale/xwiki-state.json").exists(), "no state is written");
    w.go(&plan(vec![a.clone()]), false);
    let o = w.go(&plan(vec![page("A", "changed")]), true);
    assert_eq!(o.changed, ["Docs.A.WebHome"]);
    // a cancel stops before the next page
    let client = Client::new(&w.base, "", "shale", Secret::new("pw")).unwrap();
    let cancel = Cancel::default();
    cancel.cancel();
    let r = Run { client: &client, root: &w.dir, server: &w.base, wiki: "xwiki", dry_run: false, cancel: &cancel, say: &|_| {} };
    let o = run(&plan(vec![page("Z", "z")]), &r).unwrap();
    assert!(o.cancelled && o.created.is_empty());
}

// spec: XWIKI-003, XWIKI-011
#[test]
fn xwiki_003_the_state_is_about_one_server_and_a_wiki_and_holds_no_password() {
    let w = World::new("xwiki-publish-state");
    w.go(&plan(vec![page("A", "one")]), false);
    let text = std::fs::read_to_string(w.dir.join(".shale/xwiki-state.json")).unwrap();
    assert!(text.contains("Docs.A.WebHome") && !text.contains("pw") && !text.contains("shale\""), "{text}");
    // the same pages on another server: nothing stored applies, so a page that is there is not Shale's
    let other = World::new("xwiki-publish-state2");
    other.fake.pages.lock().unwrap().insert("/rest/wikis/xwiki/spaces/Docs/spaces/A/pages/WebHome".into(), 1);
    std::fs::create_dir_all(other.dir.join(".shale")).unwrap();
    std::fs::copy(w.dir.join(".shale/xwiki-state.json"), other.dir.join(".shale/xwiki-state.json")).unwrap();
    let o = other.go(&plan(vec![page("A", "one")]), false);
    assert_eq!(o.refused.len(), 1, "{o:?}");
}

// spec: XWIKI-003
#[test]
fn xwiki_003_a_push_that_stops_keeps_its_error_and_says_when_the_state_could_not_be_recorded_either() {
    use super::client::{Error, Kind};
    use super::publish::{stopped, State};
    let dir = test_dir::TestDir::new("xwiki-stopped");
    // the vault's .shale is a file, so the state folder cannot be made
    crate::fsutil::write_atomic(&dir.join(".shale"), b"not a folder").unwrap();
    let e = stopped(&dir, &State::default(), Error { kind: Kind::Server, message: "the XWiki answered 500".into() });
    assert_eq!(e.kind, Kind::Server);
    assert!(e.message.starts_with("the XWiki answered 500; and what was already pushed could not be recorded: "), "{}", e.message);
    // a state that can be saved: the error is the push's alone, and the state is on disk
    let ok = test_dir::TestDir::new("xwiki-stopped-ok");
    let e = stopped(&ok, &State::default(), Error { kind: Kind::Server, message: "the XWiki answered 500".into() });
    assert_eq!(e.message, "the XWiki answered 500");
    assert!(ok.join(super::publish::STATE_FILE).is_file());
}
