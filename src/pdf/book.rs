//! A folder of the vault as a book (BOOK, #306): which notes are chapters, which folder notes
//! introduce which parts, in what order they are read, and what they are called. Pure functions
//! over the [`Vault`]; the PDF is laid out by `book_export`.

use crate::i18n::tr;
use crate::markdown;
use crate::markdown::labels::Role;
use crate::property_doc::{Holds, Property};
use crate::vault::{FileKind, Vault};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// A note of a part, or a part inside it.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Part(Part),
    Chapter(Chapter),
}

/// A subfolder (BOOK-002): its folder note's text first, then its items.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub dir: PathBuf,
    pub title: String,
    /// The folder note when it is printed (not `export: false`).
    pub note: Option<PathBuf>,
    pub items: Vec<Item>,
    /// Whether the folder is a book of its own (BOOK-026) and what the plan makes of it.
    pub nested: Nested,
    /// The folder note even when it is not printed: a nested book reads its properties from it.
    pub folder_note: Option<PathBuf>,
}

/// What an enclosing book makes of a subfolder that is a book of its own (BOOK-026).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nested {
    /// an ordinary part
    No,
    /// left out (the default): no items, no note
    LeftOut,
    /// printed as a self-contained part: its own bibliography, front matter and appendix
    Included,
}

/// A note (BOOK-001).
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub rel: PathBuf,
    pub title: String,
    /// `export: false`: not printed; the reading order shows it greyed.
    pub left_out: bool,
    /// What `thesis-part:` makes of the note (ADR-0039 §7, PDF-033): front matter before the first
    /// chapter, an appendix chapter after the last, else a chapter.
    pub part: Role,
}

/// The book of a folder: what is in it, in what order (BOOK-001…BOOK-004).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub dir: PathBuf,
    pub title: String,
    pub subtitle: Option<String>,
    pub author: Option<String>,
    pub date: Option<String>,
    /// The picture of the title page as the top folder note's `logo:` writes it (BOOK-019): a vault path,
    /// a file name or a wiki link, `![[logo.png]]`.
    pub logo: Option<String>,
    /// The top folder's note, printed before the first part or chapter.
    pub intro: Option<PathBuf>,
    /// The top folder's note even when it is not printed: its front matter fills the fields of a
    /// LaTeX template (BOOK-015).
    pub note: Option<PathBuf>,
    pub items: Vec<Item>,
}

/// What the reading order shows in place of the number of a front matter note.
pub const FRONT: &str = "–";

/// A line of the reading order as the export dialog shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// 0 for what is directly in the top folder.
    pub depth: usize,
    /// `2`, `2.1`; none for what is left out.
    pub number: Option<String>,
    pub title: String,
    pub part: bool,
    pub left_out: bool,
    /// a book of its own that an enclosing book leaves out (BOOK-026): `left_out` too
    pub book: bool,
    /// The folder the line is in and its name there, as `order:` names it (BOOK-003): what moving it in the
    /// reading order is about (BOOK-037).
    pub parent: PathBuf,
    pub name: String,
}

