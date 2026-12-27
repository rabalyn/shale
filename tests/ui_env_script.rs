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
    // spec: DEV-108 (the container runs as the host user: the confinement of git needs a process that can write its id maps)
    for flag in ["--read-only", "--http-proxy=false", "--cap-drop=all", "--pull=never", "--userns=keep-id"] {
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
    assert!(text.contains(r#"network create --internal --subnet "$SUBNET" "$NET""#) && text.matches("network create").count() == 1, "the network must be created with --internal");
    for forbidden in ["--network host", "--network=host", "--publish", "--publish-all", "--privileged"] {
        assert!(!text.contains(forbidden), "ui-env.sh must not contain {forbidden:?}");
    }
}

/// A stand-in for podman that knows one network (the file `net` holds its subnet) and the containers on it (the file `on`).
const FAKE_ENGINE: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE/log"
case "$1 $2" in
  "network exists") [ -f "$FAKE/net" ] ;;
  "network inspect") cat "$FAKE/net" ;;
  "network rm") rm "$FAKE/net" ;;
  "network create") echo made > "$FAKE/net" ;;
  "ps -a") cat "$FAKE/on" ;;
esac
"#;

// spec: DEV-084, DEV-179
#[test]
fn dev_084_a_network_with_an_old_subnet_is_made_again_only_when_nothing_is_on_it() {
    let net_up = |subnet: Option<&str>, on: &str| {
        let dir = TestDir::new("ui-env-net");
        executable(&dir.join("podman"), FAKE_ENGINE);
        std::fs::write(dir.join("on"), on).unwrap();
        if let Some(s) = subnet {
            std::fs::write(dir.join("net"), s).unwrap();
        }
        let out = Command::new("bash")
            .arg(ui_env_sh())
            .args(["net", "up"])
            .env("SHALE_UI_ENV_PODMAN", dir.join("podman"))
            .env("FAKE", &*dir)
            .env("SHALE_ENV_LOCK_FILE", dir.join("lock"))
            .env_remove("SHALE_ENV_LOCK_TOKEN")
            .output()
            .expect("bash runs");
        let log = std::fs::read_to_string(dir.join("log")).unwrap_or_default();
        (out, log)
    };
    let create = "network create --internal --subnet 198.51.100.0/24 shale-ui-net\n";
    let (out, log) = net_up(None, "");
    assert!(out.status.success() && log.contains(create) && !log.contains("network rm"), "{}{log}", stderr(&out));
    let (out, log) = net_up(Some("198.51.100.0/24"), "shale-ui-run\n");
    assert!(out.status.success() && !log.contains("network create") && !log.contains("network rm"), "{}{log}", stderr(&out));
    let (out, log) = net_up(Some("10.89.3.0/24"), "");
    let (gone, made) = (log.find("network rm shale-ui-net"), log.find(create));
    assert!(out.status.success() && gone.is_some() && gone < made, "{}{log}", stderr(&out));
    // something runs on the old one: it is left alone
    let (out, log) = net_up(Some("10.89.3.0/24"), "shale-mail-env_dovecot_1\n");
    assert_eq!(out.status.code(), Some(1), "{log}");
    assert!(stderr(&out).contains("net down") && !log.contains("network rm") && !log.contains("network create"), "{}{log}", stderr(&out));
}

