//! Finding and reading the files of the shape sets (SHAPE-001 to SHAPE-004, SHAPE-024 to SHAPE-026). The folders are walked to a
//! fixed depth (`<set>/<family>/<shape>.toml`) with a bound on the entries, a link is never followed, and the size of a file is asked
//! before it is read. [`scan`] looks at names, sizes and times only, so asking whether something changed reads no file; [`read`] reads
//! and checks what was found.

use super::makers::Libraries;
use super::model::{Catalogue, Family, Origin, Problem, Set, Shape};
use super::parse::{self, Refusal};
use crate::limits::*;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Where a vault keeps its own sets.
const VAULT_DIR: [&str; 2] = [".shale", "shapes"];

/// What one add-on that is on ships.
#[derive(Clone, Debug, Default)]
pub struct Package {
    pub addon: String,
    /// the folder that holds `<set id>/`, when the add-on has one
    pub dir: Option<PathBuf>,
    /// the id and the name of each set of the manifest
    pub sets: Vec<(String, String)>,
    /// the entries of the manifest that were refused
    pub refused: Vec<String>,
}

/// What a file was when it was looked at.
#[derive(Clone, Copy, Debug, Hash)]
struct Stamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

#[derive(Debug, Hash)]
struct FamilyFound {
    name: String,
    meta: Option<Stamp>,
    shapes: Vec<(String, Stamp)>,
}

#[derive(Debug, Hash)]
struct SetFound {
    origin: Origin,
    id: String,
    /// the name of the manifest, for a set of an add-on
    name: Option<String>,
    dir: PathBuf,
    meta: Option<Stamp>,
    families: Vec<FamilyFound>,
}

/// The files of all sets, as far as names and metadata tell.
#[derive(Debug, Default, Hash)]
pub struct Listing {
    sets: Vec<SetFound>,
    problems: Vec<Problem>,
}

impl Listing {
    /// A number that changes when a file of the sets is added, removed, or has another size or time.
    pub fn stamp(&self) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
}

/// Keep a problem, up to the bound.
fn note(list: &mut Vec<Problem>, origin: &Origin, file: &str, line: Option<usize>, reason: impl Into<String>) {
    let reason = reason.into();
    match list.len().cmp(&MAX_SHAPE_PROBLEMS) {
        std::cmp::Ordering::Less => list.push(Problem { origin: origin.clone(), file: parse::clean(file), line, reason }),
        std::cmp::Ordering::Equal => list.push(Problem { origin: origin.clone(), file: String::new(), line: None, reason: "there are more problems, which are not listed".into() }),
        std::cmp::Ordering::Greater => {}
    }
}

/// `true` when `dir` is a folder and no link.
fn is_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !crate::fsutil::is_link(&m))
}

