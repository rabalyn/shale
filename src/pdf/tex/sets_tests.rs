//! The template sets of the vault (TEX-005, TEX-007, TEX-026): the layout, the manifests of the
//! kinds (the shipped ones of tuda-ci included), the settings of a set, the logo slot and the
//! compile against a set.

use super::catalogue_tests::tuda_kinds;
#[cfg(unix)]
use super::compile::Options;
use super::sets::*;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// A temporary folder that is a vault for these tests.
pub(super) fn vault(tag: &str) -> TestDir {
    TestDir::new(&format!("sets-{tag}"))
}

pub(super) const META: &str = "name = \"Test set\"\nversion = \"1.0\"\nimported_at = \"2026-11-17\"\nlogo_file = \"mylogo\"\n\n[source]\nkind = \"local\"\npath = \"/somewhere/set.zip\"\n";

/// `META` with a local source at `path`, written the way an import writes `set.toml` (the TOML
/// writer escapes the backslashes of a Windows path, #323).
pub(super) fn meta_from_local(path: &str) -> String {
    let mut meta: SetMeta = toml::from_str(META).unwrap();
    meta.source = Source::Local { path: path.into() };
    toml::to_string_pretty(&meta).unwrap()
}

/// A set in the vault by hand: `set.toml`, one class file, and these kinds.
pub(super) fn make_set(vault: &Path, id: &str, meta: &str, kinds: &[(&str, &str)]) -> PathBuf {
    let dir = sets_root(vault).join(id);
    std::fs::create_dir_all(dir.join("tex")).unwrap();
    std::fs::create_dir_all(dir.join("kinds")).unwrap();
    std::fs::write(dir.join("set.toml"), meta).unwrap();
    std::fs::write(dir.join("tex").join("my.cls"), "\\ProvidesClass{my}").unwrap();
    for (k, text) in kinds {
        std::fs::write(dir.join("kinds").join(format!("{k}.toml")), text).unwrap();
    }
    dir
}

const MINIMAL_KIND: &str = "name = \"Article\"\nmapping = \"article\"\nclass = \"my\"\n";

/// `settings.toml` of the set folder `dir` as the person's own file (written over what is there), for the tests that need a file to read.
fn write_settings(dir: &Path, s: &SetSettings) {
    crate::fsutil::write_atomic(&dir.join("settings.toml"), settings_text(s).unwrap().as_bytes()).unwrap();
}

// spec: TEX-005
#[test]
fn a_set_is_read_from_its_layout_in_the_vault() {
    let v = vault("layout");
    let dir = make_set(&v, "mine", META, &[("article", MINIMAL_KIND), ("broken", "name = 3")]);
    std::fs::write(dir.join("settings.toml"), "accent = \"3b\"\nlanguage = \"de\"\ndepartment = \"ce\"\n").unwrap();
    // a half-made import is not a set, a folder without set.toml is one that cannot be read
    std::fs::create_dir_all(sets_root(&v).join(".mine.staging")).unwrap();
    std::fs::create_dir_all(sets_root(&v).join("empty")).unwrap();
    let found = scan(&v);
    assert_eq!(found.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["empty", "mine"]);
    assert!(found[0].info.as_ref().unwrap_err().contains("set.toml cannot be read"));
    let s = found[1].info.as_ref().unwrap();
    assert_eq!((s.meta.name.as_str(), s.meta.version.as_deref(), s.meta.imported_at.as_str()), ("Test set", Some("1.0"), "2026-11-17"));
    assert_eq!(s.meta.source, Source::Local { path: "/somewhere/set.zip".into() });
    assert_eq!((s.settings.accent.as_str(), s.settings.language, s.settings.department.as_str()), ("3b", Language::De, "ce"));
    assert_eq!(s.kinds.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["article"]);
    assert!(s.problems.len() == 1 && s.problems[0].starts_with("kinds/broken.toml:"), "{:?}", s.problems);
    assert_eq!(s.dir, dir);
    assert_eq!(sets_root(&v), v.join("templates").join("tex"));
}

// spec: TEX-005
#[test]
fn a_windows_path_of_a_local_source_survives_set_toml() {
    // #323: the path of a set imported on Windows has backslashes, which a TOML basic string
    // would read as escapes; the import writes it escaped and the list reads it back unchanged
    let v = vault("winpath");
    let path = r"C:\Users\me\Downloads\tuda-ci.zip";
    let text = meta_from_local(path);
    assert_eq!(toml::from_str::<SetMeta>(&text).unwrap().source, Source::Local { path: path.into() });
    make_set(&v, "mine", &text, &[("article", MINIMAL_KIND)]);
    let found = scan(&v);
    let s = found[0].info.as_ref().unwrap();
    assert_eq!(s.meta.source, Source::Local { path: path.into() });
    assert_eq!(s.meta.source.describe(), format!("from {path}"));
}

