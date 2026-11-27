//! The console launcher of Windows, `shale.com` (CLI-009): it cannot run here, so the files that make
//! it are checked (the program, its place in the manifest and in the Windows download).

use std::fs;

fn read(path: &str) -> String {
    fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/").to_owned() + path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// spec: CLI-009
#[test]
fn cli_009_the_launcher_is_a_console_program_that_waits_for_shale_exe_and_passes_its_exit_code_on() {
    let source = read("launcher/shale-com.rs");
    assert!(!source.contains("windows_subsystem"), "a console program, so cmd waits for it");
    for part in ["with_file_name(\"shale.exe\")", ".args(std::env::args_os().skip(1))", "child.wait()", "status.code()", "std::process::exit(code)"] {
        assert!(source.contains(part), "the launcher: {part}");
    }
    assert!(source.contains("JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE") && source.contains("AssignProcessToJobObject"), "the child is held in a Job object that is killed with the launcher");
    assert!(source.contains("SetConsoleCtrlHandler(None, 1)"), "Ctrl-C is left to the child");
}

// spec: CLI-009
#[test]
fn cli_009_the_launcher_is_built_with_the_program_and_shipped_as_shale_com_in_the_windows_download() {
    let manifest = read("Cargo.toml");
    assert!(manifest.contains("[[bin]]\nname = \"shale-com\"\npath = \"launcher/shale-com.rs\""), "a binary of its own, outside src/ (BUILD-043 scans src/)");
    assert!(manifest.contains("default-run = \"shale\""), "`cargo run` still runs the app");
    assert!(manifest.contains("\"Win32_System_JobObjects\""));
    let build = read(".github/workflows/build.yml");
    assert!(build.contains("cp target/dist/shale-com.exe dist/shale/shale.com"), "the Windows download has shale.com next to shale.exe");
    assert_eq!(build.matches("shale-com.exe").count(), 1, "only the Windows package has it");
}