// spec: DEV-206, DEV-086
#[test]
fn dev_206_the_profile_can_be_a_folder_on_disk_and_the_default_stays_the_memory_disk() {
    let dir = TestDir::new("ui-env-profile");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let tmpfs = "/profile:rw,mode=0700,size=1g,nosuid,nodev,U";
    let default = lines(&dry(&home, &shale, &["run", "--", "x"]));
    assert!(default.windows(2).any(|w| w[0] == "--tmpfs" && w[1] == tmpfs), "{default:?}");
    // an empty folder: mounted at /profile, and the memory disk is gone
    let profile = dir.join("profile");
    std::fs::create_dir_all(&profile).unwrap();
    let out = dry(&home, &shale, &["run", "--profile", profile.to_str().unwrap(), "--", "x"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let l = lines(&out);
    let real = std::fs::canonicalize(&profile).unwrap();
    assert!(l.windows(2).any(|w| w[0] == "-v" && w[1] == format!("{}:/profile:rw", real.display())), "{l:?}");
    assert!(!l.iter().any(|x| x == tmpfs), "{l:?}");
    // a folder with something in it and no marker is not a profile of ours
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("file"), "x").unwrap();
    let out = dry(&home, &shale, &["run", "--profile", other.to_str().unwrap(), "--", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("has no .shale-ui-env-profile"), "{}", stderr(&out));
    // the marker of an earlier run makes it reusable
    std::fs::write(other.join(".shale-ui-env-profile"), "").unwrap();
    assert!(dry(&home, &shale, &["run", "--profile", other.to_str().unwrap(), "--", "x"]).status.success());
    // the fence of every mount applies: a dot folder of the home folder, a system folder
    std::fs::create_dir_all(home.join(".cache/prof")).unwrap();
    let out = dry(&home, &shale, &["run", "--profile", home.join(".cache/prof").to_str().unwrap(), "--", "x"]);
    assert!(!out.status.success() && stderr(&out).contains("dot folder of the home folder"), "{}", stderr(&out));
    let out = dry(&home, &shale, &["run", "--profile", "/etc/profile-x", "--", "x"]);
    assert!(!out.status.success() && stderr(&out).contains("a system folder"), "{}", stderr(&out));
    // a drive the desktop mounted (/run/media/<user>/<drive>, and below it) is a data folder; /run/media and /run/media/<user> are refused
    for ok in ["/run/media/nobody/disk", "/run/media/nobody/disk/profile-x"] {
        let out = dry(&home, &shale, &["run", "--profile", ok, "--", "x"]);
        assert!(out.status.success(), "{ok}: {}", stderr(&out));
    }
    for bad in ["/run/media", "/run/media/nobody", "/run", "/run/user/1000/profile-x"] {
        let out = dry(&home, &shale, &["run", "--profile", bad, "--", "x"]);
        assert!(!out.status.success() && stderr(&out).contains("a system folder"), "{bad}: {}", stderr(&out));
    }
    // a dry run changes nothing on disk
    assert!(!profile.join(".shale-ui-env-profile").exists());
}

// spec: DEV-215
#[test]
fn dev_215_the_memory_of_the_container_can_be_capped_without_swap_for_the_memory_harness_only() {
    let dir = TestDir::new("ui-env-memory");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let run = |extra: &[&str]| {
        let mut args = vec!["run"];
        args.extend_from_slice(extra);
        args.extend_from_slice(&["--", "x"]);
        dry(&home, &shale, &args)
    };
    // without the option the command has no memory argument at all
    let plain = lines(&run(&[]));
    assert!(!plain.iter().any(|l| l.starts_with("--memory")), "{plain:?}");
    // the cap and an equal memory + swap, so there is no swap
    for size in ["4g", "8192m", "12g"] {
        let out = run(&["--name", "shale-ui-run-mem-a1", "--memory", size]);
        assert!(out.status.success(), "{size}: {}", stderr(&out));
        let l = lines(&out);
        assert!(l.windows(2).any(|w| w[0] == "--memory" && w[1] == size), "{l:?}");
        assert!(l.windows(2).any(|w| w[0] == "--memory-swap" && w[1] == size), "{l:?}");
    }
    // a plain size only: a number and m or g
    for bad in ["4", "4gb", "0g", "-4g", "4.5g", "4g;ls", "$(id)", "g", "1e3m", "99999999m"] {
        let out = run(&["--name", "shale-ui-run-mem-a1", "--memory", bad]);
        assert!(!out.status.success() && stderr(&out).contains("not a plain size"), "{bad:?}: {}", stderr(&out));
    }
    // only the harness's own names, whatever the order of the options
    let out = run(&["--memory", "4g"]);
    assert!(!out.status.success() && stderr(&out).contains("--memory is for the memory harness"), "{}", stderr(&out));
    // (a name of another kind is refused by the name itself, whatever the order of the options, DEV-208: the cap is never given to it)
    for args in [vec!["--memory", "4g", "--name", "shale-ui-run-1"], vec!["--name", "shale-ui-run-1", "--memory", "4g"]] {
        let out = run(&args);
        assert!(!out.status.success() && stderr(&out).contains("must begin with shale-ui-run-mem-"), "{args:?}: {}", stderr(&out));
        assert!(!lines(&out).iter().any(|l| l == "--memory"), "{args:?}");
    }
    // spec: DEV-227
    let l = lines(&run(&["--name", "shale-ui-run-mem-a1", "--oom-score-adj", "800"]));
    assert!(l.windows(2).any(|w| w[0] == "--oom-score-adj" && w[1] == "800"), "{l:?}");
    assert!(!run(&["--name", "shale-ui-run-mem-a1", "--oom-score-adj", "-1"]).status.success());
    assert!(!run(&["--oom-score-adj", "800"]).status.success());
    let l = lines(&run(&["--memory", "8g", "--name", "shale-ui-run-mem-zz"]));
    assert!(l.windows(2).any(|w| w[0] == "--memory" && w[1] == "8g"), "{l:?}");
}

// spec: DEV-218
#[test]
fn dev_218_the_container_can_be_held_to_processors_by_an_affinity_for_the_memory_harness_only() {
    let dir = TestDir::new("ui-env-cpuset");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let run = |extra: &[&str]| {
        let mut args = vec!["run"];
        args.extend_from_slice(extra);
        args.extend_from_slice(&["--", "x"]);
        dry(&home, &shale, &args)
    };
    assert!(!lines(&run(&[])).iter().any(|l| l.starts_with("--cpuset")), "no processor argument without the option");
    for list in ["0,2,4,6", "0-3", "5", "0-3,8,10-11"] {
        let out = run(&["--name", "shale-ui-run-mem-a1", "--cpuset-cpus", list]);
        assert!(out.status.success(), "{list}: {}", stderr(&out));
        assert!(lines(&out).windows(2).any(|w| w[0] == "--cpuset-cpus" && w[1] == list), "{list}");
    }
    // a list of processors only; no quota option exists
    for bad in ["", "a", "0;ls", "0,", "-1", "0-", "$(id)", "0 1"] {
        let out = run(&["--name", "shale-ui-run-mem-a1", "--cpuset-cpus", bad]);
        assert!(!out.status.success(), "{bad:?} must be refused");
    }
    let out = run(&["--cpuset-cpus", "0-3"]);
    assert!(!out.status.success() && stderr(&out).contains("--cpuset-cpus is for the memory harness"), "{}", stderr(&out));
    assert!(!run(&["--name", "shale-ui-run-mem-a1", "--cpus", "4"]).status.success(), "a share of processor time is not offered");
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
    assert_eq!(var(&["run", "--stacks", "caldav forgejo", "--", "x"]).as_deref(), Some("UI_ENV_FORWARD=13000=forgejo:3000"));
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

// spec: DEV-085, DEV-170
#[test]
fn dev_085_the_certificates_of_the_stacks_name_the_hosts_and_keep_localhost() {
    for (stack, names) in [("mail", &["dovecot", "mailpit", "oauth"][..]), ("caldav", &["radicale"][..]), ("forgejo", &["forgejo"][..])] {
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
    // the probe's "picture" is the text of what it saw, so the WebP encoder is a stand-in that keeps the bytes
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    executable(
        &bin.join("ffmpeg"),
        r#"#!/bin/sh
case " $* " in *" -encoders "*) echo " V....D libwebp  libwebp WebP image"; exit 0;; esac
in=
last=
while [ $# -gt 0 ]; do
  if [ "$1" = "-i" ]; then in=$2; fi
  last=$1
  shift
done
cp "$in" "$last"
"#,
    );
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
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
        .env("PATH", path)
        .output()
        .expect("bash runs");
    assert!(run.status.success(), "{}", stderr(&run));
    let mut homes = Vec::new();
    for name in &names {
        let seen = std::fs::read_to_string(out.join(format!("{name}.webp"))).unwrap();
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

// spec: DEV-108
#[test]
fn dev_108_the_image_names_git_curl_openssh_and_a_pretend_keyring_and_a_run_can_have_no_git() {
    let text = std::fs::read_to_string(root().join("tests/ui-env/Containerfile")).unwrap();
    let packages: Vec<&str> = text.lines().filter(|l| l.starts_with("        ")).flat_map(|l| l.trim().trim_end_matches('\\').split_whitespace()).collect();
    for want in ["git", "git-lfs", "curl", "openssh", "wqy-microhei", "ttf-dejavu"] {
        assert!(packages.contains(&want), "the image installs {want}: {packages:?}");
    }
    assert!(text.lines().any(|l| l == "COPY secret-tool /usr/local/bin/secret-tool"), "the pretend keyring is in the image");
    assert!(root().join("tests/ui-env/secret-tool").is_file());
    // a change of the copied file builds the image again: its hash is part of the tag
    let script = std::fs::read_to_string(ui_env_sh()).unwrap();
    assert!(script.contains("\"$here/Containerfile\" \"$here/secret-tool\""), "the image tag is made from the Containerfile and secret-tool");
    // the file that hides git cannot be run and is empty
    let no_exec = root().join("tests/ui-env/no-exec");
    assert_eq!(std::fs::metadata(&no_exec).unwrap().len(), 0);
    assert_eq!(std::fs::metadata(&no_exec).unwrap().permissions().mode() & 0o111, 0, "no execute bit");

    let dir = TestDir::new("ui-env-no-git");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let with = dry(&home, &shale, &["run", "--env", "SHALE_UI_NO_GIT=1", "--env", "SHALE_FAKE_NOW=2026-11-15T10:00:00", "--", "--screenshot", "/out/a.png"]);
    assert!(with.status.success(), "{}", stderr(&with));
    let l = lines(&with);
    for target in ["/usr/bin/git:ro", "/usr/bin/git-lfs:ro"] {
        assert!(l.iter().any(|x| x == &format!("{}:{target}", no_exec.display())), "{target} is hidden by the empty file: {l:?}");
    }
    let env = env_of(&l);
    assert!(!env.iter().any(|e| e.starts_with("SHALE_UI_NO_GIT")), "it is no variable of the program: {env:?}");
    assert!(env.iter().any(|e| e == "SHALE_FAKE_NOW=2026-11-15T10:00:00"), "other variables go on: {env:?}");
    // a run without it keeps the git of the image: nothing of no-exec is mounted
    let plain = lines(&dry(&home, &shale, &["run", "--", "--screenshot", "/out/a.png"]));
    assert!(!plain.iter().any(|x| x.contains("no-exec")), "{plain:?}");
}

// spec: DEV-108
#[test]
fn dev_108_the_pretend_keyring_keeps_looks_up_and_clears_entries() {
    let dir = TestDir::new("ui-env-keyring");
    let secrets = dir.join("secrets");
    let tool = root().join("tests/ui-env/secret-tool");
    let run = |args: &[&str], input: &str| -> Output {
        use std::io::Write;
        let mut child = Command::new("sh").arg(&tool).args(args).env("FAKE_SECRET_DIR", &secrets).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().expect("sh runs");
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let attrs = ["--", "application", "shale-git", "server", "https://example.test", "user", "ada"];
    let store: Vec<&str> = ["store", "--label", "Shale git token"].into_iter().chain(attrs).collect();
    let lookup: Vec<&str> = ["lookup"].into_iter().chain(attrs).collect();
    let clear: Vec<&str> = ["clear"].into_iter().chain(attrs).collect();
    // the probe succeeds (a keyring is there), and a missing entry is a failure with no output
    assert!(run(&["search", "application", "shale-caldav-probe"], "").status.success());
    let none = run(&lookup, "");
    assert!(!none.status.success() && none.stdout.is_empty());
    assert!(run(&store, "a-test-token").status.success());
    let found = run(&lookup, "");
    assert!(found.status.success());
    assert_eq!(String::from_utf8_lossy(&found.stdout), "a-test-token");
    // another entry is another file
    let other = run(&["lookup", "--", "application", "shale-git", "server", "https://example.test", "user", "bob"], "");
    assert!(!other.status.success());
    assert!(run(&clear, "").status.success());
    assert!(!run(&lookup, "").status.success());
    // an unknown command is refused
    assert_eq!(run(&["frobnicate"], "").status.code(), Some(2));
    // the folder is the owner's only
    assert_eq!(std::fs::metadata(&secrets).unwrap().permissions().mode() & 0o077, 0);
}

// spec: DEV-109
#[test]
fn dev_109_the_forgejo_script_seeds_the_repository_on_up_and_the_readme_says_so() {
    let script = std::fs::read_to_string(root().join("tests/forgejo-env/forgejo-env.sh")).unwrap();
    // `up` calls the seeding after the administrator can sign in; it makes the repository and its two notes in order
    let up = script.split("  up)").nth(1).and_then(|s| s.split("  down)").next()).expect("the up branch");
    assert!(up.contains("seed_repo"), "{up}");
    assert!(up.find("/api/v1/user\"").unwrap() < up.find("seed_repo").unwrap(), "the repository is made once the administrator works");
    let seed = script.split("seed_repo() {").nth(1).and_then(|s| s.split("\n}\n").next()).expect("the seed function");
    assert!(seed.contains("\"name\":\"ui-sync\"") && seed.contains("\"private\":true") && seed.contains("\"default_branch\":\"main\""), "{seed}");
    let first = seed.find("put_note Alpha.md").expect("Alpha.md");
    let second = seed.find("put_note Second.md").expect("Second.md");
    assert!(first < second, "two commits, in this order");
    // a second `up` finds the second note and does nothing
    assert!(seed.trim_start().starts_with("if curl") && seed.contains("contents/Second.md") && seed.contains("return 0"), "{seed}");
    let readme = std::fs::read_to_string(root().join("tests/forgejo-env/README.md")).unwrap();
    assert!(readme.contains("shale/ui-sync"), "the README names the seeded repository");
}

// spec: DEV-118
#[test]
fn dev_118_the_image_has_the_real_pandoc_outside_the_search_path_and_the_scenarios_put_it_on_path() {
    let text = std::fs::read_to_string(root().join("tests/ui-env/Containerfile")).unwrap();
    let packages: Vec<&str> = text.lines().filter(|l| l.starts_with("        ")).flat_map(|l| l.trim().trim_end_matches('\\').split_whitespace()).collect();
    assert!(packages.contains(&"pandoc-cli"), "the image installs pandoc: {packages:?}");
    assert!(text.contains("mv /usr/bin/pandoc /opt/pandoc/pandoc"), "pandoc is moved out of /usr/bin, a place Shale always searches");
    // the scenarios of a Word file say where it is; the ones of a missing pandoc do not
    let conf = std::fs::read_to_string(root().join("tests/ui/exports.conf")).unwrap();
    assert!(conf.contains("env = PATH=/opt/pandoc:/usr/local/bin:/usr/bin:/bin"), "a scenario of the Word file puts /opt/pandoc on PATH");
    let missing = conf.split("[word-dialog-without-pandoc-says-so-and-exports-nothing]").nth(1).and_then(|s| s.split("\n[").next()).expect("the scenario");
    assert!(!missing.contains("env ="), "the scenario of a missing pandoc keeps the default PATH:{missing}");
}

// spec: DEV-118
#[test]
#[ignore = "needs podman: the image of the fence with its pandoc"]
fn ui_env_dev_118_the_image_runs_pandoc_from_its_own_folder_and_finds_none_on_the_default_path() {
    let _ = ui_env(&["down"]);
    let script = r#"
/opt/pandoc/pandoc --version | head -1
command -v pandoc >/dev/null && echo pandoc-on-path || echo no-pandoc-on-path
printf '# T\n\ntext\n' | /opt/pandoc/pandoc -f commonmark -t docx -o /tmp/t.docx && head -c 2 /tmp/t.docx && echo && echo docx-ok
"#;
    let run = ui_env(&["run", "--no-display", "--", "bash", "-c", script]);
    let _ = ui_env(&["down"]);
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{out}\n{}", stderr(&run));
    for want in ["pandoc 3", "no-pandoc-on-path", "PK", "docx-ok"] {
        assert!(out.contains(want), "{want} missing in {out}");
    }
}

// spec: DEV-108
#[test]
#[ignore = "needs podman: the image of the fence with its git, curl, openssh and keyring"]
fn ui_env_dev_108_the_image_runs_git_and_keeps_a_token_in_its_keyring() {
    let _ = ui_env(&["down"]);
    let script = r#"
git --version && git-lfs version >/dev/null && curl --version >/dev/null && ssh -V 2>&1 && echo tools-ok
secret-tool search application shale-caldav-probe && echo keyring-probe-ok
printf %s a-test-token | secret-tool store --label t -- application shale-git server https://example.test user ada
test "$(secret-tool lookup -- application shale-git server https://example.test user ada)" = a-test-token && echo keyring-roundtrip-ok
mkdir /tmp/r && git init -q --bare /tmp/r/x.git && git ls-remote /tmp/r/x.git && echo file-remote-ok
"#;
    let run = ui_env(&["run", "--no-display", "--", "bash", "-c", script]);
    let hidden = ui_env(&["run", "--no-display", "--env", "SHALE_UI_NO_GIT=1", "--", "bash", "-c", "git --version 2>&1; echo status=$?"]);
    let _ = ui_env(&["down"]);
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{out}\n{}", stderr(&run));
    for want in ["tools-ok", "keyring-probe-ok", "keyring-roundtrip-ok", "file-remote-ok"] {
        assert!(out.contains(want), "{want} missing in {out}");
    }
    let no_git = String::from_utf8_lossy(&hidden.stdout);
    assert!(!no_git.contains("git version") && !no_git.contains("status=0"), "git cannot be run with SHALE_UI_NO_GIT=1: {no_git}");
}

// ---- recording in the fence: secrets, more stacks, ffmpeg (DEV-222, #1347) ----

/// `seed-secrets FILE` with the pretend `secret-tool` of the image, its entries in `keyring`.
fn seed(file: &Path, keyring: &Path) -> Output {
    Command::new("sh").arg(root().join("tests/ui-env/seed-secrets")).arg(file).env("SHALE_SEED_SECRET_TOOL", root().join("tests/ui-env/secret-tool")).env("FAKE_SECRET_DIR", keyring).output().expect("sh runs")
}

/// What the pretend `secret-tool` finds for the attributes the program asks the keyring for (`--`, then application, server, user).
fn lookup(keyring: &Path, application: &str, server: &str, user: &str) -> Option<String> {
    let out = Command::new("sh").arg(root().join("tests/ui-env/secret-tool")).args(["lookup", "--", "application", application, "server", server, "user", user]).env("FAKE_SECRET_DIR", keyring).output().expect("sh runs");
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

// spec: DEV-222
#[test]
fn dev_222_seeded_secrets_are_found_by_the_pretend_secret_tool_under_the_attributes_the_program_uses() {
    // the program asks the keyring for `application`, `server` and `user`, in this order, after `--`
    let source = std::fs::read_to_string(root().join("src/secrets/secret_tool.rs")).unwrap();
    assert!(source.contains(r#"["--", "application", app, "server", server, "user", user]"#), "src/secrets/secret_tool.rs asks for other attributes; fix seed-secrets and the format of `secrets`");
    let dir = TestDir::new("ui-env-seed-secrets");
    let keyring = dir.join("keyring");
    let file = dir.join("secrets.txt");
    std::fs::write(&file, "# test credentials of the stacks only\n\nshale-paperless|http://localhost:18100|admin|pw|with|bars\nshale-addon/zammad|acct 1|token|tok-1\nlast|s|u|no-newline-at-the-end").unwrap();
    let out = seed(&file, &keyring);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(out.stdout.is_empty() && !stderr(&out).contains("pw|with"), "a value is printed nowhere");
    assert_eq!(lookup(&keyring, "shale-paperless", "http://localhost:18100", "admin").as_deref(), Some("pw|with|bars"), "the value is the rest of the line, with no newline");
    assert_eq!(lookup(&keyring, "shale-addon/zammad", "acct 1", "token").as_deref(), Some("tok-1"));
    assert_eq!(lookup(&keyring, "last", "s", "u").as_deref(), Some("no-newline-at-the-end"), "a last line without a newline counts");
    assert_eq!(lookup(&keyring, "shale-paperless", "http://localhost:18100", "other"), None, "only what the file says");
    assert_eq!(std::fs::read_dir(&keyring).unwrap().count(), 3, "a comment and an empty line make no entry");
    // a line without its four parts stops the run, names its number and never prints its text
    let bad = dir.join("bad.txt");
    std::fs::write(&bad, "ok|s|u|v\nsecretvalue-only|two\n").unwrap();
    let out = seed(&bad, &dir.join("keyring2"));
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("line 2 of") && !stderr(&out).contains("secretvalue-only"), "{}", stderr(&out));
    assert_eq!(seed(&dir.join("nothing"), &keyring).status.code(), Some(2));
}

// spec: DEV-222
#[test]
fn dev_222_secrets_are_mounted_read_only_put_into_the_profile_by_the_image_and_are_on_no_command_line() {
    let dir = TestDir::new("ui-env-secrets");
    let shale = fake_binary(&dir);
    let home = dir.join("home");
    std::fs::create_dir_all(home.join(".config")).unwrap();
    let file = dir.join("secrets.txt");
    std::fs::write(&file, "shale-paperless|http://localhost:18100|admin|the-test-password\n").unwrap();
    let out = dry(&home, &shale, &["run", "--secrets", file.to_str().unwrap(), "--", "--screenshot", "/out/a.png"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let l = lines(&out);
    assert!(l.iter().any(|x| x == &format!("{}:/seed/secrets:ro", file.display())), "read-only, at a fixed place: {l:?}");
    let setup = l.iter().find(|x| x.contains("exec \"$@\"")).expect("the setup script");
    assert!(setup.contains("/usr/local/bin/seed-secrets /seed/secrets || exit 125"), "{setup}");
    assert!(setup.find("seed-secrets").unwrap() < setup.find("exec \"$@\"").unwrap() && setup.find("seed-secrets").unwrap() > setup.find("mkdir -p -m 0700").unwrap(), "{setup}");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("the-test-password"), "the value is not in the engine command");
    // without --secrets nothing is mounted, and the profile has no entries
    let plain = lines(&dry(&home, &shale, &["run", "--", "x"]));
    // (the setup script of the container names the place whatever is mounted: the mount is what is looked for)
    assert!(!plain.iter().any(|x| x.ends_with(":/seed/secrets:ro")), "{plain:?}");
    // a file that is not there, and one in a dot folder of the home folder, are refused
    let missing = dry(&home, &shale, &["run", "--secrets", dir.join("nope.txt").to_str().unwrap(), "--", "x"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("is not a file"), "{}", stderr(&missing));
    std::fs::write(home.join(".config/s.txt"), "a|b|c|d\n").unwrap();
    let dot = dry(&home, &shale, &["run", "--secrets", home.join(".config/s.txt").to_str().unwrap(), "--", "x"]);
    assert_eq!(dot.status.code(), Some(1));
    assert!(stderr(&dot).contains("dot folder"), "{}", stderr(&dot));
}

// spec: DEV-085, DEV-222
#[test]
fn dev_222_paperless_zammad_and_xwiki_have_a_host_name_and_a_forward_to_the_port_the_tests_use() {
    let dir = TestDir::new("ui-env-more-stacks");
    let shale = fake_binary(&dir);
    let listed = Command::new("bash").arg(ui_env_sh()).arg("stacks").output().expect("bash runs");
    assert_eq!(String::from_utf8_lossy(&listed.stdout).trim(), "mail caldav forgejo paperless zammad xwiki matrix feeds netbox");
    let refused = dry(&dir, &shale, &["run", "--stacks", "nonesuch", "--", "x"]);
    assert!(stderr(&refused).contains("(known: mail caldav forgejo paperless zammad xwiki matrix feeds netbox)"), "{}", stderr(&refused));
    let tests = root().join("tests");
    let text = |f: &str| std::fs::read_to_string(tests.join(f)).unwrap();
    // (stack, forward, what the stack's own files say: the compose project, the service, the port inside and the one on 127.0.0.1)
    let paperless = text("paperless-env/compose.yaml");
    let xwiki = text("xwiki-env/compose.yaml");
    let zammad = text("zammad-env/zammad-env.sh");
    assert!(paperless.contains("name: shale-paperless-env") && paperless.contains("\n  paperless:\n") && paperless.contains("\"127.0.0.1:18100:8000\""), "paperless");
    // (the project and the port can be given for a copy of the stack that the memory harness attaches, DEV-196: the defaults are the stack's own)
    assert!(xwiki.contains("name: ${SHALE_XWIKI_ENV_PROJECT:-shale-xwiki-env}") && xwiki.contains("\n  xwiki:\n") && xwiki.contains("\"127.0.0.1:${SHALE_XWIKI_ENV_PORT:-18190}:8080\""), "xwiki");
    assert!(zammad.contains("PORT=18095") && zammad.contains("PROJECT=shale-zammad-env") && text("zammad-env/podmanize_compose.py").contains("\"zammad-nginx\"") && text("zammad-env/podmanize_compose.py").contains("8095:8080"), "zammad");
    let script = std::fs::read_to_string(ui_env_sh()).unwrap();
    for (stack, line) in
        [("paperless", "paperless) echo \"shale-paperless-env paperless paperless -\" ;;"), ("zammad", "zammad) echo \"shale-zammad-env zammad-nginx zammad -\" ;;"), ("xwiki", "xwiki) echo \"shale-xwiki-env xwiki xwiki -\" ;;")]
    {
        assert!(script.contains(line), "{stack}: {line}");
    }
    for (stack, forward) in [("paperless", "UI_ENV_FORWARD=18100=paperless:8000"), ("zammad", "UI_ENV_FORWARD=18095=zammad:8080"), ("xwiki", "UI_ENV_FORWARD=18190=xwiki:8080")] {
        let out = dry(&dir, &shale, &["run", "--stacks", stack, "--", "x"]);
        assert!(out.status.success(), "{stack}: {}", stderr(&out));
        let l = lines(&out);
        assert!(env_of(&l).iter().any(|e| e == forward), "{stack}: {forward} in {l:?}");
        assert!(!l.iter().any(|x| x.contains("/certs/")), "{stack}: plain http, no certificate to mount: {l:?}");
    }
    // the three stacks together: one list of forwards, and the others add none
    let all = dry(&dir, &shale, &["run", "--stacks", "mail paperless xwiki", "--", "x"]);
    assert!(env_of(&lines(&all)).iter().any(|e| e == "UI_ENV_FORWARD=18080=oauth:18080 18100=paperless:8000 18190=xwiki:8080"), "{:?}", lines(&all));
}

// spec: DEV-085, DEV-177
#[test]
fn dev_177_the_matrix_stack_brings_its_ca_its_pretend_browser_and_its_bundle_into_the_fence() {
    let dir = TestDir::new("ui-env-matrix");
    let shale = fake_binary(&dir);
    let out = dry(&dir, &shale, &["run", "--stacks", "matrix", "--", "x"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let l = lines(&out);
    let mounts: Vec<&String> = l.windows(2).filter(|w| w[0] == "-v").map(|w| &w[1]).collect();
    for (file, place) in [("certs/ca.crt", "/certs/matrix/ca.crt"), ("pretend-browser.sh", "/usr/local/bin/xdg-open"), ("certs/ca-bundle.crt", "/etc/ssl/certs/ca-certificates.crt")] {
        let wanted = format!("{}/tests/matrix-env/{file}:{place}:ro", root().display());
        assert!(mounts.iter().any(|m| **m == wanted), "{wanted} in {mounts:?}");
    }
    assert!(!env_of(&l).iter().any(|e| e.starts_with("UI_ENV_FORWARD")), "the stack has TLS and its own name: no forward");
    // what the table says is what the stack's own files say
    let compose = std::fs::read_to_string(root().join("tests/matrix-env/compose.yaml")).unwrap();
    let script = std::fs::read_to_string(root().join("tests/matrix-env/matrix-env.sh")).unwrap();
    assert!(compose.contains("\n  synapse:\n") && script.contains("SHALE_MATRIX_ENV_PROJECT:-shale-matrix-env}") && script.contains("HOST=matrix.shale.test\n"), "project, service and host name");
    assert!(std::fs::read_to_string(ui_env_sh()).unwrap().contains("matrix) echo \"shale-matrix-env synapse matrix.shale.test tests/matrix-env/certs/ca.crt\" ;;"));
    // another stack gets none of it
    let other = dry(&dir, &shale, &["run", "--stacks", "caldav", "--", "x"]);
    assert!(!lines(&other).iter().any(|x| x.contains("xdg-open") || x.contains("ca-certificates")), "{:?}", lines(&other));
}

// spec: DEV-085, DEV-179, DEV-181
#[test]
fn dev_179_the_feeds_stack_has_its_names_and_its_ca_in_the_fence() {
    let dir = TestDir::new("ui-env-feeds");
    let shale = fake_binary(&dir);
    let out = dry(&dir, &shale, &["run", "--stacks", "feeds", "--", "x"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let l = lines(&out);
    let ca = format!("{}/tests/feeds-env/data/certs/ca.crt:/certs/feeds/ca.crt:ro", root().display());
    assert!(l.windows(2).any(|w| w[0] == "-v" && w[1] == ca), "{ca} in {l:?}");
    assert!(!env_of(&l).iter().any(|e| e.starts_with("UI_ENV_FORWARD")), "the stack has TLS and its own names: no forward");
    let script = std::fs::read_to_string(ui_env_sh()).unwrap();
    let row = script.lines().find_map(|r| r.trim().strip_prefix("feeds) echo \"")).expect("a row of stack_info");
    let words: Vec<&str> = row.split('"').next().unwrap().split_whitespace().collect();
    let names = &words[2..words.len() - 1];
    assert_eq!(names, ["social.shale.test", "bsky.shale.test", "plc.directory", "video.bsky.app"]);
    // what the table says is what the stack's own files say
    let stack = |f: &str| std::fs::read_to_string(root().join("tests/feeds-env").join(f)).unwrap();
    assert!(stack("feeds-env.sh").contains(&format!("SHALE_FEEDS_ENV_PROJECT:-{}}}", words[0])) && stack("compose.yaml").contains(&format!("\n  {}:\n", words[1])), "project and service");
    for name in names {
        assert!(stack("setup-certs.sh").contains(&format!("DNS:{name},")), "the certificate has no {name}");
    }
}

// spec: DEV-222, DEV-086
#[test]
fn dev_222_the_image_has_ffmpeg_and_the_seeding_script_and_a_change_of_either_builds_it_again() {
    let text = std::fs::read_to_string(root().join("tests/ui-env/Containerfile")).unwrap();
    let packages: Vec<&str> = text.lines().filter(|l| l.starts_with("        ")).flat_map(|l| l.trim().trim_end_matches('\\').split_whitespace()).collect();
    assert!(packages.contains(&"ffmpeg"), "the program encodes its videos with the system's ffmpeg: {packages:?}");
    assert!(text.lines().any(|l| l == "COPY seed-secrets /usr/local/bin/seed-secrets"), "the seeding script is in the image");
    assert!(text.contains("chmod 0755 /usr/local/bin/secret-tool /usr/local/bin/seed-secrets"));
    let script = std::fs::read_to_string(ui_env_sh()).unwrap();
    assert!(script.contains("\"$here/secret-tool\" \"$here/seed-secrets\""), "every file the Containerfile copies is part of the tag");
    for copied in text.lines().filter_map(|l| l.strip_prefix("COPY ")).filter_map(|l| l.split_whitespace().next()) {
        assert!(script.contains(&format!("\"$here/{copied}\"")), "{copied} is copied into the image but is not part of image_tag");
    }
    assert_ne!(std::fs::metadata(root().join("tests/ui-env/seed-secrets")).unwrap().permissions().mode() & 0o111, 0, "executable");
}

// spec: DEV-222
#[test]
#[ignore = "needs podman: a seeded secret is found by the pretend secret-tool of the image"]
fn ui_env_dev_222_a_seeded_secret_is_found_by_the_pretend_secret_tool_in_the_container() {
    let dir = TestDir::new("ui-env-seeded");
    let file = dir.join("secrets.txt");
    std::fs::write(&file, "shale-paperless|http://localhost:18100|admin|a-seeded-test-value\n").unwrap();
    let _ = ui_env(&["down"]);
    let run = ui_env(&["run", "--no-display", "--secrets", file.to_str().unwrap(), "--", "secret-tool", "lookup", "--", "application", "shale-paperless", "server", "http://localhost:18100", "user", "admin"]);
    let _ = ui_env(&["down"]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "a-seeded-test-value");
    let ffmpeg = ui_env(&["run", "--no-display", "--", "ffmpeg", "-version"]);
    let _ = ui_env(&["down"]);
    assert!(ffmpeg.status.success() && String::from_utf8_lossy(&ffmpeg.stdout).starts_with("ffmpeg version"), "{}", stderr(&ffmpeg));
}

// spec: DATA-029, DATA-030
#[test]
fn data_029_the_scenario_of_the_lost_x_server_is_a_script_that_parses_and_kills_the_server_it_started() {
    let path = root().join("tests/ui-env/session-end-x11.sh");
    let out = Command::new("bash").arg("-n").arg(&path).output().expect("bash runs");
    assert!(out.status.success(), "{}", stderr(&out));
    let text = std::fs::read_to_string(&path).unwrap();
    for part in ["Xvfb :77", "kill -9 \"$X\"", "--dev=content", "recovery", "_Smoke.md"] {
        assert!(text.contains(part), "the scenario names {part}");
    }
}

// spec: DATA-029, DATA-030
#[test]
#[ignore = "needs podman, the image of the fence and a built shale: the X server ends under a running Shale and the typed text is kept"]
fn ui_env_data_029_the_text_typed_when_the_x_server_ends_is_on_disk_afterwards() {
    let out = Command::new("bash").arg(root().join("tests/ui-env/session-end-x11.sh")).output().expect("bash runs");
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), stderr(&out));
}

// spec: CRASH-007
#[test]
fn crash_007_the_scenario_of_start_again_is_a_script_that_parses_holds_the_lock_from_outside_and_waits_for_the_line_of_the_program() {
    let path = root().join("tests/ui-env/start-again-x11.sh");
    let out = Command::new("bash").arg("-n").arg(&path).output().expect("bash runs");
    assert!(out.status.success(), "{}", stderr(&out));
    let text = std::fs::read_to_string(&path).unwrap();
    for part in ["Xvfb :77", "flock -F \"$LOCK\"", "--restarted --after-crash unknown", "SHALE_SCRIPT_INSTANCE=1", "--screenshot /out/after.png", "kill \"$HOLD\"", "can't be recreated"] {
        assert!(text.contains(part), "the scenario names {part}");
    }
    // the line it waits for is the one that the program says when the window of the wait opens
    let line = "shale: waiting for the old Shale to end";
    assert!(text.contains(line), "the scenario waits for the line");
    assert!(std::fs::read_to_string(root().join("src/instance/start.rs")).unwrap().contains(line), "and the program prints it");
}

// spec: CRASH-007
#[test]
#[ignore = "needs podman, the image of the fence and a built shale: a start that waited for the old Shale's lock opens its own window when the lock is let go"]
fn ui_env_crash_007_a_start_again_that_waited_for_the_lock_goes_on_in_its_own_window() {
    let out = Command::new("bash").arg(root().join("tests/ui-env/start-again-x11.sh")).output().expect("bash runs");
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), stderr(&out));
}

/// What `scenario_shale` of `tests/ui-env/scenario-shale.sh` makes of a checkout `root` (empty, no `target/`) and the given `SHALE` and `CARGO_TARGET_DIR`.
fn scenario_shale(root: &Path, shale: Option<&Path>, target_dir: Option<&Path>) -> Output {
    let mut c = Command::new("bash");
    c.arg("-c").arg(format!(". '{}'; root='{}'; scenario_shale; echo \"${{shale_args[*]}}\"", root_helper().display(), root.display()));
    c.env_remove("SHALE").env_remove("CARGO_TARGET_DIR");
    if let Some(s) = shale {
        c.env("SHALE", s);
    }
    if let Some(t) = target_dir {
        c.env("CARGO_TARGET_DIR", t);
    }
    c.output().expect("bash runs")
}

fn root_helper() -> PathBuf {
    root().join("tests/ui-env/scenario-shale.sh")
}

// spec: DEV-086, CRASH-007, DATA-029
#[test]
fn dev_086_a_scenario_that_starts_shale_never_gets_the_stand_in_of_a_run_without_a_program() {
    let dir = TestDir::new("ui-env-scenario-shale");
    let checkout = dir.join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    // no program anywhere: an error, not `--shale <ui-env.sh>` (that stand-in answered the scenario with the usage and made it wait 10 minutes, #1182)
    let none = scenario_shale(&checkout, None, None);
    assert!(!none.status.success(), "no program is an error");
    assert!(stderr(&none).contains("no shale binary"), "{}", stderr(&none));
    // the target folder of cargo is searched, release before debug
    let target = dir.join("target");
    std::fs::create_dir_all(target.join("debug")).unwrap();
    std::fs::create_dir_all(target.join("release")).unwrap();
    let debug = fake_binary(&target.join("debug"));
    let found = scenario_shale(&checkout, None, Some(&target));
    assert_eq!(String::from_utf8_lossy(&found.stdout).trim(), format!("--shale {}", debug.display()), "{}", stderr(&found));
    let release = fake_binary(&target.join("release"));
    let found = scenario_shale(&checkout, None, Some(&target));
    assert_eq!(String::from_utf8_lossy(&found.stdout).trim(), format!("--shale {}", release.display()));
    // $SHALE wins over the folders
    let own = dir.join("own");
    std::fs::create_dir_all(&own).unwrap();
    let own = fake_binary(&own);
    let found = scenario_shale(&checkout, Some(&own), Some(&target));
    assert_eq!(String::from_utf8_lossy(&found.stdout).trim(), format!("--shale {}", own.display()));
    // a SHALE that is no program is an error too
    let bad = scenario_shale(&checkout, Some(&dir.join("missing")), None);
    assert!(!bad.status.success());
}

// spec: CRASH-007, DATA-029
#[test]
fn dev_086_the_fence_scenarios_look_for_the_program_and_end_when_shale_ends_before_their_condition() {
    for (name, early) in [("start-again-x11.sh", "FAIL: Shale ended before it said that it waits"), ("session-end-x11.sh", "FAIL: Shale ended before the text was typed")] {
        let text = std::fs::read_to_string(root().join("tests/ui-env").join(name)).unwrap();
        assert!(text.contains("scenario_shale \"$@\""), "{name} finds the program itself");
        assert!(text.contains(early), "{name} stops when Shale has ended");
    }
}
