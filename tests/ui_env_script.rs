//! The UI test environment `tests/ui-env/ui-env.sh` (DEV-084 .. DEV-087, #884): a podman network with no way out, the stacks attached
//! to it under their host names, a container with a fresh profile, and the fresh profile of `docs/screenshots/regen.sh`.
//!
//! The tests without `#[ignore]` need no container engine (`SHALE_UI_ENV_DRY_RUN=1` prints the command that would start the container).
//! The ignored ones need podman and run in the env suite `ui_env` (`.forgejo/scripts/env-tests.sh`, `scripts/land.sh`), or by hand:
//! `cargo test --test ui_env_script -- --ignored ui_env`. Linux only: the scripts are bash and the container engine is podman.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn ui_env_sh() -> PathBuf {
    root().join("tests/ui-env/ui-env.sh")
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A stand-in for the program: a file that exists and can be executed.
fn fake_binary(dir: &Path) -> PathBuf {
    let path = dir.join("shale");
    executable(&path, "#!/bin/sh\nexit 0\n");
    path
}

/// `ui-env.sh <args>` with `HOME` set to `home` and the engine not started (dry run).
fn dry(home: &Path, shale: &Path, args: &[&str]) -> Output {
    Command::new("bash").arg(ui_env_sh()).args(args).env("HOME", home).env("SHALE", shale).env("SHALE_UI_ENV_DRY_RUN", "1").output().expect("bash runs")
}

