//! Importing template sets (TEX-006, TEX-081, EXT-273, EXT-274): the sources (the download and its checksum, the person's file or folder), what the helper is given, what the host
//! checks of what the helper proposes, the placing in the vault, a re-import that keeps the person's files, cancel and failure that leave the vault as it was. The helper is the
//! test engine of `extension/engine/testkit.rs` that proposes a set; the building itself (unpacking, docstrip, the layout) is tested in the LaTeX add-on's crate
//! (`crates/shale-addon-latex/src/templates_tests.rs`). The env tests (`sets_env_tests.rs`, `setup_env_tests.rs`) run the add-on's real helper in process with the container's TeX
//! ([`real_helper`]).

use super::import::*;
use std::path::Path;

/// The LaTeX add-on's helper run in process, whose programs run through the test wrapper of `engine` (the TeX of the container, `tex-env.sh exec`), as a ticket for the import.
/// `work` is the folder the container mounts: the run's folders are made below it.
pub(super) fn real_helper(work: &Path, engine: &super::engine::Engine) -> crate::extension::engine::call::Ticket {
    use crate::extension::engine::folder::InputFolder;
    use crate::extension::engine::testkit::latex_engine;
    use crate::extension::launch::InProcessPipes;
    use shale_source_protocol::{LatexOptions, Programs, Ran, RanEnding};
    use std::ffi::OsString;
    use std::sync::Arc;
    use std::time::Duration;

    /// Programs that run through the wrapper command.
    struct Wrapped(Vec<String>);

    impl Programs for Wrapped {
        fn run(&self, program: &str, args: &[OsString], dir: &Path, env: &[(OsString, OsString)], limit: Duration, cancel: &std::sync::atomic::AtomicBool) -> std::io::Result<Ran> {
            let mut cmd = std::process::Command::new(&self.0[0]);
            cmd.args(&self.0[1..]).arg(program).args(args).envs(env.iter().map(|(k, v)| (k, v))).current_dir(dir);
            let run = crate::proc_run::run(cmd, limit, Some(cancel), |_| {})?;
            let ending = match run.ending {
                crate::proc_run::Ending::Exited(code) => RanEnding::Exited(code),
                crate::proc_run::Ending::TimedOut => RanEnding::TimedOut,
                crate::proc_run::Ending::Cancelled => RanEnding::Cancelled,
            };
            Ok(Ran { ending, tail: run.tail_text() })
        }
    }

    let wrapper = engine.wrapper.clone();
    let launcher = InProcessPipes::new(move |reader, writer| {
        let wrapper = wrapper.clone();
        let _ = shale_addon_latex::server::serve_with(reader, writer, Arc::new(move |_| Box::new(Wrapped(wrapper.clone())) as Box<dyn Programs>));
    });
    let folder = InputFolder::create(work).and_then(InputFolder::with_scratch).unwrap_or_else(|e| panic!("the folder for the build could not be made ({e})"));
    // (the wrapper starts the programs: the folder of the TeX programs is not looked at)
    let latex = LatexOptions::new(&std::env::temp_dir().display().to_string());
    crate::extension::engine::call::Ticket::new(latex_engine(1200, 100, 1 << 20), folder, Box::new(launcher)).with_latex(latex)
}

