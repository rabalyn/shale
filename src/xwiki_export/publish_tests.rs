//! XWIKI-003 to XWIKI-006, XWIKI-012: the decisions of a push, against a pretend XWiki that keeps versions as the real one does.

use super::client::{Client, Remote};
use super::names::PageRef;
use super::plan::{Attached, Page, Plan};
use super::publish::{decide, load_state, run, Decision, Outcome, Run, Stored};
use crate::busy::Cancel;
use crate::http_curl::tests::mock_http_with;
use crate::secret::Secret;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A pretend XWiki: a page is made by a `PUT` (version 1.1) and every change, also an attachment, makes the next version.
#[derive(Default)]
pub(crate) struct Fake {
    pages: Mutex<HashMap<String, u32>>,
    log: Mutex<Vec<String>>,
    /// the attachments of a page (by its path): name and the number after `1.` of its version, which every upload raises
    attach: Mutex<HashMap<String, BTreeMap<String, u32>>>,
    /// the text of a page (by its path), when a test gives one
    contents: Mutex<HashMap<String, String>>,
    /// the pages that link to a page (by its path), as `Space.Page` ids: what the search for them answers, when their text names the file
    links: Mutex<HashMap<String, Vec<String>>>,
    /// while it is set, a `DELETE` of an attachment is refused with 403 (no right to delete)
    pub(crate) forbid_delete: std::sync::atomic::AtomicBool,
    /// while it is set, the search for the pages that show a file is answered with 500
    pub(crate) fail_backlinks: std::sync::atomic::AtomicBool,
    /// while it is set, a `PUT` of a page fails with 500
    pub(crate) fail_put: std::sync::atomic::AtomicBool,
    /// while it is set, a request for a page waits (a test that looks at a push that is running)
    pub(crate) hold: std::sync::atomic::AtomicBool,
}

