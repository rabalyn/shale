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
    assert!(gh.contains(r#"test "$(ls | wc -l)" = 14"#), "the release holds fourteen files (BUILD-086)");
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
            .env("XDG_STATE_HOME", dir.join("state"))
            // nor is a running Shale of this computer asked: its socket is in the session's runtime folder (CLI-015)
            .env_remove("XDG_RUNTIME_DIR")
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
        // the export drew the guide's diagrams, whose helper keeps fonts in its cache (MERM-021), and it took the lock on the vault in
        // the data folder: both are the script's own, so the caller's folders (the person's, or the landing's sandbox) have no
        // `shale` folder afterwards (DEV-047)
        for folder in ["cache", "data", "config", "state"] {
            assert!(!dir.join(folder).join("shale").exists(), "the guide check wrote into the caller's {folder} folder");
        }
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
        let (tests, check) = (land.find(r#"tests_with_coverage "${NEXTEST_THREADS[@]}""#).expect("the test step of the checks"), land.find(r#"s "the guide builds as a website"#).unwrap());
        assert!(tests < check);
    }
}

/// The text of one job of a workflow: from its header to the header of `next` (or the end).
fn job(workflow: &str, name: &str, next: Option<&str>) -> String {
    let at = workflow.find(&format!("\n  {name}:\n")).unwrap_or_else(|| panic!("the job {name}"));
    let rest = &workflow[at + 1..];
    let end = next.map_or(rest.len(), |n| rest.find(&format!("\n  {n}:\n")).unwrap_or_else(|| panic!("the job {n}")));
    rest[..end].to_string()
}

fn line_with<'a>(text: &'a str, needle: &str) -> &'a str {
    text.lines().find(|l| l.contains(needle)).unwrap_or_else(|| panic!("no line with {needle}"))
}

// spec: BUILD-057, BUILD-046
#[test]
fn build_057_the_pages_workflow_builds_the_preview_in_a_read_only_job_and_deploys_without_it_when_it_fails() {
    let pages = read(".github/workflows/pages.yml");
    let preview = job(&pages, "preview", Some("deploy"));
    let deploy = job(&pages, "deploy", None);
    assert!(preview.contains("\n    steps:\n") && !preview.contains("name: Deploy"), "the jobs are cut apart: {preview}");
    // the job that builds holds no right but the checkout: no write, no token, no secret, no cache, no credentials left in the checkout
    assert!(preview.contains("    permissions:\n      contents: read # the checkout\n") && !preview.contains("write") && !preview.contains("id-token"), "{preview}");
    assert!(!preview.contains("secrets.") && !preview.contains("github.token") && !preview.contains("GH_TOKEN") && !preview.contains("actions/cache"), "{preview}");
    assert!(preview.contains("persist-credentials: false") && preview.contains("timeout-minutes: "), "{preview}");
    assert!(preview.contains("runs-on: ubuntu-latest"));
    // the same toolchain and libraries as the release build, Hugo and Pagefind with the existing scripts, the guide by the script with the version dev
    let build = read(".github/workflows/build.yml");
    assert_eq!(line_with(&preview, "toolchain:").trim(), line_with(&build, "toolchain:").trim());
    let libs = "libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dev libegl1-mesa-dev curl git-lfs ffmpeg";
    assert!(build.contains(libs) && preview.contains(libs));
    assert!(preview.contains("cargo build --release --locked --bin shale"));
    assert!(preview.contains("sh scripts/install-hugo.sh \"$RUNNER_TEMP/site-tools\"") && preview.contains("sh scripts/install-pagefind.sh \"$RUNNER_TEMP/site-tools\""));
    assert!(preview.contains("SHALE=target/release/shale sh scripts/userguide-site.sh --version dev --out guide-preview/shale-userguide-site-dev.tar.gz"), "{preview}");
    // handed over as an artifact of its own name, kept shortly; the name is an output of the job (a rerun that does not build it again still finds it)
    assert!(preview.contains("uses: actions/upload-artifact@") && preview.contains("retention-days: 1"));
    assert!(preview.contains("artifact=guide-preview-${{ github.run_attempt }}") && preview.contains("artifact: ${{ steps.name.outputs.artifact }}"));
    // the pins are build.yml's own, so the workflows stay in step
    for pinned in ["actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2", "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1"] {
        assert!(preview.contains(pinned) && build.contains(pinned), "{pinned}");
    }
    let download = "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333 # v8.0.2";
    assert!(deploy.contains(download) && build.contains(download));
    // the deployment: after the preview, also when it failed, never when the run was cancelled, then without it and with a warning
    assert!(deploy.contains("    needs: preview\n") && deploy.contains("if: ${{ !cancelled() }}"), "{deploy}");
    assert!(!deploy.contains("always()"), "an always() would also run for a cancelled run");
    assert!(deploy.contains("needs.preview.result") && deploy.contains("::warning::") && deploy.contains("needs.preview.outputs.artifact"), "{deploy}");
    assert!(deploy.contains("--preview _preview/shale-userguide-site-dev.tar.gz") && deploy.contains("continue-on-error: true"), "{deploy}");
    assert!(deploy.contains(r#"sh scripts/pages-assemble.sh --out _site --keymap docs/keymap/index.html --archive docs/userguide-versions.toml "$@""#), "{deploy}");
    // nothing from the preview artifact is ever run: it is only handed to the script, which unpacks it
    for run in ["sh _preview", "bash _preview", "./_preview", "chmod", "tar -x", "source "] {
        assert!(!deploy.contains(run), "the deploy job runs `{run}`");
    }
    // a rerun: the Pages artifact has the attempt in its name, in the upload and in the deployment
    assert!(deploy.contains("name: github-pages-${{ github.run_attempt }}\n") && deploy.contains("artifact_name: github-pages-${{ github.run_attempt }}"), "{deploy}");
    // pushes of main that change the guide, the theme or its build script deploy too; and by hand
    assert!(pages.contains("      - docs/userguide/**\n") && pages.contains("      - assets/site/**\n") && pages.contains("      - scripts/userguide-site.sh\n"));
    assert!(pages.contains("  workflow_dispatch:\n"));
    // the header is no longer wrong
    assert!(!pages.contains("It builds nothing"), "the header still says that the workflow builds nothing");
}

// spec: BUILD-057, SITE-098
#[test]
fn build_057_the_preview_is_built_as_the_version_dev_and_marked() {
    let script = read("scripts/userguide-site.sh");
    // the parameter is set for the version dev only, and cleared for every other build
    assert!(script.contains("if [ \"$version\" = dev ]; then\n  export HUGO_PARAMS_PREVIEW=true\nelse\n  unset HUGO_PARAMS_PREVIEW\nfi"), "{script}");
    // the theme reads it: the robots line and the visible note, both only with the parameter
    let base = read("assets/site/theme/layouts/_default/baseof.html");
    assert!(base.contains("with site.Params.preview") && base.contains("<meta name=\"robots\" content=\"noindex\">"), "{base}");
    assert!(base.contains("unreleased development version"), "{base}");
    // the assembly puts the file below guide/dev/ and lists it as unreleased
    let assemble = read("scripts/pages-assemble.sh");
    assert!(assemble.contains("unpack \"$preview\" dev"));
    assert!(assemble.contains("\"unreleased\":true"));
}
