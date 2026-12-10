//! The five XWiki templates (TPL-050 to TPL-055) without a window: what each makes, when they are offered, the hint, and the
//! page each note is written as by the XWiki writer (the structure of the office's template). The real-server test of TPL-055
//! is `xwiki_env_tests::export`.

use super::expand::{prompts, Mode};
use super::hint::{self, Opens};
use super::model::{Kind, Template};
use super::source::{shipped, Builtin, List, Shipped, State};
use super::{cached, made_for_test};
use crate::xwiki_export::writer::{write, Attachment, Resolver};
use std::path::Path;

/// The five: id, the name of the menu, the layout.
const SET: [(&str, &str, &str); 5] = [
    ("xwiki/encyclopedia", "Enzyklopädie", "encyclopedia"),
    ("xwiki/minutes", "Besprechungsprotokoll", "minutes"),
    ("xwiki/article", "Artikel", "article"),
    ("xwiki/simple", "Einfache Seite", "simple"),
    ("xwiki/techdoc", "Technische Dokumentation", "techdoc"),
];

fn vault(tag: &str, settings: Option<&str>) -> test_dir::TestDir {
    let dir = test_dir::TestDir::new(&format!("templates-xwiki-{tag}"));
    if let Some(json) = settings {
        let file = crate::vault_state::VaultData::settings_path(dir.as_ref());
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, json).unwrap();
    }
    dir
}

const ON: &str = "{\"version\": 1, \"xwiki\": {\"enabled\": true}}";

/// The value of a front matter key of a note, empty when the key is missing or has no value.
fn property(text: &str, key: &str) -> String {
    crate::markdown::front_matter_values(text).into_iter().find(|(k, _)| k == key).map(|(_, v)| v.join(", ")).unwrap_or_default()
}

/// The lines of the body (after the front matter) that are headings, as `(level, text)`.
fn md_headings(text: &str) -> Vec<(usize, String)> {
    let body = text.splitn(3, "---\n").nth(2).unwrap_or(text);
    body.lines().filter(|l| l.starts_with('#')).map(|l| (l.chars().take_while(|c| *c == '#').count(), l.trim_start_matches('#').trim().to_string())).collect()
}

// spec: TPL-050
#[test]
fn tpl_050_the_five_templates_have_the_office_names_the_group_xwiki_and_each_its_layout() {
    let dir = vault("names", Some(ON));
    let offered: Vec<_> = Builtin.offered(dir.as_ref()).into_iter().filter(|o| o.key.starts_with("xwiki/")).collect();
    assert_eq!(offered.len(), 5, "{offered:?}");
    for (id, name, layout) in SET {
        let o = offered.iter().find(|o| o.key == id).unwrap_or_else(|| panic!("{id} is not offered"));
        assert_eq!((o.name.as_str(), o.group.as_str()), (name, "XWiki"), "{id}");
        let t = Template::parse(id, &Builtin.text(id).unwrap()).unwrap();
        assert_eq!(t.kinds, [Kind::NewNote], "{id}");
        assert!(t.warnings.is_empty(), "{id}: {:?}", t.warnings);
        assert!(super::source::valid_key(id));
        assert_eq!(property(&made_for_test(id, "Title"), "xwiki-layout"), layout, "{id}");
    }
}

// spec: TPL-051
#[test]
fn tpl_051_each_body_has_the_headings_and_the_callouts_of_its_office_template() {
    let with_title = |rest: Vec<(usize, String)>| -> Vec<(usize, String)> { std::iter::once((1, "Title".to_string())).chain(rest).collect() };
    let simple = made_for_test("xwiki/simple", "Title");
    assert_eq!(md_headings(&simple), with_title(heads(&paragraphs())));
    assert!(!simple.contains("[!"), "no callout");
    let article = made_for_test("xwiki/article", "Title");
    assert_eq!(md_headings(&article), with_title(heads(&paragraphs())));
    assert!(article.contains("> [!lead]\n> ") && !article.contains("[!infobox]"), "{article}");
    let encyclopedia = made_for_test("xwiki/encyclopedia", "Title");
    let mut want = heads(&paragraphs());
    want.push((1, "References".to_string()));
    assert_eq!(md_headings(&encyclopedia), with_title(want));
    assert!(encyclopedia.contains("> [!lead]\n> ") && encyclopedia.contains("> [!infobox]\n"), "{encyclopedia}");
    for key in ["Morphology", "Region", "Price", "Image"] {
        assert!(encyclopedia.contains(&format!("> | {key} |")), "{key}: {encyclopedia}");
    }
    let minutes = made_for_test("xwiki/minutes", "Team Meeting");
    let want: Vec<(usize, String)> =
        [(1, "Team Meeting"), (2, "Attendees"), (2, "Agenda"), (3, "Last Meeting Follow-up"), (3, "New Business"), (2, "Notes"), (2, "Action Items"), (2, "Next Meeting Agenda")].into_iter().map(|(l, t)| (l, t.to_string())).collect();
    assert_eq!(md_headings(&minutes), want);
    assert!(minutes.contains("**2026-12-03** / 09:05 / Place"), "the date and the time of the moment, and the place to fill in: {minutes}");
}

