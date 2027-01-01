//! The XWiki add-on against the real stock XWiki of `tests/xwiki-env/` (XWIKI-042, EXT-141, DEV-100): a vault is pushed through the host's sink pipeline and the real
//! helper of `crates/shale-addon-xwiki` in process, pushed again, a colleague edits a page, a note is deleted. Run with the filter `xwiki_env` (the parent module's).
//! These are the cases of the suite of the built-in export, driven through `publish xwiki` instead of its client.

use super::{account, call, Rig, ADDON, ADMIN, PORT, SINK, USER};
use shale_addon_xwiki::names::PageRef;

const SPACE: &str = "ShaleEnvExport";

/// The macro ids of the office's default-flavor XWiki 18.4 (`tests/xwiki-env/office-macros.txt`, XWIKI-078, XWIKI-101): the stack has the same flavor,
/// so it must know exactly these macros and no page of the export may render "Unknown macro" (#1172).
const OFFICE_MACROS: &str = include_str!("../../tests/xwiki-env/office-macros.txt");

fn url() -> String {
    format!("http://127.0.0.1:{PORT}")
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

// spec: EXT-141, XWIKI-042, XWIKI-020, XWIKI-021, XWIKI-023, XWIKI-006, XWIKI-003, XWIKI-004, XWIKI-005
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn ext_141_the_suite_pushes_a_seeded_vault_through_the_add_on_refuses_a_changed_page_and_reports_a_deleted_note() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let space = format!("{SPACE}One");
    let notes = ["Guide", "Sub/Page", "Other"];
    clean(&space, &notes);
    let rig = Rig::new(
        "push",
        &space,
        "basic",
        "",
        &[("Guide.md", b"# The guide\n\nSee [[Sub/Page]] and **bold**.\n\n![[pic.png]]\n"), ("Sub/Page.md", b"A nested page.\n\n- one\n- two\n"), ("Other.md", b"Other one.\n"), ("pic.png", b"NOT-REALLY-A-PNG")],
    );
    rig.secret("password", USER.1);
    // a dry run asks and changes nothing
    let dry = rig.publish(&["--dry-run"]).unwrap();
    assert_eq!((Rig::count(&dry, "created"), Rig::count(&dry, "refused")), (3, 0), "{}", dry.text);
    assert_eq!(body_of(&[&space, "Guide"]).0, 404);
    let o = rig.publish(&[]).unwrap();
    assert!(o.text.contains("XWiki 18.4.8"), "{}", o.text);
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "changed"), Rig::count(&o, "attachments sent"), Rig::count(&o, "refused"), Rig::count(&o, "failed")), (3, 0, 1, 0, 0), "{}", o.text);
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
    // #1192: the file that is downloaded as a browser does it is the file of the vault, byte for byte
    assert_eq!(downloaded(&[&space, "Guide"], "pic.png"), b"NOT-REALLY-A-PNG", "the download is the source file");
    // the second push: nothing is sent, and the version the server has now is the stored one (the attachment made a version too)
    let again = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&again, "unchanged"), Rig::count(&again, "created"), Rig::count(&again, "changed"), Rig::count(&again, "refused"), Rig::count(&again, "attachments sent")), (3, 0, 0, 0, 0), "{}", again.text);
    // a colleague edits Guide in the XWiki (as the user, who may edit): a new version of the page
    let guide_page = PageRef(vec![space.clone(), "Guide".into()]);
    let theirs = "<page xmlns=\"http://www.xwiki.org\"><title>Guide</title><syntax>xwiki/2.1</syntax><content>The colleague wrote this.</content></page>";
    let edit = call(&account(USER), "PUT", &format!("/wikis/xwiki{}", guide_page.rest_path()), theirs);
    assert_eq!(edit.status, 202, "{}", edit.body);
    // the notes change in Shale: Guide is refused and keeps the colleague's text, Other goes
    rig.write("Guide.md", "Version two from Shale.\n");
    rig.write("Other.md", "Other two.\n");
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "refused"), Rig::count(&o, "changed"), Rig::count(&o, "created")), (1, 1, 0), "{}", o.text);
    assert!(o.text.contains("refused") && o.text.contains("Guide.WebHome") && o.text.contains("changed in the XWiki"), "{}", o.text);
    let (_, text) = body_of(&[&space, "Guide"]);
    assert!(text.contains("The colleague wrote this.") && !text.contains("Version two"), "{text}");
    assert!(body_of(&[&space, "Other"]).1.contains("Other two."));
    // and so on at the next run: there is no way to overwrite
    assert_eq!(Rig::count(&rig.publish(&[]).unwrap(), "refused"), 1);
    // a note that is deleted leaves its page where it is, and is reported
    rig.remove("Other.md");
    let o = rig.publish(&[]).unwrap();
    assert!(o.text.contains("stays in the XWiki, its note is gone") && o.text.contains("Other.WebHome") && o.text.contains("was Other.md"), "{}", o.text);
    assert_eq!(body_of(&[&space, "Other"]).0, 200, "the add-on deleted nothing");
    clean(&space, &notes);
}

