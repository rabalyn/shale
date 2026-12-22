//! The office's five XWiki templates that the add-on ships (TPL-050 to TPL-054, EXT-127, EXT-153, #1154) without a window: the real manifest and the real files
//! of `crates/shale-addon-xwiki/` beside a shipped helper, the vault's push switch on or off, and what the template engine offers and makes. The page each note is
//! written as (TPL-055) is the writer's and the env suite's.

use crate::addon_templates::{dropped_keys, refresh, Addons};
use crate::extension::package::installer::{BundledInstaller, Kind};
use crate::extension::package::target::Target;
use crate::sinks::settings::{self, SinkSettings};
use crate::templates::{self as tpl, Context, Mode, Shipped, Stamp, Template};
use crate::vault_state::VaultSettings;
use std::path::Path;

const MANIFEST: &str = include_str!("../../crates/shale-addon-xwiki/manifest.toml");

/// The five: id, the name of the menu, the layout, the file.
const SET: [(&str, &str, &str, &str); 5] = [
    ("encyclopedia", "Enzyklopädie", "encyclopedia", include_str!("../../crates/shale-addon-xwiki/templates/encyclopedia.md")),
    ("minutes", "Besprechungsprotokoll", "minutes", include_str!("../../crates/shale-addon-xwiki/templates/minutes.md")),
    ("article", "Artikel", "article", include_str!("../../crates/shale-addon-xwiki/templates/article.md")),
    ("simple", "Einfache Seite", "simple", include_str!("../../crates/shale-addon-xwiki/templates/simple.md")),
    ("techdoc", "Technische Dokumentation", "techdoc", include_str!("../../crates/shale-addon-xwiki/templates/techdoc.md")),
];

struct Rig {
    _dir: test_dir::TestDir,
    installer: BundledInstaller,
}

/// The add-on as it ships: the helper and the manifest in one folder, the template files beside them as in a package.
fn rig(tag: &str) -> Rig {
    crate::addon_templates::invalidate();
    let dir = test_dir::TestDir::new(&format!("xwiki-templates-{tag}"));
    let target = Target::current().expect("a system with packages");
    std::fs::write(dir.join(target.helper_name("xwiki")), b"helper").unwrap();
    std::fs::write(dir.join("shale-source-xwiki.toml"), MANIFEST).unwrap();
    std::fs::create_dir_all(dir.join("templates")).unwrap();
    for (id, _, _, text) in SET {
        std::fs::write(dir.join(Path::new("templates")).join(format!("{id}.md")), text).unwrap();
    }
    let installer = BundledInstaller::new(Kind::MacBundle, dir.to_path_buf(), "0.1.0", target);
    Rig { _dir: dir, installer }
}

fn vault(push: bool) -> VaultSettings {
    let mut v = VaultSettings::default();
    settings::write(&mut v, "xwiki", "push", &SinkSettings { enabled: push, ..SinkSettings::default() });
    v
}

fn enabled() -> Vec<String> {
    vec!["xwiki".to_string()]
}

fn stamp() -> Stamp {
    Stamp { year: 2026, month: 12, day: 3, hour: 9, minute: 5, second: 7 }
}

/// The note that `xwiki/<id>` makes now, titled `title`, with every question answered by its default.
fn made(root: &Path, id: &str, title: &str) -> String {
    let t = tpl::resolve(root, &tpl::shipped(), &format!("xwiki/{id}")).unwrap();
    let ctx = Context { title: title.into(), off_keys: dropped_keys(&format!("xwiki/{id}")), ..Context::new(stamp()) };
    tpl::expand_for_test(&t, Mode::NewNote, &[], &ctx).text
}

/// The value of a front matter key of a note, empty when the key is missing or has no value.
fn property(text: &str, key: &str) -> String {
    crate::markdown::front_matter_values(text).into_iter().find(|(k, _)| k == key).map(|(_, v)| v.join(", ")).unwrap_or_default()
}

/// The lines of the body (after the front matter) that are headings, as `(level, text)`.
fn md_headings(text: &str) -> Vec<(usize, String)> {
    let body = text.splitn(3, "---\n").nth(2).unwrap_or(text);
    body.lines().filter(|l| l.starts_with('#')).map(|l| (l.chars().take_while(|c| *c == '#').count(), l.trim_start_matches('#').trim().to_string())).collect()
}

fn heads(list: &[(usize, &str)]) -> Vec<(usize, String)> {
    list.iter().map(|(l, t)| (*l, t.to_string())).collect()
}

/// The headings of the three paragraph templates below the title.
fn paragraphs() -> Vec<(usize, &'static str)> {
    vec![(1, "Paragraph 1"), (2, "Sub-paragraph"), (2, "Sub-paragraph"), (3, "Sub-sub paragraph"), (1, "Paragraph 2"), (2, "Sub-paragraph"), (2, "Sub-paragraph")]
}

