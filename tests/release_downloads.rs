//! The release workflow's downloads for macOS (a dmg) and Windows (BUILD-024, BUILD-017), and what GitHub and Forgejo do with a tag (FORGE-003): the jobs pack and upload
//! them; the final `release` job takes the Linux x86_64 files alone (ADR-0095, BUILD-086), attests them
//! and is the only one that may write.
//! (The workflow itself runs only on GitHub, so these tests read its text.)

use std::fs;
use std::path::PathBuf;
use test_dir::TestDir;

fn workflow() -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/build.yml")).unwrap()
}

/// The text of one top-level job (up to the next job, which starts with two spaces and a name).
fn job(text: &str, name: &str) -> String {
    let start = text.find(&format!("\n  {name}:\n")).unwrap_or_else(|| panic!("no job {name}")) + 1;
    let rest = &text[start + 1..];
    let end = rest
        .lines()
        .scan(0, |off, l| {
            let at = *off;
            *off += l.len() + 1;
            Some((at, l))
        })
        .skip(1)
        .find(|(_, l)| l.len() > 2 && l.starts_with("  ") && !l.starts_with("   ") && l.trim_end().ends_with(':'))
        .map(|(at, _)| at)
        .unwrap_or(rest.len());
    text[start..start + 1 + end].to_string()
}

// spec: BUILD-024
#[test]
fn build_024_windows_packs_its_zip_and_checks_it() {
    let wf = workflow();
    let j = job(&wf, "windows");
    assert!(j.contains("ASSET=\"shale-${LABEL}-windows-x86_64.zip\""));
    assert!(j.contains("sha256sum -c \"$ASSET.sha256\""), "the checksum is not checked");
    assert!(j.contains("cp target/dist/shale.exe ") && j.contains("scripts/userguide-dist.sh dist/shale/docs/userguide"), "program or guide missing");
    assert!(j.contains("assets/icon/shale.svg") && !j.contains(".desktop"), "the icon, and no desktop file");
    assert!(!j.contains("codesign") && !j.contains("notar"), "unsigned");
    assert!(j.contains("shell: bash"), "the packing runs in bash");
    assert!(j.contains("name: shale-windows-x86_64\n          path: release/"), "the artifact");
    // BUILD-082: the tests run beside the build, in `*-tests`
    assert!(!j.contains("cargo test"), "the download job runs no tests");
    assert!(j.contains("permissions:\n      contents: read"), "read-only");
    assert!(j.contains("7z a -tzip") && j.contains("7z t"), "the zip is made and tested with 7z");
}

// spec: BUILD-024
#[test]
fn build_024_macos_packs_an_ad_hoc_signed_app_in_a_dmg_and_checks_it() {
    let wf = workflow();
    let j = job(&wf, "macos");
    assert!(j.contains("ASSET=\"shale-${LABEL}-macos-arm64.dmg\""), "the file is a dmg");
    assert!(!j.contains("macos-arm64.tar.gz"), "no tarball any more");
    assert!(j.contains("sh scripts/macos-app.sh target/dist/shale dist \"$VERSION\""), "the bundle comes from the script");
    assert!(j.contains("shale.icns"), "the icon is checked");
    // signed ad hoc, then verified, before the dmg is made; no developer id, no notarisation
    let sign = j.find("codesign --force --deep --sign - dist/Shale.app").expect("ad-hoc signature");
    assert!(j.find("codesign --verify --deep --strict").unwrap() > sign);
    assert!(j.find("hdiutil create").unwrap() > j.find("codesign --verify").unwrap());
    assert!(!j.contains("notarytool") && !j.contains("Developer ID"), "no notarisation");
    assert!(j.contains("ln -s /Applications dist/dmg/Applications"), "the Applications link");
    // the volume size is explicit (#502): hdiutil's own guess came out too small
    assert!(j.contains("du -sm dist/dmg"), "the size comes from du of the dmg folder");
    assert!(j.contains("DMG_SIZE_MB=$(( (DMG_USED_MB * 125 + 99) / 100 + 20 ))"), "content + 25 % + 20 MB, rounded up");
    assert!(j.contains("-lt 64 ]; then DMG_SIZE_MB=64"), "a floor of 64 MB");
    assert!(j.contains("echo \"dmg volume:"), "the size is logged");
    assert!(j.contains("hdiutil create -volname \"Shale $VERSION\" -srcfolder dist/dmg -size \"${DMG_SIZE_MB}m\" -ov -format UDZO \"release/$ASSET\""));
    assert!(j.find("DMG_SIZE_MB=$((").unwrap() < j.find("hdiutil create").unwrap(), "the size is computed before the image is made");
    assert!(j.contains("hdiutil verify \"release/$ASSET\""), "the dmg is verified");
    assert!(j.contains("hdiutil attach -readonly") && j.contains("Shale.app/Contents/MacOS/shale") && j.contains("hdiutil detach"), "the dmg is attached and looked into");
    assert!(j.contains("shasum -a 256 -c \"$ASSET.sha256\""), "the checksum is not checked");
    assert!(j.contains("shell: bash"));
    assert!(j.contains("name: shale-macos-arm64\n          path: release/"), "the artifact");
    // BUILD-082: the tests run beside the build, in `*-tests`
    assert!(!j.contains("cargo test"), "the download job runs no tests");
    assert!(j.contains("permissions:\n      contents: read"), "read-only");
}

