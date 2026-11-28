//! The command line of the benchmark harness (BUILD-038): five modes of their own, chosen by the
//! first argument, so they never mix with the options of the window (BUILD-019 style: an unknown
//! option or a missing value is an error, exit code 2).

use super::scenarios::Profile;
use std::path::PathBuf;

pub const USAGE: &str = "usage: shale --bench <out.json> [--profile quick|full|worst] [--filter <substring>] [--iters N] [--min-ms MS]\n       shale --bench-list\n       shale --bench-merge <out.json> <run.json>...\n       shale --bench-compare <x.json> <y.json> [--threshold PCT] [--bytes-threshold PCT] [--allocs-threshold PCT] [--changed ID[,ID]] [--out DIR]\n       shale --bench-report <perf dir> <out.html>\n       shale --math-report <vault>";

/// What the benchmark options asked for.
#[derive(Debug, PartialEq)]
pub enum Command {
    /// `--bench <out.json> [--profile p] [--filter s] [--iters N]`: run the scenarios of the profile (default `full`) whose ID contains `filter` (`=id`: the ID is `id`)
    Run { out: PathBuf, filter: Option<String>, iters: Option<usize>, min_ms: Option<u64>, profile: Profile },
    /// `--bench-list`: print the profile and ID of every scenario
    List,
    /// `--bench-compare x.json y.json`: X is the older run, Y the newer one
    Compare { x: PathBuf, y: PathBuf, time_pct: f64, bytes_pct: f64, allocs_pct: f64, changed: Vec<String>, out_dir: PathBuf },
    /// `--bench-merge out.json run.json...`: several runs of one commit as one result (BUILD-036)
    Merge { out: PathBuf, runs: Vec<PathBuf> },
    /// `--bench-report <perf dir> <out.html>`: the static page of `docs/perf`
    Report { dir: PathBuf, out: PathBuf },
    /// `--math-report <vault>`: the TeX commands of the formulas of a vault that the math does not draw, most used first (#779, DEV-057)
    MathReport { vault: PathBuf },
}

/// A regression of the median time above this many percent fails a comparison (BUILD-030).
pub const DEFAULT_TIME_PCT: f64 = 10.0;
/// A regression of the peak bytes above this many percent fails a comparison (BUILD-030).
pub const DEFAULT_BYTES_PCT: f64 = 15.0;
/// A regression of the allocation count above this many percent fails a comparison (BUILD-036).
pub const DEFAULT_ALLOCS_PCT: f64 = 10.0;

/// `None` when the arguments are not a benchmark mode (the window's own parser reads them), else
/// the command or the message for stderr.
pub fn parse(args: &[String]) -> Option<Result<Command, String>> {
    let first = args.first()?.as_str();
    if !matches!(first, "--bench" | "--bench-list" | "--bench-compare" | "--bench-merge" | "--bench-report" | "--math-report") {
        return None;
    }
    Some(read(first, &args[1..]))
}

fn pct(opt: &str, v: &str) -> Result<f64, String> {
    v.parse::<f64>().ok().filter(|p| p.is_finite() && *p >= 0.0).ok_or_else(|| format!("{opt} needs a percentage like 10, not {v}"))
}