impl Fake {
    pub(crate) fn serve(self: &Arc<Self>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let me = self.clone();
        mock_http_with(200, move |method, path, _headers, _body| {
            let raw = path.to_string();
            let path = path.split('?').next().unwrap_or("").to_string();
            me.log.lock().unwrap().push(format!("{method} {path}"));
            // the deadline only guards against a test that panicked with the switch still set (DEV-130)
            let guard = std::time::Instant::now() + std::time::Duration::from_secs(300);
            while path != "/rest/" && me.hold.load(std::sync::atomic::Ordering::SeqCst) && std::time::Instant::now() < guard {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let content = |path: &str| me.contents.lock().unwrap().get(path).map_or(String::new(), |c| format!("<content>{c}</content>"));
            let xml = |v: u32, path: &str| format!("<page xmlns=\"http://www.xwiki.org\"><title>t</title><version>1.{v}</version><author>XWiki.ada</author><modified>2026-12-02T08:00:00Z</modified>{}</page>", content(path));
            let mut pages = me.pages.lock().unwrap();
            if path == "/rest/" {
                return (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), "<xwiki xmlns=\"http://www.xwiki.org\"><version>17.10.15</version></xwiki>".into());
            }
            if let Some((page, name)) = path.split_once("/attachments/") {
                let mut attach = me.attach.lock().unwrap();
                return match (method, pages.get_mut(page)) {
                    ("PUT", Some(v)) => {
                        *v += 1;
                        *attach.entry(page.to_string()).or_default().entry(name.to_string()).or_insert(0) += 1;
                        (201, String::new(), String::new())
                    }
                    ("DELETE", Some(_)) if me.forbid_delete.load(std::sync::atomic::Ordering::SeqCst) => (403, String::new(), String::new()),
                    ("DELETE", Some(v)) => {
                        if attach.get_mut(page).and_then(|a| a.remove(name)).is_some() {
                            *v += 1;
                            (204, String::new(), String::new())
                        } else {
                            (404, String::new(), String::new())
                        }
                    }
                    _ => (404, String::new(), String::new()),
                };
            }
            if let Some(page) = path.strip_suffix("/attachments") {
                let list: String = me.attach.lock().unwrap().get(page).map_or(String::new(), |a| a.iter().map(|(n, v)| format!("<attachment><id>x</id><name>{n}</name><version>1.{v}</version></attachment>")).collect());
                return (200, String::new(), format!("<attachments xmlns=\"http://www.xwiki.org\">{list}</attachments>"));
            }
            if path == "/rest/wikis/xwiki/query" {
                if me.fail_backlinks.load(std::sync::atomic::Ordering::SeqCst) {
                    return (500, String::new(), String::new());
                }
                // `q=links:*Space.Sub.WebHome@name`, percent-encoded and with Solr's backslashes
                let q = raw.split('&').find_map(|kv| kv.strip_prefix("q=")).map(|v| crate::media::percent_decode(v).replace('\\', "")).unwrap_or_default();
                let (reference, file) = q.strip_prefix("links:*").and_then(|r| r.rsplit_once('@')).unwrap_or(("", ""));
                let spaces: Vec<&str> = reference.strip_suffix(".WebHome").map(|r| r.split('.').collect()).unwrap_or_default();
                let target = format!("/rest/wikis/xwiki{}", super::names::PageRef(spaces.iter().map(|s| s.to_string()).collect()).rest_path());
                let found: String = me.links.lock().unwrap().get(&target).map_or(String::new(), |l| {
                    l.iter()
                        .filter(|id| me.contents.lock().unwrap().get(&format!("/rest/wikis/xwiki/spaces/{}/pages/WebHome", id.trim_end_matches(".WebHome").replace('.', "/spaces/"))).is_none_or(|c| c.contains(&format!("@{file}"))))
                        .map(|id| format!("<searchResult><id>xwiki:{id}</id><pageFullName>{id}</pageFullName></searchResult>"))
                        .collect()
                });
                return (200, String::new(), format!("<searchResults xmlns=\"http://www.xwiki.org\">{found}</searchResults>"));
            }
            match method {
                "GET" => pages.get(&path).map_or((404, String::new(), String::new()), |v| (200, String::new(), xml(*v, &path))),
                "PUT" if me.fail_put.load(std::sync::atomic::Ordering::SeqCst) => (500, String::new(), String::new()),
                "PUT" => {
                    let v = pages.entry(path.clone()).and_modify(|v| *v += 1).or_insert(1);
                    let created = *v == 1;
                    (if created { 201 } else { 202 }, String::new(), xml(*v, &path))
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

    /// The requests the server has seen, as `METHOD path` (without a query).
    pub(crate) fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// The names of the attachments the server holds for the page.
    pub(crate) fn attachment_names(&self, page: &PageRef) -> Vec<String> {
        self.attach.lock().unwrap().get(&format!("/rest/wikis/xwiki{}", page.rest_path())).map_or(Vec::new(), |a| a.keys().cloned().collect())
    }

    /// The version the server holds of the page, `1.<n>`.
    pub(crate) fn version(&self, page: &PageRef) -> String {
        format!("1.{}", self.pages.lock().unwrap()[&format!("/rest/wikis/xwiki{}", page.rest_path())])
    }

    /// Somebody attaches a file, or sends a new version of one, to the page; `bump`: that makes a version of the page too, as it does in the
    /// XWiki (without it, only the attachment's version rises: the case that the second check of a delete is for).
    pub(crate) fn attach_by_somebody(&self, page: &PageRef, name: &str, bump: bool) {
        let path = format!("/rest/wikis/xwiki{}", page.rest_path());
        *self.attach.lock().unwrap().entry(path.clone()).or_default().entry(name.to_string()).or_insert(0) += 1;
        if bump {
            *self.pages.lock().unwrap().get_mut(&path).unwrap() += 1;
        }
    }

    /// Another page `other` (`Space.Page`) exists with this text and links to `page`.
    pub(crate) fn link_from(&self, page: &PageRef, other: &str, text: &str) {
        let other_path = format!("/rest/wikis/xwiki/spaces/{}/pages/WebHome", other.replace('.', "/spaces/"));
        self.pages.lock().unwrap().insert(other_path.clone(), 1);
        self.contents.lock().unwrap().insert(other_path, text.to_string());
        self.links.lock().unwrap().entry(format!("/rest/wikis/xwiki{}", page.rest_path())).or_default().push(format!("{other}.WebHome"));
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

/// A page `A` with these attachments, each a file in the test folder named like it (its hash is `h1`).
fn with_files(w: &World, text: &str, names: &[&str]) -> Page {
    let mut a = page("A", text);
    for n in names {
        let file = w.dir.join(format!("{n}.src"));
        std::fs::write(&file, n).unwrap();
        a.attachments.push(Attached { name: (*n).into(), file, hash: "h1".into(), bytes: None });
    }
    a
}

fn deletes_of(fake: &Fake) -> Vec<String> {
    fake.log().into_iter().filter(|l| l.starts_with("DELETE ")).collect()
}

// spec: XWIKI-063, XWIKI-065, XWIKI-067, XWIKI-071
#[test]
fn xwiki_063_a_picture_the_note_no_longer_uses_is_deleted_after_the_text_and_the_next_push_does_not_take_that_for_an_edit() {
    let w = World::new("xwiki-clean-removed");
    let a = with_files(&w, "text with pictures", &["pic.png", "mermaid-2.png", "mermaid-1.png"]);
    let o = w.go(&plan(vec![a.clone()]), false);
    assert_eq!((o.created.len(), o.attachments, o.deleted.len()), (1, 3, 0), "{o:?}");
    let state = load_state(&w.dir).pages["Docs.A.WebHome"].clone();
    assert_eq!(state.attachment_versions.len(), 3, "the version of every attachment that was sent is stored: {state:?}");
    // the note loses its picture and its second diagram, and the first diagram changes (it keeps its name, so it is replaced, not deleted)
    let mut b = with_files(&w, "text without them", &["mermaid-1.png"]);
    b.attachments[0].hash = "h2".into();
    let o = w.go(&plan(vec![b.clone()]), false);
    assert_eq!(o.changed, ["Docs.A.WebHome"], "{o:?}");
    assert_eq!(o.deleted, [("Docs.A.WebHome".to_string(), "mermaid-2.png".to_string()), ("Docs.A.WebHome".to_string(), "pic.png".to_string())], "{o:?}");
    assert!(o.not_deleted.is_empty() && o.failed.is_empty() && o.refused.is_empty(), "{o:?}");
    assert_eq!(w.fake.attachment_names(&b.page), ["mermaid-1.png"]);
    let log = w.fake.log();
    let text_at = log.iter().rposition(|l| l.starts_with("PUT ") && !l.contains("/attachments/")).unwrap();
    let first_delete = log.iter().position(|l| l.starts_with("DELETE ")).unwrap();
    assert!(text_at < first_delete, "the text first, then the deletes: {log:?}");
    assert!(deletes_of(&w.fake).iter().all(|l| l.contains("/pages/WebHome/attachments/")), "only attachments are deleted: {log:?}");
    assert_eq!(deletes_of(&w.fake).len(), 2);
    // the version the deletes made is stored: the next push is no edit of somebody else, and sends and deletes nothing
    let state = load_state(&w.dir).pages["Docs.A.WebHome"].clone();
    assert_eq!(state.version, w.fake.version(&b.page));
    assert_eq!(state.attachments.keys().collect::<Vec<_>>(), ["mermaid-1.png"]);
    let o = w.go(&plan(vec![b]), false);
    assert_eq!((o.unchanged, o.refused.len(), o.attachments, o.deleted.len()), (1, 0, 0, 0), "{o:?}");
    assert_eq!(deletes_of(&w.fake).len(), 2);
}

// spec: XWIKI-063, XWIKI-004
#[test]
fn xwiki_063_a_page_is_never_deleted_not_even_when_its_note_and_its_attachments_are_gone() {
    let w = World::new("xwiki-clean-page");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    let o = w.go(&plan(vec![]), false);
    assert_eq!(o.orphans.len(), 1);
    assert!(deletes_of(&w.fake).is_empty(), "{:?}", w.fake.log());
    assert_eq!(w.fake.attachment_names(&a.page), ["pic.png"], "a page that stays keeps its attachments");
}

// spec: XWIKI-064
#[test]
fn xwiki_064_an_attachment_of_a_colleague_is_never_touched_and_a_changed_page_deletes_nothing() {
    let w = World::new("xwiki-clean-colleague");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    // a file that is not in the state, whatever its version: not Shale's
    w.fake.attach_by_somebody(&a.page, "theirs.png", false);
    let b = with_files(&w, "two", &[]);
    let o = w.go(&plan(vec![b.clone()]), false);
    assert_eq!(o.deleted, [("Docs.A.WebHome".to_string(), "pic.png".to_string())], "{o:?}");
    assert_eq!(w.fake.attachment_names(&a.page), ["theirs.png"]);
    assert!(deletes_of(&w.fake).iter().all(|l| l.ends_with("/pic.png")), "{:?}", w.fake.log());
    // a colleague attaching a file makes a version of the page: the page is refused as XWIKI-003 says, and nothing of it is deleted
    let w = World::new("xwiki-clean-colleague-page");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    w.fake.attach_by_somebody(&a.page, "theirs.png", true);
    let o = w.go(&plan(vec![with_files(&w, "two", &[])]), false);
    assert_eq!((o.refused.len(), o.deleted.len(), o.not_deleted.len()), (1, 0, 0), "{o:?}");
    assert!(deletes_of(&w.fake).is_empty());
    assert_eq!(w.fake.attachment_names(&a.page), ["pic.png", "theirs.png"]);
}

// spec: XWIKI-064
#[test]
fn xwiki_064_an_attachment_that_somebody_replaced_is_not_deleted_and_said_once() {
    let w = World::new("xwiki-clean-replaced");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    // a new version of the file in the XWiki, with the page's own version as it was
    w.fake.attach_by_somebody(&a.page, "pic.png", false);
    let b = with_files(&w, "two", &[]);
    let o = w.go(&plan(vec![b.clone()]), false);
    assert!(o.deleted.is_empty() && deletes_of(&w.fake).is_empty(), "{o:?}");
    assert_eq!(o.not_deleted.len(), 1, "{o:?}");
    assert!(o.not_deleted[0].2.contains("replaced in the XWiki") && o.not_deleted[0].2.contains("1.2 instead of 1.1"), "{:?}", o.not_deleted);
    assert_eq!(w.fake.attachment_names(&a.page), ["pic.png"]);
    // it is no longer Shale's: the next push does not say it again
    let o = w.go(&plan(vec![b]), false);
    assert!(o.not_deleted.is_empty() && o.deleted.is_empty(), "{o:?}");
    assert!(load_state(&w.dir).pages["Docs.A.WebHome"].attachments.is_empty());
}

// spec: XWIKI-064
#[test]
fn xwiki_064_a_state_of_an_older_shale_without_versions_still_deletes_when_the_page_is_as_stored() {
    let w = World::new("xwiki-clean-old-state");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    let mut state = load_state(&w.dir);
    state.pages.get_mut("Docs.A.WebHome").unwrap().attachment_versions.clear();
    super::publish::save_state(&w.dir, &state).unwrap();
    let o = w.go(&plan(vec![with_files(&w, "two", &[])]), false);
    assert_eq!(o.deleted.len(), 1, "{o:?}");
}

// spec: XWIKI-065
#[test]
fn xwiki_065_a_page_whose_text_failed_to_save_deletes_nothing() {
    let w = World::new("xwiki-clean-text-first");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    w.fake.fail_put.store(true, std::sync::atomic::Ordering::SeqCst);
    let o = w.go(&plan(vec![with_files(&w, "two", &[])]), false);
    assert_eq!((o.failed.len(), o.deleted.len(), o.not_deleted.len()), (1, 0, 0), "{o:?}");
    assert!(deletes_of(&w.fake).is_empty());
    assert_eq!(w.fake.attachment_names(&a.page), ["pic.png"]);
    // the next run, when the server takes the text, deletes it
    w.fake.fail_put.store(false, std::sync::atomic::Ordering::SeqCst);
    let o = w.go(&plan(vec![with_files(&w, "two", &[])]), false);
    assert_eq!((o.changed.len(), o.deleted.len()), (1, 1), "{o:?}");
}

// spec: XWIKI-066
#[test]
fn xwiki_066_an_attachment_that_another_page_shows_is_kept_and_said() {
    let w = World::new("xwiki-clean-elsewhere");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    // the page itself links to itself, and another page shows this picture
    w.fake.links.lock().unwrap().insert(format!("/rest/wikis/xwiki{}", a.page.rest_path()), vec!["Docs.A.WebHome".into()]);
    w.fake.link_from(&a.page, "Other", "see image:Docs.A@pic.png here");
    let b = with_files(&w, "two", &[]);
    let o = w.go(&plan(vec![b.clone()]), false);
    assert!(o.deleted.is_empty() && deletes_of(&w.fake).is_empty(), "{o:?}");
    assert!(o.not_deleted[0].2.contains("another page shows it (Other.WebHome)"), "{:?}", o.not_deleted);
    // it stays Shale's: when the other page does not show it any more, it goes
    w.fake.contents.lock().unwrap().insert("/rest/wikis/xwiki/spaces/Other/pages/WebHome".into(), "only a link to the page".into());
    let o = w.go(&plan(vec![b]), false);
    assert_eq!(o.deleted.len(), 1, "{o:?}");
}

// spec: XWIKI-067
#[test]
fn xwiki_067_a_delete_the_server_refuses_is_a_line_of_the_report_and_the_push_goes_on() {
    let w = World::new("xwiki-clean-403");
    let a = with_files(&w, "one", &["pic.png"]);
    let c = page("C", "other page");
    w.go(&plan(vec![a.clone(), c.clone()]), false);
    w.fake.forbid_delete.store(true, std::sync::atomic::Ordering::SeqCst);
    let c2 = page("C", "other page, changed");
    let o = w.go(&plan(vec![with_files(&w, "two", &[]), c2.clone()]), false);
    assert_eq!((o.changed.len(), o.failed.len(), o.refused.len(), o.deleted.len()), (2, 0, 0, 0), "the text of both pages was saved: {o:?}");
    assert_eq!(o.not_deleted.len(), 1, "{o:?}");
    assert!(o.not_deleted[0].1 == "pic.png" && o.not_deleted[0].2.contains("403"), "{:?}", o.not_deleted);
    assert_eq!(w.fake.attachment_names(&a.page), ["pic.png"]);
    // it stays in the state, and the next push (with the right) deletes it
    assert!(load_state(&w.dir).pages["Docs.A.WebHome"].attachments.contains_key("pic.png"));
    w.fake.forbid_delete.store(false, std::sync::atomic::Ordering::SeqCst);
    let o = w.go(&plan(vec![with_files(&w, "two", &[]), c2]), false);
    assert_eq!((o.deleted.len(), o.refused.len()), (1, 0), "{o:?}");
}

// spec: XWIKI-067
#[test]
fn xwiki_067_the_dry_run_lists_what_would_be_deleted_and_changes_nothing_here_or_there() {
    let w = World::new("xwiki-clean-dry");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    let before = std::fs::read(w.dir.join(".shale/xwiki-state.json")).unwrap();
    let o = w.go(&plan(vec![with_files(&w, "two", &[])]), true);
    assert_eq!(o.deleted, [("Docs.A.WebHome".to_string(), "pic.png".to_string())], "{o:?}");
    assert!(deletes_of(&w.fake).is_empty());
    assert_eq!(w.fake.attachment_names(&a.page), ["pic.png"]);
    assert_eq!(std::fs::read(w.dir.join(".shale/xwiki-state.json")).unwrap(), before, "a dry run keeps no state");
}

// spec: XWIKI-066
#[test]
fn xwiki_066_an_attachment_is_kept_and_said_when_the_backlinks_cannot_be_read_and_the_next_push_asks_again() {
    let w = World::new("xwiki-clean-backlinks-500");
    let a = with_files(&w, "one", &["pic.png"]);
    w.go(&plan(vec![a.clone()]), false);
    w.fake.fail_backlinks.store(true, std::sync::atomic::Ordering::SeqCst);
    let b = with_files(&w, "two", &[]);
    let o = w.go(&plan(vec![b.clone()]), false);
    assert!(o.deleted.is_empty() && o.failed.is_empty() && o.refused.is_empty() && deletes_of(&w.fake).is_empty(), "{o:?}");
    assert_eq!(o.not_deleted.len(), 1, "{o:?}");
    assert_eq!(o.not_deleted[0].2, "kept: could not ask the XWiki whether another page shows it");
    assert!(load_state(&w.dir).pages["Docs.A.WebHome"].attachments.contains_key("pic.png"), "it stays in the state");
    w.fake.fail_backlinks.store(false, std::sync::atomic::Ordering::SeqCst);
    let o = w.go(&plan(vec![b]), false);
    assert_eq!(o.deleted.len(), 1, "{o:?}");
}
