//! What a compile may use and touch (SEC-037): the bibliographies biber is given, the private font cache and temporary
//! folder, and, against the real LuaLaTeX and biber of this computer (skipped with a printed note without one or on a
//! kernel without Landlock), the sandbox.

#[cfg(unix)]
use super::compile::*;
use super::confine::*;
#[cfg(unix)]
use crate::work_dir::WorkDir;

// spec: SEC-037
#[test]
fn sec_037_a_control_file_names_only_plain_files_for_biber() {
    let bcf = |names: &[&str]| -> Vec<u8> {
        let sources: String = names.iter().map(|n| format!("<bcf:datasource type=\"file\" datatype=\"bibtex\" glob=\"false\">{n}</bcf:datasource>")).collect();
        format!("<bcf:controlfile><bcf:bibdata section=\"0\">{sources}</bcf:bibdata></bcf:controlfile>").into_bytes()
    };
    assert_eq!(unsafe_datasource(&bcf(&["refs.bib", "lit/more refs.bib", "Müller_2020-a.bib"])), None);
    assert_eq!(unsafe_datasource(b"<bcf:controlfile/>"), None, "no source, nothing to refuse");
    for bad in ["http://example.org/x.bib", "https://example.org/x.bib", "ftp://example.org/x.bib", "/etc/hosts", "../refs.bib", "lit/../../refs.bib", "C:/x.bib", "-x.bib", "a.bib|b", "x\\y.bib", ""] {
        assert_eq!(unsafe_datasource(&bcf(&["refs.bib", bad])).as_deref(), Some(bad), "{bad:?}");
    }
    // a source after a self-closing one is looked at, and so is one that is not closed
    assert_eq!(unsafe_datasource(b"<bcf:datasource type=\"file\"/><bcf:datasource>/etc/x</bcf:datasource>").as_deref(), Some("/etc/x"));
    assert!(unsafe_datasource(b"<bcf:datasource>refs.bib").is_some());
    assert!(plain_data_file("refs.bib") && !plain_data_file("") && !plain_data_file("..") && !plain_data_file("a/../b.bib"));
}

#[cfg(unix)]
mod fake {
    use super::*;
    use crate::pdf::tex::compile_tests::fake::{script, Fake};
    use std::path::Path;

    const REMOTE_BCF: &str = "<bcf:controlfile><bcf:bibdata section=\"0\"><bcf:datasource type=\"file\" datatype=\"bibtex\">http://127.0.0.1:9/refs.bib</bcf:datasource></bcf:bibdata><bcf:section number=\"0\"><bcf:citekey order=\"1\">k</bcf:citekey></bcf:section></bcf:controlfile>";

    // spec: SEC-037
    #[test]
    fn sec_037_a_bibliography_from_the_web_or_outside_the_folders_stops_the_compile_before_biber_runs() {
        let f = Fake::new("remote-bcf");
        f.lualatex();
        f.biber(0, "INFO - done");
        f.put("log.last", "no rerun asked\n");
        f.put("bcf", REMOTE_BCF);
        let work = WorkDir::new().unwrap();
        work.write("main.tex", b"\\documentclass{article}").unwrap();
        let e = compile(&f.engine(), work, "main.tex", &Options::default()).unwrap_err();
        assert!(e.headline.contains("cannot be used") && e.headline.contains("http://127.0.0.1:9/refs.bib"), "{e}");
        assert_eq!(f.get("biber.calls"), "", "biber was never started");
    }