// spec: BUILD-024, SEC-068
#[test]
fn build_024_the_app_bundle_has_the_layout_and_the_info_plist_of_a_mac_app() {
    use std::process::Command;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = TestDir::new("macos-app");
    let program = dir.join("shale-dummy");
    fs::write(&program, "#!/bin/sh\n").unwrap();
    let icns = dir.join("any.icns");
    fs::write(&icns, "icns").unwrap();
    let out = dir.join("out");
    let run = |extra: &[&std::path::Path]| Command::new("sh").arg(root.join("scripts/macos-app.sh")).arg(&program).arg(&out).arg("1.2.3").args(extra).output().unwrap();
    let made = run(&[&icns]);
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let app = out.join("Shale.app/Contents");
    assert_eq!(fs::read(app.join("MacOS/shale")).unwrap(), fs::read(&program).unwrap());
    for f in ["LICENSE", "README.md", "CHANGELOG.md"] {
        assert!(app.join("Resources").join(f).is_file(), "{f} missing");
    }
    assert_eq!(fs::read(app.join("Resources/shale.icns")).unwrap(), b"icns");
    let plist = fs::read_to_string(app.join("Info.plist")).unwrap();
    for (key, value) in [
        ("CFBundleName", "<string>Shale</string>"),
        ("CFBundleDisplayName", "<string>Shale</string>"),
        ("CFBundleExecutable", "<string>shale</string>"),
        ("CFBundleIdentifier", "<string>io.github.rabalyn.shale</string>"),
        ("CFBundleShortVersionString", "<string>1.2.3</string>"),
        ("CFBundleVersion", "<string>1.2.3</string>"),
        ("CFBundlePackageType", "<string>APPL</string>"),
        ("CFBundleIconFile", "<string>shale</string>"),
        ("LSMinimumSystemVersion", "<string>11.0</string>"),
        ("LSApplicationCategoryType", "<string>public.app-category.productivity</string>"),
    ] {
        assert!(plist.contains(&format!("<key>{key}</key>\n\t{value}")), "{key} is not {value}:\n{plist}");
    }
    assert!(plist.contains("<key>NSHighResolutionCapable</key>\n\t<true/>"));
    // spec: SEC-068 (macOS 15 and newer ask before a connection to the local network, in these words)
    assert!(plist.contains("<key>NSLocalNetworkUsageDescription</key>\n\t<string>Shale connects to servers on your local network that you set up, such as your calendar, ticket or chat server.</string>"), "{plist}");
    // without an icon file and without iconutil (not on macOS): a warning, no icon, no icon key
    if Command::new("iconutil").arg("-h").output().is_err() && cfg!(not(target_os = "macos")) {
        let bare = run(&[]);
        assert!(bare.status.success());
        assert!(String::from_utf8_lossy(&bare.stderr).contains("no icon"));
        assert!(!out.join("Shale.app/Contents/Resources/shale.icns").exists());
        assert!(!fs::read_to_string(app.join("Info.plist")).unwrap().contains("CFBundleIconFile"));
    }
    // the iconset has all ten entries iconutil expects, 1024 as 512x512@2x, each from its own PNG
    let set = dir.join("shale.iconset");
    let iconset = Command::new("sh").arg(root.join("scripts/macos-app.sh")).arg("--iconset").arg(&set).output().unwrap();
    assert!(iconset.status.success(), "{}", String::from_utf8_lossy(&iconset.stderr));
    for (pixels, name) in [
        (16, "icon_16x16"),
        (32, "icon_16x16@2x"),
        (32, "icon_32x32"),
        (64, "icon_32x32@2x"),
        (128, "icon_128x128"),
        (256, "icon_128x128@2x"),
        (256, "icon_256x256"),
        (512, "icon_256x256@2x"),
        (512, "icon_512x512"),
        (1024, "icon_512x512@2x"),
    ] {
        let want = fs::read(root.join(format!("assets/icon/shale-{pixels}.png"))).unwrap();
        assert_eq!(fs::read(set.join(format!("{name}.png"))).unwrap(), want, "{name}.png is not shale-{pixels}.png");
    }
    assert_eq!(fs::read_dir(&set).unwrap().count(), 10);
    // a dev label is no bundle version number
    let dev = Command::new("sh").arg(root.join("scripts/macos-app.sh")).arg(&program).arg(&out).arg("dev-1a2b3c4").arg(&icns).output().unwrap();
    assert!(dev.status.success());
    let plist = fs::read_to_string(app.join("Info.plist")).unwrap();
    assert!(plist.contains("<string>dev-1a2b3c4</string>") && plist.contains("<key>CFBundleVersion</key>\n\t<string>0.0.0</string>"));
}