fn lines(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

/// The values of the `-e NAME=VALUE` arguments of the printed command.
fn env_of(lines: &[String]) -> Vec<String> {
    lines.windows(2).filter(|w| w[0] == "-e").map(|w| w[1].clone()).collect()
}

// spec: DEV-084
#[test]
fn dev_084_the_container_is_on_the_internal_network_only_and_can_do_nothing_else() {
    let dir = TestDir::new("ui-env-flags");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let out = dry(&home, &shale, &["run", "--", "--version"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let l = lines(&out);
    let at = |flag: &str| l.iter().position(|x| x == flag).unwrap_or_else(|| panic!("{flag} missing in {l:?}"));
    assert_eq!(l[at("--network") + 1], "shale-ui-net", "on the internal network and no other");
    assert_eq!(l.iter().filter(|x| x.as_str() == "--network").count(), 1, "{l:?}");
    for flag in ["--read-only", "--http-proxy=false", "--cap-drop=all", "--pull=never"] {
        assert!(l.iter().any(|x| x == flag), "{flag} missing in {l:?}");
    }
    assert!(l.iter().any(|x| x == "no-new-privileges"), "{l:?}");
    assert!(!l.iter().any(|x| x == "--privileged" || x.starts_with("--network=host")), "{l:?}");
}

// spec: DEV-084
#[test]
fn dev_084_the_network_script_has_no_other_way_out() {
    // the network is made `--internal` (no route and no gateway on the host); nothing in the script publishes a port or joins the host's network
    let text = std::fs::read_to_string(ui_env_sh()).unwrap();
    assert!(text.contains(r#"network create --internal "$NET""#), "the network must be created with --internal");
    for forbidden in ["--network host", "--network=host", "--publish", "--publish-all", "--privileged"] {
        assert!(!text.contains(forbidden), "ui-env.sh must not contain {forbidden:?}");
    }
}

// spec: DEV-085
#[test]
fn dev_085_an_unknown_stack_is_refused_and_the_known_ones_have_host_names() {
    let dir = TestDir::new("ui-env-stack");
    let shale = fake_binary(&dir);
    let out = dry(&dir, &shale, &["run", "--stacks", "nonesuch", "--", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("unknown stack 'nonesuch'"), "{}", stderr(&out));
    let text = std::fs::read_to_string(ui_env_sh()).unwrap();
    for name in ["dovecot", "mailpit", "radicale", "forgejo"] {
        assert!(text.contains(name), "host name {name} missing");
    }
}

// spec: DEV-114
#[test]
fn dev_114_the_mail_stack_forwards_localhost_18080_to_its_provider_and_nothing_else_is_forwarded() {
    let dir = TestDir::new("ui-env-forward");
    let shale = fake_binary(&dir);
    let var = |args: &[&str]| -> Option<String> {
        let out = dry(&dir, &shale, args);
        assert!(out.status.success(), "{}", stderr(&out));
        env_of(&lines(&out)).into_iter().find(|e| e.starts_with("UI_ENV_FORWARD="))
    };
    // the mail stack: one port, to the name the stack has on the network; the other stacks add nothing
    assert_eq!(var(&["run", "--stacks", "mail", "--", "x"]).as_deref(), Some("UI_ENV_FORWARD=18080=oauth:18080"));
    assert_eq!(var(&["run", "--stacks", "mail caldav", "--", "x"]).as_deref(), Some("UI_ENV_FORWARD=18080=oauth:18080"));
    assert_eq!(var(&["run", "--stacks", "caldav forgejo", "--", "x"]), None);
    assert_eq!(var(&["run", "--", "x"]), None, "no stack, no forwarder");
    // the container starts the forwarder on its own loopback only, before the program, and stops if the tool is missing
    let out = dry(&dir, &shale, &["run", "--stacks", "mail", "--", "x"]);
    let l = lines(&out);
    let setup = l.iter().find(|x| x.contains("exec \"$@\"")).expect("the setup script");
    assert!(setup.contains("socat \"TCP-LISTEN:${f%%=*},bind=127.0.0.1,fork,reuseaddr\" \"TCP:${f#*=}\" &"), "{setup}");
    assert!(setup.contains("command -v socat") && setup.find("socat \"TCP").unwrap() < setup.find("exec \"$@\"").unwrap(), "{setup}");
    // the image has the tool, and the address on the list is the one in the stack's list of names
    let containerfile = std::fs::read_to_string(root().join("tests/ui-env/Containerfile")).unwrap();
    assert!(containerfile.lines().any(|x| x.trim_start().starts_with("ca-certificates") && x.split_whitespace().any(|w| w == "socat")), "socat is installed in the image");
    let script = std::fs::read_to_string(ui_env_sh()).unwrap();
    assert!(script.contains("mail) echo \"shale-mail-env oauth dovecot mailpit oauth "), "the provider is the host name `oauth` of the mail stack");
}

// spec: DEV-085
#[test]
fn dev_085_the_certificates_of_the_stacks_name_the_hosts_and_keep_localhost() {
    for (stack, names) in [("mail", &["dovecot", "mailpit", "oauth"][..]), ("caldav", &["radicale"][..])] {
        let dir = TestDir::new(&format!("ui-env-certs-{stack}"));
        let script = dir.join("setup-certs.sh");
        std::fs::copy(root().join(format!("tests/{stack}-env/setup-certs.sh")), &script).unwrap();
        let run = Command::new("sh").arg(&script).output().expect("sh runs");
        assert!(run.status.success(), "{}", stderr(&run));
        let cert = dir.join("certs/tls.crt");
        let san = Command::new("openssl").args(["x509", "-noout", "-ext", "subjectAltName", "-in"]).arg(&cert).output().expect("openssl runs");
        let san = String::from_utf8_lossy(&san.stdout).to_string();
        for must in ["DNS:localhost", "IP Address:127.0.0.1"] {
            assert!(san.contains(must), "{stack}: {must} missing in {san}");
        }
        for name in names {
            assert!(san.contains(&format!("DNS:{name}")), "{stack}: {name} missing in {san}");
        }
        // a good certificate is left alone
        let before = std::fs::read(&cert).unwrap();
        let again = Command::new("sh").arg(&script).output().expect("sh runs");
        assert!(again.status.success());
        assert_eq!(before, std::fs::read(&cert).unwrap(), "{stack}: a good certificate must not be made again");
    }
}

// spec: DEV-086
#[test]
fn dev_086_the_profile_is_fresh_and_in_memory_and_nothing_of_the_host_is_passed() {
    let dir = TestDir::new("ui-env-profile");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let vault = dir.join("v");
    let output = dir.join("o");
    let out = dry(&home, &shale, &["run", "--vault", vault.to_str().unwrap(), "--out", output.to_str().unwrap(), "--", "--screenshot", "/out/a.png"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let l = lines(&out);
    let env = env_of(&l);
    for want in ["HOME=/profile/home", "XDG_CONFIG_HOME=/profile/config", "XDG_DATA_HOME=/profile/data", "XDG_CACHE_HOME=/profile/cache", "XDG_RUNTIME_DIR=/profile/run"] {
        assert!(env.iter().any(|e| e == want), "{want} missing in {env:?}");
    }
    assert!(l.iter().any(|x| x.starts_with("/profile:rw,mode=0700")), "the profile is a memory folder of the container: {l:?}");
    // the only mounts: the binary, the vault, the output (and the CA files of stacks); never the home folder or a session socket
    let mounts: Vec<&String> = l.windows(2).filter(|w| w[0] == "-v").map(|w| &w[1]).collect();
    assert_eq!(mounts.len(), 3, "{mounts:?}");
    assert!(mounts.iter().all(|m| !m.contains(home.to_str().unwrap())), "{mounts:?}");
    assert!(l.iter().any(|x| x.ends_with("/vault:rw")) && l.iter().any(|x| x.ends_with("/out:rw")), "{l:?}");
    // no variable of the host's session is named in the command
    for bad in ["DBUS", "XDG_RUNTIME_DIR=/run", "SSH_AUTH", "WAYLAND", "DISPLAY=:"] {
        assert!(!env.iter().any(|e| e.contains(bad)), "{bad} must not be passed: {env:?}");
    }
    // the program runs on a virtual display
    assert!(l.iter().any(|x| x == "xvfb-run"), "{l:?}");
}

// spec: DEV-101
#[test]
fn dev_101_config_is_mounted_read_only_copied_into_the_profile_and_asks_the_run_to_keep_it() {
    let dir = TestDir::new("ui-env-config");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let seed = dir.join("seed.toml");
    std::fs::write(&seed, "toolbar_size = 120\n").unwrap();
    let out = dry(&home, &shale, &["run", "--config", seed.to_str().unwrap(), "--", "--screenshot", "/out/a.png"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let l = lines(&out);
    assert!(l.iter().any(|x| x == &format!("{}:/seed/config.toml:ro", seed.display())), "read-only, at a fixed place: {l:?}");
    assert!(env_of(&l).iter().any(|e| e == "SHALE_KEEP_CONFIG=1"), "{:?}", env_of(&l));
    // the copy into the profile is made by the container before the program starts, owner-only
    let setup = l.iter().find(|x| x.contains("/seed/config.toml") && x.contains("exec")).expect("the setup script");
    assert!(setup.contains("cp /seed/config.toml \"$XDG_CONFIG_HOME/shale/config.toml\"") && setup.contains("chmod 0600"), "{setup}");
    // without --config nothing is mounted for it and the run does not keep a file
    let plain = dry(&home, &shale, &["run", "--", "--screenshot", "/out/a.png"]);
    let p = lines(&plain);
    assert!(!p.iter().any(|x| x.contains("/seed/config.toml:ro")) && !env_of(&p).iter().any(|e| e.starts_with("SHALE_KEEP_CONFIG")), "{p:?}");
    // a file that is not there and a home folder's dot file are refused
    let missing = dry(&home, &shale, &["run", "--config", dir.join("nope.toml").to_str().unwrap(), "--", "--screenshot", "x"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("is not a file"), "{}", stderr(&missing));
    std::fs::create_dir_all(home.join(".config")).unwrap();
    std::fs::write(home.join(".config/x.toml"), "").unwrap();
    let dot = dry(&home, &shale, &["run", "--config", home.join(".config/x.toml").to_str().unwrap(), "--", "--screenshot", "x"]);
    assert_eq!(dot.status.code(), Some(1));
    assert!(stderr(&dot).contains("dot folder"), "{}", stderr(&dot));
}

// spec: DEV-086
#[test]
fn dev_086_no_mount_of_the_home_folder_its_dot_folders_or_system_folders() {
    let dir = TestDir::new("ui-env-deny");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(home.join(".config")).unwrap();
    std::fs::create_dir_all(home.join("Notes")).unwrap();
    let denied = [
        home.clone(),
        home.join(".config"),
        home.join(".ssh/keys"),
        dir.to_path_buf(), // a folder that holds the home folder
        PathBuf::from("/"),
        PathBuf::from("/run/user/1000"),
        PathBuf::from("/etc"),
    ];
    for path in &denied {
        for how in ["--vault", "--out", "--mount"] {
            let value = if how == "--mount" { format!("{}:/x", path.display()) } else { path.display().to_string() };
            let out = dry(&home, &shale, &["run", how, &value, "--", "x"]);
            assert_eq!(out.status.code(), Some(1), "{how} {} must be refused: {}", path.display(), String::from_utf8_lossy(&out.stdout));
            assert!(stderr(&out).contains("refusing to mount"), "{}", stderr(&out));
        }
    }
    let ok = dry(&home, &shale, &["run", "--vault", home.join("Notes").to_str().unwrap(), "--", "x"]);
    assert!(ok.status.success(), "a vault below the home folder is fine: {}", stderr(&ok));
}

// spec: DEV-086
#[test]
fn dev_086_the_image_is_pinned_by_digest_for_both_architectures() {
    let text = std::fs::read_to_string(root().join("tests/ui-env/Containerfile")).unwrap();
    for arg in ["ARG BASE_AMD64=", "ARG BASE_ARM64="] {
        let line = text.lines().find(|l| l.starts_with(arg)).unwrap_or_else(|| panic!("{arg} missing"));
        let digest = line.split("@sha256:").nth(1).unwrap_or_else(|| panic!("{arg} must be pinned by digest: {line}"));
        assert_eq!(digest.len(), 64, "{line}");
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()), "{line}");
    }
    assert!(text.lines().any(|l| l == "FROM ${BASE}"), "the base is the one ui-env.sh picks by CPU");
    assert!(text.contains("GLIBC_2.44") && text.contains("arm64"), "the Containerfile says why the base is Arch and what it does on arm64");
}

// spec: DEV-086
#[test]
fn dev_086_run_needs_arguments_and_a_binary_and_says_so() {
    let dir = TestDir::new("ui-env-args");
    let shale = fake_binary(&dir);
    let none = dry(&dir, &shale, &["run"]);
    assert_eq!(none.status.code(), Some(1));
    assert!(stderr(&none).contains("nothing to run"), "{}", stderr(&none));
    let missing = dry(&dir, &dir.join("no-such-binary"), &["run", "--", "x"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("no shale binary"), "{}", stderr(&missing));
    let bad = dry(&dir, &shale, &["run", "--bogus", "--", "x"]);
    assert_eq!(bad.status.code(), Some(1));
    let usage = dry(&dir, &shale, &[]);
    assert_eq!(usage.status.code(), Some(2));
}

/// A stand-in `shale` for regen.sh that writes what it sees into the picture file and leaves a file in its home folder.
fn regen_probe(dir: &Path) -> PathBuf {
    let path = dir.join("shale");
    let script = r#"#!/bin/sh
# $1 is --screenshot, $2 the picture
out=$2
{
  echo "HOME=$HOME"
  echo "XDG_CONFIG_HOME=$XDG_CONFIG_HOME"
  echo "XDG_DATA_HOME=$XDG_DATA_HOME"
  echo "XDG_CACHE_HOME=$XDG_CACHE_HOME"
  echo "DBUS=${DBUS_SESSION_BUS_ADDRESS-unset}"
  echo "SSH=${SSH_AUTH_SOCK-unset}"
  echo "home-entries=$(ls -A "$HOME" | wc -l)"
} > "$out"
echo "left behind" > "$HOME/left-behind.txt"
"#;
    executable(&path, script);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
    path
}

// spec: DEV-087
#[test]
fn dev_087_regen_runs_every_picture_in_a_fresh_profile_that_is_removed_afterwards() {
    let dir = TestDir::new("ui-env-regen");
    let shale = regen_probe(&dir);
    let out = dir.join("out");
    let real_home = dir.join("real-home");
    std::fs::create_dir_all(real_home.join(".config")).unwrap();
    std::fs::write(real_home.join(".config/secret"), "x").unwrap();
    let regen = root().join("docs/screenshots/regen.sh");
    let list = Command::new("bash").arg(&regen).arg("--list").output().unwrap();
    let names = String::from_utf8_lossy(&list.stdout).lines().take(2).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(names.len(), 2);
    let run = Command::new("bash")
        .arg(&regen)
        .args(&names)
        .env("SHALE", &shale)
        .env("OUT", &out)
        .env("HOME", &real_home)
        .env("XDG_CONFIG_HOME", real_home.join(".config"))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1/bus")
        .env("SSH_AUTH_SOCK", "/run/user/1/ssh")
        .env("SHALE_REGEN_DISPLAY", "host")
        .output()
        .expect("bash runs");
    assert!(run.status.success(), "{}", stderr(&run));
    let mut homes = Vec::new();
    for name in &names {
        let seen = std::fs::read_to_string(out.join(format!("{name}.png"))).unwrap();
        let get = |key: &str| seen.lines().find_map(|l| l.strip_prefix(&format!("{key}="))).unwrap_or_else(|| panic!("{key} in {seen}")).to_string();
        let home = get("HOME");
        assert!(!home.starts_with(real_home.to_str().unwrap()), "{name}: the profile is not the person's home: {home}");
        assert_eq!(get("home-entries"), "0", "{name}: the home folder starts empty (nothing of an earlier run)");
        let profile = Path::new(&home).parent().unwrap().to_str().unwrap().to_string();
        for key in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"] {
            assert!(get(key).starts_with(&profile), "{name}: {key} is in the fresh profile: {}", get(key));
        }
        assert_eq!(get("DBUS"), "unset");
        assert_eq!(get("SSH"), "unset");
        assert!(!Path::new(&home).exists(), "{name}: the profile is removed afterwards ({home})");
        homes.push(home);
    }
    assert_ne!(homes[0], homes[1], "every picture has its own profile");
    assert!(real_home.join(".config/secret").exists());
}

fn ui_env(args: &[&str]) -> Output {
    Command::new("bash").arg(ui_env_sh()).args(args).output().expect("bash runs")
}

// spec: DEV-084, DEV-087
#[test]
#[ignore = "needs podman: tests/ui-env/ui-env.sh check"]
fn ui_env_dev_084_the_fence_holds_and_the_profile_is_not_the_hosts() {
    let _ = ui_env(&["down"]);
    let check = ui_env(&["check"]);
    let out = String::from_utf8_lossy(&check.stdout);
    let err = stderr(&check);
    let _ = ui_env(&["down"]);
    assert!(check.status.success(), "{out}\n{err}");
    for want in ["ok: the stack container 'probe' on the network is reachable by name", "ok: 1.1.1.1:443 (a public host) is not reachable", "ok: example.com does not resolve", "ok: the container has no default route", "not the host user's"]
    {
        assert!(out.contains(want), "{want} missing in {out}");
    }
    assert!(!out.contains("FAIL"), "{out}");
}

// spec: DEV-085
#[test]
#[ignore = "needs podman: a stand-in for the CalDAV stack is attached under its host name"]
fn ui_env_dev_085_an_attached_stack_is_reached_by_its_host_name() {
    let fake = "shale-ui-fake-radicale";
    let _ = ui_env(&["down"]);
    let _ = Command::new("podman").args(["rm", "-f", "-t", "0", fake]).output();
    // a container that carries the labels of the stack's compose project and listens on its port
    let started = Command::new("podman")
        .args(["run", "-d", "--rm", "--name", fake, "--pull=never", "--network", "podman", "--label", "com.docker.compose.project=shale-caldav-env", "--label", "com.docker.compose.service=radicale"])
        .args(["docker.io/library/alpine:3.24.2", "nc", "-ll", "-p", "5232", "-e", "/bin/true"])
        .output()
        .expect("podman runs");
    assert!(started.status.success(), "{}", stderr(&started));
    let made = Command::new("sh").arg(root().join("tests/caldav-env/setup-certs.sh")).output().unwrap();
    assert!(made.status.success(), "{}", stderr(&made));
    let script = "timeout 4 bash -c 'exec 3<>/dev/tcp/radicale/5232' && echo reached-radicale && test -s /certs/caldav/ca.crt && echo has-ca";
    let run = ui_env(&["run", "--no-display", "--stacks", "caldav", "--", "bash", "-c", script]);
    let _ = Command::new("podman").args(["rm", "-f", "-t", "0", fake]).output();
    let _ = ui_env(&["down"]);
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && out.contains("reached-radicale") && out.contains("has-ca"), "{out}\n{}", stderr(&run));
}

// spec: DEV-086
#[test]
#[ignore = "needs podman: two runs, each with a profile of its own"]
fn ui_env_dev_086_a_second_run_finds_nothing_of_the_first() {
    let _ = ui_env(&["down"]);
    let first = ui_env(&["run", "--no-display", "--", "bash", "-c", "echo secret > \"$HOME/note\"; ls -A \"$HOME\""]);
    let second = ui_env(&["run", "--no-display", "--", "bash", "-c", "ls -A \"$HOME\" | wc -l"]);
    let _ = ui_env(&["down"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(String::from_utf8_lossy(&first.stdout).contains("note"));
    assert_eq!(String::from_utf8_lossy(&second.stdout).trim(), "0");
}
