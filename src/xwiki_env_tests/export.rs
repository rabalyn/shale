//! The XWiki export against the real stock XWiki of `tests/xwiki-env/` (XWIKI-042, DEV-100): a vault is pushed, pushed again, a colleague
//! edits a page, a note is deleted. Run with the filter `xwiki_env` (the parent module's).

use super::{account, call, ADMIN, PORT, USER};
use crate::busy::Cancel;
use crate::secret::Secret;
use crate::vault::Vault;
use crate::xwiki_export::client::Client;
use crate::xwiki_export::job;
use crate::xwiki_export::names::PageRef;
use crate::xwiki_export::publish::{self, Outcome};
use crate::xwiki_export::{names, plan};
use test_dir::TestDir;

const SPACE: &str = "ShaleEnvExport";

/// The macro ids of the office's default-flavor XWiki 18.4 (`tests/xwiki-env/office-macros.txt`, XWIKI-078, XWIKI-101): the stack has the same flavor,
/// so it must know exactly these macros and no page of the export may render "Unknown macro" (#1172).
const OFFICE_MACROS: &str = include_str!("../../tests/xwiki-env/office-macros.txt");

fn url() -> String {
    format!("http://127.0.0.1:{PORT}")
}

/// A vault `v/` below `d` whose XWiki settings name the test server and the space `space`.
fn vault(d: &TestDir, space: &str, files: &[(&str, &[u8])]) -> Vault {
    let root = d.join("v");
    let mut all: Vec<(&str, &[u8])> = vec![(".shale/settings.json", b"")];
    all.extend_from_slice(files);
    let settings = format!("{{\"version\": 1, \"xwiki\": {{\"enabled\": true, \"url\": \"{}\", \"user\": \"{}\", \"space\": \"{space}\", \"rules\": {{\"all_notes\": true}}}}}}", url(), USER.0);
    for (rel, bytes) in all {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, if rel == ".shale/settings.json" { settings.as_bytes() } else { bytes }).unwrap();
    }
    Vault::open(&root).unwrap()
}

fn push(v: &Vault, dry_run: bool) -> Outcome {
    let settings = crate::publish_rules::rules::read_settings(&v.root).unwrap();
    let p = plan::build(v, &settings).unwrap();
    let client = Client::new(&url(), "", USER.0, crate::secret::Secret::new(USER.1)).unwrap();
    let run = publish::Run { client: &client, root: &v.root, server: &url(), wiki: "xwiki", dry_run, cancel: &Cancel::default(), say: &|_| {} };
    publish::run(&p, &run).unwrap()
}

/// Delete the pages of the space as the administrator (they go to the recycle bin), the ones this test makes.
fn clean(space: &str, notes: &[&str]) {
    let admin = account(ADMIN);
    let names: Vec<Vec<String>> = notes.iter().map(|n| std::iter::once(space.to_string()).chain(n.split('/').map(String::from)).collect()).collect();
    for n in names.into_iter().chain(std::iter::once(vec![space.to_string()])) {
        call(&admin, "DELETE", &format!("/wikis/xwiki{}", PageRef(n).rest_path()), "");
    }
}

fn body_of(reference: &[&str]) -> (u16, String) {
    let r = call(&account(USER), "GET", &format!("/wikis/xwiki{}", PageRef(reference.iter().map(|s| s.to_string()).collect()).rest_path()), "");
    (r.status, r.body)
}

// spec: XWIKI-042, XWIKI-020, XWIKI-021, XWIKI-023, XWIKI-006
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_042_a_vault_is_pushed_as_nested_pages_with_its_attachment_and_a_second_push_sends_nothing() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let space = format!("{SPACE}One");
    let notes = ["Guide", "Sub/Page"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-push");
    let v = vault(&d, &space, &[("Guide.md", b"# The guide\n\nSee [[Sub/Page]] and **bold**.\n\n![[pic.png]]\n"), ("Sub/Page.md", b"A nested page.\n\n- one\n- two\n"), ("pic.png", b"NOT-REALLY-A-PNG")]);
    // a dry run asks and changes nothing
    let dry = push(&v, true);
    assert_eq!((dry.created.len(), dry.refused.len()), (2, 0), "{dry:?}");
    assert_eq!(body_of(&[&space, "Guide"]).0, 404);
    let o = push(&v, false);
    assert!(o.server_version.starts_with("18.4.8"), "{o:?}");
    assert_eq!((o.created.len(), o.changed.len(), o.attachments, o.refused.len(), o.failed.len()), (2, 0, 1, 0, 0), "{o:?}");
    // the pages: XWiki 2.1 syntax, the title, the nesting, the link as a reference
    let (status, guide) = body_of(&[&space, "Guide"]);
    assert_eq!(status, 200);
    assert!(guide.contains("<syntax>xwiki/2.1</syntax>") && guide.contains("<title>The guide</title>"), "{guide}");
    assert!(guide.contains(&format!("[[Sub/Page&gt;&gt;doc:{space}.Sub.Page.WebHome]]")) && guide.contains("[[image:pic.png]]") && guide.contains("**bold**"), "{guide}");
    let (status, nested) = body_of(&[&space, "Sub", "Page"]);
    assert_eq!(status, 200, "{nested}");
    assert!(nested.contains("* one\n* two"), "{nested}");
    // the attachment is there, with its bytes
    let file = crate::http_curl::request_with("GET", &format!("{}/rest/wikis/xwiki{}/attachments/pic.png", url(), PageRef(vec![space.clone(), "Guide".into()]).rest_path()), &[], "", &account(USER)).unwrap();
    assert_eq!((file.status, file.body.as_str()), (200, "NOT-REALLY-A-PNG"));
    // the second push: nothing is sent, and the version the server has now is the stored one (the attachment made a version too)
    let again = push(&v, false);
    assert_eq!((again.unchanged, again.created.len(), again.changed.len(), again.refused.len(), again.attachments), (2, 0, 0, 0, 0), "{again:?}");
    // the names are the ones of the plan
    let (refs, _) = names::pages(&[std::path::PathBuf::from("Guide.md")], std::slice::from_ref(&space), std::path::Path::new(""));
    assert_eq!(refs.values().next().unwrap().reference(), format!("{space}.Guide.WebHome"));
    clean(&space, &notes);
}