// spec: BUILD-014, BUILD-086
#[test]
fn build_086_the_release_job_needs_exactly_linux_and_its_tests_and_attests_every_released_file() {
    let wf = workflow();
    let rel = job(&wf, "release");
    assert!(rel.contains("\n    needs: [linux, linux-tests]\n"), "exactly these two jobs");
    assert!(!rel.contains("\n    if:"), "a failed, cancelled or skipped one of the two must skip the release");
    let released = ["linux", "guide", "pdf", "keymap", "guidesite", "extchromium", "extfirefox"];
    for subject in released {
        assert!(rel.contains(&format!("release/${{{{ steps.files.outputs.{subject} }}}}\n")), "{subject}: file not attested");
        assert!(rel.contains(&format!("release/${{{{ steps.files.outputs.{subject} }}}}.sha256\n")), "{subject}: checksum not attested");
    }
    assert!(rel.contains("sha256sum -c"));
    assert!(rel.contains(&format!("test \"$(ls | wc -l)\" = {}\n", released.len() * 2)), "the count: each file and its checksum");
    for var in ["ASSET", "GUIDE", "PDF", "KEYMAP", "GUIDESITE", "EXTCHROMIUM", "EXTFIREFOX"] {
        assert!(rel.contains(&format!("\"${var}\" \"${var}.sha256\"")), "{var}: not verified against the attestation");
    }
    assert!(rel.contains("--deny-self-hosted-runners") && rel.contains("gh release create"));
    assert!(rel.contains("sha256sum -c %s.sha256") && rel.contains("There are no downloads for macOS and Windows in this release."), "the notes");
    // the checks and notes come first, the page last
    assert!(rel.find("release-notes.sh").unwrap() < rel.find("Attest the build").unwrap());
    // only `release` may write, and nothing is attested or published elsewhere
    for name in ["linux", "macos", "windows"] {
        let j = job(&wf, name);
        assert!(j.contains("contents: read") && !j.contains(": write"), "{name} may write");
        assert!(!j.contains("attest-build-provenance") && !j.contains("gh release"), "{name} attests or publishes");
    }
    // the one other writer is the upload job of the benchmark results, which runs no project code (BUILD-041, FORGE-026)
    assert_eq!(wf.matches("contents: write").count(), 2);
    let up = job(&wf, "bench-upload");
    assert!(up.contains("contents: write") && !up.contains("id-token") && !up.contains("attest") && !up.contains("actions/checkout"));
    assert!(job(&wf, "bench").contains("contents: read") && !job(&wf, "bench").contains("contents: write"));
    assert_eq!(wf.matches("id-token: write").count(), 1);
    assert!(wf.contains("permissions: {}"));
}

// spec: BUILD-086
#[test]
fn build_086_no_macos_or_windows_file_can_reach_the_release() {
    let wf = workflow();
    let rel = job(&wf, "release");
    // one artifact, by its name: a pattern or "all artifacts" would take one of another system that is ready early
    assert_eq!(rel.matches("actions/download-artifact@").count(), 1);
    let download = &rel[rel.find("actions/download-artifact@").unwrap()..rel.find("name: Name the release files").unwrap()];
    assert!(download.contains("\n          name: shale-linux-x86_64\n          path: release/\n"), "{download}");
    assert!(!download.contains("pattern:") && !download.contains("merge-multiple:") && !download.contains("artifact-ids:"), "{download}");
    for name in ["macos-arm64", "windows-x86_64", ".dmg", "steps.files.outputs.macos", "steps.files.outputs.windows", "xattr", "SmartScreen", "certutil"] {
        assert!(!rel.contains(name), "the release job names {name}");
    }
    assert!(job(&wf, "linux").contains("\n          name: shale-linux-x86_64\n          path: release/\n"), "the artifact it takes");
}

// spec: BUILD-086
#[test]
fn build_086_macos_windows_and_arm64_are_still_built_and_tested_and_stay_red() {
    let wf = workflow();
    for name in ["macos", "windows", "linux-arm64-tests", "macos-tests", "windows-tests"] {
        let j = job(&wf, name);
        assert!(!j.contains("continue-on-error: true\n    ") && !j.contains("\n    if:") && !j.contains("\n    needs:"), "{name} is not run as before: {j}");
    }
}

