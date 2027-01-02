//! Counting what is saved (USE-002…USE-005): the open vault by kind, its largest files and
//! folders, and the person's data outside the vault. Read-only; runs as a background job.

use super::Places;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How many of the largest files and folders are listed (USE-003).
pub const LARGEST: usize = 10;

/// One line: a kind of file, or a folder outside the vault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub label: String,
    /// the folder, for the lines outside the vault
    pub path: Option<PathBuf>,
    pub files: u64,
    pub bytes: u64,
    /// what could not be read, if anything (counted as far as possible)
    pub problem: Option<String>,
}

/// What is saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// the vault by kind (empty without a vault)
    pub vault: Vec<Line>,
    /// vault-relative paths and sizes, largest first
    pub largest_files: Vec<(PathBuf, u64)>,
    pub largest_folders: Vec<(PathBuf, u64)>,
    pub outside: Vec<Line>,
    /// the media that the vault's notes link from outside the vault (USE-026); None when it links none
    pub linked: Option<Line>,
    /// the notes the chat archive wrote (`type: chat-…`) and the files in `z_media/` they link, each counted once
    /// (CHAT-427): part of the lines above, shown apart; None when the vault has no such note
    pub chat_archive: Option<Line>,
    /// the notes of the Zammad tickets (`type: zammad-ticket`) and the files in their `<number> files` folders (ZAM-085):
    /// part of the lines above, shown apart; None when the vault has no such note
    pub zammad: Option<Line>,
    /// the notes that saved social posts made (`type: social-post`) and the files in `z_media/` they link, each counted
    /// once (#905, USE-033): part of the lines above, shown apart; None when the vault has no such note
    pub social: Option<Line>,
    /// the notes that web clips made (`type: web-clip`) and the files in `z_media/` they link, each counted once (#906,
    /// USE-034): part of the lines above, shown apart; None when the vault has no such note
    pub clips: Option<Line>,
    /// each addon by its folder (ZAM-085, ADDON-019): everything below the folder, `data/` with its notes; part of the lines
    /// above, shown apart; only the folders that hold files
    pub addons: Vec<Line>,
    /// the stores of the Matrix accounts (CHAT-427)
    pub matrix: Vec<crate::extension::chat::usage::StoreUsage>,
}

/// The kinds of the vault, in the order they are listed.
const KINDS: [&str; 9] = ["Notes", "Drawings", "Pictures", "PDFs", "Other attachments", ".shale/ (Shale's vault files)", ".trash/", ".git/", "Other hidden files"];

const PICTURES: [&str; 9] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "tif", "tiff"];

/// The kind (index into [`KINDS`]) of a vault-relative path.
fn kind(rel: &Path) -> usize {
    let first = rel.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
    match first.as_str() {
        ".shale" => return 5,
        ".trash" => return 6,
        ".git" => return 7,
        _ => {}
    }
    if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return 8;
    }
    match crate::vault::kind_of(rel) {
        crate::vault::FileKind::Note => 0,
        crate::vault::FileKind::Drawing => 1,
        crate::vault::FileKind::Base | crate::vault::FileKind::Text | crate::vault::FileKind::Other => {
            let ext = rel.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if PICTURES.contains(&ext.as_str()) {
                2
            } else if ext == "pdf" {
                3
            } else {
                4
            }
        }
    }
}

/// Every file under `root` with its size (symbolic links are not followed); the folders that
/// could not be read are named in the problem text.
fn walk(root: &Path) -> (Vec<(PathBuf, u64)>, Option<String>) {
    let mut out = vec![];
    let mut bad = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = match tracing::info_span!("flow.data_usage_scan.read_folder", peer = "disk").in_scope(|| std::fs::read_dir(&dir)) {
            Ok(rd) => rd,
            Err(e) => {
                if dir.as_path() != root || e.kind() != std::io::ErrorKind::NotFound {
                    bad.push(format!("{}: {e}", dir.display()));
                }
                continue;
            }
        };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                out.push((e.path(), len));
            }
        }
    }
    let problem = (!bad.is_empty()).then(|| format!("could not read {}", bad.join("; ")));
    (out, problem)
}

/// The biggest files or folders with their sizes in bytes.
type Largest = Vec<(PathBuf, u64)>;

