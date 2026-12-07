//! TEMPORARY diagnostics for the Windows GnuPG failures (SEC-B14). Removed before the fix is committed.
use super::*;
use crate::program::Why;
use crate::sandbox::policies::{self, GnupgDirs};
use crate::sandbox::Policy;

#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum Kind {
    Unconfined,
    Policy(Policy),
}

fn clip(b: &[u8], n: usize) -> String {
    let s = String::from_utf8_lossy(b).replace('\r', "");
    if s.len() > n {
        let mut end = n;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...[{} more]", &s[..end], s.len() - end)
    } else {
        s
    }
}

/// Run `program args` once the way `kind` says, with `env`, and report what happened.
pub fn variant(label: &str, program: &str, args: &[String], env: &[(&str, String)], remove: &[&str], kind: &Kind, input: &[u8]) -> String {
    let mut cmd = match kind {
        Kind::Unconfined => crate::program::unconfined(program, Why::TestOnly),
        Kind::Policy(p) => crate::program::confined(program, p),
    };
    let mode = match kind {
        Kind::Unconfined => "unconfined".to_string(),
        Kind::Policy(p) => format!("{:?}", crate::sandbox::windows::mode_of(std::ffi::OsStr::new(program), p).0),
    };
    cmd.args(args);
    for (k, v) in env {
        cmd.env(k, v);
    }
    for k in remove {
        cmd.env_remove(k);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let start = Instant::now();
    let mut child = match crate::program::spawn(&mut cmd) {
        Ok(c) => c,
        Err(e) => return format!("--- [{label}] mode={mode}\n    SPAWN FAILED: {e}"),
    };
    let stdin = child.stdin.take();
    let data = input.to_vec();
    let w = std::thread::spawn(move || {
        if let Some(mut s) = stdin {
            let _ = s.write_all(&data);
        }
    });
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let (a, b) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = so.read_to_end(&mut v);
        let _ = a.0.send(v);
    });
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = se.read_to_end(&mut v);
        let _ = b.0.send(v);
    });
    let mut timed_out = false;
    let code = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.code().map_or("none".to_string(), |c| format!("{c} (0x{:08X})", c as u32)),
            Ok(None) => {}
            Err(e) => break format!("wait error {e}"),
        }
        if start.elapsed() > Duration::from_secs(40) {
            timed_out = true;
            let _ = child.kill();
            let _ = child.wait();
            break "killed after 40 s".to_string();
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = w.join();
    let out = a.1.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    let err = b.1.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    format!(
        "--- [{label}] mode={mode}\n    cmd={program} {}\n    code={code} timeout={timed_out} took={:?} stdout_len={} stderr_len={}\n    stdout={:?}\n    stderr={}",
        args.join(" "),
        start.elapsed(),
        out.len(),
        err.len(),
        clip(&out, 400),
        clip(&err, 2500).replace('\n', "\n      ")
    )
}

pub fn kill_all(g: &Gnupg, home: &Path) {
    let _ = variant("kill", &g.gpgconf, &["--kill".into(), "all".into()], &[("GNUPGHOME", home_text(home).to_string_lossy().into_owned())], &[], &Kind::Unconfined, b"");
}

pub fn listing(dir: &Path) -> String {
    let mut s = String::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let m = e.metadata().ok();
            s.push_str(&format!("      {} {} bytes\n", e.file_name().to_string_lossy(), m.map_or(0, |m| m.len())));
        }
    }
    s
}

pub fn read_log(p: &Path) -> String {
    std::fs::read(p).map(|b| clip(&b, 3000)).unwrap_or_else(|e| format!("(no {}: {e})", p.display()))
}