    /// A TeX with a font cache (`shared`) that `kpsewhich` names, and a LuaLaTeX that looks at its cache, writes into it and ends.
    fn tex_with_cache(f: &Fake, shared: &Path) {
        std::fs::create_dir_all(shared.join("luatex-cache/generic/names")).unwrap();
        std::fs::write(shared.join("luatex-cache/generic/names/luaotfload-names.luc"), "the database").unwrap();
        let line = format!("/r|/h|/l|{0}|/sv|/c|/sc|/auto|{0}", shared.display());
        script(&f.dir.join("bin"), "kpsewhich", &format!("echo '{line}'"));
        let st = f.state();
        script(
            &f.dir.join("bin"),
            "lualatex",
            &format!(
                r#"env > '{st}/env'
ls -R "$TEXMFCACHE" > '{st}/seen'
cat "$TEXMFCACHE/luatex-cache/generic/names/luaotfload-names.luc" > '{st}/db'
echo changed > "$TEXMFCACHE/luatex-cache/generic/names/luaotfload-names.luc"
echo poisoned > "$TEXMFCACHE/luatex-cache/generic/names/extra"
ls "$TMPDIR" > /dev/null && echo yes > '{st}/tmp'
for a; do last=$a; done
stem=${{last%.tex}}
echo ok > "$stem.log"; echo '%PDF-1.5 fake' > "$stem.pdf""#,
                st = st.display()
            ),
        );
    }

    // spec: SEC-037
    #[test]
    fn sec_037_a_compile_works_on_a_private_copy_of_the_font_cache_and_the_cache_of_this_tex_stays_as_it_was() {
        let f = Fake::new("private-cache");
        let shared = f.dir.join("shared-var");
        tex_with_cache(&f, &shared);
        let work = WorkDir::new().unwrap();
        work.write("main.tex", b"\\documentclass{article}").unwrap();
        let path = work.path().to_path_buf();
        compile(&f.engine(), work, "main.tex", &Options::default()).unwrap();
        let env = f.get("env");
        let var = |k: &str| env.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).unwrap_or_default().to_string();
        for k in ["TEXMFCACHE", "TEXMFVAR"] {
            assert!(Path::new(&var(k)).starts_with(&path), "{k} is below the work folder: {}", var(k));
        }
        for k in ["TMPDIR", "TEMP", "TMP"] {
            assert!(Path::new(&var(k)).starts_with(&path), "{k} is below the work folder: {}", var(k));
        }
        assert!(f.get("seen").contains("names.luc"), "the cache of this TeX was copied: {}", f.get("seen"));
        assert_eq!(f.get("db"), "the database");
        assert_eq!(f.get("tmp").trim(), "yes", "the temporary folder is there");
        assert_eq!(std::fs::read_to_string(shared.join("luatex-cache/generic/names/luaotfload-names.luc")).unwrap(), "the database", "what the compile wrote stays in its copy");
        assert!(!shared.join("luatex-cache/generic/names/extra").exists());
        assert!(!path.exists(), "and the copy goes with the work folder");
    }

    // spec: SEC-037
    #[test]
    fn sec_037_the_export_says_so_when_the_system_cannot_confine_the_programs() {
        let f = Fake::new("unconfined-note");
        // a LuaLaTeX that needs nothing but its own folder (the policy reads the folder of the programs and the template folders)
        script(&f.dir.join("bin"), "lualatex", "for a; do last=$a; done\nstem=${last%.tex}\necho ok > \"$stem.log\"; echo '%PDF-1.5 fake' > \"$stem.pdf\"");
        let mut engine = f.engine();
        engine.confine = true;
        let work = WorkDir::new().unwrap();
        work.write("main.tex", b"\\documentclass{article}").unwrap();
        let out = compile(&engine, work, "main.tex", &Options { tex_inputs: vec![f.dir.join("templates")], ..Options::default() }).unwrap_or_else(|e| panic!("{e}"));
        #[cfg(target_os = "linux")]
        let confined = crate::sandbox::available();
        #[cfg(not(target_os = "linux"))]
        let confined = cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file();
        assert_eq!(out.warnings.iter().any(|w| w == UNCONFINED_WARNING), !confined, "{:?}", out.warnings);
        // a compile that is not meant to be confined says nothing
        engine.confine = false;
        let work = WorkDir::new().unwrap();
        work.write("main.tex", b"\\documentclass{article}").unwrap();
        let open = compile(&engine, work, "main.tex", &Options::default()).unwrap();
        assert!(!open.warnings.iter().any(|w| w == UNCONFINED_WARNING));
    }

    // spec: SEC-037
    #[test]
    fn sec_037_the_policy_of_the_sandbox_reads_the_trees_of_tex_and_the_templates_and_writes_in_the_work_folder_only() {
        let f = Fake::new("policy");
        let shared = f.dir.join("shared-var");
        tex_with_cache(&f, &shared);
        let work = f.dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let mut engine = f.engine();
        engine.confine = true;
        let templates = vec![f.dir.join("templates")];
        let set = setup(&engine, &work, &templates, None).unwrap();
        let policy = set.policy.expect("a confined engine has a policy");
        assert!(policy.read.iter().any(|p| p == Path::new("/usr")) && policy.read.contains(&templates[0]));
        assert!(policy.read.iter().any(|p| p == Path::new("/r")) && policy.read.iter().any(|p| p == Path::new("/sc")), "the trees kpsewhich names");
        assert!(!policy.read.iter().any(|p| p == &shared), "the shared cache is not read by the programs, its copy is: {:?}", policy.read);
        assert_eq!(policy.write, [work.clone(), std::path::PathBuf::from("/dev/null")]);
        // spec: SEC-060 (lualatex, biber, luaotfload-tool and kpsewhich talk to no daemon)
        assert!(policy.unix_sockets.is_empty(), "the TeX programs make no unix socket");
        assert!(!policy.read.iter().any(|p| p == Path::new("/home") || p == Path::new("/tmp") || p == Path::new("/")), "no folder with other people's files");
        // an engine that is not confined has no policy but the private cache all the same
        engine.confine = false;
        let other = f.dir.join("other-work");
        std::fs::create_dir_all(&other).unwrap();
        let open = setup(&engine, &other, &[], None).unwrap();
        assert!(open.policy.is_none() && other.join("texmf-var/luatex-cache").is_dir());
    }
}