/// Count the vault (USE-002, USE-003): the lines, the largest files and folders (the tests' view of [`count`]).
#[cfg(test)]
pub fn vault(root: &Path) -> (Vec<Line>, Largest, Largest) {
    let c = count(root, &[]);
    (c.lines, c.files, c.folders)
}

/// The label of the line of the chat archive.
pub const CHAT_ARCHIVE_LABEL: &str = "Chat archive: notes and the files they link";

/// What the notes of the chat archive and the files they link take (CHAT-427): the notes whose front matter says
/// `type: chat-…` (the quick look of the archive's own index, CHAT-406) and, each once, the files of the media folder
/// that those notes link by their path in the vault. `notes` are the vault's notes (relative path and size), `sizes`
/// every file by its relative path.
fn chat_archive(root: &Path, notes: &[(PathBuf, u64)], sizes: &HashMap<PathBuf, u64>) -> Option<Line> {
    let mut line = Line { label: CHAT_ARCHIVE_LABEL.to_string(), ..Default::default() };
    let mut linked: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let media = crate::media::MediaFolder::load(root);
    for (rel, len) in notes {
        // a look at the first bytes only: the whole note is read when it is an archive note
        let mut head = Vec::new();
        let looked = crate::fsutil::open_read(root.join(rel)).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 600), &mut head));
        if looked.is_err() || !crate::chat::archive::index::looks_like_archive(crate::vault::without_mark(&String::from_utf8_lossy(&head))) {
            continue;
        }
        let Ok(text) = crate::fsutil::read_to_string(root.join(rel)) else { continue };
        line.files += 1;
        line.bytes += len;
        count_linked_media(&text, &media, sizes, &mut linked, &mut line);
    }
    (line.files > 0).then_some(line)
}

/// Add the files of the media folder that `text` links by their path in the vault to `line`, each once over all the notes
/// of a line (`linked` remembers them).
fn count_linked_media(text: &str, media: &crate::media::MediaFolder, sizes: &HashMap<PathBuf, u64>, linked: &mut std::collections::HashSet<PathBuf>, line: &mut Line) {
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let target = crate::markdown::wiki_split(&after[..end]).0.split('#').next().unwrap_or_default().trim();
        let target = Path::new(target);
        // the files of the media folder, and those of an addon's `data/` folder (ADDON-009, the pictures and files of a source)
        if (media.holds(target) || sizes.contains_key(target)) && linked.insert(target.to_path_buf()) {
            if let Some(size) = sizes.get(target) {
                line.files += 1;
                line.bytes += size;
            }
        }
        rest = &after[end + 2..];
    }
}

/// The label of the line of the saved social posts.
pub const SOCIAL_LABEL: &str = "Saved social posts: notes and the files they link";

/// What the notes of saved social posts (`type: social-post`, SOC-011) and the files they link in the media folder take
/// (#905, USE-033), each file once. Like the chat archive and the tickets they are the person's notes: there is no button to
/// delete them.
fn social_posts(root: &Path, notes: &[(PathBuf, u64)], sizes: &HashMap<PathBuf, u64>) -> Option<Line> {
    typed_notes(root, notes, sizes, "social-post", SOCIAL_LABEL)
}

/// The label of the line of the web clips.
pub const CLIPS_LABEL: &str = "Web clips: notes and the files they link";

/// What the notes of web clips (`type: web-clip`, CLIP-036) and the files they link in the media folder take (#906,
/// USE-034), each file once; no button deletes them, they are the person's notes.
fn web_clips(root: &Path, notes: &[(PathBuf, u64)], sizes: &HashMap<PathBuf, u64>) -> Option<Line> {
    typed_notes(root, notes, sizes, "web-clip", CLIPS_LABEL)
}

/// The notes whose front matter says `type: <ty>` and the files of the media folder they link, as one line.
fn typed_notes(root: &Path, notes: &[(PathBuf, u64)], sizes: &HashMap<PathBuf, u64>, ty: &str, label: &str) -> Option<Line> {
    let mut line = Line { label: label.to_string(), ..Default::default() };
    let mut linked = std::collections::HashSet::new();
    let media = crate::media::MediaFolder::load(root);
    for (rel, len) in notes {
        let mut head = Vec::new();
        let looked = crate::fsutil::open_read(root.join(rel)).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 1200), &mut head));
        if looked.is_err() || !has_type(crate::vault::without_mark(&String::from_utf8_lossy(&head)), ty) {
            continue;
        }
        let Ok(text) = crate::fsutil::read_to_string(root.join(rel)) else { continue };
        line.files += 1;
        line.bytes += len;
        count_linked_media(&text, &media, sizes, &mut linked, &mut line);
    }
    (line.files > 0).then_some(line)
}