// spec: XWIKI-069, XWIKI-071, XWIKI-006, XWIKI-042, EXT-134, XWIKI-143 (#1192: the attachment is downloaded and compared byte for byte)
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_071_a_mermaid_diagram_is_pushed_as_one_attachment_and_a_second_push_makes_no_new_version() {
    crate::env_lock::hold();
    let _in_process = crate::mermaid::export::InProcess::on();
    let space = format!("{SPACE}Diagram");
    let notes = ["Flow"];
    clean(&space, &notes);
    let rig = Rig::new("diagram", &space, "basic", "", &[("Flow.md", b"A flow:\n\n```mermaid\nflowchart LR\n    A[Write] --> B[Done]\n```\n")]);
    rig.secret("password", USER.1);
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "attachments sent"), Rig::count(&o, "refused"), Rig::count(&o, "failed")), (1, 1, 0, 0), "{}", o.text);
    let (status, page) = body_of(&[&space, "Flow"]);
    assert_eq!(status, 200);
    assert!(page.contains("[[image:mermaid-1.png||alt=\"Diagram 1\"]]") && !page.contains("language=\"mermaid\""), "{page}");
    let url_of = format!("{}/rest/wikis/xwiki{}/attachments", url(), PageRef(vec![space.clone(), "Flow".into()]).rest_path());
    let list = crate::http_curl::request_with("GET", &url_of, &[], "", &account(USER)).unwrap();
    assert_eq!(list.body.matches("<name>mermaid-1.png</name><size>").count(), 1, "{}", list.body);
    // #1192: the attachment, downloaded, is the picture the host drew, byte for byte (not only listed)
    let (_, drawn) = crate::actions::sink::render("mermaid", "flowchart LR\n    A[Write] --> B[Done]\n").expect("the host draws the diagram");
    assert!(drawn.starts_with(b"\x89PNG"), "the host's picture is a PNG");
    assert_eq!(downloaded(&[&space, "Flow"], "mermaid-1.png"), drawn, "the download is the picture the host rendered");
    let (_, before) = body_of(&[&space, "Flow"]);
    // the second push: the same source gives the same hash, so nothing is sent and no version is made
    let again = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&again, "unchanged"), Rig::count(&again, "created"), Rig::count(&again, "changed"), Rig::count(&again, "attachments sent")), (1, 0, 0, 0), "{}", again.text);
    let (_, after) = body_of(&[&space, "Flow"]);
    assert_eq!(before, after, "no new version of the page");
    clean(&space, &notes);
}

