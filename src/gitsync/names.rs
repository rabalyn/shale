//! File names another system does not allow (SYNC-202): the device whose git refuses one says which file and why, the device
//! that sends one says that another computer cannot take it. Nothing is skipped or renamed here (SYNC-200).

use std::path::{Path, PathBuf};

use crate::fsutil::avoid_device_name;
use crate::git::names::is_git_folder_name;
use crate::i18n::{tr, tr_args, tr_count};

/// The longest file name, in bytes, that the file systems of Linux take.
const NAME_MAX: usize = 255;

/// How many files a message names before it only counts the rest.
const SHOWN: usize = 3;

/// Why a name cannot be written on every system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Chars(String),
    Control,
    DotOrSpaceAtEnd,
    Reserved(String),
    TooLong,
    /// Git takes it for its own folder `.git` (`core.protectNTFS`).
    LikeGit,
}

impl Problem {
    fn words(&self) -> String {
        match self {
            Problem::Chars(chars) => tr_args("name-problem-chars", &[("chars", chars)]),
            Problem::Control => tr("name-problem-control"),
            Problem::DotOrSpaceAtEnd => tr("name-problem-dot-space"),
            Problem::Reserved(name) => tr_args("name-problem-reserved", &[("name", name)]),
            Problem::TooLong => tr("name-problem-long"),
            Problem::LikeGit => tr("name-problem-git"),
        }
    }
}

