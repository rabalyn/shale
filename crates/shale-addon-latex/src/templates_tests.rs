//! Building a template set (EXT-273): sources, docstrip (a fake TeX here; the real one runs in `env_tests.rs` and the host's container tests), the layout of an entry of the catalogue,
//! the check of the proposed folder, cancel, the limits, and what a hostile archive or folder gets. The unpacking itself is `unpack_tests.rs`.

use crate::fake_tests::{exited, Fake, Step};
use crate::templates::*;
use crate::unpack_tests::{listing, tar_entry, tar_gz, z, zip};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{EngineOutcome, LatexOptions, Ran, RanEnding, TemplateAccent, TemplateInput, TemplateRecipe as Recipe, TemplateSource, TemplatesBuild, TemplatesResult, INPUT_FOLDER};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use test_dir::TestDir;

/// The recipes of a test: what the host reads from the add-on's package and sends with the request (the helper has no catalogue of its own).
struct Cat(Vec<Recipe>);

impl Cat {
    /// The request as the host sends it: the recipe of the entry that is named, else the recipes with a signature a set may be recognised as.
    fn send(&self, req: &TemplatesBuild) -> TemplatesBuild {
        let mut req = req.clone();
        match &req.entry {
            Some(id) => req.recipe = self.0.iter().find(|r| &r.id == id).cloned(),
            None => req.known = self.0.iter().filter(|r| r.signature.is_some()).cloned().collect(),
        }
        req
    }
}

fn recipe(id: &str, name: &str) -> Recipe {
    Recipe {
        id: id.into(),
        name: name.into(),
        version: None,
        signature: None,
        version_class: None,
        adapter: false,
        copy: vec![],
        ins: vec![],
        wrappers: vec![],
        kinds: vec![],
        starters: vec![],
        settings: String::new(),
        readme: format!("# {name}\n"),
        packages: vec![],
        logo_file: None,
        accent: None,
    }
}

/// TU Darmstadt: the classes are made by docstrip, and the set is recognised by `tudapub.cls`.
fn tuda() -> Recipe {
    Recipe {
        signature: Some("tudapub.cls".into()),
        version_class: Some("tudapub".into()),
        kinds: vec![("pub".into(), "name = \"Publication\"\n".into()), ("report".into(), "name = \"Report\"\n".into())],
        settings: "accent = \"9c\"\nlanguage = \"en\"\n".into(),
        readme: "# TU Darmstadt\n".into(),
        logo_file: Some("tuda_logo".into()),
        ..recipe("tuda", "TU Darmstadt (tuda-ci)")
    }
}

/// An entry that names what to copy: a made-up university, its archive has no folder around it.
fn uni() -> Recipe {
    Recipe {
        adapter: true,
        copy: vec![["templates".into(), "tex/uni".into()], ["figures/logo.png".into(), "tex/figures/logo.png".into()], ["docs/uni.ins".into(), "tex/gen/uni.ins".into()]],
        ins: vec!["tex/gen/uni.ins".into()],
        wrappers: vec![("uni-wrap.sty".into(), "\\ProvidesPackage{uni-wrap}".into())],
        kinds: vec![("thesis".into(), "name = \"Thesis\"\n".into())],
        starters: vec![("thesis.md".into(), "# Mine\n".into()), ("refs.bib".into(), "@book{a}".into())],
        settings: "accent = \"2\"\n".into(),
        packages: vec!["setspace".into(), "glossaries".into()],
        accent: Some(TemplateAccent { label: "Faculty".into(), options: vec![["1".into(), "One".into()], ["2".into(), "Two".into()]] }),
        ..recipe("uni-test", "Uni Test: Thesis")
    }
}

fn uni_zip() -> Vec<u8> {
    zip(&[z("templates/uni.cls", b"\\ProvidesClass{uni}"), z("templates/sub/uni-extra.sty", b"x"), z("figures/logo.png", b"\x89PNG logo"), z("docs/uni.ins", b"\\input docstrip"), z("docs/uni.dtx", b"sources")])
}