// spec: XWIKI-053, XWIKI-054, XWIKI-058, XWIKI-059, XWIKI-061, EXT-142, XWIKI-159
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_061_a_home_folder_is_pushed_into_a_nested_target_beside_existing_pages_which_stay_as_they_are() {
    crate::env_lock::hold();
    // the target is a nested page of the seeded space, beside its other pages
    let target = ["ShaleEnvSeed", "Handbook", "ShaleEnvHome"];
    let page_of = |tail: &[&str]| PageRef(target.iter().chain(tail).map(|s| s.to_string()).collect());
    let admin = account(ADMIN);
    let clean_up = || {
        for tail in [&["Infra", "Note"][..], &[]] {
            call(&admin, "DELETE", &format!("/wikis/xwiki{}", page_of(tail).rest_path()), "");
        }
    };
    clean_up();
    let rig = Rig::new(
        "home",
        "ShaleEnvSeed / Handbook / ShaleEnvHome",
        "basic",
        "Wiki",
        &[("Wiki/index.md", b"# Home of the test\n\nThe home page.\n"), ("Wiki/Infra/Note.md", b"A note.\n"), ("Outside.md", b"---\nxwiki: false\n---\nNot in the home folder.\n")],
    );
    rig.secret("password", USER.1);
    // what is there already
    let (seed_home, printers) = (body_of(&["ShaleEnvSeed"]), body_of(&["ShaleEnvSeed", "Handbook", "Printers"]));
    assert_eq!((seed_home.0, printers.0), (200, 200), "the seed is there");
    // the check: the target page is not there yet, which is no error (XWIKI-058)
    let said = rig.check().unwrap();
    assert!(said.starts_with("XWiki 18.4.8 answers at") && said.contains("The target ShaleEnvSeed / Handbook / ShaleEnvHome does not exist yet"), "{said}");
    // the dry run lists and sends nothing (XWIKI-059); a note outside the home folder is not pushed
    let dry = rig.publish(&["--dry-run"]).unwrap();
    assert_eq!(Rig::count(&dry, "created"), 2, "{}", dry.text);
    // (the host leaves a note outside every home folder out of the plan since the manifest names its `home_keys`, and says it in `outside` when it has the sink's property, #1202, XWIKI-159)
    assert!(dry.text.contains("outside the XWiki home folder") && dry.text.contains("Outside.md"), "{}", dry.text);
    assert_eq!(body_of(&[target[0], target[1], target[2], "Infra", "Note"]).0, 404);
    // the push: the home folder's notes land below the target (XWIKI-053)
    let first = rig.publish(&[]).unwrap();
    assert!(first.text.contains("space ShaleEnvSeed / Handbook / ShaleEnvHome: 2 created, 0 changed, 0 unchanged"), "{}", first.text);
    let (status, note) = body_of(&[target[0], target[1], target[2], "Infra", "Note"]);
    assert!(status == 200 && note.contains("A note."), "{note}");
    assert!(body_of(&[target[0], target[1], target[2]]).1.contains("The home page."), "the note `index` is the page of the target itself");
    assert_eq!(body_of(&[target[0], target[1], target[2], "Outside"]).0, 404, "nothing outside the home folder was pushed");
    // the pages that were there are as they were (XWIKI-061, EXT-142)
    assert_eq!(body_of(&["ShaleEnvSeed"]), seed_home);
    assert_eq!(body_of(&["ShaleEnvSeed", "Handbook", "Printers"]), printers);
    // the check now finds the target page and, on 18.4.8, the right to edit it (XWIKI-058)
    let said = rig.check().unwrap();
    assert!(said.contains("The target ShaleEnvSeed / Handbook / ShaleEnvHome exists and you may edit it"), "{said}");
    // a second push sends nothing
    let second = rig.publish(&[]).unwrap();
    assert!(second.text.contains("0 created, 0 changed, 2 unchanged"), "{}", second.text);
    clean_up();
}

