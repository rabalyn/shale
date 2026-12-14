//! What the host's TeX tools and the add-on's sandbox need to know of a TeX (SEC-037, EXT-268, EXT-269, EXT-280): the options a `latex` engine is given (the folder of the programs and the
//! trees `kpsewhich` names), the font names database the host builds where the helper's sandbox cannot write, and what the sandbox of the helper reads. The private font cache, the bibliographies
//! biber is given and the clean environment of a compile moved to the add-on and are tested in its crate (`crates/shale-addon-latex/src/confine.rs`, `compile_tests.rs`, `env_tests.rs`).

#[cfg(unix)]
use super::compile_tests::fake::{script, Fake};
#[cfg(unix)]
use super::engine::{Engine, Kind};

#[cfg(unix)]
mod options {
    use super::super::confine::*;
    use super::{script, Engine, Fake, Kind};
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
    fn ext_268_a_compile_is_given_the_trees_the_look_for_the_tex_kept_and_runs_no_program() {
        let f = Fake::new("latex-options-cached");
        // no `kpsewhich` here: nothing is asked, the trees are the ones of the look for the TeX
        let mut engine = f.engine();
        engine.tex_trees = vec!["/r".to_string(), "/sc".to_string()];
        let latex = latex_options_with(&engine, &engine.tex_trees, None).unwrap();
        assert_eq!((latex.tex_bin, latex.tex_trees), (f.dir.join("bin").display().to_string(), vec!["/r".to_string(), "/sc".to_string()]));
        // the trees are the ones of `kpsewhich` as the look for the TeX asks for them: absolute, once each, none of the two that hold the font cache
        f.lualatex();
        let tree = |name: &str| f.dir.join(name).display().to_string();
        script(&f.dir.join("bin"), "kpsewhich", &format!("echo '{}'", [tree("a"), tree("a"), tree("b"), tree("var"), "rel".to_string(), tree("c"), tree("d"), tree("e"), tree("cache")].join("|")));
        let work = f.dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        assert_eq!(tex_trees(&f.engine(), &work), [tree("a"), tree("b"), tree("c"), tree("d"), tree("e")]);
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

    // spec: EXT-280, SEC-037
    #[test]
    fn ext_280_the_font_names_database_is_built_once_where_it_is_missing_and_left_alone_where_it_is() {
        let f = Fake::new("font-names");
        f.lualatex();
        let cache = f.dir.join("cache");
        let calls = f.state().join("tool-calls");
        // the cache folder is all of TEXMFCACHE, TEXMFSYSVAR and TEXMFVAR; the stand-in of luaotfload-tool makes the database there and counts its starts
        let at = |name: &str| f.dir.join(name).display().to_string();
        let line = [at("r"), at("h"), at("l"), cache.display().to_string(), cache.display().to_string(), at("c"), at("sc"), at("auto"), cache.display().to_string()].join("|");
        let asked = f.state().join("kpsewhich-calls");
        script(&f.dir.join("bin"), "kpsewhich", &format!("echo x >> '{}'\necho '{line}'", asked.display()));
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
        // and where the TeX keeps its files is asked of kpsewhich once for the session, not by every compile
        assert_eq!(std::fs::read_to_string(&asked).unwrap().lines().count(), 1, "kpsewhich was started once for two calls");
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