// spec: BUILD-041
#[test]
fn build_041_the_benchmark_job_runs_after_the_release_on_all_three_systems_and_can_never_fail_it() {
    let wf = workflow();
    let bench = job(&wf, "bench");
    // after the release page is up, on tags only, not needed by anything: it cannot hold up or stop the release
    assert!(bench.contains("needs: release") && bench.contains("if: startsWith(github.ref, 'refs/tags/v')"));
    for other in ["linux", "macos", "windows", "release"] {
        assert!(!job(&wf, other).contains("bench-github.sh") && !job(&wf, other).contains("needs: bench") && !job(&wf, other).contains("needs: [bench"), "{other} depends on the benchmark job");
    }
    // one entry per system, and the run is the script that compares with the same system's earlier asset
    for system in ["linux-x86_64", "macos-arm64", "windows-x86_64"] {
        assert!(bench.contains(&format!("system: {system}")), "{system}");
    }
    assert!(bench.contains("scripts/bench-github.sh \"$GITHUB_REF_NAME\" \"${{ matrix.system }}\"") && bench.contains("fail-fast: false"));
    // never fails: the job and every step (a `uses:` or `run:` step) is continue-on-error
    assert!(bench.contains("\n    continue-on-error: true\n"), "the job itself");
    let steps = bench.split("\n      - ").skip(1).collect::<Vec<_>>();
    assert!(steps.len() >= 6);
    for step in &steps {
        assert!(step.contains("continue-on-error: true"), "a step can fail the job: {step}");
    }
    // the result is a workflow artifact, and the job `bench-upload` makes it an asset of the release (FORGE-026)
    assert!(bench.contains("actions/upload-artifact@") && !bench.contains("gh release upload"));
    let up = job(&wf, "bench-upload");
    assert!(up.contains("needs: bench") && up.contains("gh release upload \"$GITHUB_REF_NAME\" \"$f\" --clobber") && up.contains("continue-on-error: true"));
    // no cache is restored (FORGE-026)
    assert!(!bench.contains("rust-cache"));
}

// spec: BUILD-024
#[test]
fn build_024_every_action_is_pinned_by_commit() {
    let all = workflow() + &read(".github/workflows/tests.yml");
    // a workflow of this repository (`./.github/workflows/...`) is the tagged commit's own, so it has no pin
    for l in all.lines().filter(|l| l.trim_start().starts_with("- uses: ") || l.trim_start().starts_with("uses: ")).filter(|l| !l.trim_start().starts_with("uses: ./")) {
        let at = l.split('@').nth(1).unwrap_or_else(|| panic!("not pinned: {l}"));
        let sha = &at[..40];
        assert!(sha.chars().all(|c| c.is_ascii_hexdigit()) && at[40..].trim_start().starts_with("# "), "not pinned by commit: {l}");
    }
}

// spec: BUILD-012, BUILD-004
#[test]
fn build_012_github_does_not_repeat_checks_that_ran_before() {
    let wf = workflow();
    let code: String = wf.lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n");
    assert!(!code.contains("cargo clippy") && !code.contains("cargo fmt"), "land.sh and cross-check.sh run these before main");
    let linux = job(&wf, "linux");
    assert!(!linux.contains("cargo test"), "`linux-tests` runs them beside the build (BUILD-082)");
    assert!(linux.contains("cargo build --profile dist --locked") && linux.contains("name: Package"), "the Linux build and download stay");
    assert!(linux.contains("check-release.sh"), "the release check stays");
    let tests = read(".github/workflows/tests.yml");
    assert!(job(&tests, "archive").contains("cargo nextest archive --release --locked"));
    // spec: BUILD-012 (ADR-0094): Forgejo builds nothing for a tag, so a release is tested here on every system
    for name in ["linux", "linux-arm64", "macos", "windows"] {
        assert!(job(&wf, &format!("{name}-tests")).contains("uses: ./.github/workflows/tests.yml"), "{name} is tested nowhere else");
    }
    assert!(job(&wf, "linux-arm64-tests").contains("runner: ubuntu-24.04-arm"), "Linux on arm64");
}

// spec: BUILD-085: every GitHub job that compiles prints the peak memory of its compilers, also when it failed
#[test]
fn build_085_the_compiling_jobs_report_the_memory_of_the_compiler() {
    let (wf, tests) = (workflow(), read(".github/workflows/tests.yml"));
    for (name, j) in [("linux", job(&wf, "linux")), ("macos", job(&wf, "macos")), ("windows", job(&wf, "windows")), ("bench", job(&wf, "bench")), ("archive", job(&tests, "archive"))] {
        let compile = j.find("cargo build --profile dist").or_else(|| j.find("cargo nextest archive")).or_else(|| j.find("scripts/bench-github.sh")).expect("compiles");
        assert!(j.find("scripts/peak-memory.sh start").is_some_and(|at| at < compile), "{name}: sampled from before the compiling");
        let report = j.split("- name: ").find(|s| s.contains("scripts/peak-memory.sh report")).unwrap_or_else(|| panic!("{name}: no report"));
        assert!(report.contains("if: always()"), "{name}: reported when the job failed too");
    }
    // two Linux runners call tests.yml in one run: the archives must not take each other's name
    assert_eq!(tests.matches("name: tests-${{ runner.os }}-${{ runner.arch }}\n").count(), 2);
}