// spec: XWIKI-160, XWIKI-161
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_161_two_homes_are_pushed_into_two_trees_and_neither_touches_the_other() {
    crate::env_lock::hold();
    let (a, b) = (["ShaleEnvSeed", "Handbook", "ShaleEnvHomeA"], ["ShaleEnvSeed", "Handbook", "ShaleEnvHomeB"]);
    let page_of = |target: &[&str], tail: &[&str]| PageRef(target.iter().chain(tail).map(|s| s.to_string()).collect());
    let admin = account(ADMIN);
    let clean_up = || {
        for (target, note) in [(&a, "Note"), (&b, "Note B")] {
            for tail in [&[note][..], &[]] {
                call(&admin, "DELETE", &format!("/wikis/xwiki{}", page_of(target, tail).rest_path()), "");
            }
        }
    };
    clean_up();
    let rig = Rig::new(
        "homes",
        "",
        "basic",
        "",
        &[
            ("Team A/index.md", b"# Home A\n\nThe home page of A.\n"),
            ("Team A/Note.md", b"A note of A, see [[Note B]].\n"),
            ("Team B/index.md", b"# Home B\n\nThe home page of B.\n"),
            ("Team B/Note B.md", b"A note of B.\n"),
            ("Loose.md", b"In no home.\n"),
        ],
    );
    // two rows instead of the plain home and space of the helper `Rig::new` writes
    let file = rig.vault.join(".shale").join("settings.json");
    let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let mine = settings["sinks"][ADDON][SINK].as_object_mut().unwrap();
    mine.remove("home");
    mine.remove("space");
    mine.insert("homes".into(), serde_json::json!([{"home": "Team A", "space": a.join(" / ")}, {"home": "Team B", "space": b.join(" / ")}]));
    std::fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
    rig.secret("password", USER.1);
    let seed = body_of(&["ShaleEnvSeed"]);
    let printers = body_of(&["ShaleEnvSeed", "Handbook", "Printers"]);
    let first = rig.publish(&[]).unwrap();
    assert!(first.text.contains("4 created"), "{}", first.text);
    let (status, text) = body_of(&[a[0], a[1], a[2], "Note"]);
    assert!(status == 200 && text.contains("A note of A"), "{text}");
    assert!(body_of(&[a[0], a[1], a[2]]).1.contains("The home page of A."), "the index of home A is its target's page");
    assert!(body_of(&[b[0], b[1], b[2]]).1.contains("The home page of B."));
    assert_eq!(body_of(&[b[0], b[1], b[2], "Note B"]).0, 200);
    assert_eq!(body_of(&[a[0], a[1], a[2], "Note B"]).0, 404, "a note of home B is not below home A's target");
    assert_eq!(body_of(&[a[0], a[1], a[2], "Loose"]).0, 404, "a note in no home is not pushed");
    // the link from home A goes to the page of home B
    assert!(body_of(&[a[0], a[1], a[2], "Note"]).1.contains("ShaleEnvHomeB"), "the link across homes");
    // the pages that were there are as they were
    assert_eq!(body_of(&["ShaleEnvSeed"]), seed);
    assert_eq!(body_of(&["ShaleEnvSeed", "Handbook", "Printers"]), printers);
    let second = rig.publish(&[]).unwrap();
    assert!(second.text.contains("0 created, 0 changed, 4 unchanged"), "{}", second.text);
    clean_up();
}

// spec: XWIKI-062, XWIKI-045, XWIKI-012
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_062_a_wrong_basic_password_is_refused_before_any_page_is_written_and_the_right_one_names_the_user() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Five");
    let notes = ["Guide"];
    clean(&space, &notes);
    let rig = Rig::new("basic-check", &space, "basic", "", &[("Guide.md", b"# The guide\n")]);
    // a wrong password is a visitor to the XWiki, which the header of the check tells (XWIKI-062): the check and the push say so, and nothing is written
    rig.secret("password", "not-the-password");
    let said = rig.check().unwrap_err();
    assert!(said.contains("user name or password is wrong"), "{said}");
    let f = rig.publish(&[]).unwrap_err();
    assert_eq!(f.exit, crate::cli::exit::Exit::SignIn, "{}", f.message);
    assert!(f.message.contains("user name or password is wrong"), "{}", f.message);
    assert_eq!(body_of(&[&space, "Guide"]).0, 404, "no page was written");
    // the right one names the user
    rig.secret("password", USER.1);
    let said = rig.check().unwrap();
    assert!(said.contains(&format!("signed in as XWiki.{}", USER.0)), "{said}");
    clean(&space, &notes);
}

