//! File names as git gives them, without loss (#1475, SYNC-140).
//!
//! git hands names over as bytes (`-z`). On Linux a name is any bytes but `/` and NUL, so `caf\xe9.md` is a real file, and turning it into a `String`
//! (`String::from_utf8_lossy`) gives a name with U+FFFD that exists nowhere: the sync then looked for a file that is not there, took "not there" for "nothing to
//! lose" and undid a merge over typed text. This module is the one place where bytes become a path and a path becomes a git argument again; everything the
//! sync works with is a [`PathBuf`], and a lossy text (`show`) is only for words a person reads.
//!
//! - Unix: `OsString::from_vec`, the bytes as they are. Windows: git gives UTF-8, and a name that is not is an error, never a replacement.
//! - macOS and Windows cannot hold such a name at all ([`system_holds_any_name`]); [`refuse_unholdable`] turns an incoming one into an error that a person can act on.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Can this system hold a file whose name is not valid UTF-8? Linux can; APFS and HFS+ (macOS) refuse it and Windows names are text.
pub const fn system_holds_any_name() -> bool {
    cfg!(not(any(windows, target_os = "macos")))
}

/// The path that the bytes `bytes` (one name of git's `-z` output) name.
#[cfg(unix)]
pub fn path_of(bytes: &[u8]) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStringExt;
    Ok(PathBuf::from(OsString::from_vec(bytes.to_vec())))
}

/// The path that the bytes `bytes` (one name of git's `-z` output) name: git gives UTF-8 here, and anything else is an error.
#[cfg(not(unix))]
pub fn path_of(bytes: &[u8]) -> Result<PathBuf, String> {
    utf8_path(bytes)
}

/// A name that must be valid UTF-8 (the branch of systems whose file names are text; kept as its own function so that it is tested everywhere).
#[cfg(any(not(unix), test))]
pub(crate) fn utf8_path(bytes: &[u8]) -> Result<PathBuf, String> {
    std::str::from_utf8(bytes).map(PathBuf::from).map_err(|_| format!("the file name “{}” is not valid UTF-8, which this system cannot hold", String::from_utf8_lossy(bytes)))
}

/// Every name of a NUL separated list (`-z`), empty entries left out, in git's order.
pub fn paths(bytes: &[u8]) -> Result<Vec<PathBuf>, String> {
    bytes.split(|b| *b == 0).filter(|s| !s.is_empty()).map(path_of).collect()
}

/// The two parts of an entry of `ls-files -z --stage`, `ls-files --unmerged -z` or `ls-tree -z`: the text before the tab (mode, object, stage: ASCII) and the path.
pub fn ls_entry(entry: &[u8]) -> Result<(String, PathBuf), String> {
    let at = entry.iter().position(|b| *b == b'\t').ok_or("unexpected git output (no tab in an entry)")?;
    Ok((String::from_utf8_lossy(&entry[..at]).into_owned(), path_of(&entry[at + 1..])?))
}

/// `path` as git writes it in an argument or a listing: `/` between the parts. On Unix the bytes as they are.
#[cfg(unix)]
pub fn arg(path: &Path) -> OsString {
    path.as_os_str().to_owned()
}

/// `path` as git writes it in an argument or a listing: `/` between the parts.
#[cfg(not(unix))]
pub fn arg(path: &Path) -> OsString {
    OsString::from(crate::vault::rel_to_string(path))
}

/// The path's own bytes, separators as they are (what the stored notes of a sync keep for a name that is not UTF-8, `path_of` reads them back, and what the name checks compare).
#[cfg(unix)]
pub fn raw_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

/// The path's own bytes, separators as they are.
#[cfg(not(unix))]
pub fn raw_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

/// An argument or a name made of `bytes`: on Unix as they are, elsewhere as text (a name there is text; the bytes are UTF-8 when they come from [`arg`] or [`bytes_of`]).
#[cfg(unix)]
pub fn os_string(bytes: Vec<u8>) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(bytes)
}

/// An argument or a name made of `bytes`: on Unix as they are, elsewhere as text.
#[cfg(not(unix))]
pub fn os_string(bytes: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&bytes).into_owned())
}

