//! Test help (DEV-061): a payload of hostile nested JSON and a child process that parses it on a small stack, so that a stack overflow is a failed
//! assertion and not the end of the whole test run.

/// Text for the nested `$serde_json::private::RawValue` payload of RUSTSEC-2026-0650 (DEV-061): every layer wraps the previous one in 120 brackets
/// and escapes it, so the text grows with the depth. 150 layers (about 1 MB) overflowed a 1 MiB stack with serde_json 1.0.154.
pub(crate) fn raw_value_nesting(layers: usize) -> String {
    let mut nested = "1".to_string();
    for _ in 0..layers {
        let text = format!("{}{nested}{}", "[".repeat(120), "]".repeat(120)).replace('\\', "\\u005c").replace('"', "\\u0022");
        nested = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
    }
    nested
}

/// Runs `parse` on the hostile payload of [`raw_value_nesting`] in a child process that runs this one test again (`test` is its path below the
/// crate, as `--exact` takes it), on a thread with a stack of 1 MiB. In the child (the variable is set) it only runs `parse`.
pub(crate) fn hostile_json_in_child(test: &str, parse: impl FnOnce(String) + Send + 'static) {
    const CHILD: &str = "SHALE_HOSTILE_JSON_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let payload = raw_value_nesting(150);
        std::thread::Builder::new().stack_size(1024 * 1024).spawn(move || parse(payload)).unwrap().join().expect("the parser must not panic on hostile input");
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", test, "--nocapture", "--test-threads=1"]).env(CHILD, "1").output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "the hostile JSON crashed the child ({}): {}", out.status, stderr.lines().last().unwrap_or(""));
    assert!(stdout.contains("1 passed") || stdout.contains("1 test"), "the child did not run the test {test}: {stdout}");
}