// spec: BUILD-087: the program and its test build are never compiled side by side, and the Linux runners have swap space before they compile
// Break: take the step "Build the programs" or one of the swap steps out.
#[test]
fn build_087_the_programs_are_built_before_the_tests_and_linux_has_swap_space_first() {
    let archive = job(&read(".github/workflows/tests.yml"), "archive");
    let at = |j: &str, what: &str| j.find(what).unwrap_or_else(|| panic!("no `{what}`"));
    let programs = at(&archive, "run: cargo build --release --locked --bins --examples\n");
    assert!(programs < at(&archive, "run: cargo nextest archive --release --locked"), "the programs first");
    assert!(at(&archive, "if: runner.os == 'Linux'\n        run: sudo sh scripts/runner-swap.sh") < programs);
    let linux = job(&workflow(), "linux");
    assert!(at(&linux, "sudo sh scripts/runner-swap.sh") < at(&linux, "cargo build --profile dist"));
}

// spec: BUILD-087: the swap script does nothing on a computer that is no runner
// Break: take the look at GITHUB_ACTIONS out of scripts/runner-swap.sh (run this test only without rights of root then).
#[cfg(unix)]
#[test]
fn build_087_the_swap_script_refuses_to_work_outside_github() {
    let out = std::process::Command::new("sh").arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/runner-swap.sh")).env_remove("GITHUB_ACTIONS").output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty() && String::from_utf8_lossy(&out.stderr).contains("only for a runner"), "{out:?}");
}

fn read(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

// spec: BUILD-039
#[test]
fn build_039_main_check_tests_every_system_on_pushes_of_main() {
    let mc = read(".github/workflows/main-check.yml");
    let code: String = mc.lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n");
    assert!(code.contains("on:\n  push:\n    branches: [main]\n  workflow_dispatch:"), "main and by hand only");
    assert!(!code.contains("tags:") && !code.contains("pull_request"), "no tags, no pull requests");
    assert!(code.contains("\npermissions: {}\n"), "no permissions by default");
    assert!(code.contains("concurrency:") && code.contains("cancel-in-progress: true"), "a newer push cancels an older run");
    assert!(!code.contains("contents: write") && !code.contains("id-token") && !code.contains("upload-artifact"), "publishes nothing");
    assert!(!code.contains("cargo clippy") && !code.contains("cargo fmt"), "land.sh runs these");
    let build = workflow();
    // both call the same tests.yml (BUILD-081): the check keeps a cache, the release none
    for (name, runner, total) in [("linux", "ubuntu-24.04", 3), ("linux-arm64", "ubuntu-24.04-arm", 3), ("macos", "macos-latest", 3), ("windows", "windows-latest", 4)] {
        let shards = (1..=total).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
        let call = |cache: bool| format!("    permissions:\n      contents: read\n    uses: ./.github/workflows/tests.yml\n    with:\n      runner: {runner}\n      shards: '[{shards}]'\n      total: {total}\n      cache: {cache}\n");
        assert!(job(&mc, name).contains(&call(true)), "{name}: main-check.yml calls tests.yml");
        assert!(job(&build, &format!("{name}-tests")).contains(&call(false)), "{name}: build.yml calls tests.yml");
        // the job runs for a push that is no release: a run on `main` tests, it is not skipped (FORGE-020)
        assert!(job(&mc, name).contains("    if: needs.gate.outputs.skip != 'true'\n"), "{name}");
    }
    assert!(!code.contains("--profile dist"), "no dist build in the daily check (BUILD-083)");
    for name in ["macos", "windows"] {
        assert!(job(&build, name).contains("cargo build --profile dist --locked"), "{name}: the shipped build is the dist profile (BUILD-044)");
    }
}

// spec: BUILD-081, BUILD-082: the tests are compiled once into a nextest archive and run in parts on other runners;
// every failure is reported, a hanging test is ended, and the doctests (which nextest does not run) run too
#[test]
fn build_081_the_tests_run_from_one_archive_in_parts_and_report_every_failure() {
    let wf = read(".github/workflows/tests.yml");
    let (archive, run) = (job(&wf, "archive"), job(&wf, "run"));
    for j in [&archive, &run] {
        assert!(j.contains("permissions:\n      contents: read") && j.contains("RUSTFLAGS: -D warnings") && j.contains("toolchain: 1.100.0"), "{j}");
        assert!(j.contains("timeout-minutes:"), "a backstop");
    }
    assert!(archive.contains("cargo nextest archive --release --locked --profile github --archive-file tests.tar.zst"), "the whole workspace (default-members)");
    assert!(!archive.contains(" -p ") && !archive.contains("--package") && !archive.contains("-E "), "nothing is filtered out");
    assert!(archive.contains("cargo test --release --locked --doc --no-fail-fast"), "doctests");
    assert!(archive.find("name: Keep the tests").unwrap() < archive.find("name: Doctests").unwrap(), "a failed doctest does not stop the other tests");
    // Break: take the step out: on Ubuntu 24.04 no program starts in the sandbox
    let (allow, tests) = (run.find("run: sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0"), run.find("cargo nextest run"));
    assert!(allow.expect("user namespaces are allowed") < tests.expect("the tests run"), "before the tests");
    assert!(run.contains("libxkbcommon-x11-0 xvfb libxdamage-dev libxtst-dev libxfixes-dev"), "the tests of a window under X11 and of the script that compiles a program for it");
    assert!(run.contains("needs: archive") && run.contains("!cancelled() && needs.archive.outputs.archived == 'true'"));
    assert!(run.contains("fail-fast: false") && run.contains("--no-fail-fast") && run.contains("--profile github"));
    assert!(run.contains("--archive-file tests.tar.zst --extract-to \"$GITHUB_WORKSPACE\""), "the paths compiled into the tests exist on the runner");
    assert!(run.contains("--partition \"slice:${{ matrix.shard }}/${{ inputs.total }}\""), "each job takes its part");
    let profile = read(".config/nextest.toml");
    let profile = profile.split("[profile.github]").nth(1).expect("the profile of GitHub");
    assert!(profile.contains("fail-fast = false") && profile.contains("slow-timeout = { period = \"300s\", terminate-after = 6 }"), "30 minutes");
    // what the host reads beside a helper is in the archive, for every add-on
    for dir in fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("crates")).unwrap() {
        let manifest = dir.unwrap().path().join("manifest.toml");
        if let Ok(text) = fs::read_to_string(&manifest) {
            let id = text.lines().find_map(|l| l.strip_prefix("id = ")).expect("an id").trim().trim_matches('"').to_string();
            assert!(profile.contains(&format!("path = \"release/shale-source-{id}.toml\"")), "{id}: its manifest is not in the archive (.config/nextest.toml)");
            // and its language files and icon pack, where its manifest names them (EXT-581, EXT-572)
            let manifest: toml::Table = text.parse().expect("a manifest is TOML");
            let pack = manifest.get("icon_pack");
            let mut data: Vec<&str> = ["file", "licences"].iter().filter_map(|k| pack?.get(k)?.as_str()).collect();
            data.extend(manifest.get("languages").map(|_| "i18n"));
            for name in data {
                assert!(profile.contains(&format!("path = \"release/shale-source-{id}.{name}\"")), "{id}: {name} is not in the archive (.config/nextest.toml)");
            }
        }
    }
    assert!(profile.contains("path = \"release/shale-source-latex.sets\""), "the template sets");
}