#[cfg(target_os = "linux")]
mod real {
    use super::*;
    use crate::pdf::tex::engine::{self, Engine, Kind};
    use std::path::{Path, PathBuf};

    /// The LuaLaTeX of this computer (the managed TeX Live of the user's data folder, else the one in `PATH`), or None with a printed note.
    fn real_engine() -> Option<Engine> {
        if !crate::sandbox::available() {
            eprintln!("skipping: this kernel has no Landlock");
            return None;
        }
        // the data folder of the user as the system names it (the test process has a folder of its own, DEV-047)
        let data = [std::env::var_os("XDG_DATA_HOME").map(PathBuf::from), std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))];
        let managed = data.into_iter().flatten().find_map(|d| engine::managed_bin_dir(&engine::managed_root(&d)));
        let found = managed.or_else(|| engine::find_in_path("lualatex", std::env::var_os("PATH").as_deref()).filter(|d| engine::find_in_path("biber", Some(d.as_os_str())).is_some()));
        let Some(bin) = found else {
            eprintln!("skipping: no LuaLaTeX with biber here");
            return None;
        };
        let mut e = Engine::new(Kind::Managed, bin);
        e.confine = true;
        Some(e)
    }

    const BIB: &str = "@book{k, author = {Doe, Jane}, title = {Notes}, year = {2020}}\n";

    fn document(extra: &str) -> String {
        format!("\\documentclass{{article}}\n\\usepackage[backend=biber]{{biblatex}}\n\\addbibresource{{refs.bib}}\n\\begin{{document}}\n{extra}\nSee \\cite{{k}}.\n\\printbibliography\n\\end{{document}}\n")
    }

    fn run(engine: &Engine, dir: &Path, text: &str) -> Result<CompileOutput, CompileError> {
        let bib = dir.join("refs.bib");
        std::fs::write(&bib, BIB).unwrap();
        let work = WorkDir::new().unwrap();
        work.write("main.tex", text.as_bytes()).unwrap();
        compile(engine, work, "main.tex", &Options { bib_files: vec![bib], ..Options::default() })
    }

    // spec: SEC-037
    #[test]
    fn sec_037_a_document_with_a_bibliography_compiles_in_the_sandbox() {
        let Some(engine) = real_engine() else { return };
        let dir = test_dir::TestDir::new("sandbox-tex-ok");
        let out = run(&engine, &dir, &document("")).unwrap_or_else(|e| panic!("{e}\n{}", e.log_tail));
        assert!(out.pdf.starts_with(b"%PDF") && out.runs >= 2, "biber ran and the document was set again: {} runs", out.runs);
        assert!(!out.warnings.iter().any(|w| w.contains("biber could not be started")), "{:?}", out.warnings);
    }

    // spec: SEC-037
    #[test]
    fn sec_037_lua_in_a_document_reads_no_file_outside_and_writes_none_outside_the_work_folder() {
        let Some(engine) = real_engine() else { return };
        let dir = test_dir::TestDir::new("sandbox-tex-lua");
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "private").unwrap();
        let canary = dir.join("written.txt");
        let lua = |p: &PathBuf| p.display().to_string().replace('\\', "/");
        // the Lua stops the run when it could read the file, and tries to make a file (LuaTeX's own `openout_any` already
        // keeps `io.open` from writing outside the folder; the sandbox keeps every other way)
        let hostile = document(&format!(
            "\\directlua{{local f = io.open('{s}', 'r'); local g = io.open('{c}', 'w'); if g then g:write('x'); g:close() end; if f then f:close(); tex.error('the file was read') end}}",
            s = lua(&secret),
            c = lua(&canary)
        ));
        let confined = run(&engine, &dir, &hostile);
        assert!(confined.is_ok(), "the program was kept from the files: {:?}", confined.err().map(|e| e.to_string()));
        assert!(!canary.exists(), "nothing was written outside the work folder");
        // the same document without the sandbox reads the file: the test shows what the sandbox changes
        let mut open = engine.clone();
        open.confine = false;
        let free = run(&open, &dir, &hostile);
        assert!(free.as_ref().is_err_and(|e| e.to_string().contains("the file was read") || e.log_tail.contains("the file was read")), "without the sandbox the file is read: {:?}", free.map(|o| o.runs).map_err(|e| e.to_string()));
    }

    // spec: SEC-037
    #[test]
    fn sec_037_a_bibliography_from_the_web_is_not_fetched() {
        let Some(engine) = real_engine() else { return };
        let dir = test_dir::TestDir::new("sandbox-tex-remote");
        let text = document("").replace("\\addbibresource{refs.bib}", "\\addbibresource{refs.bib}\n\\addbibresource{http://127.0.0.1:9/more.bib}");
        let e = run(&engine, &dir, &text).unwrap_err();
        assert!(e.headline.contains("cannot be used"), "{e}");
    }
}