/// The bytes of [`arg`]: what git reads on its standard input (`check-ignore --stdin -z`).
pub fn bytes_of(path: &Path) -> Vec<u8> {
    if cfg!(unix) {
        raw_bytes(path)
    } else {
        arg(path).to_string_lossy().into_owned().into_bytes()
    }
}

/// The pathspec that names exactly this path: `:(literal)path`.
pub fn literal(path: &Path) -> OsString {
    prefixed(":(literal)", path)
}

/// The pathspec that leaves exactly this path out of an add: `:(exclude,literal)path`.
pub fn exclude_literal(path: &Path) -> OsString {
    prefixed(":(exclude,literal)", path)
}

/// The argument `<rev>:<path>` that names a file in a commit.
pub fn rev_path(rev: &str, path: &Path) -> OsString {
    prefixed(&format!("{rev}:"), path)
}

fn prefixed(prefix: &str, path: &Path) -> OsString {
    let mut s = OsString::from(prefix);
    s.push(arg(path));
    s
}

/// The name for a person to read: a name that is not UTF-8 shows U+FFFD. Never to be used to find a file again.
pub fn show(path: &Path) -> String {
    crate::vault::rel_to_string(path)
}

/// The key of a path in a stored list (the list of checked files of #1475, the paths of a redaction of #1483): the name with `/` when it is text (the file format of
/// before), else a NUL and the lowercase hex of the bytes. NUL is in no file name, so no file can have a key like that, JSON escapes it, and an older Shale just finds no file
/// for it. One name has one key ([`key_bytes`] refuses the other forms). On a system whose names are text there is no name that is not.
pub fn key(path: &Path) -> String {
    if path.to_str().is_some() {
        show(path)
    } else {
        let hex: String = raw_bytes(path).iter().map(|b| format!("{b:02x}")).collect();
        format!("\u{0}{hex}")
    }
}

/// The bytes of the name that a [`key`] stands for, `/` between the parts: the text itself when the key is text, the decoded bytes for the form with a NUL. `None` for a key that
/// is no key of any name: odd or bad hex, upper case hex, no bytes, or bytes that are valid UTF-8 (such a name has its text as key).
pub fn key_bytes(key: &str) -> Option<Vec<u8>> {
    let Some(hex) = key.strip_prefix('\u{0}') else { return Some(key.as_bytes().to_vec()) };
    if hex.is_empty() || hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let bytes: Vec<u8> = hex.as_bytes().chunks(2).map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()).collect::<Option<_>>()?;
    std::str::from_utf8(&bytes).is_err().then_some(bytes)
}

/// The path of a [`key`], when this system can hold its name.
pub fn path_of_key(key: &str) -> Option<PathBuf> {
    path_of(&key_bytes(key)?).ok()
}

/// A [`key`] for a person to read (lossy, never to find a file again); a key that is none shows as it is, the NUL written out.
pub fn show_key(key: &str) -> String {
    key_bytes(key).map_or_else(|| key.replace('\u{0}', "\\0"), |b| String::from_utf8_lossy(&b).into_owned())
}

/// The name for a person to read, and no two different names read alike (#1535, SYNC-091): an invalid byte is `\xE9` (its value in capitals), a backslash is `\\`,
/// everything else as it is. So `caf\xe9.md` shows as `caf\xE9.md`, and a file really called `caf\xE9.md` shows as `caf\\xE9.md`. A system whose names are text has no
/// invalid byte and no backslash in a name: there it is [`show`]. Never to be used to find a file again.
pub fn show_exact(path: &Path) -> String {
    if cfg!(unix) {
        show_exact_bytes(&raw_bytes(path))
    } else {
        show(path)
    }
}

/// [`show_exact`] of a name given as bytes (the function that is the same everywhere, so that it is tested everywhere).
pub fn show_exact_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if c == '\\' {
                out.push_str("\\\\");
            } else {
                out.push(c);
            }
        }
        for b in chunk.invalid() {
            out.push_str(&format!("\\x{b:02X}"));
        }
    }
    out
}

/// The first name of a NUL separated list that is not valid UTF-8, shown for a person.
fn first_not_text(listing: &[u8]) -> Option<String> {
    listing.split(|b| *b == 0).filter(|s| !s.is_empty()).find(|s| std::str::from_utf8(s).is_err()).map(|s| String::from_utf8_lossy(s).into_owned())
}

