//! TEMPORARY experiments for the Windows GnuPG failures (SEC-B14). Removed before the fix is committed.
use super::winprobe::{kill_all, read_log, variant, Kind};
use super::*;
use crate::program::Why;
use crate::sandbox::policies::{self, GnupgDirs};

fn quick(program: &str, args: &[&str], env: &[(&str, String)], remove: &[&str], kind: &Kind) -> String {
    let mut cmd = match kind {
        Kind::Unconfined => crate::program::unconfined(program, Why::TestOnly),
        Kind::Policy(p) => crate::program::confined(program, p),
    };
    cmd.args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    for k in remove {
        cmd.env_remove(k);
    }
    match cmd.stdin(Stdio::null()).output() {
        Ok(o) => match o.status.code() {
            Some(c) => format!("0x{:08X}{}", c as u32, if o.stdout.is_empty() { " (no output)" } else { "" }),
            None => "no code".into(),
        },
        Err(e) => format!("spawn: {e}"),
    }
}

fn histogram(label: &str, runs: usize, threads: usize, kind: &Kind, remove: &[&str], env: &[(&str, String)]) -> String {
    let results = std::sync::Mutex::new(std::collections::BTreeMap::<String, usize>::new());
    let start = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                for _ in 0..runs / threads {
                    let r = quick("gpg", &["--version"], env, remove, kind);
                    *results.lock().unwrap().entry(r).or_default() += 1;
                }
            });
        }
    });
    format!("  [loop {label}] {runs} runs on {threads} thread(s) in {:?}: {:?}\n", start.elapsed(), results.into_inner().unwrap())
}

#[test]
fn winprobe_start_failures_of_gpg_at_the_low_integrity_level() {
    let home = test_dir::TestDir::new("winprobe-loop-home");
    let temp = test_dir::TestDir::new("winprobe-loop-temp");
    let dirs = GnupgDirs { home: home.to_path_buf(), socket: home.to_path_buf(), install: vec![] };
    let low = Kind::Policy(policies::gnupg_verify(Path::new("gpg"), &dirs, &[], &temp));
    let env = [("GNUPGHOME", home_text(&home).to_string_lossy().into_owned())];
    let mut out = String::from("\n===== DIAG loops\n");
    out.push_str(&histogram("low, sequential", 120, 1, &low, &[], &env));
    out.push_str(&histogram("low, 8 threads", 160, 8, &low, &[], &env));
    out.push_str(&histogram("low, no PATH", 120, 1, &low, &["PATH"], &env));
    out.push_str(&histogram("unconfined, sequential", 120, 1, &Kind::Unconfined, &[], &env));
    out.push_str(&histogram("unconfined, 8 threads", 160, 8, &Kind::Unconfined, &[], &env));
    eprintln!("{out}===== END DIAG");
}

fn tree(dir: &Path, depth: usize) -> String {
    let mut s = String::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            s.push_str(&format!("      {}{}\n", "  ".repeat(depth), e.file_name().to_string_lossy()));
            if depth < 3 && e.file_type().is_ok_and(|t| t.is_dir()) {
                s.push_str(&tree(&e.path(), depth + 1));
            }
        }
    }
    s
}

/// A throw-away home like the one of a mail read, with the agent logging into it.
fn like_offline(tag: &str) -> (test_dir::TestDir, test_dir::TestDir) {
    let home = test_dir::TestDir::new(tag);
    let temp = test_dir::TestDir::new(&format!("{tag}-t"));
    let h = home_text(&home).to_string_lossy().into_owned();
    std::fs::write(home.join("gpg-agent.conf"), format!("no-allow-mark-trusted\npinentry-program {h}/no-pinentry\nverbose\nlog-file {h}/gpg-agent.log\n")).unwrap();
    std::fs::write(home.join("dirmngr.conf"), "disable-http\ndisable-ldap\n").unwrap();
    (home, temp)
}

fn gnupg_of(home: &Path) -> Gnupg {
    Gnupg { home: Some(home.to_path_buf()), ..Gnupg::system() }
}

fn dirs_of(home: &Path) -> GnupgDirs {
    GnupgDirs { home: home.to_path_buf(), socket: home.to_path_buf(), install: vec![] }
}