// spec: TEX-005
#[test]
fn a_manifest_has_defaults_and_refuses_what_could_break_the_document() {
    let k = KindManifest::parse(MINIMAL_KIND).unwrap();
    assert_eq!((k.name.as_str(), k.mapping, k.class.as_str()), ("Article", Mapping::Article, "my"));
    assert!(k.options.is_empty() && k.preamble.is_empty() && k.fields.is_empty() && !k.logo && k.description.is_empty());
    let full = KindManifest::parse("name = \"X\"\nmapping = \"letter\"\nclass = \"c\"\nlogo = true\noptions = [\"a\"]\npreamble = [\"\\\\usepackage{x}\"]\n[[fields]]\nkey = \"title\"\ncommand = \"title\"\nrequired = true\ndefault = \"\\\\today\"\nlabel = \"T\"\n[[fields]]\nkey = \"subject\"\nkomavar = \"subject\"\n").unwrap();
    assert!(full.logo && full.fields[0].required && full.fields[0].default == "\\today" && !full.fields[1].required);
    assert_eq!((full.fields[0].command.as_deref(), full.fields[1].komavar.as_deref(), full.fields[1].command.as_deref()), (Some("title"), Some("subject"), None));
    for (bad, why) in [
        ("name = \"X\"\nmapping = \"poem\"\nclass = \"c\"\n", "unknown variant"),
        ("name = \"X\"\nmapping = \"article\"\n", "class"),
        ("name = \"X\"\nmapping = \"article\"\nclass = \"c}\\\\input{x\"\n", "not a class name"),
        ("name = \"X\"\nmapping = \"article\"\nclass = \"c\"\n[[fields]]\nkey = \"\"\n", "no key"),
        ("name = \"X\"\nmapping = \"article\"\nclass = \"c\"\n[[fields]]\nkey = \"a\"\ncommand = \"x{y\"\n", "not the name of a command"),
        ("name = \"X\"\nmapping = \"article\"\nclass = \"c\"\n[[fields]]\nkey = \"a\"\nkomavar = \"\"\n", "not the name of a command"),
    ] {
        let e = KindManifest::parse(bad).unwrap_err();
        assert!(e.contains(why), "{bad:?}: {e}");
    }
}

// spec: TEX-065
#[test]
fn tex_065_a_field_may_list_choices_and_its_default_must_be_one_of_them() {
    let field = |extra: &str| format!("name = \"X\"\nmapping = \"article\"\nclass = \"c\"\n[[fields]]\nkey = \"type\"\ncommand = \"Type\"\n{extra}");
    let k = KindManifest::parse(&field("choices = [\"BA\", \"SA\"]\ndefault = \"SA\"\n")).unwrap();
    assert_eq!(k.fields[0].choices, ["BA", "SA"]);
    assert!(KindManifest::parse(&field("")).unwrap().fields[0].choices.is_empty(), "no choices: any text");
    assert!(KindManifest::parse(&field("choices = [\"BA\"]\n")).is_ok(), "no default is fine");
    let e = KindManifest::parse(&field("choices = [\"BA\", \"SA\"]\ndefault = \"PA\"\n")).unwrap_err();
    assert!(e.contains("not one of its choices"), "{e}");
}

// spec: TEX-005, TEX-035
#[test]
fn the_settings_have_defaults_are_checked_and_survive_a_save() {
    let v = vault("settings");
    let d = v.join("set");
    std::fs::create_dir_all(&d).unwrap();
    assert_eq!(load_settings(&d).unwrap(), SetSettings::default(), "no file: the defaults");
    assert_eq!((SetSettings::default().language, SetSettings::default().accent.as_str(), SetSettings::default().logo), (Language::En, "", None));
    assert_eq!(SetSettings::default().department_logo, None);
    let s = SetSettings {
        accent: "9c".into(),
        language: Language::De,
        department: "Fachbereich Informatik".into(),
        author: "Ada Lovelace".into(),
        logo: Some("tuda_logo.pdf".into()),
        department_logo: Some("department_logo.png".into()),
        ..SetSettings::default()
    };
    write_settings(&d, &s);
    assert_eq!(load_settings(&d).unwrap(), s);
    let text = std::fs::read_to_string(d.join("settings.toml")).unwrap();
    assert!(text.contains("department_logo = \"department_logo.png\""), "{text}");
    assert!(text.starts_with('#') && text.contains("accent = \"9c\"") && text.contains("language = \"de\"") && text.contains("author = \"Ada Lovelace\""), "{text}");
    std::fs::write(d.join("settings.toml"), "accent = \"9c\"\n").unwrap();
    assert_eq!(load_settings(&d).unwrap().language, Language::En, "a missing key is its default");
    for (bad, why) in [
        ("accent = \"9c,x=y\"\n", "accent colour"),
        ("accent = \"{x}\"\n", "accent colour"),
        ("logo = \"../x.pdf\"\n", "plain file name"),
        ("logo = \".hidden\"\n", "plain file name"),
        ("department_logo = \"../x.png\"\n", "plain file name"),
        ("language = \"xx\"\n", "settings.toml"),
        ("not toml [", "settings.toml"),
    ] {
        std::fs::write(d.join("settings.toml"), bad).unwrap();
        assert!(load_settings(&d).unwrap_err().contains(why), "{bad:?}");
    }
}

/// The classes tuda-ci makes (`tests/tex-env` checks the imported files for each).
const TUDA_CLASSES: [&str; 7] = ["tudapub", "tudaexercise", "tudabeamer", "tudaletter", "tudaposter", "tudasciposter", "tudaleaflet"];

// spec: TEX-005
#[test]
fn every_shipped_tuda_kind_parses_and_names_a_class_of_tuda_ci() {
    let ids: Vec<&str> = tuda_kinds().iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, ["pub", "report", "exercise", "thesis", "phd", "beamer", "letter", "poster", "sciposter", "leaflet", "announcement"], "the 11 kinds");
    for (id, text) in tuda_kinds() {
        let k = KindManifest::parse(text).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(TUDA_CLASSES.contains(&k.class.as_str()), "{id}: class {}", k.class);
        assert!(k.logo && !k.name.is_empty() && !k.description.is_empty(), "{id}");
        assert!(k.options.iter().any(|o| o == "{language}") && k.options.iter().any(|o| o == "accentcolor={accent}"), "{id}: language and accent come from the settings");
        assert!(k.fields.iter().any(|f| f.key == "title" || k.mapping == Mapping::Letter && f.key == "subject"), "{id}: a title");
        let keys: Vec<&str> = k.fields.iter().map(|f| f.key.as_str()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "{id}: a key twice");
        assert!(k.fields.iter().all(|f| f.command.is_some() || f.komavar.is_some() || k.mapping == Mapping::Letter), "{id}: every field goes somewhere");
    }
    let mapping = |id: &str| KindManifest::parse(tuda_kinds().iter().find(|(i, _)| *i == id).unwrap().1).unwrap().mapping;
    assert_eq!([mapping("pub"), mapping("report"), mapping("exercise")], [Mapping::Article; 3]);
    assert_eq!([mapping("thesis"), mapping("phd")], [Mapping::Book; 2]);
    assert_eq!((mapping("beamer"), mapping("letter")), (Mapping::Beamer, Mapping::Letter));
    assert_eq!([mapping("poster"), mapping("sciposter"), mapping("leaflet"), mapping("announcement")], [Mapping::Poster; 4]);
    // the fields of the demo files of the kinds that have a person behind them
    let fields = |id: &str| KindManifest::parse(tuda_kinds().iter().find(|(i, _)| *i == id).unwrap().1).unwrap().fields.into_iter().map(|f| f.key).collect::<Vec<_>>();
    for k in ["reviewer", "department", "institute", "group", "submissiondate", "examdate"] {
        assert!(fields("thesis").contains(&k.to_string()) && fields("phd").contains(&k.to_string()), "{k}");
    }
    assert!(fields("letter").iter().any(|k| k == "recipient") && fields("exercise").iter().any(|k| k == "sheet"));
}