// spec: TPL-052
#[test]
fn tpl_052_the_technical_documentation_has_the_table_as_properties_and_the_summary_as_a_callout() {
    let t = made_for_test("xwiki/techdoc", "Mail relay");
    assert_eq!(property(&t, "dokumenttyp"), "Technische Dokumentation");
    assert_eq!(property(&t, "status"), "Entwurf", "the first choice");
    for key in ["service", "servicekoordinator", "team"] {
        assert_eq!(property(&t, key), "", "{key} is there to be filled in");
        assert!(t.lines().any(|l| l.starts_with(&format!("{key}:"))), "{key} is a line of the front matter: {t}");
    }
    assert!(t.contains("> [!summary] Kurzbeschreibung:\n> *Für die Kurzbeschreibung eignet sich ein kompakter Abschnitt mit: Zweck des Systems, wichtigste Funktion, Zielgruppe oder Einsatzbereich, ggf. kritische Besonderheiten*\n"), "{t}");
    assert!(t.contains("*Freie Dokumentation ab hier. Es können gerne auch Unterseiten erstellt werden. Für diese ist die Vorlage nicht mehr zwingend zu nutzen.*"), "{t}");
    assert!(!t.contains("\\*"), "the slip of the office template is not copied");
    // the status is a choice asked when the note is made
    let template = Template::parse("xwiki/techdoc", &Builtin.text("xwiki/techdoc").unwrap()).unwrap();
    let asked = prompts(&template, Mode::NewNote);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].label, "Status");
    assert_eq!(asked[0].choices, ["Entwurf", "Review", "Freigegeben", "Archiviert"]);
}

// spec: TPL-053
#[test]
fn tpl_053_the_set_is_offered_only_while_the_vaults_xwiki_export_is_on() {
    let xwiki = |root: &Path| -> Vec<String> { Builtin.offered(root).into_iter().map(|o| o.key).filter(|k| k.starts_with("xwiki/")).collect() };
    let on = vault("on", Some(ON));
    assert_eq!(xwiki(on.as_ref()).len(), 5);
    assert!(List::build(on.as_ref(), &shipped()).entries.iter().filter(|e| e.group == "XWiki").all(|e| e.state == State::Original));
    assert_eq!(List::build(on.as_ref(), &shipped()).entries.iter().filter(|e| e.group == "XWiki").count(), 5);
    for (tag, settings) in [("none", None), ("off", Some("{\"version\": 1, \"xwiki\": {\"enabled\": false}}")), ("absent", Some("{\"version\": 1}")), ("broken", Some("{not json")), ("text", Some("{\"xwiki\": {\"enabled\": \"true\"}}"))] {
        let dir = vault(tag, settings);
        assert!(xwiki(dir.as_ref()).is_empty(), "{tag}");
        assert!(List::build(dir.as_ref(), &shipped()).entries.iter().all(|e| e.group != "XWiki"), "{tag}: not in the menus");
        assert!(super::resolve(dir.as_ref(), &shipped(), "xwiki/simple").is_err(), "{tag}: and not to be made from either");
    }
    assert!(super::resolve(on.as_ref(), &shipped(), "xwiki/simple").is_ok());
    // the check reads the file and writes nothing: a broken settings file stays as it is
    let broken = vault("kept", Some("{not json"));
    xwiki(broken.as_ref());
    assert_eq!(std::fs::read_to_string(crate::vault_state::VaultData::settings_path(broken.as_ref())).unwrap(), "{not json");
}

// spec: TPL-054
#[test]
fn tpl_054_the_hint_is_in_the_list_while_the_export_is_off_leads_to_its_setting_and_goes_when_dismissed_or_switched_on() {
    let off = vault("hint-off", None);
    let list = List::build(off.as_ref(), &shipped());
    assert_eq!(list.hints.len(), 1);
    let h = &list.hints[0];
    assert_eq!((h.id.as_str(), h.label.as_str(), h.opens), (hint::XWIKI_ID, "XWiki templates: set up the XWiki export…", Opens::XwikiExport));
    // switched on: the templates are there and the hint is not
    let on = vault("hint-on", Some(ON));
    assert!(List::build(on.as_ref(), &shipped()).hints.is_empty());
    // dismissed for good (per device: the id is in the settings of this computer): not in the list that the menus get
    let v = crate::vault::Vault::open(off.as_ref()).unwrap();
    let ctx = eframe::egui::Context::default();
    assert_eq!(cached(&ctx, &v, &[]).hints.len(), 1);
    assert!(cached(&ctx, &v, &[hint::XWIKI_ID.to_string()]).hints.is_empty(), "the list is made again when the dismissed ones change");
    assert!(cached(&ctx, &v, &["other".to_string()]).hints.len() == 1, "another hint's dismissal does not hide this one");
}

/// A resolver that finds nothing: the templates have no link and no picture.
struct Plain;

impl Resolver for Plain {
    fn page(&mut self, _target: &str) -> Option<String> {
        None
    }

    fn attachment(&mut self, _target: &str) -> Option<Attachment> {
        None
    }