// spec: BUILD-018, BUILD-039, BUILD-082 (#666, #73): every part of the tests installs the same pinned Hugo,
// Pagefind and cargo-nextest as Forgejo does (the scripts pick the asset of the system and hold each version and
// checksum once), a native GnuPG, ffmpeg and git-lfs, so no test skips on one runner and not on another. On Windows
// the folder of GnuPG (the installer unpacked, because running it hangs) goes first on the path, before the gpg of
// the Git install (an MSYS build that cannot take a Windows GNUPGHOME).
#[test]
fn build_018_every_part_of_the_tests_has_the_tools_the_tests_need() {
    let wf = read(".github/workflows/tests.yml");
    let run = job(&wf, "run");
    let test_at = run.find("cargo nextest run").unwrap();
    for needed in ["brew install git-lfs", "brew install ffmpeg", "choco install ffmpeg", "brew install gnupg", "choco install gnupg --version ", "--skip-powershell", "7z x $setup", "gnupg\\bin", "$env:GITHUB_PATH"] {
        assert!(run.find(needed).is_some_and(|at| at < test_at), "{needed}");
    }
    for step in run.split("\n      - name: GnuPG").skip(1) {
        assert!(step.split("\n      - ").next().unwrap().contains("continue-on-error: true"), "a failed install only lets the tests skip");
    }
    let tools = run.split("- name: Hugo, Pagefind and cargo-nextest").nth(1).expect("the step").split("\n      - ").next().unwrap();
    assert!(tools.contains("shell: bash"), "the scripts are shell scripts (Git Bash on Windows)");
    for script in ["install-hugo.sh", "install-pagefind.sh", "install-nextest.sh"] {
        assert!(tools.contains(&format!("sh scripts/{script} \"$bin\"")), "{script}");
    }
    assert!(tools.contains(">> \"$GITHUB_PATH\""), "the folder is on the path of the test step");
    // the scripts carry the pinned versions and a SHA-256 for every asset; the workflow names no version
    let scripts = [read("scripts/install-hugo.sh"), read("scripts/install-pagefind.sh"), read("scripts/install-nextest.sh")];
    assert!(!wf.contains("0.170") && !wf.contains("1.6.0") && !wf.contains("0.9.152"), "the versions live in the scripts only");
    assert!(scripts[0].contains("VERSION=0.170.1") && scripts[1].contains("VERSION=1.6.0") && scripts[2].contains("VERSION=0.9.152"));
    for asset in ["linux-amd64.tar.gz", "linux-arm64.tar.gz", "darwin-universal.pkg", "windows-amd64.zip"] {
        assert!(scripts[0].contains(asset), "install-hugo.sh: {asset}");
    }
    for target in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl", "aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-pc-windows-msvc"] {
        assert!(scripts[1].contains(target), "install-pagefind.sh: {target}");
    }
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "universal-apple-darwin", "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
        assert!(scripts[2].contains(target), "install-nextest.sh: {target}");
    }
    for (script, hashes) in scripts.iter().zip([4, 5, 5]) {
        assert_eq!(script.matches("sha256=").count(), hashes, "a pinned hash per asset");
        for l in script.lines().filter(|l| l.trim_start().starts_with("sha256=")) {
            let h = l.trim_start().trim_start_matches("sha256=");
            assert!(h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()), "not a SHA-256: {l}");
        }
    }
}