/// The page as the XWiki renders it (HTML, with no skin around it).
fn rendered(space: &str, reference: &[&str]) -> (u16, String) {
    let path: Vec<String> = std::iter::once(space).chain(reference.iter().copied()).map(shale_addon_xwiki::names::encode).collect();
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
    let rig = Rig::new("layouts", &space, "basic", "", files);
    rig.secret("password", USER.1);
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "refused"), Rig::count(&o, "failed")), (8, 0, 0), "{}", o.text);
    // every page renders, with no macro error (an unknown macro or a wrong parameter is a `xwikirenderingerror` box)
    for page in ["Simple", "Article", "Encyclopedia", "Minutes", "Techdoc", "Mappings"] {
        let (status, html) = rendered(&space, &[page]);
        assert_eq!(status, 200, "{page}: {html}");
        let unknown: Vec<&str> = html.split("Unknown macro: ").skip(1).filter_map(|t| t.split('.').next()).collect();
        assert!(unknown.is_empty(), "{page}: a macro the XWiki does not know: {unknown:?} in {html}");
        assert_eq!(html.matches("xwikirenderingerror").count(), 0, "{page}: a macro error: {html}");
    }
    // the pages of the macros of the flavor are checked by the text the add-on wrote
    let (_, article) = body_of(&[&space, "Article"]);
    assert!(article.contains("(% class=\"figure\" %)\n(((") && article.contains("//Figure 1: Sea//") && !article.contains("{{figure"), "{article}");
    let (_, mappings) = body_of(&[&space, "Mappings"]);
    assert!(
        mappings.contains("{{documentTree root=\"document:\"")
            && mappings.contains("showAttachments=\"false\"")
            && mappings.contains("**Attachments**")
            && mappings.contains("[[pic.png&gt;&gt;attach:pic.png]]")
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

/// The bytes of an attachment as a browser downloads them (`/bin/download/<space>/<page>/WebHome/<name>`), #1192.
fn downloaded(reference: &[&str], name: &str) -> Vec<u8> {
    let url = format!("{}/bin/download/{}/WebHome/{name}", url(), reference.join("/"));
    let r = crate::http_curl::request_bytes("GET", &url, &[], "", &account(USER), 8 << 20).unwrap();
    assert_eq!(r.status, 200, "{url}");
    r.body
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
    let gone = format!("gone-{}.png", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
    let two = format!("Two pictures.\n\n![[a.png]]\n\n![[{gone}]]\n");
    let rig = Rig::new("clean", &space, "basic", "", &[("Pics.md", two.as_bytes()), ("a.png", b"AAA"), (gone.as_str(), b"BBB")]);
    rig.secret("password", USER.1);
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "attachments sent"), Rig::count(&o, "attachments deleted")), (1, 2, 0), "{}", o.text);
    let page = [space.as_str(), "Pics"];
    // the note drops its second picture: the dry run says it would go and sends nothing, the push deletes it after the text
    rig.write("Pics.md", "Two pictures, no: one.\n\n![[a.png]]\n");
    let dry = rig.publish(&["--dry-run"]).unwrap();
    assert!(dry.text.contains(&format!("would delete the attachment {gone}")), "{}", dry.text);
    assert_eq!(attachment_status(&page, &gone), 200, "a dry run deletes nothing");
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "changed"), Rig::count(&o, "attachments deleted"), Rig::count(&o, "refused"), Rig::count(&o, "failed")), (1, 1, 0, 0), "{}", o.text);
    assert_eq!((attachment_status(&page, &gone), attachment_status(&page, "a.png")), (404, 200));
    assert!(body_of(&page).1.contains("Two pictures, no: one."), "the text was saved");
    // XWIKI-068: it is in the recycle bin of the wiki, where the guide says it can be restored from
    assert!(in_recycle_bin(&gone), "{gone} is not in the recycle bin");
    // the version that the delete made is the stored one: the next push is no edit of somebody else
    let again = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&again, "unchanged"), Rig::count(&again, "refused"), Rig::count(&again, "attachments deleted"), Rig::count(&again, "attachments sent")), (1, 0, 0, 0), "{}", again.text);
    // a colleague attaches a file and sends a new version of the add-on's picture: the page changed, so it is refused and nothing is deleted
    assert_eq!(attach_by(USER, &page, "theirs.txt", "THEIRS"), 201);
    assert_eq!(attach_by(USER, &page, "a.png", "NEW-A"), 202);
    rig.write("Pics.md", "No pictures now.\n");
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "refused"), Rig::count(&o, "attachments deleted")), (1, 0), "{}", o.text);
    assert_eq!((attachment_status(&page, "theirs.txt"), attachment_status(&page, "a.png")), (200, 200));
    let kept = crate::http_curl::request_with("GET", &attachment_url(&page, "a.png"), &[], "", &account(USER)).unwrap();
    assert_eq!(kept.body, "NEW-A", "the replaced file is the colleague's now");
    clean(&space, &notes);
}