// spec: XWIKI-069, XWIKI-071, XWIKI-006, XWIKI-042
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_071_a_mermaid_diagram_is_pushed_as_one_attachment_and_a_second_push_makes_no_new_version() {
    crate::env_lock::hold();
    let _in_process = crate::mermaid::export::InProcess::on();
    let space = format!("{SPACE}Diagram");
    let notes = ["Flow"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-diagram");
    let v = vault(&d, &space, &[("Flow.md", b"A flow:\n\n```mermaid\nflowchart LR\n    A[Write] --> B[Done]\n```\n")]);
    let o = push(&v, false);
    assert_eq!((o.created.len(), o.attachments, o.refused.len(), o.failed.len()), (1, 1, 0, 0), "{o:?}");
    let (status, page) = body_of(&[&space, "Flow"]);
    assert_eq!(status, 200);
    assert!(page.contains("[[image:mermaid-1.png||alt=\"Diagram 1\"]]") && !page.contains("language=\"mermaid\""), "{page}");
    let url_of = format!("{}/rest/wikis/xwiki{}/attachments", url(), PageRef(vec![space.clone(), "Flow".into()]).rest_path());
    let list = crate::http_curl::request_with("GET", &url_of, &[], "", &account(USER)).unwrap();
    assert_eq!(list.body.matches("<name>mermaid-1.png</name><size>").count(), 1, "{}", list.body);
    let (_, before) = body_of(&[&space, "Flow"]);
    // the second push: the same text gives the same bytes, so nothing is sent and no version is made
    let again = push(&v, false);
    assert_eq!((again.unchanged, again.created.len(), again.changed.len(), again.refused.len(), again.attachments), (1, 0, 0, 0, 0), "{again:?}");
    let (_, after) = body_of(&[&space, "Flow"]);
    assert_eq!(before, after, "no new version of the page");
    let list = crate::http_curl::request_with("GET", &url_of, &[], "", &account(USER)).unwrap();
    assert_eq!(list.body.matches("<name>mermaid-1.png</name><size>").count(), 1, "still one attachment: {}", list.body);
    clean(&space, &notes);
}

// spec: XWIKI-042, XWIKI-003, XWIKI-004, XWIKI-005
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_042_a_page_a_colleague_changed_is_refused_not_overwritten_and_a_deleted_note_leaves_its_page() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Two");
    let notes = ["Guide", "Other"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-conflict");
    let v = vault(&d, &space, &[("Guide.md", b"Version one.\n"), ("Other.md", b"Other one.\n")]);
    let o = push(&v, false);
    assert_eq!(o.created.len(), 2, "{o:?}");
    // a colleague edits Guide in the XWiki (as the user, who may edit): a new version of the page
    let guide = PageRef(vec![space.clone(), "Guide".into()]);
    let theirs = "<page xmlns=\"http://www.xwiki.org\"><title>Guide</title><syntax>xwiki/2.1</syntax><content>The colleague wrote this.</content></page>";
    let edit = call(&account(USER), "PUT", &format!("/wikis/xwiki{}", guide.rest_path()), theirs);
    assert_eq!(edit.status, 202, "{}", edit.body);
    // the notes change in Shale: Guide is refused and keeps the colleague's text, Other goes
    std::fs::write(v.root.join("Guide.md"), "Version two from Shale.\n").unwrap();
    std::fs::write(v.root.join("Other.md"), "Other two.\n").unwrap();
    let v = Vault::open(&v.root).unwrap();
    let o = push(&v, false);
    assert_eq!((o.refused.len(), o.changed.len(), o.created.len()), (1, 1, 0), "{o:?}");
    assert!(o.refused[0].0.ends_with("Guide.WebHome") && o.refused[0].1.contains("changed in the XWiki"), "{:?}", o.refused);
    let (_, text) = body_of(&[&space, "Guide"]);
    assert!(text.contains("The colleague wrote this.") && !text.contains("Version two"), "{text}");
    assert!(body_of(&[&space, "Other"]).1.contains("Other two."));
    // and so on at the next run: there is no way to overwrite
    assert_eq!(push(&v, false).refused.len(), 1);
    // a note that is deleted leaves its page where it is, and is reported
    std::fs::remove_file(v.root.join("Other.md")).unwrap();
    let v = Vault::open(&v.root).unwrap();
    let o = push(&v, false);
    assert!(o.orphans.iter().any(|(p, n)| p.ends_with("Other.WebHome") && n == "Other.md"), "{:?}", o.orphans);
    assert_eq!(body_of(&[&space, "Other"]).0, 200, "Shale deleted nothing");
    clean(&space, &notes);
}

// spec: XWIKI-042, XWIKI-012
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_042_a_wrong_password_and_a_server_that_is_not_there_are_said_in_words() {
    crate::env_lock::hold();
    let wrong = Client::new(&url(), "", USER.0, crate::secret::Secret::new("not-the-password")).unwrap();
    // a read with a wrong password is a read as a visitor, which the wiki allows: the header of the check tells (XWIKI-062)
    let e = wrong.check().unwrap_err();
    assert_eq!(e.kind, crate::xwiki_export::client::Kind::Login);
    assert!(e.message.contains("user name or password is wrong"), "{e}");
    // and the write is refused too
    let e = wrong.put_page(&PageRef(vec!["ShaleEnvExportThree".into(), "A".into()]), "t", "c", "m", false).unwrap_err();
    assert_eq!(e.kind, crate::xwiki_export::client::Kind::Login);
    assert!(e.message.contains("user name or password"), "{e}");
    let good = Client::new(&url(), "", USER.0, crate::secret::Secret::new(USER.1)).unwrap();
    assert!(good.check().unwrap().starts_with("18.4.8"));
    assert!(good.session_user().is_some_and(|u| u.ends_with(&format!("XWiki.{}", USER.0))), "{:?}", good.session_user());
    let none = Client::new("http://127.0.0.1:1", "", USER.0, crate::secret::Secret::new(USER.1)).unwrap();
    assert!(none.check().is_err());
}

// spec: XWIKI-044, XWIKI-045, XWIKI-046
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_044_the_check_and_the_push_of_the_settings_page_work_on_the_real_xwiki() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Four");
    let notes = ["Guide", "Sub/Page"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-window");
    let v = vault(&d, &space, &[("Guide.md", b"# The guide\n\nSome **text**.\n"), ("Sub/Page.md", b"A nested page.\n")]);
    let settings = crate::publish_rules::rules::read_settings(&v.root).unwrap();
    // the check says the version the server answers (XWIKI-045)
    let said = job::check(&settings.xwiki, Some(Secret::new(USER.1))).unwrap();
    assert_eq!(said, format!("XWiki 18.4.8 answers at {}, signed in as XWiki.{}", url(), USER.0));
    // the push of the page is the push of the command: pages made, then nothing to send (XWIKI-046)
    let first = job::push(&v.root, Some(Secret::new(USER.1)), &Cancel::default(), &|_| {}).unwrap();
    assert!(first.line.contains("XWiki 18.4.8") && first.line.contains("2 created, 0 changed, 0 unchanged"), "{first:?}");
    assert!(first.problems.is_empty() && first.orphans.is_empty() && !first.cancelled, "{first:?}");
    assert!(body_of(&[&space, "Sub", "Page"]).1.contains("A nested page."));
    let second = job::push(&v.root, Some(Secret::new(USER.1)), &Cancel::default(), &|_| {}).unwrap();
    assert!(second.line.contains("0 created, 0 changed, 2 unchanged"), "{second:?}");
    // a note that changes, with a wrong password: the first write is refused in words (a wrong password is a visitor to the XWiki)
    std::fs::write(v.root.join("Guide.md"), "Changed.\n").unwrap();
    let e = job::push(&v.root, Some(Secret::new("not-the-password")), &Cancel::default(), &|_| {}).unwrap_err();
    assert!(e.contains("user name or password"), "{e}");
    clean(&space, &notes);
}

// spec: XWIKI-053, XWIKI-054, XWIKI-058, XWIKI-059, XWIKI-061
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_061_a_home_folder_is_pushed_into_a_nested_target_beside_existing_pages_which_stay_as_they_are() {
    crate::env_lock::hold();
    // the target is a nested page of the seeded space, beside its other pages
    let target = ["ShaleEnvSeed", "Handbook", "ShaleEnvHome"];
    let target_names: Vec<String> = target.iter().map(|s| s.to_string()).collect();
    let page_of = |tail: &[&str]| PageRef(target.iter().chain(tail).map(|s| s.to_string()).collect());
    let admin = account(ADMIN);
    let clean_up = || {
        for tail in [&["Infra", "Note"][..], &[]] {
            call(&admin, "DELETE", &format!("/wikis/xwiki{}", page_of(tail).rest_path()), "");
        }
    };
    clean_up();
    let d = TestDir::new("xwiki-env-home");
    let root = d.join("v");
    let settings =
        format!("{{\"version\": 1, \"xwiki\": {{\"enabled\": true, \"url\": \"{}\", \"user\": \"{}\", \"home\": \"Wiki\", \"space\": \"ShaleEnvSeed / Handbook / ShaleEnvHome\", \"rules\": {{\"all_notes\": true}}}}}}", url(), USER.0);
    for (rel, text) in [(".shale/settings.json", settings.as_str()), ("Wiki/index.md", "# Home of the test\n\nThe home page.\n"), ("Wiki/Infra/Note.md", "A note.\n"), ("Outside.md", "Not in the home folder.\n")] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let xw = crate::publish_rules::rules::read_settings(&root).unwrap().xwiki;
    // what is there already
    let (seed_home, printers) = (body_of(&["ShaleEnvSeed"]), body_of(&["ShaleEnvSeed", "Handbook", "Printers"]));
    assert_eq!((seed_home.0, printers.0), (200, 200), "the seed is there");
    // the check: the target page is not there yet, which is no error (XWIKI-058)
    let said = job::check_target(&xw, &target_names, Some(Secret::new(USER.1))).unwrap();
    assert!(said.starts_with("XWiki 18.4.8 answers at") && said.contains("ShaleEnvSeed / Handbook / ShaleEnvHome does not exist yet"), "{said}");
    // the dry run lists and sends nothing (XWIKI-059)
    let dry = job::push_run(&root, Some(Secret::new(USER.1)), true, &Cancel::default(), &|_| {}).unwrap();
    assert!(dry.dry_run && dry.created.len() == 2 && dry.problems.is_empty(), "{dry:?}");
    assert_eq!(dry.outside, ["Outside.md"], "a note outside the home folder is said, not pushed");
    assert_eq!(body_of(&[target[0], target[1], target[2], "Infra", "Note"]).0, 404);
    // the push: the home folder's notes land below the target (XWIKI-053)
    let first = job::push_run(&root, Some(Secret::new(USER.1)), false, &Cancel::default(), &|_| {}).unwrap();
    assert!(first.line.contains("space ShaleEnvSeed / Handbook / ShaleEnvHome: 2 created, 0 changed, 0 unchanged"), "{first:?}");
    assert!(first.problems.is_empty() && first.orphans.is_empty(), "{first:?}");
    let (status, note) = body_of(&[target[0], target[1], target[2], "Infra", "Note"]);
    assert!(status == 200 && note.contains("A note."), "{note}");
    assert!(body_of(&[target[0], target[1], target[2]]).1.contains("The home page."), "the note `index` is the page of the target itself");
    assert_eq!(body_of(&[target[0], target[1], target[2], "Outside"]).0, 404, "nothing outside the home folder was pushed");
    // the pages that were there are as they were (XWIKI-061)
    assert_eq!(body_of(&["ShaleEnvSeed"]), seed_home);
    assert_eq!(body_of(&["ShaleEnvSeed", "Handbook", "Printers"]), printers);
    // the check now finds the target page and, on 18.4.8, the right to edit it (XWIKI-058)
    let said = job::check_target(&xw, &target_names, Some(Secret::new(USER.1))).unwrap();
    assert!(said.contains("ShaleEnvSeed / Handbook / ShaleEnvHome exists and you may edit it"), "{said}");
    // a second push sends nothing
    let second = job::push_run(&root, Some(Secret::new(USER.1)), false, &Cancel::default(), &|_| {}).unwrap();
    assert!(second.line.contains("0 created, 0 changed, 2 unchanged"), "{second:?}");
    clean_up();
}

// spec: XWIKI-062, XWIKI-045
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_062_a_wrong_basic_password_is_refused_before_any_page_is_written_and_the_right_one_names_the_user() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Five");
    let notes = ["Guide"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-basic-check");
    let v = vault(&d, &space, &[("Guide.md", b"# The guide\n")]);
    let settings = crate::publish_rules::rules::read_settings(&v.root).unwrap();
    // the check and the push with a wrong password say so, and the push has written nothing (not even the space)
    let e = job::check(&settings.xwiki, Some(Secret::new("not-the-password"))).unwrap_err();
    assert!(e.contains("user name or password is wrong"), "{e}");
    let e = job::push(&v.root, Some(Secret::new("not-the-password")), &Cancel::default(), &|_| {}).unwrap_err();
    assert!(e.contains("user name or password is wrong"), "{e}");
    assert_eq!(body_of(&[&space, "Guide"]).0, 404, "no page was written");
    // a user name the wiki does not know is the same
    let mut stranger = settings.xwiki.clone();
    stranger.user = "nobody-here".into();
    assert!(job::check(&stranger, Some(Secret::new("x"))).unwrap_err().contains("user name or password is wrong"));
    // the right one names the user
    let said = job::check(&settings.xwiki, Some(Secret::new(USER.1))).unwrap();
    assert!(said.ends_with(&format!("signed in as XWiki.{}", USER.0)), "{said}");
    clean(&space, &notes);
}

/// The page as the XWiki renders it (HTML, with no skin around it).
fn rendered(space: &str, reference: &[&str]) -> (u16, String) {
    let path: Vec<String> = std::iter::once(space).chain(reference.iter().copied()).map(names::encode).collect();
    let r = crate::http_curl::request_with("GET", &format!("{}/bin/get/{}/WebHome?xpage=plain", url(), path.join("/")), &[], "", &account(USER)).unwrap();
    (r.status, r.body)
}

// spec: XWIKI-078, XWIKI-073, XWIKI-079, XWIKI-080, XWIKI-081, XWIKI-082, XWIKI-083, XWIKI-084, XWIKI-085, XWIKI-086, XWIKI-087, XWIKI-088, XWIKI-089, XWIKI-090, XWIKI-091, XWIKI-092
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_078_a_page_of_each_layout_and_each_mapping_renders_on_the_flavor_stack_without_a_macro_error() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Layouts");
    let notes = ["Simple", "Article", "Encyclopedia", "Minutes", "Techdoc", "Other", "Mappings/Child", "Mappings"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-layouts");
    let files: &[(&str, &[u8])] = &[
        ("pic.png", b"NOT-REALLY-A-PNG"),
        ("Other.md", b"The included note.\n"),
        ("Simple.md", b"---\nxwiki-layout: simple\n---\n# Simple\n\n## Paragraph 1\n\nText.\n\n### Sub-paragraph\n\nMore.\n"),
        ("Article.md", b"---\nxwiki-layout: article\n---\n# My new article\n\n> [!lead]\n> The lead text.\n\n## Paragraph 1\n\nBody text.\n\n![[pic.png]]\n*Figure 1: Sea*\n\n> [!infobox]\n> Facts here.\n"),
        ("Encyclopedia.md", b"---\nxwiki-layout: encyclopedia\n---\n# Quetzal\n\n> [!lead]\n> A bird.\n\n> [!infobox]\n> Region: Guatemala\n\n## Habitat\n\nForests.\n"),
        ("Minutes.md", b"---\nxwiki-layout: minutes\n---\n# Team Meeting\n\n## Attendees\n\nAnna, Ben\n\n## Action Items\n\n1. Do it\n"),
        ("Techdoc.md", b"---\nxwiki-layout: techdoc\ndokumenttyp: Technische Dokumentation\nservice: Mail\nstatus: Entwurf\n---\n> [!summary] Kurzbeschreibung:\n> A relay.\n\nFree text.\n"),
        (
            "Mappings/Mappings.md",
            b"---\nxwiki-children: true\nxwiki-attachments: true\nxwiki-grid: true\ntoc: true\n---\n# Mappings\n\n## H\n\nH<sub>2</sub>O and x<sup>2</sup>.\n\nTerm\n: Definition\n\nline one  \nline two\n\n![[Other]]\n\n![A sea](pic.png \"Sea view\")\n\n> [!gallery]\n> ![[pic.png]]\n> ![[pic.png|100]]\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n(% class=\"evil\" %)((( stays text )))\n",
        ),
        ("Mappings/Child.md", b"A child page.\n"),
    ];
    let v = vault(&d, &space, files);
    let o = push(&v, false);
    assert_eq!((o.created.len(), o.refused.len(), o.failed.len()), (8, 0, 0), "{o:?}");
    // every page renders, with no macro error (an unknown macro or a wrong parameter is a `xwikirenderingerror` box)
    for page in ["Simple", "Article", "Encyclopedia", "Minutes", "Techdoc", "Mappings"] {
        let (status, html) = rendered(&space, &[page]);
        assert_eq!(status, 200, "{page}: {html}");
        let unknown: Vec<&str> = html.split("Unknown macro: ").skip(1).filter_map(|t| t.split('.').next()).collect();
        assert!(unknown.is_empty(), "{page}: a macro the XWiki does not know: {unknown:?} in {html}");
        assert_eq!(html.matches("xwikirenderingerror").count(), 0, "{page}: a macro error: {html}");
    }
    // the pages of the macros of the flavor are checked by the text Shale wrote
    let (_, article) = body_of(&[&space, "Article"]);
    assert!(article.contains("(% class=\"figure\" %)(((") && article.contains("//Figure 1: Sea//") && !article.contains("{{figure"), "{article}");
    let (_, mappings) = body_of(&[&space, "Mappings"]);
    assert!(
        mappings.contains("{{documentTree root=\"document:\"")
            && mappings.contains("showAttachments=\"false\"")
            && mappings.contains("**Attachments**")
            && mappings.contains("[[pic.png>>attach:pic.png]]")
            && !mappings.contains("{{attachments"),
        "{mappings}"
    );
    // the plain caption and the plain list render as text on the XWiki
    let (_, article_html) = rendered(&space, &["Article"]);
    assert!(article_html.contains("Figure 1: Sea"), "{article_html}");
    let (_, mappings_html) = rendered(&space, &["Mappings"]);
    assert!(mappings_html.contains("Attachments") && mappings_html.contains("pic.png"), "{mappings_html}");
    // and what each layout writes is there: the classes and the macros
    for (page, wanted) in [
        ("Simple", vec!["floatinginfobox", "Paragraph 1"]),
        ("Article", vec!["jumbotron", "col-sm-8", "col-sm-4", "The lead text.", "Facts here."]),
        ("Encyclopedia", vec!["col-sm-push-8", "col-sm-pull-4", "jumbotron", "Region: Guatemala"]),
        ("Minutes", vec!["floatinginfobox", "Attendees"]),
        ("Techdoc", vec!["Servicekoordinator:in", "infomessage", "A relay."]),
        ("Mappings", vec!["<sub>2</sub>", "<sup>2</sup>", "<dl>", "The included note.", "grid", "stays text"]),
    ] {
        let (_, html) = rendered(&space, &[page]);
        for w in wanted {
            assert!(html.contains(w), "{page}: {w} is missing in {html}");
        }
    }
    clean(&space, &notes);
}

/// The address of an attachment of the page `reference`.
fn attachment_url(reference: &[&str], name: &str) -> String {
    format!("{}/rest/wikis/xwiki{}/attachments/{name}", url(), PageRef(reference.iter().map(|s| s.to_string()).collect()).rest_path())
}

/// Send `bytes` as the attachment `name` of the page, as `who` does it in the XWiki (a colleague).
fn attach_by(who: (&str, &str), reference: &[&str], name: &str, bytes: &str) -> u16 {
    crate::http_curl::request_with("PUT", &attachment_url(reference, name), &["Content-Type: application/octet-stream"], bytes, &account(who)).unwrap().status
}

fn attachment_status(reference: &[&str], name: &str) -> u16 {
    crate::http_curl::request_with("GET", &attachment_url(reference, name), &[], "", &account(USER)).unwrap().status
}

/// Whether the recycle bin of the wiki holds an attachment of this name (XWIKI-068). The stock REST API of 18.4.8 allows only Solr queries (HQL is refused
/// with 400, also for the administrator), so a page made by the administrator asks the store with a Groovy script and the test reads what it renders.
fn in_recycle_bin(name: &str) -> bool {
    let probe = ["ShaleEnvBinProbe"];
    let script = format!("{{{{groovy}}}}\nprintln \"BIN=\" + services.query.hql(\"select da.filename from DeletedAttachment da where da.filename = :n\").bindValue(\"n\", \"{name}\").execute()\n{{{{/groovy}}}}");
    let r = call(&account(ADMIN), "PUT", &format!("/wikis/xwiki{}", PageRef(probe.iter().map(|s| s.to_string()).collect()).rest_path()), &super::page("Probe", &script));
    assert!(matches!(r.status, 201 | 202), "the probe page was not saved: {}", r.status);
    let url = format!("{}/bin/get/{}/WebHome?xpage=plain", url(), probe[0]);
    let shown = crate::http_curl::request_with("GET", &url, &[], "", &account(ADMIN)).unwrap();
    assert!(shown.body.contains("BIN="), "the recycle bin could not be asked: {}", shown.body);
    shown.body.contains(&format!("BIN=[{name}]"))
}

// spec: XWIKI-063, XWIKI-064, XWIKI-065, XWIKI-067, XWIKI-068
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_063_a_removed_picture_is_deleted_to_the_recycle_bin_and_a_colleagues_or_a_replaced_file_is_not_touched() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Clean");
    let notes = ["Pics"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-clean");
    let gone = format!("gone-{}.png", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
    let two = format!("Two pictures.\n\n![[a.png]]\n\n![[{gone}]]\n");
    let v = vault(&d, &space, &[("Pics.md", two.as_bytes()), ("a.png", b"AAA"), (gone.as_str(), b"BBB")]);
    let o = push(&v, false);
    assert_eq!((o.created.len(), o.attachments, o.deleted.len()), (1, 2, 0), "{o:?}");
    let page = [space.as_str(), "Pics"];
    // the note drops its second picture: the dry run says it would go and sends nothing, the push deletes it after the text
    std::fs::write(v.root.join("Pics.md"), "Two pictures, no: one.\n\n![[a.png]]\n").unwrap();
    let v = Vault::open(&v.root).unwrap();
    let dry = push(&v, true);
    assert_eq!(dry.deleted.len(), 1, "{dry:?}");
    assert_eq!(attachment_status(&page, &gone), 200, "a dry run deletes nothing");
    let o = push(&v, false);
    assert_eq!((o.changed.len(), o.deleted.len(), o.not_deleted.len(), o.refused.len(), o.failed.len()), (1, 1, 0, 0, 0), "{o:?}");
    assert!(o.deleted[0].0.ends_with("Pics.WebHome") && o.deleted[0].1 == gone, "{:?}", o.deleted);
    assert_eq!((attachment_status(&page, &gone), attachment_status(&page, "a.png")), (404, 200));
    assert!(body_of(&page).1.contains("Two pictures, no: one."), "the text was saved");
    // XWIKI-068: it is in the recycle bin of the wiki, where the guide says it can be restored from
    assert!(in_recycle_bin(&gone), "{gone} is not in the recycle bin");
    // the version that the delete made is the stored one: the next push is no edit of somebody else
    let again = push(&v, false);
    assert_eq!((again.unchanged, again.refused.len(), again.deleted.len(), again.attachments), (1, 0, 0, 0), "{again:?}");
    // a colleague attaches a file and sends a new version of Shale's picture: the page changed, so it is refused and nothing is deleted
    assert_eq!(attach_by(USER, &page, "theirs.txt", "THEIRS"), 201);
    assert_eq!(attach_by(USER, &page, "a.png", "NEW-A"), 202);
    std::fs::write(v.root.join("Pics.md"), "No pictures now.\n").unwrap();
    let v = Vault::open(&v.root).unwrap();
    let o = push(&v, false);
    assert_eq!((o.refused.len(), o.deleted.len(), o.not_deleted.len()), (1, 0, 0), "{o:?}");
    assert_eq!((attachment_status(&page, "theirs.txt"), attachment_status(&page, "a.png")), (200, 200));
    let kept = crate::http_curl::request_with("GET", &attachment_url(&page, "a.png"), &[], "", &account(USER)).unwrap();
    assert_eq!(kept.body, "NEW-A", "the replaced file is the colleague's now");
    clean(&space, &notes);
}

// spec: XWIKI-067
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_067_a_person_without_the_right_to_delete_gets_a_line_of_the_report_and_the_push_is_not_failed() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Denied");
    let notes = ["Pics"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-denied");
    let v = vault(&d, &space, &[("Pics.md", b"Plain text.\n")]);
    assert_eq!(push(&v, false).created.len(), 1);
    let page = [space.as_str(), "Pics"];
    // a file that Shale sent at an earlier push of a longer note (made by hand here, and put into the state), on a page that the user may not
    // edit any more (a deny right of the user for this page, set by the administrator)
    assert_eq!(attach_by(USER, &page, "old.png", "OLD"), 201);
    let object = format!("<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiRights</className><property name=\"levels\"><value>edit</value></property><property name=\"users\"><value>XWiki.{}</value></property><property name=\"allow\"><value>0</value></property></object>", USER.0);
    let made = call(&account(ADMIN), "POST", &format!("/wikis/xwiki{}/objects", PageRef(vec![space.clone(), "Pics".into()]).rest_path()), &object);
    assert_eq!(made.status, 201, "{}", made.body);
    let client = Client::new(&url(), "", USER.0, Secret::new(USER.1)).unwrap();
    let pics = PageRef(vec![space.clone(), "Pics".into()]);
    let mut state = publish::load_state(&v.root);
    let stored = state.pages.get_mut(&pics.reference()).unwrap();
    stored.version = client.page(&pics).unwrap().unwrap().version;
    stored.attachments.insert("old.png".into(), "h".into());
    stored.attachment_versions.insert("old.png".into(), client.attachments(&pics).unwrap().into_iter().find(|a| a.name == "old.png").unwrap().version);
    publish::save_state(&v.root, &state).unwrap();
    let o = push(&v, false);
    assert_eq!((o.refused.len(), o.failed.len(), o.deleted.len(), o.not_deleted.len()), (0, 0, 0, 1), "{o:?}");
    assert!(o.not_deleted[0].1 == "old.png" && o.not_deleted[0].2.contains("401"), "{:?}", o.not_deleted);
    assert_eq!(attachment_status(&page, "old.png"), 200);
    clean(&space, &notes);
}

// spec: XWIKI-055
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_055_the_address_forms_a_browser_shows_open_on_the_stack_and_are_split_into_the_page_they_show() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Address");
    let notes = ["Sub"];
    clean(&space, &notes);
    let made = call(&account(USER), "PUT", &format!("/wikis/xwiki{}", PageRef(vec![space.clone(), "Sub".into()]).rest_path()), &super::page("Sub", "a nested page"));
    assert_eq!(made.status, 201);
    // the forms that a browser shows for the page: view or edit, with or without WebHome, with a query and a fragment, and the path of a wiki
    let expected = [space.clone(), "Sub".to_string()];
    for tail in [format!("bin/view/{space}/Sub/"), format!("bin/view/{space}/Sub/WebHome"), format!("bin/edit/{space}/Sub/WebHome"), format!("wiki/xwiki/view/{space}/Sub/"), format!("bin/view/{space}/Sub/?language=de#top")] {
        let address = format!("{}/{tail}", url());
        let shown = crate::http_curl::request_with("GET", &address, &[], "", &account(USER)).unwrap();
        assert_eq!(shown.status, 200, "{address}");
        let split = crate::xwiki_export::address::split(&address).unwrap();
        assert_eq!((split.server.as_str(), split.wiki.as_str(), split.space.as_slice()), (url().as_str(), "xwiki", expected.as_slice()), "{address}");
    }
    clean(&space, &notes);
}

/// What a Groovy script prints, run as the administrator on the page `probe` (the REST API of the stack answers no HQL, XWIKI-068, so a page asks
/// the server and the test reads what it renders). The script has no `<`, `>` or `&`, because it travels inside XML.
fn groovy_output(probe: &str, script: &str) -> String {
    let content = format!("{{{{groovy}}}}\n{script}\n{{{{/groovy}}}}");
    let r = call(&account(ADMIN), "PUT", &format!("/wikis/xwiki{}", PageRef(vec![probe.to_string()]).rest_path()), &super::page("Probe", &content));
    assert!(matches!(r.status, 201 | 202), "the probe page {probe} was not saved: {}", r.status);
    let url = format!("{}/bin/get/{probe}/WebHome?xpage=plain", url());
    crate::http_curl::request_with("GET", &url, &[], "", &account(ADMIN)).unwrap().body
}

/// The text between `start` and the next `;` in `body`.
fn printed<'a>(body: &'a str, start: &str) -> &'a str {
    let from = body.find(start).unwrap_or_else(|| panic!("the script printed no {start}: {body}")) + start.len();
    &body[from..from + body[from..].find(';').unwrap_or_else(|| panic!("no ; after {start}: {body}"))]
}