// spec: TEX-005
#[test]
fn the_settings_are_filled_into_options_and_preamble_and_an_empty_value_drops_its_option() {
    let k = KindManifest::parse(tuda_kinds()[0].1).unwrap();
    let mut s = SetSettings { accent: "3b".into(), ..SetSettings::default() };
    assert_eq!(k.class_options(&s), ["english", "accentcolor=3b"]);
    assert!(k.preamble_lines(&s).contains(&"\\usepackage[english]{babel}".to_string()));
    s.language = Language::De;
    assert_eq!(k.class_options(&s)[0], "ngerman");
    assert!(k.preamble_lines(&s)[0].contains("[ngerman]"));
    s.accent = String::new();
    assert_eq!(k.class_options(&s), ["ngerman"], "no accent colour: no accentcolor= option");
}

// spec: TEX-005, TEX-008
#[test]
fn text_for_tex_has_its_special_characters_escaped() {
    assert_eq!(tex_escape("R&D #1 50% {a} $x$ a_b ^ ~ \\x"), "R\\&D \\#1 50\\% \\{a\\} \\$x\\$ a\\_b \\textasciicircum{} \\textasciitilde{} \\textbackslash{}x");
    assert_eq!(tex_escape("Fachbereich Elektrotechnik für Ärzte"), "Fachbereich Elektrotechnik für Ärzte", "Unicode stays");
    assert_eq!(id_from("Tuda Latex_Templates.zip"), "tuda-latex_templates");
    assert_eq!(id_from("my-repo.git"), "my-repo");
    assert_eq!(id_from("x.tar.gz"), "x");
    assert_eq!(id_from("..."), "templates");
    assert_eq!(id_from(&"a".repeat(80)).len(), 40);
}

// spec: TEX-026
#[test]
fn a_sample_document_of_every_mapping_has_its_class_options_fields_and_body() {
    let s = SetSettings { accent: "9c".into(), department: "R&D".into(), ..SetSettings::default() };
    let doc = |id: &str| sample_document(&KindManifest::parse(tuda_kinds().iter().find(|(i, _)| *i == id).unwrap().1).unwrap(), &s, false);
    let pubd = doc("pub");
    assert!(
        pubd.starts_with("\\RequirePackage{pdfmanagement}\n\\SetKeys[document/metadata]{pdfstandard=a-2b,pdfversion=1.7,lang=en}\n\\documentclass[english,accentcolor=9c]{tudapub}\n") && pubd.contains("\\usepackage[english]{babel}\n"),
        "{pubd}"
    );
    assert!(sample_document(&KindManifest::parse(tuda_kinds()[0].1).unwrap(), &SetSettings { language: Language::De, ..s.clone() }, false).contains("lang=de}\n"), "the language code of the PDF metadata");
    assert!(pubd.contains("\\title{Shale test page}\n") && pubd.contains("\\author{Shale}\n") && !pubd.contains("\\date"), "{pubd}");
    assert!(pubd.contains("\\begin{document}\n\\maketitle\n\\section{First section}") && pubd.trim_end().ends_with("\\end{document}"));
    let thesis = doc("thesis");
    assert!(thesis.contains("\\department{R\\&D}") && thesis.contains("\\submissiondate{\\today}") && thesis.contains("\\chapter{First chapter}"), "{thesis}");
    assert!(doc("beamer").contains("\\begin{frame}{First frame}"));
    let letter = doc("letter");
    assert!(
        letter.contains("\\begin{letter}{Sample Recipient\\\\Sample Street 1") && letter.contains("\\setkomavar{subject}{Shale test page}") && letter.contains("\\opening{Dear Sir or Madam,}") && letter.contains("\\closing{Kind regards}"),
        "{letter}"
    );
    assert!(doc("sciposter").contains("\\begin{tcbposter}") && doc("sciposter").contains("\\begin{posterboxenv}"));
    assert!(doc("poster").contains("\\maketitle") && !doc("poster").contains("tcbposter"));
    assert!(doc("announcement").starts_with("\\documentclass[english,accentcolor=9c,paper=a4,type=announcement,footer=true]{tudaposter}"));
    let no_accent = sample_document(&KindManifest::parse(tuda_kinds()[0].1).unwrap(), &SetSettings::default(), false);
    assert!(no_accent.contains("\\documentclass[english]{tudapub}"));
    let no_options = sample_document(&KindManifest::parse("name=\"x\"\nmapping=\"article\"\nclass=\"c\"\n").unwrap(), &s, false);
    assert!(no_options.starts_with("\\documentclass{c}\n"), "{no_options}");
}