/// Whether the front matter at the start of `head` says `type: <ty>`.
fn has_type(head: &str, ty: &str) -> bool {
    let values = crate::markdown::front_matter_values(&format!("{head}\n---\n"));
    values.iter().find(|(key, _)| key == "type").and_then(|(_, v)| v.first()).is_some_and(|v| v == ty)
}

/// The label of the line of the Zammad tickets.
pub const ZAMMAD_LABEL: &str = "Zammad tickets of this vault: notes and their attachments";

/// What the ticket notes of the Zammad sync and their attachment folders take (ZAM-085): the notes whose front
/// matter says `type: zammad-ticket` and the files of the folder `<number> files` (the number is the note's
/// `number`) in `data/<YYYY>/<MM>/` of the ticket folder, or next to the note. There is no button to delete them: they are the person's notes (USE-002).
fn zammad_tickets(root: &Path, notes: &[(PathBuf, u64)], all: &[(PathBuf, u64)]) -> Option<Line> {
    let mut line = Line { label: ZAMMAD_LABEL.to_string(), ..Default::default() };
    for (rel, len) in notes {
        let mut head = Vec::new();
        let looked = crate::fsutil::open_read(root.join(rel)).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 1200), &mut head));
        if looked.is_err() {
            continue;
        }
        let head = crate::vault::without_mark(&String::from_utf8_lossy(&head)).to_string();
        let values = crate::markdown::front_matter_values(&format!("{head}\n---\n"));
        let get = |k: &str| values.iter().find(|(key, _)| key == k).and_then(|(_, v)| v.first().cloned());
        if get("type").as_deref() != Some("zammad-ticket") {
            continue;
        }
        line.files += 1;
        line.bytes += len;
        if let (Some(number), Some(dir)) = (get("number"), rel.parent()) {
            // (the files are in `<folder>/data/<YYYY>/<MM>/<number> files`, or next to the note)
            let name = format!("{} files", crate::fsutil::portable_name(&number, 40));
            let theirs = |p: &Path| {
                let parts: Vec<_> = p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
                parts.iter().position(|c| *c == name).is_some_and(|at| p.starts_with(dir.join(&name)) || parts[..at].iter().any(|c| c == "data"))
            };
            for (_, size) in all.iter().filter(|(p, _)| theirs(p)) {
                line.files += 1;
                line.bytes += size;
            }
        }
    }
    (line.files > 0).then_some(line)
}

/// The label of the line of one addon folder.
pub fn addon_label(folder: &str) -> String {
    format!("Addon {folder}: notes and the files below it")
}

/// One line for each of the source folders `folders` (vault-relative, from [`crate::source_folders::source_folders`], ADDON-019):
/// every file below the folder, so the `data/` folder is counted with its notes. A folder with no file has no line, and a
/// folder below another one of the list is counted with that one only.
fn addon_lines(folders: &[String], all: &[(PathBuf, u64)]) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![];
    for (i, f) in folders.iter().enumerate() {
        let dir = Path::new(f);
        if folders.iter().enumerate().any(|(j, o)| j != i && dir.starts_with(o) && (Path::new(o) != dir || j < i)) {
            continue;
        }
        let mine: Vec<u64> = all.iter().filter(|(p, _)| p.starts_with(dir)).map(|(_, len)| *len).collect();
        if !mine.is_empty() {
            lines.push(Line { label: addon_label(f), files: mine.len() as u64, bytes: mine.iter().sum(), ..Default::default() });
        }
    }
    lines
}