impl Plan {
    /// The words for every note of the plan that is left out because the vault cannot read it, a chapter or a part's folder note (#1488): one for each, for the export's warnings.
    pub fn unreadable_warnings(&self, vault: &Vault) -> Vec<String> {
        fn walk(vault: &Vault, items: &[Item], out: &mut Vec<String>) {
            for item in items {
                match item {
                    Item::Chapter(c) => out.extend(markdown::export_prep::unreadable_left_out(vault, &c.rel)),
                    Item::Part(p) => {
                        out.extend(p.folder_note.as_deref().and_then(|n| markdown::export_prep::unreadable_left_out(vault, n)));
                        walk(vault, &p.items, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(vault, &self.items, &mut out);
        out
    }

    /// The reading order as numbered lines: every part and chapter, in order, the notes that are left
    /// out greyed in their place and without a number.
    pub fn lines(&self) -> Vec<Line> {
        fn walk(items: &[Item], depth: usize, prefix: &str, out: &mut Vec<Line>) {
            let (mut n, mut appendices) = (0, 0);
            for item in items {
                let (parent, name) = place(item);
                let line = |number: Option<String>, title: &str, part: bool, left_out: bool, book: bool| Line { depth, number, title: title.to_string(), part, left_out, book, parent: parent.clone(), name: name.clone() };
                match item {
                    Item::Chapter(c) if c.left_out => out.push(line(None, &c.title, false, true, false)),
                    // front matter has no number, an appendix chapter a letter (PDF-033)
                    Item::Chapter(c) if c.part == Role::Front => out.push(line(Some(FRONT.to_string()), &c.title, false, false, false)),
                    Item::Chapter(c) if c.part == Role::Appendix => {
                        appendices += 1;
                        out.push(line(Some(markdown::labels::letter(appendices)), &c.title, false, false, false));
                    }
                    Item::Chapter(c) => {
                        n += 1;
                        out.push(line(Some(join(prefix, n)), &c.title, false, false, false));
                    }
                    Item::Part(p) if p.nested == Nested::LeftOut => out.push(line(None, &p.title, true, true, true)),
                    Item::Part(p) => {
                        n += 1;
                        let number = join(prefix, n);
                        out.push(line(Some(number.clone()), &p.title, true, false, false));
                        walk(&p.items, depth + 1, &number, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.items, 0, "", &mut out);
        out
    }

    /// The names of the items directly in the folder `parent`, in the order the plan has them (BOOK-037).
    pub fn siblings(&self, parent: &Path) -> Vec<String> {
        fn walk(items: &[Item], parent: &Path, out: &mut Vec<String>) {
            for item in items {
                let (p, name) = place(item);
                if p == parent {
                    out.push(name);
                }
                if let Item::Part(part) = item {
                    walk(&part.items, parent, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.items, parent, &mut out);
        out
    }

    /// The folder note of the folder `dir` of the book, even when it is not printed; none when the folder has none (BOOK-038).
    pub fn note_of(&self, dir: &Path) -> Option<PathBuf> {
        fn walk(items: &[Item], dir: &Path) -> Option<Option<PathBuf>> {
            items.iter().find_map(|i| match i {
                Item::Part(p) if p.dir == dir => Some(p.folder_note.clone()),
                Item::Part(p) => walk(&p.items, dir),
                Item::Chapter(_) => None,
            })
        }
        if dir == self.dir {
            self.note.clone()
        } else {
            walk(&self.items, dir).flatten()
        }
    }

    /// Put the items directly in the folder `parent` in the order `names` gives (names it lacks stay behind, in
    /// their order), as a plan made with that [`Order`] has them (BOOK-037).
    pub fn reorder(&mut self, parent: &Path, names: &[String]) {
        fn walk(items: &mut [Item], parent: &Path, names: &[String], book: bool) {
            if items.first().is_some_and(|i| place(i).0 == parent) {
                let at = |i: &Item| names.iter().position(|n| *n == place(i).1).unwrap_or(names.len());
                items.sort_by_key(at);
                // front matter and appendix keep their places in a book (PDF-033)
                if book {
                    thesis_order(items);
                }
            }
            for item in items.iter_mut() {
                if let Item::Part(p) = item {
                    walk(&mut p.items, parent, names, p.nested == Nested::Included);
                }
            }
        }
        walk(&mut self.items, parent, names, true);
    }

    /// Every note that is printed, in reading order: the intro, then the parts' folder notes and the chapters.
    pub fn notes(&self) -> Vec<PathBuf> {
        fn walk(items: &[Item], out: &mut Vec<PathBuf>) {
            for item in items {
                match item {
                    Item::Chapter(c) if !c.left_out => out.push(c.rel.clone()),
                    Item::Chapter(_) => {}
                    Item::Part(p) => {
                        out.extend(p.note.clone());
                        walk(&p.items, out);
                    }
                }
            }
        }
        let mut out: Vec<PathBuf> = self.intro.iter().cloned().collect();
        walk(&self.items, &mut out);
        out
    }
}

/// The folder an item is in and its name there as `order:` names it: a note's without `.md`, a folder's.
fn place(item: &Item) -> (PathBuf, String) {
    let (path, note) = match item {
        Item::Chapter(c) => (c.rel.as_path(), true),
        Item::Part(p) => (p.dir.as_path(), false),
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    (path.parent().unwrap_or(Path::new("")).to_path_buf(), if note { markdown::strip_md_ext(&name).to_string() } else { name })
}

/// A reading order that is not saved (BOOK-037): for a folder (`""` the top), the names of its notes and
/// subfolders as `order:` writes them. A folder it has an entry for is read in that order in place of what its
/// folder note says (BOOK-003); the others as before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order(pub BTreeMap<PathBuf, Vec<String>>);

static NO_ORDER: Order = Order(BTreeMap::new());

fn join(prefix: &str, n: usize) -> String {
    if prefix.is_empty() {
        n.to_string()
    } else {
        format!("{prefix}.{n}")
    }
}

/// The properties of a folder note that make its folder a book of its own (BOOK-026).
const BOOK_KEYS: [&str; 3] = ["bibliography", "thesis-part", "latex-template"];

/// Whether the folder note with this text makes its folder a book of its own (BOOK-026).
pub fn is_book_note(text: &str) -> bool {
    markdown::front_matter_values(text).iter().any(|(k, _)| BOOK_KEYS.iter().any(|b| k.eq_ignore_ascii_case(b)))
}

/// The first value of a front matter property of a note.
pub fn property(text: &str, key: &str) -> Option<String> {
    markdown::front_matter_values(text).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| v.into_iter().find(|s| !s.trim().is_empty())).map(|s| s.trim().to_string())
}

/// The vault target a `logo:` value names: `z_media/logo.png`, `![[logo.png]]` or `[[logo.png|alias]]` (BOOK-019).
fn logo_target(value: &str) -> String {
    let v = value.trim().trim_start_matches('!');
    let inner = v.strip_prefix("[[").and_then(|r| r.strip_suffix("]]")).unwrap_or(v);
    markdown::wiki_split(inner).0.trim().to_string()
}

/// Whether the note's front matter says `key: true`.
fn flag(text: &str, key: &str) -> bool {
    property(text, key).is_some_and(|v| matches!(v.to_lowercase().as_str(), "true" | "yes"))
}

/// `export: false` (BOOK-001).
pub fn left_out(text: &str) -> bool {
    property(text, "export").is_some_and(|v| matches!(v.to_lowercase().as_str(), "false" | "no"))
}

/// Compare names so that `2 Lists` comes before `10 Tables` and case does not matter (BOOK-003).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((d, run)) if *d == digit => run.extend(c.to_lowercase()),
                _ => out.push((digit, c.to_lowercase().collect())),
            }
        }
        out
    }
    let (x, y) = (chunks(a), chunks(b));
    for ((dx, sx), (dy, sy)) in x.iter().zip(&y) {
        let o = if *dx && *dy {
            // numbers by value, however many digits
            let (tx, ty) = (sx.trim_start_matches('0'), sy.trim_start_matches('0'));
            tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty))
        } else {
            sx.cmp(sy)
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

/// What is in a folder before it is put in order.
#[derive(Clone, Debug, PartialEq)]
enum Entry {
    Note(PathBuf),
    Folder(PathBuf),
}

impl Entry {
    fn path(&self) -> &Path {
        match self {
            Entry::Note(p) | Entry::Folder(p) => p,
        }
    }
    /// The name `order:` and the sorting use: a note's without `.md`, a folder's.
    fn name(&self) -> String {
        let name = self.path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match self {
            Entry::Note(_) => markdown::strip_md_ext(&name).to_string(),
            Entry::Folder(_) => name,
        }
    }
}

struct Ctx<'a> {
    vault: &'a Vault,
    /// a subfolder that is a book of its own is printed as a part (BOOK-026) instead of left out
    include_books: bool,
    /// the order of folders that the dialog changed and has not saved (BOOK-037)
    order: &'a Order,
}

impl Ctx<'_> {
    /// The text of a note for the plan of a book: without the check line and the person's versions (OWN-020), not counted (it is not the output).
    fn text(&self, rel: &Path) -> std::borrow::Cow<'_, str> {
        markdown::export_prep::note_text_quiet(self.vault, rel)
    }

    /// The notes directly in `dir`, as `(rel, file name without .md)`.
    fn notes_in(&self, dir: &Path) -> Vec<PathBuf> {
        self.vault.files.iter().filter(|f| f.kind == FileKind::Note && f.rel.parent() == Some(dir)).map(|f| f.rel.clone()).collect()
    }

    /// The subfolders of `dir` that can be parts (BOOK-001): not `.x`, not `_x`, and at the vault's root not `exports` or `templates`.
    fn folders_in(&self, dir: &Path) -> Vec<PathBuf> {
        self.vault
            .folders
            .iter()
            .filter(|f| f.parent() == Some(dir))
            .filter(|f| {
                let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                let reserved = dir.as_os_str().is_empty() && (name == "exports" || name == "templates");
                !name.starts_with('.') && !name.starts_with('_') && !reserved
            })
            .cloned()
            .collect()
    }

    /// The note that introduces `dir` (BOOK-002).
    fn folder_note(&self, dir: &Path) -> Option<PathBuf> {
        let mut notes = self.notes_in(dir);
        notes.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
        let stem = |p: &PathBuf| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let folder = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_else(|| self.vault_name().to_lowercase());
        for want in ["index", "readme"] {
            if let Some(n) = notes.iter().find(|n| stem(n) == want) {
                return Some(n.clone());
            }
        }
        notes.iter().find(|n| stem(n) == folder).or_else(|| notes.iter().find(|n| flag(&self.text(n), "folder-note"))).cloned()
    }

    fn vault_name(&self) -> String {
        self.vault.root.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Vault".to_string())
    }

    fn folder_name(&self, dir: &Path) -> String {
        dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.vault_name())
    }

    /// A chapter's title (BOOK-004): `title:`, else the title line.
    fn chapter_title(&self, rel: &Path) -> String {
        property(&self.text(rel), "title").unwrap_or_else(|| self.vault.file(rel).map(|f| f.title()).unwrap_or_else(|| crate::vault::title_of(&rel.to_string_lossy()).to_string()))
    }

    /// The entries of `dir` in reading order (BOOK-003); `note` is its folder note, which is not an entry.
    fn ordered(&self, dir: &Path, note: Option<&Path>) -> Vec<Entry> {
        let mut all: Vec<Entry> = self.notes_in(dir).into_iter().filter(|n| Some(n.as_path()) != note).map(Entry::Note).chain(self.folders_in(dir).into_iter().map(Entry::Folder)).collect();
        all.sort_by(|a, b| natural_cmp(&a.name(), &b.name()));
        let mut out: Vec<Entry> = Vec::new();
        let take = |e: &Entry, out: &mut Vec<Entry>| {
            if !out.contains(e) {
                out.push(e.clone());
            }
        };
        if let Some(names) = self.order.0.get(dir) {
            for name in names {
                all.iter().filter(|e| e.name().to_lowercase() == name.to_lowercase()).for_each(|e| take(e, &mut out));
            }
        } else if let Some(note) = note {
            let text = self.text(note);
            let text = &*text;
            let named = markdown::front_matter_values(text).into_iter().find(|(k, _)| k.eq_ignore_ascii_case("order")).map(|(_, v)| v).unwrap_or_default();
            let named: Vec<String> = named.iter().map(|n| markdown::strip_md_ext(n.trim().trim_start_matches("[[").trim_end_matches("]]").trim_end_matches('/')).to_lowercase()).filter(|n| !n.is_empty()).collect();
            if !named.is_empty() {
                for name in &named {
                    all.iter().filter(|e| e.name().to_lowercase() == *name).for_each(|e| take(e, &mut out));
                }
            } else {
                let body: String = text.lines().skip(markdown::front_matter_lines(text)).collect::<Vec<_>>().join("\n");
                for link in markdown::find_links(&body).into_iter().filter(|l| !l.embed) {
                    let Some(target) = self.vault.resolve(&link.target, Some(note)) else { continue };
                    if target.as_path() == note {
                        continue;
                    }
                    let dir_of = target.parent().unwrap_or(Path::new(""));
                    // a note of this folder; or the folder note of a subfolder, which stands for the subfolder
                    let hit = all.iter().find(|e| match e {
                        Entry::Note(p) => *p == target,
                        Entry::Folder(f) => f.as_path() == dir_of && self.folder_note(f).as_deref() == Some(target.as_path()),
                    });
                    if let Some(e) = hit {
                        take(e, &mut out);
                    }
                }
            }
        }
        for e in &all {
            take(e, &mut out);
        }
        out
    }

    /// A part: the folder `dir` as an item, None when it has no chapter (BOOK-001).
    fn part(&self, dir: &Path) -> Option<Part> {
        let note = self.folder_note(dir);
        let mut items = self.items(dir, note.as_deref());
        if !has_chapter(&items) {
            return None;
        }
        let title = note.as_deref().and_then(|n| property(&self.text(n), "title")).unwrap_or_else(|| self.folder_name(dir));
        let book = note.as_deref().is_some_and(|n| is_book_note(&self.text(n)));
        if book && !self.include_books {
            return Some(Part { dir: dir.to_path_buf(), title, note: None, items: Vec::new(), nested: Nested::LeftOut, folder_note: note });
        }
        if book {
            // a book of its own has its front matter first and its appendix last (PDF-033)
            thesis_order(&mut items);
        }
        let printed = note.clone().filter(|n| !left_out(&self.text(n)) && markdown::export_prep::unreadable(self.vault, n).is_none());
        Some(Part { dir: dir.to_path_buf(), title, note: printed, items, nested: if book { Nested::Included } else { Nested::No }, folder_note: note })
    }

    fn items(&self, dir: &Path, note: Option<&Path>) -> Vec<Item> {
        self.ordered(dir, note)
            .into_iter()
            .filter_map(|e| match e {
                // (a note that cannot be read is left out like one with `export: false`, and the export says so, #1488)
                Entry::Note(rel) => {
                    Some(Item::Chapter(Chapter { title: self.chapter_title(&rel), left_out: left_out(&self.text(&rel)) || markdown::export_prep::unreadable(self.vault, &rel).is_some(), part: Role::of_note(&self.text(&rel)), rel }))
                }
                Entry::Folder(f) => self.part(&f).map(Item::Part),
            })
            .collect()
    }
}

/// The chapters of `items` (parts too) that the vault cannot read.
fn unreadable_chapters(vault: &Vault, items: &[Item], out: &mut Vec<PathBuf>) {
    for item in items {
        match item {
            Item::Chapter(c) if markdown::export_prep::unreadable(vault, &c.rel).is_some() => out.push(c.rel.clone()),
            Item::Chapter(_) => {}
            Item::Part(p) => unreadable_chapters(vault, &p.items, out),
        }
    }
}

fn has_chapter(items: &[Item]) -> bool {
    items.iter().any(|i| match i {
        Item::Chapter(c) => !c.left_out,
        Item::Part(p) => has_chapter(&p.items),
    })
}

/// Front matter notes (`thesis-part: abstract`, `declaration`, `preface`) come before the first
/// chapter and appendix notes (`thesis-part: appendix`) after the last, in the order they have among
/// their own kind (ADR-0039 §7, PDF-033, TEX-049); the parts and chapters keep theirs. Only the
/// notes directly in the top folder are moved.
fn thesis_order(items: &mut [Item]) {
    let rank = |i: &Item| match i {
        Item::Chapter(c) if c.part == Role::Front => 0,
        Item::Chapter(c) if c.part == Role::Appendix => 2,
        _ => 1,
    };
    items.sort_by_key(rank);
}

/// The book of `dir` (a folder of the vault, `""` for the vault itself): its chapters and parts in
/// reading order and its title page data. An error says why there is no book.
pub fn plan(vault: &Vault, dir: &Path) -> Result<Plan, String> {
    plan_with(vault, dir, false)
}

/// [`plan`], with `include_books`: a subfolder that is a book of its own (BOOK-026) is printed as a
/// part of its own instead of being left out.
pub fn plan_with(vault: &Vault, dir: &Path, include_books: bool) -> Result<Plan, String> {
    plan_ordered(vault, dir, include_books, &NO_ORDER)
}

/// [`plan_with`] with an order that is not saved (BOOK-037) in place of the one of the folder notes.
pub fn plan_ordered(vault: &Vault, dir: &Path, include_books: bool, order: &Order) -> Result<Plan, String> {
    if !dir.as_os_str().is_empty() && !vault.folders.iter().any(|f| f == dir) {
        return Err(format!("There is no folder “{}” in the vault", dir.display()));
    }
    let cx = Ctx { vault, include_books, order };
    let note = cx.folder_note(dir);
    let name = cx.folder_name(dir);
    // the top note gives the book its title, its fields and its order: without it the book would lose them without a word (#1488)
    if let Some((n, why)) = note.as_deref().and_then(|n| Some((n, markdown::export_prep::unreadable(vault, n)?))) {
        return Err(format!("{}, and the book takes its title and settings from it, so “{name}” is not exported", markdown::export_prep::could_not_read(&crate::vault::rel_to_string(n), &why)));
    }
    let mut items = cx.items(dir, note.as_deref());
    thesis_order(&mut items);
    if !has_chapter(&items) {
        // a folder whose notes cannot be read says which, so it is not taken for an empty one (#1488)
        let mut bad = Vec::new();
        unreadable_chapters(vault, &items, &mut bad);
        let why = markdown::export_prep::unreadable_phrase(vault, &bad).map(|w| format!(": {w}")).unwrap_or_default();
        return Err(format!("“{name}” has no notes to export{why}"));
    }
    let text = note.as_deref().map(|n| cx.text(n)).unwrap_or_default();
    let text = &*text;
    let intro = note.clone().filter(|n| !left_out(&cx.text(n)));
    Ok(Plan {
        dir: dir.to_path_buf(),
        title: property(text, "title").unwrap_or(name),
        subtitle: property(text, "subtitle"),
        author: property(text, "author"),
        date: property(text, "date"),
        logo: property(text, "logo").map(|v| logo_target(&v)),
        intro,
        note,
        items,
    })
}

/// The book that a note is the note of (BOOK-030): its folder, the book's title and how many chapters it prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookNote {
    /// The folder of the book.
    pub dir: PathBuf,
    /// The note itself, the folder's note.
    pub note: PathBuf,
    /// The book's title (BOOK-004).
    pub title: String,
    /// The notes the book prints as chapters, not counting parts and what is left out.
    pub chapters: usize,
}

/// The book the note `rel` is the folder note of, when the note makes its folder a book of its own
/// (BOOK-026: `bibliography:`, `thesis-part:` or `latex-template:`) and the folder has a chapter
/// (BOOK-030). A note of the vault's top folder is no book note: a single note of the top folder that
/// names a template is an ordinary note, the vault is exported from the menu of the vault (BOOK-010).
pub fn book_of_note(vault: &Vault, rel: &Path) -> Option<BookNote> {
    let dir = rel.parent().filter(|d| !d.as_os_str().is_empty())?;
    let cx = Ctx { vault, include_books: false, order: &NO_ORDER };
    if cx.folder_note(dir).as_deref() != Some(rel) || !is_book_note(&cx.text(rel)) {
        return None;
    }
    let plan = plan(vault, dir).ok()?;
    let chapters = plan.lines().iter().filter(|l| !l.part && !l.left_out).count();
    Some(BookNote { dir: dir.to_path_buf(), note: rel.to_path_buf(), title: plan.title, chapters })
}

/// The book note of the folder a chapter is in, what a chapter exported on its own takes its
/// template and its title page from (BOOK-031).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enclosing {
    /// The book's title (BOOK-004).
    pub title: String,
    /// The book note.
    pub note: PathBuf,
    /// The front matter of the book note, with the book's title as `title` when it has none.
    pub props: Vec<(String, Vec<String>)>,
}

/// The book the note `rel` is a chapter of, for its export on its own (BOOK-031): the nearest folder
/// above the note, below the vault's top, whose folder note is a book note (BOOK-026) and is not the
/// note itself.
pub fn book_of_chapter(vault: &Vault, rel: &Path) -> Option<Enclosing> {
    let cx = Ctx { vault, include_books: false, order: &NO_ORDER };
    let mut dir = rel.parent();
    while let Some(d) = dir.filter(|d| !d.as_os_str().is_empty()) {
        if let Some(note) = cx.folder_note(d).filter(|n| n.as_path() != rel && is_book_note(&cx.text(n))) {
            let text = cx.text(&note);
            let text = &*text;
            let title = property(text, "title").unwrap_or_else(|| cx.folder_name(d));
            let mut props = markdown::front_matter_values(text);
            // the book's title is the title page's, also when the book note has no `title:` (BOOK-004)
            if property(text, "title").is_none() {
                props.push(("title".to_string(), vec![title.clone()]));
            }
            return Some(Enclosing { title, props, note });
        }
        dir = d.parent();
    }
    None
}

/// The `.bib` file the book of `dir` uses because its top note names none and the only one of the folder is picked (BOOK-027).
pub fn picked_bibliography(vault: &Vault, dir: &Path) -> Option<PathBuf> {
    let cx = Ctx { vault, include_books: false, order: &NO_ORDER };
    let note = cx.folder_note(dir)?;
    let default = crate::publish_rules::rules::read_settings(&vault.root).map(|s| s.bibliography).unwrap_or_default();
    crate::bibliography::resolve::picked(vault, Some((&note, &*cx.text(&note))), &default)
}

/// What a folder's PDF reads only from the folder's note (BOOK-034): the reading order, the template and the
/// bibliography of a book and its title page's subtitle and picture. Not `thesis-part:`, which is read from every chapter.
const FOLDER_NOTE_KEYS: [&str; 5] = ["order", "latex-template", "bibliography", "subtitle", "logo"];

/// Something the export dialog says before the export starts (BOOK-034, BOOK-035).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Warning {
    /// The note has properties of a book but is not the note of its folder, so a PDF of the whole folder does not read them
    /// (the export of the note on its own does not depend on that).
    NotFolderNote {
        note: PathBuf,
        /// the note's name without `.md`
        name: String,
        /// the properties it has, as the dialog names them
        keys: Vec<String>,
    },
    /// The note's `bibliography:` names a file the vault does not have.
    MissingBibliography {
        note: PathBuf,
        file: String,
        /// the `.bib` files of the note's folder
        found: Vec<String>,
    },
}

impl Warning {
    /// The one line the dialog shows.
    pub fn text(&self) -> String {
        match self {
            Warning::NotFolderNote { name, keys, .. } => {
                let them = if keys.len() == 1 { "it" } else { "them" };
                let keys = keys.iter().map(|k| format!("`{k}:`")).collect::<Vec<_>>().join(", ");
                format!("“{name}” has {keys} but isn't this folder's note, so a PDF of the whole folder does not read {them}. Mark it with `folder-note: true` or name it like the folder.")
            }
            Warning::MissingBibliography { file, found, .. } if found.is_empty() => format!("The bibliography “{file}” is not a file of the vault; the folder has no .bib file."),
            Warning::MissingBibliography { file, found, .. } => format!("The bibliography “{file}” is not a file of the vault. The .bib files here: {}.", found.join(", ")),
        }
    }
}

/// What to tell before the export of the folder `dir`, or of its note `only` (BOOK-034, BOOK-035): a note with
/// the properties of a book that is not its folder's note, and a bibliography that names no file. A folder
/// that has a folder note reads only `order:` from another note: a chapter may name its own template or part.
/// A note of the vault's top folder is no book note when it stands alone (BOOK-030): it is not checked there.
pub fn warnings(vault: &Vault, dir: &Path, only: Option<&Path>) -> Vec<Warning> {
    let cx = Ctx { vault, include_books: false, order: &NO_ORDER };
    let folder_note = cx.folder_note(dir);
    let mut notes = match only {
        Some(n) => vec![n.to_path_buf()],
        None => cx.notes_in(dir),
    };
    notes.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    let others = cx.notes_in(dir).len() > 1;
    let standalone_top = only.is_some() && dir.as_os_str().is_empty();
    let mut out = Vec::new();
    for rel in &notes {
        let text = cx.text(rel);
        let text = &*text;
        if folder_note.as_deref() == Some(rel.as_path()) || standalone_top {
            continue;
        }
        let present = markdown::front_matter_values(text);
        let keys: Vec<String> =
            FOLDER_NOTE_KEYS.iter().filter(|k| present.iter().any(|(p, v)| p.eq_ignore_ascii_case(k) && v.iter().any(|s| !s.trim().is_empty()))).filter(|k| folder_note.is_none() || **k == "order").map(|k| k.to_string()).collect();
        if !keys.is_empty() && (others || keys.iter().any(|k| k == "order")) {
            let name = rel.file_name().map(|n| markdown::strip_md_ext(&n.to_string_lossy()).to_string()).unwrap_or_default();
            out.push(Warning::NotFolderNote { note: rel.clone(), name, keys });
        }
    }
    // the bibliography of the note that is exported, or of the folder's note
    let checked = only.map(Path::to_path_buf).or(folder_note);
    if let Some(rel) = checked {
        let folder = rel.parent().unwrap_or(Path::new(""));
        for file in crate::bibliography::resolve::property(&cx.text(&rel)) {
            if vault.resolve(&file, Some(&rel)).is_none() {
                let mut found: Vec<String> =
                    vault.files.iter().filter(|f| f.rel.parent() == Some(folder) && f.rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("bib"))).filter_map(|f| f.rel.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
                found.sort_by(|a, b| natural_cmp(a, b));
                out.push(Warning::MissingBibliography { note: rel.clone(), file, found });
            }
        }
    }
    out
}

/// The notes of the book as a set, for the links between chapters (BOOK-009).
pub fn members(plan: &Plan) -> HashSet<PathBuf> {
    plan.notes().into_iter().collect()
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[
    Property::new("order", || tr("property-order")).holds(Holds::Note).fits(&["book"]),
    Property::new("folder-note", || tr("property-folder-note")).holds(Holds::Flag).fits(&["book"]),
    Property::new("export", || tr("property-export")).holds(Holds::Flag),
    Property::new("exports", || tr("property-exports")),
    Property::new("latex-template", || tr("property-latex-template")).fits(&["book"]),
    Property::new("subtitle", || tr("property-subtitle")).fits(&["book"]),
    Property::new("author", || tr("property-author")),
    Property::new("date", || tr("property-date")).holds(Holds::Date).fits(&["meeting", "journal", "event"]),
    Property::new("logo", || tr("property-logo")).fits(&["book"]),
    Property::new("table-caption", || tr("property-table-caption")).fits(&["book"]),
    Property::new("figure-caption", || tr("property-figure-caption")).fits(&["book"]),
    Property::new("templates", || tr("property-templates")).hidden(),
    Property::new("recipient", || tr("property-recipient")),
    Property::new("opening", || tr("property-opening")),
    Property::new("closing", || tr("property-closing")),
    Property::new("department", || tr("property-department")),
];