// spec: TEX-026, TEX-111
#[test]
fn the_test_page_uses_the_pub_kind_else_the_first_article_like_one() {
    let v = vault("testkind");
    make_set(&v, "a", META, &[("zzz", "name=\"Z\"\nmapping=\"beamer\"\nclass=\"my\"\n"), ("aaa", MINIMAL_KIND), ("pub", MINIMAL_KIND)]);
    make_set(&v, "b", META, &[("aaa", MINIMAL_KIND)]);
    make_set(&v, "c", META, &[("slides", "name=\"Z\"\nmapping=\"beamer\"\nclass=\"my\"\n")]);
    make_set(&v, "d", META, &[]);
    let found = scan(&v);
    let kind_of = |i: usize| test_kind(found[i].info.as_ref().unwrap()).map(|(id, _)| id.clone());
    // TEX-111: a set with only a slides kind still gets a test page, one without any kind has none
    assert_eq!((kind_of(0), kind_of(1), kind_of(2), kind_of(3)), (Some("pub".into()), Some("aaa".into()), Some("slides".into()), None));
}

// spec: TEX-007
#[test]
fn the_placeholder_logo_is_a_valid_one_page_pdf() {
    let pdf = placeholder_logo_pdf();
    assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
    let doc = hayro::hayro_syntax::Pdf::new(pdf).unwrap_or_else(|e| panic!("not a readable PDF: {e:?}"));
    assert_eq!(doc.pages().len(), 1);
    // the cross-reference table points at the objects it names
    let text = String::from_utf8(placeholder_logo_pdf()).unwrap();
    for (n, line) in text.split("xref\n").nth(1).unwrap().lines().skip(2).take(4).enumerate() {
        let offset: usize = line[..10].parse().unwrap();
        assert!(text[offset..].starts_with(&format!("{} 0 obj", n + 1)), "object {}", n + 1);
    }
}

fn a_pdf() -> Vec<u8> {
    placeholder_logo_pdf()
}

pub(super) const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];

// spec: TEX-007
#[test]
fn choosing_a_logo_copies_it_into_the_slot_records_it_and_trashes_the_one_it_replaces() {
    let v = vault("logo");
    let dir = make_set(&v, "mine", META, &[("article", MINIMAL_KIND)]);
    let set = || read_set("mine", &dir).unwrap();
    assert_eq!(set().logo, LogoStatus::Missing);
    assert_eq!(LogoStatus::Missing.text(), "logo missing: exports are not CI-conformant");
    let from = v.join("Downloads").join("any name.pdf");
    std::fs::create_dir_all(from.parent().unwrap()).unwrap();
    std::fs::write(&from, a_pdf()).unwrap();
    assert_eq!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &from).unwrap(), "mylogo.pdf");
    assert_eq!(std::fs::read(dir.join("logo/mylogo.pdf")).unwrap(), a_pdf());
    assert_eq!(set().logo, LogoStatus::Present("mylogo.pdf".into()));
    assert_eq!(set().settings.logo.as_deref(), Some("mylogo.pdf"), "recorded in settings.toml");
    assert!(std::fs::read_to_string(dir.join("settings.toml")).unwrap().contains("mylogo.pdf"));
    assert_eq!(LogoStatus::Present("mylogo.pdf".into()).text(), "logo: mylogo.pdf");
    // the same file again changes nothing and trashes nothing
    choose_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &from).unwrap();
    assert!(!v.join(".trash").exists());
    // a PNG replaces the PDF; the PDF goes to the vault's trash, so exactly one logo is in the slot
    let png = v.join("logo.png");
    std::fs::write(&png, PNG).unwrap();
    assert_eq!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &png).unwrap(), "mylogo.png");
    assert!(!dir.join("logo/mylogo.pdf").exists() && dir.join("logo/mylogo.png").is_file());
    let day = std::fs::read_dir(v.join(".trash")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read(day.join("templates/tex/mine/logo/mylogo.pdf")).unwrap(), a_pdf());
    // a hand-made logo is found without settings.toml naming it
    std::fs::remove_file(dir.join("settings.toml")).ok();
    assert_eq!(set().logo, LogoStatus::Present("mylogo.png".into()));
}

// spec: TEX-007
#[test]
fn a_logo_that_is_not_a_pdf_or_png_or_too_big_or_for_a_set_without_a_slot_is_refused() {
    let v = vault("logo-bad");
    let dir = make_set(&v, "mine", META, &[]);
    let set = read_set("mine", &dir).unwrap();
    let text = v.join("logo.txt");
    std::fs::write(&text, "not a picture").unwrap();
    assert!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &text).unwrap_err().contains("PDF or a PNG"));
    assert!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &v.join("missing.pdf")).is_err());
    assert!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &v).unwrap_err().contains("not a file"));
    let big = v.join("big.pdf");
    std::fs::write(&big, vec![b'%'; (MAX_LOGO + 1) as usize]).unwrap();
    assert!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &big).unwrap_err().contains("at most 5 MB"));
    assert!(!dir.join("logo").exists() || std::fs::read_dir(dir.join("logo")).unwrap().next().is_none(), "nothing was put in the slot");
    let no_slot = make_set(&v, "plain", &META.replace("logo_file = \"mylogo\"\n", ""), &[]);
    let plain = read_set("plain", &no_slot).unwrap();
    assert_eq!(plain.logo, LogoStatus::NotNeeded);
    assert_eq!(LogoStatus::NotNeeded.text(), "no logo needed");
    let pdf = v.join("ok.pdf");
    std::fs::write(&pdf, a_pdf()).unwrap();
    assert!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &plain, &pdf).unwrap_err().contains("no logo slot"));
}