/// [`vault`] and the chat archive's, the Zammad tickets', the social posts', the clips' and the addon folders' lines, from one walk.
fn count(root: &Path, addons: &[String]) -> Counted {
    let (files, problem) = walk(root);
    let mut lines: Vec<Line> = KINDS.iter().map(|k| Line { label: (*k).to_string(), ..Default::default() }).collect();
    let mut folders: HashMap<PathBuf, u64> = HashMap::new();
    let mut rels = vec![];
    let (mut notes, mut media) = (vec![], HashMap::new());
    let media_folder = crate::media::MediaFolder::load(root);
    let data_dirs: Vec<PathBuf> = addons.iter().map(|f| Path::new(f).join(crate::addons::layout::DATA_DIR)).collect();
    for (abs, len) in files {
        let Ok(rel) = abs.strip_prefix(root) else { continue };
        let k = kind(rel);
        lines[k].files += 1;
        lines[k].bytes += len;
        let mut p = rel.parent();
        while let Some(d) = p {
            if d.as_os_str().is_empty() {
                break;
            }
            *folders.entry(d.to_path_buf()).or_default() += len;
            p = d.parent();
        }
        if k == 0 && !media_folder.holds(rel) && !rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
            notes.push((rel.to_path_buf(), len));
        } else if media_folder.holds(rel) || data_dirs.iter().any(|d| rel.starts_with(d)) {
            media.insert(rel.to_path_buf(), len);
        }
        rels.push((rel.to_path_buf(), len));
    }
    if let Some(p) = problem {
        lines[0].problem = Some(p);
    }
    lines.retain(|l| l.files > 0 || l.problem.is_some() || KINDS[..5].contains(&l.label.as_str()));
    let archive = chat_archive(root, &notes, &media);
    let tickets = zammad_tickets(root, &notes, &rels);
    let social = social_posts(root, &notes, &media);
    let clips = web_clips(root, &notes, &media);
    let by_addon = addon_lines(addons, &rels);
    Counted { lines, files: largest(rels), folders: largest(folders.into_iter().collect()), archive, tickets, social, clips, addons: by_addon }
}

/// What one walk of the vault counted.
struct Counted {
    lines: Vec<Line>,
    files: Largest,
    folders: Largest,
    archive: Option<Line>,
    tickets: Option<Line>,
    social: Option<Line>,
    clips: Option<Line>,
    addons: Vec<Line>,
}

fn largest(mut v: Vec<(PathBuf, u64)>) -> Vec<(PathBuf, u64)> {
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(LARGEST);
    v
}

/// Count one folder outside the vault; `mine` picks the files that belong to the line.
fn folder_line(label: &str, dir: &Path, mine: impl Fn(&Path) -> bool) -> Line {
    let (files, problem) = walk(dir);
    let (n, bytes) = files.iter().filter(|(p, _)| p.strip_prefix(dir).is_ok_and(&mine)).fold((0, 0), |(n, b), (_, len)| (n + 1, b + len));
    Line { label: label.to_string(), path: Some(dir.to_path_buf()), files: n, bytes, problem }
}

/// The label of the line of the plain file of chat messages that could not leave (CHAT-565).
pub const CHAT_HELD_LABEL: &str = "Chat messages that could not be sent";

/// The line of that file: one file, or none.
fn chat_held_line(path: &Path) -> Line {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Line { label: CHAT_HELD_LABEL.to_string(), path: Some(path.to_path_buf()), files: 1, bytes: m.len(), problem: None },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Line { label: CHAT_HELD_LABEL.to_string(), path: Some(path.to_path_buf()), ..Default::default() },
        Err(e) => Line { label: CHAT_HELD_LABEL.to_string(), path: Some(path.to_path_buf()), problem: Some(e.to_string()), ..Default::default() },
    }
}