    fn diagram(&mut self, _n: usize, _code: &str) -> Result<Attachment, String> {
        Err("no diagrams here".into())
    }
}

/// The structure of a page of XWiki 2.1 text: its headings, the macros it uses and the classes it sets, each in order, and the
/// first cell of every table row.
#[derive(Debug, PartialEq, Eq)]
struct Structure {
    headings: Vec<(usize, String)>,
    macros: Vec<String>,
    classes: Vec<String>,
    rows: Vec<String>,
}

fn structure(page: &str) -> Structure {
    let headings = page
        .lines()
        .filter(|l| l.starts_with('='))
        .map(|l| {
            let level = l.chars().take_while(|c| *c == '=').count();
            (level, l.trim_matches('=').trim().to_string())
        })
        .collect();
    let mut macros = Vec::new();
    for part in page.split("{{").skip(1) {
        let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if !name.is_empty() {
            macros.push(name);
        }
    }
    let lower = page.to_lowercase();
    let classes = lower.split("class=\"").skip(1).filter_map(|p| p.split('"').next()).map(str::to_string).collect();
    let rows = page.lines().filter(|l| l.starts_with('|')).map(|l| l.trim_start_matches('|').trim_start_matches('=').split('|').next().unwrap_or("").to_string()).collect();
    Structure { headings, macros, classes, rows }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn heads(list: &[(usize, &str)]) -> Vec<(usize, String)> {
    list.iter().map(|(l, t)| (*l, t.to_string())).collect()
}

/// The headings of the three paragraph templates below the title (written as XWiki headings: `=` per level).
fn paragraphs() -> Vec<(usize, &'static str)> {
    vec![(1, "Paragraph 1"), (2, "Sub-paragraph"), (2, "Sub-paragraph"), (3, "Sub-sub paragraph"), (1, "Paragraph 2"), (2, "Sub-paragraph"), (2, "Sub-paragraph")]
}

// spec: TPL-055
#[test]
fn tpl_055_each_note_is_written_as_the_page_structure_of_its_office_template() {
    let page = |id: &str, title: &str| {
        let out = write(&made_for_test(id, title), &mut Plain);
        assert!(out.warnings.is_empty(), "{id}: {:?}", out.warnings);
        assert!(!out.text.contains("~(") && !out.text.contains("{{info}}"), "{id}: no callout is left as an ordinary box, no mark is text: {}", out.text);
        structure(&out.text)
    };
    // Einfache Seite: the contents box, then the paragraphs
    let simple = page("xwiki/simple", "Seite");
    assert_eq!(simple, Structure { headings: heads(&paragraphs()), macros: words(&["box", "toc"]), classes: words(&["floatinginfobox"]), rows: vec![] });
    // Artikel: the jumbotron with the title and the lead, the main column, the side column with the contents
    let article = page("xwiki/article", "My new article");
    let mut h = vec![(1, "My new article")];
    h.extend(paragraphs());
    assert_eq!(article, Structure { headings: heads(&h), macros: words(&["box", "toc"]), classes: words(&["jumbotron", "container", "row", "col-xs-12 col-sm-8", "col-xs-12 col-sm-4"]), rows: vec![] });
    // Enzyklopädie: two columns, the box with the title and the table of the infobox, the contents box, the lead in the jumbotron
    let encyclopedia = page("xwiki/encyclopedia", "Quetzal");
    let mut h = vec![(1, "Quetzal")];
    h.extend(paragraphs());
    h.push((1, "References"));
    assert_eq!(
        encyclopedia,
        Structure {
            headings: heads(&h),
            macros: words(&["toc"]),
            classes: words(&["row", "col-xs-12 col-sm-4 col-sm-push-8", "box", "box", "col-xs-12 col-sm-8 col-sm-pull-4", "jumbotron", "container"]),
            rows: words(&["Morphology", "Region", "Price", "Image"]),
        }
    );
    // Besprechungsprotokoll: the summary box, the title and the sections
    let minutes = page("xwiki/minutes", "Team Meeting");
    let h = [(1, "Team Meeting"), (2, "Attendees"), (2, "Agenda"), (3, "Last Meeting Follow-up"), (3, "New Business"), (2, "Notes"), (2, "Action Items"), (2, "Next Meeting Agenda")];
    assert_eq!(minutes, Structure { headings: heads(&h), macros: words(&["box", "toc"]), classes: words(&["box floatinginfobox"]), rows: vec![] });
    // Technische Dokumentation: the table of five rows, the box of the summary
    let techdoc = page("xwiki/techdoc", "Mail relay");
    assert_eq!(
        techdoc,
        Structure { headings: vec![], macros: vec![], classes: words(&["box infomessage"]), rows: words(&["Dokumenttyp", "Service", "Servicekoordinator:in", "Verantwortliches Team (ggf. Triade)", "Status der Dokumentation"]) }
    );
    let out = write(&made_for_test("xwiki/techdoc", "Mail relay"), &mut Plain).text;
    assert!(out.contains("|=Dokumenttyp|Technische Dokumentation\n") && out.contains("|=Status der Dokumentation|Entwurf\n") && out.contains("**Kurzbeschreibung:**"), "{out}");
}