// spec: BUILD-039
#[test]
fn build_039_the_check_keeps_its_cache_and_the_release_restores_none() {
    let (mc, build, tests) = (read(".github/workflows/main-check.yml"), workflow(), read(".github/workflows/tests.yml"));
    let pinned = "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0 # v2";
    for name in ["linux", "linux-arm64", "macos", "windows"] {
        assert!(job(&mc, name).contains("cache: true"), "{name} keeps its cache");
    }
    // the tests of every system keep a cache only when the caller asks: main saves it, and a run by hand on
    // the trial branch saves into its own scope
    let archive = job(&tests, "archive");
    assert!(archive.contains(&format!("- uses: {pinned}\n        if: ${{{{ inputs.cache }}}}")), "only with `cache`");
    assert!(archive.contains("save-if: ${{ github.ref == 'refs/heads/main' || (github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/trial/batch-0.9.0') }}"));
    assert_eq!((mc.matches("rust-cache@").count(), tests.matches("rust-cache@").count()), (0, 1));
    assert!(!job(&tests, "run").contains("cache"), "a part restores nothing but the archive");
    // FORGE-026: what a run saved is not built into a release
    assert_eq!(build.matches("rust-cache@").count() + build.matches("actions/cache").count(), 0);
    assert!(!build.contains("cache: true"));
}

// spec: BUILD-039
#[test]
fn build_039_a_release_tag_reaches_github_before_main_and_is_not_tested_twice() {
    let mc = read(".github/workflows/main-check.yml");
    let gate = job(&mc, "gate");
    assert!(gate.contains("git ls-remote --tags origin") && gate.contains("[0-9]+\\.[0-9]+\\.[0-9]+$"), "a release tag (no pre-release part) at the commit");
    assert!(gate.contains("[ \"$GITHUB_EVENT_NAME\" = push ]"), "a run by hand is never skipped");
    for name in ["linux", "macos", "windows"] {
        let j = job(&mc, name);
        assert!(j.contains("needs: gate") && j.contains("needs.gate.outputs.skip != 'true'"), "{name} waits for the gate");
    }
    let mirror = job(&read(".forgejo/workflows/ci.yml"), "mirror");
    let tag = mirror.find("          if [ \"$release\" = yes ]; then\n            push_tag").expect("the tag is pushed for a release");
    let main = mirror.find("git_gh push github \"$SHA:refs/heads/main\"").expect("main is pushed");
    assert!(tag < main, "the release tag must reach GitHub before main, or the gate finds no tag");
}

/// The top-level jobs of Forgejo's `ci.yml` as `(name, job-level if:, needs)`; `if:` is empty when absent.
fn forgejo_jobs() -> Vec<(String, String, Vec<String>)> {
    let text = fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".forgejo/workflows/ci.yml")).unwrap();
    let after = text.split("\njobs:\n").nth(1).expect("no `jobs:` in ci.yml");
    let mut jobs: Vec<(String, String, Vec<String>)> = Vec::new();
    for line in after.lines() {
        if let Some(name) = line.strip_prefix("  ").filter(|r| !r.starts_with(' ') && r.ends_with(':') && !r.starts_with('#')) {
            jobs.push((name.trim_end_matches(':').to_string(), String::new(), Vec::new()));
        } else if let Some(cond) = line.strip_prefix("    if:") {
            jobs.last_mut().expect("`if:` before any job").1 = cond.trim().to_string();
        } else if let Some(needs) = line.strip_prefix("    needs:") {
            let list = needs.trim().trim_start_matches('[').trim_end_matches(']');
            jobs.last_mut().expect("`needs:` before any job").2 = list.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
        }
    }
    jobs
}