fn read(mode: &str, rest: &[String]) -> Result<Command, String> {
    let mut it = rest.iter();
    let mut positional: Vec<&str> = vec![];
    let (mut filter, mut iters, mut out_dir, mut profile, mut min_ms) = (None, None, None, Profile::Full, None);
    let (mut time_pct, mut bytes_pct, mut allocs_pct) = (DEFAULT_TIME_PCT, DEFAULT_BYTES_PCT, DEFAULT_ALLOCS_PCT);
    let mut changed: Vec<String> = vec![];
    while let Some(a) = it.next() {
        let mut value = || it.next().map(String::as_str).ok_or_else(|| format!("{a} needs a value"));
        match (mode, a.as_str()) {
            ("--bench", "--filter") => filter = Some(value()?.to_string()),
            ("--bench", "--profile") => {
                let v = value()?;
                profile = Profile::parse(v).ok_or_else(|| format!("--profile needs quick, full or worst, not {v}"))?;
            }
            ("--bench", "--min-ms") => {
                let v = value()?;
                min_ms = Some(v.parse::<u64>().map_err(|_| format!("--min-ms needs a number of milliseconds, not {v}"))?);
            }
            ("--bench", "--iters") => {
                let v = value()?;
                iters = Some(v.parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(|| format!("--iters needs a number of at least 1, not {v}"))?);
            }
            ("--bench-compare", "--threshold") => time_pct = pct("--threshold", value()?)?,
            ("--bench-compare", "--bytes-threshold") => bytes_pct = pct("--bytes-threshold", value()?)?,
            ("--bench-compare", "--allocs-threshold") => allocs_pct = pct("--allocs-threshold", value()?)?,
            ("--bench-compare", "--changed") => changed.extend(value()?.split(',').filter(|c| !c.is_empty()).map(str::to_string)),
            ("--bench-compare", "--out") => out_dir = Some(PathBuf::from(value()?)),
            (_, o) if o.starts_with('-') => return Err(format!("unknown option {o} for {mode}")),
            (_, word) => positional.push(word),
        }
    }
    let need = |n: usize, what: &str| if positional.len() == n { Ok(()) } else { Err(format!("{mode} needs {what}")) };
    match mode {
        "--bench" => {
            need(1, "one output file (out.json)")?;
            Ok(Command::Run { out: positional[0].into(), filter, iters, min_ms, profile })
        }
        "--bench-list" => {
            need(0, "no other arguments")?;
            Ok(Command::List)
        }
        "--bench-compare" => {
            need(2, "two result files (x.json y.json)")?;
            Ok(Command::Compare { x: positional[0].into(), y: positional[1].into(), time_pct, bytes_pct, allocs_pct, changed, out_dir: out_dir.unwrap_or_else(|| PathBuf::from(".")) })
        }
        "--bench-merge" => {
            if positional.len() < 2 {
                return Err("--bench-merge needs the output file and at least one run (out.json run.json...)".into());
            }
            Ok(Command::Merge { out: positional[0].into(), runs: positional[1..].iter().map(PathBuf::from).collect() })
        }
        "--math-report" => {
            need(1, "the vault folder")?;
            Ok(Command::MathReport { vault: positional[0].into() })
        }
        _ => {
            need(2, "the perf folder and the output file (docs/perf out.html)")?;
            Ok(Command::Report { dir: positional[0].into(), out: positional[1].into() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Option<Result<Command, String>> {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    // spec: BUILD-038
    #[test]
    fn only_the_bench_options_are_taken_and_the_rest_is_left_to_the_window() {
        assert!(p(&[]).is_none());
        assert!(p(&["--vault", "/v"]).is_none());
        assert!(p(&["--screenshot", "a.png"]).is_none());
        assert!(p(&["/notes"]).is_none());
    }

    // spec: DEV-057
    #[test]
    fn math_report_takes_one_vault_folder() {
        assert_eq!(p(&["--math-report", "/v"]), Some(Ok(Command::MathReport { vault: "/v".into() })));
        assert!(matches!(p(&["--math-report"]), Some(Err(m)) if m.contains("needs the vault folder")));
        assert!(matches!(p(&["--math-report", "a", "b"]), Some(Err(_))));
        assert!(matches!(p(&["--math-report", "--x"]), Some(Err(m)) if m.contains("unknown option")));
    }

    // spec: BUILD-038
    #[test]
    fn bench_takes_an_output_file_a_filter_and_a_count() {
        assert_eq!(p(&["--bench", "o.json"]), Some(Ok(Command::Run { out: "o.json".into(), filter: None, iters: None, min_ms: None, profile: Profile::Full })));
        assert_eq!(
            p(&["--bench", "o.json", "--filter", "ui.", "--iters", "7", "--min-ms", "500", "--profile", "worst"]),
            Some(Ok(Command::Run { out: "o.json".into(), filter: Some("ui.".into()), iters: Some(7), min_ms: Some(500), profile: Profile::Worst }))
        );
        assert_eq!(p(&["--bench", "--iters", "3", "o.json"]), Some(Ok(Command::Run { out: "o.json".into(), filter: None, iters: Some(3), min_ms: None, profile: Profile::Full })), "the order does not matter");
    }

    // spec: BUILD-038
    #[test]
    fn a_bad_bench_command_line_is_an_error_not_a_guess() {
        let bad = |a: &[&str]| p(a).unwrap().unwrap_err();
        assert_eq!(bad(&["--bench"]), "--bench needs one output file (out.json)");
        assert_eq!(bad(&["--bench", "a", "b"]), "--bench needs one output file (out.json)");
        assert_eq!(bad(&["--bench", "o", "--iters"]), "--iters needs a value");
        assert!(bad(&["--bench", "o", "--iters", "0"]).contains("at least 1"));
        assert!(bad(&["--bench", "o", "--iters", "x"]).contains("not x"));
        assert_eq!(bad(&["--bench", "o", "--filtre", "a"]), "unknown option --filtre for --bench");
        assert_eq!(bad(&["--bench", "o", "--threshold", "5"]), "unknown option --threshold for --bench", "an option of another mode");
        assert_eq!(bad(&["--bench", "o", "--profile", "slow"]), "--profile needs quick, full or worst, not slow");
        assert_eq!(bad(&["--bench", "o", "--min-ms", "x"]), "--min-ms needs a number of milliseconds, not x");
        assert_eq!(bad(&["--bench-list", "x"]), "--bench-list needs no other arguments");
    }

    // spec: BUILD-030
    #[test]
    fn compare_takes_two_files_thresholds_and_an_output_folder() {
        assert_eq!(p(&["--bench-compare", "x.json", "y.json"]), Some(Ok(Command::Compare { x: "x.json".into(), y: "y.json".into(), time_pct: 10.0, bytes_pct: 15.0, allocs_pct: 10.0, changed: vec![], out_dir: ".".into() })));
        assert_eq!(
            p(&["--bench-compare", "x.json", "y.json", "--threshold", "5", "--bytes-threshold", "20.5", "--allocs-threshold", "3", "--changed", "a.b,c.d", "--changed", "e", "--out", "d"]),
            Some(Ok(Command::Compare { x: "x.json".into(), y: "y.json".into(), time_pct: 5.0, bytes_pct: 20.5, allocs_pct: 3.0, changed: vec!["a.b".into(), "c.d".into(), "e".into()], out_dir: "d".into() }))
        );
        let bad = |a: &[&str]| p(a).unwrap().unwrap_err();
        assert_eq!(bad(&["--bench-compare", "x.json"]), "--bench-compare needs two result files (x.json y.json)");
        assert!(bad(&["--bench-compare", "x", "y", "--threshold", "-1"]).contains("percentage"));
        assert!(bad(&["--bench-compare", "x", "y", "--threshold", "abc"]).contains("not abc"));
    }

    // spec: BUILD-036
    #[test]
    fn merge_takes_an_output_file_and_runs() {
        assert_eq!(p(&["--bench-merge", "m.json", "a.json", "b.json"]), Some(Ok(Command::Merge { out: "m.json".into(), runs: vec!["a.json".into(), "b.json".into()] })));
        assert!(p(&["--bench-merge", "m.json"]).unwrap().unwrap_err().contains("at least one run"));
        assert!(p(&["--bench-merge", "m.json", "a.json", "--filter", "x"]).unwrap().is_err());
    }

    // spec: BUILD-032
    #[test]
    fn report_takes_the_perf_folder_and_the_page() {
        assert_eq!(p(&["--bench-report", "docs/perf", "i.html"]), Some(Ok(Command::Report { dir: "docs/perf".into(), out: "i.html".into() })));
        assert!(p(&["--bench-report", "docs/perf"]).unwrap().is_err());
    }
}