// spec: TEX-035
#[test]
fn a_department_logo_is_chosen_removed_and_refused_like_the_tu_logo_and_in_a_set_that_needs_none() {
    let v = vault("dept-logo");
    // every set has the slot, one that needs no TU logo too
    let dir = make_set(&v, "plain", &META.replace("logo_file = \"mylogo\"\n", ""), &[("article", MINIMAL_KIND)]);
    let set = || read_set("plain", &dir).unwrap();
    assert_eq!((set().department_logo, set().department_logo_text()), (None, None), "an empty slot says nothing and is no warning");
    let from = v.join("Downloads").join("any name.pdf");
    std::fs::create_dir_all(from.parent().unwrap()).unwrap();
    std::fs::write(&from, a_pdf()).unwrap();
    assert_eq!(choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &from).unwrap(), "department_logo.pdf");
    assert_eq!(std::fs::read(dir.join("logo/department_logo.pdf")).unwrap(), a_pdf());
    assert_eq!(set().department_logo.as_deref(), Some("department_logo.pdf"));
    assert_eq!(set().settings.department_logo.as_deref(), Some("department_logo.pdf"), "recorded in settings.toml");
    assert_eq!(set().settings.logo, None, "the TU logo's setting is not touched");
    assert_eq!(set().department_logo_text().as_deref(), Some("department logo: department_logo.pdf"));
    // the same file again changes nothing and trashes nothing
    choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &from).unwrap();
    assert!(!v.join(".trash").exists());
    // a PNG replaces the PDF, which goes to the vault's trash
    let png = v.join("hrz.png");
    std::fs::write(&png, PNG).unwrap();
    assert_eq!(choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &png).unwrap(), "department_logo.png");
    assert!(!dir.join("logo/department_logo.pdf").exists() && dir.join("logo/department_logo.png").is_file());
    let day = std::fs::read_dir(v.join(".trash")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read(day.join("templates/tex/plain/logo/department_logo.pdf")).unwrap(), a_pdf());
    // the TU logo's slot is another file: choosing one leaves the department logo, and the other way round
    let with_slot = make_set(&v, "mine", META, &[("article", MINIMAL_KIND)]);
    let mine = read_set("mine", &with_slot).unwrap();
    choose_logo(crate::git::TreeGuard::shared_test(), &v, &mine, &from).unwrap();
    choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &read_set("mine", &with_slot).unwrap(), &png).unwrap();
    let both = read_set("mine", &with_slot).unwrap();
    assert_eq!((both.logo.clone(), both.department_logo.as_deref()), (LogoStatus::Present("mylogo.pdf".into()), Some("department_logo.png")));
    // refused: not a PDF or PNG, a folder, too big; the slot stays as it was
    let text = v.join("logo.txt");
    std::fs::write(&text, "not a picture").unwrap();
    assert!(choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &text).unwrap_err().contains("PDF or a PNG"));
    assert!(choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &v.join("missing.pdf")).is_err());
    assert!(choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &v).unwrap_err().contains("not a file"));
    let big = v.join("big.pdf");
    std::fs::write(&big, vec![b'%'; (MAX_LOGO + 1) as usize]).unwrap();
    assert!(choose_department_logo(crate::git::TreeGuard::shared_test(), &v, &set(), &big).unwrap_err().contains("at most 5 MB"));
    assert_eq!(set().department_logo.as_deref(), Some("department_logo.png"));
    // removed: to the vault's trash, the setting cleared
    remove_department_logo(crate::git::TreeGuard::shared_test(), &v, &set()).unwrap();
    assert!(!dir.join("logo/department_logo.png").exists() && set().department_logo.is_none() && set().settings.department_logo.is_none());
    assert_eq!(std::fs::read(day.join("templates/tex/plain/logo/department_logo.png")).unwrap(), PNG);
    remove_department_logo(crate::git::TreeGuard::shared_test(), &v, &set()).unwrap();
}

// spec: TEX-035
#[test]
fn the_tuda_kinds_say_where_their_class_puts_the_department_logo_and_two_have_no_place() {
    let kind = |id: &str| KindManifest::parse(tuda_kinds().iter().find(|(i, _)| *i == id).unwrap().1).unwrap();
    let s = SetSettings::default();
    let lines = |id: &str| kind(id).department_logo_lines(&s);
    // the file's name replaces {department_logo}, and the lines are in expl3's syntax
    assert_eq!(lines("pub"), ["\\ExplSyntaxOn", "\\addTitleBoxLogo*{\\includegraphics[height=\\c_ptxcd_logoheight_dim]{department_logo}}", "\\ExplSyntaxOff"]);
    for id in ["report", "thesis", "phd", "leaflet"] {
        assert_eq!(lines(id), lines("pub"), "{id}: the title box under the TU logo");
    }
    assert!(lines("poster")[1].starts_with("\\seq_gput_right:Nn\\g_ptxcd_title_info_seq{") && lines("poster")[1].contains("{department_logo}}"));
    assert_eq!(lines("sciposter")[1], "\\titlegraphic{\\includegraphics[height=\\c_ptxcd_logoheight_dim]{department_logo}}");
    assert_eq!(lines("beamer")[1], "\\sublogo{\\includegraphics[height=\\c_ptxcd_logoheight_dim]{department_logo}}");
    assert!(lines("letter")[1].starts_with("\\setkomavar{firsthead}{") && lines("letter")[1].contains("\\vspace{5mm}\\includegraphics[height=\\c_ptxcd_logoheight_dim]{department_logo}}}}"));
    for (id, text) in tuda_kinds() {
        let k = KindManifest::parse(text).unwrap();
        let l = k.department_logo_lines(&s);
        if ["announcement", "exercise"].contains(id) {
            assert!(l.is_empty(), "{id}: no place for a second logo");
        } else {
            assert!(l.first().is_some_and(|f| f == "\\ExplSyntaxOn") && l.last().is_some_and(|f| f == "\\ExplSyntaxOff") && !l.iter().any(|x| x.contains("{{") || x.contains("{department_logo}}}}}}")), "{id}: {l:?}");
        }
        // the lines are balanced: every brace they open is closed
        let all = l.join("");
        assert_eq!(all.matches('{').count(), all.matches('}').count(), "{id}");
    }
}