/// The entries of one folder, by name: links are refused, hidden names are passed over (SHAPE-024).
fn entries(dir: &Path, rel: &str, origin: &Origin, problems: &mut Vec<Problem>) -> Vec<(String, std::fs::Metadata)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        note(problems, origin, rel, None, "the folder cannot be read");
        return Vec::new();
    };
    let mut found = Vec::new();
    for (i, entry) in read.enumerate() {
        if i >= MAX_SHAPE_FOLDER_ENTRIES {
            note(problems, origin, rel, None, format!("more than {MAX_SHAPE_FOLDER_ENTRIES} entries: the rest are not read"));
            break;
        }
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            note(problems, origin, rel, None, "a name is not valid text");
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        match std::fs::symlink_metadata(entry.path()) {
            Ok(m) if crate::fsutil::is_link(&m) => note(problems, origin, &format!("{rel}/{name}"), None, "a link is not followed"),
            Ok(m) => found.push((name, m)),
            Err(_) => note(problems, origin, &format!("{rel}/{name}"), None, "cannot be read"),
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

fn stamp_of(m: &std::fs::Metadata) -> Stamp {
    Stamp { len: m.len(), modified: m.modified().ok() }
}

const BAD_NAME: &str = "the name has a character other than a-z, 0-9 and -";

fn scan_family(dir: &Path, rel: &str, name: String, origin: &Origin, room: &mut usize, problems: &mut Vec<Problem>) -> FamilyFound {
    let mut family = FamilyFound { name, meta: None, shapes: Vec::new() };
    for (file, m) in entries(dir, rel, origin, problems) {
        let at = format!("{rel}/{file}");
        if m.is_dir() {
            note(problems, origin, &at, None, "folders this deep are not read");
        } else if file == "family.toml" {
            family.meta = Some(stamp_of(&m));
        } else if let Some(stem) = file.strip_suffix(".toml") {
            if !parse::is_name(stem) {
                note(problems, origin, &at, None, BAD_NAME);
            } else if *room == 0 {
                note(problems, origin, rel, None, format!("the set has more than {MAX_SHAPES_PER_SET} shapes: the rest are not read"));
                break;
            } else {
                *room -= 1;
                family.shapes.push((stem.to_string(), stamp_of(&m)));
            }
        }
    }
    family
}

fn scan_set(dir: PathBuf, id: String, name: Option<String>, origin: Origin, problems: &mut Vec<Problem>) -> SetFound {
    let mut set = SetFound { origin, id, name, dir, meta: None, families: Vec::new() };
    let mut room = MAX_SHAPES_PER_SET;
    for (entry, m) in entries(&set.dir, &set.id, &set.origin, problems) {
        let rel = format!("{}/{entry}", set.id);
        if m.is_dir() {
            if !parse::is_name(&entry) {
                note(problems, &set.origin, &rel, None, BAD_NAME);
            } else if set.families.len() >= MAX_SHAPE_FAMILIES {
                note(problems, &set.origin, &set.id, None, format!("more than {MAX_SHAPE_FAMILIES} families: the rest are not read"));
                break;
            } else {
                set.families.push(scan_family(&set.dir.join(&entry), &rel, entry, &set.origin, &mut room, problems));
            }
        } else if entry == "set.toml" {
            set.meta = Some(stamp_of(&m));
        } else if entry.ends_with(".toml") {
            note(problems, &set.origin, &rel, None, "a shape lies in a family folder");
        }
    }
    set
}

fn scan_package(package: &Package, listing: &mut Listing) {
    let origin = Origin::Addon(package.addon.clone());
    for why in &package.refused {
        note(&mut listing.problems, &origin, "manifest.toml", None, why.clone());
    }
    for (id, name) in &package.sets {
        let dir = package.dir.as_ref().filter(|d| is_folder(d)).map(|d| d.join(id));
        match dir.filter(|d| is_folder(d)) {
            Some(dir) => listing.sets.push(scan_set(dir, id.clone(), Some(name.clone()), origin.clone(), &mut listing.problems)),
            None => note(&mut listing.problems, &origin, id, None, "the folder of the set is missing"),
        }
    }
}

fn scan_vault(root: &Path, listing: &mut Listing) {
    let origin = Origin::Vault;
    let mut dir = root.to_path_buf();
    for part in VAULT_DIR {
        dir.push(part);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() && !crate::fsutil::is_link(&m) => {}
            Ok(_) => return note(&mut listing.problems, &origin, &VAULT_DIR.join("/"), None, "is a link or no folder"),
            Err(_) => return,
        }
    }
    let mut sets = 0;
    for (name, m) in entries(&dir, "", &origin, &mut listing.problems) {
        if !m.is_dir() {
            continue;
        }
        if !parse::is_name(&name) {
            note(&mut listing.problems, &origin, &name, None, BAD_NAME);
        } else if sets >= MAX_VAULT_SHAPE_SETS {
            note(&mut listing.problems, &origin, &name, None, format!("a vault has at most {MAX_VAULT_SHAPE_SETS} shape sets"));
        } else {
            sets += 1;
            listing.sets.push(scan_set(dir.join(&name), name, None, origin.clone(), &mut listing.problems));
        }
    }
}

/// Look at the sets of the add-ons (`packages`) and of the vault at `vault`.
pub fn scan(vault: &Path, packages: &[Package]) -> Listing {
    let mut listing = Listing::default();
    for package in packages {
        scan_package(package, &mut listing);
    }
    scan_vault(vault, &mut listing);
    listing
}

#[cfg(test)]
thread_local! {
    /// How many files were opened to be read on this thread (tests count work, DEV-130).
    pub static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The text of the file `name` of `dir`: no link is followed, and the size is asked before anything is read.
fn read_file(dir: &Path, name: &str, left: &mut usize) -> Result<String, Refusal> {
    let refuse = |reason: &str| Refusal { line: None, reason: reason.into() };
    #[cfg(test)]
    READS.with(|c| c.set(c.get() + 1));
    let file = crate::fsutil::open_in_folder_no_follow(dir, name).map_err(|_| refuse("cannot be opened"))?;
    let m = file.metadata().map_err(|_| refuse("cannot be read"))?;
    if !m.is_file() {
        return Err(refuse("is not a plain file"));
    }
    let too_big = || refuse(&format!("is larger than {} KiB", MAX_SHAPE_FILE_BYTES >> 10));
    if m.len() > MAX_SHAPE_FILE_BYTES as u64 {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    file.take(MAX_SHAPE_FILE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| refuse("cannot be read"))?;
    if bytes.len() > MAX_SHAPE_FILE_BYTES {
        return Err(too_big());
    }
    *left = left.checked_sub(bytes.len()).ok_or_else(|| refuse("the shape sets are too large together: this file is not read"))?;
    String::from_utf8(bytes).map_err(|_| refuse("is not UTF-8 text"))
}

/// Where a load is: what is left of the byte budget, and what was found wrong.
struct Reading {
    left: usize,
    problems: Vec<Problem>,
}

impl Reading {
    fn refuse(&mut self, origin: &Origin, file: &str, why: Refusal) {
        note(&mut self.problems, origin, file, why.line, why.reason);
    }

    fn family(&mut self, set: &SetFound, found: &FamilyFound) -> Family {
        let dir = set.dir.join(&found.name);
        let rel = format!("{}/{}", set.id, found.name);
        let mut family = Family { name: found.name.clone(), title: found.name.clone(), order: i64::MAX, shapes: Vec::new() };
        if found.meta.is_some() {
            match read_file(&dir, "family.toml", &mut self.left).and_then(|t| parse::family_file(&t)) {
                Ok(meta) => {
                    family.title = meta.title.unwrap_or(family.title);
                    family.order = meta.order.unwrap_or(family.order);
                }
                Err(why) => self.refuse(&set.origin, &format!("{rel}/family.toml"), why),
            }
        }
        for (stem, _) in &found.shapes {
            let file = format!("{stem}.toml");
            let at = format!("{rel}/{file}");
            match read_file(&dir, &file, &mut self.left).and_then(|t| parse::shape_file(&t, format!("{rel}/{stem}"))) {
                Ok(read) => {
                    for why in read.dropped {
                        self.refuse(&set.origin, &at, why);
                    }
                    family.shapes.push(read.shape);
                }
                Err(why) => self.refuse(&set.origin, &at, why),
            }
        }
        family.shapes.sort_by_cached_key(|s: &Shape| (s.name.to_lowercase(), s.id.clone()));
        family
    }

    fn set(&mut self, found: &SetFound) -> Option<Set> {
        let head = self.head(found)?;
        let mut families: Vec<Family> = found.families.iter().map(|f| self.family(found, f)).filter(|f| !f.shapes.is_empty()).collect();
        families.sort_by_cached_key(|f| (f.order, f.title.to_lowercase(), f.name.clone()));
        self.check_aliases(found, &families);
        Some(Set { families, ..head })
    }

    /// What `set.toml` says, without the families: no shape file is read.
    fn head(&mut self, found: &SetFound) -> Option<Set> {
        let at = format!("{}/set.toml", found.id);
        if found.meta.is_none() {
            note(&mut self.problems, &found.origin, &at, None, "is missing: the set is not listed");
            return None;
        }
        let meta = match read_file(&found.dir, "set.toml", &mut self.left).and_then(|t| parse::set_file(&t)) {
            Ok(meta) => meta,
            Err(why) => {
                self.refuse(&found.origin, &at, why);
                return None;
            }
        };
        let name = found.name.as_deref().map(parse::clean).unwrap_or(meta.name);
        Some(Set {
            origin: found.origin.clone(),
            id: found.id.clone(),
            name,
            version: meta.version,
            licence: meta.licence,
            source: meta.source,
            description: meta.description,
            maker: meta.maker,
            maker_url: meta.maker_url,
            notice: meta.notice,
            families: Vec::new(),
        })
    }

    /// A former id names one shape and is no id of a shape of the set (SHAPE-004).
    fn check_aliases(&mut self, set: &SetFound, families: &[Family]) {
        let shapes: Vec<&Shape> = families.iter().flat_map(|f| &f.shapes).collect();
        let ids: HashSet<&str> = shapes.iter().map(|s| s.id.as_str()).collect();
        let mut aliases: HashMap<&str, &str> = HashMap::new();
        for shape in shapes {
            for alias in &shape.aliases {
                let other = ids.get(alias.as_str()).copied().or_else(|| aliases.insert(alias, &shape.id));
                if let Some(other) = other.filter(|o| *o != shape.id) {
                    note(&mut self.problems, &set.origin, &format!("{}.toml", shape.id), None, format!("the former id {alias} is also {other}"));
                }
            }
        }
    }
}

/// Only who made each set (SHAPE-113): the `set.toml` of what [`scan`] found, with the same limits; a set whose file is refused
/// is not there.
pub fn makers(listing: Listing) -> Libraries {
    let mut reading = Reading { left: MAX_SHAPE_TOTAL_BYTES, problems: Vec::new() };
    let mut sets: Vec<Set> = listing.sets.iter().filter_map(|s| reading.head(s)).collect();
    sets.sort_by_cached_key(sort_key);
    Libraries::of(&Catalogue { sets, problems: Vec::new() })
}

fn sort_key(s: &Set) -> (Origin, String, String) {
    (s.origin.clone(), s.name.to_lowercase(), s.id.clone())
}

/// Read and check everything that [`scan`] found. A file that is refused is listed and hides no other (SHAPE-026).
pub fn read(listing: Listing) -> Catalogue {
    let mut reading = Reading { left: MAX_SHAPE_TOTAL_BYTES, problems: listing.problems };
    let mut sets: Vec<Set> = listing.sets.iter().filter_map(|s| reading.set(s)).collect();
    sets.sort_by_cached_key(sort_key);
    Catalogue { sets, problems: reading.problems }
}
