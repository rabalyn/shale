//! Importing template sets (TEX-006): sources, the build in a temporary folder, docstrip, the
//! layout in the vault, a re-import that keeps the person's files, cancel and failure that leave
//! the vault as it was. docstrip is a fake LuaLaTeX here (Unix); the real one runs against the
//! cached pinned archive in the container tests (`env_tests`) and against GitHub in `tex_import_*`.

use super::import::*;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod fake {
    use super::super::install::Handle;
    use super::super::sets::{scan, Language, LogoStatus, Source};
    use super::super::sets_tests::vault;
    use super::*;
    use crate::git::TreeLock;
    use crate::pdf::tex::compile_tests::fake::{script, Fake};
    use crate::unpack_tests::{tar_entry, tar_gz, z, zip};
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

    fn request(vault: &Path, what: What, engine: Option<crate::pdf::tex::engine::Engine>) -> Request {
        Request { vault: vault.to_path_buf(), what, engine, tree: TreeLock::default(), tree_wait: Duration::from_millis(200) }
    }

    fn run(req: &Request) -> Result<Imported, String> {
        import(req, &Handle::default(), &|| {})
    }

    /// The sources of a "tuda-ci" that has only .dtx and .ins: no class file until docstrip has run.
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

    /// A LuaLaTeX that, given an `.ins`, records where and how it ran and makes the class files.
    fn docstrip_engine(f: &Fake) -> crate::pdf::tex::engine::Engine {
        let st = f.state();
        script(
            &f.dir.join("bin"),
            "lualatex",
            &format!(
                "S='{}'\npwd >> \"$S/pwd\"\necho \"$@\" >> \"$S/args\"\nenv >> \"$S/env\"\nif [ -f \"$S/sleep\" ]; then touch \"$S/started\"; sleep 30; fi\nif [ -f \"$S/exit\" ]; then echo 'docstrip says: bad' ; exit 1; fi\necho '\\ProvidesExplClass{{tudapub}}{{2026-06-08}}{{4.06}}{{Publications}}' > tudapub.cls\necho x > tudaletter.cls\necho x > tudafonts.sty",
                st.display()
            ),
        );
        f.engine()
    }

    fn tuda_folder(tag: &str) -> test_dir::TestDir {
        let d = vault(tag);
        tuda_sources(&d);
        d
    }

    fn unchanged(before: &[String], v: &Path) {
        assert_eq!(listing(v), before, "the vault is as it was");
    }

    /// The value of one variable in the environment a fake program wrote down (`env`), as a path.
    fn env_path(f: &Fake, name: &str) -> PathBuf {
        let prefix = format!("{name}=");
        PathBuf::from(f.get("env").lines().find_map(|l| l.strip_prefix(prefix.as_str())).unwrap_or_else(|| panic!("{name} is set: {}", f.get("env"))))
    }

    // spec: TEX-112, SEC-060
    #[test]
    fn tex_112_docstrip_gets_a_private_font_cache_in_a_writable_folder_beside_the_set() {
        use crate::pdf::tex::engine::private_font_cache;
        use crate::pdf::tex::tool_policy::{engine_tool, Tool};
        let f = Fake::new("imp-cache");
        let src = tuda_folder("imp-cache-src");
        let v = vault("imp-cache");
        run(&request(&v, What::Local(src.to_path_buf()), Some(docstrip_engine(&f)))).unwrap();
        // the cache and the temporary folder are in one scratch folder, the same for the three variables
        let (var, cache, tmp) = (env_path(&f, "TEXMFVAR"), env_path(&f, "TEXMFCACHE"), env_path(&f, "TMPDIR"));
        assert_eq!(var, cache);
        let scratch = var.parent().unwrap();
        assert!(var.ends_with(Path::new("docstrip").join("var")) && tmp == scratch.join("tmp"), "{} {}", var.display(), tmp.display());
        // the scratch folder is a writable folder of the sandbox policy of that run
        let (write, v_dir, t_dir) = docstrip_folders(Path::new("work/src/tex"), scratch);
        assert_eq!((v_dir.as_path(), t_dir.as_path()), (var.as_path(), tmp.as_path()));
        let engine = f.engine();
        let policy = engine_tool(&engine, &Tool { write: &write, tmp: Some(&t_dir), ..Tool::default() }, None);
        for folder in [&v_dir, &t_dir] {
            assert!(policy.write.iter().any(|w| folder.starts_with(w)), "{} is written in: {:?}", folder.display(), policy.write);
        }
        let mut probe = std::process::Command::new("true");
        private_font_cache(&mut probe, &v_dir);
        let mut set: Vec<_> = probe.get_envs().filter_map(|(k, v)| v.map(|v| (k.to_string_lossy().into_owned(), PathBuf::from(v)))).collect();
        set.sort();
        assert_eq!(set, [("TEXMFCACHE".to_string(), v_dir.clone()), ("TEXMFVAR".to_string(), v_dir)]);
        // nothing of it is in the set that was copied into the vault, nor in the source folder
        for l in listing(&v).into_iter().chain(listing(&src)) {
            assert!(!l.split('/').any(|part| matches!(part, "var" | "tmp" | "docstrip" | "luatex-cache")), "{l} is a cache or temporary file");
        }
    }

    // spec: TEX-006
    #[test]
    fn the_tuda_templates_are_built_with_docstrip_and_laid_out_in_the_vault() {
        let f = Fake::new("imp-tuda");
        let src = tuda_folder("imp-tuda-src");
        let v = vault("imp-tuda");
        let got = run(&request(&v, What::Local(src.to_path_buf()), Some(docstrip_engine(&f)))).unwrap();
        assert_eq!(got, Imported { id: "tuda".into(), name: "TU Darmstadt (tuda-ci)".into(), version: Some("4.06".into()), kinds: 11, replaced: false, logo_needed: true, packages: vec![] });
        let l = listing(&v.join("templates/tex/tuda"));
        let kinds: Vec<&String> = l.iter().filter(|n| n.starts_with("kinds/") && n.ends_with(".toml")).collect();
        assert_eq!(kinds.len(), 11, "{l:?}");
        for want in [
            "README.md",
            "set.toml",
            "settings.toml",
            "tex/",
            "tex/tudapub.cls",
            "tex/tudaletter.cls",
            "tex/tudafonts.sty",
            "tex/tudacolors.def",
            "tex/beamerthemeTUDa.sty",
            "tex/tuda-a4paper.clo",
            "kinds/pub.toml",
            "kinds/announcement.toml",
        ] {
            assert!(l.contains(&want.to_string()), "{want} in {l:?}");
        }
        // sources, logs, examples, docs and build scripts are not part of the set; the logo slot is made by "Choose logo"
        for not in ["tex/tuda-ci.ins", "tex/tuda-ci.dtx", "tex/notes.log", "examples/", "doc/", "build.lua", "logo/"] {
            assert!(!l.iter().any(|n| n.starts_with(not)), "{not} in {l:?}");
        }
        // docstrip ran on the .ins, in its folder, without a shell escape, and nothing but the work folder was written to
        assert_eq!(f.get("args").trim(), "-interaction=nonstopmode -halt-on-error -no-shell-escape tuda-ci.ins");
        assert!(f.get("pwd").trim().ends_with("/src/tex"), "{}", f.get("pwd"));
        assert!(f.get("env").lines().any(|l| l == "openout_any=p"));
        assert!(!src.join("tex/tudapub.cls").exists(), "the source folder is left alone");
        // what was written
        let found = scan(&v);
        let s = found[0].info.as_ref().unwrap();
        assert_eq!((s.meta.name.as_str(), s.meta.version.as_deref(), s.meta.logo_file.as_deref()), ("TU Darmstadt (tuda-ci)", Some("4.06"), Some("tuda_logo")));
        assert_eq!(s.meta.source, Source::Local { path: src.to_string_lossy().into_owned() });
        assert_eq!(s.meta.imported_at, crate::today::today_string());
        assert_eq!((s.settings.accent.as_str(), s.settings.language, s.kinds.len(), s.problems.len()), ("9c", Language::En, 11, 0));
        assert_eq!(s.logo, LogoStatus::Missing);
        assert!(std::fs::read_to_string(v.join("templates/tex/tuda/README.md")).unwrap().contains("corporate design portal"));
        assert!(got.notice().contains("imported: 11 document kinds") && got.notice().contains("logo is missing") && got.notice().contains("4.06"), "{}", got.notice());
        // nothing is left in the folder of the sets
        assert_eq!(std::fs::read_dir(v.join("templates/tex")).unwrap().count(), 1);
    }

    // spec: TEX-006
    #[test]
    fn a_zip_and_a_tar_gz_with_a_folder_around_everything_are_imported_like_a_folder() {
        let f = Fake::new("imp-zip");
        let engine = docstrip_engine(&f);
        let files: [(&str, &[u8]); 4] = [("tuda-ci-4.06/tex/tuda-ci.ins", b"\\input docstrip.tex"), ("tuda-ci-4.06/tex/tuda-ci.dtx", b"x"), ("tuda-ci-4.06/tex/tudacolors.def", b"c"), ("tuda-ci-4.06/examples/e.tex", b"e")];
        let dl = vault("imp-zip-dl");
        let mut zentries = vec![z("tuda-ci-4.06/", b"")];
        zentries.extend(files.iter().map(|(n, d)| z(n, d)));
        std::fs::write(dl.join("tuda.zip"), zip(&zentries)).unwrap();
        let tentries: Vec<Vec<u8>> = files.iter().map(|(n, d)| tar_entry(n, b'0', d)).collect();
        std::fs::write(dl.join("tuda.tar.gz"), tar_gz(&tentries)).unwrap();
        for archive in ["tuda.zip", "tuda.tar.gz"] {
            let v = vault("imp-zip");
            let got = run(&request(&v, What::Local(dl.join(archive)), Some(engine.clone()))).unwrap_or_else(|e| panic!("{archive}: {e}"));
            assert_eq!((got.id.as_str(), got.kinds), ("tuda", 11), "{archive}");
            let l = listing(&v.join("templates/tex/tuda/tex"));
            assert_eq!(l, ["tudacolors.def", "tudafonts.sty", "tudaletter.cls", "tudapub.cls"], "{archive}");
        }
    }

    // spec: TEX-006
    #[test]
    fn a_set_without_manifests_is_imported_with_no_kinds_and_the_notice_says_so() {
        let src = vault("imp-unknown-src");
        let src = src.join("My Fancy Templates.git");
        std::fs::create_dir_all(src.join("sty/more")).unwrap();
        std::fs::create_dir_all(src.join("examples")).unwrap();
        std::fs::write(src.join("fancy.cls"), "\\ProvidesClass{fancy}").unwrap();
        std::fs::write(src.join("sty/fancy-extra.sty"), "x").unwrap();
        std::fs::write(src.join("sty/more/deep.def"), "x").unwrap();
        std::fs::write(src.join("sty/logo.png"), "png").unwrap();
        std::fs::write(src.join("examples/e.cls"), "no").unwrap();
        let v = vault("imp-unknown");
        // no TeX is needed: the class file is there
        let got = run(&request(&v, What::Local(src.to_path_buf()), None)).unwrap();
        assert_eq!((got.id.as_str(), got.name.as_str(), got.kinds, got.version.clone(), got.logo_needed), ("my-fancy-templates", "My Fancy Templates", 0, None, false));
        let dir = v.join("templates/tex/my-fancy-templates");
        assert_eq!(listing(&dir), ["README.md", "set.toml", "settings.toml", "tex/", "tex/fancy.cls", "tex/sty/", "tex/sty/fancy-extra.sty", "tex/sty/more/", "tex/sty/more/deep.def"], "the examples and the logo picture are left out");
        assert!(!dir.join("kinds").exists());
        let n = got.notice();
        assert!(n.contains("no document kinds") && n.contains("added by hand") && n.contains("README"), "{n}");
        let readme = std::fs::read_to_string(dir.join("README.md")).unwrap();
        assert!(readme.contains("Add\na kind by hand") && readme.contains("kinds/<kind>.toml"), "{readme}");
        let s = scan(&v).remove(0).info.unwrap();
        assert!(s.kinds.is_empty() && s.settings.accent.is_empty() && s.logo == LogoStatus::NotNeeded);
    }

    // spec: TEX-006, TEX-035
    #[test]
    fn a_re_import_updates_the_files_keeps_settings_and_logo_and_trashes_the_old_set() {
        let f = Fake::new("imp-again");
        let engine = docstrip_engine(&f);
        let src = tuda_folder("imp-again-src");
        let v = vault("imp-again");
        assert!(!run(&request(&v, What::Local(src.to_path_buf()), Some(engine.clone()))).unwrap().replaced);
        let dir = v.join("templates/tex/tuda");
        // the person's work: settings, a logo, a changed kind, a changed class file
        let mine = "accent = \"3b\"\nlanguage = \"de\"\ndepartment = \"Mathematik\"\nlogo = \"tuda_logo.pdf\"\ndepartment_logo = \"department_logo.png\"\n# my note\n";
        std::fs::write(dir.join("settings.toml"), mine).unwrap();
        std::fs::create_dir_all(dir.join("logo")).unwrap();
        std::fs::write(dir.join("logo/tuda_logo.pdf"), "my logo").unwrap();
        std::fs::write(dir.join("logo/department_logo.png"), "my department logo").unwrap();
        std::fs::write(dir.join("kinds/pub.toml"), "# edited by hand\nname = \"Mine\"\nmapping = \"article\"\nclass = \"tudapub\"\n").unwrap();
        std::fs::write(dir.join("tex/tudapub.cls"), "edited class").unwrap();
        // the source has a new file
        std::fs::write(src.join("tex/tudacolors.def"), "\\new colors").unwrap();
        let got = run(&request(&v, What::Local(src.to_path_buf()), Some(engine))).unwrap();
        assert!(got.replaced && got.kinds == 11, "{got:?}");
        assert!(got.notice().contains("updated") && got.notice().contains("settings and logo were kept"), "{}", got.notice());
        assert_eq!(std::fs::read_to_string(dir.join("settings.toml")).unwrap(), mine, "settings.toml is kept byte for byte");
        assert_eq!(std::fs::read(dir.join("logo/tuda_logo.pdf")).unwrap(), b"my logo");
        assert_eq!(std::fs::read_to_string(dir.join("tex/tudacolors.def")).unwrap(), "\\new colors", "the files are the new ones");
        assert!(std::fs::read_to_string(dir.join("kinds/pub.toml")).unwrap().contains("Publication"), "the shipped kinds are back");
        assert_eq!(scan(&v)[0].info.as_ref().unwrap().logo, LogoStatus::Present("tuda_logo.pdf".into()));
        // the department logo is kept too (TEX-035)
        assert_eq!(std::fs::read(dir.join("logo/department_logo.png")).unwrap(), b"my department logo");
        assert_eq!(scan(&v)[0].info.as_ref().unwrap().department_logo.as_deref(), Some("department_logo.png"));
        // the old set, with the hand edits, is in the trash and nothing is lost
        let day = std::fs::read_dir(v.join(".trash")).unwrap().next().unwrap().unwrap().path();
        let old = day.join("templates/tex/tuda");
        assert!(std::fs::read_to_string(old.join("kinds/pub.toml")).unwrap().contains("edited by hand"));
        assert_eq!(std::fs::read_to_string(old.join("tex/tudapub.cls")).unwrap(), "edited class");
        assert_eq!(std::fs::read(old.join("logo/tuda_logo.pdf")).unwrap(), b"my logo");
        assert_eq!(std::fs::read_dir(v.join("templates/tex")).unwrap().count(), 1, "no staging folder is left");
        // a second update the same day does not replace what is in the trash
        run(&request(&v, What::Local(src.to_path_buf()), Some(docstrip_engine(&f)))).unwrap();
        assert!(day.join("templates/tex/tuda (2)").is_dir() && old.is_dir());
    }

    // spec: TEX-006
    #[test]
    fn cancel_stops_docstrip_and_leaves_the_vault_and_an_existing_set_as_they_were() {
        let f = Fake::new("imp-cancel");
        let engine = docstrip_engine(&f);
        let src = tuda_folder("imp-cancel-src");
        let v = vault("imp-cancel");
        // a vault with a note and nothing else: it stays so, down to the folders
        std::fs::write(v.join("note.md"), "# n").unwrap();
        let before = listing(&v);
        f.put("sleep", "");
        let handle = Handle::default();
        let req = request(&v, What::Local(src.to_path_buf()), Some(engine.clone()));
        let h = handle.clone();
        let job = std::thread::spawn(move || import(&req, &h, &|| {}));
        for _ in 0..500 {
            if f.state().join("started").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(f.state().join("started").exists(), "docstrip started");
        let t = std::time::Instant::now();
        handle.cancel();
        let r = job.join().unwrap();
        assert_eq!(r, Err("cancelled".into()));
        assert!(t.elapsed() < Duration::from_secs(10), "docstrip was killed, not waited for");
        unchanged(&before, &v);
        // the same for an update: the set that is there is not touched
        std::fs::remove_file(f.state().join("sleep")).unwrap();
        run(&request(&v, What::Local(src.to_path_buf()), Some(engine.clone()))).unwrap();
        let with_set = listing(&v);
        let dir = v.join("templates/tex/tuda");
        let settings = std::fs::read(dir.join("settings.toml")).unwrap();
        f.put("sleep", "");
        let _ = std::fs::remove_file(f.state().join("started"));
        let handle = Handle::default();
        let req = request(&v, What::Local(src.to_path_buf()), Some(engine));
        let h = handle.clone();
        let job = std::thread::spawn(move || import(&req, &h, &|| {}));
        while !f.state().join("started").exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
        handle.cancel();
        assert_eq!(job.join().unwrap(), Err("cancelled".into()));
        assert_eq!(listing(&v), with_set);
        assert_eq!(std::fs::read(dir.join("settings.toml")).unwrap(), settings);
    }

    // spec: TEX-006
    #[test]
    fn a_failing_docstrip_a_missing_tex_and_a_hostile_archive_leave_the_vault_as_it_was() {
        let f = Fake::new("imp-fail");
        let engine = docstrip_engine(&f);
        let src = tuda_folder("imp-fail-src");
        let v = vault("imp-fail");
        let before = listing(&v);
        f.put("exit", "1");
        let e = run(&request(&v, What::Local(src.to_path_buf()), Some(engine.clone()))).unwrap_err();
        assert!(e.contains("docstrip on tuda-ci.ins failed") && e.contains("docstrip says: bad"), "{e}");
        unchanged(&before, &v);
        let e = run(&request(&v, What::Local(src.to_path_buf()), None)).unwrap_err();
        assert!(e.contains("need docstrip") && e.contains("no TeX is usable"), "{e}");
        unchanged(&before, &v);
        let dl = vault("imp-fail-dl");
        std::fs::write(dl.join("evil.zip"), zip(&[z("pkg/a.cls", b"x"), z("pkg/../../escape.cls", b"evil")])).unwrap();
        let e = run(&request(&v, What::Local(dl.join("evil.zip")), None)).unwrap_err();
        assert!(e.contains("climbs out"), "{e}");
        assert!(!dl.parent().unwrap().join("escape.cls").exists());
        unchanged(&before, &v);
        std::fs::write(dl.join("empty.zip"), zip(&[z("pkg/readme.md", b"nothing here")])).unwrap();
        assert!(run(&request(&v, What::Local(dl.join("empty.zip")), None)).unwrap_err().contains("no class or package files"));
        assert!(run(&request(&v, What::Local(dl.join("missing.zip")), None)).unwrap_err().contains("cannot be read"));
        unchanged(&before, &v);
        assert!(run(&request(&dl.join("no-vault"), What::Catalogue(tuda()), None)).unwrap_err().contains("no vault"));
    }

    // spec: TEX-006
    #[test]
    fn a_set_folder_that_is_a_file_or_a_held_tree_lock_stops_the_import_without_a_trace() {
        let src = vault("imp-lock-src");
        std::fs::write(src.join("a.cls"), "x").unwrap();
        let v = vault("imp-lock");
        let before = listing(&v);
        let req = request(&v, What::Local(src.to_path_buf()), None);
        let _held = req.tree.try_hold().unwrap();
        let e = run(&req).unwrap_err();
        assert!(e.contains("sync is still changing files"), "{e}");
        unchanged(&before, &v);
        drop(_held);
        // "templates/tex/<id>" is a file
        let id = src.file_name().unwrap().to_string_lossy().to_lowercase();
        std::fs::create_dir_all(v.join("templates/tex")).unwrap();
        std::fs::write(v.join("templates/tex").join(&id), "i am a file").unwrap();
        let before = listing(&v);
        let e = run(&request(&v, What::Local(src.to_path_buf()), None)).unwrap_err();
        assert!(e.contains("is not a set folder"), "{e}");
        unchanged(&before, &v);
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

    /// A plain `pdftex` that records where and how it ran and makes the class file the `.ins` makes.
    fn pdftex_engine(f: &Fake) -> crate::pdf::tex::engine::Engine {
        let st = f.state();
        script(
            &f.dir.join("bin"),
            "pdftex",
            &format!("S='{}'\npwd >> \"$S/pwd\"\necho \"$@\" >> \"$S/args\"\nenv >> \"$S/env\"\nif [ -f \"$S/exit\" ]; then echo 'pdftex says: bad'; exit 1; fi\necho '\\ProvidesClass{{uni-gen}}' > uni-gen.cls", st.display()),
        );
        f.engine()
    }

    // spec: TEX-081, TEX-006
    #[test]
    fn tex_081_an_entry_is_downloaded_checked_copied_wrapped_and_its_ins_files_are_run() {
        let f = Fake::new("imp-entry");
        let engine = pdftex_engine(&f);
        let bytes = uni_zip();
        let (url, server) = serve(bytes.clone());
        let entry = uni_entry(&url, &bytes, &UNI_COPY, &["tex/gen/uni.ins"]);
        let v = vault("imp-entry");
        let got = run(&request(&v, What::Catalogue(entry), Some(engine.clone()))).unwrap();
        server.join().unwrap();
        assert_eq!(got, Imported { id: "uni-test".into(), name: "Uni Test: Thesis".into(), version: None, kinds: 1, replaced: false, logo_needed: false, packages: vec!["setspace".into(), "glossaries".into()] });
        let dir = v.join("templates/tex/uni-test");
        let l = listing(&dir);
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
        assert_eq!(std::fs::read(dir.join("tex/figures/logo.png")).unwrap(), b"\x89PNG logo", "an image is copied as it is");
        assert_eq!(f.get("args").trim(), "-interaction=nonstopmode -halt-on-error -no-shell-escape uni.ins");
        assert!(f.get("pwd").trim().ends_with("/out/tex/gen"), "docstrip ran in the folder of the .ins: {}", f.get("pwd"));
        assert!(f.get("env").lines().any(|l| l == "openout_any=p"));
        assert!(env_path(&f, "TEXMFVAR").ends_with(Path::new("docstrip").join("var")), "the catalogue's docstrip has the private cache too (TEX-112)");
        // what is written down
        let s = scan(&v).remove(0).info.unwrap();
        assert_eq!(s.meta.catalogue.as_deref(), Some("uni-test"));
        assert_eq!(s.meta.packages, ["setspace", "glossaries"]);
        assert_eq!(s.meta.accent.as_ref().map(|a| (a.label.as_str(), a.options.len())), Some(("Faculty", 2)));
        assert_eq!(s.meta.source, Source::Archive { url: url.clone(), sha256: entry.upstream.sha256.clone().unwrap() });
        assert_eq!((s.settings.accent.as_str(), s.settings.language, s.settings.author.as_str(), s.kinds.len(), s.problems.len(), s.logo), ("2", Language::De, "", 1, 0, LogoStatus::NotNeeded));
        // the wizard finds the set's own starter and the file next to it (TEX-074)
        let set = scan(&v).remove(0).info.unwrap();
        let starter = crate::pdf::tex::newdoc::starter(&set, "thesis", &set.kinds[0].1, &Default::default());
        assert!(starter.hand_written && starter.text.contains("# Mine") && starter.files == vec![("refs.bib".to_string(), b"@book{a}".to_vec())], "{starter:?}");
        let readme = std::fs::read_to_string(dir.join("README.md")).unwrap();
        assert!(readme.contains("A made-up thesis") && readme.contains("MIT") && readme.contains("faculty"), "{readme}");
        let n = got.notice();
        assert!(n.contains("imported: 1 document kinds") && n.contains("setspace, glossaries") && n.contains("Install its TeX packages"), "{n}");
        // the same entry again updates it and keeps the person's settings
        std::fs::write(dir.join("settings.toml"), "accent = \"1\"\n").unwrap();
        let (url2, server2) = serve(bytes.clone());
        let again = Entry { upstream: Upstream { zip: Some(url2), ..entry.upstream.clone() }, ..entry.clone() };
        let got = run(&request(&v, What::Catalogue(Box::leak(Box::new(again))), Some(engine))).unwrap();
        server2.join().unwrap();
        assert!(got.replaced && got.notice().contains("updated"), "{}", got.notice());
        assert_eq!(std::fs::read_to_string(dir.join("settings.toml")).unwrap(), "accent = \"1\"\n");
    }

    // spec: TEX-081
    #[test]
    fn tex_081_an_entry_that_cannot_be_laid_out_leaves_the_vault_as_it_was() {
        let f = Fake::new("imp-entry-fail");
        let engine = pdftex_engine(&f);
        let bytes = uni_zip();
        let v = vault("imp-entry-fail");
        let before = listing(&v);
        let fails = |entry: &'static Entry, engine: Option<crate::pdf::tex::engine::Engine>, serve_bytes: &[u8]| {
            let (url, server) = serve(serve_bytes.to_vec());
            let entry: &'static Entry = Box::leak(Box::new(Entry { upstream: Upstream { zip: Some(url), ..entry.upstream.clone() }, ..entry.clone() }));
            let e = run(&request(&v, What::Catalogue(entry), engine)).unwrap_err();
            server.join().unwrap();
            e
        };
        // an archive with another checksum than the pinned one
        let e = fails(uni_entry("http://unused.test/x.zip", &bytes, &UNI_COPY, &[]), None, b"another archive");
        assert!(e.contains("checksum") && e.contains("was expected") && e.contains("not imported"), "{e}");
        unchanged(&before, &v);
        // a path that is not in the archive
        let e = fails(uni_entry("http://unused.test/x.zip", &bytes, &[["templates/none.cls", "tex/none.cls"]], &[]), None, &bytes);
        assert!(e.contains("templates/none.cls is not in the templates of “Uni Test: Thesis”"), "{e}");
        unchanged(&before, &v);
        // no TeX for the .ins files
        let e = fails(uni_entry("http://unused.test/x.zip", &bytes, &UNI_COPY, &["tex/gen/uni.ins"]), None, &bytes);
        assert!(e.contains("no TeX is usable"), "{e}");
        unchanged(&before, &v);
        // an .ins that is not in the set, and one that fails
        let e = fails(uni_entry("http://unused.test/x.zip", &bytes, &UNI_COPY, &["tex/gen/other.ins"]), Some(engine.clone()), &bytes);
        assert!(e.contains("tex/gen/other.ins cannot be run through docstrip"), "{e}");
        f.put("exit", "1");
        let e = fails(uni_entry("http://unused.test/x.zip", &bytes, &UNI_COPY, &["tex/gen/uni.ins"]), Some(engine), &bytes);
        assert!(e.contains("docstrip on uni.ins failed") && e.contains("pdftex says: bad"), "{e}");
        unchanged(&before, &v);
        // a wrapper that clashes with a file of the archive
        let clash = uni_entry("http://unused.test/x.zip", &bytes, &[["templates", "tex"]], &[]);
        let clash: &'static Entry = Box::leak(Box::new(Entry { wrappers: vec![("uni.cls", "x")], ..clash.clone() }));
        let e = fails(clash, None, &bytes);
        assert!(e.contains("uni.cls could not be written"), "{e}");
        unchanged(&before, &v);
    }

    // spec: TEX-081
    #[test]
    fn tex_081_an_entry_without_copy_finds_its_class_files_and_a_tex_live_entry_fetches_nothing() {
        let f = Fake::new("imp-entry-find");
        let engine = docstrip_engine(&f);
        // like tuda-ci: only .dtx and .ins in the archive, the class files are made and found
        let src = tuda_folder("imp-entry-find-src");
        let mut entries = vec![];
        let mut texts: Vec<(String, Vec<u8>)> = vec![];
        for rel in ["tex/tuda-ci.ins", "tex/tuda-ci.dtx", "tex/tudacolors.def", "tex/beamerthemeTUDa.sty", "tex/tuda-a4paper.clo"] {
            texts.push((rel.to_string(), std::fs::read(src.join(rel)).unwrap()));
        }
        for (n, d) in &texts {
            entries.push(z(n, d));
        }
        let bytes = zip(&entries);
        let (url, server) = serve(bytes.clone());
        let base = uni_entry(&url, &bytes, &[], &[]);
        let finds = Entry { offer: Offer { signature: Some("tudapub.cls".into()), version_class: Some("tudapub".into()), logo_file: Some("tuda_logo".into()), ..base.offer.clone() }, wrappers: vec![], ..base.clone() };
        let v = vault("imp-entry-find");
        let got = run(&request(&v, What::Catalogue(Box::leak(Box::new(finds))), Some(engine))).unwrap();
        server.join().unwrap();
        assert_eq!((got.id.as_str(), got.version.as_deref(), got.logo_needed), ("uni-test", Some("4.06"), true), "the version is read from the class the entry names");
        let l = listing(&v.join("templates/tex/uni-test/tex"));
        assert_eq!(l, ["beamerthemeTUDa.sty", "tuda-a4paper.clo", "tudacolors.def", "tudafonts.sty", "tudaletter.cls", "tudapub.cls"]);
        assert_eq!(scan(&v).remove(0).info.unwrap().meta.logo_file.as_deref(), Some("tuda_logo"));
        // a TeX Live package: no download, only the wrapper and the kinds
        let tl = Entry { upstream: Upstream { zip: None, sha256: None, ctan: Some("uni".into()), ..base.upstream.clone() }, ..base.clone() };
        let v = vault("imp-entry-ctan");
        let got = run(&request(&v, What::Catalogue(Box::leak(Box::new(tl))), None)).unwrap();
        assert_eq!((got.id.as_str(), got.kinds, got.packages.len()), ("uni-test", 1, 2));
        assert_eq!(listing(&v.join("templates/tex/uni-test")), ["README.md", "kinds/", "kinds/thesis.toml", "set.toml", "settings.toml", "starters/", "starters/refs.bib", "starters/thesis.md", "tex/", "tex/uni-wrap.sty"]);
        assert!(matches!(scan(&v).remove(0).info.unwrap().meta.source, Source::Ctan { .. }));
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

// spec: TEX-110
#[test]
fn tex_110_plain_templates_without_class_or_package_are_imported_with_the_images_they_name() {
    use super::install::Handle;
    use super::sets::sets_root;
    use super::sets_tests::vault;
    use crate::git::TreeLock;
    use std::time::Duration;
    let src = vault("imp-plain-src");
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
    let v = vault("imp-plain");
    let req = Request { vault: v.to_path_buf(), what: What::Local(src.to_path_buf()), engine: None, tree: TreeLock::default(), tree_wait: Duration::from_millis(200) };
    let made = import(&req, &Handle::default(), &|| {}).unwrap();
    let tex = sets_root(&v).join(&made.id).join("tex");
    assert!(tex.join("main.tex").is_file(), "the .tex file is the template");
    assert!(tex.join("hsh").join("Logo.pdf").is_file(), "a name without extension finds its file");
    assert!(tex.join("img").join("pic.png").is_file(), "a name is also looked up in the folders of \\graphicspath");
    assert!(!tex.join("img").join("unused.png").exists(), "an image that nothing names is left out");
    assert!(!tex.join("secret.png").exists(), "a name with .. is not followed");
    // nothing .tex, .cls or .sty at all is still refused
    let empty = vault("imp-plain-none");
    std::fs::write(empty.join("readme.md"), b"x").unwrap();
    let req = Request { what: What::Local(empty.to_path_buf()), ..req };
    assert!(import(&req, &Handle::default(), &|| {}).unwrap_err().contains("no class or package files"));
}

// spec: SEC-047, SEC-056, SEC-079
#[test]
fn sec_056_a_linked_templates_folder_gets_no_set_placed_behind_it() {
    use super::install::Handle;
    use super::sets_tests::vault;
    use crate::git::TreeLock;
    use std::time::Duration;
    let src = vault("imp-link-src");
    std::fs::write(src.join("main.tex"), b"\\documentclass{article}\n").unwrap();
    let v = vault("imp-link");
    let behind = vault("imp-link-behind");
    if !crate::test_links::link_dir(&behind, &v.join("templates")) {
        return;
    }
    let req = Request { vault: v.to_path_buf(), what: What::Local(src.to_path_buf()), engine: None, tree: TreeLock::default(), tree_wait: Duration::from_millis(200) };
    assert!(import(&req, &Handle::default(), &|| {}).is_err());
    assert_eq!(std::fs::read_dir(&*behind).unwrap().count(), 0, "nothing was made behind the link");
}

/// The real LuaLaTeX of the container, started as the sandbox of SEC-060 starts it: a read-only system, one writable folder.
fn read_only_container_engine(work: &Path) -> crate::pdf::tex::engine::Engine {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tex-env/tex-env.sh");
    let mut e = crate::pdf::tex::engine::Engine::new(crate::pdf::tex::engine::Kind::System, PathBuf::new());
    e.wrapper = vec!["sh".into(), script.to_string_lossy().into_owned(), "exec-ro".into(), work.to_string_lossy().into_owned(), "--".into()];
    e
}

// spec: TEX-112, SEC-060
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_tex_112_docstrip_runs_in_a_read_only_container_with_a_private_font_cache() {
    use crate::pdf::tex::install::Handle;
    crate::env_lock::hold();
    // the folder the container mounts: the sources and the scratch folder of docstrip are in it, nothing else is writable
    let root = crate::fsutil::private_temp_root("shale-tex").unwrap();
    let work = test_dir::TestDir::new_in(&root, "docstrip-ro");
    let (src, scratch) = (work.join("src"), work.join("docstrip"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("t.ins"), "\\input docstrip.tex\n\\keepsilent\n\\generate{\\file{t.sty}{\\from{t.dtx}{package}}}\n\\endbatchfile\n").unwrap();
    std::fs::write(src.join("t.dtx"), "% \\iffalse\n%<*package>\n\\ProvidesPackage{t}[2026/01/01 test]\n%</package>\n% \\fi\n").unwrap();
    docstrip(&read_only_container_engine(&work), "lualatex", &Handle::default(), &src, &scratch, "t.ins").unwrap_or_else(|e| panic!("docstrip failed in the read-only container: {e}"));
    let sty = std::fs::read_to_string(src.join("t.sty")).expect("docstrip made t.sty");
    assert!(sty.contains("\\ProvidesPackage{t}"), "{sty}");
    assert!(scratch.join("var").is_dir() && scratch.join("tmp").is_dir(), "the private folders were made");
}