mod helper {
    use super::super::install::Handle;
    use super::super::sets::{scan, Language, LogoStatus};
    use super::super::sets_tests::vault;
    use super::*;
    use crate::extension::engine::call::Ticket;
    use crate::extension::engine::folder::InputFolder;
    use crate::extension::engine::templates_tests::{answering, done_value, good_files, summary_of, KIND};
    use crate::extension::engine::testkit::{latex_engine, launcher as fake, Act, Script, Seen};
    use crate::git::TreeLock;
    use crate::unpack_tests::{tar_entry, tar_gz, z, zip};
    use serde_json::json;
    use shale_source_protocol::{LatexOptions, TemplateInput, TemplateSource, TemplatesResult, INPUT_FOLDER};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    /// Every file below `dir`, relative, sorted, folders with a trailing `/`.
    fn listing(dir: &Path) -> Vec<String> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
            let mut es: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
            es.sort_by_key(|e| e.file_name());
            for e in es {
                let rel = e.path().strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                if e.path().is_dir() {
                    out.push(format!("{rel}/"));
                    walk(base, &e.path(), out);
                } else {
                    out.push(rel);
                }
            }
        }
        let mut out = vec![];
        walk(dir, dir, &mut out);
        out
    }

    /// A ticket whose helper is the test engine with `script`; its folders are below the returned folder, which stays until the test ends.
    fn with_script(tag: &str, script: Script) -> (Ticket, Arc<Seen>, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("imp-{tag}-data"));
        let folder = InputFolder::create(&dir.join("data")).unwrap().with_scratch().unwrap();
        let (launcher, seen) = fake(script);
        let latex = LatexOptions::new(&dir.join("tex-bin").display().to_string());
        (Ticket::new(latex_engine(600, 100, 1 << 20), folder, launcher).with_latex(latex), seen, dir)
    }

    /// A helper that proposes the good set of the tests.
    fn proposing(tag: &str) -> (Ticket, Arc<Seen>, test_dir::TestDir) {
        with_script(tag, answering(done_value(summary_of(&good_files())), good_files()))
    }

    fn request(vault: &Path, what: What, helper: Option<Ticket>) -> Request {
        requests(vault, what, helper.into_iter().collect())
    }

    /// A request with one ticket per try (the newest tuda-ci from CTAN is fetched again from another mirror when the helper cannot read the archive of the first).
    fn requests(vault: &Path, what: What, helpers: Vec<Ticket>) -> Request {
        Request { vault: vault.to_path_buf(), what, helpers, tree: TreeLock::default(), tree_wait: Duration::from_millis(200) }
    }

    fn run(req: Request) -> Result<Imported, String> {
        import(req, &Handle::default(), &|| {})
    }

    fn unchanged(before: &[String], v: &Path) {
        assert_eq!(listing(v), before, "the vault is as it was");
    }

    fn good_imported() -> Imported {
        Imported { id: "uni-test".into(), name: "Uni Test".into(), version: None, kinds: 1, replaced: false, logo_needed: false, packages: vec![] }
    }

    /// The templates of a person's folder.
    fn folder_of_templates(tag: &str) -> test_dir::TestDir {
        let d = vault(tag);
        std::fs::create_dir_all(d.join("tex")).unwrap();
        std::fs::write(d.join("uni.cls"), "\\ProvidesClass{uni}").unwrap();
        std::fs::write(d.join("tex/extra.sty"), "x").unwrap();
        d
    }

    // spec: TEX-006, EXT-274
    #[test]
    fn the_set_the_helper_proposes_is_checked_and_laid_out_in_the_vault() {
        let (ticket, seen, _data) = proposing("folder");
        let src = folder_of_templates("imp-folder-src");
        let v = vault("imp-folder");
        let got = run(request(&v, What::Local(src.to_path_buf()), Some(ticket))).unwrap();
        assert_eq!(got, good_imported());
        let dir = v.join("templates/tex/uni-test");
        assert_eq!(listing(&dir), ["README.md", "kinds/", "kinds/thesis.toml", "set.toml", "settings.toml", "starters/", "starters/thesis.md", "tex/", "tex/img/", "tex/img/logo.png", "tex/uni.cls"]);
        // the helper was given the person's folder, hard-linked into its input folder, and was told where it came from
        let asked = seen.templates.lock().unwrap().clone().expect("templates/build came");
        assert_eq!(asked.input, TemplateInput::Folder);
        assert_eq!((asked.entry, asked.single_root, asked.imported_at), (None, false, crate::today::today_string()));
        // the helper has no catalogue: a set that is no entry gets the recipes it may be recognised as (the entries with a signature), the first being TU Darmstadt
        assert_eq!(asked.recipe, None);
        assert_eq!(asked.known.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["tuda"]);
        assert_eq!(asked.known[0].signature.as_deref(), Some("tudapub.cls"));
        assert_eq!(asked.source, TemplateSource::Local { path: src.to_string_lossy().into_owned() });
        assert_eq!(asked.name, src.file_name().map(|n| n.to_string_lossy().into_owned()));
        assert_eq!(seen.input.lock().unwrap().as_slice(), [format!("{INPUT_FOLDER}/tex/extra.sty"), format!("{INPUT_FOLDER}/uni.cls")]);
        assert!(!src.join("README.md").exists(), "the source folder is left alone");
        // what was written is a set the app reads
        let found = scan(&v);
        let s = found[0].info.as_ref().unwrap();
        assert_eq!((s.meta.name.as_str(), s.kinds.len(), s.problems.len(), &s.logo), ("Uni Test", 1, 0, &LogoStatus::NotNeeded));
        assert!(got.notice().contains("imported: 1 document kinds"), "{}", got.notice());
        // nothing is left in the folder of the sets, and the run's folders are gone
        assert_eq!(std::fs::read_dir(v.join("templates/tex")).unwrap().count(), 1);
    }

    // spec: TEX-006, EXT-273
    #[test]
    fn a_zip_and_a_tar_gz_of_the_person_go_to_the_helper_as_the_archive_and_are_not_read_by_the_host() {
        let dl = vault("imp-zip-dl");
        std::fs::write(dl.join("tuda.zip"), zip(&[z("tuda-ci-4.06/tex/a.cls", b"x")])).unwrap();
        std::fs::write(dl.join("tuda.tar.gz"), tar_gz(&[tar_entry("tuda-ci-4.06/tex/a.cls", b'0', b"x")])).unwrap();
        // not even an archive: the host does not look inside (the helper says what is wrong with it)
        std::fs::write(dl.join("junk.zip"), b"not an archive at all").unwrap();
        for archive in ["tuda.zip", "tuda.tar.gz", "junk.zip"] {
            let (ticket, seen, _data) = proposing("zip");
            let v = vault("imp-zip");
            run(request(&v, What::Local(dl.join(archive)), Some(ticket))).unwrap_or_else(|e| panic!("{archive}: {e}"));
            let asked = seen.templates.lock().unwrap().clone().unwrap();
            assert_eq!((asked.input, asked.single_root), (TemplateInput::Archive { file: "archive".into() }, true), "{archive}");
            assert_eq!(seen.input.lock().unwrap().as_slice(), ["archive"], "{archive}");
        }
    }

    // spec: TEX-006, TEX-035, EXT-274
    #[test]
    fn a_re_import_updates_the_files_keeps_settings_and_logo_and_trashes_the_old_set() {
        let src = folder_of_templates("imp-again-src");
        let v = vault("imp-again");
        let (first, _, _d1) = proposing("again-1");
        assert!(!run(request(&v, What::Local(src.to_path_buf()), Some(first))).unwrap().replaced);
        let dir = v.join("templates/tex/uni-test");
        // the person's work: settings, a logo, a changed kind, a changed class file
        let mine = "accent = \"3b\"\nlanguage = \"de\"\ndepartment = \"Mathematik\"\nlogo = \"uni_logo.pdf\"\ndepartment_logo = \"department_logo.png\"\n# my note\n";
        std::fs::write(dir.join("settings.toml"), mine).unwrap();
        std::fs::create_dir_all(dir.join("logo")).unwrap();
        std::fs::write(dir.join("logo/uni_logo.pdf"), "my logo").unwrap();
        std::fs::write(dir.join("logo/department_logo.png"), "my department logo").unwrap();
        std::fs::write(dir.join("kinds/thesis.toml"), format!("# edited by hand\n{KIND}")).unwrap();
        std::fs::write(dir.join("tex/uni.cls"), "edited class").unwrap();
        let (second, _, _d2) = proposing("again-2");
        let got = run(request(&v, What::Local(src.to_path_buf()), Some(second))).unwrap();
        assert!(got.replaced && got.kinds == 1, "{got:?}");
        assert!(got.notice().contains("updated") && got.notice().contains("settings and logo were kept"), "{}", got.notice());
        assert_eq!(std::fs::read_to_string(dir.join("settings.toml")).unwrap(), mine, "settings.toml is kept byte for byte");
        assert_eq!(std::fs::read(dir.join("logo/uni_logo.pdf")).unwrap(), b"my logo");
        assert_eq!(std::fs::read(dir.join("logo/department_logo.png")).unwrap(), b"my department logo");
        assert_eq!(std::fs::read_to_string(dir.join("tex/uni.cls")).unwrap(), "\\ProvidesClass{uni}", "the files are the new ones");
        assert!(!std::fs::read_to_string(dir.join("kinds/thesis.toml")).unwrap().contains("edited by hand"), "the proposed kinds are back");
        // the old set, with the hand edits, is in the trash and nothing is lost
        let day = std::fs::read_dir(v.join(".trash")).unwrap().next().unwrap().unwrap().path();
        let old = day.join("templates/tex/uni-test");
        assert!(std::fs::read_to_string(old.join("kinds/thesis.toml")).unwrap().contains("edited by hand"));
        assert_eq!(std::fs::read_to_string(old.join("tex/uni.cls")).unwrap(), "edited class");
        assert_eq!(std::fs::read(old.join("logo/uni_logo.pdf")).unwrap(), b"my logo");
        assert_eq!(std::fs::read_dir(v.join("templates/tex")).unwrap().count(), 1, "no staging folder is left");
        // a second update the same day does not replace what is in the trash
        let (third, _, _d3) = proposing("again-3");
        run(request(&v, What::Local(src.to_path_buf()), Some(third))).unwrap();
        assert!(day.join("templates/tex/uni-test (2)").is_dir() && old.is_dir());
    }

    // spec: TEX-006, EXT-225
    #[test]
    fn cancel_stops_the_helper_and_leaves_the_vault_and_an_existing_set_as_they_were() {
        let src = folder_of_templates("imp-cancel-src");
        let v = vault("imp-cancel");
        // a vault with a note and nothing else: it stays so, down to the folders
        std::fs::write(v.join("note.md"), "# n").unwrap();
        let before = listing(&v);
        let hang = || Script { act: Act::AnswerAfterCancel(json!({"outcome": "cancelled"})), ..Script::default() };
        let cancelled_import = |v: &Path, tag: &str| {
            let (ticket, seen, _data) = with_script(tag, hang());
            let handle = Handle::default();
            let req = request(v, What::Local(src.to_path_buf()), Some(ticket));
            let h = handle.clone();
            let job = std::thread::spawn(move || import(req, &h, &|| {}));
            crate::ui_test_support::poll_until("the helper is building", || seen.compiling.load(Ordering::SeqCst));
            handle.cancel();
            assert_eq!(job.join().unwrap(), Err("cancelled".into()));
            assert_eq!(seen.got_cancel.load(Ordering::SeqCst), 1, "tasks/cancel was sent once");
        };
        cancelled_import(&v, "cancel-1");
        unchanged(&before, &v);
        // the same for an update: the set that is there is not touched
        let (good, _, _d) = proposing("cancel-set");
        run(request(&v, What::Local(src.to_path_buf()), Some(good))).unwrap();
        let with_set = listing(&v);
        let settings = std::fs::read(v.join("templates/tex/uni-test/settings.toml")).unwrap();
        cancelled_import(&v, "cancel-2");
        assert_eq!(listing(&v), with_set);
        assert_eq!(std::fs::read(v.join("templates/tex/uni-test/settings.toml")).unwrap(), settings);
    }

    // spec: TEX-006, EXT-274
    #[test]
    fn a_failing_helper_a_missing_add_on_and_a_set_that_fails_the_check_leave_the_vault_as_it_was() {
        let src = folder_of_templates("imp-fail-src");
        let v = vault("imp-fail");
        let before = listing(&v);
        // the helper could not build it: its message is the error
        let failed = serde_json::to_value(TemplatesResult::failed("docstrip on tuda-ci.ins failed:\npdftex says: bad")).unwrap();
        let (ticket, _, _d) = with_script("fail-1", answering(failed, vec![]));
        let e = run(request(&v, What::Local(src.to_path_buf()), Some(ticket))).unwrap_err();
        assert!(e.contains("docstrip on tuda-ci.ins failed") && e.contains("pdftex says: bad"), "{e}");
        unchanged(&before, &v);
        // no add-on: nothing is fetched, nothing is done
        let e = run(request(&v, What::Local(src.to_path_buf()), None)).unwrap_err();
        assert!(e.contains("LaTeX add-on"), "{e}");
        unchanged(&before, &v);
        // a set with a program in it, a file at the top, a set that lacks its README: the host does not place it
        for (tag, bad) in [("exe", ("tex/run.exe", b"MZ".to_vec())), ("top", ("extra.txt", b"x".to_vec()))] {
            let mut files = good_files();
            files.push((bad.0, bad.1));
            let (ticket, _, _d) = with_script(&format!("fail-{tag}"), answering(done_value(summary_of(&files)), files));
            let e = run(request(&v, What::Local(src.to_path_buf()), Some(ticket))).unwrap_err();
            assert!(e.contains("was not taken") && e.contains(bad.0), "{tag}: {e}");
            unchanged(&before, &v);
        }
        let mut files = good_files();
        files.retain(|(n, _)| *n != "README.md");
        let (ticket, _, _d) = with_script("fail-readme", answering(done_value(summary_of(&files)), files));
        assert!(run(request(&v, What::Local(src.to_path_buf()), Some(ticket))).unwrap_err().contains("lacks"));
        unchanged(&before, &v);
        // a file that is not there, and no vault
        let dl = vault("imp-fail-dl");
        let (ticket, seen, _d) = proposing("fail-missing");
        assert!(run(request(&v, What::Local(dl.join("missing.zip")), Some(ticket))).unwrap_err().contains("cannot be read"));
        assert!(seen.templates.lock().unwrap().is_none(), "the helper was not asked");
        unchanged(&before, &v);
        assert!(run(request(&dl.join("no-vault"), What::Thesis, None)).unwrap_err().contains("no vault"));
    }

    // spec: TEX-006
    #[test]
    fn a_set_folder_that_is_a_file_or_a_held_tree_lock_stops_the_import_without_a_trace() {
        let src = folder_of_templates("imp-lock-src");
        let v = vault("imp-lock");
        let before = listing(&v);
        let (ticket, _, _d) = proposing("lock-1");
        let req = request(&v, What::Local(src.to_path_buf()), Some(ticket));
        let held = req.tree.try_hold().unwrap();
        let e = run(req).unwrap_err();
        assert!(e.contains("sync is still changing files"), "{e}");
        unchanged(&before, &v);
        drop(held);
        // "templates/tex/<id>" is a file
        std::fs::create_dir_all(v.join("templates/tex")).unwrap();
        std::fs::write(v.join("templates/tex/uni-test"), "i am a file").unwrap();
        let before = listing(&v);
        let (ticket, _, _d2) = proposing("lock-2");
        let e = run(request(&v, What::Local(src.to_path_buf()), Some(ticket))).unwrap_err();
        assert!(e.contains("is not a set folder"), "{e}");
        unchanged(&before, &v);
    }

    // spec: SEC-047, SEC-056, SEC-079
    #[test]
    fn sec_056_a_linked_templates_folder_gets_no_set_placed_behind_it() {
        let src = folder_of_templates("imp-link-src");
        let v = vault("imp-link");
        let behind = vault("imp-link-behind");
        if !crate::test_links::link_dir(&behind, &v.join("templates")) {
            return;
        }
        let (ticket, _, _d) = proposing("link");
        assert!(run(request(&v, What::Local(src.to_path_buf()), Some(ticket))).is_err());
        assert_eq!(std::fs::read_dir(&*behind).unwrap().count(), 0, "nothing was made behind the link");
    }

    // ------------------------------------------------------------ the catalogue (TEX-081)

    use crate::pdf::tex::catalogue::{Entry, Expect, Offer, Upstream};
    use crate::pdf::tex::sets::{AccentChoices, SetSettings};

    const TEST_KIND: &str = "name = \"Thesis\"\nmapping = \"article\"\nclass = \"uni\"\n";

    /// Serve `body` to one request on a local port; the address and the thread to join.
    fn serve(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/templates.zip", listener.local_addr().unwrap().port());
        let thread = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut s, _) = crate::test_net::accept(&listener).unwrap();
            let _ = s.read(&mut [0u8; 2048]);
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = s.write_all(&body);
        });
        (url, thread)
    }

    /// The archive a test entry is made from: no folder around it, as a pinned zip has none.
    fn uni_zip() -> Vec<u8> {
        zip(&[z("templates/uni.cls", b"\\ProvidesClass{uni}"), z("templates/sub/uni-extra.sty", b"x"), z("figures/logo.png", b"\x89PNG logo"), z("docs/uni.ins", b"\\input docstrip.tex"), z("docs/uni.dtx", b"sources")])
    }

    /// An entry of a made-up university whose archive is at `url`.
    fn uni_entry(url: &str, zip_bytes: &[u8], copy: &[[&str; 2]], ins: &[&str]) -> &'static Entry {
        let upstream = Upstream {
            name: "Uni Test: Thesis".into(),
            repo: None,
            commit: None,
            zip: Some(url.into()),
            sha256: Some(crate::digest::sha256_hex(zip_bytes)),
            ctan: None,
            copy: copy.iter().map(|[a, b]| [a.to_string(), b.to_string()]).collect(),
            ins: ins.iter().map(|i| i.to_string()).collect(),
            packages: vec!["setspace".into(), "glossaries".into()],
            expect: Expect::Pass,
            reference_pdf: None,
            notes: String::new(),
        };
        let accent = AccentChoices { label: "Faculty".into(), options: vec![["1".into(), "Faculty one".into()], ["2".into(), "Faculty two".into()]] };
        let offer = Offer { description: "A made-up thesis".into(), licence: "MIT".into(), logo_file: None, signature: None, version_class: None, accent: Some(accent) };
        let settings = SetSettings { accent: "2".into(), language: Language::De, ..SetSettings::default() };
        Box::leak(Box::new(Entry {
            id: "uni-test".into(),
            upstream,
            offer,
            settings,
            kinds: vec![("thesis", TEST_KIND)],
            wrappers: vec![("uni-wrap.sty", "\\ProvidesPackage{uni-wrap}")],
            starters: vec![("thesis.md", "---\nlatex-template: uni-test/thesis\n---\n# Mine\n"), ("refs.bib", "@book{a}")],
            readme: None,
        }))
    }

    const UNI_COPY: [[&str; 2]; 3] = [["templates", "tex/uni"], ["figures/logo.png", "tex/figures/logo.png"], ["docs/uni.ins", "tex/gen/uni.ins"]];

    // spec: TEX-081, EXT-273
    #[test]
    fn tex_081_an_entry_is_downloaded_checked_and_given_to_the_helper_with_its_id_and_its_source() {
        let bytes = uni_zip();
        let (url, server) = serve(bytes.clone());
        let entry = uni_entry(&url, &bytes, &UNI_COPY, &["tex/gen/uni.ins"]);
        let (ticket, seen, _data) = proposing("entry");
        let v = vault("imp-entry");
        let got = run(request(&v, What::Catalogue(entry), Some(ticket))).unwrap();
        server.join().unwrap();
        assert_eq!(got.id, "uni-test");
        let asked = seen.templates.lock().unwrap().clone().unwrap();
        // the pinned zip has no folder around it; the helper is told the entry, the archive and where it came from
        assert_eq!((asked.entry.as_deref(), asked.single_root, asked.input.clone()), (Some("uni-test"), false, TemplateInput::Archive { file: "archive".into() }));
        // the recipe is what the entry says, field for field: its files and settings as texts, `copy` and `ins`, the logo, the accent and the packages
        let recipe = asked.recipe.clone().expect("the recipe of the entry goes with the request");
        assert_eq!(recipe, entry.recipe().unwrap());
        assert_eq!((recipe.id.as_str(), recipe.name.as_str(), recipe.adapter, recipe.copy.len(), recipe.ins.as_slice()), ("uni-test", "Uni Test: Thesis", true, 3, ["tex/gen/uni.ins".to_string()].as_slice()));
        assert_eq!((recipe.kinds.len(), recipe.wrappers.len(), recipe.starters.len(), recipe.packages.len()), (1, 1, 2, 2));
        assert_eq!(recipe.accent.as_ref().map(|a| (a.label.as_str(), a.options.len())), Some(("Faculty", 2)));
        assert!(recipe.settings.contains("accent = \"2\"") && recipe.settings.contains("language = \"de\""), "{}", recipe.settings);
        assert!(asked.known.is_empty(), "an entry carries no candidates");
        assert_eq!(asked.source, TemplateSource::Archive { url: url.clone(), sha256: entry.upstream.sha256.clone().unwrap() });
        assert_eq!(seen.input.lock().unwrap().as_slice(), ["archive"]);
    }

    // spec: TEX-081
    #[test]
    fn tex_081_an_archive_with_another_checksum_is_refused_before_the_helper_is_asked_and_a_tex_live_entry_fetches_nothing() {
        let bytes = uni_zip();
        let v = vault("imp-entry-fail");
        let before = listing(&v);
        let (url, server) = serve(b"another archive".to_vec());
        let entry = uni_entry(&url, &bytes, &UNI_COPY, &[]);
        let (ticket, seen, _data) = proposing("entry-sha");
        let e = run(request(&v, What::Catalogue(entry), Some(ticket))).unwrap_err();
        server.join().unwrap();
        assert!(e.contains("checksum") && e.contains("was expected") && e.contains("not imported"), "{e}");
        assert!(seen.templates.lock().unwrap().is_none());
        unchanged(&before, &v);
        // a TeX Live package: no download, the helper gets no input
        let base = uni_entry("http://unused.test/x.zip", &bytes, &[], &[]);
        let tl = Entry { upstream: Upstream { zip: None, sha256: None, ctan: Some("uni".into()), ..base.upstream.clone() }, ..base.clone() };
        let (ticket, seen, _data) = proposing("entry-tl");
        run(request(&v, What::Catalogue(Box::leak(Box::new(tl))), Some(ticket))).unwrap();
        let asked = seen.templates.lock().unwrap().clone().unwrap();
        assert_eq!((asked.input, asked.entry.as_deref(), asked.recipe.map(|r| r.adapter)), (TemplateInput::Empty, Some("uni-test"), Some(true)));
        assert!(matches!(asked.source, TemplateSource::Ctan { .. }));
        assert!(seen.input.lock().unwrap().is_empty());
    }

    // ------------------------------------------------------------ a mirror that sends a broken archive (TEX-006, EXT-273)

    /// The helper says the archive it was given is broken.
    fn saying_broken(tag: &str) -> (Ticket, Arc<Seen>, test_dir::TestDir) {
        with_script(tag, answering(serde_json::to_value(TemplatesResult::broken("the zip file is damaged")).unwrap(), vec![]))
    }

    // spec: TEX-006, EXT-273
    #[test]
    fn a_broken_archive_of_the_person_is_the_error_and_no_other_copy_is_fetched() {
        let dl = vault("imp-broken-dl");
        std::fs::write(dl.join("cut.zip"), b"PK this is cut off").unwrap();
        let v = vault("imp-broken");
        let before = listing(&v);
        let (ticket, seen, _d) = saying_broken("broken-local");
        let (spare, spare_seen, _d2) = proposing("broken-local-spare");
        let e = run(requests(&v, What::Local(dl.join("cut.zip")), vec![ticket, spare])).unwrap_err();
        assert!(e.contains("the zip file is damaged"), "{e}");
        assert!(seen.templates.lock().unwrap().is_some() && spare_seen.templates.lock().unwrap().is_none(), "only one build was asked: a file of the person has no other mirror");
        unchanged(&before, &v);
    }

    #[cfg(unix)]
    mod ctan_mirrors {
        use super::*;
        use crate::pdf::tex::ctan_tests::mirrors::{mirror, redirector, serve, Reply};

        fn pointed_at(url: Option<String>) {
            CTAN_AT.with(|at| *at.borrow_mut() = url);
        }

        // spec: TEX-006, EXT-273
        #[test]
        fn a_mirror_whose_archive_the_helper_cannot_read_is_left_for_the_next_mirror_and_the_helper_is_asked_again() {
            let (broken, _) = serve(|| Reply::Body(b"PK this is cut off".to_vec()));
            let (good, good_log) = mirror();
            let (red, red_log) = redirector(vec![broken, good]);
            pointed_at(Some(format!("{red}/macros/tuda-ci.zip")));
            // the helper of the first try says the archive is broken, the one of the second proposes a set
            let (first, seen_first, _d1) = saying_broken("ctan-1");
            let (second, seen_second, _d2) = proposing("ctan-2");
            let v = vault("imp-ctan-retry");
            let got = run(requests(&v, What::Ctan, vec![first, second]));
            pointed_at(None);
            assert_eq!(got.unwrap().id, "uni-test");
            // both got the archive as a file the host did not read, in the folder of their own run
            assert_eq!(seen_first.input.lock().unwrap().as_slice(), ["archive"]);
            assert_eq!(seen_second.input.lock().unwrap().as_slice(), ["archive"]);
            let asked = seen_second.templates.lock().unwrap().clone().expect("the second helper was asked");
            assert_eq!((asked.input, asked.single_root), (TemplateInput::Archive { file: "archive".into() }, true), "the helper steps into the folder around CTAN's archive");
            assert!(matches!(asked.source, TemplateSource::Ctan { .. }));
            assert_eq!((red_log.lock().unwrap().len(), good_log.lock().unwrap().len()), (2, 1), "the redirector once per try, the good mirror once");
        }

        // spec: TEX-006, EXT-273
        #[test]
        fn mirrors_that_all_send_broken_archives_end_the_import_with_every_mirror_named_and_the_vault_as_it_was() {
            let (a, _) = serve(|| Reply::Body(b"PK cut".to_vec()));
            let (b, _) = serve(|| Reply::Body(b"PK cut".to_vec()));
            let (c, _) = serve(|| Reply::Body(b"PK cut".to_vec()));
            let (red, red_log) = redirector(vec![a.clone(), b.clone(), c.clone()]);
            pointed_at(Some(format!("{red}/macros/tuda-ci.zip")));
            let v = vault("imp-ctan-all-broken");
            let before = listing(&v);
            let helpers: Vec<Ticket> = (0..3).map(|n| saying_broken(&format!("ctan-all-{n}")).0).collect();
            let e = run(requests(&v, What::Ctan, helpers)).unwrap_err();
            for m in [&a, &b, &c] {
                assert!(e.contains(m.as_str()) && e.contains("it sent a broken archive"), "{e}");
            }
            assert_eq!(red_log.lock().unwrap().len(), 3, "no try beyond the three");
            unchanged(&before, &v);
            // with a run for the first mirror only, the second try cannot be made and the person is told why
            let (red, _) = redirector(vec![a, b]);
            pointed_at(Some(format!("{red}/macros/tuda-ci.zip")));
            let (only, _, _d) = saying_broken("ctan-only");
            let e = run(requests(&v, What::Ctan, vec![only])).unwrap_err();
            pointed_at(None);
            assert!(e.contains("another run"), "{e}");
            unchanged(&before, &v);
        }
    }
}