// spec: TEX-035
#[test]
fn the_department_logo_lines_are_written_after_the_preamble_only_when_asked_for_and_the_kind_has_a_place() {
    let s = SetSettings { accent: "9c".into(), ..SetSettings::default() };
    let kind = |id: &str| KindManifest::parse(tuda_kinds().iter().find(|(i, _)| *i == id).unwrap().1).unwrap();
    let with = sample_document(&kind("pub"), &s, true);
    let without = sample_document(&kind("pub"), &s, false);
    assert!(!without.contains("department_logo"), "{without}");
    let at = with.find("\\ExplSyntaxOn\n").unwrap();
    assert!(
        with[..at].ends_with("\\usepackage[autostyle]{csquotes}\n\\DeclareTOCStyleEntries[dynnumwidth]{tocline}{section,subsection,subsubsection}\n")
            && with[at..].starts_with("\\ExplSyntaxOn\n\\addTitleBoxLogo*{\\includegraphics[height=\\c_ptxcd_logoheight_dim]{department_logo}}\n\\ExplSyntaxOff\n\\title"),
        "{with}"
    );
    // a kind without a place does not get one, and a manifest without the key is as before
    assert_eq!(sample_document(&kind("announcement"), &s, true), sample_document(&kind("announcement"), &s, false));
    let bare = KindManifest::parse(MINIMAL_KIND).unwrap();
    assert!(bare.department_logo.is_empty() && sample_document(&bare, &s, true) == sample_document(&bare, &s, false));
    // the settings are filled into the lines like into the others; a line with an empty accent is dropped
    let k = KindManifest::parse(
        r#"name = "x"
mapping = "article"
class = "c"
department_logo = ["\\x{department_logo}-{lang}", "\\a{accent}"]
"#,
    )
    .unwrap();
    assert_eq!(k.department_logo_lines(&s), ["\\xdepartment_logo-en", "\\a9c"]);
    assert_eq!(k.department_logo_lines(&SetSettings::default()), ["\\xdepartment_logo-en"]);
}

#[cfg(unix)]
mod fake {
    use super::*;
    use crate::pdf::tex::compile_tests::fake::{script, Fake};

    /// A LuaLaTeX that records what a compile gives it: the search path (the add-on's helper makes it, EXT-276), what is in each folder of it and a copy of the logo it finds there, and
    /// makes a PDF.
    fn recording_lualatex(f: &Fake) {
        let st = f.state();
        script(
            &f.dir.join("bin"),
            "lualatex",
            &format!(
                "S='{}'\nenv > \"$S/env\"\n: > \"$S/ls\"\nrm -f \"$S/logo-seen.pdf\"\nfor d in $(echo \"$TEXINPUTS\" | tr ':' ' '); do d=${{d%//}}; ls \"$d\" >> \"$S/ls\" 2>/dev/null; if [ -f \"$d/mylogo.pdf\" ]; then cp \"$d/mylogo.pdf\" \"$S/logo-seen.pdf\"; fi; done\nfor l; do last=$l; done\nstem=${{last%.tex}}\ncp \"$last\" \"$S/main.tex\"\necho ok > \"$stem.log\"\necho '%PDF-1.5 fake' > \"$stem.pdf\"",
                st.display()
            ),
        );
    }

    fn texinputs(f: &Fake) -> Vec<PathBuf> {
        let env = f.get("env");
        let v = env.lines().find_map(|l| l.strip_prefix("TEXINPUTS=")).expect("TEXINPUTS");
        std::env::split_paths(v).collect()
    }

    /// The options of a compile with the LaTeX add-on in process, for the TeX of the fake.
    fn through_the_add_on(f: &Fake) -> Options {
        Options { compiler: crate::pdf::tex::test_addon::compiler(&f.dir.join("engine-data"), &f.engine()), ..Options::default() }
    }

    // spec: TEX-007, TEX-026, EXT-276
    #[test]
    fn a_compile_against_a_set_searches_its_tex_and_logo_folders_and_a_missing_logo_is_a_placeholder_next_to_main_tex() {
        let f = Fake::new("set-compile");
        recording_lualatex(&f);
        let v = vault("set-compile");
        let dir = make_set(&v, "mine", META, &[("article", MINIMAL_KIND)]);
        let set = read_set("mine", &dir).unwrap();
        let out = compile_with_set(&set, "\\documentclass{my}", &[("extra.bib", b"@book{}")], &through_the_add_on(&f)).unwrap();
        assert!(out.output.pdf.starts_with(b"%PDF") && out.placeholder_logo);
        let search = texinputs(&f);
        assert!(search.len() == 3 && search[0].ends_with("set/tex") && search[1].ends_with("in") && search[2].as_os_str().is_empty(), "the set's tex folder, the input folder, then TeX's own; no logo folder yet: {search:?}");
        let ls = f.get("ls");
        assert!(ls.lines().any(|l| l == "mylogo.pdf") && ls.lines().any(|l| l == "extra.bib") && ls.lines().any(|l| l == "main.tex"), "{ls}");
        assert_eq!(f.get("main.tex"), "\\documentclass{my}");
        assert_eq!(std::fs::read(f.state().join("logo-seen.pdf")).unwrap(), placeholder_logo_pdf(), "the class finds the placeholder");
        assert!(!dir.join("logo").exists(), "the placeholder is never written into the vault");
        // with a logo in the slot the logo folder is searched and no placeholder is made
        let logo = v.join("l.pdf");
        std::fs::write(&logo, a_pdf()).unwrap();
        choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &logo).unwrap();
        let set = read_set("mine", &dir).unwrap();
        let out = compile_with_set(&set, "x", &[], &through_the_add_on(&f)).unwrap();
        assert!(!out.placeholder_logo);
        let search = texinputs(&f);
        assert!(search.len() == 4 && search[0].ends_with("set/tex") && search[1].ends_with("set/logo") && search[2].ends_with("in"), "{search:?}");
        assert_eq!(std::fs::read(f.state().join("logo-seen.pdf")).unwrap(), a_pdf(), "the real logo is found, no placeholder next to it");
        // a set that needs no logo gets none
        let plain = read_set("mine", &make_set(&v, "plain", &META.replace("logo_file = \"mylogo\"\n", ""), &[])).unwrap();
        assert!(!compile_with_set(&plain, "x", &[], &through_the_add_on(&f)).unwrap().placeholder_logo);
        assert!(!f.get("ls").lines().any(|l| l == "mylogo.pdf"));
        // the files of the set were linked into the folder of the compile and never changed
        assert!(dir.join("tex").is_dir() && dir.join("logo").join("mylogo.pdf").is_file());
    }

    // spec: TEX-026
    #[test]
    fn a_failing_compile_against_a_set_says_why() {
        let f = Fake::new("set-fail");
        f.lualatex();
        f.put("log.last", "! LaTeX Error: File `my.cls' not found.\n");
        f.put("exit", "1");
        let v = vault("set-fail");
        let set = read_set("mine", &make_set(&v, "mine", META, &[])).unwrap();
        let e = compile_with_set(&set, "x", &[], &through_the_add_on(&f)).unwrap_err();
        assert!(e.problems.iter().any(|p| p.text() == "class my is missing" && p.missing.as_deref() == Some("my.cls")), "{e}");
        // names that cannot be written (a main file that exists twice) are errors, not panics
        let e = compile_with_set(&set, "x", &[("main.tex", b"again")], &through_the_add_on(&f)).unwrap_err();
        assert!(e.headline.contains("could not be put together"), "{e}");
    }
}

