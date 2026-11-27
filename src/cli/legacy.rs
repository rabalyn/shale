//! The old command forms (CLI-005): `shale --export-pdf <folder> <file>` and `shale export-site …`
//! are rewritten to the new commands and print one note on stderr. From [`REMOVED_IN`] on they
//! exit 2 and name the new form.

/// The first version without the old forms: they carry a note in the two releases before it.
pub const REMOVED_IN: &str = "0.11.0";

/// An old command line as the new one.
#[derive(Debug, PartialEq, Eq)]
pub struct Rewrite {
    pub args: Vec<String>,
    /// the note for stderr
    pub note: String,
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn version_parts(v: &str) -> Vec<u32> {
    v.split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

/// Whether `version` is `REMOVED_IN` or later.
fn removed(version: &str) -> bool {
    version_parts(version) >= version_parts(REMOVED_IN)
}

/// Rewrite `args` (after the program name) when they are an old form. `None`: they are not one.
/// `Err`: the old form is gone, or what is typed does not fit the new one; the message names the new form.
pub fn rewrite(args: &[String], version: &str) -> Option<Result<Rewrite, String>> {
    let rest = &args[1.min(args.len())..];
    let (old, new, rewritten): (&str, String, Result<Vec<String>, String>) = match args.first().map(String::as_str)? {
        "--export-pdf" => match rest {
            [folder, file, more @ ..] => {
                let mut a = words(&["export", "pdf"]);
                a.extend([folder.clone(), "-o".into(), file.clone()]);
                a.extend(more.iter().cloned());
                ("shale --export-pdf <folder> <file.pdf>", "shale export pdf <folder> -o <file.pdf>".into(), Ok(a))
            }
            _ => ("shale --export-pdf <folder> <file.pdf>", "shale export pdf <folder> -o <file.pdf>".into(), Err("--export-pdf needs a folder and a file".into())),
        },
        "export-site" if rest.iter().any(|a| a == "--publish") => {
            let (flags, paths): (Vec<&String>, Vec<&String>) = rest.iter().filter(|a| *a != "--publish").partition(|a| a.starts_with('-'));
            let new = "shale publish site --vault <vault folder> [--take-over]".to_string();
            let a = match paths.as_slice() {
                [vault] => Ok([words(&["publish", "site", "--vault"]), vec![(*vault).clone()], flags.into_iter().cloned().collect()].concat()),
                other => Err(format!("--publish takes one vault folder, not {} folder names", other.len())),
            };
            ("shale export-site --publish <vault folder> [--take-over]", new, a)
        }
        "export-site" => {
            let (flags, paths): (Vec<&String>, Vec<&String>) = rest.iter().partition(|a| a.starts_with('-'));
            let new = "shale export site <output folder> --vault <vault folder> [--dry-run]".to_string();
            let a = match paths.as_slice() {
                [vault, out] => Ok([words(&["export", "site"]), vec![(*out).clone(), "--vault".into(), (*vault).clone()], flags.into_iter().cloned().collect()].concat()),
                other => Err(format!("a vault folder and an output folder are needed, not {} folder names", other.len())),
            };
            ("shale export-site <vault folder> <output folder> [--dry-run]", new, a)
        }
        _ => return None,
    };
    if removed(version) {
        return Some(Err(format!("`{old}` is gone since Shale {REMOVED_IN}; use `{new}`")));
    }
    Some(match rewritten {
        Ok(args) => Ok(Rewrite { args, note: format!("`{old}` is now `{new}`; the old form works until Shale {REMOVED_IN}") }),
        Err(e) => Err(format!("{e}; the form is now `{new}`")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rw(args: &[&str], version: &str) -> Option<Result<Rewrite, String>> {
        rewrite(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), version)
    }

    fn args(r: Option<Result<Rewrite, String>>) -> Vec<String> {
        r.unwrap().unwrap().args
    }

    // spec: CLI-005
    #[test]
    fn cli_005_the_old_forms_become_the_new_commands_with_a_note() {
        assert_eq!(args(rw(&["--export-pdf", "notes", "o.pdf"], "0.9.0")), ["export", "pdf", "notes", "-o", "o.pdf"]);
        assert_eq!(args(rw(&["export-site", "v", "o"], "0.9.0")), ["export", "site", "o", "--vault", "v"]);
        assert_eq!(args(rw(&["export-site", "--dry-run", "v", "o"], "0.9.0")), ["export", "site", "o", "--vault", "v", "--dry-run"]);
        assert_eq!(args(rw(&["export-site", "--publish", "v", "--take-over"], "0.9.0")), ["publish", "site", "--vault", "v", "--take-over"]);
        assert_eq!(args(rw(&["export-site", "v", "--publish"], "0.9.0")), ["publish", "site", "--vault", "v"]);
        let note = rw(&["export-site", "v", "o"], "0.9.0").unwrap().unwrap().note;
        assert!(note.contains("shale export site <output folder> --vault <vault folder>") && note.contains("0.11.0"), "{note}");
    }

    // spec: CLI-005
    #[test]
    fn cli_005_anything_else_is_not_an_old_form() {
        assert!(rw(&[], "0.9.0").is_none());
        assert!(rw(&["notes"], "0.9.0").is_none());
        assert!(rw(&["--vault", "v", "--export-pdf", "a", "b"], "0.9.0").is_none(), "only as the first word, as before");
        assert!(rw(&["export", "site", "o"], "0.9.0").is_none());
    }

    // spec: CLI-005
    #[test]
    fn cli_005_a_wrong_count_of_folders_is_an_error_that_names_the_new_form_and_never_a_guess() {
        let e = rw(&["export-site", "only-one"], "0.9.0").unwrap().unwrap_err();
        assert!(e.contains("not 1 folder names") && e.contains("shale export site <output folder>"), "{e}");
        assert!(rw(&["export-site"], "0.9.0").unwrap().is_err());
        assert!(rw(&["export-site", "--publish", "a", "b"], "0.9.0").unwrap().unwrap_err().contains("not 2 folder names"));
        assert!(rw(&["--export-pdf", "only-a-folder"], "0.9.0").unwrap().unwrap_err().contains("needs a folder and a file"));
    }

    // spec: CLI-005
    #[test]
    fn cli_005_from_the_removal_on_the_old_forms_exit_2_and_name_the_new_one() {
        for version in ["0.11.0", "0.11.3", "1.0.0", "0.12.0-rc.1"] {
            let e = rw(&["--export-pdf", "notes", "o.pdf"], version).unwrap().unwrap_err();
            assert!(e.contains("is gone since Shale 0.11.0") && e.contains("shale export pdf <folder> -o <file.pdf>"), "{version}: {e}");
        }
        for version in ["0.8.2", "0.9.0", "0.10.9"] {
            assert!(rw(&["export-site", "v", "o"], version).unwrap().is_ok(), "{version}");
        }
    }
}