// spec: XWIKI-101, XWIKI-078
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_101_the_stack_knows_exactly_the_macros_of_the_office_wiki() {
    crate::env_lock::hold();
    let body = groovy_output("ShaleEnvMacroList", "println \"MACROS=\" + services.rendering.getMacroDescriptors(org.xwiki.rendering.syntax.Syntax.XWIKI_2_1).collect { it.id.id }.sort().join(\",\") + \";\"");
    let stack: std::collections::BTreeSet<&str> = printed(&body, "MACROS=").split(',').filter(|m| !m.is_empty()).collect();
    let office: std::collections::BTreeSet<&str> = OFFICE_MACROS.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let extra: Vec<&&str> = stack.difference(&office).collect();
    let missing: Vec<&&str> = office.difference(&stack).collect();
    assert!(extra.is_empty() && missing.is_empty(), "the stack and the office's list differ (tests/xwiki-env/office-macros.txt).\nextra on the stack: {extra:?}\nmissing on the stack: {missing:?}");
    assert!(!stack.contains("figure") && stack.contains("children"), "{stack:?}");
}

// spec: XWIKI-101, XWIKI-089
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_101_a_page_with_the_children_macro_renders_its_child_without_a_rendering_error() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Children");
    let notes = ["Parent/Child", "Parent"];
    clean(&space, &notes);
    let me = account(USER);
    let made = call(&me, "PUT", &format!("/wikis/xwiki{}", PageRef(vec![space.clone(), "Parent".into()]).rest_path()), &super::page("Parent", "{{children/}}"));
    assert_eq!(made.status, 201, "{}", made.body);
    let made = call(&me, "PUT", &format!("/wikis/xwiki{}", PageRef(vec![space.clone(), "Parent".into(), "Child".into()]).rest_path()), &super::page("Child", "A child."));
    assert_eq!(made.status, 201, "{}", made.body);
    let (status, html) = rendered(&space, &["Parent"]);
    assert_eq!(status, 200, "{html}");
    assert!(!html.contains("xwikirenderingerror") && !html.contains("Unknown macro"), "{html}");
    assert!(html.contains("Child"), "the tree shows the child page: {html}");
    clean(&space, &notes);
}

// spec: XWIKI-102, XWIKI-089, XWIKI-090
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_102_a_page_with_children_and_attachments_lists_its_files_once() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Twice");
    let notes = ["Parent/Child", "Parent"];
    clean(&space, &notes);
    let d = TestDir::new("xwiki-env-twice");
    let v = vault(&d, &space, &[("pic.png", b"NOT-REALLY-A-PNG"), ("Parent/Parent.md", b"---\nxwiki-children: true\nxwiki-attachments: true\n---\n# Parent\n\n![[pic.png]]\n"), ("Parent/Child.md", b"A child page.\n")]);
    let o = push(&v, false);
    assert_eq!((o.created.len(), o.attachments, o.refused.len(), o.failed.len()), (2, 1, 0, 0), "{o:?}");
    let (status, html) = rendered(&space, &["Parent"]);
    assert_eq!(status, 200, "{html}");
    // Shale's own list has the heading "Attachments" once; the tree of the children macro has an "Attachments" node of its own when it lists them too
    let places = html.matches("Attachments").count();
    assert_eq!(places, 1, "the files are listed {places} times (Shale's list and the children tree's Attachments node): {html}");
    clean(&space, &notes);
}
