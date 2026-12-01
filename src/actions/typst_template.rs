//! `typst-template install <entry>` (CLI-038, TYP-013): install a template of the Typst Universe catalogue the way the Install button of
//! the PDF dialog does (TYP-012): `Store::install` fetches only what the entry pins, checks every SHA-256, unpacks with the safe
//! unpacker, refuses a WebAssembly plugin and keeps the packages in the data folder (USE-028).

use super::{Ctx, Failure, Outcome};
use crate::cli::parse::Invocation;

/// The world of this command that a test replaces: the catalogue, the folder of the packages and where they come from.
#[cfg(feature = "typst")]
pub struct World {
    pub catalogue: Vec<crate::pdf::typst::packages::Entry>,
    pub store: crate::pdf::typst::packages::Store,
    pub fetch: std::sync::Arc<dyn crate::pdf::typst::packages::Fetch>,
}

#[cfg(feature = "typst")]
impl World {
    /// The catalogue of the program, the data folder of the user and packages.typst.org.
    pub fn real() -> World {
        use crate::pdf::typst::packages;
        World { catalogue: packages::catalogue().to_vec(), store: packages::default_store(), fetch: std::sync::Arc::new(packages::Http) }
    }
}

#[cfg(feature = "typst")]
pub fn install(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    use serde_json::json;
    let id = inv.arg(0).unwrap_or_default();
    let real;
    let world = match &ctx.env.typst {
        Some(w) => w,
        None => {
            real = World::real();
            &real
        }
    };
    let Some(entry) = world.catalogue.iter().find(|e| e.id == id) else {
        let ids: Vec<&str> = world.catalogue.iter().map(|e| e.id.as_str()).collect();
        return Err(Failure::usage(format!("There is no Typst template {id:?} in the catalogue: {}", ids.join(", "))));
    };
    let packages: Vec<String> = entry.packages().map(|p| p.spec()).collect();
    let data = |installed: bool, already: bool| json!({ "entry": entry.id, "title": entry.title, "packages": packages, "installed": installed, "alreadyInstalled": already });
    if world.store.installed(entry) {
        return Ok(Outcome::new(format!("The Typst template “{}” is installed already.", entry.title), data(true, true)));
    }
    if ctx.global.dry_run {
        let text = format!("“{}” ({}) would be installed: {} from packages.typst.org.", entry.title, entry.licence, packages.join(", "));
        return Ok(Outcome::new(text, data(false, false)));
    }
    // the packages of the user are written: the window does it, or no window runs (CLI-014)
    let _lock = ctx.instance_lock("the Typst packages")?;
    (ctx.say)(&format!("installing the Typst template “{}”: {}", entry.title, packages.join(", ")));
    world.store.install(entry, &*world.fetch, &ctx.cancel.flag()).map_err(|why| {
        if ctx.cancel.is_cancelled() {
            Failure::new(crate::cli::exit::Exit::Interrupted, "interrupted")
        } else {
            Failure::failed(format!("“{}” could not be installed: {why}", entry.title))
        }
    })?;
    Ok(Outcome::new(format!("The Typst template “{}” is installed ({}).", entry.title, packages.join(", ")), data(true, false)))
}