// spec: TPL-050
#[test]
fn tpl_050_the_five_templates_have_the_office_names_the_group_xwiki_and_each_its_layout() {
    let (rig, root) = (rig("names"), test_dir::TestDir::new("xwiki-templates-names-vault"));
    refresh(&rig.installer, &enabled(), &vault(true));
    let offered = Addons.offered();
    assert_eq!(offered.len(), 5, "{offered:?}");
    for (id, name, layout, _) in SET {
        let key = format!("xwiki/{id}");
        let o = offered.iter().find(|o| o.key == key).unwrap_or_else(|| panic!("{key} is not offered"));
        assert_eq!((o.name.as_str(), o.group.as_str()), (name, "XWiki"), "{key}");
        let t = Template::parse(&key, &Addons.text(&key).unwrap()).unwrap();
        assert_eq!(t.kinds, [tpl::Kind::NewNote], "{key}");
        assert!(t.warnings.is_empty(), "{key}: {:?}", t.warnings);
        assert_eq!(property(&made(root.path(), id, "Title"), "xwiki-layout"), layout, "{key}");
    }
    assert!(Addons.problems().is_empty(), "{:?}", Addons.problems());
}

// spec: TPL-051
#[test]
fn tpl_051_each_body_has_the_headings_and_the_callouts_of_its_office_template() {
    let (rig, root) = (rig("bodies"), test_dir::TestDir::new("xwiki-templates-bodies-vault"));
    refresh(&rig.installer, &enabled(), &vault(true));
    let root = root.path();
    let with_title = |rest: Vec<(usize, String)>| -> Vec<(usize, String)> { std::iter::once((1, "Title".to_string())).chain(rest).collect() };
    let simple = made(root, "simple", "Title");
    assert_eq!(md_headings(&simple), with_title(heads(&paragraphs())));
    assert!(!simple.contains("[!"), "no callout");
    let article = made(root, "article", "Title");
    assert_eq!(md_headings(&article), with_title(heads(&paragraphs())));
    assert!(article.contains("> [!lead]\n> ") && !article.contains("[!infobox]"), "{article}");
    let encyclopedia = made(root, "encyclopedia", "Title");
    let mut want = heads(&paragraphs());
    want.push((1, "References".to_string()));
    assert_eq!(md_headings(&encyclopedia), with_title(want));
    assert!(encyclopedia.contains("> [!lead]\n> ") && encyclopedia.contains("> [!infobox]\n"), "{encyclopedia}");
    for key in ["Morphology", "Region", "Price", "Image"] {
        assert!(encyclopedia.contains(&format!("> | {key} |")), "{key}: {encyclopedia}");
    }
    let minutes = made(root, "minutes", "Team Meeting");
    let want: Vec<(usize, String)> =
        [(1, "Team Meeting"), (2, "Attendees"), (2, "Agenda"), (3, "Last Meeting Follow-up"), (3, "New Business"), (2, "Notes"), (2, "Action Items"), (2, "Next Meeting Agenda")].into_iter().map(|(l, t)| (l, t.to_string())).collect();
    assert_eq!(md_headings(&minutes), want);
    assert!(minutes.contains("**2026-12-03** / 09:05 / Place"), "the date and the time of the moment, and the place to fill in: {minutes}");
}

// spec: TPL-052
#[test]
fn tpl_052_the_technical_documentation_has_the_table_as_properties_and_the_summary_as_a_callout() {
    let (rig, root) = (rig("techdoc"), test_dir::TestDir::new("xwiki-templates-techdoc-vault"));
    refresh(&rig.installer, &enabled(), &vault(true));
    let t = made(root.path(), "techdoc", "Mail relay");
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
    let template = Template::parse("xwiki/techdoc", &Addons.text("xwiki/techdoc").unwrap()).unwrap();
    let asked = tpl::prompts(&template, Mode::NewNote);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].label, "Status");
    assert_eq!(asked[0].choices, ["Entwurf", "Review", "Freigegeben", "Archiviert"]);
}

