//! The LaTeX choice of the note export dialog (TEX-016) driven through the whole window, headless,
//! with real pointer events: the engine choice and what it shows and hides, the set and kind
//! pickers, the fields filled from the note's properties, Export without a TeX, the logo
//! warning, the working state with Cancel, the error view with "Save the .tex", and the choices
//! the dialog remembers. A fake LuaLaTeX (a script) stands in for TeX; the export job is the real one.

use super::catalogue_tests::tuda_kinds;
use super::engine::Kind;
use super::settings_ui_tests::{found, good, nothing_found, T};
use crate::app::Modal;
use crate::pdf::export_dialog::{ExportDialog, ExportEngine};
use eframe::egui::{PointerButton, Rect};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

/// The imported set of the tuda kinds in the vault of the window.
fn put_set(t: &T) {
    let kinds: Vec<(&str, &str)> = tuda_kinds().iter().map(|(id, text)| (*id, *text)).collect();
    super::sets_tests::make_set(&t.dir, "tuda", super::sets_tests::META, &kinds);
}

fn dialog(t: &T) -> &ExportDialog {
    match &t.app.modal {
        Some(Modal::Export(d)) => d,
        _ => panic!("the export dialog is not open"),
    }
}

fn dialog_mut(t: &mut T) -> &mut ExportDialog {
    match &mut t.app.modal {
        Some(Modal::Export(d)) => d,
        _ => panic!("the export dialog is not open"),
    }
}

fn rect(t: &T, key: &str) -> Rect {
    dialog(t).rects.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no control {key:?}: {:?}", dialog(t).rects.iter().map(|r| &r.0).collect::<Vec<_>>())).1
}

fn has(t: &T, key: &str) -> bool {
    dialog(t).rects.iter().any(|(k, _)| k == key)
}