// spec: TEX-006
#[test]
fn an_archive_with_the_wrong_checksum_is_refused() {
    let bytes = b"some archive";
    let right = crate::digest::sha256_hex(bytes);
    assert!(verify_sha256(bytes, &right).is_ok());
    let e = verify_sha256(bytes, &"0".repeat(64)).unwrap_err();
    assert!(e.contains(&right) && e.contains("was expected") && e.contains("not imported"), "{e}");
    assert!(verify_sha256(b"other bytes", &right).is_err());
}

/// The TU Darmstadt entry of the catalogue.
fn tuda() -> &'static super::catalogue::Entry {
    super::catalogue::entry("tuda").unwrap()
}

// spec: TEX-006, TEX-081
#[test]
fn the_tuda_entry_is_the_tested_commit_and_its_pin_is_the_one_of_the_test_stack() {
    let up = &tuda().upstream;
    let (commit, sha) = (up.commit.as_deref().unwrap(), up.sha256.as_deref().unwrap());
    assert_eq!((commit.len(), sha.len()), (40, 64));
    let script = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tex-env/tex-env.sh")).unwrap();
    assert!(script.contains(&format!("TUDA_COMMIT={commit}")) && script.contains(&format!("TUDA_SHA256={sha}")), "the same pin in tex-env.sh");
    assert_eq!(tuda().archive_url().unwrap(), format!("https://github.com/tudace/tuda_latex_templates/archive/{commit}.tar.gz"));
    assert!(CTAN_URL.starts_with("https://") && CTAN_URL.ends_with("/tuda-ci.zip"));
}