// spec: XWIKI-191, ADDON-044, XWIKI-063
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_191_a_picture_that_a_private_note_links_is_kept_on_the_page_said_and_not_deleted() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Held");
    let notes = ["Pics"];
    clean(&space, &notes);
    let rig = Rig::new("held", &space, "basic", "", &[("Pics.md", b"One picture.\n\n![[a.png]]\n"), ("a.png", b"AAA")]);
    rig.secret("password", USER.1);
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "attachments sent")), (1, 1), "{}", o.text);
    let page = [space.as_str(), "Pics"];
    // an e-mail that is not pushed links the picture: the page is written without it, and the picture on the XWiki stays
    rig.write("Mail.md", "---\ntype: email\n---\n[[a.png]]\n");
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "changed"), Rig::count(&o, "attachments deleted"), Rig::count(&o, "refused"), Rig::count(&o, "failed")), (1, 0, 0, 0), "{}", o.text);
    assert_eq!(attachment_status(&page, "a.png"), 200, "the file is not deleted");
    // the host says why the file is not sent among the warnings of the run (ADDON-044), the helper says in its report that the old copy is kept (XWIKI-191)
    assert!(o.warnings.iter().any(|w| w == "Pics.md: a.png is not sent: a private note links it, or a note that cannot be read may link it"), "{:?}", o.warnings);
    assert!(o.text.contains("kept: the note still shows this file"), "{}", o.text);
    assert!(!o.text.contains("deleted the attachment a.png"), "{}", o.text);
    // the next push sends nothing, deletes nothing and says it again
    let again = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&again, "unchanged"), Rig::count(&again, "refused"), Rig::count(&again, "attachments deleted"), Rig::count(&again, "attachments sent")), (1, 0, 0, 0), "{}", again.text);
    assert!(again.text.contains("kept: the note still shows this file"), "{}", again.text);
    assert_eq!(attachment_status(&page, "a.png"), 200);
    clean(&space, &notes);
}

// spec: XWIKI-067, EXT-142
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_067_a_person_without_the_right_to_delete_gets_a_line_of_the_report_and_the_push_is_not_failed_and_no_page_is_deleted() {
    crate::env_lock::hold();
    let space = format!("{SPACE}Denied");
    let notes = ["Pics", "Gone"];
    clean(&space, &notes);
    let rig = Rig::new("denied", &space, "basic", "", &[("Pics.md", b"Plain text.\n"), ("Gone.md", b"A note that goes.\n")]);
    rig.secret("password", USER.1);
    assert_eq!(Rig::count(&rig.publish(&[]).unwrap(), "created"), 2);
    let page = [space.as_str(), "Pics"];
    // a file that was sent at an earlier push of a longer note (made by hand here and put into the state), on a page that the user may not edit any more
    // (a deny right of the user for this page, set by the administrator)
    assert_eq!(attach_by(USER, &page, "old.png", "OLD"), 201);
    let object = format!("<object xmlns=\"http://www.xwiki.org\"><className>XWiki.XWikiRights</className><property name=\"levels\"><value>edit</value></property><property name=\"users\"><value>XWiki.{}</value></property><property name=\"allow\"><value>0</value></property></object>", USER.0);
    let made = call(&account(ADMIN), "POST", &format!("/wikis/xwiki{}/objects", PageRef(vec![space.clone(), "Pics".into()]).rest_path()), &object);
    assert_eq!(made.status, 201, "{}", made.body);
    let version = {
        let r = call(&account(USER), "GET", &format!("/wikis/xwiki{}", PageRef(vec![space.clone(), "Pics".into()]).rest_path()), "");
        super::between(&r.body, "version").to_string()
    };
    let listed = crate::http_curl::request_with("GET", &format!("{}/attachments", attachment_url(&page, "x").trim_end_matches("/attachments/x")), &[], "", &account(USER)).unwrap();
    let old_version = super::between(listed.body.split("<name>old.png</name>").nth(1).unwrap_or(""), "version").to_string();
    // the state of the sink in the vault: the page's stored version is the one the server has, and old.png is a file that was sent
    let state_file = crate::sinks::writeback::state_path(&rig.vault, crate::addon_xwiki::kit::ADDON, crate::addon_xwiki::kit::SINK);
    let mut state: serde_json::Value = serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
    let reference = format!("{space}.Pics.WebHome");
    state["pages"][&reference]["version"] = version.into();
    state["pages"][&reference]["attachments"]["old.png"] = "h".into();
    state["pages"][&reference]["attachment_versions"]["old.png"] = old_version.into();
    std::fs::write(&state_file, serde_json::to_vec(&state).unwrap()).unwrap();
    // the note that goes is deleted in the vault: its page stays (EXT-142)
    rig.remove("Gone.md");
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "refused"), Rig::count(&o, "failed"), Rig::count(&o, "attachments deleted")), (0, 0, 0), "{}", o.text);
    assert!(o.text.contains("not deleted: the attachment old.png") && o.text.contains("401"), "{}", o.text);
    assert_eq!(attachment_status(&page, "old.png"), 200);
    assert_eq!(body_of(&[&space, "Gone"]).0, 200, "no page is ever deleted, not even the page of a note that is gone");
    assert!(o.text.contains("stays in the XWiki, its note is gone"), "{}", o.text);
    clean(&space, &notes);
}

