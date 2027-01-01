//! Language files (LANG-003 to LANG-007): the embedded ones and the drop-in folder `<config>/shale/i18n/`. A drop-in file is
//! untrusted text, never code (ADR-0071 §3): it is at most [`MAX_I18N_FILE_BYTES`], valid UTF-8, has at most
//! [`MAX_I18N_MESSAGES`] messages and is nested at most [`MAX_I18N_NESTING`] braces deep (the Fluent parser and resolver
//! recurse on nesting, and a deep one would overflow the stack, which no `catch_unwind` stops). A parse error skips that
//! entry and keeps the rest; a message that cannot be resolved falls back to English per key (`format_in`). No function is
//! registered, so a file cannot call anything.

use super::{bundle, format_in, I18n, Lang, MAX_NAME_CHARS, NAME_KEY};
use crate::limits;
use fluent_bundle::FluentResource;
use std::path::Path;
use std::rc::Rc;

/// The largest language file, 256 KiB (LANG-004).
pub const MAX_I18N_FILE_BYTES: u64 = 256 << 10;
/// The most messages and terms of one language file (LANG-004).
pub const MAX_I18N_MESSAGES: usize = 5000;
/// The deepest nesting of `{` in one message.
pub const MAX_I18N_NESTING: usize = 16;
/// The most files read from the folder.
const MAX_I18N_FILES: usize = 64;
/// The longest language tag of a file name.
const MAX_TAG_CHARS: usize = 35;

/// A drop-in file that was refused: its name and why (LANG-007).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub file: String,
    pub reason: String,
}

/// Does `line` start a message or a term (`id =`, `-id =`)?
fn starts_entry(line: &str) -> bool {
    let id = line.strip_prefix('-').unwrap_or(line);
    let end = id.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(id.len());
    end > 0 && id.as_bytes()[0].is_ascii_alphabetic() && id[end..].trim_start().starts_with('=')
}

/// How deep `{` nests: counted per entry (a line that starts in the first column starts a new count, so a quoted brace
/// cannot add up over the file).
fn nesting(text: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    for line in text.lines() {
        if !line.starts_with([' ', '\t']) {
            depth = 0;
        }
        for c in line.chars() {
            match c {
                '{' => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    deepest
}

/// Whether `tag` (lower case) may be a language tag.
pub(super) fn plain_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.chars().count() <= MAX_TAG_CHARS && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The messages of a language file from its bytes, or why it is refused (LANG-004, LANG-005).
pub(super) fn parse(bytes: &[u8]) -> Result<Rc<FluentResource>, String> {
    if bytes.len() as u64 > MAX_I18N_FILE_BYTES {
        return Err(too_large());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not valid UTF-8 text".to_string())?;
    let messages = text.lines().filter(|l| starts_entry(l)).count();
    if messages > MAX_I18N_MESSAGES {
        return Err(format!("it has {messages} messages, at most {MAX_I18N_MESSAGES} are read"));
    }
    if nesting(text) > MAX_I18N_NESTING {
        return Err(format!("a message nests braces deeper than {MAX_I18N_NESTING}"));
    }
    match FluentResource::try_new(text.to_string()) {
        Ok(res) => Ok(Rc::new(res)),
        Err((partial, errors)) => {
            tracing::warn!("i18n: {} entries of a language file were skipped: {:?}", errors.len(), errors.first());
            Ok(Rc::new(partial))
        }
    }
}

fn too_large() -> String {
    format!("it is larger than {} KiB", MAX_I18N_FILE_BYTES >> 10)
}

impl I18n {
    /// Add the language `tag` from the bytes of its file; a language of the same tag is replaced (LANG-003). The file must
    /// name itself with a `language-name` message.
    pub(super) fn add_file(&mut self, tag: &str, bytes: &[u8]) -> Result<(), String> {
        let tag = tag.to_ascii_lowercase();
        if !plain_tag(&tag) {
            return Err(format!("{tag:?} is not a language tag"));
        }
        let res = parse(bytes)?;
        let bundle = bundle(&tag, &res).ok_or_else(|| format!("{tag:?} is not a language tag"))?;
        let name: String = format_in(&bundle, NAME_KEY, None).ok_or_else(|| format!("it has no {NAME_KEY} message"))?.chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect();
        self.langs.insert(tag.clone(), Lang { tag, name, res });
        Ok(())
    }

    /// Load the `*.ftl` files of `dir` (nothing when it is not there). A file that fails is logged and listed in
    /// [`I18n::failed`], and is not offered as a language (LANG-007).
    pub(super) fn load_dir(&mut self, dir: &Path) {
        self.failed.clear();
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut files: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ftl")).collect();
        files.sort();
        for path in files.into_iter().take(MAX_I18N_FILES) {
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let tag = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let read = limits::read_capped(&path, MAX_I18N_FILE_BYTES).map_err(|e| if e.kind() == std::io::ErrorKind::InvalidData { too_large() } else { e.to_string() });
            if let Err(reason) = read.and_then(|bytes| self.add_file(&tag, &bytes)) {
                tracing::warn!("i18n: the language file {file} is not used: {reason}");
                self.failed.push(Failed { file, reason });
            }
        }
    }
}