/// The person's data outside the vault (USE-004).
pub fn outside(p: &Places) -> Vec<Line> {
    let mut lines = vec![];
    let mut accounts: Vec<String> = std::fs::read_dir(&p.mail_root)
        .map(|rd| rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().to_str().map(String::from)).filter(|n| crate::mail::store::valid_account_id(n)).collect())
        .unwrap_or_default();
    accounts.sort();
    for a in accounts {
        lines.push(folder_line(&format!("Mail of {a}"), &p.mail_root.join(&a), |rel| rel.extension().is_some_and(|e| e == "eml")));
    }
    lines.push(folder_line("Mail drafts", &p.mail_root.join("drafts"), |_| true));
    lines.push(folder_line("Mail outbox", &p.mail_root.join("outbox"), |_| true));
    lines.push(folder_line("Mail trash", &p.mail_root.join(".trash"), |_| true));
    lines.push(folder_line("Local calendars", &p.calendars, |rel| !rel.starts_with(".calendar-trash")));
    lines.push(folder_line("Calendar trash", &p.calendar_trash, |_| true));
    lines.push(folder_line("Recovered notes", &p.recovery, |_| true));
    lines.push(chat_held_line(&p.chat_held));
    for (addon, folder) in crate::extension::lists::kept::folders(&p.addon_host) {
        lines.push(folder_line(&format!("Kept shared lists of {addon}"), &folder, |_| true));
    }
    // changes that the server does not have yet: the person's own data, which no cache cleaning removes
    for (addon, folder) in crate::extension::lists::waiting_folders(&p.addon_host) {
        lines.push(folder_line(&format!("Shared list changes that wait, of {addon}"), &folder, |_| true));
    }
    lines.push(folder_line("Unsent post", &p.post_draft, |_| true));
    // a vault with `.git` keeps its history there, which is counted with the vault (USE-002)
    if let Some(v) = p.vault.as_ref().filter(|v| !crate::git::uses_repo(v)) {
        lines.push(match crate::git::history::vault_id(v) {
            Some(id) => folder_line("File history of this vault", &p.history.join(id), |_| true),
            None => Line { label: "File history of this vault".into(), path: Some(p.history.clone()), ..Default::default() },
        });
    }
    // the versions of held-back files of a vault with its own `.git` (SYNC-245): beside the histories, never pushed
    let held = p.vault.as_ref().and_then(|v| crate::git::history::held::folder(v));
    if let Some(dir) = held.filter(|d| d.is_dir()) {
        lines.push(folder_line(HELD_LABEL, &dir, |_| true));
    }
    lines
}

/// The label of the line of the history of held-back files (USE-025).
pub const HELD_LABEL: &str = "History of held-back files";

/// The media that the vault's notes link from outside it: the files that are there, each once, with
/// their size, and how many are not (USE-026). None when the vault has no outside links.
pub fn linked(p: &Places) -> Option<Line> {
    if p.linked.links.is_empty() {
        return None;
    }
    let u = crate::media::linked::usage(&crate::media::linked::look_up(&p.linked));
    let problem = (u.missing > 0).then(|| format!("{} not found or not set up on this device", u.missing));
    Some(Line { label: LINKED_LABEL.to_string(), path: None, files: u.files, bytes: u.bytes, problem })
}

/// The label of the line of [`linked`].
pub const LINKED_LABEL: &str = "Outside media linked by this vault";

/// Everything "Saved" shows (a background job).
pub fn saved(p: &Places) -> Saved {
    let _flow = tracing::info_span!("flow.data_usage_scan", peer = "app").entered();
    let Counted { lines: vault, files: largest_files, folders: largest_folders, archive: chat_archive, tickets: zammad, social, clips, addons } = match &p.vault {
        Some(v) => count(v, &p.addons),
        None => Counted { lines: vec![], files: vec![], folders: vec![], archive: None, tickets: None, social: None, clips: None, addons: vec![] },
    };
    // (the stores of the Matrix add-on's accounts are lines outside the vault)
    let (elsewhere, matrix) = {
        let mut lines = outside(p);
        let stores = matrix_stores(p, &mut lines);
        (lines, stores)
    };
    Saved { vault, largest_files, largest_folders, outside: elsewhere, linked: linked(p), chat_archive, zammad, social, clips, addons, matrix }
}

/// The stores of the Matrix accounts (CHAT-427): each is a line outside the vault, with its folder (the SDK's
/// encrypted SQLite store: room state, the cache of events, the end-to-end keys and the cache of media); the
/// usage itself is kept for the lines of the caches. A damaged list of accounts is the problem of a line of its own.
fn matrix_stores(p: &Places, lines: &mut Vec<Line>) -> Vec<crate::extension::chat::usage::StoreUsage> {
    match crate::extension::chat::usage::measure(&p.matrix_root) {
        Ok(stores) => {
            lines.extend(stores.iter().map(|s| Line { label: format!("Matrix store of {}", s.user_id), path: Some(s.dir.clone()), files: s.files, bytes: s.bytes, problem: s.problem.clone() }));
            stores
        }
        Err(e) => {
            lines.push(Line { label: "Matrix accounts".into(), path: Some(p.matrix_root.clone()), problem: Some(e), ..Default::default() });
            vec![]
        }
    }
}
