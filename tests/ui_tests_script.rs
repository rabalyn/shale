//! The runner of the UI tests `scripts/ui-tests.sh` (DEV-088 .. DEV-093, #885): scenario files, selection, the run in the fence, the
//! verdict, the report and the spec coverage.
//!
//! The tests use stand-ins for the fence script (`SHALE_UI_TESTS_UI_ENV`), for the test stacks (`SHALE_UI_TESTS_STACK_*`) and for the
//! engine (`SHALE_UI_TESTS_PODMAN`), which write their calls into a log, so no container and no window is needed. The one `#[ignore]`
//! test runs the real scenarios of `tests/ui/smoke.conf` in the real fence (suite `ui_env`, `.forgejo/scripts/env-tests.sh`).
//! Linux only: the script is bash and the fence is podman.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The fence stand-in: logs its arguments and behaves as the file `modes/<scenario>` says (default: passes).
const FAKE_UI_ENV: &str = r#"#!/usr/bin/env bash
echo "ui-env $*" >> "$FAKE_LOG"
args=("$@")
out="" result="" vault="" server=""
for ((i = 0; i < ${#args[@]}; i++)); do
    case ${args[$i]} in
        --) break ;;
        --out) out=${args[$((i + 1))]} ;;
        --vault) vault=${args[$((i + 1))]} ;;
        --mount) case ${args[$((i + 1))]} in *:/server) server=${args[$((i + 1))]%:/server} ;; esac ;;
    esac
done
for ((i = 0; i < ${#args[@]}; i++)); do [ "${args[$i]}" != --result ] || result=${args[$((i + 1))]}; done
for ((i = 0; i < ${#args[@]}; i++)); do
    case ${args[$i]} in *:/seed/mail-oauth.json:ro) echo "seed $(cat "${args[$i]%%:/seed/mail-oauth.json:ro}")" >> "$FAKE_LOG" ;; esac
done
[ -z "$vault" ] || { echo "vault $(cd "$vault" && ls -A | tr '\n' ' ')" >> "$FAKE_LOG"; touch "$vault/changed-by-the-run"; }
[ "$1" != image ] || { [ -z "$FAKE_IMAGE_FAILS" ] || exit 1; exit 0; }
[ "$1" != net ] || exit 0
stem=$(basename "$result" .json)
name=${stem%.r[0-9]*}
mode=pass
[ ! -f "$FAKE_MODES/$name" ] || mode=$(cat "$FAKE_MODES/$name")
ok='{"version":1,"ok":true,"failure":null,"total":2,"steps":[{"index":1,"step":"click:@A","ok":true,"ms":1},{"index":2,"step":"expect:@B","ok":true,"ms":2}]}'
bad='{"version":1,"ok":false,"failure":"expected label <b>\"A&B\"; seen: C","total":3,"steps":[{"index":1,"step":"click:@A","ok":true,"ms":1},{"index":2,"step":"expect:@B<i>","ok":false,"ms":2}]}'
echo "stdout of $name"
echo "stderr of $name" >&2
# the event log of a run that asked for one (--events): the file `modes/<scenario>.jsonl` when the test made it
for ((i = 0; i < ${#args[@]}; i++)); do
    [ "${args[$i]}" != --events ] || { [ ! -f "$FAKE_MODES/$name.jsonl" ] || cp "$FAKE_MODES/$name.jsonl" "$out/$stem.jsonl"; }
done
case $mode in
    pass) echo "$ok" > "$out/$stem.json"; touch "$out/$stem.png"; exit 0 ;;
    fail) echo "$bad" > "$out/$stem.json"; touch "$out/$stem-failed.png"; exit 4 ;;
    okbutexit4) echo "$ok" > "$out/$stem.json"; exit 4 ;;
    failbar) echo '{"version":1,"ok":false,"failure":"expected a|b; seen: c","total":2,"steps":[{"index":1,"step":"click:@A","ok":true,"ms":1},{"index":2,"step":"expect-file:x.md~a|b","ok":false,"ms":2}]}' > "$out/$stem.json"; exit 4 ;;
    failbutexit0) echo "$bad" > "$out/$stem.json"; exit 0 ;;
    exit2) exit 2 ;;
    exit3) exit 3 ;;
    crash) exit 139 ;;
    noresult) exit 0 ;;
    sleep) exec sleep 30 ;;
    sleep2) echo "$ok" > "$out/$stem.json"; sleep 2; exit 0 ;;
    request:*)
        # the window's `server:` steps: write each request, wait up to 10 s for its answer, note what it was
        n=0
        for asked in $(echo "${mode#request:}" | tr ',' ' '); do
            n=$((n + 1))
            printf '%s\n' "$asked" > "$server/$n.req"
            for _ in $(seq 100); do [ -e "$server/$n.done" ] && break; sleep 0.1; done
            echo "answer $n $asked: $(head -n 2 "$server/$n.done" 2>/dev/null | tr '\n' '/')" >> "$FAKE_LOG"
        done
        echo "$ok" > "$out/$stem.json"; touch "$out/$stem.png"; exit 0 ;;
    link)
        # a window that is hostile: a request that is a link to a file of the runner, an answer that is a link to another file
        ln -s "$FAKE_SECRET" "$server/1.req"
        ln -s "$FAKE_SECRET.keep" "$server/2.done"
        printf 'other\n' > "$server/2.req"
        sleep 1
        echo "links: keep=$([ -e "$FAKE_SECRET.keep" ] && echo written || echo absent) answer=$(head -n 1 "$server/2.done")" >> "$FAKE_LOG"
        echo "$ok" > "$out/$stem.json"; touch "$out/$stem.png"; exit 0 ;;
esac
"#;

struct Rig {
    dir: TestDir,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let dir = TestDir::new(&format!("ui-tests-{tag}"));
        for sub in ["ui/fixtures", "spec", "bin", "modes", "running"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        executable(&dir.join("bin/ui-env.sh"), FAKE_UI_ENV);
        for stack in ["mail", "caldav", "forgejo"] {
            executable(&dir.join(format!("bin/{stack}.sh")), &format!("#!/usr/bin/env bash\necho \"{stack} $*\" >> \"$FAKE_LOG\"\ncase \"$1 {stack}\" in \"up $FAKE_UP_FAILS\"|\"reset $FAKE_RESET_FAILS\") exit 1 ;; esac\n[ \"$1\" != add-key ] || echo \"dir $SHALE_UI_SERVER_DIR\" >> \"$FAKE_LOG\"\n[ \"$1\" != oauth-token ] || echo '{{\"refresh_token\":\"fake-refresh\",\"access_token\":\"fake-access\"}}'\n"));
        }
        // the engine: `ps --filter label=com.docker.compose.project=<project>` names a container when running/<project> exists
        executable(
            &dir.join("bin/podman"),
            "#!/usr/bin/env bash\nfor a in \"$@\"; do case $a in label=com.docker.compose.project=*) p=${a#label=com.docker.compose.project=}; [ -f \"$FAKE_RUNNING/$p\" ] && echo \"$p-container\" ;; esac; done\nexit 0\n",
        );
        executable(&dir.join("shale"), "#!/bin/sh\nexit 0\n");
        std::fs::write(dir.join("log"), "").unwrap();
        std::fs::write(dir.join("spec/one.md"), "# one\n\n| ID | Rule |\n|---|---|\n| AAA-001 | a |\n| AAA-002 | b |\n| AAA-003 | c |\n| AAA-004 | d |\n").unwrap();
        std::fs::write(dir.join("spec/two.md"), "# two\n\n| ID | Rule |\n|---|---|\n| BBB-001 | e |\n| BBB-002 | f |\n").unwrap();
        std::fs::write(dir.join("spec/none.md"), "# no rows here\n").unwrap();
        Rig { dir }
    }

    fn conf(&self, area: &str, text: &str) {
        std::fs::write(self.dir.join(format!("ui/{area}.conf")), text).unwrap();
    }

    fn mode(&self, scenario: &str, mode: &str) {
        std::fs::write(self.dir.join(format!("modes/{scenario}")), mode).unwrap();
    }

    fn running(&self, project: &str) {
        std::fs::write(self.dir.join(format!("running/{project}")), "").unwrap();
    }

    fn out(&self) -> PathBuf {
        self.dir.join("report")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new("bash");
        c.arg(root().join("scripts/ui-tests.sh"))
            .args(args)
            .env("SHALE_UI_TESTS_UI_ENV", self.dir.join("bin/ui-env.sh"))
            .env("SHALE_UI_TESTS_STACK_MAIL", self.dir.join("bin/mail.sh"))
            .env("SHALE_UI_TESTS_STACK_CALDAV", self.dir.join("bin/caldav.sh"))
            .env("SHALE_UI_TESTS_STACK_FORGEJO", self.dir.join("bin/forgejo.sh"))
            .env("SHALE_UI_TESTS_PODMAN", self.dir.join("bin/podman"))
            .env("SHALE_UI_TESTS_DIR", self.dir.join("ui"))
            .env("SHALE_UI_TESTS_SPEC_DIR", self.dir.join("spec"))
            .env("FAKE_LOG", self.dir.join("log"))
            .env("FAKE_MODES", self.dir.join("modes"))
            .env("FAKE_RUNNING", self.dir.join("running"))
            .env("FAKE_SECRET", self.dir.join("secret"))
            .env_remove("FAKE_UP_FAILS")
            .env_remove("FAKE_RESET_FAILS")
            .env_remove("FAKE_IMAGE_FAILS")
            .env_remove("SHALE");
        // A shell that starts a command in the background (`cmd &`, as `land.sh` does for its steps) hands it SIGINT as ignored, and
        // the ignore passes through every exec. bash cannot trap a signal that was ignored when it started, so the runner would
        // not stop on the Ctrl+C these tests send (DEV-090, #960). The runner starts with the default, as it does from a terminal.
        // SAFETY: only `signal` runs between the fork and the exec (async-signal-safe, no allocation)
        unsafe {
            c.pre_exec(|| {
                libc::signal(libc::SIGINT, libc::SIG_DFL);
                Ok(())
            });
        }
        c
    }