// spec: EXT-142
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn ext_142_no_request_to_delete_a_page_is_sent_when_a_note_is_removed_and_the_page_stays() {
    crate::env_lock::hold();
    let space = format!("{SPACE}NoDelete");
    let notes = ["Stays", "Gone"];
    clean(&space, &notes);
    let rig = Rig::new("no-delete", &space, "basic", "", &[("Stays.md", b"Stays.\n"), ("Gone.md", b"A note that goes.\n")]);
    rig.secret("password", USER.1);
    // every request of the add-on goes through the recording proxy of the rig (tests/xwiki-env/README.md)
    let recorded = rig.record();
    assert_eq!(Rig::count(&rig.publish(&[]).unwrap(), "created"), 2);
    rig.remove("Gone.md");
    let o = rig.publish(&[]).unwrap();
    assert!(o.text.contains("stays in the XWiki, its note is gone"), "{}", o.text);
    assert_eq!(body_of(&[&space, "Gone"]).0, 200, "the page of the note that is gone is still there");
    let sent = recorded.requests();
    assert!(sent.iter().any(|(m, t)| m == "PUT" && t.contains("/pages/")), "the recorder saw the pages being written: {sent:?}");
    let deletes: Vec<&(String, String)> = sent.iter().filter(|(m, _)| m == "DELETE").collect();
    assert!(deletes.is_empty(), "the add-on sent a DELETE: {deletes:?}");
    clean(&space, &notes);
}

// spec: XWIKI-145, XWIKI-143
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_145_a_push_with_the_wiki_written_xwiki_in_capitals_stores_attachments_that_download() {
    crate::env_lock::hold();
    // #1192: the file store of the XWiki writes the blobs of a wiki id with another case under another folder, so every download was a 404
    let space = format!("{SPACE}Wikicase");
    let notes = ["Pics"];
    clean(&space, &notes);
    let rig = Rig::new("wikicase", &space, "basic", "", &[("Pics.md", b"A picture:\n\n![[pic.png]]\n"), ("pic.png", b"NOT-REALLY-A-PNG")]);
    rig.secret("password", USER.1);
    let file = rig.vault.join(".shale").join("settings.json");
    let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    settings["sinks"][crate::addon_xwiki::kit::ADDON][crate::addon_xwiki::kit::SINK]["wiki"] = "xWiki".into();
    std::fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "attachments sent"), Rig::count(&o, "failed")), (1, 1, 0), "{}", o.text);
    assert_eq!(downloaded(&[&space, "Pics"], "pic.png"), b"NOT-REALLY-A-PNG", "the file comes back byte for byte");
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
    // a macro that the stock flavor installs and the office's list (read from the page of the syntax help) does not name: the stack cannot do without it,
    // and Shale writes none of them (XWIKI-078 lists what the writer writes)
    const STACK_ONLY: [&str; 1] = ["notificationsFiltersPreferences"];
    let extra: Vec<&&str> = stack.difference(&office).filter(|m| !STACK_ONLY.contains(*m)).collect();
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
    let rig =
        Rig::new("twice", &space, "basic", "", &[("pic.png", b"NOT-REALLY-A-PNG"), ("Parent/Parent.md", b"---\nxwiki-children: true\nxwiki-attachments: true\n---\n# Parent\n\n![[pic.png]]\n"), ("Parent/Child.md", b"A child page.\n")]);
    rig.secret("password", USER.1);
    let o = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&o, "created"), Rig::count(&o, "attachments sent"), Rig::count(&o, "refused"), Rig::count(&o, "failed")), (2, 1, 0, 0), "{}", o.text);
    let (status, html) = rendered(&space, &["Parent"]);
    assert_eq!(status, 200, "{html}");
    // Shale's own list has the heading "Attachments" once; the tree of the children macro would have an "Attachments" node of its own when it lists them too,
    // and it is asked not to (its address says `showAttachments=false`, which is no heading: the heading is the text between the tags)
    let places = html.matches("<strong>Attachments</strong>").count();
    assert_eq!(places, 1, "the files are listed {places} times (Shale's list and the children tree's Attachments node): {html}");
    assert!(html.contains("showAttachments=false"), "the tree is asked to leave the attachments out: {html}");
    clean(&space, &notes);
}