/// Whether a job-level `if:` keeps the job from running on a tag push (a push event).
fn excludes_tag_push(cond: &str) -> bool {
    cond.contains("!= 'push'") || (cond.contains("github.event_name == ") && !cond.contains("github.event_name == 'push'"))
}

// spec: BUILD-016, FORGE-003
#[test]
fn build_016_mirror_needs_every_check_job_of_a_tag_push() {
    let jobs = forgejo_jobs();
    let names: Vec<&str> = jobs.iter().map(|j| j.0.as_str()).collect();
    let (_, mirror_if, needs) = jobs.iter().find(|j| j.0 == "mirror").expect("no job `mirror`");
    assert!(mirror_if.contains("startsWith(github.ref, 'refs/tags/v')"), "mirror no longer only runs for a v* tag: {mirror_if}");
    for n in needs {
        assert!(names.contains(&n.as_str()), "mirror needs `{n}`, which is no job of ci.yml");
    }
    for (name, cond, _) in &jobs {
        // the heavy jobs run by hand only (FORGE-002, ADR-0094): a mirror that needed one would always be skipped
        if ["build", "coverage", "env-tests"].contains(&name.as_str()) {
            assert!(cond.contains("github.event_name == 'workflow_dispatch'") && !needs.contains(name), "{name} runs by hand only: {cond}");
            continue;
        }
        if name == "mirror" {
            continue;
        }
        assert!(!excludes_tag_push(cond), "job `{name}` does not run on a tag push (`if: {cond}`), so a mirror that needs it would be skipped");
        assert!(needs.contains(name), "mirror does not need `{name}`: a red `{name}` would not stop it (needs: {needs:?})");
    }
    for expected in ["unused-deps", "checks", "tested-here"] {
        assert!(needs.iter().any(|n| n == expected), "mirror must need `{expected}`");
    }
}

// spec: BUILD-044
#[test]
fn build_044_the_shipped_builds_use_the_dist_profile_and_the_bench_build_keeps_its_symbols() {
    let toml = read("Cargo.toml");
    assert!(toml.contains("[profile.release]\nstrip = \"symbols\""), "release strips the symbols");
    assert!(toml.contains("[profile.dist]\ninherits = \"release\"\nlto = \"fat\"\ncodegen-units = 1"), "dist: fat LTO, one codegen unit");
    assert!(toml.contains("[profile.bench-release]\ninherits = \"release\"\ndebug = \"line-tables-only\"\nstrip = \"none\""), "the benchmark build keeps its symbols");
    let wf = workflow();
    for name in ["linux", "macos", "windows"] {
        let j = job(&wf, name);
        assert!(j.contains("cargo build --profile dist --locked") && !j.contains("cargo build --release"), "{name} ships the dist profile");
        assert!(!j.contains("target/release"), "{name} reads the binary from target/dist");
    }
    // the benchmark job measures a build with symbols, never the shipped one
    assert!(job(&wf, "bench").contains("scripts/bench-github.sh") && !job(&wf, "bench").contains("--profile dist"), "bench stays on bench-release");
    assert!(read("scripts/bench-github.sh").contains("--profile bench-release"));
}

// spec: BUILD-070
#[test]
fn build_070_the_dist_profile_trades_no_speed_for_size() {
    let toml = read("Cargo.toml");
    assert!(!toml.contains("[profile.dist.package"), "no [profile.dist.package…] table: every crate stays at the opt-level of release (3)");
    let table = toml.split("\n[profile.dist]\n").nth(1).expect("[profile.dist]");
    for line in table.lines().take_while(|l| !l.starts_with('[')) {
        assert!(!line.trim_start().starts_with("opt-level"), "[profile.dist] sets no opt-level (a smaller program must not be a slower one): {line}");
    }
}

#[test]
fn forge_039_every_nextest_profile_ends_a_hanging_test_after_30_minutes() {
    let text = read(".config/nextest.toml");
    let number = |line: &str, key: &str| -> u32 {
        let rest = line.split(key).nth(1).unwrap_or_else(|| panic!("{key} in {line}"));
        rest.trim_start_matches([' ', '=', '"']).chars().take_while(char::is_ascii_digit).collect::<String>().parse().expect("a number")
    };
    for profile in ["default", "land", "github"] {
        let part = text.split(&format!("\n[profile.{profile}]\n")).nth(1).unwrap_or_else(|| panic!("no profile {profile}"));
        let line = part.lines().take_while(|l| !l.starts_with('[')).find(|l| l.starts_with("slow-timeout")).expect("a limit");
        assert_eq!(number(line, "period") * number(line, "terminate-after"), 30 * 60, "{profile}: {line}");
    }
}