#[cfg(unix)]
mod options {
    use super::*;
    use crate::pdf::tex::compile_tests::fake::{script, Fake};
    use crate::pdf::tex::engine::{Engine, Kind};
    use std::ffi::OsString;

    // spec: EXT-268
    #[test]
    fn ext_268_the_options_of_a_latex_engine_name_the_tex_folder_and_the_trees_kpsewhich_finds_and_nothing_else() {
        let f = Fake::new("latex-options");
        f.lualatex();
        let tree = |name: &str| f.dir.join(name).display().to_string();
        // the nine variables of `trees`: root, home, local, var, sysvar, config, sysconfig, selfauto, cache; the cache folders are the helper's own, a relative one is no tree, and a tree named twice counts once
        let line = [tree("a"), tree("b"), tree("a"), tree("var"), tree("sysvar"), "rel/x".to_string(), tree("c"), tree("a"), tree("cache")].join("|");
        script(&f.dir.join("bin"), "kpsewhich", &format!("echo '{line}'"));
        let work = f.dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let latex = latex_options(&f.engine(), &work, None).unwrap();
        assert_eq!(latex.tex_bin, f.dir.join("bin").display().to_string());
        assert_eq!(latex.tex_trees, [tree("a"), tree("b"), tree("sysvar"), tree("c")]);
        // what the helper's sandbox reads is built from exactly these
        let read = engine_read(&latex);
        assert!(read.contains(&f.dir.join("bin")) && read.contains(&f.dir.join("a")));
    }