/// What is wrong with a path of the vault (`/` between its parts), each reason once; empty for a path every system takes.
pub fn problems(path: &str) -> Vec<Problem> {
    let mut out: Vec<Problem> = Vec::new();
    for part in path.split('/') {
        let mut found = Vec::new();
        let bad: Vec<String> = ['<', '>', ':', '"', '\\', '|', '?', '*'].into_iter().filter(|c| part.contains(*c)).map(String::from).collect();
        if !bad.is_empty() {
            found.push(Problem::Chars(bad.join(" ")));
        }
        if part.chars().any(char::is_control) {
            found.push(Problem::Control);
        }
        if part.ends_with('.') || part.ends_with(' ') {
            found.push(Problem::DotOrSpaceAtEnd);
        }
        if avoid_device_name(part) != part {
            found.push(Problem::Reserved(part.split('.').next().unwrap_or(part).trim_end().to_string()));
        }
        if part.len() > NAME_MAX {
            found.push(Problem::TooLong);
        }
        // (`.git` itself is the folder of the repository, not a name of a note)
        if part != ".git" && is_git_folder_name(part) {
            found.push(Problem::LikeGit);
        }
        for p in found {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// Shale's own look at an incoming file (`git::incoming`, `git::same_name`) when the system refuses the name: the file and
/// whether it is too long. Told by the number of the system's error, because its words come in the system's language:
/// too long is 36 (Linux), 63 (macOS), 206 (Windows), a name Windows does not take 123.
fn looked_at(line: &str) -> Option<(&str, bool)> {
    let (path, why) = line.split_once("could not look at “")?.1.split_once("”: ")?;
    let code: u32 = why.rsplit_once("(os error ")?.1.split_once(')')?.0.parse().ok()?;
    // Windows says 123 ("the syntax is incorrect") also for a name that is only too long
    let too_long = || path.split('/').any(|part| part.encode_utf16().count() > NAME_MAX);
    [36, 63, 123, 206].contains(&code).then(|| (path, code != 123 || too_long()))
}

/// The files that the error of a sync says could not be made **because of their names**, each once, with `true` when the
/// name is too long. A file that failed for another reason (a full disk, no permission) is not listed.
pub fn refused(error: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for line in error.lines() {
        let found = if let Some(found) = looked_at(line) {
            Some(found)
        } else if let Some((_, rest)) = line.split_once("error: invalid path '") {
            rest.rsplit_once('\'').map(|(path, _)| (path, false))
        } else {
            ["unable to create file ", "unable to create symlink ", "cannot create directory at "].iter().find_map(|start| {
                let (path, why) = line.split_once(start)?.1.rsplit_once(": ")?;
                let why = why.trim().to_ascii_lowercase();
                // Linux and macOS: "File name too long"; Git for Windows: "Filename too long"
                let long = why == "file name too long" || why == "filename too long";
                // EINVAL (Windows, FAT, NTFS) and EILSEQ (Linux, macOS)
                let refused = why == "invalid argument" || why.ends_with("illegal byte sequence") || why.starts_with("invalid or incomplete multibyte");
                // `cannot create directory at` quotes its path
                let path = path.strip_prefix('\'').and_then(|p| p.strip_suffix('\'')).unwrap_or(path);
                (long || refused).then_some((path, long))
            })
        };
        if let Some((path, long)) = found {
            if !out.iter().any(|(p, _)| p == path) {
                out.push((path.to_string(), long));
            }
        }
    }
    out
}

/// A path out of another device's repository, for a message.
fn shown(path: &str) -> String {
    path.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// The messages of the first files, each made by `one` from the file and its reasons, and the count of the rest.
fn listed(files: &[(String, Vec<String>)], one: impl Fn(&str, &str) -> String) -> String {
    let mut parts: Vec<String> = files.iter().take(SHOWN).map(|(path, why)| one(&shown(path), &why.join(", "))).collect();
    if files.len() > SHOWN {
        parts.push(tr_count("sync-name-more", files.len() - SHOWN));
    }
    parts.join(" ")
}

/// What the person is told, in their language, when git refused names; None when the error is about something else.
pub fn explain(error: &str) -> Option<String> {
    let files: Vec<(String, Vec<String>)> = refused(error)
        .into_iter()
        .map(|(path, long)| {
            let mut why: Vec<String> = problems(&path).iter().map(Problem::words).collect();
            if long && !why.contains(&Problem::TooLong.words()) {
                why.push(tr("name-problem-long"));
            }
            if why.is_empty() {
                // `.git` itself, which [`problems`] leaves out
                let git = path.split('/').any(is_git_folder_name);
                why.push(if git { Problem::LikeGit.words() } else { tr("name-problem-other") });
            }
            (path, why)
        })
        .collect();
    (!files.is_empty()).then(|| listed(&files, |path, why| tr_args("sync-name-refused", &[("path", path), ("reason", why)])))
}

/// A sync's error as it is shown: the explanation first, git's own text after it.
pub fn said(error: &str) -> String {
    match explain(error) {
        Some(why) => format!("{why} ({error})"),
        None => error.to_string(),
    }
}

/// Of the files a push sends, those the remote does not have yet, that are still there and whose names not every system takes.
pub fn unportable(vault: &Path, sent: &[crate::git::guard::Changed]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = sent.iter().filter(|(path, _, new)| *new && !problems(&crate::vault::rel_to_string(path)).is_empty() && vault.join(path).symlink_metadata().is_ok()).map(|(path, _, _)| path.clone()).collect();
    out.dedup();
    out
}

/// The warning for [`unportable`] files; None for none.
pub fn warning(paths: &[PathBuf]) -> Option<String> {
    let files: Vec<(String, Vec<String>)> = paths
        .iter()
        .map(|p| {
            let path = crate::vault::rel_to_string(p);
            let why = problems(&path).iter().map(Problem::words).collect();
            (path, why)
        })
        .collect();
    (!files.is_empty()).then(|| listed(&files, |path, why| tr_args("sync-name-unportable", &[("path", path), ("reason", why)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SYNC-202
    #[test]
    fn sync_202_every_reason_a_name_is_refused_is_found_and_a_good_name_has_none() {
        for good in ["a.md", "Notes/Plan 2026 – Übersicht.md", ".gitignore", ".git", "console.md", "com10.md"] {
            assert_eq!(problems(good), Vec::new(), "{good}");
        }
        assert_eq!(problems("x/a: b?.md"), vec![Problem::Chars(": ?".into())]);
        assert_eq!(problems("a\\b.md"), vec![Problem::Chars("\\".into())]);
        assert_eq!(problems("tab\there"), vec![Problem::Control]);
        assert_eq!(problems("end./x.md"), vec![Problem::DotOrSpaceAtEnd]);
        assert_eq!(problems("end "), vec![Problem::DotOrSpaceAtEnd]);
        assert_eq!(problems("Nul.md"), vec![Problem::Reserved("Nul".into())]);
        assert_eq!(problems(&"n".repeat(256)), vec![Problem::TooLong]);
        assert_eq!(problems("git~1"), vec![Problem::LikeGit]);
        assert_eq!(problems(".git./x"), vec![Problem::DotOrSpaceAtEnd, Problem::LikeGit]);
    }

    // spec: SYNC-202
    #[test]
    fn sync_202_gits_texts_name_the_file_and_other_failures_name_none() {
        // read from git on Linux (the tests in `partial_tests` run these two)
        assert_eq!(refused("git merge: error: invalid path 'git~1'\nfatal: x"), vec![("git~1".to_string(), false)]);
        assert_eq!(refused("error: unable to create file d/nnn.md: File name too long"), vec![("d/nnn.md".to_string(), true)]);
        // from the source of Git for Windows and of git, not run
        assert_eq!(refused("error: invalid path 'a: b.md'\r\nerror: invalid path 'Nul.md'"), vec![("a: b.md".to_string(), false), ("Nul.md".to_string(), false)]);
        assert_eq!(refused("error: unable to create file it's: odd.md: Invalid argument"), vec![("it's: odd.md".to_string(), false)]);
        assert_eq!(refused("fatal: cannot create directory at 'what?': Invalid argument"), vec![("what?".to_string(), false)]);
        assert_eq!(refused("error: unable to create file a.md: Filename too long"), vec![("a.md".to_string(), true)]);
        assert_eq!(refused("error: unable to create file a.md: Illegal byte sequence"), vec![("a.md".to_string(), false)]);
        // Shale's own look, before git: Linux (run), and Windows with its words in another language (not run)
        assert_eq!(refused("could not look at “nnn.md”: File name too long (os error 36)"), vec![("nnn.md".to_string(), true)]);
        assert_eq!(refused("could not look at “a?.md”: Die Syntax für den Dateinamen ist falsch. (os error 123)"), vec![("a?.md".to_string(), false)]);
        let long = format!("d/{}.md", "n".repeat(300));
        assert_eq!(refused(&format!("could not look at “{long}”: The filename, directory name, or volume label syntax is incorrect. (os error 123)")), vec![(long, true)]);
        assert_eq!(refused("could not look at “a.md”: Permission denied (os error 13)"), Vec::new());
        for other in ["error: unable to create file a.md: Permission denied", "error: unable to create file a.md: No space left on device", "git push: the remote said no", ""] {
            assert_eq!(refused(other), Vec::new(), "{other}");
            assert_eq!(said(other), other);
        }
    }

    // spec: SYNC-202
    #[test]
    fn sync_202_the_message_names_the_file_the_reason_and_the_device_in_english_and_german() {
        let error = "error: invalid path 'a: b.md'";
        let english = explain(error).unwrap();
        for part in ["a: b.md", ": is not allowed on Windows", "Rename it on the computer that has it"] {
            assert!(english.contains(part), "{english}");
        }
        assert!(said(error).ends_with("(error: invalid path 'a: b.md')"));
        crate::i18n::select("de");
        let german = explain(error).unwrap();
        for part in ["a: b.md", "unter Windows nicht erlaubt", "Benennen Sie sie auf dem Computer um, der sie hat"] {
            assert!(german.contains(part), "{german}");
        }
        crate::i18n::select("en");
    }

    // spec: SYNC-202
    #[test]
    fn sync_202_a_long_list_names_three_files_and_counts_the_rest_and_a_control_character_is_not_shown() {
        let error: String = (1..=5).map(|i| format!("error: invalid path 'a{i}:\u{1b}'\n")).collect();
        let message = explain(&error).unwrap();
        assert!(message.contains("a3:?") && !message.contains("a4:") && !message.contains('\u{1b}'), "{message}");
        assert!(message.contains("2 more"), "{message}");
    }
}