// spec: TEX-059
#[test]
fn tex_059_the_font_keys_are_read_left_out_while_empty_and_kept_by_the_details_of_the_setup() {
    let v = vault("fontkeys");
    let d = v.join("set");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("settings.toml"), "accent = \"9c\"\nfont = \"Libertinus Serif\"\nfont_sans = \"fonts/Heros-Regular.otf\"\n").unwrap();
    let s = load_settings(&d).unwrap();
    assert_eq!((s.font.as_str(), s.font_sans.as_str(), s.font_mono.as_str()), ("Libertinus Serif", "fonts/Heros-Regular.otf", ""));
    let values = s.fonts();
    assert_eq!((values.text.as_deref(), values.sans.as_deref(), values.mono), (Some("Libertinus Serif"), Some("fonts/Heros-Regular.otf"), None), "an empty key is a missing one");
    // a file the person saved without fonts has no font lines, so a vault without them is not changed
    write_settings(&d, &SetSettings { accent: "9c".into(), ..SetSettings::default() });
    let text = std::fs::read_to_string(d.join("settings.toml")).unwrap();
    assert!(!text.lines().any(|l| l.starts_with("font")), "{text}");
    assert!(text.contains("font_sans and font_mono"), "the comment names the keys: {text}");
    // the keys come back from the file they were saved to
    let with = SetSettings { accent: "9c".into(), font: "A".into(), font_sans: "B".into(), font_mono: "C".into(), ..SetSettings::default() };
    write_settings(&d, &with);
    assert_eq!(load_settings(&d).unwrap(), with);
}

// spec: TEX-109
#[test]
fn tex_109_every_language_has_its_babel_name_code_and_label_and_a_set_can_say_it_and_its_date() {
    let rows = [(Language::En, "english", "en"), (Language::De, "ngerman", "de"), (Language::Fr, "french", "fr"), (Language::Es, "spanish", "es"), (Language::It, "italian", "it"), (Language::Nl, "dutch", "nl")];
    assert_eq!(Language::ALL.len(), rows.len());
    let d = TestDir::new("tex109-lang");
    for (l, babel, code) in rows {
        assert_eq!((l.babel(), l.code()), (babel, code));
        assert!(l.label().ends_with(&format!("({code})")), "{}", l.label());
        std::fs::write(d.join("settings.toml"), format!("language = \"{code}\"\ndate = \"Winter 2026\"\n")).unwrap();
        let s = load_settings(&d).unwrap();
        assert_eq!((s.language, s.date.as_str()), (l, "Winter 2026"));
        write_settings(&d, &s);
        assert_eq!(load_settings(&d).unwrap(), s);
    }
}

// spec: SEC-047, SEC-056, SEC-079
#[test]
fn sec_056_a_linked_logo_folder_or_set_folder_gets_no_logo_and_no_settings() {
    let v = vault("logo-link");
    let behind = vault("logo-link-behind");
    let dir = make_set(&v, "mine", META, &[("article", MINIMAL_KIND)]);
    let set = read_set("mine", &dir).unwrap();
    let from = v.join("Downloads").join("any name.pdf");
    std::fs::create_dir_all(from.parent().unwrap()).unwrap();
    std::fs::write(&from, a_pdf()).unwrap();
    if !crate::test_links::link_dir(&behind, &dir.join("logo")) {
        return;
    }
    assert!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &from).is_err());
    assert_eq!(std::fs::read_dir(&*behind).unwrap().count(), 0, "nothing reached the folder behind the link");
    assert!(change_settings_in(crate::git::TreeGuard::shared_test(), &v, &dir, |_| {}).is_ok(), "the settings file itself is not behind a link");
    let other = vault("logo-link-set");
    let linked_set = other.join(SETS_DIR).join("linked");
    std::fs::create_dir_all(linked_set.parent().unwrap()).unwrap();
    if crate::test_links::link_dir(&behind, &linked_set) {
        assert!(change_settings_in(crate::git::TreeGuard::shared_test(), &other, &linked_set, |_| {}).is_err());
        assert_eq!(std::fs::read_dir(&*behind).unwrap().count(), 0);
    }
}