#[test]
fn winprobe_where_the_agent_of_a_throw_away_home_puts_its_socket() {
    let localappdata = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let gnupg_in_lad = PathBuf::from(&localappdata).join("gnupg");
    let mut out = String::from("\n===== DIAG agent experiments\n");
    let args = vec!["/bye".to_string()];
    let list = vec!["--list-dirs".to_string(), "socketdir".to_string()];

    // E0: as the product does it now: the agent is started by the run itself, at the low integrity level
    {
        let (home, temp) = like_offline("winprobe-e0");
        let dirs = dirs_of(&home);
        let policy = policies::gnupg_verify(Path::new("gpg-connect-agent"), &dirs, &[], &temp);
        let env = [("GNUPGHOME", home_text(&home).to_string_lossy().into_owned())];
        out.push_str(&format!("{}\n", variant("E0 low gpg-connect-agent /bye, agent started by the run", "gpg-connect-agent", &args, &env, &[], &Kind::Policy(policy), b"")));
        out.push_str(&format!("{}\n", variant("E0 low gpgconf --list-dirs socketdir", "gpgconf", &list, &env, &[], &Kind::Policy(policies::gnupg_verify(Path::new("gpgconf"), &dirs, &[], &temp)), b"")));
        out.push_str(&format!("{}\n", variant("E0 unconfined gpgconf --list-dirs socketdir", "gpgconf", &list, &env, &[], &Kind::Unconfined, b"")));
        out.push_str(&format!("  agent log:\n{}\n  home:\n{}  localappdata\\gnupg:\n{}", read_log(&home.join("gpg-agent.log")), tree(&home, 0), tree(&gnupg_in_lad, 0)));
        kill_all(&gnupg_of(&home), &home);
    }
    // E1: the same with LOCALAPPDATA naming the labelled run folder: does GnuPG take its socket folder from the variable?
    {
        let (home, temp) = like_offline("winprobe-e1");
        let dirs = dirs_of(&home);
        let policy = policies::gnupg_verify(Path::new("gpg-connect-agent"), &dirs, &[], &temp);
        let env = [("GNUPGHOME", home_text(&home).to_string_lossy().into_owned()), ("LOCALAPPDATA", temp.to_string_lossy().into_owned())];
        out.push_str(&format!("{}\n", variant("E1a unconfined gpgconf --list-dirs socketdir with LOCALAPPDATA=run folder", "gpgconf", &list, &env, &[], &Kind::Unconfined, b"")));
        out.push_str(&format!("{}\n", variant("E1b low gpg-connect-agent /bye with LOCALAPPDATA=run folder", "gpg-connect-agent", &args, &env, &[], &Kind::Policy(policy), b"")));
        out.push_str(&format!("  agent log:\n{}\n  home:\n{}  run folder:\n{}", read_log(&home.join("gpg-agent.log")), tree(&home, 0), tree(&temp, 0)));
        kill_all(&gnupg_of(&home), &home);
    }
    // E2: the socket folder that GnuPG names for an unconfined run is made by Shale and given the low label, then the agent is started at low
    {
        let (home, temp) = like_offline("winprobe-e2");
        let env = [("GNUPGHOME", home_text(&home).to_string_lossy().into_owned())];
        let listed = variant("E2a unconfined gpgconf --list-dirs socketdir", "gpgconf", &list, &env, &[], &Kind::Unconfined, b"");
        out.push_str(&format!("{listed}\n"));
        let sock = listed.lines().find_map(|l| l.trim().strip_prefix("stdout=\"socketdir:")).map(|r| r.split("\\n").next().unwrap_or("").trim_end_matches('"').replace("\\\\", "\\").replace("%3a", ":").replace("%3A", ":"));
        out.push_str(&format!("  parsed socket folder: {sock:?}\n"));
        if let Some(sock) = sock.filter(|s| !s.is_empty()) {
            let made = std::fs::create_dir_all(&sock);
            let label = std::process::Command::new("icacls").arg(&sock).args(["/setintegritylevel", "(OI)(CI)L"]).output().map(|o| format!("{} {}", String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim()));
            out.push_str(&format!("  made={made:?} label={label:?}\n"));
            let policy = policies::gnupg_verify(Path::new("gpg-connect-agent"), &dirs_of(&home), &[], &temp);
            out.push_str(&format!("{}\n", variant("E2b low gpg-connect-agent /bye with the labelled socket folder", "gpg-connect-agent", &args, &env, &[], &Kind::Policy(policy), b"")));
            out.push_str(&format!("  agent log:\n{}\n  socket folder:\n{}", read_log(&home.join("gpg-agent.log")), tree(Path::new(&sock), 0)));
            kill_all(&gnupg_of(&home), &home);
            let _ = std::fs::remove_dir_all(&sock);
        }
    }
    eprintln!("{out}===== END DIAG");
}