// spec: TEX-081
#[test]
fn tex_081_the_archive_of_an_entry_is_its_pinned_commit_and_checksum() {
    use super::sets::Source;
    let hsh = super::catalogue::entry("hsh-thesis").unwrap();
    let commit = hsh.upstream.commit.clone().unwrap();
    assert_eq!(hsh.archive_url().unwrap(), format!("https://github.com/hsh-elc/hsh-latex-templates/archive/{commit}.tar.gz"));
    assert_eq!(hsh.source(), Source::Github { repo: "hsh-elc/hsh-latex-templates".into(), reference: commit.clone(), sha256: hsh.upstream.sha256.clone() });
    assert_eq!(hsh.version().unwrap(), commit[..7]);
    // the checksum of an entry that has one is part of the source Shale records (and of what the archive is checked against)
    assert!(matches!(tuda().source(), Source::Github { sha256: Some(_), .. }));
    // a TeX Live package has no archive
    let mit = super::catalogue::entry("mitthesis").unwrap();
    assert_eq!(mit.archive_url(), None);
    assert!(matches!(mit.source(), Source::Ctan { url } if url.ends_with("/mitthesis")));
}

// spec: TEX-006
#[test]
fn github_addresses_and_references_are_checked() {
    let ok = |url: &str, r: &str| parse_github(url, r).unwrap();
    assert_eq!(ok("https://github.com/tudace/tuda_latex_templates", ""), ("tudace/tuda_latex_templates".into(), "HEAD".into()));
    assert_eq!(ok(" https://github.com/o/r.git/ ", "v1.2"), ("o/r".into(), "v1.2".into()));
    assert_eq!(ok("https://github.com/o/r/tree/main", ""), ("o/r".into(), "main".into()));
    assert_eq!(ok("https://github.com/o/r/tree/feature/x", ""), ("o/r".into(), "feature/x".into()));
    assert_eq!(ok("https://github.com/o/r/tree/main", "abc123"), ("o/r".into(), "abc123".into()), "the field wins");
    for bad in [
        "http://github.com/o/r",
        "https://gitlab.com/o/r",
        "https://github.com/o",
        "https://github.com/",
        "https://github.com/o/r/issues/3",
        "https://github.com/../r",
        "https://github.com/o/r s",
        "https://github.com/o/-r",
        "github.com/o/r",
        "https://github.com/o/r?x=1",
    ] {
        assert!(parse_github(bad, "").is_err(), "{bad}");
    }
    for bad in ["../x", "a/../b", "-x", "a b", "a;b", "/abs", "a//b", ".hidden", "x?y=1"] {
        assert!(parse_github("https://github.com/o/r", bad).is_err(), "{bad}");
    }
    assert_eq!(github_archive_url("o/r", "main"), "https://github.com/o/r/archive/main.tar.gz");
}