/// SYNC-140: stop before anything is changed when `listing` (the files of the incoming tip, NUL separated) holds a name that is not UTF-8 and this system cannot hold
/// it (`holds` is [`system_holds_any_name`]; a value, so that the refusal is tested on Linux). The words tell what to do; the file is never skipped (a skipped file could
/// be committed as a deletion).
pub fn refuse_unholdable(listing: &[u8], holds: bool) -> Result<(), String> {
    if holds {
        return Ok(());
    }
    match first_not_text(listing) {
        None => Ok(()),
        Some(name) => Err(format!(
            "the other device has a file named “{name}” whose name is not valid text (not UTF-8), and this system cannot hold such a name. Nothing here was changed, and your local changes are in the last commit. Rename the file on the device it comes from; the sync then goes on by itself"
        )),
    }
}

/// Is `part` (one name of a path) a name that some system takes for git's own folder `.git` (SYNC-204)? In any case of letters, with dots or spaces at the end, as the
/// short name `git~1` of Windows, with a stream name after `:`, or with characters that the disk of macOS leaves out.
pub fn is_git_folder_name(part: &str) -> bool {
    let plain: String = part.chars().filter(|c| !matches!(c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')).collect();
    let plain = plain.split(':').next().unwrap_or("").trim_end_matches(['.', ' ']).to_ascii_lowercase();
    plain == ".git" || plain == "git~1"
}

/// SYNC-204: an incoming name with such a part is an error before the file of that name is looked at, read or written; on every system, as the commit goes to all of them.
/// The last line has git's own words for such a name, which `gitsync::names` explains to the person.
pub fn refuse_git_folder(paths: &[PathBuf]) -> Result<(), String> {
    match paths.iter().find(|p| p.to_string_lossy().split(['/', '\\']).any(is_git_folder_name)) {
        None => Ok(()),
        Some(p) => Err(format!("the other device has a file under a name that git keeps for itself; nothing here was changed, and your local changes are in the last commit\nerror: invalid path '{}'", show(p))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SYNC-204
    #[test]
    fn sync_204_every_spelling_of_gits_folder_is_known_and_other_names_are_not() {
        for yes in [".git", ".GIT", ".Git.", ".git  ", "git~1", "GIT~1. ", ".git::$INDEX_ALLOCATION", ".git:x", ".g\u{200c}it"] {
            assert!(is_git_folder_name(yes), "{yes:?}");
        }
        for no in [".gitignore", ".git.md", "git", "git~2", "git~1.md", "a.git", "digit~1", "x: .git", ""] {
            assert!(!is_git_folder_name(no), "{no:?}");
        }
        assert_eq!(refuse_git_folder(&[PathBuf::from("a.md"), PathBuf::from("b/.gitignore")]), Ok(()));
        for path in ["git~1/x", "sub/.GIT/config", "sub\\.git", ".git"] {
            let e = refuse_git_folder(&[PathBuf::from("a.md"), PathBuf::from(path)]).unwrap_err();
            // written as the code writes it (on Windows a `\\` is shown as `/`)
            let shown = show(Path::new(path));
            assert!(e.contains(&format!("error: invalid path '{shown}'")), "{e}");
        }
    }

    // spec: SYNC-140
    #[test]
    fn sync_140_a_system_whose_names_are_text_refuses_bytes_that_are_not_and_never_replaces_them() {
        // the break: in `utf8_path` use `String::from_utf8_lossy` (the name of a file that exists nowhere), or return Ok for any bytes
        assert_eq!(utf8_path(b"Note.md").unwrap(), PathBuf::from("Note.md"));
        assert_eq!(utf8_path("café/Ä.md".as_bytes()).unwrap(), PathBuf::from("café/Ä.md"));
        let e = utf8_path(b"caf\xe9.md").unwrap_err();
        assert!(e.contains("not valid UTF-8") && e.contains("caf\u{FFFD}.md"), "{e}");
    }

    // spec: SYNC-140
    #[test]
    fn sync_140_the_refusal_of_a_name_that_is_not_text_takes_the_systems_ability_as_a_value() {
        // the break: in `refuse_unholdable` return `Ok(())` at once, or look at the first name only
        let listing = b"Note.md\0dir/caf\xe9.md\0later.md\0";
        assert_eq!(refuse_unholdable(listing, true), Ok(()));
        assert_eq!(refuse_unholdable(b"Note.md\0caf\xc3\xa9.md\0", false), Ok(()), "a name that is text is held everywhere");
        assert_eq!(refuse_unholdable(b"", false), Ok(()));
        let e = refuse_unholdable(listing, false).unwrap_err();
        assert!(e.contains("“dir/caf\u{FFFD}.md”") && e.contains("Nothing here was changed") && e.contains("local changes are in the last commit") && e.contains("Rename the file"), "{e}");
    }

    // spec: SYNC-140
    #[cfg(unix)]
    #[test]
    fn sync_140_names_keep_their_bytes_between_git_and_the_path_and_back() {
        use std::os::unix::ffi::OsStrExt;
        // the break: in `path_of` use `String::from_utf8_lossy` (the bytes of the arguments change, and the file is not found)
        let name = b"dir\xff/caf\xe9\n.md";
        let p = path_of(name).unwrap();
        assert_eq!(p.as_os_str().as_bytes(), name);
        assert_eq!(literal(&p).as_bytes(), b":(literal)dir\xff/caf\xe9\n.md");
        assert_eq!(exclude_literal(&p).as_bytes(), b":(exclude,literal)dir\xff/caf\xe9\n.md");
        assert_eq!(rev_path("HEAD", &p).as_bytes(), b"HEAD:dir\xff/caf\xe9\n.md");
        assert_eq!(rev_path(":0", &p).as_bytes(), b":0:dir\xff/caf\xe9\n.md");
        assert_eq!(bytes_of(&p), name);
        assert_eq!(raw_bytes(&p), name);
        assert_eq!(show(&p), "dir\u{FFFD}/caf\u{FFFD}\n.md");
    }

    // spec: SYNC-140
    #[cfg(unix)]
    #[test]
    fn sync_140_a_listing_gives_every_name_whole_a_leading_line_break_included() {
        // the break: in `paths` take a leading `\n` off a name (what the old `trim_start_matches('\n')` did) or keep empty entries
        let listed = paths(b"a.md\0\nlead.md\0\0caf\xe9.md\0").unwrap();
        assert_eq!(listed, vec![PathBuf::from("a.md"), PathBuf::from("\nlead.md"), path_of(b"caf\xe9.md").unwrap()]);
    }

    // spec: CHAT-563
    #[test]
    fn chat_563_a_key_is_the_text_of_a_name_that_is_text_and_the_hex_of_the_bytes_of_the_others_and_comes_back() {
        // the break: in `key_bytes` accept upper case hex, odd hex or bytes that are valid UTF-8 (one name would have two keys), or in `key` use `show` for every name
        assert_eq!(key(Path::new("A/b.md")), "A/b.md");
        assert_eq!(key_bytes("A/b.md").as_deref(), Some(&b"A/b.md"[..]));
        assert_eq!(key_bytes("a\nb\\c\"d.md").as_deref(), Some(&b"a\nb\\c\"d.md"[..]), "a line break, a backslash and a quote are text");
        assert_eq!(key_bytes("\u{0}61e9").as_deref(), Some(&b"a\xe9"[..]));
        for bad in ["\u{0}", "\u{0}6", "\u{0}61e", "\u{0}61E9", "\u{0}zz", "\u{0}61 e9", "\u{0}6162", "\u{0}c3a9", "\u{0}e9\u{0}"] {
            assert_eq!(key_bytes(bad), None, "{bad:?}");
        }
        assert_eq!(show_key("\u{0}61e9"), "a\u{FFFD}");
        assert_eq!(show_key("\u{0}61E9"), "\\061E9");
        assert_eq!(show_key("x/y.md"), "x/y.md");
    }

    // spec: CHAT-563
    #[cfg(unix)]
    #[test]
    fn chat_563_a_path_whose_name_is_not_text_makes_a_key_that_gives_the_same_path_back() {
        use std::os::unix::ffi::OsStrExt;
        // the break: in `path_of_key` read the key as text (the path of the hex), or in `key` leave out the NUL
        let p = path_of(b"dir/caf\xe9\n.md").unwrap();
        let k = key(&p);
        assert_eq!(k, "\u{0}6469722f636166e90a2e6d64");
        assert_eq!(key_bytes(&k).as_deref(), Some(p.as_os_str().as_bytes()));
        assert_eq!(path_of_key(&k), Some(p));
        assert_eq!(path_of_key("a\nb.md"), Some(PathBuf::from("a\nb.md")));
        assert_eq!(path_of_key("\u{0}zz"), None);
        let q = path_of(b"x\xe8.md").unwrap();
        assert_ne!(key(&q), key(&path_of(b"x\xe9.md").unwrap()), "two names that differ in the invalid byte have two keys");
    }

    // spec: SYNC-140
    #[cfg(unix)]
    #[test]
    fn sync_140_an_entry_of_ls_files_is_split_at_the_first_tab_only() {
        use std::os::unix::ffi::OsStrExt;
        // the break: in `ls_entry` split at the last tab (a name with a tab is cut) or read the path as lossy text
        let (meta, p) = ls_entry(b"100644 0123 2\tdir/a\tb\xe9.md").unwrap();
        assert_eq!(meta, "100644 0123 2");
        assert_eq!(p.as_os_str().as_bytes(), b"dir/a\tb\xe9.md");
        assert!(ls_entry(b"no tab here").is_err());
    }

    // spec: SYNC-091
    #[test]
    fn sync_091_the_exact_words_of_a_name_are_the_same_for_the_same_bytes_only() {
        // the break: in `show_exact_bytes` leave the backslash as it is (`caf\xE9.md` the literal and the byte `\xe9` read alike), or write an invalid byte as U+FFFD
        let table: [&[u8]; 9] = [b"caf\xe9.md", b"caf\\xE9.md", b"caf\xc3\xa9.md", "caf\u{FFFD}.md".as_bytes(), b"a\\b.md", b"a\\\\b.md", b"dir/caf\xe9.md", b"dir\xff/\xe9", b"plain.md"];
        let shown: Vec<String> = table.iter().map(|b| show_exact_bytes(b)).collect();
        for (i, a) in shown.iter().enumerate() {
            for (j, b) in shown.iter().enumerate() {
                assert_eq!(i == j, a == b, "{:?} and {:?} read as {a:?} and {b:?}", table[i], table[j]);
            }
        }
        assert_eq!(shown[0], "caf\\xE9.md");
        assert_eq!(shown[1], "caf\\\\xE9.md");
        assert_eq!(shown[2], "caf\u{e9}.md", "a name that is text stays as it is");
        assert_eq!(shown[3], "caf\u{FFFD}.md");
        assert_eq!(shown[4], "a\\\\b.md");
        assert_eq!(shown[6], "dir/caf\\xE9.md");
        assert_eq!(shown[8], "plain.md");
    }

    // spec: SYNC-091
    #[cfg(unix)]
    #[test]
    fn sync_091_the_exact_words_of_a_path_are_those_of_its_bytes_on_a_system_that_holds_any_name() {
        // the break: in `show_exact` call `show` on Unix (the two names that differ in an invalid byte read alike)
        assert_eq!(show_exact(&path_of(b"A/caf\xe9.md").unwrap()), "A/caf\\xE9.md");
        assert_ne!(show_exact(&path_of(b"A/caf\xe9.md").unwrap()), show_exact(&path_of("A/caf\u{FFFD}.md".as_bytes()).unwrap()));
        assert_eq!(show_exact(Path::new("Notes/Ä.md")), "Notes/Ä.md");
    }

    // spec: SYNC-144
    #[cfg(unix)]
    #[test]
    fn sync_144_an_argument_made_of_bytes_keeps_every_byte() {
        use std::os::unix::ffi::OsStrExt;
        // the break: in `os_string` use `String::from_utf8_lossy` (the byte `\xe9` becomes the three bytes of U+FFFD, the name of another file)
        assert_eq!(os_string(b"caf\xe9 ?1?\xff.bin".to_vec()).as_bytes(), b"caf\xe9 ?1?\xff.bin");
        assert_eq!(os_string("caf\u{FFFD}".as_bytes().to_vec()).as_bytes(), "caf\u{FFFD}".as_bytes());
    }
}