fn tuda_sources(dir: &Path) {
    for (name, text) in [
        ("tex/tuda-ci.ins", "\\input docstrip.tex"),
        ("tex/tuda-ci.dtx", "% the sources"),
        ("tex/tudacolors.def", "\\colors"),
        ("tex/beamerthemeTUDa.sty", "\\theme"),
        ("tex/tuda-a4paper.clo", "\\clo"),
        ("tex/notes.log", "a log"),
        ("examples/DEMO-TUDaPub.tex", "\\documentclass{tudapub}"),
        ("doc/manual.pdf", "%PDF"),
        ("README.md", "# tuda"),
        ("build.lua", "-- build"),
    ] {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

/// A docstrip that makes the classes of tuda-ci.
fn tuda_docstrip() -> Step {
    Box::new(|dir| {
        std::fs::write(dir.join("tudapub.cls"), "\\ProvidesExplClass{tudapub}{2026-06-08}{4.06}{Publications}")?;
        std::fs::write(dir.join("tudaletter.cls"), "x")?;
        std::fs::write(dir.join("tudafonts.sty"), "x")?;
        Ok(exited(0, ""))
    })
}

/// A docstrip that makes the class of the entry.
fn uni_docstrip() -> Step {
    Box::new(|dir| {
        std::fs::write(dir.join("uni-gen.cls"), "\\ProvidesClass{uni-gen}")?;
        Ok(exited(0, ""))
    })
}

struct Setup {
    d: TestDir,
    cancel: Arc<AtomicBool>,
}

impl Setup {
    fn new(tag: &str) -> Setup {
        let d = TestDir::new(&format!("latex-templates-{tag}"));
        std::fs::create_dir_all(d.join("in")).unwrap();
        std::fs::create_dir_all(d.join("out")).unwrap();
        Setup { d, cancel: Arc::new(AtomicBool::new(false)) }
    }

    fn request(&self, input: TemplateInput, entry: Option<&str>, single_root: bool) -> TemplatesBuild {
        TemplatesBuild {
            run: "t1".into(),
            engine: "latex".into(),
            in_dir: self.d.join("in").to_string_lossy().into_owned(),
            out_dir: self.d.join("out").to_string_lossy().into_owned(),
            scratch_dir: self.d.join("scratch").to_string_lossy().into_owned(),
            input,
            entry: entry.map(String::from),
            recipe: None,
            known: vec![],
            source: TemplateSource::Local { path: "/somewhere/templates".into() },
            name: None,
            imported_at: "2026-12-13".into(),
            single_root,
            wall_seconds: 300,
            latex: LatexOptions::new(&self.d.join("bin").to_string_lossy()),
        }
    }

    /// The build of `req` as the host sends it with `cat` (see [`Cat::send`]) and `fake` as the TeX; the steps the build reported.
    fn build(&self, req: &TemplatesBuild, fake: &Fake, cat: &Cat, deadline: Instant) -> (TemplatesResult, Vec<String>) {
        let steps = Mutex::new(Vec::new());
        let progress = |s: &str| steps.lock().unwrap().push(s.to_string());
        let req = &cat.send(req);
        let job = Job { req, programs: fake, cancel: &self.cancel, deadline, progress: &progress };
        let result = build(&job);
        (result, steps.into_inner().unwrap())
    }

    fn run(&self, req: &TemplatesBuild, fake: &Fake, cat: &Cat) -> TemplatesResult {
        self.build(req, fake, cat, Instant::now() + Duration::from_secs(60)).0
    }

    fn set(&self) -> std::path::PathBuf {
        self.d.join("out").join("set")
    }

    fn put_folder(&self, f: impl Fn(&Path)) {
        let dir = self.d.join("in").join(INPUT_FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        f(&dir);
    }
}

fn error_text(r: &TemplatesResult) -> String {
    r.diagnostics.iter().map(|d| d.text.clone()).collect::<Vec<_>>().join("\n")
}

fn no_tex() -> Fake {
    Fake::scripted(vec![])
}

// spec: EXT-273, TEX-112, TEX-006
#[test]
fn ext_273_the_tuda_templates_are_built_with_docstrip_and_laid_out_as_a_set() {
    let s = Setup::new("tuda");
    s.put_folder(tuda_sources);
    let fake = Fake::scripted(vec![tuda_docstrip()]);
    let (r, steps) = s.build(&s.request(TemplateInput::Folder, None, true), &fake, &Cat(vec![tuda()]), Instant::now() + Duration::from_secs(60));
    assert_eq!(r.outcome, EngineOutcome::Done, "{}", error_text(&r));
    let set = r.set.unwrap();
    assert_eq!((set.id.as_str(), set.name.as_str(), set.version.as_deref(), set.logo_needed), ("tuda", "TU Darmstadt (tuda-ci)", Some("4.06"), true));
    assert_eq!(set.kinds, ["pub", "report"]);
    let l = listing(&s.set());
    for want in ["README.md", "set.toml", "settings.toml", "tex/", "tex/tudapub.cls", "tex/tudaletter.cls", "tex/tudafonts.sty", "tex/tudacolors.def", "tex/beamerthemeTUDa.sty", "tex/tuda-a4paper.clo", "kinds/pub.toml", "kinds/report.toml"]
    {
        assert!(l.contains(&want.to_string()), "{want} in {l:?}");
    }
    // sources, logs, examples, docs and build scripts are not part of the set; the logo slot is the person's
    for not in ["tex/tuda-ci.ins", "tex/tuda-ci.dtx", "tex/notes.log", "examples/", "doc/", "build.lua", "logo/"] {
        assert!(!l.iter().any(|n| n.starts_with(not)), "{not} in {l:?}");
    }
    assert_eq!(set.files as usize, l.iter().filter(|n| !n.ends_with('/')).count());
    assert_eq!(set.bytes, l.iter().filter(|n| !n.ends_with('/')).map(|n| std::fs::metadata(s.set().join(n)).unwrap().len()).sum::<u64>());
    // docstrip ran once, on the .ins, in its folder, without a shell escape, with the private environment, and with no search path of a compile
    let runs: Vec<_> = fake.calls().into_iter().filter(|c| c.program != "kpsewhich").collect();
    assert_eq!(runs.len(), 1);
    assert_eq!((runs[0].program.as_str(), runs[0].args.join(" ")), ("lualatex", "-interaction=nonstopmode -halt-on-error -no-shell-escape tuda-ci.ins".to_string()));
    assert_eq!(runs[0].dir, s.d.join("scratch").join("src").join("tex"));
    assert_eq!(runs[0].var("openout_any").as_deref(), Some("p"));
    assert!(runs[0].var("TEXINPUTS").is_none() && runs[0].var("BIBINPUTS").is_none());
    assert!(runs[0].var("TMPDIR").unwrap().starts_with(&*s.d.join("scratch").to_string_lossy()), "temporary files go to the scratch folder");
    // TEX-112: docstrip has a private font cache inside the scratch folder; nothing of it ends up in the set
    let scratch = s.d.join("scratch").to_string_lossy().into_owned();
    let (var, cache) = (runs[0].var("TEXMFVAR").unwrap(), runs[0].var("TEXMFCACHE").unwrap());
    assert_eq!(var, cache, "one private cache for both");
    assert!(var.starts_with(&scratch), "{var} is inside {scratch}");
    for leftover in ["texmf-var", "tmp", "luatex-cache", "docstrip"] {
        assert!(!l.iter().any(|n| n.split('/').any(|part| part == leftover)), "{leftover} in {l:?}");
    }
    assert!(!s.d.join("in").join(INPUT_FOLDER).join("tex/tudapub.cls").exists(), "the input folder is left alone");
    // set.toml
    let meta: toml::Table = toml::from_str(&std::fs::read_to_string(s.set().join("set.toml")).unwrap()).unwrap();
    assert_eq!((meta["name"].as_str(), meta["version"].as_str(), meta["imported_at"].as_str(), meta["logo_file"].as_str()), (Some("TU Darmstadt (tuda-ci)"), Some("4.06"), Some("2026-12-13"), Some("tuda_logo")));
    assert_eq!((meta["source"]["kind"].as_str(), meta["source"]["path"].as_str()), (Some("local"), Some("/somewhere/templates")));
    assert!(meta.get("catalogue").is_none(), "no entry was asked for");
    assert_eq!(std::fs::read_to_string(s.set().join("settings.toml")).unwrap(), "accent = \"9c\"\nlanguage = \"en\"\n");
    assert_eq!(steps, ["Reading the templates", "Making the class files with docstrip"]);
}

// spec: EXT-273, TEX-006
#[test]
fn ext_273_a_zip_and_a_tar_gz_with_a_folder_around_everything_are_built_like_a_folder() {
    let files: [(&str, &[u8]); 4] = [("tuda-ci-4.06/tex/tuda-ci.ins", b"\\input docstrip.tex"), ("tuda-ci-4.06/tex/tuda-ci.dtx", b"x"), ("tuda-ci-4.06/tex/tudacolors.def", b"c"), ("tuda-ci-4.06/examples/e.tex", b"e")];
    let mut zentries = vec![z("tuda-ci-4.06/", b"")];
    zentries.extend(files.iter().map(|(n, d)| z(n, d)));
    let tentries: Vec<Vec<u8>> = files.iter().map(|(n, d)| tar_entry(n, b'0', d)).collect();
    for (archive, bytes) in [("tuda.zip", zip(&zentries)), ("tuda.tar.gz", tar_gz(&tentries))] {
        let s = Setup::new("archive");
        std::fs::write(s.d.join("in").join(archive), bytes).unwrap();
        let r = s.run(&s.request(TemplateInput::Archive { file: archive.into() }, None, true), &Fake::scripted(vec![tuda_docstrip()]), &Cat(vec![tuda()]));
        assert_eq!(r.outcome, EngineOutcome::Done, "{archive}: {}", error_text(&r));
        assert_eq!(r.set.unwrap().id, "tuda", "{archive}");
        assert_eq!(listing(&s.set().join("tex")), ["tudacolors.def", "tudafonts.sty", "tudaletter.cls", "tudapub.cls"], "{archive}");
    }
}

// spec: EXT-273, TEX-006
#[test]
fn ext_273_a_set_without_manifests_has_no_kinds_and_its_name_comes_from_the_source() {
    let s = Setup::new("unknown");
    s.put_folder(|src| {
        std::fs::create_dir_all(src.join("sty/more")).unwrap();
        std::fs::create_dir_all(src.join("examples")).unwrap();
        std::fs::write(src.join("fancy.cls"), "\\ProvidesClass{fancy}").unwrap();
        std::fs::write(src.join("sty/fancy-extra.sty"), "x").unwrap();
        std::fs::write(src.join("sty/more/deep.def"), "x").unwrap();
        std::fs::write(src.join("sty/logo.png"), "png").unwrap();
        std::fs::write(src.join("examples/e.cls"), "no").unwrap();
    });
    let mut req = s.request(TemplateInput::Folder, None, true);
    req.name = Some("My Fancy Templates.git".into());
    // no TeX is needed: the class file is there
    let r = s.run(&req, &no_tex(), &Cat(vec![]));
    assert_eq!(r.outcome, EngineOutcome::Done, "{}", error_text(&r));
    let set = r.set.unwrap();
    assert_eq!((set.id.as_str(), set.name.as_str(), set.kinds.len(), set.version.clone(), set.logo_needed), ("my-fancy-templates", "My Fancy Templates", 0, None, false));
    assert_eq!(listing(&s.set()), ["README.md", "set.toml", "tex/", "tex/fancy.cls", "tex/sty/", "tex/sty/fancy-extra.sty", "tex/sty/more/", "tex/sty/more/deep.def"], "the examples and the logo picture are left out");
    assert!(std::fs::read_to_string(s.set().join("README.md")).unwrap().contains("kinds/<kind>.toml"));
    assert_eq!(id_from("Tuda_Latex Templates.zip"), "tuda_latex-templates");
    assert_eq!(id_from("..."), "templates");
    assert_eq!(strip_archive_ext("a.tar.gz"), "a");
}

// spec: EXT-273, TEX-110
#[test]
fn ext_273_plain_templates_without_class_or_package_are_built_with_the_images_they_name() {
    let s = Setup::new("plain");
    s.put_folder(|src| {
        let put = |rel: &str, bytes: &[u8]| {
            let path = src.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        put("main.tex", b"\\graphicspath{{img/}}\n\\includegraphics[width=3cm]{hsh/Logo}\n\\includegraphics*{pic.png}\n\\includegraphics{sub/../secret.png}\n\\includegraphics{/etc/hostname}\n\\includegraphics{\\macro}\n");
        put("hsh/Logo.pdf", b"%PDF-1.4");
        put("img/pic.png", b"png");
        put("img/unused.png", b"png");
        put("secret.png", b"png");
    });
    let r = s.run(&s.request(TemplateInput::Folder, None, true), &no_tex(), &Cat(vec![]));
    assert_eq!(r.outcome, EngineOutcome::Done, "{}", error_text(&r));
    let tex = s.set().join("tex");
    assert!(tex.join("main.tex").is_file(), "the .tex file is the template");
    assert!(tex.join("hsh").join("Logo.pdf").is_file(), "a name without extension finds its file");
    assert!(tex.join("img").join("pic.png").is_file(), "a name is also looked up in the folders of \\graphicspath");
    assert!(!tex.join("img").join("unused.png").exists(), "an image that nothing names is left out");
    assert!(!tex.join("secret.png").exists(), "a name with .. is not followed");
    // nothing .tex, .cls or .sty at all is refused
    let empty = Setup::new("plain-none");
    empty.put_folder(|src| std::fs::write(src.join("readme.md"), b"x").unwrap());
    let r = empty.run(&empty.request(TemplateInput::Folder, None, true), &no_tex(), &Cat(vec![]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(error_text(&r).contains("no class or package files"), "{}", error_text(&r));
}

// spec: EXT-273
#[test]
fn ext_273_the_graphics_a_template_names_are_read_from_its_text() {
    let (names, dirs) = graphics_names("\\includegraphics[width=2cm]{a/b}\\includegraphics*{c.png}\\includegraphics{ d }\n\\graphicspath{{img/}{more/img/}}");
    assert_eq!(names, ["a/b", "c.png", "d"]);
    assert_eq!(dirs, ["img/", "more/img/"]);
    assert_eq!(graphics_names("no pictures here"), (vec![], vec![]));
}

// spec: EXT-273, TEX-081
#[test]
fn ext_273_an_entry_is_copied_wrapped_and_its_ins_files_are_run_with_pdftex() {
    let s = Setup::new("entry");
    std::fs::write(s.d.join("in").join("templates.zip"), uni_zip()).unwrap();
    let fake = Fake::scripted(vec![uni_docstrip()]);
    let mut req = s.request(TemplateInput::Archive { file: "templates.zip".into() }, Some("uni-test"), false);
    req.source = TemplateSource::Archive { url: "https://example.org/uni.zip".into(), sha256: "ab".repeat(32) };
    let r = s.run(&req, &fake, &Cat(vec![uni()]));
    assert_eq!(r.outcome, EngineOutcome::Done, "{}", error_text(&r));
    let set = r.set.unwrap();
    assert_eq!(
        (set.id.as_str(), set.name.as_str(), set.kinds.clone(), set.version, set.logo_needed, set.packages),
        ("uni-test", "Uni Test: Thesis", vec!["thesis".to_string()], None, false, vec!["setspace".to_string(), "glossaries".to_string()])
    );
    let l = listing(&s.set());
    for want in [
        "README.md",
        "set.toml",
        "settings.toml",
        "kinds/thesis.toml",
        "tex/uni-wrap.sty",
        "tex/uni/uni.cls",
        "tex/uni/sub/uni-extra.sty",
        "tex/figures/logo.png",
        "tex/gen/uni.ins",
        "tex/gen/uni-gen.cls",
        "starters/thesis.md",
        "starters/refs.bib",
    ] {
        assert!(l.contains(&want.to_string()), "{want} in {l:?}");
    }
    for not in ["tex/gen/uni.dtx", "tex/docs", "logo/"] {
        assert!(!l.iter().any(|n| n.starts_with(not)), "{not} is not copied: {l:?}");
    }
    assert_eq!(std::fs::read(s.set().join("tex/figures/logo.png")).unwrap(), b"\x89PNG logo", "an image is copied as it is");
    let runs: Vec<_> = fake.calls().into_iter().filter(|c| c.program != "kpsewhich").collect();
    assert_eq!((runs.len(), runs[0].program.as_str(), runs[0].args.join(" ")), (1, "pdftex", "-interaction=nonstopmode -halt-on-error -no-shell-escape uni.ins".to_string()));
    assert_eq!(runs[0].dir, s.set().join("tex").join("gen"), "docstrip ran in the folder of the .ins");
    let meta: toml::Table = toml::from_str(&std::fs::read_to_string(s.set().join("set.toml")).unwrap()).unwrap();
    assert_eq!(meta["catalogue"].as_str(), Some("uni-test"));
    assert_eq!(meta["packages"].as_array().unwrap().len(), 2);
    assert_eq!(meta["accent"]["label"].as_str(), Some("Faculty"));
    assert_eq!(meta["accent"]["options"].as_array().unwrap().len(), 2, "the choices are written, not only the label");
    assert_eq!((meta["source"]["kind"].as_str(), meta["source"]["url"].as_str()), (Some("archive"), Some("https://example.org/uni.zip")));
    assert!(std::fs::read_to_string(s.set().join("README.md")).unwrap().contains("Uni Test"));
}

// spec: EXT-273, TEX-081
#[test]
fn ext_273_an_entry_without_copy_finds_its_class_files_and_a_tex_live_entry_needs_no_archive() {
    // like tuda-ci: only .dtx and .ins in the archive, the class files are made and found; the version is read from the class the entry names
    let s = Setup::new("find");
    s.put_folder(tuda_sources);
    let found = Recipe { version: Some("abc1234".into()), ..tuda() };
    let r = s.run(&s.request(TemplateInput::Folder, Some("tuda"), true), &Fake::scripted(vec![tuda_docstrip()]), &Cat(vec![found.clone()]));
    let set = r.set.unwrap();
    assert_eq!((set.version.as_deref(), set.logo_needed), (Some("4.06"), true));
    let meta: toml::Table = toml::from_str(&std::fs::read_to_string(s.set().join("set.toml")).unwrap()).unwrap();
    assert_eq!(meta["catalogue"].as_str(), Some("tuda"), "the entry that was asked for is named");
    // a class that says no version: the pinned one
    let s = Setup::new("find-pinned");
    s.put_folder(|dir| std::fs::write(dir.join("a.cls"), "\\ProvidesClass{x}").unwrap());
    let pinned = Recipe { signature: Some("a.cls".into()), version_class: Some("tudapub".into()), ..found };
    let r = s.run(&s.request(TemplateInput::Folder, Some("tuda"), true), &no_tex(), &Cat(vec![pinned]));
    assert_eq!(r.set.unwrap().version.as_deref(), Some("abc1234"));
    // a TeX Live package: nothing to fetch, only the wrapper and the kinds
    let s = Setup::new("texlive");
    let tl = Recipe { adapter: true, ..recipe("mitthesis", "MIT thesis") };
    let tl = Recipe { wrappers: vec![("mit.sty".into(), "x".into())], kinds: vec![("thesis".into(), "name = \"T\"\n".into())], ..tl };
    let r = s.run(&s.request(TemplateInput::Empty, Some("mitthesis"), false), &no_tex(), &Cat(vec![tl]));
    assert_eq!(r.outcome, EngineOutcome::Done, "{}", error_text(&r));
    assert_eq!(listing(&s.set()), ["README.md", "kinds/", "kinds/thesis.toml", "set.toml", "settings.toml", "tex/", "tex/mit.sty"]);
}

// spec: EXT-273, TEX-081
#[test]
fn ext_273_an_entry_that_cannot_be_laid_out_fails_and_says_why() {
    let fails = |tag: &str, recipe: Recipe, fake: &Fake| -> String {
        let s = Setup::new(tag);
        std::fs::write(s.d.join("in").join("t.zip"), uni_zip()).unwrap();
        let r = s.run(&s.request(TemplateInput::Archive { file: "t.zip".into() }, Some("uni-test"), false), fake, &Cat(vec![recipe]));
        assert_eq!((r.outcome.clone(), r.set.is_none()), (EngineOutcome::Failed, true), "{r:?}");
        error_text(&r)
    };
    // a path that is not in the archive
    let e = fails("none", Recipe { copy: vec![["templates/none.cls".into(), "tex/none.cls".into()]], ..uni() }, &no_tex());
    assert!(e.contains("templates/none.cls is not in the templates of “Uni Test: Thesis”"), "{e}");
    // an .ins that is not in the set, and no TeX where one is needed
    let e = fails("other", Recipe { ins: vec!["tex/gen/other.ins".into()], ..uni() }, &no_tex());
    assert!(e.contains("tex/gen/other.ins cannot be run through docstrip"), "{e}");
    let e = fails("notex", uni(), &no_tex());
    assert!(e.contains("docstrip could not be started"), "{e}");
    // a docstrip that fails: the end of its output is the message
    let e = fails("exit", uni(), &Fake::always(Box::new(|_| Ok(exited(1, "line one\npdftex says: bad\n")))));
    assert!(e.contains("docstrip on uni.ins failed") && e.contains("pdftex says: bad"), "{e}");
    // a wrapper that clashes with a file of the archive
    let e = fails("clash", Recipe { copy: vec![["templates".into(), "tex".into()]], ins: vec![], wrappers: vec![("uni.cls".into(), "x".into())], ..uni() }, &no_tex());
    assert!(e.contains("uni.cls could not be written"), "{e}");
    // a copy that leaves the places a set may have files in: the check of the proposed folder refuses it
    let e = fails("place", Recipe { copy: vec![["templates".into(), "evil".into()]], ins: vec![], ..uni() }, &no_tex());
    assert!(e.contains("evil/uni.cls") && e.contains("the set was not built"), "{e}");
    // an entry the request names without its recipe is not a request (the server checks it before a build)
    let s = Setup::new("unknown-entry");
    let req = Cat(vec![]).send(&s.request(TemplateInput::Empty, Some("nope"), false));
    assert!(req.recipe.is_none() && req.validate().unwrap_err().to_string().contains("recipe"));
}

// spec: EXT-273
#[test]
fn ext_273_a_set_is_recognised_from_the_recipes_the_request_carries_and_the_first_signature_in_tex_wins() {
    // the set has `tudapub.cls`: the second candidate has a signature that is not there, the first one is
    let s = Setup::new("recognise");
    s.put_folder(tuda_sources);
    let other = Recipe { signature: Some("nothing-here.cls".into()), ..recipe("other", "Other") };
    let r = s.run(&s.request(TemplateInput::Folder, None, true), &Fake::scripted(vec![tuda_docstrip()]), &Cat(vec![other.clone(), tuda()]));
    assert_eq!(r.set.unwrap().id, "tuda");
    // no candidate matches: the set is discovered, with no kinds and no settings
    let s = Setup::new("recognise-none");
    s.put_folder(tuda_sources);
    let r = s.run(&s.request(TemplateInput::Folder, None, true), &Fake::scripted(vec![tuda_docstrip()]), &Cat(vec![other]));
    let set = r.set.unwrap();
    assert_eq!((set.id.as_str(), set.kinds.len(), s.set().join("settings.toml").exists()), ("templates", 0, false));
}

// spec: EXT-273, TEX-006
#[test]
fn ext_273_a_hostile_archive_a_missing_archive_and_a_linked_folder_fail_without_a_set() {
    let s = Setup::new("hostile");
    std::fs::write(s.d.join("in").join("evil.zip"), zip(&[z("pkg/a.cls", b"x"), z("pkg/../../escape.cls", b"evil")])).unwrap();
    let r = s.run(&s.request(TemplateInput::Archive { file: "evil.zip".into() }, None, true), &no_tex(), &Cat(vec![]));
    assert!(error_text(&r).contains("climbs out"), "{}", error_text(&r));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(!s.d.join("escape.cls").exists() && !s.d.parent().unwrap().join("escape.cls").exists());
    assert!(!s.set().exists(), "no folder for the set was made");
    std::fs::write(s.d.join("in").join("empty.zip"), zip(&[z("pkg/readme.md", b"nothing here")])).unwrap();
    let r = s.run(&s.request(TemplateInput::Archive { file: "empty.zip".into() }, None, true), &no_tex(), &Cat(vec![]));
    assert!(error_text(&r).contains("no class or package files"), "{}", error_text(&r));
    assert!(!r.broken_archive, "an archive that reads is not a broken one");
    // an archive that is cut off, or no archive at all, is the broken kind: the host may fetch another copy; one that is refused for what it holds is not
    let good = zip(&[z("pkg/a.cls", b"x")]);
    for (name, bytes) in [("cut.zip", good[..good.len() / 2].to_vec()), ("page.zip", b"<html>404</html>".to_vec())] {
        std::fs::write(s.d.join("in").join(name), bytes).unwrap();
        let r = s.run(&s.request(TemplateInput::Archive { file: name.into() }, None, true), &no_tex(), &Cat(vec![]));
        assert_eq!((r.outcome.clone(), r.broken_archive, r.set.is_none()), (EngineOutcome::Failed, true, true), "{name}: {r:?}");
        r.validate().unwrap();
    }
    let r = s.run(&s.request(TemplateInput::Archive { file: "evil.zip".into() }, None, true), &no_tex(), &Cat(vec![]));
    assert_eq!((r.outcome.clone(), r.broken_archive), (EngineOutcome::Failed, false), "a refused archive is not a broken one");
    let r = Setup::new("hostile-missing");
    let res = r.run(&r.request(TemplateInput::Archive { file: "missing.zip".into() }, None, true), &no_tex(), &Cat(vec![]));
    assert!(error_text(&res).contains("cannot be read"), "{}", error_text(&res));
    // a folder, not an archive, is no folder
    let res = r.run(&r.request(TemplateInput::Folder, None, true), &no_tex(), &Cat(vec![]));
    assert_eq!(res.outcome, EngineOutcome::Failed);
    #[cfg(unix)]
    {
        let l = Setup::new("hostile-link");
        l.put_folder(|dir| {
            std::fs::write(dir.join("a.cls"), "x").unwrap();
            std::os::unix::fs::symlink("/etc/passwd", dir.join("evil.sty")).unwrap();
        });
        let res = l.run(&l.request(TemplateInput::Folder, None, true), &no_tex(), &Cat(vec![]));
        assert!(error_text(&res).contains("link or a special file"), "{}", error_text(&res));
    }
    // an input or output folder that is not one
    let bad = Setup::new("hostile-dirs");
    let mut req = bad.request(TemplateInput::Empty, None, false);
    req.in_dir = bad.d.join("nope").to_string_lossy().into_owned();
    assert!(error_text(&bad.run(&req, &no_tex(), &Cat(vec![]))).contains("input folder is not a folder"));
    // a .ins with a name that cannot go on a command line
    let odd = Setup::new("hostile-ins");
    odd.put_folder(|dir| std::fs::write(dir.join("-x.ins"), "x").unwrap());
    let res = odd.run(&odd.request(TemplateInput::Folder, None, true), &no_tex(), &Cat(vec![]));
    assert!(error_text(&res).contains("an odd file name"), "{}", error_text(&res));
}

// spec: EXT-273, TEX-006
#[test]
fn ext_273_cancel_and_the_time_limit_stop_docstrip_and_leave_no_set_behind() {
    // the cancel flag is set while docstrip runs
    let s = Setup::new("cancel");
    s.put_folder(tuda_sources);
    let flag = Arc::clone(&s.cancel);
    let fake = Fake::always(Box::new(move |_| {
        flag.store(true, Ordering::SeqCst);
        Ok(exited(1, "killed"))
    }));
    let r = s.run(&s.request(TemplateInput::Folder, None, true), &fake, &Cat(vec![tuda()]));
    assert_eq!(r.outcome, EngineOutcome::Cancelled);
    assert!(r.set.is_none());
    // a cancel before anything runs: no program is started
    let s = Setup::new("cancel-early");
    s.put_folder(tuda_sources);
    s.cancel.store(true, Ordering::SeqCst);
    let fake = Fake::scripted(vec![tuda_docstrip()]);
    assert_eq!(s.run(&s.request(TemplateInput::Folder, None, true), &fake, &Cat(vec![tuda()])).outcome, EngineOutcome::Cancelled);
    assert!(fake.programs().is_empty());
    // a docstrip that runs too long
    let s = Setup::new("timeout");
    s.put_folder(tuda_sources);
    let fake = Fake::always(Box::new(|_| Ok(Ran { ending: RanEnding::TimedOut, tail: String::new() })));
    let r = s.run(&s.request(TemplateInput::Folder, None, true), &fake, &Cat(vec![tuda()]));
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(error_text(&r).contains("took more than"), "{}", error_text(&r));
    // the wall time of the build is over before docstrip starts: it is not started
    let s = Setup::new("deadline");
    s.put_folder(tuda_sources);
    let fake = Fake::scripted(vec![tuda_docstrip()]);
    let (r, _) = s.build(&s.request(TemplateInput::Folder, None, true), &fake, &Cat(vec![tuda()]), Instant::now());
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(fake.programs().is_empty());
    // one run of docstrip gets at most the limit of one run, and never more than is left
    let s = Setup::new("limit");
    s.put_folder(tuda_sources);
    let fake = Fake::scripted(vec![tuda_docstrip()]);
    let mut req = s.request(TemplateInput::Folder, None, true);
    req.latex.run_seconds = Some(7);
    s.run(&req, &fake, &Cat(vec![tuda()]));
    assert_eq!(fake.calls().into_iter().find(|c| c.program == "lualatex").unwrap().limit, Duration::from_secs(7));
}

// spec: EXT-273
#[test]
fn ext_273_the_summary_counts_the_files_and_a_name_a_set_may_not_have_is_not_proposed() {
    let s = Setup::new("check");
    s.put_folder(|dir| {
        std::fs::write(dir.join("a.cls"), "x").unwrap();
        std::fs::write(dir.join("b.sty"), "x").unwrap();
    });
    let r = s.run(&s.request(TemplateInput::Folder, None, true), &no_tex(), &Cat(vec![]));
    assert_eq!(r.outcome, EngineOutcome::Done);
    assert_eq!(r.set.unwrap().files, 4, "two class files, set.toml and the README");
    // the folder is the person's, not an archive: a name the unpacker would have refused is caught by the check of the proposed folder
    let own = Setup::new("check-name");
    own.put_folder(|dir| {
        std::fs::write(dir.join("a.cls"), "x").unwrap();
        std::fs::write(dir.join("b.cls "), "x").unwrap();
    });
    let r = own.run(&own.request(TemplateInput::Folder, None, true), &no_tex(), &Cat(vec![]));
    // (Windows cannot hold a name with a trailing space: the file is made without it there)
    assert!(r.outcome == EngineOutcome::Done || error_text(&r).contains("the set was not built"), "{}", error_text(&r));
}