// spec: TPL-053
#[test]
fn tpl_053_the_set_is_offered_only_while_the_add_on_and_its_push_are_on_and_a_copy_is_the_add_ons() {
    let (rig, root) = (rig("offer"), test_dir::TestDir::new("xwiki-templates-offer-vault"));
    let xwiki = |list: &tpl::List| list.entries.iter().filter(|e| e.group == "XWiki").count();
    // the push is on: five, in the menus, as the originals
    refresh(&rig.installer, &enabled(), &vault(true));
    let list = tpl::List::build(root.path(), &tpl::shipped());
    assert_eq!(xwiki(&list), 5);
    assert!(list.entries.iter().filter(|e| e.group == "XWiki").all(|e| e.state == tpl::State::Original));
    // the push is off (or its settings are not there): none, and none to be made from either
    for off in [vault(false), VaultSettings::default()] {
        refresh(&rig.installer, &enabled(), &off);
        let list = tpl::List::build(root.path(), &tpl::shipped());
        assert_eq!(xwiki(&list), 0);
        assert!(tpl::resolve(root.path(), &tpl::shipped(), "xwiki/simple").is_err());
    }
    // the add-on is off: none, and no hint
    refresh(&rig.installer, &[], &vault(true));
    assert_eq!(xwiki(&tpl::List::build(root.path(), &tpl::shipped())), 0);
    // a copy is made in the vault under the add-on's id and shows as the person's copy of the original (TPL-022)
    refresh(&rig.installer, &enabled(), &vault(true));
    let rel = Addons.copy(crate::git::TreeGuard::shared_test(), root.path(), "xwiki/simple").unwrap();
    assert_eq!(rel, tpl::copy_rel("xwiki/simple"));
    let copy = std::fs::read_to_string(root.join(&rel)).unwrap();
    assert!(copy.contains("template-origin: xwiki/simple\n") && copy.contains(&format!("template-base: {}\n", crate::digest::sha256_hex(SET[3].3.as_bytes()))), "{copy}");
    let list = tpl::List::build(root.path(), &tpl::shipped());
    assert!(list.entries.iter().any(|e| e.id == "xwiki/simple" && e.state == (tpl::State::Copy { newer: false })));
}

// spec: TPL-054
#[test]
fn tpl_054_the_hint_is_in_the_list_while_the_push_is_off_leads_to_publishing_and_goes_when_it_is_on() {
    let (rig, root) = (rig("hint"), test_dir::TestDir::new("xwiki-templates-hint-vault"));
    refresh(&rig.installer, &enabled(), &vault(false));
    let list = tpl::List::build(root.path(), &tpl::shipped());
    assert_eq!(list.hints.len(), 1);
    assert_eq!(list.hints[0].text, "XWiki templates: set up XWiki…");
    // a click on the line opens the page of the add-on (SetUpTemplateAddon, EXT-235); the × stores its id
    assert!(matches!(crate::app::templates::pick_action(tpl::Pick::SetUp(list.hints[0].addon.clone()), Path::new("")), crate::app::Action::SetUpTemplateAddon(a) if a == "xwiki"));
    let id = list.hints[0].id.clone();
    match crate::app::templates::pick_action(tpl::Pick::Dismiss(id.clone()), Path::new("")) {
        crate::app::Action::DismissTemplateHint { id: got } => assert_eq!(got, id),
        _ => panic!("the × dismisses the hint"),
    }
    // the push on: the templates are there and the hint is not
    refresh(&rig.installer, &enabled(), &vault(true));
    assert!(tpl::List::build(root.path(), &tpl::shipped()).hints.is_empty());
    // the add-on off: nothing to set up
    refresh(&rig.installer, &[], &vault(false));
    assert!(tpl::List::build(root.path(), &tpl::shipped()).hints.is_empty());
}

// spec: TPL-062, EXT-153, TPL-065
#[test]
fn tpl_062_a_note_made_from_a_template_with_xwiki_and_publish_keys_has_neither_and_the_layout_goes_only_while_the_push_is_off() {
    let _known = crate::sinks::new_note::TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let (rig, root) = (rig("front"), test_dir::TestDir::new("xwiki-templates-front-vault"));
    refresh(&rig.installer, &enabled(), &vault(true));
    // a copy that the person made and gave the keys that publish
    let rel = Addons.copy(crate::git::TreeGuard::shared_test(), root.path(), "xwiki/simple").unwrap();
    let file = root.join(&rel);
    let text = std::fs::read_to_string(&file).unwrap().replacen("xwiki-layout: simple\n", "xwiki-layout: simple\nxwiki: true\npublish: true\n", 1);
    std::fs::write(&file, text).unwrap();
    crate::sinks::new_note::set_known(vec![crate::sinks::new_note::Known { addon: "xwiki".into(), sink: "push".into(), property: "xwiki".into(), home_keys: None }]);
    let note = |off: Vec<String>| {
        let t = tpl::resolve(root.path(), &tpl::shipped(), "xwiki/simple").unwrap();
        tpl::expand_for_test(&t, Mode::NewNote, &[], &Context { title: "T".into(), off_keys: off, ..Context::new(stamp()) }).text
    };
    let on = note(dropped_keys("xwiki/simple"));
    assert_eq!((property(&on, "xwiki"), property(&on, "publish")), (String::new(), String::new()), "{on}");
    assert_eq!(property(&on, "xwiki-layout"), "simple", "the push is on: the page option stays");
    // the push is off: the copy of the person is still there and made, now without the page option
    refresh(&rig.installer, &enabled(), &vault(false));
    assert_eq!(dropped_keys("xwiki/simple"), ["xwiki-layout"]);
    let off = note(dropped_keys("xwiki/simple"));
    assert_eq!(property(&off, "xwiki-layout"), "", "{off}");
    assert!(off.contains("# T"), "the rest of the note stays: {off}");
    crate::sinks::new_note::set_known(vec![]);
}