/// Make the window tall enough for the dialog, then frames until it holds still: the book it lays out is read (Export is off until then), the TeX
/// can export, and no control moved for several frames. The dialog is centred and sizes itself over a few frames, so a line or the reading order that
/// appears moves every control (by 20 points a frame, for a while): a click at a place taken from the frame before would miss (BOOK-030, BOOK-033).
fn settle(t: &mut T) {
    // the dialog of a book is taller than the window of the tests: its footer, with Export, would be off the screen and a click would miss
    t.hl.set_size(eframe::egui::Vec2::new(1500.0, 2400.0));
    let (mut last, mut still) = (None, 0);
    for _ in 0..400 {
        t.hl.frames(&mut t.app, 1);
        let now = match &t.app.modal {
            Some(Modal::Export(d)) if d.book.as_ref().is_none_or(|b| b.can_export()) && d.tex.as_ref().is_none_or(|x| !d.latex() || x.can_export(d.busy())) => Some(d.rects.clone()),
            _ => None,
        };
        still = if now.is_some() && now == last { still + 1 } else { 0 };
        if still >= 8 {
            return;
        }
        last = now;
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(t: &mut T, key: &str) {
    settle(t);
    // the pointer over the control first: what it shows or hides on a hover moves the controls, and the click goes where the control is then
    let at = rect(t, key).center();
    t.hl.frame(&mut t.app, vec![eframe::egui::Event::PointerMoved(at)]);
    t.hl.frames(&mut t.app, 3);
    let r = rect(t, key);
    t.hl.click(&mut t.app, r.center(), PointerButton::Primary);
    t.hl.frames(&mut t.app, 2);
}

/// A note in the vault, and the dialog opened on it.
fn open_on(t: &mut T, name: &str, text: &str) {
    std::fs::write(t.dir.join(name), text).unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.app.open_export_dialog(Path::new(name));
    t.hl.frames(&mut t.app, 3);
}

/// A folder of notes in the vault, a book (BOOK-013), and its dialog opened.
fn open_on_folder(t: &mut T) {
    for (name, text) in [("Book/index.md", "---\ntitle: The Book\nauthor: Ada\n---\nIntro text\n"), ("Book/One.md", "# One\nSee [[Two]].\n"), ("Book/Part/Two.md", "## Head\nText\n")] {
        let path = t.dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    t.app.vault.as_mut().unwrap().rescan();
    t.app.open_export_folder_dialog(Path::new("Book"));
    t.hl.frames(&mut t.app, 3);
}

/// A board of two lanes and its cards in the vault (BOARD-031), and its dialog opened.
fn open_on_board(t: &mut T) {
    for (name, text) in [
        ("Sprint.md", "---\ntype: board\nauthor: Ada\n---\n# Sprint\n\n## Todo\nquery: status:todo\n\n## Doing\nquery: status:doing\n"),
        ("Alpha.md", "---\nstatus: todo\n---\nalphabody\n"),
        ("Beta.md", "---\nstatus: doing\n---\nbetabody\n"),
    ] {
        std::fs::write(t.dir.join(name), text).unwrap();
    }
    t.app.vault.as_mut().unwrap().rescan();
    t.app.open_export_dialog(Path::new("Sprint.md"));
    t.hl.frames(&mut t.app, 3);
}

/// Frames until `done` holds.
fn until(t: &mut T, what: &str, done: impl Fn(&T) -> bool) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        t.hl.frames(&mut t.app, 1);
        if done(t) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let state = match &t.app.modal {
        Some(Modal::Export(d)) => format!(
            "the export dialog: error {:?}, failure {:?}, working {}, toasts {:?}",
            d.error,
            d.tex.as_ref().and_then(|x| x.failure.as_ref().map(|f| format!("{} {:?}", f.headline, f.problems))),
            d.tex.as_ref().is_some_and(|x| x.working()),
            t.app.toasts
        ),
        Some(_) => "another dialog is open instead of the export dialog".to_string(),
        None => "no dialog".to_string(),
    };
    panic!("timed out waiting for: {what}; {state}");
}

/// Export to a file that is there already (DATA-016, #1387): the first press says so and starts nothing, the second replaces it. Only the tests of the
/// fake LaTeX use it, and they are Unix only.
#[cfg(unix)]
fn export_over(t: &mut T) {
    click(t, "export");
    assert!(matches!(&t.app.modal, Some(Modal::Export(d)) if d.error.as_deref().is_some_and(|e| e.contains("is there already") && e.contains("Press Export again"))), "the first press asks");
    click(t, "export");
}

fn usable() -> super::engine::Detection {
    found(Ok(good(Kind::System, &[])), Err("not installed"), None)
}

// spec: TEX-016
#[test]
fn the_engine_choice_starts_on_the_built_in_export_and_the_template_shows_its_own_choices() {
    let mut t = T::new("dlg-engine", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    assert_eq!(dialog(&t).engine, ExportEngine::Builtin, "the built-in engine stays selected until the person chooses otherwise");
    for want in ["Engine", "Built-in", "LaTeX template", "Paper", "Margins", "Text size", "Table of contents"] {
        assert!(if want == "Paper" { t.shows_label(want) } else { t.shows(want) }, "{want:?} in {:?}", t.painted());
    }
    assert!(!t.shows("Template set") && !has(&t, "set"), "no template choices for the built-in engine");
    click(&mut t, "engine:latex");
    assert_eq!(dialog(&t).engine, ExportEngine::Latex);
    for want in ["Template set", "Kind", "Table of contents", "Save as", "Using the TeX of this computer (LaTeX kernel 2025-11-01)"] {
        assert!(t.shows(want), "{want:?} in {:?}", t.painted());
    }
    // the template decides paper, margins and text size
    for gone in ["Paper", "Orientation", "Margins", "Text size", "Page numbers", "Export plain text"] {
        assert!(!(if gone == "Paper" { t.shows_label(gone) } else { t.shows(gone) }), "{gone:?} is hidden: {:?}", t.painted());
    }
    assert!(has(&t, "set") && has(&t, "kind") && has(&t, "toc") && has(&t, "embeds") && !has(&t, "paper") && !has(&t, "margin") && !has(&t, "font"));
    // and back
    click(&mut t, "engine:builtin");
    assert!(t.shows_label("Paper") && !t.shows("Template set"));
    // a drawing has the built-in export only
    t.app.open_export_dialog(Path::new("How notes connect.excalidraw"));
    t.hl.frames(&mut t.app, 3);
    assert!(dialog(&t).tex.is_none() && !has(&t, "engine:latex") && !t.shows("LaTeX template"));
}

// spec: TEX-016
#[test]
fn the_pickers_offer_the_sets_of_the_vault_and_the_kinds_of_the_set() {
    let mut t = T::new("dlg-pickers", usable());
    put_set(&t);
    // a second set with one kind, and a folder that is no set
    super::sets_tests::make_set(&t.dir, "other", super::sets_tests::META.replace("Test set", "Other set").as_str(), &[("note", "name = \"A note\"\nmapping = \"article\"\nclass = \"my\"\n")]);
    std::fs::create_dir_all(t.dir.join("templates/tex/empty")).unwrap();
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!(tex.sets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["other", "tuda"], "the sets that have kinds, by name");
    // the first set is chosen, with its first kind
    assert_eq!((tex.current_set().unwrap().id.as_str(), tex.kind.as_str()), ("other", "note"));
    click(&mut t, "set");
    click(&mut t, "set:tuda");
    assert_eq!(dialog(&t).tex.as_ref().unwrap().current_set().unwrap().id, "tuda");
    click(&mut t, "kind");
    for k in ["pub", "report", "exercise", "thesis", "phd", "beamer", "letter", "poster", "sciposter", "leaflet", "announcement"] {
        assert!(has(&t, &format!("kind:{k}")), "kind {k} is offered");
    }
    click(&mut t, "kind:beamer");
    assert_eq!(dialog(&t).tex.as_ref().unwrap().kind, "beamer");
    assert!(t.shows("Slides") && t.shows("Subtitle") && t.shows("Institute"), "the fields of the kind: {:?}", t.painted());
    // the fields of another kind replace them
    click(&mut t, "kind");
    click(&mut t, "kind:letter");
    assert!(t.shows("Recipient") && t.shows("Subject") && !t.shows("Institute"), "{:?}", t.painted());
}

// spec: BOOK-013
#[test]
fn a_folder_has_the_engine_choice_and_only_the_kinds_that_can_hold_a_book() {
    let mut t = T::new("dlg-folder", usable());
    put_set(&t);
    open_on_folder(&mut t);
    assert_eq!(dialog(&t).engine, ExportEngine::Builtin, "the built-in engine until the person chooses otherwise");
    assert!(t.shows("Engine") && t.shows("LaTeX template") && t.shows("Each note on a new page") && has(&t, "order"), "{:?}", t.painted());
    click(&mut t, "engine:latex");
    for want in ["Template set", "Kind", "Reading order", "Save as", "A folder is printed as an article or a book"] {
        assert!(t.shows(want), "{want:?} in {:?}", t.painted());
    }
    assert!(has(&t, "notices"), "the switch of a folder's book (SHAPE-113)");
    assert!(!t.shows_label("Paper") && !t.shows("Each note on a new page") && has(&t, "order") && has(&t, "folder-kinds"), "{:?}", t.painted());
    // the kind of the test page, the fields from the top folder note
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!((tex.kind.as_str(), tex.values["title"].as_str(), tex.values["author"].as_str()), ("pub", "The Book", "Ada"));
    for k in ["report", "exercise", "phd", "thesis"] {
        click(&mut t, "kind");
        click(&mut t, &format!("kind:{k}"));
        assert_eq!(dialog(&t).tex.as_ref().unwrap().kind, k, "{k} can hold a folder");
    }
    for k in ["beamer", "letter", "poster", "sciposter", "leaflet", "announcement"] {
        click(&mut t, "kind");
        assert!(has(&t, &format!("kind:{k}")), "{k} is shown, greyed");
        click(&mut t, &format!("kind:{k}"));
        assert_eq!(dialog(&t).tex.as_ref().unwrap().kind, "thesis", "{k} cannot be chosen for a folder");
    }
}

// spec: TEX-051, TEX-016, BOOK-013
#[test]
fn tex_051_the_kinds_of_the_thesis_set_are_in_the_export_dialog_of_a_note_and_of_a_folder_with_the_fields_of_the_title_page() {
    let mut t = T::new("dlg-thesis-set", usable());
    super::thesis_set_tests::import_thesis(&t.dir);
    open_on(&mut t, "Plan.md", "---\nauthor: Ada\nsupervisor: Prof. Babbage\n---\n# Plan\n");
    click(&mut t, "engine:latex");
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!((tex.current_set().unwrap().id.as_str(), tex.kind.as_str()), ("thesis", "thesis-book"), "the only set, with its first kind");
    assert_eq!((tex.values["author"].as_str(), tex.values["supervisor"].as_str()), ("Ada", "Prof. Babbage"), "the fields come from the note's properties");
    for want in ["Template set", "Kind", "Title", "Subtitle", "Author", "Supervisor", "Institution (university, faculty, institute)", "Date (empty: today)"] {
        assert!(t.shows(want), "{want:?} in {:?}", t.painted());
    }
    click(&mut t, "kind");
    assert!(has(&t, "kind:thesis-book") && has(&t, "kind:thesis-report"), "both kinds are offered");
    click(&mut t, "kind:thesis-report");
    assert_eq!(dialog(&t).tex.as_ref().unwrap().kind, "thesis-report");
    // a folder is a book: both kinds can hold it
    open_on_folder(&mut t);
    click(&mut t, "engine:latex");
    for k in ["thesis-report", "thesis-book"] {
        click(&mut t, "kind");
        click(&mut t, &format!("kind:{k}"));
        assert_eq!(dialog(&t).tex.as_ref().unwrap().kind, k, "{k} can hold a folder");
    }
}

// spec: BOARD-031, BOOK-013
#[test]
fn a_board_has_the_engine_choice_and_only_the_kinds_that_can_hold_a_book() {
    let mut t = T::new("dlg-board", usable());
    put_set(&t);
    open_on_board(&mut t);
    assert!(dialog(&t).book.as_ref().is_some_and(|b| b.board), "the dialog of a board");
    assert_eq!(dialog(&t).engine, ExportEngine::Builtin, "the built-in engine until the person chooses otherwise");
    assert!(t.shows("Engine") && t.shows("LaTeX template") && has(&t, "order"), "{:?}", t.painted());
    click(&mut t, "engine:latex");
    for want in ["Template set", "Kind", "Reading order", "A folder is printed as an article or a book"] {
        assert!(t.shows(want), "{want:?} in {:?}", t.painted());
    }
    assert!(has(&t, "folder-kinds"), "{:?}", t.painted());
    assert_eq!(dialog(&t).tex.as_ref().unwrap().values["author"], "Ada", "the fields come from the board note");
    click(&mut t, "kind");
    click(&mut t, "kind:beamer");
    assert_ne!(dialog(&t).tex.as_ref().unwrap().kind, "beamer", "slides cannot hold a book");
}

// spec: BOOK-013, TEX-033
#[test]
fn a_folder_note_that_names_a_kind_a_book_cannot_use_says_so_and_what_is_used_instead() {
    let mut t = T::new("dlg-folder-beamer", usable());
    put_set(&t);
    let top = |t: &mut T, template: &str| {
        let path = t.dir.join("Book/index.md");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("---\nlatex-template: {template}\n---\nIntro\n")).unwrap();
        std::fs::write(t.dir.join("Book/One.md"), "# One\n").unwrap();
        t.app.vault.as_mut().unwrap().rescan();
        t.app.modal = None;
        t.app.open_export_folder_dialog(Path::new("Book"));
        t.hl.frames(&mut t.app, 3);
    };
    top(&mut t, "tuda/beamer");
    let d = dialog(&t);
    assert_eq!(d.engine, ExportEngine::Latex, "the note's own template picks the engine");
    let tex = d.tex.as_ref().unwrap();
    assert_eq!(tex.kind, "pub", "a kind a book cannot use is not taken");
    let warning = tex.template_warning.clone().expect("a warning");
    let using = format!("“{}” of “{}”", tex.current_kind().unwrap().name, tex.current_set().unwrap().meta.name);
    let beamer = tex.current_set().unwrap().kinds.iter().find(|(id, _)| id == "beamer").unwrap().1.name.clone();
    assert_eq!(warning, format!("The note's latex-template asks for “{beamer}”, which takes a single note, not a folder: using {using} instead."));
    assert!(has(&t, "template-warning") && t.shows("takes a single note, not a folder"), "it is shown: {:?}", t.painted());
    // picking a kind by hand takes it away
    click(&mut t, "kind");
    click(&mut t, "kind:report");
    assert!(dialog(&t).tex.as_ref().unwrap().template_warning.is_none() && !has(&t, "template-warning"));
    // a kind a book can use needs no warning
    top(&mut t, "tuda/thesis");
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!(tex.kind, "thesis");
    assert!(tex.template_warning.is_none() && !has(&t, "template-warning"));
}

// spec: BOOK-013, TEX-017
#[test]
fn set_up_from_a_folder_goes_back_to_the_folders_dialog_on_the_latex_engine() {
    let mut t = T::new("dlg-folder-setup", usable());
    open_on_folder(&mut t);
    click(&mut t, "engine:latex");
    click(&mut t, "setup:sets");
    t.hl.frames(&mut t.app, 4);
    assert!(matches!(t.app.modal, Some(Modal::TexSetup)), "the guided setup is open");
    assert_eq!(t.app.tex.setup.ret, super::setup::Return::ExportFolder(std::path::PathBuf::from("Book")));
    t.click("Cancel");
    t.hl.frames(&mut t.app, 6);
    let d = dialog(&t);
    assert!(d.book.as_ref().is_some_and(|b| b.folder == Path::new("Book")) && d.latex(), "the folder's dialog is back, on the LaTeX engine");
}

// spec: TEX-016
#[test]
fn a_vault_without_sets_says_where_to_import_one_and_export_stays_off() {
    let mut t = T::new("dlg-nosets", usable());
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    assert!(t.shows("This vault has no template sets yet: import one in Settings → Add-ons → LaTeX → Template sets."), "{:?}", t.painted());
    assert!(!dialog(&t).tex.as_ref().unwrap().can_export(&t.app.busy));
    click(&mut t, "export");
    assert!(t.app.modal.is_some() && dialog(&t).tex.as_ref().unwrap().job.is_none(), "Export does nothing without a kind");
}

// spec: TEX-016, TEX-013
#[test]
fn the_fields_are_filled_from_the_notes_properties_and_the_notes_name() {
    let mut t = T::new("dlg-fields", usable());
    put_set(&t);
    open_on(&mut t, "261117_Report.md", "---\nauthor: [Ada, Bob]\nsubtitle: A study\nreviewer: Prof. X\n---\n# Report\n");
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    click(&mut t, "kind:thesis");
    let v = &dialog(&t).tex.as_ref().unwrap().values;
    assert_eq!((v["title"].as_str(), v["author"].as_str(), v["subtitle"].as_str(), v["reviewer"].as_str(), v["department"].as_str()), ("Report", "Ada \\and Bob", "A study", "Prof. X", ""), "the note's name without the date is the title");
    assert!(t.shows("Ada \\and Bob") && t.shows("A study"), "{:?}", t.painted());
    assert!(t.shows("Author *") && t.shows("Title *") && !t.shows("Subtitle *"), "the required fields have a star: {:?}", t.painted());
    // an edit stays when the kind changes
    dialog_mut(&mut t).tex.as_mut().unwrap().values.insert("author".into(), "Carol".into());
    click(&mut t, "kind");
    click(&mut t, "kind:pub");
    assert_eq!(dialog(&t).tex.as_ref().unwrap().values["author"], "Carol");
}

// spec: TEX-016
#[test]
fn the_contents_box_is_greyed_for_a_kind_without_contents() {
    let mut t = T::new("dlg-toc", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    // the switch of the makers' line, here as in the built-in dialog (SHAPE-113)
    assert!(has(&t, "notices"));
    click(&mut t, "kind");
    click(&mut t, "kind:pub");
    assert!(dialog(&t).opts.toc);
    click(&mut t, "toc");
    assert!(!dialog(&t).opts.toc, "an article has contents to switch");
    click(&mut t, "toc");
    assert!(dialog(&t).opts.toc);
    for k in ["beamer", "letter", "poster"] {
        click(&mut t, "kind");
        click(&mut t, &format!("kind:{k}"));
        let before = dialog(&t).opts.toc;
        click(&mut t, "toc");
        assert_eq!(dialog(&t).opts.toc, before, "{k}: the box is greyed and a click changes nothing");
    }
}

// spec: TEX-040
#[test]
fn the_box_for_the_page_break_after_the_contents_is_on_and_needs_a_kind_with_contents() {
    let mut t = T::new("dlg-tocbreak", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    click(&mut t, "kind:pub");
    assert!(dialog(&t).opts.toc_break, "on by default");
    click(&mut t, "toc-break");
    assert!(!dialog(&t).opts.toc_break);
    click(&mut t, "toc-break");
    assert!(dialog(&t).opts.toc_break);
    // a kind without contents: greyed, a click changes nothing
    click(&mut t, "kind");
    click(&mut t, "kind:beamer");
    click(&mut t, "toc-break");
    assert!(dialog(&t).opts.toc_break);
}

// spec: TEX-016
#[test]
fn without_a_tex_the_status_says_so_and_export_is_off_while_looking_it_is_off_too() {
    let mut t = T::new("dlg-notex", nothing_found());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    assert!(t.shows("No TeX: install it in Settings → Add-ons → LaTeX"), "{:?}", t.painted());
    assert!(t.shows("no lualatex in PATH"), "and why: {:?}", t.painted());
    click(&mut t, "export");
    assert!(t.app.modal.is_some() && dialog(&t).tex.as_ref().unwrap().job.is_none() && !t.dir.join("exports/Plan.pdf").exists(), "Export is disabled");
    // the built-in export still works
    click(&mut t, "engine:builtin");
    click(&mut t, "export");
    until(&mut t, "the built-in export has saved the PDF", |t| t.app.modal.is_none());
    assert!(t.dir.join("exports/Plan.pdf").is_file());
    // a TeX that is still being looked for
    t.app.tex.detection = None;
    t.app.open_export_dialog(Path::new("Plan.md"));
    t.hl.frames(&mut t.app, 3);
    assert_eq!(dialog(&t).engine, ExportEngine::Builtin, "the built-in export was the last");
}

// spec: TEX-016, TEX-007, TEX-092
#[test]
fn the_logo_warning_is_shown_while_the_set_has_no_logo() {
    let mut t = T::new("dlg-logo", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    assert!(has(&t, "logo-warning") && t.shows("The set's logo is missing") && t.shows("flat grey rectangle") && t.shows("Choose logo…"), "{:?}", t.painted());
    // a logo in the slot: no warning
    std::fs::create_dir_all(t.dir.join("templates/tex/tuda/logo")).unwrap();
    std::fs::write(t.dir.join("templates/tex/tuda/logo/mylogo.pdf"), super::sets::placeholder_logo_pdf()).unwrap();
    t.app.open_export_dialog(Path::new("Plan.md"));
    t.hl.frames(&mut t.app, 3);
    assert!(!has(&t, "logo-warning") && !t.shows("The set's logo is missing"));
}

/// A department logo in the slot of the set `tuda` of the window's vault (TEX-035).
fn put_department_logo(t: &T) {
    let logo = t.dir.join("templates/tex/tuda/logo");
    std::fs::create_dir_all(&logo).unwrap();
    std::fs::write(logo.join("mylogo.pdf"), super::sets::placeholder_logo_pdf()).unwrap();
    std::fs::write(logo.join("department_logo.png"), super::sets_tests::PNG).unwrap();
}

// spec: TEX-047, TEX-050
#[test]
fn tex_047_the_dialog_has_the_boxes_of_the_lists_and_the_bibliography_and_the_citation_style() {
    let mut t = T::new("dlg-thesis", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "---\nbibliography: refs.bib\n---\n# Plan\n");
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    click(&mut t, "kind:pub");
    for key in ["list-of-figures", "list-of-tables", "bibliography", "style"] {
        assert!(has(&t, key), "{key}: {:?}", t.painted());
    }
    assert!(!dialog(&t).opts.thesis.list_of_figures && dialog(&t).opts.thesis.bibliography, "the lists are off and the bibliography on by default");
    click(&mut t, "list-of-figures");
    click(&mut t, "list-of-tables");
    click(&mut t, "bibliography");
    let c = &dialog(&t).opts.thesis;
    assert!(c.list_of_figures && c.list_of_tables && !c.bibliography);
    click(&mut t, "style");
    click(&mut t, "style:ieee");
    assert_eq!(dialog(&t).opts.thesis.style, Some(crate::bibliography::format::Style::Ieee));
    // the lists of the abbreviations and of the glossary have their boxes too, off by default (TEX-050)
    for key in ["list-of-abbreviations", "list-of-glossary"] {
        assert!(has(&t, key), "{key}: {:?}", t.painted());
    }
    assert!(!dialog(&t).opts.thesis.list_of_abbreviations && !dialog(&t).opts.thesis.list_of_glossary);
    click(&mut t, "list-of-abbreviations");
    click(&mut t, "list-of-glossary");
    assert!(dialog(&t).opts.thesis.list_of_abbreviations && dialog(&t).opts.thesis.list_of_glossary);
    // a kind without a table of contents has no lists: the boxes are greyed and a click changes nothing
    click(&mut t, "kind");
    click(&mut t, "kind:letter");
    let before = dialog(&t).opts.thesis.clone();
    click(&mut t, "list-of-figures");
    assert_eq!(dialog(&t).opts.thesis, before);
}

// spec: TEX-047
#[test]
fn tex_047_a_note_without_a_bibliography_has_the_box_greyed() {
    let mut t = T::new("dlg-thesis-nobib", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    click(&mut t, "kind:pub");
    assert!(has(&t, "bibliography"));
    let before = dialog(&t).opts.thesis.bibliography;
    click(&mut t, "bibliography");
    assert_eq!(dialog(&t).opts.thesis.bibliography, before, "no bibliography is named: a click changes nothing");
}

// spec: TEX-016, TEX-035
#[test]
fn the_department_logo_box_is_there_when_the_set_has_one_on_by_default_and_greyed_for_a_kind_without_a_place() {
    let mut t = T::new("dlg-dept", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    // no department logo in the set: no box and no warning about it
    assert!(!has(&t, "department-logo") && !t.shows("Department logo"), "{:?}", t.painted());
    put_department_logo(&t);
    t.app.open_export_dialog(Path::new("Plan.md"));
    t.hl.frames(&mut t.app, 3);
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    click(&mut t, "kind:pub");
    assert!(has(&t, "department-logo") && t.shows("Department logo") && dialog(&t).opts.department_logo, "on by default: {:?}", t.painted());
    click(&mut t, "department-logo");
    assert!(!dialog(&t).opts.department_logo);
    click(&mut t, "department-logo");
    assert!(dialog(&t).opts.department_logo);
    // a kind with no place for it: the box shows off and a click changes nothing
    for k in ["announcement", "exercise"] {
        click(&mut t, "kind");
        click(&mut t, &format!("kind:{k}"));
        assert!(!dialog(&t).tex.as_ref().unwrap().kind_shows_department_logo() && has(&t, "department-logo"), "{k}");
        let before = dialog(&t).opts.department_logo;
        click(&mut t, "department-logo");
        assert_eq!(dialog(&t).opts.department_logo, before, "{k}: the box is greyed and a click changes nothing");
    }
    for k in ["letter", "poster", "beamer", "thesis"] {
        click(&mut t, "kind");
        click(&mut t, &format!("kind:{k}"));
        assert!(dialog(&t).tex.as_ref().unwrap().kind_shows_department_logo(), "{k}");
    }
}

/// A managed TeX Live that misses these packages of the list.
fn managed_missing(missing: &[&str]) -> super::engine::Detection {
    found(Err("no lualatex in PATH"), Ok(good(Kind::Managed, missing)), Some(1))
}

// spec: TEX-052
#[test]
fn a_managed_tex_live_that_misses_packages_says_so_with_an_install_button_and_a_plain_note_can_still_be_exported() {
    let mut t = T::new("dlg-missing-note", managed_missing(&["geometry"]));
    put_set(&t);
    open_on(&mut t, "Plan.md", "---\nauthor: Ada\n---\n# Plan\n");
    click(&mut t, "engine:latex");
    assert!(t.shows("The managed TeX Live misses: geometry") && has(&t, "install-packages") && has(&t, "missing-packages"), "{:?}", t.painted());
    let d = dialog(&t);
    let tex = d.tex.as_ref().unwrap();
    assert!(tex.blocked_by().is_empty() && tex.can_export(d.busy()), "a note does not need geometry: Export is not held back");
    assert!(!has(&t, "blocked"));
    // a TeX of this computer that misses it gets no button: it is not Shale's to install into
    let mut t = T::new("dlg-missing-system", found(Ok(good(Kind::System, &["geometry"])), Err("not installed"), None));
    put_set(&t);
    open_on(&mut t, "Plan.md", "---\nauthor: Ada\n---\n# Plan\n");
    click(&mut t, "engine:latex");
    assert!(!has(&t, "install-packages") && !t.shows("The managed TeX Live misses"), "{:?}", t.painted());
}

// spec: DATA-040, TEX-052
#[test]
fn data_040_no_latex_document_is_made_while_somebody_changes_the_files() {
    let mut t = T::new("dlg-one-state", managed_missing(&[]));
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    let mut d = match t.app.modal.take() {
        Some(Modal::Export(d)) => d,
        _ => panic!("the dialog"),
    };
    t.app.sync.tree_wait = Some(std::time::Duration::from_millis(20));
    let held = t.app.sync.tree.try_hold().expect("the files are free");
    let why = t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap_err();
    assert_eq!(why, crate::one_state::busy_words());
    assert!(d.tex.as_ref().unwrap().job.is_none());
    drop(held);
    // nor while a pull of the sync has not finished (SYNC-200)
    let git = t.app.vault.as_ref().unwrap().root.join(".git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(git.join(crate::git::MERGE_NOTE), "{}").unwrap();
    let why = t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap_err();
    assert_eq!(why, crate::i18n::tr("pull-pending"));
    assert!(d.tex.as_ref().unwrap().job.is_none());
}

// spec: TEX-052
#[test]
fn a_board_export_waits_for_a_package_the_managed_tex_live_lacks_and_starts_no_compile() {
    let mut t = T::new("dlg-missing-board", managed_missing(&["geometry"]));
    put_set(&t);
    open_on_board(&mut t);
    click(&mut t, "engine:latex");
    assert!(t.shows("The managed TeX Live misses: geometry") && has(&t, "install-packages"), "{:?}", t.painted());
    assert!(t.shows("This document needs geometry") && has(&t, "blocked"), "{:?}", t.painted());
    let d = dialog(&t);
    assert_eq!(d.tex.as_ref().unwrap().blocked_by(), ["geometry"]);
    assert!(!d.tex.as_ref().unwrap().can_export(d.busy()), "Export is off while the board's package is missing");
    // a click on Export (and the call behind it) starts nothing
    click(&mut t, "export");
    assert!(dialog(&t).tex.as_ref().unwrap().job.is_none() && !dialog(&t).busy().is_running(&super::dialog::TEX_EXPORT));
    let mut d = match t.app.modal.take() {
        Some(Modal::Export(d)) => d,
        _ => panic!("the dialog"),
    };
    let why = t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap_err();
    assert!(why.contains("misses the package geometry") && why.contains("press Install"), "{why}");
    assert!(d.tex.as_ref().unwrap().job.is_none());
    // another package that is missing is no reason to wait for a board
    let mut t = T::new("dlg-missing-board-other", managed_missing(&["ulem"]));
    put_set(&t);
    open_on_board(&mut t);
    click(&mut t, "engine:latex");
    assert!(t.shows("The managed TeX Live misses: ulem"));
    let d = dialog(&t);
    assert!(d.tex.as_ref().unwrap().can_export(d.busy()));
}

/// The book of the owner's thesis sample: the book note `<name>/<name>.md`, named like its folder, with the title page
/// fields of the tuda thesis (the reviewers too, unless `reviewer` is false) and two chapters (BOOK-030, BOOK-031).
fn put_thesis_book(t: &mut T, name: &str, reviewer: bool) {
    let note = format!(
        "---\nlatex-template: tuda/thesis\ntitle: Die schiefe Ebene\nsubtitle: Ein Versuch\nauthor: Ada Example\n{}department: phys\norder: [01 Einleitung, 02 Versuch]\n---\n",
        if reviewer { "reviewer: Prof. Babbage\n" } else { "" }
    );
    for (file, text) in [(format!("{name}.md"), note.as_str()), ("01 Einleitung.md".to_string(), "# Einleitung\n\nAlpha body text\n"), ("02 Versuch.md".to_string(), "# Versuch\n\nBeta body text\n")] {
        std::fs::create_dir_all(t.dir.join(name)).unwrap();
        std::fs::write(t.dir.join(name).join(file), text).unwrap();
    }
    t.app.vault.as_mut().unwrap().rescan();
}

/// The dialog opened on the note `<name>/<file>`.
fn open_in(t: &mut T, name: &str, file: &str) {
    t.app.open_export_dialog(&Path::new(name).join(file));
    t.hl.frames(&mut t.app, 3);
}

// spec: BOOK-030, BOOK-013
#[test]
fn book_030_the_dialog_of_a_note_that_makes_its_folder_a_book_exports_the_book_and_has_a_box_for_only_the_note() {
    let mut t = T::new("dlg-booknote", usable());
    put_set(&t);
    put_thesis_book(&mut t, "Schiefe Ebene", true);
    open_in(&mut t, "Schiefe Ebene", "Schiefe Ebene.md");
    let d = dialog(&t);
    // the folder's dialog: the book, its reading order, the template the note names
    assert!(d.book.as_ref().is_some_and(|b| b.plan.is_ok()) && d.rel == Path::new("Schiefe Ebene"), "the book of the folder");
    assert_eq!((d.engine, d.tex.as_ref().unwrap().kind.as_str()), (ExportEngine::Latex, "thesis"));
    let nb = d.note_book.clone().expect("the dialog knows the note makes a book");
    assert!(!nb.only_note);
    assert_eq!(nb.says(), "This note makes its folder a book: the export is the book “Die schiefe Ebene” with 2 chapters, in the reading order below. Tick the box to export only this note.");
    assert!(has(&t, "note-book") && has(&t, "only-note") && has(&t, "order") && has(&t, "folder-kinds"), "{:?}", dialog(&t).rects.iter().map(|r| &r.0).collect::<Vec<_>>());
    // "Only this note": the note's own dialog, on the same engine, with the box to go back
    click(&mut t, "only-note");
    let d = dialog(&t);
    assert!(d.book.is_none() && d.rel == Path::new("Schiefe Ebene").join("Schiefe Ebene.md"), "the single note");
    assert_eq!((d.engine, d.tex.as_ref().unwrap().kind.as_str(), d.note_book.as_ref().map(|n| n.only_note)), (ExportEngine::Latex, "thesis", Some(true)));
    assert!(d.note_book.as_ref().unwrap().says().starts_with("This note is the note of the book “Die schiefe Ebene”, which has 2 chapters. Only this note is exported"));
    assert!(has(&t, "only-note") && !has(&t, "order") && !has(&t, "folder-kinds"));
    click(&mut t, "only-note");
    let d = dialog(&t);
    assert!(d.book.is_some() && d.note_book.as_ref().is_some_and(|n| !n.only_note), "back to the book");
    // a chapter of the book and a note of the top folder have no such box
    open_in(&mut t, "Schiefe Ebene", "01 Einleitung.md");
    assert!(dialog(&t).note_book.is_none() && dialog(&t).book.is_none() && !has(&t, "only-note"));
    open_on(&mut t, "Plan.md", "---\nlatex-template: tuda/pub\n---\n# Plan\n");
    assert!(dialog(&t).note_book.is_none() && dialog(&t).book.is_none() && !has(&t, "only-note"), "a note of the vault's top folder is no book note");
}

// spec: BOOK-031, TEX-018
#[test]
fn book_031_a_chapter_on_its_own_starts_with_the_template_and_the_title_page_of_its_book_and_its_own_properties_win() {
    let mut t = T::new("dlg-chapter", usable());
    put_set(&t);
    put_thesis_book(&mut t, "Schiefe Ebene", true);
    open_in(&mut t, "Schiefe Ebene", "01 Einleitung.md");
    assert!(t.shows("from the book “Die schiefe Ebene”"), "{:?}", t.painted());
    let d = dialog(&t);
    assert_eq!(d.engine, ExportEngine::Latex, "the book's template makes it a LaTeX export");
    let tex = d.tex.as_ref().unwrap();
    assert_eq!((tex.current_set().unwrap().id.as_str(), tex.kind.as_str(), tex.template_warning.as_deref()), ("tuda", "thesis", None));
    for (key, want) in [("title", "Die schiefe Ebene"), ("subtitle", "Ein Versuch"), ("author", "Ada Example"), ("reviewer", "Prof. Babbage"), ("department", "phys")] {
        assert_eq!(tex.values[key], want, "{key}");
        assert_eq!(tex.inherited_from(key), Some("Die schiefe Ebene"), "{key} says where it came from");
        assert!(has(&t, &format!("from-book:{key}")), "{key}: the dialog shows it");
    }
    // a field the book does not give is empty and says nothing
    assert_eq!(tex.values["institute"], "");
    assert_eq!(tex.inherited_from("institute"), None);
    // the chapter's own properties win; the rest still comes from the book
    std::fs::write(t.dir.join("Schiefe Ebene/01 Einleitung.md"), "---\ntitle: Nur die Einleitung\nauthor: Bob Own\n---\n# Einleitung\n\nAlpha body text\n").unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    open_in(&mut t, "Schiefe Ebene", "01 Einleitung.md");
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!((tex.values["title"].as_str(), tex.values["author"].as_str(), tex.values["reviewer"].as_str()), ("Nur die Einleitung", "Bob Own", "Prof. Babbage"));
    assert_eq!((tex.inherited_from("title"), tex.inherited_from("author"), tex.inherited_from("reviewer")), (None, None, Some("Die schiefe Ebene")));
    // a value the person types is theirs: it no longer says it comes from the book
    dialog_mut(&mut t).tex.as_mut().unwrap().values.insert("reviewer".into(), "Prof. Turing".into());
    assert_eq!(dialog(&t).tex.as_ref().unwrap().inherited_from("reviewer"), None);
    // the template of the chapter's own property wins over the book's
    std::fs::write(t.dir.join("Schiefe Ebene/02 Versuch.md"), "---\nlatex-template: tuda/report\n---\n# Versuch\n").unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    open_in(&mut t, "Schiefe Ebene", "02 Versuch.md");
    assert_eq!(dialog(&t).tex.as_ref().unwrap().kind, "report");
}

// spec: BOOK-031
#[test]
fn book_031_the_kind_list_of_a_chapter_marks_its_kinds_with_the_fields_of_its_book() {
    let mut t = T::new("dlg-chapter-marks", usable());
    put_set(&t);
    put_thesis_book(&mut t, "Schiefe Ebene", true);
    open_in(&mut t, "Schiefe Ebene", "01 Einleitung.md");
    let tex = dialog(&t).tex.as_ref().unwrap();
    let kind = tex.current_kind().unwrap();
    // the book note names tuda/thesis and gives title, author, reviewer and department: the chapter is made for it and misses nothing
    assert_eq!(tex.fit_of("thesis", kind), Some(super::fit::Fit::MadeFor));
    let pub_kind = &tex.current_set().unwrap().kinds.iter().find(|(id, _)| id == "pub").unwrap().1;
    assert_eq!(tex.fit_of("pub", pub_kind), Some(super::fit::Fit::MadeForOther("tuda/thesis".into())), "title and author come from the book, so nothing is missing");
}

// spec: BOOK-030, TEX-017
#[test]
fn book_030_set_up_from_the_dialog_of_a_book_note_goes_back_to_it_with_its_box() {
    let mut t = T::new("dlg-booknote-setup", usable());
    put_thesis_book(&mut t, "Schiefe Ebene", true);
    open_in(&mut t, "Schiefe Ebene", "Schiefe Ebene.md");
    click(&mut t, "setup:sets");
    t.hl.frames(&mut t.app, 4);
    assert!(matches!(t.app.modal, Some(Modal::TexSetup)), "the guided setup is open");
    assert_eq!(t.app.tex.setup.ret, super::setup::Return::Export(Path::new("Schiefe Ebene").join("Schiefe Ebene.md")));
    t.click("Cancel");
    t.hl.frames(&mut t.app, 6);
    let d = dialog(&t);
    assert!(d.book.is_some() && d.latex() && d.note_book.as_ref().is_some_and(|n| !n.only_note), "the book note's dialog is back, on the LaTeX engine");
    assert!(has(&t, "only-note"));
}

// spec: TEX-114, BOOK-030, BOOK-031
#[test]
fn tex_114_a_book_and_a_chapter_without_the_reviewers_stop_in_the_dialog_in_words_and_start_no_tex() {
    let mut t = T::new("dlg-required-book", usable());
    put_set(&t);
    put_thesis_book(&mut t, "Ohne Gutachter", false);
    for file in ["Ohne Gutachter.md", "01 Einleitung.md"] {
        open_in(&mut t, "Ohne Gutachter", file);
        assert!(dialog(&t).tex.as_ref().unwrap().values["reviewer"].is_empty(), "{file}: nobody gave the reviewers");
        assert!(t.shows("Reviewers (separated by \\and) *"), "the box is marked as required: {:?}", t.painted());
        click(&mut t, "export");
        let e = dialog(&t).error.clone().unwrap_or_else(|| panic!("{file}: the dialog says why it did not start"));
        assert!(e.starts_with("“Reviewers (separated by") && e.contains("is empty") && e.contains("`reviewer:`"), "{file}: {e}");
        assert!(dialog(&t).tex.as_ref().unwrap().job.is_none() && !dialog(&t).busy().is_running(&super::dialog::TEX_EXPORT) && !dialog(&t).book.as_ref().is_some_and(|b| b.working()), "{file}: no job");
        assert!(!t.dir.join("exports").join("Ohne Gutachter.pdf").exists());
    }
}

/// A LuaLaTeX that keeps the document it was given and makes a PDF.
#[cfg(unix)]
fn recording_tex(tag: &str) -> (crate::pdf::tex::compile_tests::fake::Fake, PathBuf) {
    use crate::pdf::tex::compile_tests::fake::{script, Fake};
    let f = Fake::new(tag);
    let keep = f.state();
    script(&f.dir.join("bin"), "lualatex", &format!("cp main.tex '{0}/main.tex'; ls > '{0}/ls'; echo ok > main.log; echo '%PDF-1.5 fake' > main.pdf", keep.display()));
    (f, keep)
}

#[cfg(unix)]
mod fake {
    use super::*;

    // spec: TEX-052
    #[test]
    fn install_runs_tlmgr_install_of_the_missing_packages_in_a_job_looks_again_and_then_the_board_exports() {
        use crate::pdf::tex::compile_tests::fake::script;
        let mut t = T::new("dlg-install-board", managed_missing(&["geometry"]));
        put_set(&t);
        let state = t.dir.join("state");
        std::fs::create_dir_all(&state).unwrap();
        // a managed TeX Live that lacks geometry until tlmgr is asked to install something; its lualatex tells its kernel and compiles
        let bin = super::super::engine::managed_root(&t.data()).join("bin").join("x86_64-linux");
        let s = state.display();
        script(&bin, "lualatex", &format!("case \"$*\" in *SHALE-KERNEL*) echo 'SHALE-KERNEL 2025-11-01'; exit 0 ;; esac\ncp main.tex '{s}/main.tex'; echo ok > main.log; echo '%PDF-1.5 fake' > main.pdf"));
        script(&bin, "biber", "echo 'biber version: 2.21'");
        script(&bin, "kpsewhich", &format!("for a; do [ \"$a\" = geometry.sty ] && [ ! -f '{s}/installed' ] || echo /texmf/$a; done"));
        script(&bin, "tlmgr", &format!("echo \"$@\" >> '{s}/calls'\nsleep 1\ntouch '{s}/installed'"));
        let (repo, _) = super::super::install_tests::fake::serve(vec![]);
        t.app.cfg.tex.repository = repo.clone();
        t.app.tex.detection = None;
        open_on_board(&mut t);
        click(&mut t, "engine:latex");
        until(&mut t, "the managed TeX Live is looked at", |t| dialog(t).tex.as_ref().unwrap().missing == ["geometry".to_string()]);
        assert!(t.shows("The managed TeX Live misses: geometry") && !state.join("main.tex").exists());
        click(&mut t, "install-packages");
        // it runs as a job of the window, with its progress shown in the dialog
        assert!(t.app.tex.task.as_ref().is_some_and(|k| k.kind == super::super::settings_ui::TaskKind::Packages), "a job of Settings → Add-ons → LaTeX");
        assert!(dialog(&t).tex.as_ref().unwrap().installing.is_some() && has(&t, "installing") && !has(&t, "install-packages"), "{:?}", t.painted());
        assert!(!dialog(&t).tex.as_ref().unwrap().can_export(dialog(&t).busy()), "no export while it installs");
        until(&mut t, "the packages are installed and TeX was looked at again", |t| t.app.tex.task.is_none() && t.app.tex.detection.is_some() && dialog(t).tex.as_ref().unwrap().installing.is_none());
        let calls = std::fs::read_to_string(state.join("calls")).unwrap();
        assert_eq!(calls.trim(), format!("--repository {repo} install geometry"), "exactly the missing package");
        assert!(dialog(&t).tex.as_ref().unwrap().missing.is_empty() && !t.shows("The managed TeX Live misses") && !has(&t, "install-packages"), "the line is gone: {:?}", t.painted());
        assert!(dialog(&t).tex.as_ref().unwrap().install_error.is_none());
        // now the board compiles
        click(&mut t, "kind");
        click(&mut t, "kind:report");
        click(&mut t, "export");
        until(&mut t, "the export is done", |t| t.app.modal.is_none());
        assert!(std::fs::read_to_string(state.join("main.tex")).unwrap().contains("\\usepackage[pass]{geometry}"));
    }

    // spec: TEX-052
    #[test]
    fn a_failed_install_of_the_packages_says_why_and_keeps_the_button() {
        let mut t = T::new("dlg-install-fails", managed_missing(&["geometry"]));
        put_set(&t);
        open_on_board(&mut t);
        click(&mut t, "engine:latex");
        // the data folder has no TeX Live to install into
        click(&mut t, "install-packages");
        until(&mut t, "the job ended", |t| t.app.tex.task.is_none());
        t.hl.frames(&mut t.app, 3);
        let e = dialog(&t).tex.as_ref().unwrap().install_error.clone().expect("the reason");
        assert!(e.starts_with("The install of the packages failed:") && e.contains("no TeX Live programs"), "{e}");
        assert!(t.shows("no TeX Live programs"), "{:?}", t.painted());
    }

    // spec: TEX-052
    #[test]
    fn a_compile_that_fails_for_a_package_of_the_list_points_to_the_install_button() {
        let mut t = T::new("dlg-pointer", usable());
        put_set(&t);
        let f = crate::pdf::tex::compile_tests::fake::Fake::new("pointer");
        f.lualatex();
        f.put("log.last", "! LaTeX Error: File `geometry.sty' not found.\n! LaTeX Error: File `nosuch.sty' not found.\n");
        f.put("exit", "1");
        // the managed TeX Live that was looked at before the package was on the list: it does not know it misses it
        let mut engine = f.engine();
        engine.kind = Kind::Managed;
        t.app.tex.detection = Some(found(Err("no lualatex in PATH"), Ok(engine), None));
        open_on(&mut t, "Plan.md", "---\nauthor: Ada\n---\n# Plan\n");
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:pub");
        assert!(!has(&t, "install-packages"));
        click(&mut t, "export");
        until(&mut t, "the export failed", |t| dialog(t).tex.as_ref().unwrap().failure.is_some());
        t.hl.frames(&mut t.app, 3);
        let tex = dialog(&t).tex.as_ref().unwrap();
        assert_eq!(tex.failure.as_ref().unwrap().missing.as_ref(), ["geometry".to_string()], "only the package of Shale's list, not the unknown file");
        assert_eq!(tex.wanted_packages(), ["geometry".to_string()]);
        assert!(t.shows("geometry of Shale's package list is not in the managed TeX Live: press Install above.") && has(&t, "install-packages") && t.shows("The managed TeX Live misses: geometry"), "{:?}", t.painted());
        // with the TeX of this computer there is nothing to install into: no pointer, no button
        let mut t = T::new("dlg-pointer-system", usable());
        put_set(&t);
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        open_on(&mut t, "Plan.md", "---\nauthor: Ada\n---\n# Plan\n");
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:pub");
        click(&mut t, "export");
        until(&mut t, "the export failed", |t| dialog(t).tex.as_ref().unwrap().failure.is_some());
        assert!(!has(&t, "install-packages") && !t.shows("press Install above"), "{:?}", t.painted());
    }

    // spec: TEX-016, TEX-004, TEX-008
    #[test]
    fn export_writes_the_note_as_the_kind_compiles_it_as_a_job_and_saves_the_pdf_where_the_path_says() {
        let mut t = T::new("dlg-run", usable());
        put_set(&t);
        let (f, keep) = recording_tex("run");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        open_on(&mut t, "Report.md", "---\nauthor: Ada\n---\n# Report\n## Intro\nText & more\n");
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:pub");
        click(&mut t, "export");
        until(&mut t, "the export is done", |t| t.app.modal.is_none());
        let pdf = std::fs::read(t.dir.join("exports/Report.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.5 fake"), "the PDF LuaLaTeX made is the file");
        let tex = std::fs::read_to_string(keep.join("main.tex")).unwrap();
        assert!(tex.contains("\\documentclass[english]{tudapub}") && tex.contains("\\author{Ada}") && tex.contains("\\section{Intro}") && tex.contains("Text \\& more"), "{tex}");
        assert!(t.app.toasts.iter().any(|(m, _)| m.starts_with("Exported through LaTeX") && m.contains("placeholder")), "the missing logo is said: {:?}", t.app.toasts);
        assert!(t.app.toasts.iter().any(|(m, _)| m.starts_with("Exported to") && m.contains("Report.pdf")), "{:?}", t.app.toasts);
        // the choices are remembered for the vault, and the dialog starts on them
        let last = &t.app.vdata.state.latex_export;
        assert_eq!((last.latex, last.set.as_str(), last.kind.as_str()), (true, "tuda", "pub"));
        t.app.open_export_dialog(Path::new("Report.md"));
        t.hl.frames(&mut t.app, 3);
        assert_eq!((dialog(&t).engine, dialog(&t).tex.as_ref().unwrap().kind.as_str()), (ExportEngine::Latex, "pub"));
        // the built-in export is remembered too
        click(&mut t, "engine:builtin");
        export_over(&mut t);
        assert!(!t.app.vdata.state.latex_export.latex && t.app.vdata.state.latex_export.kind == "pub");
        t.app.open_export_dialog(Path::new("Report.md"));
        t.hl.frames(&mut t.app, 3);
        assert_eq!(dialog(&t).engine, ExportEngine::Builtin);
    }

    // spec: TEX-107, TEX-094
    #[test]
    fn tex_107_an_export_of_a_one_page_kind_that_draws_text_below_the_page_says_the_note_is_too_long() {
        use crate::pdf::tex::compile_tests::fake::{script, Fake};
        for (tag, text_y, said) in [("below", -3000.0, true), ("on", 50.0, false)] {
            let mut t = T::new(&format!("dlg-over-{tag}"), usable());
            put_set(&t);
            let f = Fake::new(&format!("over-{tag}"));
            let pdf = f.state().join("made.pdf");
            std::fs::write(&pdf, crate::pdf::tex::overflow_tests::pdf_with_text(&[("The end of the note", 20.0, text_y)])).unwrap();
            script(&f.dir.join("bin"), "lualatex", &format!("echo ok > main.log; cp '{}' main.pdf", pdf.display()));
            t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
            open_on(&mut t, "Poster.md", "---\nauthor: Ada\n---\n# Poster\n## Intro\nText\n");
            click(&mut t, "engine:latex");
            click(&mut t, "kind");
            click(&mut t, "kind:sciposter");
            click(&mut t, "export");
            until(&mut t, "the export is done", |t| t.app.modal.is_none());
            let toast = t.app.toasts.iter().map(|(m, _)| m.clone()).find(|m| m.starts_with("Exported through LaTeX")).unwrap_or_else(|| panic!("{:?}", t.app.toasts));
            assert_eq!(toast.contains("too long for this kind"), said, "{tag}: {toast}");
        }
    }

    // spec: TEX-016, TEX-035
    #[test]
    fn export_writes_the_department_logo_lines_only_while_the_box_is_on_and_the_slot_is_filled() {
        let mut t = T::new("dlg-dept-run", usable());
        put_set(&t);
        let (f, keep) = recording_tex("dept-run");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        let export = |t: &mut T, name: &str, department_logo: bool| {
            open_on(t, name, "---\nauthor: Ada\n---\n# Report\n");
            click(t, "engine:latex");
            click(t, "kind");
            click(t, "kind:pub");
            if has(t, "department-logo") && dialog(t).opts.department_logo != department_logo {
                click(t, "department-logo");
            }
            click(t, "export");
            until(t, "the export is done", |t| t.app.modal.is_none());
            std::fs::read_to_string(keep.join("main.tex")).unwrap()
        };
        // an empty slot: nothing, and no box
        assert!(!export(&mut t, "A.md", true).contains("department_logo"));
        put_department_logo(&t);
        let on = export(&mut t, "B.md", true);
        assert!(on.contains("\\addTitleBoxLogo*{\\includegraphics[height=\\c_ptxcd_logoheight_dim]{department_logo}}"), "{on}");
        assert!(!export(&mut t, "C.md", false).contains("department_logo"), "the box is off");
    }

    // spec: BOOK-030, BOOK-013, BOOK-014
    #[test]
    fn book_030_the_book_note_exports_all_its_chapters_and_only_this_note_exports_the_title_page_alone() {
        let mut t = T::new("dlg-booknote-run", usable());
        put_set(&t);
        let (f, keep) = recording_tex("booknote-run");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        put_thesis_book(&mut t, "Schiefe Ebene", true);
        open_in(&mut t, "Schiefe Ebene", "Schiefe Ebene.md");
        click(&mut t, "export");
        until(&mut t, "the book is exported", |t| t.app.modal.is_none());
        assert!(std::fs::read(t.dir.join("exports").join("Schiefe Ebene.pdf")).unwrap().starts_with(b"%PDF-1.5 fake"));
        let tex = std::fs::read_to_string(keep.join("main.tex")).unwrap();
        for want in ["{tudapub}", "\\title{Die schiefe Ebene}", "\\reviewer{Prof. Babbage}", "Alpha body text", "Beta body text"] {
            assert!(tex.contains(want), "the book has {want:?}:\n{tex}");
        }
        assert_eq!(tex.matches("\\chapter{").count(), 2, "a chapter for each note:\n{tex}");
        assert!(tex.find("Alpha body text").unwrap() < tex.find("Beta body text").unwrap(), "in the order of the note");
        // "Only this note": the note's own export, whose body is empty
        std::fs::remove_file(keep.join("main.tex")).unwrap();
        open_in(&mut t, "Schiefe Ebene", "Schiefe Ebene.md");
        click(&mut t, "only-note");
        export_over(&mut t);
        until(&mut t, "the note is exported", |t| t.app.modal.is_none());
        let alone = std::fs::read_to_string(keep.join("main.tex")).unwrap();
        assert!(alone.contains("\\title{Die schiefe Ebene}") && alone.contains("\\reviewer{Prof. Babbage}"), "the title page:\n{alone}");
        assert!(!alone.contains("Alpha body text") && !alone.contains("Beta body text") && !alone.contains("\\chapter{"), "no chapter of the book:\n{alone}");
    }

    // spec: BOOK-031
    #[test]
    fn book_031_a_chapter_exported_on_its_own_has_the_title_page_of_its_book_and_the_chapter_alone() {
        let mut t = T::new("dlg-chapter-run", usable());
        put_set(&t);
        let (f, keep) = recording_tex("chapter-run");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        put_thesis_book(&mut t, "Schiefe Ebene", true);
        open_in(&mut t, "Schiefe Ebene", "01 Einleitung.md");
        click(&mut t, "export");
        until(&mut t, "the chapter is exported", |t| t.app.modal.is_none());
        let tex = std::fs::read_to_string(keep.join("main.tex")).unwrap();
        for want in ["{tudapub}", "\\title{Die schiefe Ebene}", "\\subtitle{Ein Versuch}", "\\author{Ada Example}", "\\reviewer{Prof. Babbage}", "\\department{phys}", "Alpha body text"] {
            assert!(tex.contains(want), "{want:?} in\n{tex}");
        }
        assert!(!tex.contains("Beta body text"), "the chapter alone:\n{tex}");
    }

    // spec: BOOK-013, BOOK-014, BOOK-016
    #[test]
    fn a_folder_is_written_as_one_book_compiled_as_a_job_and_saved_and_its_engine_is_remembered() {
        let mut t = T::new("dlg-folder-run", usable());
        put_set(&t);
        let (f, keep) = recording_tex("folder-run");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        open_on_folder(&mut t);
        // an edit in the editor that is not saved yet is in the book
        t.app.open(Path::new("Book/One.md"), false);
        t.hl.frames(&mut t.app, 2);
        let doc = t.app.notes.get_mut(Path::new("Book/One.md")).unwrap();
        doc.text.push_str("\nUnsaved line\n");
        doc.dirty = true;
        t.app.open_export_folder_dialog(Path::new("Book"));
        t.hl.frames(&mut t.app, 3);
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:report");
        click(&mut t, "export");
        until(&mut t, "the export is done", |t| t.app.modal.is_none());
        let pdf = std::fs::read(t.dir.join("exports/Book.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.5 fake"), "the PDF LuaLaTeX made is the file");
        let tex = std::fs::read_to_string(keep.join("main.tex")).unwrap();
        for want in [
            "{tudapub}",
            "\\title{The Book}",
            "\\author{Ada}",
            "Intro text",
            "\\section{One}\\shaleanchor{shale-2}",
            "See \\hyperlink{shale-4}{\\textcolor[RGB]{26,95,180}{Two}}",
            "Unsaved line",
            "\\section{Part}\\shaleanchor{shale-3}",
            "\\subsection{Two}\\shaleanchor{shale-4}",
            "\\subsubsection{Head}",
        ] {
            assert!(tex.contains(want), "{want:?} in\n{tex}");
        }
        assert!(t.app.toasts.iter().any(|(m, _)| m.starts_with("Exported to") && m.contains("Book.pdf")), "{:?}", t.app.toasts);
        let last = &t.app.vdata.state.latex_export;
        assert_eq!((last.latex, last.kind.as_str()), (true, "report"));
        // the next dialog of a folder starts on it; the built-in export of a folder is remembered too
        open_on_folder(&mut t);
        assert_eq!((dialog(&t).engine, dialog(&t).tex.as_ref().unwrap().kind.as_str()), (ExportEngine::Latex, "report"));
        click(&mut t, "engine:builtin");
        export_over(&mut t);
        until(&mut t, "the built-in book is done", |t| t.app.modal.is_none());
        assert!(!t.app.vdata.state.latex_export.latex);
        open_on_folder(&mut t);
        assert_eq!(dialog(&t).engine, ExportEngine::Builtin);
    }

    // spec: BOARD-031
    #[test]
    fn a_board_is_written_as_the_board_and_its_cards_book_compiled_as_a_job_and_saved() {
        let mut t = T::new("dlg-board-run", usable());
        put_set(&t);
        let (f, keep) = recording_tex("board-run");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        open_on_board(&mut t);
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:report");
        click(&mut t, "export");
        until(&mut t, "the export is done", |t| t.app.modal.is_none());
        let pdf = std::fs::read(t.dir.join("exports/Sprint.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.5 fake"), "the PDF LuaLaTeX made is the file");
        let tex = std::fs::read_to_string(keep.join("main.tex")).unwrap();
        for want in ["\\shaleLandscape", "\\shalePortrait", "{\\bfseries Todo}", "\\hyperlink{shale-2}{Alpha}", "alphabody", "betabody", "\\author{Ada}"] {
            assert!(tex.contains(want), "{want:?} in\n{tex}");
        }
        assert!(tex.find("\n\\shaleLandscape\n").unwrap() < tex.find("alphabody").unwrap());
        let last = &t.app.vdata.state.latex_export;
        assert_eq!((last.latex, last.kind.as_str()), (true, "report"));
        // the next dialog of a board starts on it
        open_on_board(&mut t);
        assert_eq!((dialog(&t).engine, dialog(&t).tex.as_ref().unwrap().kind.as_str()), (ExportEngine::Latex, "report"));
    }

    // spec: TEX-016, TEX-114
    #[test]
    fn a_required_field_that_is_empty_stops_the_export_and_names_it_without_starting_a_job() {
        let mut t = T::new("dlg-required", usable());
        put_set(&t);
        open_on(&mut t, "Plan.md", "# Plan\ntext\n");
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:pub");
        click(&mut t, "export");
        assert!(dialog(&t).error.as_deref().is_some_and(|e| e.starts_with("“Author” is empty")), "{:?}", dialog(&t).error);
        assert!(t.shows("“Author” is empty") && dialog(&t).tex.as_ref().unwrap().job.is_none());
        // typing the author in the field is enough
        dialog_mut(&mut t).tex.as_mut().unwrap().values.insert("author".into(), "Ada".into());
        let (f, _keep) = recording_tex("required");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        click(&mut t, "export");
        until(&mut t, "the export is done", |t| t.app.modal.is_none());
        assert!(t.dir.join("exports/Plan.pdf").is_file());
    }

    // spec: TEX-016
    #[test]
    fn the_readme_of_a_saved_tex_gives_the_command_of_the_system() {
        use crate::pdf::tex::dialog::readme_text;
        let unix = readme_text("/v/templates/tex/tuda/tex", false);
        assert!(unix.contains("  TEXINPUTS=\"/v/templates/tex/tuda/tex//:\" lualatex main.tex\n"), "{unix}");
        assert!(!unix.contains("PowerShell") && !unix.contains("set \"") && !unix.contains(';'), "{unix}");
        let win = readme_text("C:\\v\\templates\\tex\\tuda\\tex", true);
        assert!(win.contains("  set \"TEXINPUTS=C:\\v\\templates\\tex\\tuda\\tex//;\"\n  lualatex main.tex\n"), "cmd: {win}");
        assert!(win.contains("  $env:TEXINPUTS=\"C:\\v\\templates\\tex\\tuda\\tex//;\"\n  lualatex main.tex\n"), "PowerShell: {win}");
        assert!(!win.contains("TEXINPUTS=\"C:\\v\\templates\\tex\\tuda\\tex//:") && !win.contains("\n  TEXINPUTS="), "no `VAR=… command` on Windows: {win}");
    }

    // spec: TEX-016, TEX-004
    #[test]
    fn a_failed_export_shows_the_readable_errors_and_save_the_tex_writes_the_files_for_debugging() {
        let mut t = T::new("dlg-fail", usable());
        put_set(&t);
        let f = crate::pdf::tex::compile_tests::fake::Fake::new("fail");
        f.lualatex();
        f.put("log.last", "./main.tex:21: Undefined control sequence.\nl.21 \\nosuchcommand\n! LaTeX Error: File `nosuch.sty' not found.\n");
        f.put("exit", "1");
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        open_on(&mut t, "Plan.md", "---\nauthor: Ada\n---\n# Plan\n![[How notes connect.excalidraw]]\n");
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:pub");
        click(&mut t, "export");
        until(&mut t, "the export failed", |t| dialog(t).tex.as_ref().unwrap().failure.is_some());
        assert!(t.shows("LuaLaTeX stopped with an error") && t.shows("main.tex:21: Undefined control sequence.") && t.shows("package nosuch is missing"), "{:?}", t.painted());
        assert!(!t.dir.join("exports/Plan.pdf").exists() && t.app.modal.is_some(), "no PDF, the dialog stays");
        assert!(t.shows("Save the .tex") && t.shows("The end of the log"), "{:?}", t.painted());
        click(&mut t, "save-tex");
        let folder = t.dir.join("exports/Plan-tex");
        let main = std::fs::read_to_string(folder.join("main.tex")).unwrap();
        assert!(main.contains("\\begin{document}") && main.contains("\\author{Ada}"), "{main}");
        assert!(folder.join("drawing-1.pdf").is_file(), "the files of the document are with it");
        let readme = std::fs::read_to_string(folder.join("README.txt")).unwrap();
        let set_tex = Path::new("templates").join("tex").join("tuda").join("tex");
        assert!(readme.contains("TEXINPUTS=") && readme.contains(&format!("{}//", set_tex.display())), "{readme}");
        assert!(t.app.toasts.iter().any(|(m, _)| m.starts_with("Saved main.tex and its files in") && m.contains("Plan-tex")), "{:?}", t.app.toasts);
        // trying again clears the error; the dialog can be closed with Cancel
        std::fs::remove_file(f.state().join("exit")).unwrap();
        f.put("log.last", "all well\n");
        click(&mut t, "export");
        until(&mut t, "the export is done", |t| t.app.modal.is_none());
        assert!(t.dir.join("exports/Plan.pdf").is_file());
    }

    // spec: TEX-016, TEX-004, JOB-010, JOB-018
    #[test]
    fn export_shows_that_it_is_working_and_cancel_stops_the_compile_and_closes_the_dialog() {
        let mut t = T::new("dlg-cancel", usable());
        put_set(&t);
        let marker_dir = test_dir::TestDir::new("dlg-cancel");
        let marker = marker_dir.join("marker");
        let f = crate::pdf::tex::compile_tests::fake::Fake::new("cancel");
        crate::pdf::tex::compile_tests::fake::script(&f.dir.join("bin"), "lualatex", &format!("touch '{0}.started'; sleep 600; touch '{0}'", marker.display()));
        t.app.tex.detection = Some(found(Ok(f.engine()), Err("not installed"), None));
        open_on(&mut t, "Plan.md", "---\nauthor: Ada\n---\n# Plan\n");
        click(&mut t, "engine:latex");
        click(&mut t, "kind");
        click(&mut t, "kind:pub");
        click(&mut t, "export");
        until(&mut t, "LuaLaTeX has started", |_| marker.with_extension("started").exists());
        assert!(dialog(&t).tex.as_ref().unwrap().working() && t.shows("Compiling with LuaLaTeX"), "{:?}", t.painted());
        // the compile is a task of the registry with its text and Cancel, and Export is off beside it (JOB-018, JOB-005)
        let listed = t.app.busy.info(&crate::pdf::tex::dialog::TEX_EXPORT);
        assert!(listed.as_ref().is_some_and(|i| i.cancellable && i.label.starts_with("Exporting “Plan” to PDF with LaTeX")), "{listed:?}");
        assert!(!dialog(&t).tex.as_ref().unwrap().can_export(&t.app.busy));
        // the choices cannot change while it runs, and Export is off
        let kind = dialog(&t).tex.as_ref().unwrap().kind.clone();
        click(&mut t, "engine:builtin");
        assert_eq!((dialog(&t).engine, dialog(&t).tex.as_ref().unwrap().kind.clone()), (ExportEngine::Latex, kind));
        // Cancel stops the work and closes the dialog (JOB-010): the task leaves the list once LuaLaTeX is gone
        click(&mut t, "cancel");
        assert!(t.app.modal.is_none(), "the dialog is closed");
        // (the pretend LuaLaTeX runs for ten minutes: it is still running whatever a loaded machine does before the Cancel, and the
        // task can only end before that when it was killed, DEV-130)
        until(&mut t, "the task has ended", |t| t.app.busy.list().is_empty());
        assert!(!marker.exists(), "the compile was killed, not waited for");
        assert!(!t.dir.join("exports/Plan.pdf").exists());
    }
}

// spec: TEX-016, TEX-033
#[test]
fn a_note_that_names_its_template_is_exported_through_it_whatever_was_chosen_last() {
    let mut t = T::new("dlg-noted", usable());
    put_set(&t);
    open_on(&mut t, "Slides.md", "---\nlatex-template: tuda/beamer\nauthor: Ada\n---\n# Slides\n");
    let d = dialog(&t);
    assert_eq!(d.engine, ExportEngine::Latex, "the note's own template picks the engine");
    let tex = d.tex.as_ref().unwrap();
    assert_eq!((tex.current_set().unwrap().id.as_str(), tex.kind.as_str()), ("tuda", "beamer"));
    assert!(tex.template_warning.is_none() && !has(&t, "template-warning"), "a template that is there needs no warning");
}

/// A set whose kinds the note of a test fits in different ways: a thesis (book), a talk (beamer) and a
/// paper (article) that needs a field no note has.
fn put_fit_set(t: &T) {
    let field = |key: &str, required: bool| format!("[[fields]]\nkey = \"{key}\"\ncommand = \"{key}\"\nrequired = {required}\n");
    let kind = |name: &str, mapping: &str, fields: &str| format!("name = \"{name}\"\nmapping = \"{mapping}\"\nclass = \"my\"\n{fields}");
    let base = field("title", true) + field("author", true).as_str();
    super::sets_tests::make_set(
        &t.dir,
        "hs",
        super::sets_tests::META,
        &[("thesis", &kind("Thesis", "book", &base)), ("talk", &kind("Talk", "beamer", &base)), ("paper", &kind("Paper", "article", &(base.clone() + field("institute", true).as_str())))],
    );
}

// spec: TEX-064
#[test]
fn tex_064_the_kind_list_marks_the_kinds_by_how_the_note_fits_and_opens_on_the_one_it_was_made_for() {
    let mut t = T::new("dlg-fit", usable());
    put_fit_set(&t);
    open_on(&mut t, "Work.md", "---\nlatex-template: hs/thesis\ntitle: T\nauthor: A\n---\n# One\n");
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!(tex.kind, "thesis", "the dialog opens on the kind the note was made for");
    assert!(t.shows("\u{2605} Thesis"), "the chosen kind with its mark: {:?}", t.painted());
    click(&mut t, "kind");
    for want in ["\u{2605} Thesis", "\u{25cb} Talk", "\u{26a0} Paper"] {
        assert!(t.shows(want), "{want:?} in {:?}", t.painted());
    }
    // a note of the right shape that names no template fits; a slides-shaped one is no book
    open_on(&mut t, "Plain.md", "---\ntitle: T\nauthor: A\n---\n# One\n## Two\n");
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    for want in ["\u{2713} Thesis", "\u{2713} Talk", "\u{26a0} Paper"] {
        assert!(t.shows(want), "{want:?} in {:?}", t.painted());
    }
    open_on(&mut t, "Deck.md", "---\ntitle: T\nauthor: A\n---\n# T\n## Frame\n");
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    assert!(t.shows("\u{26a0} Thesis") && t.shows("\u{2713} Talk"), "{:?}", t.painted());
    // a folder's dialog marks only what its top note was made for
    open_on_folder(&mut t);
    click(&mut t, "engine:latex");
    click(&mut t, "kind");
    assert!(!t.shows("\u{2713}") && !t.shows("\u{26a0}"), "{:?}", t.painted());
}

// spec: TEX-091
#[test]
fn tex_091_the_dialog_names_the_fields_that_still_hold_a_placeholder_and_export_stays_possible() {
    let mut t = T::new("dlg-placeholder", usable());
    put_fit_set(&t);
    open_on(&mut t, "Work.md", "---\nlatex-template: hs/thesis\ntitle: <Title>\nauthor: <Author (the name)>\n---\n# One\n");
    assert!(has(&t, "placeholders") && t.shows("Still a placeholder: title, author."), "{:?}", t.painted());
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!(tex.placeholder_fields(), ["title", "author"]);
    assert!(tex.can_export(&t.app.busy), "a placeholder warns, it does not block");
    // the kind marks it missing (TEX-063)
    assert!(t.shows("\u{26a0} Thesis"), "{:?}", t.painted());
    // typing the value into its box takes it off the line
    dialog_mut(&mut t).tex.as_mut().unwrap().values.insert("title".into(), "Real".into());
    t.hl.frames(&mut t.app, 2);
    assert!(t.shows("Still a placeholder: author."), "{:?}", t.painted());
    // a note with every value has no line
    open_on(&mut t, "Done.md", "---\nlatex-template: hs/thesis\ntitle: T\nauthor: A\n---\n# One\n");
    assert!(!has(&t, "placeholders") && !t.shows("Still a placeholder"), "{:?}", t.painted());
}

// spec: TEX-093
#[test]
fn tex_093_the_dialog_says_when_the_note_is_too_long_for_the_kind() {
    let mut t = T::new("dlg-toolong", usable());
    let kind = "name = \"Poster\"\nmapping = \"poster\"\nclass = \"my\"\nmax_words = 6\n[[fields]]\nkey = \"title\"\ncommand = \"title\"\n";
    super::sets_tests::make_set(&t.dir, "hs", super::sets_tests::META, &[("poster", kind)]);
    open_on(&mut t, "Short.md", "---\nlatex-template: hs/poster\ntitle: T\n---\none two three\n");
    assert!(!has(&t, "too-long") && t.shows("\u{2605} Poster"), "{:?}", t.painted());
    open_on(&mut t, "Long.md", "---\nlatex-template: hs/poster\ntitle: T\n---\none two three four five six seven eight\n");
    assert!(has(&t, "too-long") && t.shows("The note has 8 words, too long for this kind"), "{:?}", t.painted());
    assert!(t.shows("\u{26a0} Poster"));
    assert!(dialog(&t).tex.as_ref().unwrap().can_export(&t.app.busy), "it warns, it does not block");
}

// spec: TEX-094
#[test]
fn tex_094_a_pdf_with_more_pages_than_the_kind_has_gets_a_warning() {
    use super::dialog::{page_count, too_many_pages};
    let one = super::sets::placeholder_logo_pdf();
    assert_eq!(page_count(&one), Some(1));
    assert_eq!(page_count(b"not a pdf"), None);
    let said = too_many_pages(Some(12), 1).unwrap();
    assert!(said.contains("12 pages") && said.contains("has 1") && said.contains("too long"), "{said}");
    assert_eq!(too_many_pages(Some(1), 1), None, "as many as it has");
    assert_eq!(too_many_pages(Some(30), 0), None, "a kind without a limit");
    assert_eq!(too_many_pages(None, 1), None, "a PDF that cannot be read says nothing");
}

// spec: TEX-033
#[test]
fn a_template_the_vault_does_not_have_is_said_in_the_dialog_with_what_is_used_instead() {
    let mut t = T::new("dlg-unknown", usable());
    put_set(&t);
    // a set the vault does not have: the first set, its publication kind, and the dialog says so
    open_on(&mut t, "Other.md", "---\nlatex-template: nosuch/thing\n---\n# Other\n");
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!((tex.current_set().unwrap().id.as_str(), tex.kind.as_str()), ("tuda", "pub"));
    let warning = tex.template_warning.clone().expect("a warning");
    let pub_name = tex.current_kind().unwrap().name.clone();
    assert_eq!(warning, format!("The note's latex-template asks for the set “nosuch”, which this vault does not have: using “{pub_name}” of “{}” instead.", tex.current_set().unwrap().meta.name));
    assert!(has(&t, "template-warning"), "it is shown");
    // a kind the set does not have
    open_on(&mut t, "Kind.md", "---\nlatex-template: tuda/nokind\n---\n# Kind\n");
    let w = dialog(&t).tex.as_ref().unwrap().template_warning.clone().unwrap();
    assert!(w.starts_with("The set “") && w.contains("has no kind “nokind”") && w.contains(&format!("using “{pub_name}”")), "{w}");
    // a value that names no kind picks no engine, and the LaTeX choice says why it is not used
    open_on(&mut t, "Bare.md", "---\nlatex-template: tuda\n---\n# Bare\n");
    assert_eq!(dialog(&t).engine, ExportEngine::Builtin);
    click(&mut t, "engine:latex");
    assert!(has(&t, "template-warning"));
    let w = dialog(&t).tex.as_ref().unwrap().template_warning.clone().unwrap();
    assert!(w.starts_with("The note's latex-template “tuda” names no kind (write it as set/kind)"), "{w}");
    // picking a kind by hand: the warning has done its work
    click(&mut t, "kind");
    click(&mut t, "kind:report");
    let tex = dialog(&t).tex.as_ref().unwrap();
    assert_eq!(tex.kind, "report");
    assert!(tex.template_warning.is_none() && !has(&t, "template-warning"));
}

// spec: TEX-016, JOB-018
#[test]
fn a_job_that_crashed_is_an_error_in_the_dialog_and_a_dropped_job_asks_the_compile_to_stop() {
    use super::dialog::{ExportJob, TexExport, TEX_EXPORT};
    let t = T::new("dlg-crash", usable());
    put_set(&t);
    let busy = crate::busy::Busy::default();
    let mut tex = TexExport::new(&t.dir, "Plan".into(), "# Plan\n", None);
    let wait_idle = || {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while busy.is_running(&TEX_EXPORT) {
            assert!(std::time::Instant::now() < end, "the task ends with its job");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let job = busy.spawn(TEX_EXPORT, "x", || -> Result<super::dialog::Made, Box<super::dialog::Failure>> { panic!("boom") }, || {}).unwrap();
    tex.job = Some(ExportJob(job));
    wait_idle();
    assert!(tex.poll().is_none() && !tex.working());
    let failure = tex.failure.as_ref().expect("the crash is shown");
    assert_eq!(failure.headline, "the background job crashed: boom");
    // the dialog closing drops the job: the task's token is set, so LuaLaTeX is told to stop
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = seen.clone();
    let mut task = busy.begin(TEX_EXPORT, "y").unwrap();
    let cancel = task.cancellable();
    let (hold, wait) = std::sync::mpsc::channel::<()>();
    let job = task.run(
        move || -> Result<super::dialog::Made, Box<super::dialog::Failure>> {
            let _ = wait.recv();
            flag.store(cancel.is_cancelled(), std::sync::atomic::Ordering::SeqCst);
            Ok(super::dialog::Made { pdf: vec![], placeholder_logo: false, warnings: vec![] })
        },
        || {},
    );
    tex.job = Some(ExportJob(job));
    drop(tex);
    drop(hold);
    wait_idle();
    assert!(seen.load(std::sync::atomic::Ordering::SeqCst), "the dropped dialog set the token");
}

// spec: TEX-016
#[test]
fn save_the_tex_says_when_the_folder_cannot_be_made_and_a_note_names_its_template_as_set_slash_kind() {
    use super::dialog::{note_choice, save_tex, Failure};
    use super::writer::Document;
    let dir = test_dir::TestDir::new("save-tex");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("in-the-way"), "a file").unwrap();
    let failure =
        Failure { headline: "x".into(), problems: vec![], log_tail: String::new(), document: std::sync::Arc::new(Document { tex: "\\documentclass{x}".into(), ..Document::default() }), set_dir: dir.join("set"), missing: Box::default() };
    let (blocked, out) = (dir.join("in-the-way/out.pdf"), dir.join("out.pdf"));
    let e = save_tex(&failure, std::path::Path::new(""), crate::vault::ExportPlace::Outside(&blocked)).unwrap_err();
    assert!(e.starts_with("The folder") && e.contains("could not be made"), "{e}");
    let ok = save_tex(&failure, std::path::Path::new(""), crate::vault::ExportPlace::Outside(&out)).unwrap();
    assert_eq!(ok, dir.join("out-tex"));
    assert_eq!(std::fs::read_to_string(ok.join("main.tex")).unwrap(), "\\documentclass{x}");
    let props = |text: &str| crate::markdown::front_matter_values(text);
    assert_eq!(note_choice(&props("---\nlatex-template: tuda / thesis\n---\n")), Some(("tuda".to_string(), "thesis".to_string())));
    assert_eq!(note_choice(&props("---\nlatex-template: tuda\n---\n")), None, "a set with no kind is no choice");
    assert_eq!(note_choice(&props("---\nauthor: x\n---\n")), None);
}

/// The LaTeX add-on that is not installed (`off`: switched off), as the window keeps it (EXT-275).
pub(super) fn no_add_on(off: bool) -> super::addon::Ready {
    let missing = if off { crate::extension::engine::catalog::Missing::Off { addon: "latex".into(), addon_name: "LaTeX".into() } } else { crate::extension::engine::catalog::Missing::NotInstalled };
    Err(crate::latex_engine::note_of(&missing))
}

// spec: EXT-275
#[test]
fn ext_275_the_export_dialog_with_the_engine_latex_shows_the_note_of_the_missing_add_on_and_the_button_opens_its_page() {
    let mut t = T::new("dlg-no-addon", usable());
    put_set(&t);
    open_on(&mut t, "Plan.md", "# Plan\n");
    click(&mut t, "engine:latex");
    assert!(!has(&t, "latex-addon"), "no note while the add-on is there");
    t.app.tex.latex = no_add_on(false);
    t.hl.frames(&mut t.app, 3);
    assert!(has(&t, "latex-addon") && t.shows("need the LaTeX add-on, which is not installed"), "the note and its button: {:?}", t.painted());
    assert!(dialog(&t).tex.as_ref().is_some_and(|x| !x.can_export(&crate::busy::Busy::default())), "Export is off until the add-on is there");
    // Export does nothing, and the choices stay
    click(&mut t, "export");
    assert!(matches!(&t.app.modal, Some(Modal::Export(_))) && !dialog(&t).tex.as_ref().unwrap().working());
    // an add-on that is installed and switched off: the other words, the same button
    t.app.tex.latex = no_add_on(true);
    t.hl.frames(&mut t.app, 3);
    assert!(t.shows("which is switched off"), "{:?}", t.painted());
    // the built-in engine does not need it
    click(&mut t, "engine:builtin");
    assert!(!has(&t, "latex-addon"));
    click(&mut t, "engine:latex");
    // the button opens the page of the add-on in Settings
    click(&mut t, "latex-addon");
    t.hl.frames(&mut t.app, 3);
    assert!(matches!(&t.app.modal, Some(Modal::Settings { .. })), "Settings opens on the page of the add-on");
}

/// The dialog of an export of `Plan.md`, a book or a board with `LaTeX` chosen, and a source for `.fake` diagrams that stands for the add-on's helper.
fn diagram_export(tag: &str, what: &str) -> (T, Box<ExportDialog>, std::sync::Arc<crate::diagram_embed::test_source::FakeSource>, crate::diagram_embed::UseService) {
    let mut t = T::new(tag, managed_missing(&[]));
    put_set(&t);
    let source = crate::diagram_embed::test_source::FakeSource::new();
    let service = crate::diagram_embed::Service::new(crate::diagram_embed::Bounds::STANDARD, crate::diagram_embed::Limits::STANDARD);
    service.set_source(Some(source.clone()));
    let own = crate::diagram_embed::use_service(service);
    std::fs::write(t.dir.join("Plan.fake"), b"page").unwrap();
    let embed = "![[Plan.fake]]\n\n![[Plan.fake]]\n";
    match what {
        "note" => open_on(&mut t, "Plan.md", &format!("---\nauthor: Ada\n---\n# Plan\n\n{embed}")),
        "book" => {
            std::fs::create_dir_all(t.dir.join("Book")).unwrap();
            std::fs::write(t.dir.join("Book/index.md"), "---\ntitle: The Book\nauthor: Ada\n---\nIntro\n").unwrap();
            std::fs::write(t.dir.join("Book/One.md"), format!("# One\n\n{embed}")).unwrap();
            t.app.vault.as_mut().unwrap().rescan();
            t.app.open_export_folder_dialog(Path::new("Book"));
            t.hl.frames(&mut t.app, 3);
        }
        _ => {
            std::fs::write(t.dir.join("Alpha.md"), format!("---\nstatus: todo\n---\n{embed}")).unwrap();
            std::fs::write(t.dir.join("Sprint.md"), "---\ntype: board\nauthor: Ada\n---\n# Sprint\n\n## Todo\nquery: status:todo\n").unwrap();
            t.app.vault.as_mut().unwrap().rescan();
            t.app.open_export_dialog(Path::new("Sprint.md"));
            t.hl.frames(&mut t.app, 3);
        }
    }
    click(&mut t, "engine:latex");
    let d = match t.app.modal.take() {
        Some(Modal::Export(d)) => d,
        _ => panic!("the dialog"),
    };
    (t, d, source, own)
}

/// The window's part of each frame until the document went to the compiler.
fn until_compiling(t: &mut T, d: &mut ExportDialog) {
    let ctx = eframe::egui::Context::default();
    crate::ui_test_support::poll_until("the document goes to the compiler", || {
        let _ = t.app.tex_export_tick(d, &ctx);
        let tex = d.tex.as_ref().unwrap();
        tex.job.is_some() || tex.failure.is_some() || d.error.is_some()
    });
    assert_eq!(d.error, None);
}

// spec: EXT-393, DATA-040
#[test]
fn ext_393_a_latex_export_of_a_note_a_book_or_a_board_does_not_wait_for_the_diagram_helper_on_the_window_thread() {
    use std::sync::atomic::Ordering;
    for what in ["note", "book", "board"] {
        let (mut t, mut d, source, _own) = diagram_export(&format!("dlg-diagram-{what}"), what);
        source.hold.store(true, Ordering::SeqCst);
        // break: `drawn` asking the helper itself inside `Prepared::during` (the call would not return while the helper is held)
        t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap();
        let tex = d.tex.as_ref().unwrap();
        assert!(tex.working() && tex.job.is_none() && source.hold.load(Ordering::SeqCst), "{what}");
        assert!(!tex.can_export(d.busy()), "{what}");
        crate::ui_test_support::poll_until("the helper is asked", || source.fetched() == 1);
        source.hold.store(false, Ordering::SeqCst);
        until_compiling(&mut t, &mut d);
        assert_eq!(source.fetched(), 1, "{what}: two embeds of one page are asked for once");
    }
}

// spec: EXT-393
#[test]
fn ext_393_the_fetch_of_diagrams_for_a_latex_export_can_be_cancelled() {
    use std::sync::atomic::Ordering;
    let (mut t, mut d, source, _own) = diagram_export("dlg-diagram-cancel", "note");
    source.hold.store(true, Ordering::SeqCst);
    t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap();
    crate::ui_test_support::poll_until("the helper is asked", || source.fetched() == 1);
    // the dialog is closed (break: no `cancel` when the fetch is dropped, or a fetch that does not look at it)
    drop(d);
    crate::ui_test_support::poll_until("the call to the helper is cancelled", || source.saw_cancel.load(Ordering::SeqCst) == 1);
    crate::ui_test_support::poll_until("the task ends", || !t.app.busy.is_running(&super::dialog::TEX_EXPORT));
}

// spec: EXT-393
#[test]
fn ext_393_a_diagram_that_fails_is_asked_for_once_in_a_latex_export() {
    let (mut t, mut d, source, _own) = diagram_export("dlg-diagram-failed", "note");
    source.set(crate::diagram_embed::test_source::Mode::Broken);
    t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap();
    // break: `Prepared::fetch` not keeping a failure (the document would ask again and again)
    until_compiling(&mut t, &mut d);
    assert_eq!(source.fetched(), 1);
}

// spec: DATA-040, EXT-393
#[test]
fn data_040_a_diagram_that_changes_while_it_is_fetched_is_fetched_again_before_the_document_is_made() {
    use std::sync::atomic::Ordering;
    let (mut t, mut d, source, _own) = diagram_export("dlg-diagram-changed", "note");
    source.hold.store(true, Ordering::SeqCst);
    t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap();
    crate::ui_test_support::poll_until("the helper is asked", || source.fetched() == 1);
    std::fs::write(t.dir.join("Plan.fake"), b"page, changed").unwrap();
    source.hold.store(false, Ordering::SeqCst);
    // break: `Prepared::take` not comparing the stamp of the file
    until_compiling(&mut t, &mut d);
    assert_eq!(source.fetched(), 2);
}

// spec: EXT-393
#[test]
fn ext_393_a_latex_export_of_a_diagram_that_keeps_changing_ends_and_writes_nothing() {
    let (mut t, mut d, source, _own) = diagram_export("dlg-diagram-keeps-changing", "note");
    *source.grows.lock().unwrap() = Some(t.dir.join("Plan.fake"));
    t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap();
    let ctx = eframe::egui::Context::default();
    // break: no end of the refetch rounds (the export would fetch again and again)
    crate::ui_test_support::poll_until("the export gives up", || {
        let _ = t.app.tex_export_tick(&mut d, &ctx);
        d.error.is_some() || source.fetched() > 6
    });
    assert!(d.error.as_deref().is_some_and(|e| e.starts_with("Plan.fake keeps changing")), "{:?} after {}", d.error, source.fetched());
    let tex = d.tex.as_ref().unwrap();
    assert!(source.fetched() == 3 && tex.job.is_none() && !tex.working(), "{}", source.fetched());
}

// spec: EXT-393, DATA-040
#[test]
fn ext_393_busy_files_after_the_fetch_keep_the_fetched_diagrams_for_the_next_try() {
    let (mut t, mut d, source, _own) = diagram_export("dlg-diagram-busy", "note");
    t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap();
    let held = t.app.sync.tree.try_hold().expect("the files are free");
    let ctx = eframe::egui::Context::default();
    crate::ui_test_support::poll_until("the busy files are said", || {
        let _ = t.app.tex_export_tick(&mut d, &ctx);
        d.error.is_some()
    });
    drop(held);
    d.error = None;
    // break: `prepared` taken out of the dialog before the lock is held
    t.app.start_tex_export(&mut d, &eframe::egui::Context::default()).unwrap();
    assert!(d.tex.as_ref().unwrap().job.is_some(), "the document went to the compiler without a second fetch");
    assert_eq!(source.fetched(), 1);
}