#[cfg(not(feature = "typst"))]
pub fn install(_: &Invocation, _: &Ctx) -> Result<Outcome, Failure> {
    Err(Failure::failed("This build of Shale has no Typst engine, so there are no Typst templates to install"))
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "typst")]
    mod with_typst {
        use super::super::*;
        use crate::actions::test_support::{cli, env};
        use crate::pdf::tex::archive::sha256_hex;
        use crate::pdf::typst::packages::Store;
        use crate::pdf::typst::packages_tests::{fixture_archive, fixture_entry, Fake};
        use std::sync::Arc;

        /// The world of the fixture: its entry pinned to `pinned`, a store in the test folder and a registry in memory.
        fn world(d: &test_dir::TestDir, archive: Vec<u8>, pinned: &str) -> (crate::actions::Env, Arc<Fake>) {
            let fake = Arc::new(Fake::new(archive));
            let mut e = env(d.path());
            e.typst = Some(World { catalogue: vec![fixture_entry(pinned)], store: Store::new(d.join("packages")), fetch: fake.clone() });
            (e, fake)
        }

        // spec: CLI-038
        #[test]
        fn cli_038_install_fetches_the_pinned_package_into_the_store_and_a_second_run_fetches_nothing() {
            let d = test_dir::TestDir::new("cli-typst-install");
            let archive = fixture_archive();
            let sum = sha256_hex(&archive);
            let (e, fake) = world(&d, archive.clone(), &sum);
            let (code, out, err) = cli(&["typst-template", "install", "fixture-thesis"], e);
            assert_eq!((code, err.as_str()), (0, "shale: installing the Typst template “Fixture thesis”: @preview/fixture-thesis:0.1.0\n"), "{out}");
            assert_eq!(out, "The Typst template “Fixture thesis” is installed (@preview/fixture-thesis:0.1.0).\n");
            assert_eq!(*fake.asked.lock().unwrap(), ["https://packages.typst.org/preview/fixture-thesis-0.1.0.tar.gz"]);
            assert!(Store::new(d.join("packages")).installed(&fixture_entry(&sum)));
            // again: installed already, no request, and --json says so
            let (e, fake) = world(&d, archive, &sum);
            let (code, out, _) = cli(&["typst-template", "install", "fixture-thesis", "--json"], e);
            assert_eq!(code, 0);
            assert!(out.contains("\"alreadyInstalled\":true") || out.contains("\"alreadyInstalled\": true"), "{out}");
            assert!(fake.asked.lock().unwrap().is_empty());
        }

        // spec: CLI-038
        #[test]
        fn cli_038_a_wrong_checksum_is_exit_1_and_nothing_is_unpacked_and_a_dry_run_fetches_nothing() {
            let d = test_dir::TestDir::new("cli-typst-install-bad");
            let archive = fixture_archive();
            // the entry pins another archive than the registry sends
            let (e, _) = world(&d, archive.clone(), &sha256_hex(b"something else"));
            let (code, out, err) = cli(&["typst-template", "install", "fixture-thesis"], e);
            assert_eq!(code, 1, "{out} {err}");
            assert!(err.contains("could not be installed") && err.contains("the pinned"), "{err}");
            assert!(!d.join("packages/preview").exists(), "nothing is unpacked");
            // --dry-run says what it would do and asks the registry for nothing
            let (e, fake) = world(&d, archive, &sha256_hex(b"something else"));
            let (code, out, _) = cli(&["typst-template", "install", "fixture-thesis", "--dry-run"], e);
            assert_eq!(code, 0);
            assert!(out.contains("would be installed") && out.contains("@preview/fixture-thesis:0.1.0"), "{out}");
            assert!(fake.asked.lock().unwrap().is_empty());
        }

        // spec: CLI-038
        #[test]
        fn cli_038_an_entry_that_is_not_in_the_catalogue_or_is_missing_is_a_usage_error() {
            let d = test_dir::TestDir::new("cli-typst-install-usage");
            let archive = fixture_archive();
            let sum = sha256_hex(&archive);
            let (e, _) = world(&d, archive.clone(), &sum);
            let (code, _, err) = cli(&["typst-template", "install", "nope"], e);
            assert_eq!(code, 2);
            assert!(err.contains("\"nope\"") && err.contains("fixture-thesis"), "the catalogue is listed: {err}");
            let (e, _) = world(&d, archive.clone(), &sum);
            let (code, _, err) = cli(&["typst-template", "install"], e);
            assert_eq!(code, 2);
            assert!(err.contains("shale typst-template install <entry>"), "{err}");
            let (e, _) = world(&d, archive, &sum);
            assert_eq!(cli(&["typst-template", "frobnicate"], e).0, 2);
        }

        // spec: CLI-038
        #[test]
        fn cli_038_the_shipped_catalogue_is_the_default_and_the_not_installed_message_names_the_command() {
            let shipped = crate::pdf::typst::packages::catalogue();
            assert!(World::real().catalogue == shipped && !shipped.is_empty());
            let said = crate::pdf::typst::packages::not_installed(&shipped[0]);
            assert!(said.contains(&format!("shale typst-template install {}", shipped[0].id)) && said.contains("press Install"), "{said}");
        }
    }

    // spec: CLI-038
    #[cfg(not(feature = "typst"))]
    #[test]
    fn cli_038_a_build_without_the_feature_typst_says_so_and_ends_with_exit_1() {
        use crate::actions::test_support::{cli, env};
        let d = test_dir::TestDir::new("cli-typst-install-none");
        let (code, _, err) = cli(&["typst-template", "install", "modern-hsh-thesis"], env(d.path()));
        assert_eq!(code, 1);
        assert!(err.contains("no Typst engine"), "{err}");
    }
}