    // spec: EXT-268
    #[test]
    fn ext_268_the_tex_of_the_computer_is_named_by_the_folder_of_the_lualatex_in_the_path_and_none_there_is_an_error() {
        let f = Fake::new("latex-options-path");
        f.lualatex();
        let work = f.dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        // an engine of the computer's TeX has no folder of its own: `lualatex` is looked for in the given PATH
        let system = Engine::new(Kind::System, std::path::PathBuf::new());
        let path: OsString = std::env::join_paths([f.dir.join("elsewhere"), f.dir.join("bin")]).unwrap();
        assert_eq!(latex_options(&system, &work, Some(&path)).unwrap().tex_bin, f.dir.join("bin").display().to_string());
        let nothing: OsString = f.dir.join("elsewhere").into_os_string();
        assert!(latex_options(&system, &work, Some(&nothing)).unwrap_err().contains("no lualatex in PATH"));
        assert!(latex_options(&system, &work, None).is_err());
        // a relative folder is no folder to name
        assert!(latex_options(&Engine::new(Kind::Managed, std::path::PathBuf::from("texlive/bin")), &work, None).unwrap_err().contains("not an absolute path"));
    }

    // spec: EXT-280
    #[test]
    fn ext_280_the_font_names_database_is_built_once_where_it_is_missing_and_left_alone_where_it_is() {
        let f = Fake::new("font-names");
        f.lualatex();
        let cache = f.dir.join("cache");
        let calls = f.state().join("tool-calls");
        // the cache folder is all of TEXMFCACHE, TEXMFSYSVAR and TEXMFVAR; the stand-in of luaotfload-tool makes the database there and counts its starts
        let at = |name: &str| f.dir.join(name).display().to_string();
        let line = [at("r"), at("h"), at("l"), cache.display().to_string(), cache.display().to_string(), at("c"), at("sc"), at("auto"), cache.display().to_string()].join("|");
        script(&f.dir.join("bin"), "kpsewhich", &format!("echo '{line}'"));
        let database = cache.join("luatex-cache").join("generic").join("names");
        script(&f.dir.join("bin"), "luaotfload-tool", &format!("echo \"$@\" >> '{}'\nmkdir -p '{d}'\necho db > '{d}/luaotfload-names.luc'", calls.display(), d = database.display()));
        let work = f.dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        assert!(!database.exists());
        assert!(ensure_font_names(&f.engine(), &work, None), "the database is there afterwards");
        assert!(database.join("luaotfload-names.luc").is_file());
        assert_eq!(std::fs::read_to_string(&calls).unwrap().trim(), "--update", "built by the program itself, with no document");
        // once it is there nothing is started again
        assert!(ensure_font_names(&f.engine(), &work, None));
        assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);
        // a TeX that names no cache folder has none to keep a database in: nothing is built, and the answer is no
        let none = Fake::new("font-names-none");
        none.lualatex();
        script(&none.dir.join("bin"), "kpsewhich", "echo '||||||||'");
        script(&none.dir.join("bin"), "luaotfload-tool", &format!("echo again >> '{}'", none.state().join("tool-calls").display()));
        std::fs::create_dir_all(none.dir.join("work")).unwrap();
        assert!(!ensure_font_names(&none.engine(), &none.dir.join("work"), None));
        assert!(!none.state().join("tool-calls").exists());
        // a build that makes no database is told as it is: no
        let broken = Fake::new("font-names-broken");
        broken.lualatex();
        let c = broken.dir.join("cache");
        script(&broken.dir.join("bin"), "kpsewhich", &format!("echo '/r|/h|/l|{0}|{0}|/c|/sc|/auto|{0}'", c.display()));
        script(&broken.dir.join("bin"), "luaotfload-tool", "exit 1");
        std::fs::create_dir_all(broken.dir.join("work")).unwrap();
        assert!(!ensure_font_names(&broken.engine(), &broken.dir.join("work"), None));
    }
}