// spec: TPL-065, TPL-053, EXT-141
#[test]
fn tpl_065_no_add_on_is_named_in_the_code_of_the_module_that_offers_the_templates() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addon_templates/mod.rs")).unwrap().to_lowercase();
    for name in [["xw", "iki"].concat(), ["zam", "mad"].concat(), ["doku", "wiki"].concat()] {
        assert!(!text.contains(&name), "{name}");
    }
}

/// The window on the kit's vault with the add-on shipped (its template files beside the helper) and switched on.
struct Win {
    app: crate::app::ShaleApp,
    hl: crate::ui_test_support::Headless,
    _kit_dir: test_dir::TestDir,
}

impl Win {
    fn new(tag: &str, push: bool) -> Win {
        crate::addon_templates::invalidate();
        let kit = super::kit::Kit::new(tag, "http://127.0.0.1:1", push);
        let shipped = kit.dir.join("shipped").join("templates");
        std::fs::create_dir_all(&shipped).unwrap();
        for (id, _, _, text) in SET {
            std::fs::write(shipped.join(format!("{id}.md")), text).unwrap();
        }
        let mut app = crate::app::ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(kit.vault.clone()), view: None, keys: None }, false);
        app.addons_app = kit.addons;
        app.cfg.enabled_addons = vec!["xwiki".to_string()];
        app.cfg.dismissed_hints.clear();
        let mut w = Win { app, hl: crate::ui_test_support::Headless::new(), _kit_dir: kit.dir };
        w.hl.settle(&mut w.app);
        w.hl.frames(&mut w.app, 3);
        w
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == what)
    }

    fn click_text(&mut self, what: &str) {
        let found = self.hl.text.iter().find(|(t, _)| t == what);
        let p = found.map(|(_, p)| *p + eframe::egui::vec2(6.0, 6.0)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()));
        self.hl.click(&mut self.app, p, eframe::egui::PointerButton::Primary);
    }

    /// The menu "New note from template" of the empty space of the file list, open.
    fn open_menu(&mut self) {
        let r = self.hl.find_label(&mut self.app, crate::panels::EMPTY_LIST_SPACE);
        self.hl.click(&mut self.app, r.center(), eframe::egui::PointerButton::Secondary);
        self.click_text("New note from template");
    }
}

// spec: TPL-054, TPL-065, TPL-026
#[test]
fn tpl_054_the_menu_shows_the_hint_while_the_push_is_off_a_click_opens_the_page_of_the_add_on_and_the_cross_dismisses_it_for_good() {
    let mut w = Win::new("ui-hint", false);
    w.open_menu();
    assert!(w.painted("XWiki templates: set up XWiki…"), "{:?}", w.hl.text);
    assert!(!w.painted("Einfache Seite") && !w.painted("XWiki"), "no template of the add-on while its push is off: {:?}", w.hl.text);
    // a click opens the page of the add-on
    w.click_text("XWiki templates: set up XWiki…");
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(&w.app.modal, Some(crate::app::Modal::Settings { tab: crate::app::SettingsTab::Addon(k), .. }) if k.id() == "xwiki"), "the page of the XWiki add-on is open");
    w.app.modal = None;
    w.hl.frames(&mut w.app, 3);
    // the cross hides it on this computer, and it stays gone when the menu is opened again
    w.open_menu();
    w.click_text("×");
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.app.cfg.dismissed_hints, ["templates.hint.xwiki.XWiki"]);
    w.open_menu();
    assert!(!w.painted("XWiki templates: set up XWiki…"), "{:?}", w.hl.text);
}

// spec: TPL-053, TPL-054, TPL-065
#[test]
fn tpl_053_with_the_push_on_the_menu_has_the_group_and_its_five_and_no_hint() {
    let mut w = Win::new("ui-on", true);
    w.open_menu();
    for want in ["XWiki", "Enzyklopädie", "Besprechungsprotokoll", "Artikel", "Einfache Seite", "Technische Dokumentation"] {
        assert!(w.painted(want), "{want}: {:?}", w.hl.text);
    }
    assert!(!w.painted("XWiki templates: set up XWiki…"));
}

// spec: EXT-131
#[test]
fn ext_131_the_frames_of_a_window_list_the_add_ons_once_while_nothing_changes() {
    let mut w = Win::new("ui-frames", true);
    let before = crate::addon_templates::work();
    w.hl.frames(&mut w.app, 40);
    assert_eq!(crate::addon_templates::work(), before, "no frame listed the add-ons or read a template again");
}