    /// A run with the stand-in binary and this rig's report folder, and the extra arguments.
    fn run(&self, args: &[&str]) -> Output {
        let shale = self.dir.join("shale");
        let out = self.out();
        let mut all = vec!["--shale", shale.to_str().unwrap(), "--out", out.to_str().unwrap()];
        all.extend_from_slice(args);
        self.command(&all).output().expect("bash runs")
    }

    fn log(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("log")).unwrap().lines().map(str::to_string).collect()
    }

    /// The calls of the fence stand-in.
    fn fence_calls(&self) -> Vec<String> {
        self.log().into_iter().filter(|l| l.starts_with("ui-env run ")).collect()
    }

    /// Every call of the fence stand-in, runs and preparation: `ui-env image`, `ui-env net up`, `ui-env run …`.
    fn all_fence_calls(&self) -> Vec<String> {
        self.log().into_iter().filter(|l| l.starts_with("ui-env ")).collect()
    }

    /// The calls of the stack stand-ins, in order: `mail up`.
    fn stack_calls(&self) -> Vec<String> {
        self.log().into_iter().filter(|l| !l.starts_with("ui-env ") && !l.starts_with("vault ") && !l.starts_with("seed ") && !l.starts_with("answer ") && !l.starts_with("links: ") && !l.starts_with("dir ")).collect()
    }

    fn report(&self, file: &str) -> String {
        std::fs::read_to_string(self.out().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// The scenarios used by most tests: two in `one`, one in `two`; the second area has a stack.
const BASIC: &str = "[alpha]\nsteps = expect:@A\nspec = AAA-001\n\n[beta]\nsteps = click:@B|expect:@C\nspec = AAA-002 BBB-001\n";

// ---- DEV-088 -------------------------------------------------------------------------------------------------------------

// spec: DEV-088
#[test]
fn dev_088_every_kind_of_mistake_in_a_scenario_file_is_exit_2_with_file_and_line() {
    let cases: &[(&str, &str, &str)] = &[
        ("[a]\nsteps = x\nspec = AAA-001\ncolor = red\n", "bad.conf:4: unknown key 'color'", "unknown key"),
        ("[a]\nspec = AAA-001\n", "bad.conf:1: the scenario 'a' has no steps", "no steps"),
        ("[a]\nsteps = x\n", "bad.conf:1: the scenario 'a' has no spec", "no spec"),
        ("[a]\nsteps = x\nspec = AAA-001 ZZZ-999\n", "bad.conf:3: spec ID 'ZZZ-999' is no row", "spec no row"),
        ("[a]\nsteps = x\nspec = AAA-001\nstacks = mail ldap\n", "bad.conf:4: unknown stack 'ldap'", "stack"),
        ("[a]\nsteps = x\nspec = AAA-001\nvault = ../outside\n", "bad.conf:4: vault '../outside' is not a folder below tests/ui/fixtures/", "vault up"),
        ("[a]\nsteps = x\nspec = AAA-001\nvault = /etc\n", "bad.conf:4: vault '/etc' is not a folder below", "vault absolute"),
        ("[a]\nsteps = x\nspec = AAA-001\nvault = nothing-here\n", "bad.conf:4: vault 'nothing-here': there is no folder", "vault missing"),
        ("[a]\nsteps = x\nspec = AAA-001\n\n[a]\nsteps = y\nspec = AAA-002\n", "bad.conf:5: the scenario 'a' is already defined at ", "duplicate"),
        ("[a b]\nsteps = x\nspec = AAA-001\n", "bad.conf:1: the scenario name 'a b'", "name"),
        ("[a]\nsteps = x\nspec = AAA-001\nsize = big\n", "bad.conf:4: size 'big' is not WxH", "size"),
        ("[a]\nsteps = x\nspec = AAA-001\nenv = nonsense\n", "bad.conf:4: env word 'nonsense' is not NAME=value", "env"),
        ("[a]\nsteps = x\nspec = AAA-001\nreset = maybe\n", "bad.conf:4: reset is yes or no", "reset"),
        ("steps = x\n[a]\nsteps = x\nspec = AAA-001\n", "bad.conf:1: a key outside a [name] section", "outside"),
        ("[a]\nsteps = x\nspec = AAA-001\nthis is not a line\n", "bad.conf:4: not a [name] line", "junk"),
        ("[a]\nsteps =\nspec = AAA-001\n", "bad.conf:2: steps is empty", "empty steps"),
    ];
    for (text, want, what) in cases {
        let rig = Rig::new("parse");
        rig.conf("bad", text);
        let out = rig.run(&["--list"]);
        assert_eq!(out.status.code(), Some(2), "{what}: {}", stderr(&out));
        assert!(stderr(&out).contains(want), "{what}: {want} missing in {}", stderr(&out));
        assert!(rig.fence_calls().is_empty() && rig.stack_calls().is_empty(), "{what}: nothing runs");
    }
}

// spec: DEV-088
#[test]
fn dev_088_a_name_is_unique_across_all_areas_and_the_errors_of_all_files_are_listed() {
    let rig = Rig::new("parse-areas");
    rig.conf("one", "[same]\nsteps = x\nspec = AAA-001\n");
    rig.conf("two", "[same]\nsteps = x\nspec = AAA-002\nbogus = 1\n");
    let out = rig.run(&["--list"]);
    let err = stderr(&out);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(err.contains("two.conf:1: the scenario 'same' is already defined at") && err.contains("one.conf:1"), "{err}");
    assert!(err.contains("two.conf:4: unknown key 'bogus'"), "{err}");
}

// spec: DEV-088
#[test]
fn dev_088_a_scenario_has_defaults_and_comments_and_every_key_is_read() {
    let rig = Rig::new("parse-keys");
    std::fs::create_dir_all(rig.dir.join("ui/fixtures/vault-a/dot-git")).unwrap();
    std::fs::write(rig.dir.join("ui/fixtures/vault-a/note.md"), "x").unwrap();
    std::fs::write(rig.dir.join("ui/fixtures/vault-a/dot-gitignore"), "x").unwrap();
    rig.conf(
        "keys",
        "# a comment\n\n[plain]\n# another\nsteps = expect:@A\nspec = AAA-001\n\n[full]\nsteps = a|b\nview = mail\nsize = 800x600\nvault = vault-a\nenv = X=1 Y=two_words\nstacks = mail caldav\nspec = AAA-002, BBB-001\nreset = yes\n",
    );
    let list = rig.run(&["--list"]);
    assert!(list.status.success(), "{}", stderr(&list));
    assert_eq!(stdout(&list), "keys\tplain\t-\tAAA-001\nkeys\tfull\tmail caldav\tAAA-002 BBB-001\n");

    let out = rig.run(&["plain", "full"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = rig.fence_calls();
    // the defaults: the size, no view, no vault, no stacks
    assert!(calls[0].contains("--size 1360x840") && !calls[0].contains("--view") && !calls[0].contains("--vault") && !calls[0].contains("--stacks"), "{}", calls[0]);
    assert!(calls[1].contains("--stacks mail caldav") && calls[1].contains("--size 800x600 --view mail --vault /vault --keys a|b"), "{}", calls[1]);
    assert!(calls[1].contains("--env X=1 --env Y=two words"), "{}", calls[1]);
    // a fresh copy of the fixture, `dot-git` made `.git`, and the fixture itself untouched
    let log = rig.log();
    let seen = log.iter().find(|l| l.starts_with("vault ")).unwrap();
    assert!(seen.contains(".git ") && seen.contains(".gitignore") && seen.contains("note.md") && !seen.contains("dot-git"), "{seen}");
    assert!(!rig.dir.join("ui/fixtures/vault-a/changed-by-the-run").exists());
    assert!(rig.dir.join("ui/fixtures/vault-a/dot-git").exists());
}

// ---- DEV-089 -------------------------------------------------------------------------------------------------------------

fn two_areas(rig: &Rig) {
    rig.conf("first", BASIC);
    rig.conf("second", "[gamma]\nsteps = expect:@G\nspec = BBB-002 AAA-003\nstacks = mail\n");
}

// spec: DEV-089
#[test]
fn dev_089_no_argument_runs_everything_and_each_argument_picks_an_area_a_name_or_a_spec_id() {
    let rig = Rig::new("select");
    two_areas(&rig);
    let names = |out: &Output| stdout(out).lines().map(|l| l.split('\t').nth(1).unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(names(&rig.run(&["--list"])), ["alpha", "beta", "gamma"]);
    assert_eq!(names(&rig.run(&["--list", "second"])), ["gamma"]);
    assert_eq!(names(&rig.run(&["--list", "beta"])), ["beta"]);
    assert_eq!(names(&rig.run(&["--list", "AAA-003"])), ["gamma"]);
    assert_eq!(names(&rig.run(&["--list", "BBB-001"])), ["beta"]);
    // more arguments pick more, in the order of the files, each once
    assert_eq!(names(&rig.run(&["--list", "gamma", "alpha", "first"])), ["alpha", "beta", "gamma"]);
    assert!(rig.fence_calls().is_empty(), "--list runs nothing");
}

// spec: DEV-089
#[test]
fn dev_089_an_argument_that_matches_nothing_is_exit_2_and_nothing_runs() {
    let rig = Rig::new("select-none");
    two_areas(&rig);
    let out = rig.run(&["alpha", "nonsense"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("'nonsense' is no area, scenario or spec ID"), "{}", stderr(&out));
    assert!(rig.fence_calls().is_empty() && rig.stack_calls().is_empty());
    // a spec ID that is a row but that no scenario names matches nothing either
    let out = rig.run(&["AAA-004"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
}

// spec: DEV-089
#[test]
fn dev_089_repeat_runs_each_scenario_n_times_and_never_retries() {
    let rig = Rig::new("repeat");
    rig.conf("one", BASIC);
    rig.mode("beta", "fail");
    let out = rig.run(&["--repeat", "3"]);
    assert_eq!(out.status.code(), Some(1));
    let calls = rig.fence_calls();
    // alpha 3 times, then beta 3 times (a failed run is not retried, and the others still run)
    assert_eq!(calls.len(), 6, "{calls:?}");
    for (n, stem) in ["alpha.r1", "alpha.r2", "alpha.r3", "beta.r1", "beta.r2", "beta.r3"].iter().enumerate() {
        assert!(calls[n].contains(&format!("--result /out/{stem}.json")), "{n}: {}", calls[n]);
    }
    assert!(rig.out().join("alpha.r2.log").exists() && rig.out().join("beta.r3-failed.png").exists());
    assert!(rig.report("junit.xml").contains("name=\"beta#2\""));
    // without --repeat each runs once, with the plain name
    let rig = Rig::new("repeat-once");
    rig.conf("one", BASIC);
    assert!(rig.run(&[]).status.success());
    assert_eq!(rig.fence_calls().len(), 2);
    assert!(rig.out().join("alpha.log").exists());
    // a wrong count is a usage error
    for bad in ["0", "x", "-1"] {
        assert_eq!(rig.run(&["--repeat", bad]).status.code(), Some(2), "{bad}");
    }
}

// spec: DEV-089
#[test]
fn dev_089_the_binary_is_named_by_an_option_and_a_missing_one_is_an_error_and_the_exit_codes_are_0_1_2() {
    let rig = Rig::new("binary");
    rig.conf("one", BASIC);
    let shale = rig.dir.join("shale");
    let out_dir = rig.out();
    let ok = rig.command(&["--shale", shale.to_str().unwrap(), "--out", out_dir.to_str().unwrap(), "alpha"]).output().unwrap();
    assert_eq!(ok.status.code(), Some(0), "{}", stderr(&ok));
    assert!(rig.fence_calls()[0].contains(&format!("--shale {}", shale.display())), "{:?}", rig.fence_calls());
    // the binary can also come from $SHALE
    let out = rig.command(&["--out", out_dir.to_str().unwrap(), "alpha"]).env("SHALE", &shale).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let missing = rig.dir.join("no-such-shale");
    let out = rig.command(&["--shale", missing.to_str().unwrap(), "--out", out_dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("no shale binary"), "{}", stderr(&out));
    rig.mode("alpha", "fail");
    assert_eq!(rig.run(&["alpha"]).status.code(), Some(1));
    assert_eq!(rig.run(&["--no-such-option"]).status.code(), Some(2));
    assert_eq!(rig.run(&["--time-limit", "0"]).status.code(), Some(2));
}

// spec: DEV-089
#[test]
fn dev_089_the_report_folder_is_moved_by_out_emptied_first_and_only_when_it_is_one() {
    let rig = Rig::new("out");
    rig.conf("one", BASIC);
    std::fs::create_dir_all(rig.out().join("old-dir")).unwrap();
    std::fs::write(rig.out().join("report.md"), "an earlier report").unwrap();
    std::fs::write(rig.out().join("stale.png"), "x").unwrap();
    std::fs::write(rig.out().join("old-dir/stale.log"), "x").unwrap();
    assert!(rig.run(&[]).status.success());
    assert!(!rig.out().join("stale.png").exists() && !rig.out().join("old-dir").exists());
    assert!(rig.report("report.md").starts_with("# UI test report"));
    // a folder that holds something else is not emptied
    let other = rig.dir.join("precious");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("keep.txt"), "mine").unwrap();
    let shale = rig.dir.join("shale");
    let out = rig.command(&["--shale", shale.to_str().unwrap(), "--out", other.to_str().unwrap()]).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(other.join("keep.txt").exists());
}

// ---- DEV-090 -------------------------------------------------------------------------------------------------------------

// spec: DEV-090
#[test]
fn dev_090_a_run_goes_through_the_fence_with_a_fixed_clock_and_a_picture_and_a_result_file() {
    let rig = Rig::new("fence");
    rig.conf("one", "[alpha]\nsteps = expect:@A\nspec = AAA-001\nview = tasks\nenv = SHALE_FAKE_NOW=2030-01-01T00:00:00\nsize = 900x700\n");
    let shale = rig.dir.join("shale");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = rig.fence_calls();
    assert_eq!(calls.len(), 1);
    let want = format!(
        "ui-env run --out {} --shale {} --env TZ=UTC --env SHALE_FAKE_NOW=2026-11-15T10:00:00 --env SHALE_FAKE_NOW=2030-01-01T00:00:00 -- --screenshot /out/alpha.png --result /out/alpha.json --size 900x700 --view tasks --keys expect:@A",
        rig.out().display(),
        shale.display()
    );
    assert_eq!(calls[0], want);
}

// spec: DEV-101
#[test]
fn dev_101_a_config_file_is_seeded_into_the_profile_and_a_wrong_one_is_exit_2() {
    let rig = Rig::new("config");
    std::fs::create_dir_all(rig.dir.join("ui/fixtures/config")).unwrap();
    std::fs::write(rig.dir.join("ui/fixtures/config/a.toml"), "toolbar_size = 120\n").unwrap();
    rig.conf("one", "[alpha]\nsteps = expect-config:toolbar_size = 120\nspec = AAA-001\nconfig = config/a.toml\n\n[plain]\nsteps = expect:@A\nspec = AAA-002\n");
    let shale = rig.dir.join("shale");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = rig.fence_calls();
    assert_eq!(calls.len(), 2);
    let seed = rig.dir.join("ui/fixtures/config/a.toml");
    let want = format!(
        "ui-env run --config {} --out {} --shale {} --env TZ=UTC --env SHALE_FAKE_NOW=2026-11-15T10:00:00 -- --screenshot /out/alpha.png --result /out/alpha.json --size 1360x840 --keys expect-config:toolbar_size = 120",
        seed.display(),
        rig.out().display(),
        shale.display()
    );
    assert_eq!(calls[0], want);
    assert!(!calls[1].contains("--config"), "a scenario without `config` seeds nothing: {}", calls[1]);
    // a file that is not there, one outside the fixtures, an absolute one and an empty one are errors before anything runs
    let cases = [
        ("config = config/missing.toml", "bad.conf:4: config 'config/missing.toml': there is no file"),
        ("config = ../outside.toml", "bad.conf:4: config '../outside.toml' is not a file below tests/ui/fixtures/"),
        ("config = /etc/passwd", "bad.conf:4: config '/etc/passwd' is not a file below"),
        ("config = config", "bad.conf:4: config 'config': there is no file"),
        ("config =", "bad.conf:4: config '' is not a file below"),
    ];
    for (line, want) in cases {
        let rig = Rig::new("config-bad");
        std::fs::create_dir_all(rig.dir.join("ui/fixtures/config")).unwrap();
        rig.conf("bad", &format!("[a]\nsteps = x\nspec = AAA-001\n{line}\n"));
        let out = rig.run(&["--list"]);
        assert_eq!(out.status.code(), Some(2), "{line}: {}", stderr(&out));
        assert!(stderr(&out).contains(want), "{line}: {want} missing in {}", stderr(&out));
        assert!(rig.fence_calls().is_empty(), "{line}: nothing runs");
    }
}

// spec: DEV-115
#[test]
fn dev_115_a_mail_oauth_scenario_gets_a_token_of_the_stack_seeded_read_only_and_may_have_it_revoked() {
    let rig = Rig::new("oauth-seed");
    rig.conf(
        "one",
        "[alpha]\nsteps = expect:@A\nspec = AAA-001\nstacks = mail\nmail-oauth = acct-1 oauth@shale.test\n\n[beta]\nsteps = expect:@B\nspec = AAA-002\nstacks = mail\nmail-oauth = acct-1 oauth@shale.test\nmail-oauth-revoked = yes\n\n[gamma]\nsteps = expect:@C\nspec = AAA-003\nstacks = mail\n",
    );
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = rig.fence_calls();
    assert_eq!(calls.len(), 3);
    for call in &calls[..2] {
        assert!(call.contains("/seed/mail-oauth.json:ro") && call.contains("--mount ") && call.contains("--env SHALE_SEED_MAIL_OAUTH=/seed/mail-oauth.json"), "read-only, at a fixed place, and named in the environment: {call}");
        assert!(!call.contains("fake-refresh"), "the token is in the file, never in the arguments: {call}");
    }
    assert!(!calls[2].contains("mail-oauth"), "a scenario without the key seeds nothing: {}", calls[2]);
    // what the file held: the account and the refresh token the stack gave (a compact JSON object)
    let seeds: Vec<String> = rig.log().into_iter().filter(|l| l.starts_with("seed ")).collect();
    assert_eq!(seeds, [r#"seed {"account":"acct-1","refresh_token":"fake-refresh"}"#; 2]);
    // the token is made for each run, and the provider is restarted after it, before the run, when the scenario says revoked
    assert_eq!(rig.stack_calls(), ["mail up", "mail oauth-token oauth@shale.test", "mail oauth-token oauth@shale.test", "mail revoke", "mail down"]);
    let log = rig.log();
    let revoke = log.iter().position(|l| l == "mail revoke").unwrap();
    let beta = log.iter().position(|l| l.starts_with("ui-env run ") && l.contains("--keys expect:@B")).unwrap();
    assert!(revoke < beta, "revoked before the run starts");
}

// spec: DEV-115
#[test]
fn dev_115_the_mail_oauth_keys_are_checked_before_anything_runs() {
    let cases = [
        ("stacks = mail\nmail-oauth = onlyone", "mail-oauth 'onlyone' is not '<account id> <user name>'"),
        ("stacks = mail\nmail-oauth = a b c", "mail-oauth 'a b c' is not"),
        ("stacks = mail\nmail-oauth = a/b oauth@shale.test", "mail-oauth 'a/b oauth@shale.test' is not"),
        ("stacks = mail\nmail-oauth = a oauth@shale.test\nmail-oauth-revoked = maybe", "mail-oauth-revoked is yes or no, not 'maybe'"),
        ("mail-oauth = a oauth@shale.test", "has mail-oauth but not the stack mail"),
        ("stacks = mail\nmail-oauth-revoked = yes", "mail-oauth-revoked without mail-oauth"),
    ];
    for (lines, want) in cases {
        let rig = Rig::new("oauth-bad");
        rig.conf("bad", &format!("[a]\nsteps = x\nspec = AAA-001\n{lines}\n"));
        let out = rig.run(&["--list"]);
        assert_eq!(out.status.code(), Some(2), "{lines}: {}", stderr(&out));
        assert!(stderr(&out).contains(want), "{want} missing in {}", stderr(&out));
        assert!(rig.fence_calls().is_empty() && rig.stack_calls().is_empty(), "{lines}: nothing runs");
    }
}

// spec: DEV-103, DEV-104
#[test]
fn dev_103_a_scenario_that_starts_a_second_process_asks_for_the_instance_in_its_env() {
    let rig = Rig::new("instance");
    let request = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"export.site","arguments":{"out":"/tmp/x"}}}"#;
    rig.conf("one", &format!("[alpha]\nsteps = waitfor:@A|spawn-mcp:{request}|waitfor:@Allow\nspec = AAA-001\nenv = SHALE_SCRIPT_INSTANCE=1\n"));
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = rig.fence_calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].contains("--env SHALE_SCRIPT_INSTANCE=1 "), "{}", calls[0]);
    assert!(calls[0].ends_with(&format!("--keys waitfor:@A|spawn-mcp:{request}|waitfor:@Allow")), "the request reaches the program as it is written: {}", calls[0]);
}

/// The scenario of the `server` tests: a CalDAV scenario that prepares two commands, one with a `_` in a word.
const SERVER_SCENARIO: &str = "[alpha]\nsteps = waitfor:@A|server:change-it|server:other\nspec = AAA-001\nstacks = caldav\nreset = yes\nserver = change-it caldav change-event work Server_lunch Lunch_moved\nserver = other caldav change-event private Doctor Dentist\n";

fn answers(rig: &Rig) -> Vec<String> {
    rig.log().into_iter().filter(|l| l.starts_with("answer ")).collect()
}

// spec: DEV-106
#[test]
fn dev_106_a_scenario_prepares_commands_and_the_window_gets_a_folder_to_ask_for_them() {
    let rig = Rig::new("server-prepare");
    rig.conf("one", SERVER_SCENARIO);
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = rig.fence_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let words: Vec<&str> = calls[0].split(' ').collect();
    let mount = words.windows(2).find(|w| w[0] == "--mount").map(|w| w[1]).expect("a mount for the requests");
    assert!(mount.ends_with(":/server") && !mount.contains(rig.out().to_str().unwrap()), "a folder of its own, not the report folder: {mount}");
    assert!(calls[0].contains("--env SHALE_UI_SERVER_DIR=/server "), "{}", calls[0]);
    // a scenario without commands gets neither
    let rig = Rig::new("server-none");
    rig.conf("one", BASIC);
    assert!(rig.run(&[]).status.success());
    let calls = rig.fence_calls();
    assert!(!calls[0].contains("/server") && !calls[0].contains("--mount"), "{}", calls[0]);
}

// spec: DEV-106
#[test]
fn dev_106_a_request_runs_the_prepared_command_of_its_stack_in_order_and_the_answer_says_how_it_went() {
    let rig = Rig::new("server-run");
    rig.conf("one", SERVER_SCENARIO);
    rig.mode("alpha", "request:change-it,other");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    // the words of the key, `_` as a space, after the verb; run through the stack script like up and reset
    assert_eq!(rig.stack_calls(), ["caldav up", "caldav change-event work Server lunch Lunch moved", "caldav change-event private Doctor Dentist", "caldav reset"]);
    assert_eq!(answers(&rig), ["answer 1 change-it: ok/", "answer 2 other: ok/"]);
    assert!(rig.report("alpha.server.log").contains("== server:change-it (caldav change-event work Server lunch Lunch moved)"));
}

// spec: DEV-170
#[test]
fn dev_170_the_forgejo_add_key_command_gets_the_folder_of_the_windows_requests_and_no_other_stack_may_ask_for_it() {
    let rig = Rig::new("server-add-key");
    rig.conf("one", "[alpha]\nsteps = waitfor:@A|server:reg\nspec = AAA-001\nstacks = forgejo\nreset = yes\nserver = reg forgejo add-key\nenv = HOME=/server/home\n");
    rig.mode("alpha", "request:reg");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(rig.stack_calls(), ["forgejo up", "forgejo add-key", "forgejo reset"]);
    assert_eq!(answers(&rig), ["answer 1 reg: ok/"]);
    // the command runs on the host: it is told the host's folder (the one mounted at /server), not the container's path
    let dir = rig.log().into_iter().find_map(|l| l.strip_prefix("dir ").map(str::to_string)).expect("the command was told the folder");
    assert!(dir.contains("server-") && dir != "/server", "{dir}");
    // a verb the table does not list is an error before anything runs
    rig.conf("one", "[alpha]\nsteps = server:reg\nspec = AAA-001\nstacks = forgejo\nreset = yes\nserver = reg forgejo reset\n");
    assert_eq!(rig.run(&["--list"]).status.code(), Some(2));
}

// spec: DEV-106
#[test]
fn dev_106_a_command_that_fails_is_answered_failed_with_its_exit_code_and_output() {
    let rig = Rig::new("server-fail");
    rig.conf("one", SERVER_SCENARIO);
    rig.mode("alpha", "request:change-it");
    // the stack stand-in fails this command and says why
    executable(&rig.dir.join("bin/caldav.sh"), "#!/usr/bin/env bash\necho \"caldav $*\" >> \"$FAKE_LOG\"\n[ \"$1\" != change-event ] || { echo \"change-event: no event titled 'Server lunch' in work\" >&2; exit 1; }\n");
    let out = rig.run(&[]);
    assert!(out.status.success(), "the window judges the run, not the runner: {}", stderr(&out));
    assert_eq!(answers(&rig), ["answer 1 change-it: failed (exit 1)/change-event: no event titled 'Server lunch' in work/"]);
    assert!(rig.report("alpha.server.log").contains("no event titled"));
}

// spec: DEV-106
#[test]
fn dev_106_a_request_that_the_scenario_did_not_prepare_runs_nothing_and_its_content_is_never_run() {
    let rig = Rig::new("server-hostile");
    rig.conf("one", SERVER_SCENARIO);
    // names that are not prepared, shell words, a path, capitals: each is answered failed, nothing is run, nothing is echoed
    rig.mode("alpha", "request:unknown,$(touch$IFS/tmp/pwned),../../etc/passwd,CHANGE-IT");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(rig.stack_calls(), ["caldav up", "caldav reset"], "no command of any stack ran");
    let answers = answers(&rig);
    assert_eq!(answers.len(), 4, "{answers:?}");
    assert!(answers[0].contains("failed (exit 1)/the scenario prepared no server command 'unknown'"), "{}", answers[0]);
    for hostile in &answers[1..] {
        assert!(hostile.contains("failed (exit 1)/the request is no command name"), "{hostile}");
    }
    let log = rig.report("alpha.server.log");
    assert!(!log.contains("pwned") && !log.contains("passwd"), "the content of a request is not echoed: {log}");
}

// spec: DEV-106
#[test]
fn dev_106_a_run_may_make_only_twenty_requests() {
    let rig = Rig::new("server-many");
    rig.conf("one", SERVER_SCENARIO);
    let names = vec!["other"; 21].join(",");
    rig.mode("alpha", &format!("request:{names}"));
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let ran = rig.stack_calls().iter().filter(|c| c.starts_with("caldav change-event")).count();
    assert_eq!(ran, 20, "the twenty-first is refused");
    let answers = answers(&rig);
    assert_eq!(answers.len(), 21);
    assert!(answers[20].contains("more than 20 server requests"), "{}", answers[20]);
}

// spec: DEV-106
#[test]
fn dev_106_a_link_in_the_folder_is_not_read_and_an_answer_is_not_written_through_one() {
    let rig = Rig::new("server-link");
    rig.conf("one", SERVER_SCENARIO);
    // the hostile window links its first request to a file of the runner and its second answer to a file that does not exist yet
    std::fs::write(rig.dir.join("secret"), "change-it\n").unwrap();
    rig.mode("alpha", "link");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    // the linked request ran nothing (its target names a prepared command); the plain second request ran, and its answer replaced the link
    assert_eq!(rig.stack_calls(), ["caldav up", "caldav change-event private Doctor Dentist", "caldav reset"]);
    assert!(rig.log().iter().any(|l| l == "links: keep=absent answer=ok"), "{:?}", rig.log());
    assert!(!rig.dir.join("secret.keep").exists());
}

// spec: DEV-106
#[test]
fn dev_106_every_mistake_in_a_server_key_or_step_is_exit_2_with_file_and_line() {
    let base = "[a]\nsteps = server:go\nspec = AAA-001\nstacks = caldav\nreset = yes\n";
    let cases: &[(&str, &str)] = &[
        // the key
        ("server = Go caldav change-event work a b\n", "bad.conf:6: server name 'Go' is not 1 to 40"),
        ("server = go\n", "bad.conf:6: server command ':' is not one the runner has prepared"),
        ("server = go caldav delete-everything work\n", "bad.conf:6: server command 'caldav:delete-everything' is not one the runner has prepared"),
        ("server = go mail change-event x\n", "bad.conf:6: server command 'mail:change-event' is not one the runner has prepared"),
        ("server = go caldav change-event work a;b c\n", "bad.conf:6: server word 'a;b' has other characters"),
        ("server = go caldav change-event work $(x) c\n", "bad.conf:6: server word '$(x)' has other characters"),
        ("server = go caldav change-event work a b\nserver = go caldav change-event work c d\n", "bad.conf:7: server command 'go' is already prepared"),
        // the step
        ("server = other caldav change-event work a b\n", "bad.conf:1: the step 'server:go' of the scenario 'a' has no 'server = go <stack> <verb> …' key"),
        ("", "bad.conf:1: the step 'server:go' of the scenario 'a' has no 'server = go <stack> <verb> …' key"),
    ];
    for (extra, want) in cases {
        let rig = Rig::new("server-parse");
        rig.conf("bad", &format!("{base}{extra}"));
        let out = rig.run(&["--list"]);
        assert_eq!(out.status.code(), Some(2), "{want}: {}", stderr(&out));
        assert!(stderr(&out).contains(want), "{want} missing in {}", stderr(&out));
        assert!(rig.fence_calls().is_empty() && rig.stack_calls().is_empty(), "nothing runs");
    }
    // what the scenario as a whole needs: the stack of the command in `stacks`, and reset = yes
    let rig = Rig::new("server-parse-stacks");
    rig.conf("bad", "[a]\nsteps = server:go\nspec = AAA-001\nstacks = mail\nreset = yes\nserver = go caldav change-event work a b\n");
    assert!(stderr(&rig.run(&["--list"])).contains("bad.conf:1: the scenario 'a' prepares a caldav command but does not list caldav in stacks"));
    let rig = Rig::new("server-parse-reset");
    rig.conf("bad", "[a]\nsteps = server:go\nspec = AAA-001\nstacks = caldav\nserver = go caldav change-event work a b\n");
    assert!(stderr(&rig.run(&["--list"])).contains("bad.conf:1: the scenario 'a' prepares server commands, which change the data of a stack: it needs reset = yes"));
    // the same scenario with its key is fine
    let rig = Rig::new("server-parse-ok");
    rig.conf("one", &format!("{base}server = go caldav change-event work a b\n"));
    assert!(rig.run(&["--list"]).status.success());
}

// spec: DEV-106
#[test]
fn dev_106_the_table_of_commands_is_one_line_and_the_runner_and_the_app_count_the_same_number() {
    let script = std::fs::read_to_string(root().join("scripts/ui-tests.sh")).unwrap();
    assert!(script.contains("SERVER_VERBS=\"caldav:change-event forgejo:add-key\"\n"), "the table of verbs is one line, easy to review");
    let live = std::fs::read_to_string(root().join("src/script_live.rs")).unwrap();
    assert!(script.contains("MAX_SERVER_CALLS=20 ") && live.contains("MAX_SERVER_CALLS: u32 = 20;"), "app and runner count the same number");
}

// spec: DEV-090
#[test]
fn dev_090_the_image_and_the_network_are_made_once_before_the_first_run_and_outside_the_time_limit() {
    let rig = Rig::new("prepare");
    rig.conf("one", BASIC);
    assert!(rig.run(&[]).status.success());
    let calls = rig.all_fence_calls();
    assert_eq!(calls.len(), 4, "{calls:?}");
    assert_eq!(calls[0], "ui-env image");
    assert_eq!(calls[1], "ui-env net up");
    assert!(calls[2].starts_with("ui-env run ") && calls[3].starts_with("ui-env run "), "{calls:?}");
    // listing and coverage prepare nothing
    assert!(rig.run(&["--list"]).status.success() && rig.run(&["--coverage"]).status.success());
    assert_eq!(rig.all_fence_calls().len(), 4);
    // an image that cannot be made: exit 1, no run, the stacks started are stopped again
    let rig = Rig::new("prepare-fails");
    rig.conf("one", "[a]\nsteps = x\nspec = AAA-001\nstacks = mail\n");
    let shale = rig.dir.join("shale");
    let out = rig.out();
    let run = rig.command(&["--shale", shale.to_str().unwrap(), "--out", out.to_str().unwrap()]).env("FAKE_IMAGE_FAILS", "1").output().unwrap();
    assert_eq!(run.status.code(), Some(1), "{}", stderr(&run));
    assert!(stderr(&run).contains("the image of the fence could not be made"), "{}", stderr(&run));
    assert_eq!(rig.all_fence_calls(), ["ui-env image"]);
    assert_eq!(rig.stack_calls(), ["mail up", "mail down"]);
}

// spec: DEV-090
#[test]
fn dev_090_the_time_limit_stops_a_run_and_it_counts_as_failed() {
    let rig = Rig::new("limit");
    rig.conf("one", BASIC);
    rig.mode("alpha", "sleep");
    let started = std::time::Instant::now();
    let out = rig.run(&["--time-limit", "1", "alpha"]);
    assert!(started.elapsed().as_secs() < 20, "the run was stopped");
    assert_eq!(out.status.code(), Some(1));
    assert!(rig.report("report.md").contains("time limit (1 s)"), "{}", rig.report("report.md"));
}

// spec: DEV-090
#[test]
fn dev_090_stacks_come_up_once_before_the_first_scenario_and_go_down_at_the_end() {
    let rig = Rig::new("stacks");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = caldav mail\n\n[two]\nsteps = a\nspec = AAA-002\nstacks = mail\n\n[three]\nsteps = a\nspec = AAA-003\n");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    // started in a fixed order, once; stopped at the end
    assert_eq!(rig.stack_calls(), ["mail up", "caldav up", "mail down", "caldav down"]);
    // the fence is asked to attach what the scenario names
    let calls = rig.fence_calls();
    assert!(calls[0].contains("--stacks caldav mail") && calls[1].contains("--stacks mail") && !calls[2].contains("--stacks"), "{calls:?}");
    // nothing needed, nothing started
    let rig = Rig::new("stacks-none");
    rig.conf("s", "[three]\nsteps = a\nspec = AAA-003\n");
    assert!(rig.run(&[]).status.success());
    assert!(rig.stack_calls().is_empty());
    // only the stacks of the picked scenarios
    let rig = Rig::new("stacks-picked");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = caldav\n\n[two]\nsteps = a\nspec = AAA-002\nstacks = forgejo\n");
    assert!(rig.run(&["two"]).status.success());
    assert_eq!(rig.stack_calls(), ["forgejo up", "forgejo down"]);
}

// spec: DEV-090
#[test]
fn dev_090_a_stack_that_ran_before_is_left_running() {
    let rig = Rig::new("stacks-running");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail caldav\n");
    rig.running("shale-mail-env");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(rig.stack_calls(), ["caldav up", "caldav down"]);
}

// spec: DEV-090
#[test]
fn dev_090_a_stack_a_scenario_changed_is_reset_before_the_next_scenario_that_needs_it() {
    let rig = Rig::new("stacks-reset");
    rig.conf(
        "s",
        "[one]\nsteps = a\nspec = AAA-001\nstacks = mail\nreset = yes\n\n[two]\nsteps = a\nspec = AAA-002\n\n[three]\nsteps = a\nspec = AAA-003\nstacks = mail caldav\n\n[four]\nsteps = a\nspec = AAA-004\nstacks = mail\nreset = yes\n",
    );
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    // reset (then up) once before `three`; `four` changed it last, nothing needs it after: reset at the end instead of down (DEV-090, #960)
    assert_eq!(rig.stack_calls(), ["mail up", "caldav up", "mail reset", "mail up", "mail reset", "caldav down"]);
    // also a stack that was running before is reset, and still left running
    let rig = Rig::new("stacks-reset-running");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail\nreset = yes\n\n[two]\nsteps = a\nspec = AAA-002\nstacks = mail\n");
    rig.running("shale-mail-env");
    assert!(rig.run(&[]).status.success());
    assert_eq!(rig.stack_calls(), ["mail reset", "mail up"]);
}

// spec: DEV-090
#[test]
fn dev_090_a_stack_the_last_scenario_changed_is_reset_at_the_end() {
    let rig = Rig::new("stacks-reset-end");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail caldav\nreset = yes\n\n[two]\nsteps = a\nspec = AAA-002\nstacks = caldav\n");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    // `mail` was started here and changed last: reset (it is down then), not `down`; `caldav` was reset before `two`, which left it clean
    assert_eq!(rig.stack_calls(), ["mail up", "caldav up", "caldav reset", "caldav up", "mail reset", "caldav down"]);
}

// spec: DEV-090
#[test]
fn dev_090_a_dirty_stack_that_ran_before_is_reset_and_brought_up_at_the_end() {
    let rig = Rig::new("stacks-reset-end-running");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail\nreset = yes\n");
    rig.running("shale-mail-env");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(rig.stack_calls(), ["mail reset", "mail up"]);
}

// spec: DEV-090
#[test]
fn dev_090_no_dirty_stack_no_reset_at_the_end() {
    let rig = Rig::new("stacks-no-reset-end");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail\n");
    assert!(rig.run(&[]).status.success());
    assert_eq!(rig.stack_calls(), ["mail up", "mail down"]);
}

// spec: DEV-090
#[test]
fn dev_090_ctrl_c_after_a_scenario_that_changed_a_stack_still_resets_it() {
    let rig = Rig::new("stacks-int-reset");
    // `one` changes the stack and passes; `two` does not need it and is running when the runner is interrupted
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail\nreset = yes\n\n[two]\nsteps = a\nspec = AAA-002\n");
    rig.mode("two", "sleep2");
    let shale = rig.dir.join("shale");
    let out = rig.out();
    let mut child = rig.command(&["--shale", shale.to_str().unwrap(), "--out", out.to_str().unwrap()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while rig.fence_calls().len() < 2 {
        assert!(std::time::Instant::now() < end, "the second run did not begin");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let killed = Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    assert!(killed.success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert_eq!(rig.stack_calls(), ["mail up", "mail reset"]);
}

// spec: DEV-090
#[test]
fn dev_090_a_reset_that_fails_at_the_end_is_reported_and_the_exit_code_is_not_0() {
    let rig = Rig::new("stacks-reset-end-fails");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail\nreset = yes\n");
    let shale = rig.dir.join("shale");
    let out = rig.command(&["--shale", shale.to_str().unwrap(), "--out", rig.out().to_str().unwrap()]).env("FAKE_RESET_FAILS", "mail").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("the mail stack did not reset"), "{}", stderr(&out));
}

// spec: DEV-090
#[test]
fn dev_090_stacks_started_here_go_down_also_when_one_does_not_come_up() {
    let rig = Rig::new("stacks-fail");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail caldav\n");
    let out = rig.command(&["--shale", rig.dir.join("shale").to_str().unwrap(), "--out", rig.out().to_str().unwrap()]).env("FAKE_UP_FAILS", "caldav").output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("the caldav stack did not come up"), "{}", stderr(&out));
    assert_eq!(rig.stack_calls(), ["mail up", "caldav up", "mail down"]);
    assert!(rig.fence_calls().is_empty());
}

// spec: DEV-090
#[test]
fn dev_090_ctrl_c_stops_the_stacks_started_here() {
    let rig = Rig::new("stacks-int");
    rig.conf("s", "[one]\nsteps = a\nspec = AAA-001\nstacks = mail\n");
    rig.mode("one", "sleep2");
    let shale = rig.dir.join("shale");
    let out = rig.out();
    let mut child = rig.command(&["--shale", shale.to_str().unwrap(), "--out", out.to_str().unwrap()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    // wait until the run has begun, then interrupt the runner
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !rig.log().iter().any(|l| l.starts_with("ui-env run ")) {
        assert!(std::time::Instant::now() < end, "the run did not begin");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let killed = Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    assert!(killed.success());
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(130));
    assert_eq!(rig.stack_calls(), ["mail up", "mail down"]);
}

// ---- DEV-091 -------------------------------------------------------------------------------------------------------------

// spec: DEV-091
#[test]
fn dev_091_a_run_passes_with_exit_0_and_ok_true_and_its_output_is_kept() {
    let rig = Rig::new("pass");
    rig.conf("one", "[alpha]\nsteps = a\nspec = AAA-001\n");
    let out = rig.run(&[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let log = rig.report("alpha.log");
    assert!(log.contains("stdout of alpha") && log.contains("stderr of alpha"), "{log}");
    assert!(rig.out().join("alpha.json").exists() && rig.out().join("alpha.png").exists());
    assert!(rig.report("report.md").contains("| one | alpha | passed |"));
}

// spec: DEV-091
#[test]
fn dev_091_a_failed_check_names_the_failed_step_and_its_message_and_keeps_the_picture() {
    let rig = Rig::new("check");
    rig.conf("one", "[alpha]\nsteps = a\nspec = AAA-001\n");
    rig.mode("alpha", "fail");
    let out = rig.run(&[]);
    assert_eq!(out.status.code(), Some(1));
    let md = rig.report("report.md");
    assert!(md.contains("| one | alpha | FAILED |"), "{md}");
    assert!(md.contains("step 2 `expect:@B<i>` failed: expected label <b>\"A&B\"; seen: C"), "{md}");
    assert!(md.contains("failed step: step 2") && md.contains("alpha-failed.png") && md.contains("alpha.log"), "{md}");
    assert!(rig.out().join("alpha-failed.png").exists() && rig.out().join("alpha.json").exists());
}

// spec: DEV-091
#[test]
fn dev_091_each_other_way_to_fail_has_its_own_reason() {
    let cases = [
        ("exit2", "exit code 2: the script does not parse"),
        ("exit3", "exit code 3: a pointer label is not drawn"),
        ("crash", "exit code 139 (a crash)"),
        ("noresult", "no result file"),
        ("okbutexit4", "exit code 4: a check failed"),
        ("failbutexit0", "step 2 `expect:@B<i>` failed"),
    ];
    for (mode, want) in cases {
        let rig = Rig::new("reasons");
        rig.conf("one", "[alpha]\nsteps = a\nspec = AAA-001\n");
        rig.mode("alpha", mode);
        let out = rig.run(&[]);
        assert_eq!(out.status.code(), Some(1), "{mode}");
        let md = rig.report("report.md");
        assert!(md.contains(&format!("- reason: {want}")) || md.contains(&format!("- reason: {want}, no result file")), "{mode}: {want} missing in {md}");
        assert!(md.contains("| one | alpha | FAILED |"), "{mode}");
    }
}

// ---- DEV-138 -------------------------------------------------------------------------------------------------------------

const EVENT_LOG: &str = concat!(
    r#"{"format":"shale-events","version":1,"build":"t","meta":{},"clock":"fake","content":false}"#,
    "\n",
    r#"{"f":30,"ms":1000,"kind":"input","what":"key","key":"Escape","mods":"","pressed":true,"repeat":false}"#,
    "\n",
    r#"{"f":31,"ms":1033,"kind":"ui","what":"modal","id":"settings","open":true}"#,
    "\n",
    r##"{"f":35,"ms":1166,"kind":"state","what":"note_saved","note":"#00000000000000aa"}"##,
    "\n",
    r#"{"f":40,"ms":1333,"kind":"ui","what":"modal","id":"settings","open":false}"#,
    "\n",
);

/// A run of the one scenario `alpha` with `keys` (lines of the scenario) whose event log is `log`; the report line of its reason.
fn log_run(tag: &str, keys: &str, log: Option<&str>) -> (Rig, Output) {
    let rig = Rig::new(tag);
    rig.conf("one", &format!("[alpha]\nsteps = a\nspec = AAA-001\n{keys}"));
    if let Some(log) = log {
        std::fs::write(rig.dir.join("modes/alpha.jsonl"), log).unwrap();
    }
    let out = rig.run(&[]);
    (rig, out)
}

// spec: DEV-138
#[test]
fn dev_138_a_scenario_with_events_or_never_gets_an_events_file_and_content_only_when_it_asks() {
    let (rig, out) = log_run("args", "events = kind=ui what=modal\n", Some(EVENT_LOG));
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(rig.fence_calls()[0].ends_with("--screenshot /out/alpha.png --result /out/alpha.json --size 1360x840 --events /out/alpha.jsonl --keys a"), "{}", rig.fence_calls()[0]);
    let (rig, out) = log_run("args-never", "never = kind=ui what=toast\nevents-content = yes\n", Some(EVENT_LOG));
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(rig.fence_calls()[0].contains("--events /out/alpha.jsonl --events-content --keys a"), "{}", rig.fence_calls()[0]);
    // without the keys nothing changes: no file, no check
    let (rig, out) = log_run("args-none", "", None);
    assert_eq!(out.status.code(), Some(0));
    assert!(!rig.fence_calls()[0].contains("--events"), "{}", rig.fence_calls()[0]);
}

// spec: DEV-138
#[test]
fn dev_138_the_patterns_must_match_in_order_with_other_events_between_and_never_patterns_must_not() {
    let ok = [
        "events = kind=ui what=modal id=settings open=true ; kind=ui what=modal id=settings open=false\n",
        "events = kind=state what=note_saved ; open=false\n",
        "events = f=35\nnever = kind=ui what=toast\n",
        "events = kind=input what=key key=Escape pressed=true repeat=false\n",
        "never = kind=ui what=modal id=settings open=maybe\n",
    ];
    for keys in ok {
        let (rig, out) = log_run("match", keys, Some(EVENT_LOG));
        assert_eq!(out.status.code(), Some(0), "{keys}: {} {}", stderr(&out), rig.report("report.md"));
    }
    let bad: [(&str, &str); 4] = [
        ("events = open=false ; open=true\n", "event log: no event matches `open=true`"),
        ("events = kind=ui what=toast\n", "event log: no event matches `kind=ui what=toast`"),
        ("never = kind=state what=note_saved\n", "event log: an event that must never happen did: `kind=state what=note_saved` matches {\"f\":35"),
        ("events = kind=ui\nnever = id=settings open=false\n", "event log: an event that must never happen did: `id=settings open=false`"),
    ];
    for (keys, want) in bad {
        let (rig, out) = log_run("nomatch", keys, Some(EVENT_LOG));
        assert_eq!(out.status.code(), Some(1), "{keys}");
        let md = rig.report("report.md");
        assert!(md.contains("| one | alpha | FAILED |") && md.contains(want), "{keys}: {want} missing in {md}");
    }
}

// spec: DEV-138
#[test]
fn dev_138_the_last_events_are_named_when_a_pattern_is_missing_and_a_failed_run_is_not_checked() {
    let (rig, _) = log_run("last", "events = kind=ui what=toast\n", Some(EVENT_LOG));
    let md = rig.report("report.md");
    assert!(md.contains("4 events, the last: ") && md.contains("\"what\":\"note_saved\"") && md.contains("\"open\":false"), "{md}");
    // a run that failed has its own reason, and the log is not the one that is named
    let rig = Rig::new("last-failed");
    rig.conf("one", "[alpha]\nsteps = a\nspec = AAA-001\nevents = kind=ui what=toast\n");
    rig.mode("alpha", "fail");
    let out = rig.run(&[]);
    assert_eq!(out.status.code(), Some(1));
    let md = rig.report("report.md");
    assert!(md.contains("step 2 `expect:@B<i>` failed") && !md.contains("event log"), "{md}");
}

// spec: DEV-138
#[test]
fn dev_138_a_log_that_is_missing_empty_broken_or_of_another_format_fails_the_run_with_its_reason() {
    let header = |format: &str, version: u32| format!("{{\"format\":\"{format}\",\"version\":{version}}}\n");
    let cases: Vec<(&str, Option<String>, &str)> = vec![
        ("none", None, "event log: the run wrote no event log"),
        ("empty", Some(String::new()), "event log: the run wrote no event log"),
        ("broken", Some(format!("{}this is not json\n", header("shale-events", 1))), "event log: the event log is not JSON Lines: line 2 of alpha.jsonl is not a JSON object"),
        ("format", Some(header("other", 1)), "event log: the log is not shale-events version 1"),
        ("version", Some(header("shale-events", 2)), "event log: the log is not shale-events version 1"),
    ];
    for (tag, log, want) in cases {
        let (rig, out) = log_run(tag, "events = kind=ui\n", log.as_deref());
        assert_eq!(out.status.code(), Some(1), "{tag}");
        let md = rig.report("report.md");
        assert!(md.contains(want), "{tag}: {want} missing in {md}");
    }
}

// spec: DEV-138
#[test]
fn dev_138_a_bad_pattern_is_exit_2_with_file_and_line_before_anything_runs() {
    let cases: &[(&str, &str)] = &[
        ("events = kind\n", "bad.conf:4: events: 'kind' is not key=value"),
        ("never = kind=ui what\n", "bad.conf:4: never: 'what' is not key=value"),
        ("events = kind=ui ;\n", "bad.conf:4: events: an empty pattern at the start or end"),
        ("events = ; kind=ui\n", "bad.conf:4: events: an empty pattern at the start or end"),
        ("events = kind=ui ; ; kind=state\n", "bad.conf:4: events: ';' is not key=value"),
        ("events = kind=ui kind=state\n", "bad.conf:4: events: the key 'kind' is twice in the pattern"),
        ("events =\n", "bad.conf:4: events: no pattern"),
        ("events = a=b;c=d\n", "bad.conf:4: events: 'a=b;c=d' is not key=value"),
        ("events-content = maybe\n", "bad.conf:4: events-content is yes or no, not 'maybe'"),
        ("events-content = yes\n", "bad.conf:1: the scenario 'a' has events-content without events or never"),
    ];
    for (keys, want) in cases {
        let rig = Rig::new("bad-patterns");
        rig.conf("bad", &format!("[a]\nsteps = x\nspec = AAA-001\n{keys}"));
        let out = rig.run(&["--list"]);
        assert_eq!(out.status.code(), Some(2), "{keys}: {}", stderr(&out));
        assert!(stderr(&out).contains(want), "{keys}: {want} missing in {}", stderr(&out));
        assert!(rig.fence_calls().is_empty(), "{keys}: nothing runs");
    }
}

// spec: DEV-138
#[test]
fn dev_138_the_event_log_stays_in_the_report_folder_and_the_patterns_are_normalized() {
    let (rig, out) = log_run("kept", "events =   kind=ui    what=modal  ;   kind=state\n", Some(EVENT_LOG));
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(rig.report("alpha.jsonl"), EVENT_LOG);
}

// ---- DEV-092 -------------------------------------------------------------------------------------------------------------

// spec: DEV-092
#[test]
fn dev_092_junit_has_a_suite_per_area_and_a_case_per_run_with_the_failure() {
    let rig = Rig::new("junit");
    two_areas(&rig);
    rig.mode("beta", "fail");
    let out = rig.run(&[]);
    assert_eq!(out.status.code(), Some(1));
    let xml = rig.report("junit.xml");
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"), "{xml}");
    assert!(xml.contains("<testsuites name=\"shale-ui-tests\" tests=\"3\" failures=\"1\""), "{xml}");
    assert!(xml.contains("<testsuite name=\"first\" tests=\"2\" failures=\"1\"") && xml.contains("<testsuite name=\"second\" tests=\"1\" failures=\"0\""), "{xml}");
    assert_eq!(xml.matches("<testcase ").count(), 3);
    assert!(xml.contains("<testcase classname=\"first\" name=\"alpha\" time=\""), "{xml}");
    assert_eq!(xml.matches("<failure ").count(), 1);
    // the times are seconds with decimals
    let time = xml.split("<testcase classname=\"first\" name=\"alpha\" time=\"").nth(1).unwrap().split('"').next().unwrap();
    assert!(time.parse::<f64>().is_ok(), "{time}");
}

// spec: DEV-092
#[test]
fn dev_092_names_and_texts_are_escaped_in_xml_and_html() {
    let rig = Rig::new("escape");
    rig.conf("one", "[alpha]\nsteps = a\nspec = AAA-001\n");
    rig.mode("alpha", "fail");
    assert_eq!(rig.run(&[]).status.code(), Some(1));
    let xml = rig.report("junit.xml");
    let html = rig.report("report.html");
    for text in [&xml, &html] {
        assert!(text.contains("expected label &lt;b&gt;&quot;A&amp;B&quot;; seen: C"), "{text}");
        assert!(text.contains("expect:@B&lt;i&gt;"), "{text}");
        assert!(!text.contains("<b>") && !text.contains("<i>"), "{text}");
    }
}

// spec: DEV-092
#[test]
fn dev_092_a_bar_in_a_step_is_escaped_in_the_markdown_tables_and_lines() {
    let rig = Rig::new("bars");
    rig.conf("one", "[alpha]\nsteps = a\nspec = AAA-001\n");
    rig.mode("alpha", "failbar");
    assert_eq!(rig.run(&[]).status.code(), Some(1));
    let md = rig.report("report.md");
    assert!(md.contains("failed: expected a\\|b; seen: c"), "{md}");
    assert!(md.contains("- failed step: step 2 `expect-file:x.md~a\\|b`"), "{md}");
    // the row of the table has its five cells and no unescaped bar inside
    let row = md.lines().find(|l| l.starts_with("| one | alpha |")).unwrap();
    assert_eq!(row, format!("| one | alpha | FAILED | {} | AAA-001 |", row.split(" | ").nth(3).unwrap()));
}

// spec: DEV-092
#[test]
fn dev_092_the_html_is_static_and_loads_nothing_and_shows_the_failure() {
    let rig = Rig::new("html");
    two_areas(&rig);
    rig.mode("alpha", "fail");
    assert_eq!(rig.run(&[]).status.code(), Some(1));
    let html = rig.report("report.html");
    let lower = html.to_lowercase();
    assert!(!lower.contains("<script") && !lower.contains("http://") && !lower.contains("https://") && !lower.contains("<link") && !lower.contains("@import"), "{html}");
    assert!(html.contains("<title>UI test report</title>") && html.contains("3 run(s): 2 passed, 1 failed"), "{html}");
    assert!(html.contains("<td>first</td><td>alpha</td><td class=\"fail\">FAILED</td>"), "{html}");
    assert!(html.contains("<td>second</td><td>gamma</td><td class=\"pass\">passed</td>") && html.contains("BBB-002 AAA-003"), "{html}");
    assert!(html.contains("<img src=\"alpha-failed.png\"") && html.contains("<a href=\"alpha.log\">"), "{html}");
    assert!(html.contains("failed step: <code>step 2 `expect:@B&lt;i&gt;`</code>"), "{html}");
}

// spec: DEV-092
#[test]
fn dev_092_the_report_folder_holds_all_the_files_of_the_runs() {
    let rig = Rig::new("files");
    rig.conf("one", BASIC);
    rig.mode("beta", "fail");
    assert_eq!(rig.run(&[]).status.code(), Some(1));
    let mut names: Vec<String> = std::fs::read_dir(rig.out()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["alpha.json", "alpha.log", "alpha.png", "beta-failed.png", "beta.json", "beta.log", "junit.xml", "report.html", "report.md"]);
}

// ---- DEV-093 -------------------------------------------------------------------------------------------------------------

// spec: DEV-093
#[test]
fn dev_093_the_coverage_counts_rows_per_spec_file_and_names_the_uncovered_ones() {
    let rig = Rig::new("coverage");
    two_areas(&rig);
    let out = rig.run(&["--coverage"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    // covered: AAA-001 AAA-002 AAA-003 BBB-001 BBB-002
    assert!(text.contains("| one.md | 4 | 3 | AAA-004 |"), "{text}");
    assert!(text.contains("| two.md | 2 | 2 | none |"), "{text}");
    assert!(!text.contains("none.md"), "a file with no rows is not listed: {text}");
    assert!(rig.fence_calls().is_empty() && rig.stack_calls().is_empty(), "--coverage runs nothing");
}

// spec: DEV-093
#[test]
fn dev_093_the_reports_end_with_the_coverage_of_all_scenarios_whatever_was_picked() {
    let rig = Rig::new("coverage-report");
    two_areas(&rig);
    // only `alpha` runs, but the table counts every scenario
    assert!(rig.run(&["alpha"]).status.success());
    let md = rig.report("report.md");
    assert!(md.contains("1 run(s): 1 passed, 0 failed") && !md.contains("| beta |"), "{md}");
    assert!(md.trim_end().ends_with("| two.md | 2 | 2 | none |"), "{md}");
    assert!(md.contains("## Spec coverage") && md.contains("| one.md | 4 | 3 | AAA-004 |"), "{md}");
    let html = rig.report("report.html");
    assert!(html.contains("<h2>Spec coverage</h2>") && html.contains("<tr><td>one.md</td><td>4</td><td>3</td><td>AAA-004</td></tr>"), "{html}");
    assert!(html.trim_end().ends_with("</table></body></html>"), "{html}");
}

// spec: DEV-093
#[test]
fn dev_093_the_real_scenarios_name_only_rows_that_exist() {
    // the real tests/ui/ against the real docs/spec/: --list parses every file and checks every spec ID (DEV-088)
    let out = Command::new("bash").arg(root().join("scripts/ui-tests.sh")).arg("--coverage").output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("| engineering.md |"), "{}", stdout(&out));
    let list = Command::new("bash").arg(root().join("scripts/ui-tests.sh")).arg("--list").output().unwrap();
    assert!(list.status.success(), "{}", stderr(&list));
    assert!(stdout(&list).lines().any(|l| l.starts_with("smoke\t")), "{}", stdout(&list));
}

// ---- the real run --------------------------------------------------------------------------------------------------------

// spec: DEV-090, DEV-091
#[test]
#[ignore = "needs podman and the image of tests/ui-env: runs the real scenarios of tests/ui/smoke.conf in the fence"]
fn ui_env_dev_090_the_smoke_scenarios_pass_in_a_real_window_in_the_fence() {
    let dir = TestDir::new("ui-tests-smoke");
    let out = dir.join("report");
    let run = Command::new("bash").arg(root().join("scripts/ui-tests.sh")).args(["--shale", env!("CARGO_BIN_EXE_shale"), "--out"]).arg(&out).arg("smoke").output().expect("bash runs");
    let err = stderr(&run);
    assert!(run.status.success(), "{err}\n{}", std::fs::read_to_string(out.join("report.md")).unwrap_or_default());
    assert!(out.join("junit.xml").exists() && out.join("report.html").exists());
    let xml = std::fs::read_to_string(out.join("junit.xml")).unwrap();
    assert!(xml.contains("failures=\"0\"") && xml.contains("<testcase "), "{xml}");
}

// spec: DEV-097
#[test]
fn dev_097_the_landing_and_the_forgejo_ci_do_not_run_the_ui_tests() {
    let mut files = vec![root().join("scripts").join("land.sh"), root().join(".forgejo").join("scripts").join("env-tests.sh")];
    let workflows = root().join(".forgejo").join("workflows");
    for entry in std::fs::read_dir(&workflows).unwrap() {
        let path = entry.unwrap().path();
        if matches!(path.extension().and_then(|e| e.to_str()), Some("yml" | "yaml")) {
            files.push(path);
        }
    }
    assert!(files.len() >= 4, "land.sh, env-tests.sh and the workflows are all read: {files:?}");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        // A comment may name the script, and a regex that picks the suite `ui_env` by the changed files writes `ui-tests\.sh`.
        // A call writes the name as it is.
        for (n, line) in text.lines().enumerate() {
            let code = line.trim_start();
            assert!(code.starts_with('#') || !code.contains("ui-tests.sh"), "{}:{} runs the UI tests, which run on demand only (DEV-097): {line}", file.display(), n + 1);
        }
    }
}

// spec: DEV-110
#[test]
fn dev_110_a_remote_folder_is_copied_for_the_run_mounted_at_remote_and_a_wrong_one_is_exit_2() {
    let rig = Rig::new("remote");
    std::fs::create_dir_all(rig.dir.join("ui/fixtures/bare/refs/heads")).unwrap();
    std::fs::write(rig.dir.join("ui/fixtures/bare/HEAD"), "ref: refs/heads/main\n").unwrap();
    rig.conf("one", "[alpha]\nsteps = expect:@A\nspec = AAA-001\nremote = bare\n\n[plain]\nsteps = expect:@A\nspec = AAA-002\n");
    let out = rig.run(&[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let calls = rig.fence_calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].contains("--mount ") && calls[0].contains("remote-alpha:/remote --out "), "a fresh copy at /remote: {}", calls[0]);
    assert!(!calls[1].contains("/remote"), "a scenario without `remote` mounts none: {}", calls[1]);
    // a folder that is not there, one outside the fixtures, an absolute one and an empty one are errors before anything runs
    let cases = [
        ("remote = missing", "bad.conf:4: remote 'missing': there is no folder"),
        ("remote = ../outside", "bad.conf:4: remote '../outside' is not a folder below tests/ui/fixtures/"),
        ("remote = /etc", "bad.conf:4: remote '/etc' is not a folder below"),
        ("remote =", "bad.conf:4: remote '' is not a folder below"),
    ];
    for (line, want) in cases {
        let rig = Rig::new("remote-bad");
        rig.conf("bad", &format!("[a]\nsteps = x\nspec = AAA-001\n{line}\n"));
        let out = rig.run(&["--list"]);
        assert_eq!(out.status.code(), Some(2), "{line}: {}", stderr(&out));
        assert!(stderr(&out).contains(want), "{line}: {want} missing in {}", stderr(&out));
        assert!(rig.fence_calls().is_empty(), "{line}: nothing runs");
    }
}

// spec: DEV-110
#[test]
fn dev_110_the_remote_fixtures_are_bare_repositories_without_hooks() {
    for name in ["remote-notes", "remote-empty"] {
        let dir = root().join("tests/ui/fixtures").join(name);
        assert!(dir.join("HEAD").is_file() && dir.join("config").is_file() && dir.join("objects").is_dir() && dir.join("refs/heads").is_dir(), "{name} is a bare repository");
        assert!(std::fs::read_to_string(dir.join("config")).unwrap().contains("bare = true"), "{name}");
        assert!(!dir.join("hooks").exists() && !dir.join("info").exists(), "{name}: no hook samples");
    }
    let notes = root().join("tests/ui/fixtures/remote-notes");
    let tip = std::fs::read_to_string(notes.join("refs/heads/main")).unwrap();
    let tip = tip.trim();
    assert!(tip.len() == 40 && tip.chars().all(|c| c.is_ascii_hexdigit()), "main is a loose ref: {tip}");
    assert!(notes.join("objects").join(&tip[..2]).join(&tip[2..]).is_file(), "the commit the ref names is a loose object");
    assert!(!notes.join("packed-refs").exists());
    let empty = root().join("tests/ui/fixtures/remote-empty");
    assert!(!empty.join("refs/heads/main").exists(), "remote-empty has no commit");
}

/// The sections of `tests/ui/exports.conf` as (name, the lines of the section).
fn exports_sections() -> Vec<(String, Vec<String>)> {
    let text = std::fs::read_to_string(root().join("tests/ui/exports.conf")).unwrap();
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name.to_string(), Vec::new()));
        } else if let Some((_, lines)) = out.last_mut() {
            lines.push(line.to_string());
        }
    }
    out
}

// spec: DEV-119
#[test]
fn dev_119_the_site_fixture_has_a_fixed_vault_id_and_the_bare_remote_as_its_address_and_the_scenarios_read_the_tree_there() {
    let vault = root().join("tests/ui/fixtures/site-publish-vault");
    let id = std::fs::read_to_string(vault.join(".shale/history-id")).unwrap();
    let id = id.trim();
    assert!(id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()), "the ID of the vault ({id}) is 32 hex digits, so the publish repository has a known place");
    let settings = std::fs::read_to_string(vault.join(".shale/settings.json")).unwrap();
    assert!(settings.contains("\"url\": \"/remote\"") && settings.contains("\"enabled\": true"), "{settings}");
    assert!(!vault.join(".git").exists(), "a foreign .git is not trusted (SYNC-076)");
    // every scenario that publishes there mounts a remote, puts the data folder inside the vault and looks where that leads
    let sections = exports_sections();
    let publishing: Vec<_> = sections.iter().filter(|(_, l)| l.iter().any(|x| x == "vault = site-publish-vault")).collect();
    assert!(publishing.len() >= 3, "the scenarios of the site tree, the take-over and the cancel");
    for (name, lines) in publishing {
        assert!(lines.iter().any(|l| l.starts_with("remote = remote-")), "{name} has a file remote");
        assert!(lines.iter().any(|l| l.starts_with("env = ") && l.contains("XDG_DATA_HOME=/vault/.data")), "{name} keeps the data folder in the vault");
        let steps = lines.iter().find(|l| l.starts_with("steps = ")).unwrap();
        assert!(steps.contains(&format!(".data/shale/vaults/{id}/publish/")), "{name} reads the publish repository of the vault ID");
    }
}

// spec: DEV-120
#[test]
fn dev_120_the_pretend_tex_of_the_tex_fixture_is_the_one_of_the_screenshots_and_a_scenario_makes_it_the_managed_tex() {
    let bin = "shale/texlive/bin/x86_64-linux";
    let ours = root().join("tests/ui/fixtures/export-tex-vault/.texdata").join(bin);
    let theirs = root().join("docs/screenshots/fixtures/fake-tex/data").join(bin);
    for name in ["lualatex", "biber", "kpsewhich"] {
        assert_eq!(std::fs::read(ours.join(name)).unwrap(), std::fs::read(theirs.join(name)).unwrap(), "{name} is the file of the screenshots (TEX-034)");
        assert_ne!(std::fs::metadata(ours.join(name)).unwrap().permissions().mode() & 0o111, 0, "{name} can be run");
    }
    assert!(root().join("tests/ui/fixtures/export-tex-vault/templates/tex/tuda/kinds/pub.toml").is_file(), "the set of the note");
    let sections = exports_sections();
    let (_, lines) = sections.iter().find(|(n, _)| n == "latex-export-compiles-with-the-pretend-tex-and-writes-the-pdf").expect("the scenario");
    assert!(lines.iter().any(|l| l == "vault = export-tex-vault") && lines.iter().any(|l| l == "env = SHALE_FAKE_DATA_DIR=/vault/.texdata"));
}