/// Called after a `run_reading` that gave no status line.
pub fn after(g: &Gnupg, s: CryptoStandard, call: &Call, args: &[&str], input: &[u8], run: &Run) {
    if run.code != 0 {
        eprintln!("[diag-line] {} {:?} code=0x{:08X} stderr={:?}", call.program, args.iter().take(3).collect::<Vec<_>>(), run.code as u32, clip(&run.stderr, 200));
    }
    if !(args.contains(&"--verify") && signatures(&run.status).is_empty()) {
        return;
    }
    let dirs: GnupgDirs = g.dirs();
    let home = dirs.home.clone();
    let policy = if g.offline { policies::gnupg_verify(Path::new(call.program), &dirs, call.files, call.temp) } else { policies::gnupg_own(Path::new(call.program), &dirs, call.files, call.temp) };
    let mut report = format!(
        "\n===== DIAG: {:?} call without status lines; offline={} home={} socket={} install={:?}\n  first run: code={} stdout_len={} stderr={:?}\n  home before:\n{}",
        s,
        g.offline,
        home.display(),
        dirs.socket.display(),
        dirs.install,
        run.code,
        run.stdout.len(),
        clip(&run.stderr, 1500),
        listing(&home)
    );
    let temp = call.temp.to_string_lossy().into_owned();
    let base: Vec<String> = call.fixed.iter().map(|a| a.to_string()).chain(args.iter().map(|a| a.to_string())).collect();
    let verbose = |extra: &[&str]| -> Vec<String> { call.fixed.iter().map(|a| a.to_string()).chain(extra.iter().map(|a| a.to_string())).chain(args.iter().map(|a| a.to_string())).collect() };
    let genv = [("GNUPGHOME", home_text(&home).to_string_lossy().into_owned())];
    let with_temp = [("GNUPGHOME", genv[0].1.clone()), ("TEMP", temp.clone()), ("TMP", temp.clone()), ("TMPDIR", temp.clone())];
    kill_all(g, &home);
    report.push_str(&format!("{}\n", variant("1 unconfined, same args", call.program, &base, &genv, &[], &Kind::Unconfined, input)));
    kill_all(g, &home);
    report.push_str(&format!("{}\n", variant("2 as the product does, plus TEMP/TMP=run folder", call.program, &base, &with_temp, &[], &Kind::Policy(policy.clone()), input)));
    kill_all(g, &home);
    // logs of the agent and dirmngr of this home
    for (f, extra) in [("gpg-agent.conf", "\nverbose\nlog-file LOG\n"), ("dirmngr.conf", "\nverbose\nlog-file LOG\n")] {
        let p = home.join(f);
        let log = home_text(&home.join(f.replace(".conf", ".log"))).to_string_lossy().into_owned();
        let mut t = std::fs::read_to_string(&p).unwrap_or_default();
        t.push_str(&extra.replace("LOG", &log));
        let _ = std::fs::write(&p, t);
    }
    report.push_str(&format!("{}\n", variant("3 verbose + debug, TEMP/TMP set", call.program, &verbose(&["--verbose", "--debug-level", "basic"]), &with_temp, &[], &Kind::Policy(policy.clone()), input)));
    report.push_str(&format!("  gpg-agent.log:\n{}\n  dirmngr.log:\n{}\n  home after:\n{}", read_log(&home.join("gpg-agent.log")), read_log(&home.join("dirmngr.log")), listing(&home)));
    kill_all(g, &home);
    g.launch_daemons(s, &dirs);
    report.push_str(&format!("{}\n", variant("4 daemons launched unconfined first, then as the product does", call.program, &verbose(&["--verbose"]), &with_temp, &[], &Kind::Policy(policy), input)));
    kill_all(g, &home);
    eprintln!("{report}\n===== END DIAG");
}

pub fn version_report(g: &Gnupg, s: CryptoStandard) {
    let prog = g.program(s).to_string();
    let mut out = format!("\n===== DIAG version {prog}\n");
    let q = policies::gnupg_query(Path::new(&prog));
    let mut low = q.clone();
    low.unix_sockets = vec![std::env::temp_dir()];
    let home = g.home.as_ref().map(|h| home_text(h).to_string_lossy().into_owned());
    let env: Vec<(&str, String)> = home.iter().map(|h| ("GNUPGHOME", h.clone())).collect();
    let a = vec!["--version".to_string()];
    out.push_str(&format!("{}\n", variant("q1 query policy as is", &prog, &a, &env, &[], &Kind::Policy(q.clone()), b"")));
    out.push_str(&format!("{}\n", variant("q2 query policy as is, no GNUPGHOME", &prog, &a, &[], &["GNUPGHOME"], &Kind::Policy(q.clone()), b"")));
    out.push_str(&format!("{}\n", variant("q3 forced low integrity", &prog, &a, &env, &[], &Kind::Policy(low), b"")));
    out.push_str(&format!("{}\n", variant("q4 unconfined", &prog, &a, &env, &[], &Kind::Unconfined, b"")));
    eprintln!("{out}===== END DIAG");
}

#[test]
fn winprobe_version_and_dirs_of_all_three_programs() {
    for s in [CryptoStandard::OpenPgp, CryptoStandard::Smime] {
        let dir = test_dir::TestDir::new("winprobe");
        let g = Gnupg { home: Some(dir.to_path_buf()), ..Gnupg::system() };
        version_report(&g, s);
    }
    let dir = test_dir::TestDir::new("winprobe-conf");
    let g = Gnupg { home: Some(dir.to_path_buf()), ..Gnupg::system() };
    let q = policies::gnupg_query(Path::new("gpgconf"));
    let env = [("GNUPGHOME", home_text(&dir).to_string_lossy().into_owned())];
    let a = vec!["--list-dirs".to_string()];
    let mut low = q.clone();
    low.unix_sockets = vec![std::env::temp_dir()];
    let mut out = String::from("\n===== DIAG gpgconf --list-dirs\n");
    out.push_str(&format!("{}\n", variant("c1 query policy", "gpgconf", &a, &env, &[], &Kind::Policy(q), b"")));
    out.push_str(&format!("{}\n", variant("c2 low", "gpgconf", &a, &env, &[], &Kind::Policy(low), b"")));
    out.push_str(&format!("{}\n", variant("c3 unconfined", "gpgconf", &a, &env, &[], &Kind::Unconfined, b"")));
    out.push_str(&format!("dirs() says: {:?}\n", g.dirs()));
    eprintln!("{out}===== END DIAG");
}