// ----- settings.toml and the logo of a set, changed while another program saves (DATA-032, TEX-017, TEX-035, #1433) -----

/// A set `mine` in a vault with a PDF to choose as its logo.
fn set_with_logo_file(tag: &str) -> (TestDir, PathBuf, PathBuf) {
    let v = vault(tag);
    let dir = make_set(&v, "mine", META, &[("article", MINIMAL_KIND)]);
    let from = v.join("Downloads").join("any name.pdf");
    std::fs::create_dir_all(from.parent().unwrap()).unwrap();
    std::fs::write(&from, a_pdf()).unwrap();
    (v, dir, from)
}

// spec: DATA-032, TEX-017, TEX-035
#[test]
fn data_032_a_logo_is_recorded_in_what_settings_toml_holds_now_and_not_in_the_copy_the_window_read() {
    let (v, dir, from) = set_with_logo_file("settings-fresh");
    write_settings(&dir, &SetSettings { author: "Ada".into(), ..SetSettings::default() });
    let set = read_set("mine", &dir).unwrap();
    // another program changes the file after the window read the set (a plain edit, no fault needed)
    write_settings(&dir, &SetSettings { author: "Grace".into(), department: "Navy".into(), ..SetSettings::default() });
    // the break: in `choose_logo` write `SetSettings { logo: Some(name.clone()), ..set.settings.clone() }` (the copy of the window): author "Ada" comes back and the department is gone
    choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &from).unwrap();
    let s = load_settings(&dir).unwrap();
    assert_eq!((s.author.as_str(), s.department.as_str(), s.logo.as_deref()), ("Grace", "Navy", Some("mylogo.pdf")));
    // a file that cannot be parsed is an error and stays
    std::fs::write(dir.join("settings.toml"), "accent = [").unwrap();
    // the break: in `change_settings_in` answer a parse error with `SetSettings::default()`: the file is replaced
    let e = change_settings_in(crate::git::TreeGuard::shared_test(), &v, &dir, |s| s.author = "x".into()).unwrap_err();
    assert!(e.contains("settings.toml"), "{e}");
    assert_eq!(std::fs::read_to_string(dir.join("settings.toml")).unwrap(), "accent = [");
}

// spec: DATA-032, TEX-017
#[test]
fn data_032_a_settings_toml_that_another_program_saves_between_the_read_and_the_replace_keeps_its_keys() {
    use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
    for plain in [false, true] {
        let (v, dir, from) = set_with_logo_file(&format!("settings-race-{plain}"));
        if !plain && !shale_fsio::exchange_supported(&dir) {
            continue;
        }
        write_settings(&dir, &SetSettings { author: "Ada".into(), ..SetSettings::default() });
        let set = read_set("mine", &dir).unwrap();
        let theirs = settings_text(&SetSettings { author: "Ada".into(), department: "Navy".into(), ..SetSettings::default() }).unwrap();
        // the break: in `change_settings_in` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_in(vault, &path, new.as_bytes())?` (the unchecked write): "Navy" is gone
        // (the logo is written first, which reads back once in the plain way)
        let armed = their_moments(&dir.join("settings.toml"), &[saves(&theirs)], plain, 1);
        choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &from).unwrap();
        drop(armed);
        let s = load_settings(&dir).unwrap();
        assert_eq!((s.department.as_str(), s.logo.as_deref()), ("Navy", Some("mylogo.pdf")), "plain {plain}");
        assert!(hidden_in(&dir).is_empty() && hidden_in(&dir.join("logo")).is_empty());
    }
    // saved at every try: an error that says nothing was written, their last version stays
    let (v, dir, _) = set_with_logo_file("settings-race-tries");
    if !shale_fsio::exchange_supported(&dir) {
        return;
    }
    write_settings(&dir, &SetSettings::default());
    let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&settings_text(&SetSettings { author: format!("A{i}"), ..SetSettings::default() }).unwrap())).collect();
    // the break: in `change_settings_in` read `for _ in 0..1`, or end the function with `Ok(())` after the loop
    let armed = their_moments(&dir.join("settings.toml"), &theirs, false, 0);
    let e = change_settings_in(crate::git::TreeGuard::shared_test(), &v, &dir, |s| s.department = "x".into()).unwrap_err();
    drop(armed);
    assert!(e.contains("nothing was written"), "{e}");
    assert_eq!(load_settings(&dir).unwrap().author, format!("A{}", crate::vault::NOTE_TRIES - 1));
}

// spec: TEX-035, DATA-032, TEX-007
#[test]
fn data_032_a_logo_file_that_appears_while_the_logo_is_written_goes_to_the_trash_and_the_logo_is_written() {
    use shale_fsio::fault::{self, Fault, Step};
    let (v, dir, from) = set_with_logo_file("logo-race");
    if !shale_fsio::exchange_supported(&dir) {
        return;
    }
    let set = read_set("mine", &dir).unwrap();
    let theirs = dir.join("logo").join("mylogo.pdf");
    // the break: in `put_logo` replace the `write_file_bytes(vault, rel, None, ..)` call by `crate::fsutil::write_atomic_in(vault, &target, &bytes)?`: their logo is overwritten and is in no trash
    let armed = fault::arm(
        Step::ReadBack,
        0,
        Fault::Run(Box::new(move || {
            std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
            std::fs::write(&theirs, b"%PDF-their logo").unwrap();
        })),
    );
    assert_eq!(choose_logo(crate::git::TreeGuard::shared_test(), &v, &set, &from).unwrap(), "mylogo.pdf");
    drop(armed);
    assert_eq!(std::fs::read(dir.join("logo/mylogo.pdf")).unwrap(), a_pdf());
    let day = std::fs::read_dir(v.join(".trash")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read(day.join("templates/tex/mine/logo/mylogo.pdf")).unwrap(), b"%PDF-their logo", "their file is kept in the trash");
}