// spec: XWIKI-003, XWIKI-164, XWIKI-172
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_164_a_page_with_two_attachments_whose_one_changed_is_not_refused_by_its_own_uploads_and_an_edit_of_another_is() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let space = format!("{SPACE}Own");
    let notes = ["Doc"];
    clean(&space, &notes);
    let rig = Rig::new("own-uploads", &space, "basic", "", &[("Doc.md", b"# Doc\n\n![[a.png]]\n\n![[b.png]]\n"), ("a.png", b"A-ONE"), ("b.png", b"B-ONE")]);
    rig.secret("password", USER.1);
    // every version of the page that the server keeps, as the add-on asks for them
    let page_path = PageRef(vec![space.clone(), "Doc".into()]).rest_path();
    let versions = || {
        let r = call(&account(USER), "GET", &format!("/wikis/xwiki{page_path}/history?number=100"), "");
        assert_eq!(r.status, 200);
        r.body.matches("<historySummary>").count()
    };
    let first = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&first, "created"), Rig::count(&first, "attachments sent"), Rig::count(&first, "refused")), (1, 2, 0), "{}", first.text);
    let at_first = versions();
    // (the page with its files is one version: XWIKI-172)
    assert_eq!(at_first, 1, "the page and its two files are one version, not one for the page and one for each upload");
    // one of the pictures changes: only it is sent, with the page in one save, and that version is Shale's own (exactly one: the page's history is read back, XWIKI-177)
    std::fs::write(rig.vault.join("a.png"), b"A-TWO").unwrap();
    let second = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&second, "attachments sent"), Rig::count(&second, "refused")), (1, 0), "{}", second.text);
    assert_eq!(versions(), at_first + 1, "the changed picture and the page are exactly one more version");
    let third = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&third, "unchanged"), Rig::count(&third, "refused"), Rig::count(&third, "attachments sent")), (1, 0, 0), "the own uploads are not taken for an edit of somebody else: {}", third.text);
    assert_eq!(versions(), at_first + 1, "a push that changes nothing makes no version");
    // the note no longer shows one of the pictures: the new text is one version (no file to send, so a PUT), the delete (which stays a call of its own, XWIKI-172) exactly one more, and both are Shale's own (`explained_by_us` counts them)
    rig.write("Doc.md", "# Doc\n\n![[a.png]]\n");
    let fewer = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&fewer, "changed"), Rig::count(&fewer, "attachments deleted"), Rig::count(&fewer, "refused")), (1, 1, 0), "{}", fewer.text);
    assert_eq!(versions(), at_first + 3, "the text is one version and the delete exactly one");
    let same = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&same, "unchanged"), Rig::count(&same, "refused")), (1, 0), "the own delete is not taken for an edit of somebody else: {}", same.text);
    // a colleague edits the page: it is refused, and their text stays byte for byte
    let theirs = "<page xmlns=\"http://www.xwiki.org\"><title>Doc</title><syntax>xwiki/2.1</syntax><content>The colleague wrote this.</content></page>";
    assert_eq!(call(&account(USER), "PUT", &format!("/wikis/xwiki{page_path}"), theirs).status, 202);
    rig.write("Doc.md", "# Doc\n\nShale changed it.\n\n![[a.png]]\n\n![[b.png]]\n");
    let fourth = rig.publish(&[]).unwrap();
    assert_eq!(Rig::count(&fourth, "refused"), 1, "{}", fourth.text);
    assert_eq!(super::between(&body_of(&[&space, "Doc"]).1, "content"), "The colleague wrote this.", "their text, byte for byte");
    assert_eq!(versions(), at_first + 4, "the refused push made no version");
    clean(&space, &notes);
}
