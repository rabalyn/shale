//! How the user guide reaches the web (rabalyn/shale#831): the release builds it as a website and attaches it, a
//! workflow deploys Pages from the release files, and a landing checks that it builds. The deployment and the release
//! only run on GitHub, so what can be checked here is how the workflows are written; the check of a landing is run
//! for real (it needs `hugo` and skips with a note without it, BUILD-018).

use std::fs;
use std::path::PathBuf;

fn read(file: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

// spec: BUILD-050
#[test]
fn build_050_every_release_carries_the_guide_site_with_its_checksum_and_attestation() {
    let gh = read(".github/workflows/build.yml");
    // built by the job linux with the program just built, with Hugo and Pagefind installed before
    assert!(gh.contains("sh scripts/install-hugo.sh \"$RUNNER_TEMP/site-tools\"") && gh.contains("sh scripts/install-pagefind.sh \"$RUNNER_TEMP/site-tools\""));
    assert!(gh.contains(r#"GUIDE_SITE="shale-userguide-site-${LABEL}.tar.gz""#));
    assert!(gh.contains(r#"SHALE=target/dist/shale sh scripts/userguide-site.sh --version "$LABEL" --out "release/$GUIDE_SITE""#));
    // a checksum file like the others, checked
    assert!(gh.contains(r#""$KEYMAP" "$GUIDE_SITE" "$EXT_CHROMIUM" "$EXT_FIREFOX"; do sha256sum"#), "the site file has no checked .sha256 file");
    // the job release: its name, the check of the files (two more than before), the attestation, its verification
    assert!(gh.contains(r#"echo "guidesite=shale-userguide-site-${LABEL}.tar.gz" >> "$GITHUB_OUTPUT""#));
    assert!(gh.contains("steps.files.outputs.keymap }} ${{ steps.files.outputs.guidesite }}"), "the release job does not check the file");
    assert!(gh.contains(r#"test "$(ls | wc -l)" = 18"#), "the release holds eighteen files");
    assert!(gh.contains("release/${{ steps.files.outputs.guidesite }}\n") && gh.contains("release/${{ steps.files.outputs.guidesite }}.sha256\n"), "the file and its checksum are not attested");
    assert!(gh.contains(r#""$GUIDESITE" "$GUIDESITE.sha256"; do"#), "the file and its checksum are not verified against the attestation");
    assert_eq!(gh.matches("GUIDESITE: ${{ steps.files.outputs.guidesite }}").count(), 2, "the verify and publish steps do not know the file");
    assert!(gh.contains("## User guide online"), "the release notes do not name the file");
    assert!(gh.contains("gh release upload \"$GITHUB_REF_NAME\" release/*"), "the release uploads everything in release/");
}

// spec: BUILD-050
#[test]
fn build_050_the_site_file_is_named_after_the_version() {
    let gh = read(".github/workflows/build.yml");
    // the label is the version of the tag; only a version tag `vX.Y.Z` starts the workflow (a check tag `vX.Y.Z-rc.N` does not)
    assert!(gh.contains("tags: ['v*', '!v*-*']"));
    assert!(gh.contains(r#"refs/tags/v*) LABEL="${GITHUB_REF_NAME#v}" ;;"#));
    // and the assembly looks for exactly that name
    let assemble = read("scripts/pages-assemble.sh");
    assert!(assemble.contains(r#"file="shale-userguide-site-$v.tar.gz""#));
    assert!(assemble.contains("grep -E '^v[0-9]+\\.[0-9]+\\.[0-9]+$'"), "only a release vX.Y.Z has a guide");
}

// spec: BUILD-051
#[test]
fn build_051_a_release_starts_the_pages_workflow_on_main() {
    let gh = read(".github/workflows/build.yml");
    let at = gh.find("\n  pages:\n").expect("the job pages");
    let job = &gh[at..gh[at + 1..].find("\n  bench:").map_or(gh.len(), |e| at + 1 + e)];
    assert!(job.contains("needs: release") && job.contains("if: startsWith(github.ref, 'refs/tags/v')"), "after the release, for tags only");
    assert!(job.contains("actions: write") && !job.contains("contents: write") && !job.contains("pages: write"), "only what it needs");
    assert!(job.contains("gh workflow run pages.yml --ref main"));
    // the Pages workflow: one deployment holds everything, made by the script, with the token for issues
    let pages = read(".github/workflows/pages.yml");
    assert!(pages.contains("  workflow_dispatch:\n") && !pages.contains("pull_request") && !pages.contains("tags:"), "by hand, on main, never for a tag or a pull request");
    assert!(pages.contains("sh scripts/pages-assemble.sh --out _site --keymap docs/keymap/index.html --archive docs/userguide-versions.toml"));
    assert!(pages.contains("      issues: write") && pages.contains("GH_TOKEN: ${{ github.token }}"));
    assert!(pages.contains("      - docs/userguide-versions.toml\n"), "the archive list is a reason to deploy");
    assert!(pages.contains("      attestations: read") && !pages.contains("attestations: write"), "the site files are verified, never attested here");
    assert!(!pages.contains("contents: write"));
    // the script is executable by `sh` as the workflow runs it
    assert!(read("scripts/pages-assemble.sh").starts_with("#!/bin/sh\n"));
}

// spec: DEV-018, BUILD-050
#[test]
fn dev_018_the_guide_settings_publish_every_note_and_name_the_address() {
    let settings: serde_json::Value = serde_json::from_str(&read("docs/userguide/.shale/settings.json")).unwrap();
    let publish = &settings["publish"];
    assert_eq!(publish["enabled"], true);
    assert_eq!(publish["all_notes"], true, "every note");
    assert_eq!(publish["private_types"], serde_json::json!(["person"]), "the People note too");
    assert_eq!(publish["site_address"], "https://rabalyn.github.io/shale/guide/");
    // nothing is pushed anywhere by the guide's own settings
    assert!(publish.get("url").is_none() && publish.get("exclude_folders").is_none() && publish.get("exclude_tags").is_none());
    // the archive list is there and valid
    let list: toml::Table = read("docs/userguide-versions.toml").parse().unwrap();
    assert!(list["archived"].is_array());
}

#[cfg(unix)]
mod check {
    use std::path::Path;
    use std::process::Command;

    fn run(dir: &Path) -> std::process::Output {
        // the program just built by cargo, so no second build is started
        // the settings and data of this computer are not read
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        Command::new("sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/userguide-site.sh"))
            .arg("--check")
            .env("SHALE", env!("CARGO_BIN_EXE_shale"))
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("HOME", dir.join("home"))
            .env("TMPDIR", dir.join("tmp"))
            .output()
            .unwrap()
    }

    // spec: DEV-062, DEV-018, DEV-047
    #[test]
    fn dev_062_the_guide_builds_as_a_site_with_its_own_settings() {
        let dir = test_dir::TestDir::new("guide-site-check");
        let out = run(&dir);
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        // the export drew the guide's diagrams, whose helper keeps fonts in its cache (MERM-021): that is the script's own,
        // so the caller's cache (the person's, or the landing's sandbox) has no `shale` folder afterwards (DEV-047)
        assert!(!dir.join("cache").join("shale").exists(), "the guide check wrote into the caller's cache");
        // without Hugo the check says so and passes (BUILD-018)
        if said.contains("hugo is not installed") {
            println!("skipping: hugo is not installed");
            return;
        }
        assert!(said.contains("the guide builds as a site: "), "{said}");
    }

    // spec: DEV-062
    #[test]
    fn dev_062_land_runs_the_guide_site_check() {
        let land = super::read("scripts/land.sh");
        assert!(land.contains(r#"s "the guide builds as a website (DEV-062)" sh scripts/userguide-site.sh --check"#), "land.sh does not run the check");
        // after the tests, where the program is built
        let (tests, check) = (land.find(r#"nextest_steps "nextest run" "${NEXTEST_THREADS[@]}""#).unwrap(), land.find("the guide builds as a website").unwrap());
        assert!(tests < check);
    }
}
