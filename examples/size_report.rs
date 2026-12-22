//! A report of what occupies the Linux release binary (BUILD-045, #697).
//!
//! `cargo run --example size_report -- --map FILE --version V --out docs/size-report.md
//! [--bin FILE] [--stripped FILE] [--dist FILE] [--deps FILE] [--helper-map NAME=FILE]
//! [--helper-dist NAME=FILE] [--root DIR] [--date YYYY-MM-DD]`, or `--list-programs --deps FILE`
//!
//! `scripts/size-report.sh` makes the input: it links the profile `size-report` with
//! `-Wl,-Map=FILE` (lld's linker map). The map lists every input section of every object that went
//! into the binary, so each loaded byte (not the symbol table, not debug sections) belongs to the
//! crate whose object holds it. Three things need more than that:
//!
//! - the objects of `shale` itself also hold the generic code of other crates that was
//!   monomorphised for Shale's types (`Vec<shale::X>::push`): a section is named after its symbol
//!   (`.text._R…`), so the symbol is demangled and the section goes to the crate of its path;
//! - the files that `include_bytes!` and `build.rs` (the user guide) embed are big `.rodata`
//!   blobs of exactly the size of the file: they get a slice of their own;
//! - the unwind tables (`.eh_frame`, …) and the strings the linker merges are slices of their own.
//!
//! The sections are grouped (`GROUPS`) for the pie chart. The report is written as Markdown with the
//! pie as `size-pie.svg`; `size-history.tsv` keeps one row per version (a rerun for a version
//! replaces its row) and `size-history.svg` charts it. The output has no timestamp: the same input
//! gives the same report. The program needs only `std`, `rustc-demangle` and `miniz_oxide` (the gzip size of the shipped program, `--dist`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[path = "report_common/mod.rs"]
mod report_common;
use report_common::{nice_scale, spaced, write_if_changed, xml_escape};

// the dependency graph and the table of heavy dependencies (BUILD-068)
#[path = "size_report/deps.rs"]
mod deps;
use deps::{heavy_text, parse_deps, DepGraph};

const USAGE: &str = "usage: cargo run --example size_report -- --map FILE --version V --out FILE [--bin FILE] [--stripped FILE] [--dist FILE] [--deps FILE] [--helper-map NAME=FILE] [--helper-dist NAME=FILE] [--root DIR] [--date YYYY-MM-DD]\n       cargo run --example size_report -- --list-programs --deps FILE\n\n  --map FILE       the linker map (lld) of the size-report build\n  --version V      the version this report is for (a row of the history, replaced by a rerun)\n  --out FILE       write the report to FILE, and size-pie.svg, size-history.tsv and size-history.svg next to it\n  --bin FILE       the linked binary, for its file size\n  --stripped FILE  the same binary stripped, for its file size\n  --dist FILE      the shipped program (profile dist), for its size and its gzip size (without it: not measured)\n  --deps FILE      the dependency graph (`cargo metadata --format-version 1 --locked --filter-platform x86_64-unknown-linux-gnu`): the heavy dependencies and the helper programs (without it: not measured)\n  --helper-map N=F the linker map of the helper program N (`shale-source-<id>`); repeatable, a helper without one is not measured\n  --helper-dist N=F the shipped helper program N (profile dist), for its size; repeatable\n  --list-programs  print `package<TAB>binary` of every helper program of the graph and stop\n  --root DIR       the checkout, for the files that are embedded (default: this one)\n  --date D         the date of this version (default: unknown)";

const PIE_NAME: &str = "size-pie.svg";
const HISTORY_SVG_NAME: &str = "size-history.svg";
const TSV_NAME: &str = "size-history.tsv";
/// The first line of the TSV; a file that starts otherwise is not read.
const TSV_HEAD: &str = "# size-history";

/// Embedded files below this size are not looked for: a section of a few bytes is as likely a
/// string as a file.
const MIN_EMBEDDED: u64 = 1024;
/// What `build.rs` leaves out of the bundled guide (`NOT_BUNDLED` there).
const NOT_BUNDLED: [&str; 3] = [".shale/state.json", ".shale/tag-words.json", ".trash"];
/// Output sections that hold the unwind tables.
const UNWIND: [&str; 3] = [".eh_frame", ".eh_frame_hdr", ".gcc_except_table"];
/// Output sections of the file that are not loaded into memory.
const NOT_LOADED: [&str; 4] = [".symtab", ".strtab", ".shstrtab", ".comment"];

// ---- the groups of the pie ----

/// The labels that are no crate: what the linker or this program makes out of a section.
const K_SHALE: &str = "shale";
const K_EMBEDDED: &str = "[embedded files]";
const K_STRINGS: &str = "[merged strings]";
const K_UNWIND: &str = "[unwind data]";
const K_LINKER: &str = "[linker tables]";
const K_PADDING: &str = "[alignment padding]";
const K_SYSTEM: &str = "[system objects]";

struct Group {
    name: &'static str,
    color: &'static str,
    /// Crate names, or a prefix with a trailing `*`.
    members: &'static [&'static str],
}

/// The slices of the pie, in the order of the legend. A crate that no group names is in the last,
/// "Other".
const GROUPS: [Group; 17] = [
    Group { name: "Shale", color: "#2563eb", members: &[K_SHALE, "shale_*"] },
    Group {
        name: "Rust std",
        color: "#64748b",
        members: &[
            "std",
            "core",
            "alloc",
            "proc_macro",
            "compiler_builtins",
            "panic_*",
            "unwind",
            "gimli",
            "object",
            "addr2line",
            "memchr",
            "miniz_oxide",
            "adler2",
            "rustc_demangle",
            "hashbrown",
            "std_detect",
            "cfg_if",
            "libc",
            "rustc_std_workspace_*",
        ],
    },
    // Matrix and Typst hold only the crates that are Matrix or Typst by their name; general crates they pull in
    // (`tokio`, `bytes`, `chrono`, `csv`, …) stay in the group they have without them, because they may be used
    // by something else any day. What Matrix or Typst really costs is in "Heavy dependencies" (BUILD-068).
    Group { name: "Matrix", color: "#0ea5e9", members: &["matrix_*", "ruma*", "vodozemac", "eyeball*", "growable_bloom_filter", "as_variant", "js_int", "js_option", "readlock*", "mime2ext"] },
    Group { name: "Typst", color: "#d946ef", members: &["typst*", "krilla*", "comemo", "wasmi*", "hypher", "lipsum", "codex", "chinese_number", "chinese_variant", "xmp_writer", "unicode_math_class"] },
    Group {
        name: "UI",
        color: "#16a34a",
        members: &["egui*", "eframe", "epaint*", "emath", "ecolor", "winit", "accesskit*", "arboard", "smithay*", "wayland*", "x11*", "calloop*", "xkbcommon*", "raw_window_handle", "cursor_icon", "rfd", "sctk*"],
    },
    Group { name: "GPU", color: "#9333ea", members: &["wgpu*", "naga", "glow", "ash", "gpu_*", "khronos*", "renderdoc_sys", "glutin*", "metal", "d3d12"] },
    Group {
        name: "Text and fonts",
        color: "#ea580c",
        members: &[
            "skrifa",
            "read_fonts",
            "harfrust",
            "fontique",
            "parley",
            "swash",
            "ttf_parser",
            "vello*",
            "fontdb",
            "rustybuzz",
            "glifo",
            "peniko",
            "kurbo",
            "font_types",
            "fearless_simd*",
            "linebender_resource_handle",
            "cosmic_text",
            "ab_glyph*",
            "unicode_bidi",
            "unicode_script",
            "unicode_segmentation",
        ],
    },
    Group { name: "PDF", color: "#dc2626", members: &["hayro*", "pdf_writer", "subsetter", "pic_scale", "moxcms", "flate2", "lopdf"] },
    Group {
        name: "Citations and Unicode data",
        color: "#0891b2",
        members: &["hayagriva", "citationberg", "icu*", "biblatex", "unic*", "tinystr", "zerovec*", "litemap", "writeable", "yoke*", "zerofrom*", "potential_utf", "unscanny", "serde_yaml*", "saphyr*", "arraydeque"],
    },
    Group { name: "SQLite", color: "#ca8a04", members: &["libsqlite3_sys", "rusqlite", "libsqlite3*"] },
    Group { name: "TLS and crypto", color: "#db2777", members: &["rustls*", "webpki*", "aws*", "untrusted", "subtle", "zeroize", "sha*", "hmac", "aes*", "chacha*", "x509*", "rcgen"] },
    Group { name: "D-Bus", color: "#4f46e5", members: &["zbus*", "zvariant*", "enumflags2*", "serde_repr", "event_listener*", "async_*", "futures_*"] },
    Group { name: "Syntax highlighting", color: "#65a30d", members: &["syntect", "two_face", "fancy_regex", "onig*", "plist", "yaml_rust2"] },
    Group { name: "Images, audio and regex", color: "#0d9488", members: &["image*", "exif", "mutate_once", "png", "zune*", "jpeg*", "gif", "webp*", "tiff", "symphonia*", "rubato", "regex*", "aho_corasick"] },
    Group { name: "Embedded files", color: "#b45309", members: &[K_EMBEDDED] },
    Group { name: "Strings and unwind data", color: "#7c3aed", members: &[K_STRINGS, K_UNWIND] },
    Group { name: "Other", color: "#94a3b8", members: &[] },
];

/// The index of the group `key` (a crate name or one of the `K_` labels) belongs to; the crate of the
/// program itself (`root`: `shale`, or `shale_source_zammad` in a helper) is always the first, "Shale".
fn group_of(key: &str, root: &str) -> usize {
    if key == root {
        return 0;
    }
    let hit = |m: &str| m.strip_suffix('*').map_or(m == key, |prefix| key.starts_with(prefix));
    GROUPS.iter().position(|g| g.members.iter().any(|m| hit(m))).unwrap_or(GROUPS.len() - 1)
}

// ---- the linker map ----

/// One input section of the map: the part of an object that the linker put into an output section.
#[derive(Debug, Clone, PartialEq)]
struct InSection {
    /// The output section it is in (`.text`).
    out: String,
    /// The object, as the map writes it: a path, or `<path>.rlib(<member>)`, or `<internal>`.
    object: String,
    /// `.rodata..Lanon.<hash>.3`, `.text._R…`.
    name: String,
    size: u64,
}

/// The sections of the map: the output sections with their sizes, and the input sections in them.
#[derive(Debug, Default, PartialEq)]
struct MapData {
    outs: Vec<(String, u64)>,
    ins: Vec<InSection>,
}

/// The columns of a map line: the size and what is left of the line (the text, and the number of
/// spaces before it, which says whether it is an output section, an input section or a symbol).
/// `None` for the header and anything else that is not a line of the table.
fn split_line(line: &str) -> Option<(u64, usize, &str)> {
    let mut rest = line.trim_start();
    let mut size = 0;
    for column in 0..4 {
        rest = rest.trim_start();
        let end = rest.find(' ')?;
        let token = &rest[..end];
        match column {
            0 | 1 => {
                u64::from_str_radix(token, 16).ok()?;
            }
            2 => size = u64::from_str_radix(token, 16).ok()?,
            _ => {
                token.parse::<u32>().ok()?;
            }
        }
        rest = &rest[end..];
    }
    let text = rest.trim_start();
    Some((size, rest.len() - text.len(), text))
}

/// Reads lld's map: `VMA LMA Size Align Out In Symbol`. The text of an output section starts one
/// space after the alignment, that of an input section eight further, that of a symbol again eight.
/// The symbols are not read: a section holds the symbol that it is named after.
fn parse_map<'a>(lines: impl Iterator<Item = &'a str>) -> Result<MapData, String> {
    let mut map = MapData::default();
    let mut other = None;
    for line in lines {
        other = other.or_else(|| other_linker(line));
        let Some((size, spaces, text)) = split_line(line) else { continue };
        if spaces <= 4 {
            map.outs.push((text.to_string(), size));
        } else if spaces <= 12 {
            let Some(out) = map.outs.last().map(|(name, _)| name.clone()) else { continue };
            let Some(cut) = text.rfind(":(") else { continue };
            let name = text[cut + 2..].strip_suffix(')').unwrap_or(&text[cut + 2..]);
            map.ins.push(InSection { out, object: text[..cut].to_string(), name: name.to_string(), size });
        }
    }
    if map.outs.is_empty() || map.ins.is_empty() {
        let hint = other
            .map(|name| format!(" The map was written by {name}, not lld: RUSTFLAGS or a `[target.*] rustflags` of ~/.cargo/config.toml set it; scripts/size-report.sh links with lld itself since #1235, so run the report through it"))
            .unwrap_or_default();
        return Err(format!("the map has no sections: is it an lld map (`-Wl,-Map=FILE`)?{hint}"));
    }
    Ok(map)
}

/// The linker of a map line that is not lld's (BUILD-045, #1235): mold's header is
/// `VMA Size Align Out In Symbol` (lld's has an `LMA` column, too), GNU ld's map has a "Memory
/// Configuration" or "Linker script and memory map" part.
fn other_linker(line: &str) -> Option<&'static str> {
    if line.split_whitespace().eq(["VMA", "Size", "Align", "Out", "In", "Symbol"]) {
        Some("mold")
    } else if line.contains("Linker script and memory map") || line.contains("Memory Configuration") {
        Some("GNU ld")
    } else {
        None
    }
}

/// Does the output section go into memory? The symbol table, the string table and the debug
/// sections only take room in the file.
fn is_loaded(out: &str) -> bool {
    !(NOT_LOADED.contains(&out) || out.starts_with(".debug") || out.starts_with(".zdebug"))
}

// ---- who owns a section ----

/// The crate of an object of the map, or the label of what it is: `libegui-<hash>.rlib(…)` is
/// `egui`, the objects of the program itself are `root` (`shale`; the crate of the binary of a helper), `<internal>` is made by the linker, the
/// start files and the like are system objects.
fn crate_of_object(object: &str, root: &str) -> String {
    if object == "<internal>" {
        return K_LINKER.into();
    }
    let file = object.split('(').next().unwrap_or(object);
    let base = file.rsplit('/').next().unwrap_or(file);
    if base.strip_prefix(root).is_some_and(|rest| rest.starts_with('.')) {
        return root.into();
    }
    if let Some(lib) = base.strip_prefix("lib") {
        if let Some(stem) = lib.strip_suffix(".rlib") {
            // `egui-0123456789abcdef`: the hash is after the last dash, crate names have none
            return stem.rsplit_once('-').map_or(stem, |(name, _)| name).to_string();
        }
        if let Some(stem) = lib.strip_suffix(".a") {
            // C code built by a crate's build script: `libsqlite3.a`, `libring_core_0_17_14_.a`
            return stem.to_string();
        }
    }
    K_SYSTEM.into()
}

/// The mangled symbol that a section is named after (`.text._RNv…`, `.rodata._ZN…`), without the
/// `.llvm.<n>` the linker adds to local names. Sections of anything but Rust items have none.
fn section_symbol(name: &str) -> Option<&str> {
    let at = name.find("._R").or_else(|| name.find("._ZN"))? + 1;
    let symbol = &name[at..];
    Some(symbol.split(".llvm.").next().unwrap_or(symbol))
}

/// The crate a path like `core::ptr::drop_glue::<shale::X>` or `<alloc::vec::Vec<T>>::push`
/// starts with: the first name in it, after the `<`, `&`, `(` and the like.
fn crate_of_path(path: &str) -> Option<String> {
    let name: String = path.chars().skip_while(|c| !c.is_alphanumeric() && *c != '_').take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    // a type that is no path (`dyn Trait`, `mut`, `const`) leaves the next word
    let name = match name.as_str() {
        "dyn" | "mut" | "const" | "unsafe" | "extern" | "fn" | "impl" => return crate_of_path(path.split_once(' ')?.1),
        _ => name,
    };
    (!name.is_empty()).then_some(name)
}

/// The crate of a section named after a Rust symbol; `None` when it has no symbol or it does not
/// demangle.
fn crate_of_symbol(section: &str) -> Option<String> {
    let symbol = rustc_demangle::try_demangle(section_symbol(section)?).ok()?;
    crate_of_path(&format!("{symbol:#}"))
}

/// The sizes of the files that the program embeds: the user guide (`docs/userguide`, what
/// `build.rs` bundles) and the targets of `include_bytes!` in `src/`. A file below `MIN_EMBEDDED`
/// is left out.
fn embedded_sizes(root: &Path) -> Result<BTreeSet<u64>, String> {
    let mut sizes = BTreeSet::new();
    let mut add = |path: &Path| -> Result<(), String> {
        let len = fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?.len();
        if len >= MIN_EMBEDDED {
            sizes.insert(len);
        }
        Ok(())
    };
    let guide = root.join("docs/userguide");
    let mut todo = vec![guide.clone()];
    while let Some(dir) = todo.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            let rel = path.strip_prefix(&guide).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            if NOT_BUNDLED.contains(&rel.as_str()) {
                continue;
            }
            if path.is_dir() {
                todo.push(path);
            } else {
                add(&path)?;
            }
        }
    }
    let mut todo = vec![root.join("src")];
    while let Some(dir) = todo.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                todo.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
                for piece in text.split("include_bytes!(\"").skip(1) {
                    let target = dir.join(piece.split('"').next().unwrap_or(""));
                    if target.is_file() {
                        add(&target)?;
                    }
                }
            }
        }
    }
    Ok(sizes)
}

/// What the sections of a map add up to.
#[derive(Debug, Default, PartialEq)]
struct Totals {
    /// The loaded bytes: the sizes of the output sections.
    loaded: u64,
    /// By crate or label.
    keys: BTreeMap<String, u64>,
    /// By output section.
    outs: BTreeMap<String, u64>,
    /// The crate of the program itself, the owner of the objects that are no rlib (`shale`).
    root: String,
    /// The bytes in the objects of `shale` itself, and how many of them were generic code of other
    /// crates (moved to them by their symbol).
    shale_objects: u64,
    moved: u64,
}

/// Attributes every loaded byte: input sections to a crate or label, the rest of an output section
/// (alignment between its input sections) to `K_PADDING`.
fn totals(map: &MapData, embedded: &BTreeSet<u64>, root: &str) -> Totals {
    let mut t = Totals { root: root.to_string(), ..Totals::default() };
    let mut in_sum: BTreeMap<&str, u64> = BTreeMap::new();
    for s in map.ins.iter().filter(|s| is_loaded(&s.out)) {
        *in_sum.entry(&s.out).or_default() += s.size;
        let owner = crate_of_object(&s.object, root);
        let key = if UNWIND.contains(&s.out.as_str()) {
            K_UNWIND.to_string()
        } else if owner == K_LINKER && s.name.starts_with(".rodata.") && (s.name.contains(".str") || s.name.contains(".cst")) {
            K_STRINGS.to_string()
        } else if owner != root {
            owner
        } else {
            t.shale_objects += s.size;
            if s.name.starts_with(".rodata") && embedded.contains(&s.size) {
                K_EMBEDDED.to_string()
            } else {
                let by_symbol = crate_of_symbol(&s.name).unwrap_or_else(|| root.to_string());
                if by_symbol != root {
                    t.moved += s.size;
                }
                by_symbol
            }
        };
        *t.keys.entry(key).or_default() += s.size;
    }
    for (name, size) in map.outs.iter().filter(|(name, _)| is_loaded(name)) {
        t.loaded += size;
        *t.outs.entry(name.clone()).or_default() += size;
        let padding = size.saturating_sub(in_sum.get(name.as_str()).copied().unwrap_or(0));
        if padding > 0 {
            *t.keys.entry(K_PADDING.into()).or_default() += padding;
        }
    }
    t
}

/// The bytes per group, in the order of `GROUPS`.
fn group_sizes(keys: &BTreeMap<String, u64>, root: &str) -> Vec<u64> {
    let mut sizes = vec![0; GROUPS.len()];
    for (key, size) in keys {
        sizes[group_of(key, root)] += size;
    }
    sizes
}

/// Biggest first, then by name.
fn by_size(map: &BTreeMap<String, u64>) -> Vec<(String, u64)> {
    let mut rows: Vec<(String, u64)> = map.iter().map(|(k, v)| (k.clone(), *v)).collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

// ---- the history ----

/// The goal for the shipped program (#1118): 100 MB, decimal, unpacked, Linux x86-64.
const GOAL_BYTES: u64 = 100_000_000;
/// The history columns of the shipped program; rows from before them (or a run without the build)
/// have none.
const COL_SHIPPED: &str = "Shipped";
const COL_SHIPPED_GZ: &str = "Shipped, compressed";

/// The shipped program (profile `dist`): its file size and the size of its gzip file.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shipped {
    bytes: u64,
    gzip: u64,
}

/// The numbers of one version.
#[derive(Debug, Clone, PartialEq)]
struct HistRow {
    version: String,
    date: String,
    total: u64,
    /// In the order of `GROUPS`.
    groups: Vec<u64>,
    /// Unpacked and compressed size of the shipped program; `None` when it was not measured.
    shipped: Option<Shipped>,
}

/// The text of `size-history.tsv`: a marker line, a header (version, date, total, the groups) and
/// a line per version.
fn tsv_text(rows: &[HistRow]) -> String {
    let mut out = format!("{TSV_HEAD}\nversion\tdate\ttotal");
    for g in &GROUPS {
        let _ = write!(out, "\t{}", g.name);
    }
    let _ = writeln!(out, "\t{COL_SHIPPED}\t{COL_SHIPPED_GZ}");
    for r in rows {
        let _ = write!(out, "{}\t{}\t{}", r.version, r.date, r.total);
        for n in &r.groups {
            let _ = write!(out, "\t{n}");
        }
        match r.shipped {
            Some(s) => {
                let _ = writeln!(out, "\t{}\t{}", s.bytes, s.gzip);
            }
            None => out += "\t\t\n",
        }
    }
    out
}

/// The rows of a `size-history.tsv`. The columns are found by the names in the header, so a group
/// that was added or renamed later does not break the old rows (it reads as 0, a column that no
/// group has any more is left out); the columns of the shipped program may be missing or empty
/// (not measured); `None` for a file that is not one.
fn parse_tsv(text: &str) -> Option<Vec<HistRow>> {
    let mut lines = text.lines();
    if lines.next()? != TSV_HEAD {
        return None;
    }
    let header: Vec<&str> = lines.next()?.split('\t').collect();
    if header.get(..3)? != ["version", "date", "total"] {
        return None;
    }
    let mut rows = Vec::new();
    for line in lines {
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != header.len() {
            return None;
        }
        let mut groups = vec![0; GROUPS.len()];
        let (mut bytes, mut gzip) = (None, None);
        for (name, cell) in header.iter().zip(&cells).skip(3) {
            if let Some(at) = GROUPS.iter().position(|g| g.name == *name) {
                groups[at] = cell.parse().ok()?;
            } else if *name == COL_SHIPPED || *name == COL_SHIPPED_GZ {
                let n = if cell.is_empty() { None } else { Some(cell.parse::<u64>().ok()?) };
                if *name == COL_SHIPPED {
                    bytes = n
                } else {
                    gzip = n
                }
            }
        }
        let shipped = bytes.zip(gzip).map(|(bytes, gzip)| Shipped { bytes, gzip });
        rows.push(HistRow { version: cells[0].into(), date: cells[1].into(), total: cells[2].parse().ok()?, groups, shipped });
    }
    Some(rows)
}

/// `rows` with `row` in place of the one of the same version, or after them when there is none.
fn with_row(mut rows: Vec<HistRow>, row: HistRow) -> Vec<HistRow> {
    match rows.iter().position(|r| r.version == row.version) {
        Some(at) => rows[at] = row,
        None => rows.push(row),
    }
    rows
}

// ---- the history of the helper programs ----

const PROGRAMS_TSV_NAME: &str = "size-programs.tsv";
/// The first line of `size-programs.tsv`; a file that starts otherwise is not read.
const PROGRAMS_TSV_HEAD: &str = "# size-programs";

/// What one helper program measured at one version: its shipped size and its total in the map (each
/// empty when it was not measured). `size-history.tsv` keeps `shale` itself, this file any number of
/// helpers (BUILD-069).
#[derive(Debug, Clone, PartialEq)]
struct ProgRow {
    version: String,
    program: String,
    shipped: Option<Shipped>,
    loaded: Option<u64>,
}

fn programs_tsv_text(rows: &[ProgRow]) -> String {
    let mut out = format!("{PROGRAMS_TSV_HEAD}\nversion\tprogram\tunpacked\tcompressed\tloaded\n");
    for r in rows {
        let (a, b) = r.shipped.map_or((String::new(), String::new()), |s| (s.bytes.to_string(), s.gzip.to_string()));
        let l = r.loaded.map_or(String::new(), |n| n.to_string());
        let _ = writeln!(out, "{}\t{}\t{a}\t{b}\t{l}", r.version, r.program);
    }
    out
}

/// The rows of a `size-programs.tsv`; the columns are found by their names, so a file with fewer of them
/// reads as not measured; `None` for a file that is not one.
fn parse_programs_tsv(text: &str) -> Option<Vec<ProgRow>> {
    let mut lines = text.lines();
    if lines.next()? != PROGRAMS_TSV_HEAD {
        return None;
    }
    let header: Vec<&str> = lines.next()?.split('\t').collect();
    if header.get(..2)? != ["version", "program"] {
        return None;
    }
    let col = |name: &str| header.iter().position(|h| *h == name);
    let (unpacked, compressed, loaded) = (col("unpacked"), col("compressed"), col("loaded"));
    let mut rows = Vec::new();
    for line in lines.filter(|l| !l.is_empty()) {
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() != header.len() {
            return None;
        }
        let num = |c: Option<usize>| -> Option<Option<u64>> {
            match c {
                None => Some(None),
                Some(i) if cells[i].is_empty() => Some(None),
                Some(i) => cells[i].parse::<u64>().ok().map(Some),
            }
        };
        let (bytes, gzip) = (num(unpacked)?, num(compressed)?);
        rows.push(ProgRow { version: cells[0].into(), program: cells[1].into(), shipped: bytes.zip(gzip).map(|(bytes, gzip)| Shipped { bytes, gzip }), loaded: num(loaded)? });
    }
    Some(rows)
}

/// `rows` with the rows of `version` replaced by `new` (a rerun for a version replaces them all).
fn with_programs(mut rows: Vec<ProgRow>, version: &str, new: Vec<ProgRow>) -> Vec<ProgRow> {
    rows.retain(|r| r.version != version);
    rows.extend(new);
    rows
}

// ---- the text ----

/// `91.25 MiB`, `812.0 KiB`, `12 B`.
fn size_text(n: u64) -> String {
    const KIB: f64 = 1024.0;
    let f = n as f64;
    if f >= KIB * KIB {
        format!("{:.2} MiB", f / (KIB * KIB))
    } else if f >= KIB {
        format!("{:.1} KiB", f / KIB)
    } else {
        format!("{n} B")
    }
}

/// `95.71 MB` (decimal, as the goal is stated).
fn mb_text(n: u64) -> String {
    format!("{:.2} MB", n as f64 / 1e6)
}

/// `95.71 MB (91.28 MiB)`.
fn both_text(n: u64) -> String {
    format!("{} ({})", mb_text(n), size_text(n))
}

/// The verdict on the goal of 100 MB: met, or by how much it is missed.
fn goal_text(bytes: u64) -> String {
    if bytes <= GOAL_BYTES {
        format!("goal met ({} below the goal of {})", mb_text(GOAL_BYTES - bytes), mb_text(GOAL_BYTES))
    } else {
        format!("{} above the goal of {}", mb_text(bytes - GOAL_BYTES), mb_text(GOAL_BYTES))
    }
}

/// The size of the gzip file of `data` at the best level of miniz_oxide: the deflate stream plus
/// the 18 bytes of the gzip header and trailer. An estimate: `gzip -9` can differ by a fraction of
/// a percent, a download is compressed by whatever the host uses.
fn gzip_size(data: &[u8]) -> u64 {
    miniz_oxide::deflate::compress_to_vec(data, 9).len() as u64 + 18
}

/// `12.3%`.
fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "0.0%".into();
    }
    format!("{:.1}%", part as f64 * 100.0 / whole as f64)
}

/// What the report is made of.
struct Report {
    version: String,
    date: Option<String>,
    totals: Totals,
    /// The file size of the measured binary and of the stripped one.
    bin_size: Option<u64>,
    stripped_size: Option<u64>,
    /// The shipped program (profile `dist`); `None` when it was not measured.
    shipped: Option<Shipped>,
    history: Vec<HistRow>,
    /// The dependency graph of the build; `None` without `--deps`.
    deps: Option<DepGraph>,
    /// The helper programs (BUILD-069), by name.
    programs: Vec<Program>,
    /// What the helpers measured at every version.
    program_history: Vec<ProgRow>,
}

/// A helper program of an add-on, `shale-source-<id>` (EXT-106).
struct Program {
    name: String,
    /// Its package in the dependency graph, when the graph is known.
    id: Option<String>,
    /// From its own linker map; `None`: not measured.
    totals: Option<Totals>,
    /// The shipped build (profile `dist`); `None`: not measured.
    shipped: Option<Shipped>,
}

const TOP_CRATES: usize = 25;
/// The heavy dependencies of `shale` are listed from this "only with it" size on, crates of a helper from
/// `HELPER_MIN` on.
const MIN_HEAVY: u64 = 512 * 1024;
const HELPER_MIN: u64 = 100 * 1024;

/// The crate of the binary of a program: `shale-source-zammad` is `shale_source_zammad`.
fn crate_name(program: &str) -> String {
    program.replace('-', "_")
}

/// `1.20 MB below the 100 MB of the goal`, as a plain number and no verdict.
fn against_goal(bytes: u64) -> String {
    if bytes <= GOAL_BYTES {
        format!("{} below the 100 MB of the goal", mb_text(GOAL_BYTES - bytes))
    } else {
        format!("{} above the 100 MB of the goal", mb_text(bytes - GOAL_BYTES))
    }
}

/// The section "The shipped programs": `shale` against the goal, and with helper programs a table of all of
/// them and what they come to together.
fn shipped_section(r: &Report) -> String {
    let mut out = String::from("## The shipped programs\n\nWhat people download is the profile `dist` (fat LTO, one codegen unit, stripped), built as `.github/workflows/build.yml` does (`cargo build --profile dist --locked`: `shale`, and next to it the helper programs of the add-ons, `shale-source-<id>`, EXT-106). The goal is a Linux x86-64 program of less than 100 MB (100 000 000 bytes) unpacked; #1118 states it for `shale` alone, so the verdict is about `shale`. The report only informs; it stops no tag.\n\n");
    match r.shipped {
        Some(s) => {
            let _ = write!(out, "| | Bytes | MB | MiB |\n|---|---:|---:|---:|\n| Unpacked (`target/dist/shale`) | {} | {} | {} |\n| Compressed (gzip, estimate) | {} | {} | {} |\n| Goal | {} | {} | {} |\n\nVerdict: **{}**. The compressed size is the deflate stream of miniz_oxide at level 9 plus the 18 bytes of the gzip framing, so it can differ from `gzip -9` by a fraction of a percent.\n", spaced(s.bytes as usize), mb_text(s.bytes), size_text(s.bytes), spaced(s.gzip as usize), mb_text(s.gzip), size_text(s.gzip), spaced(GOAL_BYTES as usize), mb_text(GOAL_BYTES), size_text(GOAL_BYTES), goal_text(s.bytes));
        }
        None => out += "Not measured: this run had no `dist` build (`scripts/size-report.sh --no-dist`).\n",
    }
    if r.programs.is_empty() {
        return out;
    }
    out += "\n| Program | Unpacked | Compressed (gzip, estimate) |\n|---|---:|---:|\n";
    let mut all: Vec<(&str, Option<Shipped>)> = vec![("shale", r.shipped)];
    all.extend(r.programs.iter().map(|p| (p.name.as_str(), p.shipped)));
    for (name, shipped) in &all {
        match shipped {
            Some(s) => {
                let _ = writeln!(out, "| `{name}` | {} | {} |", both_text(s.bytes), both_text(s.gzip));
            }
            None => {
                let _ = writeln!(out, "| `{name}` | not measured | not measured |");
            }
        }
    }
    let (bytes, gzip) = all.iter().filter_map(|(_, s)| *s).fold((0, 0), |(a, b), s| (a + s.bytes, b + s.gzip));
    let _ = writeln!(out, "| **all together** | **{}** | {} |", both_text(bytes), both_text(gzip));
    let missing: Vec<String> = all.iter().filter(|(_, s)| s.is_none()).map(|(n, _)| format!("`{n}`")).collect();
    let note = if missing.is_empty() { String::new() } else { format!(" (without {}: not measured)", missing.join(", ")) };
    let _ = writeln!(
        out,
        "\nAll programs together are {}{note}: {}. The goal is about `shale` alone, so this is a plain number and no verdict; it shows what the split into helper programs costs as more add-ons move out.",
        mb_text(bytes),
        against_goal(bytes)
    );
    out
}

/// The name of group `i` in a table of the program with the crate `root`: the first group is the
/// program itself.
fn group_label(i: usize, root: &str) -> String {
    if i == 0 && root != K_SHALE {
        format!("Own code (`{root}` and the crates of Shale)")
    } else {
        GROUPS[i].name.to_string()
    }
}

/// The section of a helper program: its total, groups, biggest crates and heavy dependencies, from its
/// own linker map.
fn program_section(r: &Report, p: &Program) -> String {
    let mut out = format!("\n## The helper program `{}`\n\n", p.name);
    let Some(t) = &p.totals else {
        let _ = writeln!(out, "Not measured: this run had no linker map of this program (`scripts/size-report.sh` builds it with `cargo rustc --profile size-report --locked -p <package> --bin {} -- -C link-arg=-Wl,-Map=…`).", p.name);
        return out;
    };
    let _ = write!(
        out,
        "The build of the profile `size-report` of this helper is **{}** loaded (`{}` bytes). Its own code is shown as `{}` (the objects of its binary and generic code of other crates that was monomorphised for it). Crates from {} up:\n\n",
        size_text(t.loaded),
        spaced(t.loaded as usize),
        t.root,
        size_text(HELPER_MIN)
    );
    let groups = group_sizes(&t.keys, &t.root);
    let mut order: Vec<usize> = (0..GROUPS.len()).filter(|&i| groups[i] > 0).collect();
    order.sort_by(|&a, &b| groups[b].cmp(&groups[a]).then(a.cmp(&b)));
    out += "| Group | Size | Share |\n|---|---:|---:|\n";
    for i in order {
        let _ = writeln!(out, "| {} | {} | {} |", group_label(i, &t.root), size_text(groups[i]), percent(groups[i], t.loaded));
    }
    out += "\n| Crate | Size | Share | Group |\n|---|---:|---:|---|\n";
    for (key, size) in by_size(&t.keys).into_iter().filter(|(_, size)| *size >= HELPER_MIN) {
        let _ = writeln!(out, "| `{key}` | {} | {} | {} |", size_text(size), percent(size, t.loaded), group_label(group_of(&key, &t.root), &t.root));
    }
    out.push('\n');
    out += &heavy_text("###", r.deps.as_ref().zip(p.id.as_deref()), &t.keys, HELPER_MIN, false);
    out
}

/// A crate shared by several programs: its name, the bytes it has in each program,
/// the bytes together, and the bytes carried more than once.
type SharedRow<'a> = (&'a str, Vec<(&'a str, u64)>, u64, u64);

/// The section "Carried by several programs": the crates that are in two or more of the programs, with
/// the bytes in each and what is there more than once. Needs the maps of at least two programs.
fn carried_section(r: &Report) -> String {
    let mut out = String::from("\n## Carried by several programs\n\nA crate that two programs both use is linked into both (`std`, `serde_json`, `tokio`, …): that is the price of splitting `shale` into helper programs, and it grows with every add-on that moves out. From the maps of the programs (the build without LTO, which keeps more than the shipped programs do); the crates of a program's own code are left out.\n\n");
    let mut all: Vec<(&str, &Totals)> = vec![("shale", &r.totals)];
    all.extend(r.programs.iter().filter_map(|p| p.totals.as_ref().map(|t| (p.name.as_str(), t))));
    if all.len() < 2 {
        out += "Fewer than two programs were measured, so there is nothing to compare.\n";
        return out;
    }
    let mut by: BTreeMap<&str, Vec<(&str, u64)>> = BTreeMap::new();
    for (name, t) in &all {
        for (key, bytes) in &t.keys {
            if !key.starts_with('[') && *key != t.root {
                by.entry(key.as_str()).or_default().push((*name, *bytes));
            }
        }
    }
    let mut rows: Vec<SharedRow> = Vec::new();
    for (key, list) in by {
        if list.len() >= 2 {
            let together: u64 = list.iter().map(|x| x.1).sum();
            let most = list.iter().map(|x| x.1).max().unwrap_or(0);
            rows.push((key, list, together, together - most));
        }
    }
    rows.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.0.cmp(b.0)));
    let more: u64 = rows.iter().map(|x| x.3).sum();
    let _ = writeln!(out, "{} crates are in two or more programs; **{}** of them is there more than once (what one program holding each crate once would save). From {} up:\n", rows.len(), size_text(more), size_text(HELPER_MIN));
    out += "| Crate | In each program | Together | More than once |\n|---|---|---:|---:|\n";
    for (key, list, together, extra) in rows.iter().filter(|x| x.3 >= HELPER_MIN) {
        let each = list.iter().map(|(n, b)| format!("`{n}` {}", size_text(*b))).collect::<Vec<String>>().join(", ");
        let _ = writeln!(out, "| `{key}` | {each} | {} | {} |", size_text(*together), size_text(*extra));
    }
    out
}

fn render(r: &Report) -> String {
    let t = &r.totals;
    let groups = group_sizes(&t.keys, &t.root);
    let date = r.date.as_deref().map_or(String::new(), |d| format!(" ({d})"));
    let mut out = format!("# Binary size report\n\nWhat occupies the Linux x86-64 release binary of Shale **{}**{date}: **{}** loaded (`{}` bytes). This is the build of the profile `size-report`, which keeps the symbols and has no LTO, so that every byte can be attributed to a crate (see [how it is made](#how-it-is-made-and-what-to-keep-in-mind)).", r.version, size_text(t.loaded), spaced(t.loaded as usize));
    if let Some(bin) = r.bin_size {
        let _ = write!(out, " The file is {}", size_text(bin));
        if let Some(stripped) = r.stripped_size {
            let _ = write!(out, ", {} stripped", size_text(stripped));
        }
        out.push('.');
    }
    match r.shipped {
        Some(s) => {
            let _ = write!(
                out,
                " The program that is shipped (profile `dist`: fat LTO, stripped) is **{}** unpacked and {} gzip-compressed: {} (see [the shipped programs](#the-shipped-programs)).\n\n",
                both_text(s.bytes),
                both_text(s.gzip),
                goal_text(s.bytes)
            );
        }
        None => out += " The program that is shipped (profile `dist`: fat LTO, stripped) is smaller than this; it was not measured in this run.\n\n",
    }
    out += &shipped_section(r);
    let _ = write!(out, "\n[![Size by group of crates]({PIE_NAME})]({PIE_NAME})\n\nThe picture opens the SVG file, where hovering a slice shows its size.\n\n## By group\n\n| Group | Size | Share |\n|---|---:|---:|\n");
    let mut order: Vec<usize> = (0..GROUPS.len()).filter(|&i| groups[i] > 0).collect();
    order.sort_by(|&a, &b| groups[b].cmp(&groups[a]).then(a.cmp(&b)));
    for i in order {
        let _ = writeln!(out, "| {} | {} | {} |", GROUPS[i].name, size_text(groups[i]), percent(groups[i], t.loaded));
    }
    out.push('\n');
    out += &heavy_text("##", r.deps.as_ref().map(|g| (g, g.root.as_str())), &t.keys, MIN_HEAVY, true);
    let _ = write!(out, "\n## The {TOP_CRATES} biggest crates\n\nNames in brackets are no crates: what the linker makes (`[linker tables]`, `[merged strings]`), the unwind tables, files that are embedded, padding to the alignment of a section.\n\n| Crate | Size | Share | Group |\n|---|---:|---:|---|\n");
    for (key, size) in by_size(&t.keys).into_iter().take(TOP_CRATES) {
        let _ = writeln!(out, "| `{key}` | {} | {} | {} |", size_text(size), percent(size, t.loaded), GROUPS[group_of(&key, &t.root)].name);
    }
    out += "\n## By section of the file\n\n| Section | Size | Share |\n|---|---:|---:|\n";
    for (name, size) in by_size(&t.outs).into_iter().filter(|(_, size)| *size >= 1024) {
        let _ = writeln!(out, "| `{name}` | {} | {} |", size_text(size), percent(size, t.loaded));
    }
    for p in &r.programs {
        out += &program_section(r, p);
    }
    out += &carried_section(r);
    out += "\n## History\n\n";
    if r.history.is_empty() {
        out += "There is no history yet.\n";
    } else {
        let _ = write!(out, "[![Size per version]({HISTORY_SVG_NAME})]({HISTORY_SVG_NAME})\n\nOne column per version (a check tag `X.Y.Z-rc.N` or a release), stacked by group (the chart is of the `size-report` build of `shale` alone; `Shipped` and `Shipped, compressed` are the `dist` program `shale`, `Helpers` the helper programs together and `All together` the sum, – where it was not measured); the numbers are in `{TSV_NAME}` and, for the helpers, `{PROGRAMS_TSV_NAME}`. Rows from before the groups `Matrix` and `Typst` have no value for them: their crates were in `Other` then. The two groups hold only the crates that are Matrix or Typst by name; what they really cost is in [Heavy dependencies](#heavy-dependencies), worked out from the dependency graph. A version is measured when its tag is made, so the report of a tag is in the tag's own commit.\n\n<details>\n<summary>Numbers per version</summary>\n\n");
        let shown: Vec<usize> = (0..GROUPS.len()).filter(|&i| r.history.iter().any(|h| h.groups[i] > 0)).collect();
        let _ = write!(out, "| Version | Date | Total | {COL_SHIPPED} | {COL_SHIPPED_GZ} | Helpers | All together |");
        for &i in &shown {
            let _ = write!(out, " {} |", GROUPS[i].name);
        }
        out += "\n|---|---|---:|---:|---:|---:|---:|";
        out += &"---:|".repeat(shown.len());
        out.push('\n');
        for h in r.history.iter().rev() {
            let (a, b) = h.shipped.map_or(("–".to_string(), "–".to_string()), |s| (size_text(s.bytes), size_text(s.gzip)));
            let helpers: Vec<u64> = r.program_history.iter().filter(|p| p.version == h.version).filter_map(|p| p.shipped.map(|s| s.bytes)).collect();
            let helpers_cell = if helpers.is_empty() { "–".to_string() } else { size_text(helpers.iter().sum()) };
            let all_cell = h.shipped.map_or("–".to_string(), |s| size_text(s.bytes + helpers.iter().sum::<u64>()));
            let _ = write!(out, "| {} | {} | {} | {a} | {b} | {helpers_cell} | {all_cell} |", h.version, h.date, size_text(h.total));
            for &i in &shown {
                let _ = write!(out, " {} |", size_text(h.groups[i]));
            }
            out.push('\n');
        }
        out += "\n</details>\n";
    }
    let _ = write!(
        out,
        "\n## How it is made and what to keep in mind\n\n\
`scripts/size-report.sh` builds `cargo rustc --profile size-report --locked --bin shale -- -C link-arg=-Wl,-Map=…` and `examples/size_report.rs` reads the map of the linker (lld). `scripts/make-tag.sh` and `scripts/make-release.sh` run it for every tag (not for every landing), before the version commit.\n\n\
- **Only what is loaded counts**: the sections that are in memory when the program runs (`.text`, `.rodata`, `.eh_frame`, …). The symbol table, the string table and debug sections take room in the file only, and are left out.\n\
- **Linux only, no LTO.** The size of macOS and Windows builds is not measured. With fat LTO all crates become one object and nothing can be told apart, so this is the build without it, with the symbols; the shipped binary is smaller. The shares are what to look at, not the sizes.\n\
- **Generic code is moved to the crate it comes from.** The objects of `shale` hold {} of the loaded bytes, {} of which are code of other crates that was monomorphised for Shale's types (`Vec<shale::X>::push`, `drop_glue`): a section is named after its symbol, and the crate of the symbol's path gets it. Where a symbol does not tell (an impl on a type of Shale), the code stays with `shale`.\n\
- **Embedded files** are the user guide (`docs/userguide`, bundled by `build.rs`) and the targets of `include_bytes!`: a `.rodata` section of `shale` that has exactly the size of such a file (from {} on). A file that is embedded twice is counted twice.\n\
- **Strings**: most string literals of Rust sit in sections of their own and belong to their crate. `[merged strings]` are what the linker merged (strings of C code, constants).\n\
- **Several programs** (BUILD-069): `shale` and every helper program of an add-on (`shale-source-<id>`, found in `cargo metadata`: a member of the workspace with such a binary) have a map of their own. In the map of a helper its own binary is the crate `shale_source_<id>`, and the crates of Shale's workspace it uses are counted as its own code.\n\
- **Unwind data** (`.eh_frame`, `.eh_frame_hdr`, `.gcc_except_table`) is one slice, not split by crate.\n\
- The padding that the linker adds between sections for their alignment is `[alignment padding]`.\n",
        size_text(t.shale_objects),
        size_text(t.moved),
        size_text(MIN_EMBEDDED),
    );
    out
}

// ---- the charts ----

const SVG_FONT: &str = "<style>\ntext{font-family:sans-serif;font-size:12px;fill:#374151}.lbl{font-size:11px}.slice:hover path,.slice:hover rect,.col:hover rect.bar{opacity:0.75}\n</style>\n";

fn svg_head(w: f64, h: f64, label: &str) -> String {
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" aria-label=\"{0}\">\n<title>{0}</title>\n", xml_escape(label));
    out += SVG_FONT;
    let _ = writeln!(out, "<rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>");
    out
}

/// The pie chart of the groups, with a legend: a slice per group that has bytes, biggest first;
/// each has a `<title>` with its size, and the legend entry too.
fn pie_svg(groups: &[u64], total: u64, version: &str) -> String {
    const W: f64 = 760.0;
    const H: f64 = 400.0;
    const CX: f64 = 190.0;
    const CY: f64 = 210.0;
    const R: f64 = 160.0;
    let mut out = svg_head(W, H, &format!("Binary size by group of crates, Shale {version}"));
    let _ = writeln!(out, "<text x=\"20\" y=\"28\" style=\"font-size:15px;font-weight:bold\">Shale {} · {} loaded</text>", xml_escape(version), size_text(total));
    let mut order: Vec<usize> = (0..groups.len()).filter(|&i| groups[i] > 0).collect();
    order.sort_by(|&a, &b| groups[b].cmp(&groups[a]).then(a.cmp(&b)));
    let mut angle = -std::f64::consts::FRAC_PI_2;
    for (row, &i) in order.iter().enumerate() {
        let label = format!("{}: {} ({})", GROUPS[i].name, size_text(groups[i]), percent(groups[i], total));
        let color = GROUPS[i].color;
        let share = groups[i] as f64 / total.max(1) as f64;
        let _ = writeln!(out, "<g class=\"slice\">\n<title>{}</title>", xml_escape(&label));
        if share >= 0.9999 {
            let _ = writeln!(out, "<path d=\"M {CX} {} A {R} {R} 0 1 1 {CX} {} A {R} {R} 0 1 1 {CX} {} Z\" fill=\"{color}\" stroke=\"#ffffff\"/>", CY - R, CY + R, CY - R);
        } else {
            let end = angle + share * std::f64::consts::TAU;
            let (x0, y0, x1, y1) = (CX + R * angle.cos(), CY + R * angle.sin(), CX + R * end.cos(), CY + R * end.sin());
            let large = u8::from(share > 0.5);
            let _ = writeln!(out, "<path d=\"M {CX} {CY} L {x0:.2} {y0:.2} A {R} {R} 0 {large} 1 {x1:.2} {y1:.2} Z\" fill=\"{color}\" stroke=\"#ffffff\"/>");
            angle = end;
        }
        let ly = 60.0 + 20.0 * row as f64;
        let _ = writeln!(out, "<rect x=\"400\" y=\"{}\" width=\"12\" height=\"12\" fill=\"{color}\"/>", ly - 10.0);
        let _ = writeln!(out, "<text x=\"420\" y=\"{ly}\">{} · {} · {}</text>\n</g>", xml_escape(GROUPS[i].name), size_text(groups[i]), percent(groups[i], total));
    }
    out + "</svg>\n"
}

/// Rows of the history legend are this far apart.
const LEGEND_ROW_H: f64 = 14.0;

/// The width a legend entry of the history chart takes: swatch, label (11 px font, estimated at
/// 6.4 px a character, a little more than the sans-serif average) and the gap to the next entry.
fn legend_entry_width(name: &str) -> f64 {
    14.0 + 6.4 * name.chars().count() as f64 + 16.0
}

/// Where the entries of the legend go: each as wide as its label needs, a new row when the next
/// does not fit before `right`. Returns the (x, baseline y) per entry and the number of rows.
fn legend_layout(names: &[&str], left: f64, right: f64) -> (Vec<(f64, f64)>, usize) {
    let (mut x, mut row) = (left, 0);
    let mut at = Vec::with_capacity(names.len());
    for name in names {
        let w = legend_entry_width(name);
        if x > left && x + w > right {
            x = left;
            row += 1;
        }
        at.push((x, 34.0 + LEGEND_ROW_H * row as f64));
        x += w;
    }
    (at, if names.is_empty() { 0 } else { row + 1 })
}

/// The chart of the history: a stacked column per version, the groups in the colours of the pie,
/// the total in MiB on the y axis; hovering a column shows its numbers (`<title>`).
fn history_svg(rows: &[HistRow]) -> String {
    const W: f64 = 960.0;
    const H: f64 = 440.0;
    const LEFT: f64 = 64.0;
    const RIGHT: f64 = W - 24.0;
    const BOTTOM: f64 = H - 80.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let mut out = svg_head(W, H, "Binary size per version");
    let used: Vec<usize> = (0..GROUPS.len()).filter(|&i| rows.iter().any(|r| r.groups[i] > 0)).collect();
    let names: Vec<&str> = used.iter().map(|&i| GROUPS[i].name).collect();
    let (legend, legend_rows) = legend_layout(&names, LEFT, RIGHT);
    // the plot starts below the last row of the legend
    let top_y = (34.0 + LEGEND_ROW_H * (legend_rows.max(1) - 1) as f64 + 16.0).max(64.0);
    let peak = rows.iter().map(|r| r.total).max().unwrap_or(0);
    let (step, top) = nice_scale(((peak as f64 / MIB).ceil() as usize).max(1));
    let y = |mib: f64| BOTTOM - (BOTTOM - top_y) * mib / top as f64;
    for k in 0..=top / step {
        let (v, gy) = (k * step, y((k * step) as f64));
        let _ = writeln!(out, "<line x1=\"{LEFT}\" y1=\"{gy:.1}\" x2=\"{RIGHT}\" y2=\"{gy:.1}\" stroke=\"#e5e7eb\"/>");
        let _ = writeln!(out, "<text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\">{v}</text>", LEFT - 8.0, gy + 4.0);
    }
    let _ = writeln!(out, "<text x=\"{LEFT}\" y=\"20\" style=\"font-weight:bold\">MiB loaded, by group</text>");
    let _ = writeln!(out, "<line x1=\"{LEFT}\" y1=\"{BOTTOM}\" x2=\"{RIGHT}\" y2=\"{BOTTOM}\" stroke=\"#6b7280\"/>");
    for (&i, &(lx, ly)) in used.iter().zip(&legend) {
        let _ = writeln!(out, "<rect x=\"{lx:.1}\" y=\"{}\" width=\"10\" height=\"10\" fill=\"{}\"/>\n<text class=\"lbl\" x=\"{:.1}\" y=\"{ly}\">{}</text>", ly - 9.0, GROUPS[i].color, lx + 14.0, xml_escape(GROUPS[i].name));
    }
    let n = rows.len().max(1);
    let slot = (RIGHT - LEFT) / n as f64;
    let bar = (slot * 0.6).min(48.0);
    for (c, r) in rows.iter().enumerate() {
        let x = LEFT + slot * (c as f64 + 0.5);
        let mut lines = vec![format!("{} · {} · {}", r.version, r.date, size_text(r.total))];
        lines.extend(used.iter().filter(|&&i| r.groups[i] > 0).map(|&i| format!("{}: {}", GROUPS[i].name, size_text(r.groups[i]))));
        let _ = writeln!(out, "<g class=\"col\">\n<title>{}</title>", xml_escape(&lines.join("\n")));
        let mut base = 0.0;
        for &i in &used {
            let height = r.groups[i] as f64 / MIB;
            if height > 0.0 {
                let _ = writeln!(out, "<rect class=\"bar\" x=\"{:.1}\" y=\"{:.1}\" width=\"{bar:.1}\" height=\"{:.1}\" fill=\"{}\"/>", x - bar / 2.0, y(base + height), y(base) - y(base + height), GROUPS[i].color);
            }
            base += height;
        }
        let _ = writeln!(out, "<text class=\"lbl\" transform=\"translate({:.1},{}) rotate(-45)\" text-anchor=\"end\">{}</text>\n</g>", x + 4.0, BOTTOM + 16.0, xml_escape(&r.version));
    }
    out + "</svg>\n"
}

// ---- the program ----

#[derive(Debug, PartialEq)]
struct Args {
    map: PathBuf,
    version: String,
    out: PathBuf,
    bin: Option<PathBuf>,
    stripped: Option<PathBuf>,
    dist: Option<PathBuf>,
    deps: Option<PathBuf>,
    /// `--helper-map NAME=FILE`: the linker map of a helper program.
    helper_maps: Vec<(String, PathBuf)>,
    /// `--helper-dist NAME=FILE`: a shipped helper program.
    helper_dists: Vec<(String, PathBuf)>,
    root: PathBuf,
    date: Option<String>,
}

/// `NAME=FILE` of `--helper-map` and `--helper-dist`.
fn name_and_file(flag: &str, value: &str) -> Result<(String, PathBuf), String> {
    match value.split_once('=') {
        Some((name, file)) if !name.is_empty() && !file.is_empty() => Ok((name.to_string(), PathBuf::from(file))),
        _ => Err(format!("{flag} needs NAME=FILE, not `{value}`\n{USAGE}")),
    }
}

fn parse_args(args: &[String], default_root: &Path) -> Result<Args, String> {
    let (mut map, mut version, mut out, mut bin, mut stripped, mut dist, mut root, mut date) = (None, None, None, None, None, None, None, None);
    let (mut deps, mut helper_maps, mut helper_dists) = (None, Vec::new(), Vec::new());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let value = |it: &mut std::slice::Iter<String>| it.next().cloned().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--map" => map = Some(PathBuf::from(value(&mut it)?)),
            "--version" => version = Some(value(&mut it)?),
            "--out" => out = Some(PathBuf::from(value(&mut it)?)),
            "--bin" => bin = Some(PathBuf::from(value(&mut it)?)),
            "--stripped" => stripped = Some(PathBuf::from(value(&mut it)?)),
            "--dist" => dist = Some(PathBuf::from(value(&mut it)?)),
            "--deps" => deps = Some(PathBuf::from(value(&mut it)?)),
            "--helper-map" => helper_maps.push(name_and_file(arg, &value(&mut it)?)?),
            "--helper-dist" => helper_dists.push(name_and_file(arg, &value(&mut it)?)?),
            "--root" => root = Some(PathBuf::from(value(&mut it)?)),
            "--date" => date = Some(value(&mut it)?),
            _ => return Err(format!("unknown argument `{arg}`\n{USAGE}")),
        }
    }
    Ok(Args {
        map: map.ok_or_else(|| format!("--map is missing\n{USAGE}"))?,
        version: version.ok_or_else(|| format!("--version is missing\n{USAGE}"))?,
        out: out.ok_or_else(|| format!("--out is missing\n{USAGE}"))?,
        bin,
        stripped,
        dist,
        deps,
        helper_maps,
        helper_dists,
        root: root.unwrap_or_else(|| default_root.to_path_buf()),
        date,
    })
}

fn file_size(path: &Option<PathBuf>) -> Result<Option<u64>, String> {
    path.as_ref().map(|p| fs::metadata(p).map(|m| m.len()).map_err(|e| format!("cannot read {}: {e}", p.display()))).transpose()
}

/// The shipped program: its size and the size of its gzip file.
fn shipped_of(path: &Option<PathBuf>) -> Result<Option<Shipped>, String> {
    let Some(p) = path else { return Ok(None) };
    let data = fs::read(p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
    Ok(Some(Shipped { bytes: data.len() as u64, gzip: gzip_size(&data) }))
}

fn read_deps(path: &Path) -> Result<DepGraph, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read the dependency graph {}: {e}", path.display()))?;
    parse_deps(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `package<TAB>binary` of every helper program of the graph in `--deps FILE` (`--list-programs`), for
/// `scripts/size-report.sh`, which builds a map for each.
fn list_programs(args: &[String]) -> Result<String, String> {
    let at = args.iter().position(|a| a == "--deps").ok_or_else(|| format!("--deps is missing\n{USAGE}"))?;
    let file = args.get(at + 1).ok_or_else(|| format!("--deps needs a value\n{USAGE}"))?;
    Ok(read_deps(Path::new(file))?.helpers().iter().map(|h| format!("{}\t{}\n", h.package, h.bin)).collect())
}

/// The helper programs of the report: those of the dependency graph (every member of the workspace with a
/// binary `shale-source-*`, so a new add-on needs no change here) and those that were given by name. A
/// helper without a map, or whose map file is missing, is not measured; so is one without a shipped file.
fn programs_of(deps: Option<&DepGraph>, args: &Args) -> Result<Vec<Program>, String> {
    let mut names: BTreeMap<String, Option<String>> = BTreeMap::new();
    if let Some(g) = deps {
        for h in g.helpers() {
            names.insert(h.bin, Some(h.id));
        }
    }
    for (name, _) in args.helper_maps.iter().chain(&args.helper_dists) {
        names.entry(name.clone()).or_insert(None);
    }
    let mut out = Vec::new();
    for (name, id) in names {
        let map_file = args.helper_maps.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone());
        let totals = match map_file {
            Some(file) if file.is_file() => {
                let text = fs::read_to_string(&file).map_err(|e| format!("cannot read the map {}: {e}", file.display()))?;
                let map = parse_map(text.lines()).map_err(|e| format!("{}: {e}", file.display()))?;
                // a helper embeds no files
                Some(totals(&map, &BTreeSet::new(), &crate_name(&name)))
            }
            _ => None,
        };
        let dist = args.helper_dists.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone());
        out.push(Program { shipped: shipped_of(&dist)?, name, id, totals });
    }
    Ok(out)
}

fn execute(args: &[String], default_root: &Path) -> Result<(), String> {
    if args.iter().any(|a| a == "--list-programs") {
        print!("{}", list_programs(args)?);
        return Ok(());
    }
    let args = parse_args(args, default_root)?;
    let text = fs::read_to_string(&args.map).map_err(|e| format!("cannot read the map {}: {e}", args.map.display()))?;
    let map = parse_map(text.lines())?;
    drop(text);
    let t = totals(&map, &embedded_sizes(&args.root)?, K_SHALE);
    let deps = args.deps.as_deref().map(read_deps).transpose()?;
    let programs = programs_of(deps.as_ref(), &args)?;
    let dir = args.out.parent().unwrap_or(Path::new("")).to_path_buf();
    let old = fs::read_to_string(dir.join(TSV_NAME)).ok().and_then(|text| parse_tsv(&text)).unwrap_or_default();
    let shipped = shipped_of(&args.dist)?;
    let row = HistRow { version: args.version.clone(), date: args.date.clone().unwrap_or_default(), total: t.loaded, groups: group_sizes(&t.keys, &t.root), shipped };
    let history = with_row(old, row);
    let old_programs = fs::read_to_string(dir.join(PROGRAMS_TSV_NAME)).ok().and_then(|text| parse_programs_tsv(&text)).unwrap_or_default();
    let new_rows: Vec<ProgRow> = programs.iter().map(|p| ProgRow { version: args.version.clone(), program: p.name.clone(), shipped: p.shipped, loaded: p.totals.as_ref().map(|t| t.loaded) }).collect();
    let program_history = with_programs(old_programs, &args.version, new_rows);
    let pie = pie_svg(&group_sizes(&t.keys, &t.root), t.loaded, &args.version);
    let report = Report { version: args.version, date: args.date, totals: t, bin_size: file_size(&args.bin)?, stripped_size: file_size(&args.stripped)?, shipped, history, deps, programs, program_history };
    write_if_changed(&args.out, &render(&report))?;
    write_if_changed(&dir.join(PIE_NAME), &pie)?;
    write_if_changed(&dir.join(TSV_NAME), &tsv_text(&report.history))?;
    write_if_changed(&dir.join(PROGRAMS_TSV_NAME), &programs_tsv_text(&report.program_history))?;
    write_if_changed(&dir.join(HISTORY_SVG_NAME), &history_svg(&report.history))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match execute(&args, Path::new(env!("CARGO_MANIFEST_DIR"))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("size_report: {message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A temporary folder with files, removed when dropped.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(files: &[(&str, &[u8])]) -> Tmp {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!("size_report_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            for (rel, bytes) in files {
                let path = dir.join(rel);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, bytes).unwrap();
            }
            fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const P: &str = "/w/target/size-report";

    /// A map line: an output section (`kind` 0), an input section (1) or a symbol (2), with the
    /// columns where lld puts them.
    fn line(kind: usize, size: u64, text: &str) -> String {
        format!("{:>16x} {:>16x} {:>8x} {:>5}{}{}", 0x1000, 0x1000, size, 4, " ".repeat([1, 9, 17][kind]), text)
    }

    /// A small map in lld's format: the header, `.text` and `.rodata` with objects of several
    /// kinds, unwind data, and sections that are not loaded.
    fn fixture() -> String {
        let rlib = |c: &str| format!("{P}/deps/lib{c}-0123456789abcdef.rlib({c}-0123456789abcdef.{c}.aaaa-cgu.0.rcgu.o)");
        let shale = format!("{P}/build/shale/12980c8f469cb4a3/out/shale.shale.86af3f6b41294b6-cgu.00.rcgu.o");
        let mut rows = vec![
            "             VMA              LMA     Size Align Out     In      Symbol".to_string(),
            line(0, 0x1000, ".text"),
            // a function of Shale, one of core monomorphised for Shale's type, one of egui
            line(1, 0x100, &format!("{shale}:(.text._RNvCs1_5shale4main)")),
            line(2, 0x100, "shale::main"),
            line(1, 0x300, &format!("{shale}:(.text._RINvNtCs2_4core3ptr9drop_glueNtCs3_5shale5ThingE)")),
            line(1, 0x400, &format!("{}:(.text._RNvCs4_4egui3run)", rlib("egui"))),
            line(1, 0x80, "/usr/lib/crt1.o:(.text)"),
            line(0, 0x2000, ".rodata"),
            line(1, 0x40, "<internal>:(.rodata.str1.1)"),
            line(1, 0x1000, &format!("{shale}:(.rodata..Lanon.f055c6b4.10)")),
            line(1, 0x200, &format!("{shale}:(.rodata..Lanon.f055c6b4.11)")),
            line(1, 0x400, &format!("{}:(.rodata..Lanon.bb4e.0)", rlib("wgpu_core"))),
            line(0, 0x800, ".eh_frame"),
            line(1, 0x700, &format!("{}:(.eh_frame+0x18)", rlib("egui"))),
            line(0, 0x500, ".symtab"),
            line(1, 0x500, "<internal>:(.symtab)"),
            line(0, 0x300, ".debug_info"),
            line(1, 0x300, &format!("{}:(.debug_info)", rlib("std"))),
        ];
        rows.push(String::new());
        rows.join("\n")
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_map_is_read_into_output_and_input_sections() {
        let text = fixture();
        let map = parse_map(text.lines()).unwrap();
        assert_eq!(map.outs.iter().map(|(n, s)| (n.as_str(), *s)).collect::<Vec<_>>(), [(".text", 0x1000), (".rodata", 0x2000), (".eh_frame", 0x800), (".symtab", 0x500), (".debug_info", 0x300)]);
        // the symbol line is no input section
        assert_eq!(map.ins.len(), 11);
        let first = &map.ins[0];
        assert_eq!((first.out.as_str(), first.name.as_str(), first.size), (".text", ".text._RNvCs1_5shale4main", 0x100));
        assert!(first.object.ends_with("-cgu.00.rcgu.o"), "{}", first.object);
        assert_eq!(map.ins.iter().find(|s| s.name == ".rodata.str1.1").unwrap().object, "<internal>");
    }

    // spec: BUILD-045
    #[test]
    fn build_045_a_file_that_is_no_map_is_refused() {
        assert!(parse_map("hello\nworld\n".lines()).unwrap_err().contains("lld map"));
        assert!(parse_map("".lines()).is_err());
        assert!(parse_map(fixture().lines().take(1)).is_err());
    }

    // spec: BUILD-045
    #[test]
    fn build_045_a_map_of_another_linker_is_named_with_the_way_out() {
        let mold = "             VMA      Size Align Out     In      Symbol\n";
        let err = parse_map(mold.lines()).unwrap_err();
        assert!(err.contains("written by mold, not lld") && err.contains("size-report.sh"), "{err}");
        let gnu = "Memory Configuration\n\nLinker script and memory map\n";
        assert!(parse_map(gnu.lines()).unwrap_err().contains("written by GNU ld"));
        assert!(!parse_map("hello\n".lines()).unwrap_err().contains("written by"));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_a_path_with_a_space_and_a_member_of_an_archive_are_read() {
        let text = line(0, 0x10, ".rodata") + "\n" + &line(1, 0x10, "/home/a b/target/libring_core_0_17_14_.a(x.o):(.rodata.k)") + "\n";
        let map = parse_map(text.lines()).unwrap();
        assert_eq!(map.ins[0].object, "/home/a b/target/libring_core_0_17_14_.a(x.o)");
        assert_eq!(crate_of_object(&map.ins[0].object, K_SHALE), "ring_core_0_17_14_");
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_objects_belong_to_their_crates() {
        let rlib = "/w/deps/libwgpu_core-0123456789abcdef.rlib(wgpu_core-0123456789abcdef.wgpu_core.aaaa-cgu.3.rcgu.o)";
        assert_eq!(crate_of_object(rlib, K_SHALE), "wgpu_core");
        assert_eq!(crate_of_object("/rustlib/x86_64-unknown-linux-gnu/lib/libstd-9a8b7c6d5e4f3a2b.rlib(std-9a8b7c6d5e4f3a2b.std.x-cgu.0.rcgu.o)", K_SHALE), "std");
        assert_eq!(crate_of_object("/w/build/shale/1/out/shale.shale.86af3f6b41294b6-cgu.00.rcgu.o", K_SHALE), K_SHALE);
        assert_eq!(crate_of_object("/w/deps/shale.akk4lkryhb56vj6ch91q5f9fj.rcgu.o", K_SHALE), K_SHALE);
        assert_eq!(crate_of_object("/w/build/libsqlite3-sys/out/libsqlite3.a(sqlite3.o)", K_SHALE), "sqlite3");
        assert_eq!(crate_of_object("<internal>", K_SHALE), K_LINKER);
        assert_eq!(crate_of_object("/usr/lib/gcc/x86_64-pc-linux-gnu/16/Scrt1.o", K_SHALE), K_SYSTEM);
    }

    // spec: BUILD-045
    #[test]
    fn build_045_a_section_is_named_after_its_symbol_and_the_symbol_has_a_crate() {
        assert_eq!(section_symbol(".text._RNvCs1_5shale4main"), Some("_RNvCs1_5shale4main"));
        assert_eq!(section_symbol(".rodata._RNvCs1_5shale4main.llvm.1035808941"), Some("_RNvCs1_5shale4main"));
        assert_eq!(section_symbol(".text.unlikely._ZN4core9panicking5panic17h0123456789abcdefE"), Some("_ZN4core9panicking5panic17h0123456789abcdefE"));
        assert_eq!(section_symbol(".rodata..Lanon.f055c6b4.10"), None);
        assert_eq!(crate_of_symbol(".text._RNvCs1_5shale4main").as_deref(), Some("shale"));
        assert_eq!(crate_of_symbol(".text._RINvNtCs2_4core3ptr9drop_glueNtCs3_5shale5ThingE").as_deref(), Some("core"));
        assert_eq!(crate_of_symbol(".text._ZN4core9panicking5panic17h0123456789abcdefE").as_deref(), Some("core"));
        assert_eq!(crate_of_symbol(".text._Rnotasymbol"), None);
        assert_eq!(crate_of_symbol(".text"), None);
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_first_name_of_a_path_is_its_crate() {
        let of = |p: &str| crate_of_path(p);
        assert_eq!(of("core::ptr::drop_glue::<shale::X>").as_deref(), Some("core"));
        assert_eq!(of("<alloc::vec::Vec<shale::X>>::push").as_deref(), Some("alloc"));
        assert_eq!(of("<shale::X as core::fmt::Debug>::fmt").as_deref(), Some("shale"));
        assert_eq!(of("<&mut dyn core::fmt::Write>::write_str").as_deref(), Some("core"));
        assert_eq!(of("<(u8, shale::X) as std::hash::Hash>::hash").as_deref(), Some("u8"));
        assert_eq!(of("<*const u8>::add"), Some("u8".into()));
        assert_eq!(of("<>"), None);
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_bytes_of_the_objects_of_shale_are_split_by_symbol() {
        let text = fixture();
        let t = totals(&parse_map(text.lines()).unwrap(), &BTreeSet::new(), K_SHALE);
        // `main` stays with shale; the drop glue of core for Shale's type goes to core
        assert_eq!(t.keys.get("core"), Some(&0x300));
        assert_eq!(t.moved, 0x300);
        assert_eq!(t.keys.get("egui"), Some(&0x400));
        assert_eq!(t.shale_objects, 0x100 + 0x300 + 0x1000 + 0x200);
        assert_eq!(t.keys.get(K_SHALE), Some(&(0x100 + 0x1000 + 0x200)));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_a_rodata_blob_of_the_size_of_an_embedded_file_is_an_embedded_file() {
        let text = fixture();
        let t = totals(&parse_map(text.lines()).unwrap(), &BTreeSet::from([0x1000, 0x9999]), K_SHALE);
        assert_eq!(t.keys.get(K_EMBEDDED), Some(&0x1000));
        assert_eq!(t.keys.get(K_SHALE), Some(&(0x100 + 0x200)));
        // every copy is counted, and a blob of another crate with that size is not an embedded file
        let two = format!(
            "{}\n{}\n{}\n{}\n",
            line(0, 0x2000, ".rodata"),
            line(1, 0x1000, "/w/shale.shale.a-cgu.0.rcgu.o:(.rodata..Lanon.a.1)"),
            line(1, 0x1000, "/w/shale.shale.a-cgu.0.rcgu.o:(.rodata.anon.b.2.llvm.5)"),
            line(1, 0x1000, "/w/deps/libegui-0123456789abcdef.rlib(m.o):(.rodata..Lanon.c.3)")
        );
        let t = totals(&parse_map(two.lines()).unwrap(), &BTreeSet::from([0x1000]), K_SHALE);
        assert_eq!((t.keys.get(K_EMBEDDED), t.keys.get("egui")), (Some(&0x2000), Some(&0x1000)));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_only_loaded_sections_count_and_the_rest_of_a_section_is_padding() {
        let text = fixture();
        let t = totals(&parse_map(text.lines()).unwrap(), &BTreeSet::new(), K_SHALE);
        assert_eq!(t.loaded, 0x1000 + 0x2000 + 0x800);
        assert!(!t.outs.contains_key(".symtab") && !t.outs.contains_key(".debug_info"), "{:?}", t.outs);
        assert!(!is_loaded(".debug_str") && !is_loaded(".strtab") && !is_loaded(".comment") && is_loaded(".tbss") && is_loaded(".rela.dyn"));
        // .text: 0x1000 in the output section, 0x100 + 0x300 + 0x400 + 0x80 in objects
        // .rodata: 0x40 + 0x1000 + 0x200 + 0x400 in objects; .eh_frame: 0x700 in objects
        assert_eq!(t.keys.get(K_PADDING), Some(&((0x1000 - 0x880) + (0x2000 - 0x1640) + (0x800 - 0x700))));
        assert_eq!(t.keys.values().sum::<u64>(), t.loaded, "every loaded byte has an owner");
        assert_eq!(t.keys.get(K_STRINGS), Some(&0x40));
        assert_eq!(t.keys.get(K_UNWIND), Some(&0x700));
        assert_eq!(t.keys.get(K_SYSTEM), Some(&0x80));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_crates_are_grouped() {
        let name = |key: &str| GROUPS[group_of(key, K_SHALE)].name;
        assert_eq!([name("shale"), name("core"), name("egui_winit"), name("wgpu_core"), name("skrifa")], ["Shale", "Rust std", "UI", "GPU", "Text and fonts"]);
        assert_eq!([name("hayro_font"), name("hayagriva"), name("icu_collator"), name("libsqlite3_sys"), name("rustls")], ["PDF", "Citations and Unicode data", "Citations and Unicode data", "SQLite", "TLS and crypto"]);
        assert_eq!([name("zbus"), name("two_face"), name("png"), name("regex_syntax"), name(K_EMBEDDED)], ["D-Bus", "Syntax highlighting", "Images, audio and regex", "Images, audio and regex", "Embedded files"]);
        assert_eq!([name(K_STRINGS), name(K_UNWIND), name("some_new_crate"), name(K_LINKER), name(K_PADDING)], ["Strings and unwind data", "Strings and unwind data", "Other", "Other", "Other"]);
        assert!(GROUPS.len() == 17 && GROUPS.last().unwrap().name == "Other");
        let colors: BTreeSet<&str> = GROUPS.iter().map(|g| g.color).collect();
        assert_eq!(colors.len(), GROUPS.len(), "every group has a colour of its own");
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_embedded_files_are_the_guide_and_the_include_bytes_targets() {
        let big = vec![7u8; 2000];
        let tmp = Tmp::new(&[
            ("docs/userguide/a.md", &big),
            ("docs/userguide/sub/b.png", &vec![1u8; 3000]),
            ("docs/userguide/tiny.md", b"small"),
            ("docs/userguide/.shale/state.json", &vec![2u8; 4000]),
            ("docs/userguide/.trash", &vec![3u8; 5000]),
            ("assets/font.otf", &vec![4u8; 6000]),
            ("src/main.rs", b"const F: &[u8] = include_bytes!(\"../assets/font.otf\");\nconst G: &[u8] = include_bytes!(\"../assets/missing.bin\");\n"),
        ]);
        let sizes = embedded_sizes(&tmp.0).unwrap();
        assert_eq!(sizes, BTreeSet::from([2000, 3000, 6000]));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_history_is_kept_by_version_and_a_rerun_replaces_its_row() {
        let row = |v: &str, total: u64, shale: u64| {
            let mut groups = vec![0; GROUPS.len()];
            groups[0] = shale;
            HistRow { version: v.into(), date: "2026-11-25".into(), total, groups, shipped: None }
        };
        let rows = with_row(Vec::new(), row("0.8.0-rc.1", 100, 10));
        let rows = with_row(rows, row("0.8.0-rc.2", 200, 20));
        let rows = with_row(rows, row("0.8.0-rc.1", 150, 15));
        assert_eq!(rows.iter().map(|r| (r.version.as_str(), r.total)).collect::<Vec<_>>(), [("0.8.0-rc.1", 150), ("0.8.0-rc.2", 200)]);
        let text = tsv_text(&rows);
        assert!(text.starts_with("# size-history\nversion\tdate\ttotal\tShale\tRust std\t"), "{text}");
        assert_eq!(parse_tsv(&text), Some(rows));
        // a group that was added later reads as 0 in old rows; one that is gone is dropped; garbage is refused
        let old = "# size-history\nversion\tdate\ttotal\tShale\tGone\n0.7.0\t2026-01-01\t90\t9\t1\n";
        let read = parse_tsv(old).unwrap();
        assert_eq!((read[0].groups[0], read[0].groups.len(), read[0].total), (9, GROUPS.len(), 90));
        assert_eq!(parse_tsv("version\tdate\ttotal\n"), None);
        assert_eq!(parse_tsv("# size-history\nversion\tdate\ttotal\tShale\n0.7.0\t2026-01-01\t90\n"), None);
        assert_eq!(parse_tsv("# size-history\nversion\tdate\ttotal\nv\td\tx\n"), None);
    }

    const SHIPPED: Shipped = Shipped { bytes: 91_280_000, gzip: 30_500_000 };

    fn report() -> Report {
        let text = fixture();
        let totals = totals(&parse_map(text.lines()).unwrap(), &BTreeSet::from([0x1000]), K_SHALE);
        let history = with_row(Vec::new(), HistRow { version: "0.8.0".into(), date: "2026-11-25".into(), total: totals.loaded, groups: group_sizes(&totals.keys, &totals.root), shipped: Some(SHIPPED) });
        Report {
            version: "0.8.0".into(),
            date: Some("2026-11-25".into()),
            totals,
            bin_size: Some(5 * 1024 * 1024),
            stripped_size: Some(4 * 1024 * 1024),
            shipped: Some(SHIPPED),
            history,
            deps: None,
            programs: Vec::new(),
            program_history: Vec::new(),
        }
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_report_has_the_tables_the_charts_and_the_caveats() {
        let md = render(&report());
        assert!(md.starts_with("# Binary size report\n"), "{md}");
        for needle in [
            "**0.8.0**",
            "(2026-11-25)",
            "**14.0 KiB** loaded",
            "5.00 MiB, 4.00 MiB stripped",
            "![Size by group of crates](size-pie.svg)",
            "## By group",
            "| Embedded files | 4.0 KiB |",
            "| `egui` | 1.0 KiB |",
            "## The 25 biggest crates",
            "## By section of the file",
            "| `.text` | 4.0 KiB |",
            "![Size per version](size-history.svg)",
            "| 0.8.0 | 2026-11-25 |",
            "Linux only, no LTO",
            "monomorphised",
            "[alignment padding]",
        ] {
            assert!(md.contains(needle), "{needle} is missing in\n{md}");
        }
        assert!(!md.contains("| `.symtab`") && !md.contains(".debug_info"));
        assert_eq!(md, render(&report()), "the same input gives the same report");
        // a report without the sizes of the files and a date says nothing about them
        let mut bare = report();
        (bare.bin_size, bare.stripped_size, bare.date) = (None, None, None);
        let md = render(&bare);
        assert!(!md.contains("The file is") && !md.contains("()"));
    }

    // spec: BUILD-067
    #[test]
    fn build_067_the_shipped_program_is_stated_with_its_goal() {
        let md = render(&report());
        for needle in [
            "is **91.28 MB (87.05 MiB)** unpacked and 30.50 MB (29.09 MiB) gzip-compressed: goal met (8.72 MB below the goal of 100.00 MB)",
            "## The shipped program",
            "| Unpacked (`target/dist/shale`) | 91 280 000 | 91.28 MB | 87.05 MiB |",
            "| Compressed (gzip, estimate) | 30 500 000 |",
            "| Goal | 100 000 000 | 100.00 MB | 95.37 MiB |",
            "Verdict: **goal met",
            "| Version | Date | Total | Shipped | Shipped, compressed |",
            "| 0.8.0 | 2026-11-25 | 14.0 KiB | 87.05 MiB | 29.09 MiB |",
        ] {
            assert!(md.contains(needle), "{needle} is missing in\n{md}");
        }
        // above the goal: by how much
        assert_eq!(goal_text(100_000_000), "goal met (0.00 MB below the goal of 100.00 MB)");
        assert_eq!(goal_text(104_250_000), "4.25 MB above the goal of 100.00 MB");
        let mut above = report();
        above.shipped = Some(Shipped { bytes: 104_250_000, gzip: 1 });
        let md = render(&above);
        assert!(md.contains("4.25 MB above the goal of 100.00 MB") && !md.contains("goal met"), "{md}");
        // not built: the number is "not measured", the history shows a dash
        let mut none = report();
        none.shipped = None;
        none.history[0].shipped = None;
        let md = render(&none);
        assert!(md.contains("it was not measured in this run") && md.contains("Not measured: this run had no `dist` build"), "{md}");
        assert!(md.contains("| 0.8.0 | 2026-11-25 | 14.0 KiB | – | – |") && !md.contains("goal met") && !md.contains("above the goal"), "{md}");
    }

    // spec: BUILD-067
    #[test]
    fn build_067_the_history_reads_old_rows_without_the_shipped_columns() {
        let mut row = HistRow { version: "0.9.0".into(), date: "d".into(), total: 5, groups: vec![0; GROUPS.len()], shipped: Some(SHIPPED) };
        let old = HistRow { shipped: None, version: "0.8.0".into(), ..row.clone() };
        let text = tsv_text(&[old.clone(), row.clone()]);
        assert!(text.lines().nth(1).unwrap().ends_with("\tShipped\tShipped, compressed"), "{text}");
        assert!(text.contains("\t\t\n") && text.ends_with("\t91280000\t30500000\n"), "{text:?}");
        assert_eq!(parse_tsv(&text), Some(vec![old, row.clone()]));
        // a file from before the columns: every row is not measured, and the next write adds the columns
        let before = "# size-history\nversion\tdate\ttotal\tShale\n0.7.0\t2026-01-01\t90\t9\n";
        let read = parse_tsv(before).unwrap();
        assert_eq!((read[0].shipped, read[0].groups[0]), (None, 9));
        row.version = "0.9.0".into();
        let md_rows = with_row(read, row);
        assert_eq!(parse_tsv(&tsv_text(&md_rows)).unwrap().len(), 2);
        // a cell that is no number is refused
        assert_eq!(parse_tsv("# size-history\nversion\tdate\ttotal\tShipped\tShipped, compressed\nv\td\t1\tx\t2\n"), None);
    }

    // spec: BUILD-067
    #[test]
    fn build_067_the_gzip_size_is_the_deflate_stream_with_the_gzip_framing() {
        assert_eq!(gzip_size(&[]), 2 + 18);
        let zeros = vec![0u8; 1_000_000];
        let packed = gzip_size(&zeros);
        assert!(packed < 2000 && packed > 18, "{packed}");
        // data that does not compress is about as big as it was
        let mut x = 12345u64;
        let noise: Vec<u8> = (0..100_000)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (x >> 33) as u8
            })
            .collect();
        assert!(gzip_size(&noise) > 100_000 && gzip_size(&noise) < 101_000);
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_pie_has_a_slice_and_a_legend_entry_per_group_with_bytes() {
        let r = report();
        let groups = group_sizes(&r.totals.keys, &r.totals.root);
        let svg = pie_svg(&groups, r.totals.loaded, "0.8.0");
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\"") && svg.trim_end().ends_with("</svg>"));
        assert!(!svg.contains("<script") && svg.contains("<rect width=\"760\" height=\"400\" fill=\"#ffffff\"/>"));
        let used = groups.iter().filter(|&&n| n > 0).count();
        assert!(used >= 4);
        assert_eq!(svg.matches("<path ").count(), used);
        assert_eq!(svg.matches("<g class=\"slice\">").count(), used);
        assert!(svg.contains("<title>Embedded files: 4.0 KiB (") && svg.contains("Shale 0.8.0 · 14.0 KiB loaded"));
        // one group is a whole disc, none is nothing but the title
        let mut one = vec![0; GROUPS.len()];
        one[2] = 500;
        let svg = pie_svg(&one, 500, "x<y");
        assert_eq!(svg.matches("<path ").count(), 1);
        assert!(svg.contains("A 160 160 0 1 1") && svg.contains("x&lt;y") && !svg.contains("x<y"));
        assert_eq!(pie_svg(&vec![0; GROUPS.len()], 0, "0").matches("<path ").count(), 0);
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_history_chart_has_a_stacked_column_per_version() {
        let r = report();
        let mut second = r.history[0].clone();
        second.version = "0.9.0-rc.1".into();
        second.total *= 2;
        second.groups = second.groups.iter().map(|n| n * 2).collect();
        let rows = vec![r.history[0].clone(), second];
        let svg = history_svg(&rows);
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\"") && svg.trim_end().ends_with("</svg>"));
        assert_eq!(svg.matches("<g class=\"col\">").count(), 2);
        let used = rows[0].groups.iter().filter(|&&n| n > 0).count();
        assert_eq!(svg.matches("<rect class=\"bar\"").count(), 2 * used);
        assert!(svg.contains("0.9.0-rc.1") && svg.contains("<title>0.8.0 · 2026-11-25 · 14.0 KiB"));
        // the empty history is a chart with axes only, and a name is escaped
        let empty = history_svg(&[]);
        assert!(empty.contains("MiB loaded") && !empty.contains("class=\"bar\""));
        let mut odd = rows[0].clone();
        odd.version = "a&b".into();
        assert!(history_svg(&[odd]).contains("a&amp;b"));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_history_legend_gives_each_label_the_room_it_needs() {
        let all: Vec<&str> = GROUPS.iter().map(|g| g.name).collect();
        let (left, right) = (64.0, 936.0);
        let (at, rows) = legend_layout(&all, left, right);
        assert_eq!(at.len(), all.len());
        assert!(rows > 1, "the long labels do not fit in one row");
        for k in 0..all.len() {
            let end = at[k].0 + legend_entry_width(all[k]);
            assert!(at[k].0 >= left && end <= right + 16.0, "{} stays inside the chart", all[k]);
            if k + 1 < all.len() && at[k + 1].1 == at[k].1 {
                assert!(end <= at[k + 1].0, "{} does not run into {}", all[k], all[k + 1]);
            }
        }
        // the entry after a long label starts where the label ends, not in a fixed column
        let long = ["Citations and Unicode data", "SQLite"];
        let (two, _) = legend_layout(&long, left, right);
        assert!(two[1].0 >= two[0].0 + 14.0 + 6.4 * long[0].chars().count() as f64);
        // a row that is full wraps; the chart's plot starts below the legend
        assert_eq!(legend_layout(&long, left, left + 100.0), (vec![(left, 34.0), (left, 34.0 + LEGEND_ROW_H)], 2));
        assert_eq!(legend_layout(&[], left, right), (vec![], 0));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_sizes_and_shares_are_written_short() {
        assert_eq!([0, 1023, 1024, 1536, 1024 * 1024, 95_713_500].map(size_text), ["0 B", "1023 B", "1.0 KiB", "1.5 KiB", "1.00 MiB", "91.28 MiB"]);
        assert_eq!([percent(1, 4), percent(0, 0), percent(1, 3)], ["25.0%", "0.0%", "33.3%"]);
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    // spec: BUILD-045
    // spec: BUILD-067
    #[test]
    fn build_045_the_arguments_are_read_and_a_missing_one_is_named() {
        let a = parse_args(&args(&["--map", "m", "--version", "1.0.0", "--out", "d/r.md", "--date", "2026-01-02", "--bin", "b", "--stripped", "s", "--dist", "d"]), Path::new("/repo")).unwrap();
        assert_eq!(a.dist.as_deref(), Some(Path::new("d")));
        assert_eq!((a.root.as_path(), a.date.as_deref(), a.bin.as_deref(), a.stripped.as_deref()), (Path::new("/repo"), Some("2026-01-02"), Some(Path::new("b")), Some(Path::new("s"))));
        assert!(parse_args(&args(&["--map", "m", "--out", "o"]), Path::new("/")).unwrap_err().contains("--version is missing"));
        assert!(parse_args(&args(&["--version", "1", "--out", "o"]), Path::new("/")).unwrap_err().contains("--map is missing"));
        assert!(parse_args(&args(&["--bogus"]), Path::new("/")).unwrap_err().contains("unknown argument"));
        assert!(parse_args(&args(&["--map"]), Path::new("/")).unwrap_err().contains("needs a value"));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_the_program_writes_the_report_the_charts_and_the_history_and_a_rerun_replaces_a_row() {
        let tmp = Tmp::new(&[("map.txt", fixture().as_bytes()), ("bin", &[0u8; 2048]), ("docs/.keep", b""), ("root/src/main.rs", b"fn main() {}\n")]);
        let (map, out, root) = (tmp.0.join("map.txt"), tmp.0.join("docs/size-report.md"), tmp.0.join("root"));
        let run = |version: &str, date: &str| {
            let a = args(&["--map", map.to_str().unwrap(), "--version", version, "--date", date, "--out", out.to_str().unwrap(), "--bin", tmp.0.join("bin").to_str().unwrap(), "--root", root.to_str().unwrap()]);
            execute(&a, &tmp.0).unwrap();
        };
        run("0.8.0-rc.1", "2026-11-01");
        // one run with the shipped program, then one without it: the row of the rerun has none
        let dist = tmp.0.join("dist-shale");
        fs::write(&dist, vec![0u8; 4096]).unwrap();
        let mut with_dist = args(&["--map", map.to_str().unwrap(), "--version", "0.8.0-rc.2", "--date", "2026-11-02", "--out", out.to_str().unwrap(), "--root", root.to_str().unwrap(), "--dist", dist.to_str().unwrap()]);
        execute(&with_dist, &tmp.0).unwrap();
        let rows = parse_tsv(&fs::read_to_string(tmp.0.join("docs").join(TSV_NAME)).unwrap()).unwrap();
        assert_eq!((rows[0].shipped, rows[1].shipped.map(|s| s.bytes)), (None, Some(4096)));
        let md = fs::read_to_string(&out).unwrap();
        assert!(md.contains("**0.00 MB (4.0 KiB)** unpacked and"), "{md}");
        assert!(md.contains("| 0.8.0-rc.1 | 2026-11-01 | 14.0 KiB | – | – |"), "{md}");
        let last = with_dist.len() - 1;
        with_dist[last] = "/nonexistent/dist".into();
        assert!(execute(&with_dist, &tmp.0).unwrap_err().contains("cannot read /nonexistent/dist"));
        run("0.8.0-rc.2", "2026-11-02");
        run("0.8.0-rc.1", "2026-11-03");
        let docs = tmp.0.join("docs");
        let tsv = fs::read_to_string(docs.join(TSV_NAME)).unwrap();
        let rows = parse_tsv(&tsv).unwrap();
        assert_eq!(rows.iter().map(|r| (r.version.as_str(), r.date.as_str())).collect::<Vec<_>>(), [("0.8.0-rc.1", "2026-11-03"), ("0.8.0-rc.2", "2026-11-02")]);
        let md = fs::read_to_string(&out).unwrap();
        assert!(md.contains("**0.8.0-rc.1**") && md.contains("| 0.8.0-rc.2 | 2026-11-02 |") && md.contains("The file is 2.0 KiB."), "{md}");
        assert!(fs::read_to_string(docs.join(PIE_NAME)).unwrap().contains("Shale 0.8.0-rc.1"));
        assert_eq!(fs::read_to_string(docs.join(HISTORY_SVG_NAME)).unwrap().matches("<g class=\"col\">").count(), 2);
        // a map that cannot be read, or is none, is an error that names it
        let bad = args(&["--map", "/nonexistent/map", "--version", "1", "--out", out.to_str().unwrap()]);
        assert!(execute(&bad, &tmp.0).unwrap_err().contains("cannot read the map"));
        let bad = args(&["--map", map.to_str().unwrap(), "--version", "1", "--out", out.to_str().unwrap(), "--bin", "/nonexistent/bin", "--root", root.to_str().unwrap()]);
        assert!(execute(&bad, &tmp.0).unwrap_err().contains("cannot read /nonexistent/bin"));
    }

    // spec: BUILD-045
    #[test]
    fn build_045_matrix_and_typst_are_groups_and_the_crate_of_the_program_is_always_the_first() {
        let name = |key: &str| GROUPS[group_of(key, K_SHALE)].name;
        assert_eq!([name("matrix_sdk_crypto"), name("ruma_events"), name("vodozemac"), name("eyeball_im"), name("js_int"), name("tokio_util")], ["Matrix", "Matrix", "Matrix", "Matrix", "Matrix", "Other"]);
        assert_eq!([name("typst_layout"), name("krilla_svg"), name("comemo"), name("wasmi_core"), name("hypher")], ["Typst"; 5]);
        // what belongs to a topic stays there, and a crate in several versions is not taken by name
        assert_eq!([name("hayro"), name("skrifa"), name("sha2"), name("rand"), name("async_io")], ["PDF", "Text and fonts", "TLS and crypto", "Other", "D-Bus"]);
        // the crate of a helper and the crates of Shale's workspace are its own code
        assert_eq!(group_of("shale_source_zammad", "shale_source_zammad"), 0);
        assert_eq!([name("shale_source_protocol"), name("shale_addon_zammad")], ["Shale", "Shale"]);
        // read with `shale` as the root, the crate of a helper is still Shale's own code: `shale_*` is a member
        assert_eq!(group_of("shale_source_zammad", K_SHALE), 0);
    }

    // spec: BUILD-045
    #[test]
    fn build_045_old_history_rows_without_matrix_and_typst_are_read_and_charted() {
        let old = "# size-history\nversion\tdate\ttotal\tShale\tOther\tShipped\tShipped, compressed\n0.7.0\t2026-01-01\t90\t9\t81\t\t\n";
        let mut rows = parse_tsv(old).unwrap();
        let at = |name: &str| GROUPS.iter().position(|g| g.name == name).unwrap();
        assert_eq!((rows[0].groups[at("Matrix")], rows[0].groups[at("Typst")], rows[0].groups[at("Other")]), (0, 0, 81));
        let mut r = report();
        rows.push(r.history[0].clone());
        r.history = rows;
        let md = render(&r);
        assert!(md.contains("| Version | Date | Total | Shipped | Shipped, compressed | Helpers | All together |"), "{md}");
        assert!(md.contains("| 0.7.0 | 2026-01-01 | 90 B | – | – | – | – |"), "{md}");
        assert!(md.contains("| 0.8.0 | 2026-11-25 | 14.0 KiB | 87.05 MiB | 29.09 MiB | – | 87.05 MiB |"), "{md}");
        assert!(md.contains("their crates were in `Other` then") && md.contains("alone"), "{md}");
        assert_eq!(history_svg(&r.history).matches("<g class=\"col\">").count(), 2);
        // the next write has the new columns and reads back
        let back = parse_tsv(&tsv_text(&r.history)).unwrap();
        assert_eq!(back, r.history);
    }

    /// The map of a helper: its binary `shale_source_zammad`, generic code of `core` for its type, and the
    /// library of its add-on.
    fn helper_fixture() -> String {
        let rlib = |c: &str| format!("{P}/deps/lib{c}-0123456789abcdef.rlib({c}-0123456789abcdef.{c}.aaaa-cgu.0.rcgu.o)");
        let bin = format!("{P}/build/shale-source-zammad/1/out/shale_source_zammad.shale_source_zammad.86af3f6b41294b6-cgu.00.rcgu.o");
        [
            "             VMA              LMA     Size Align Out     In      Symbol".to_string(),
            line(0, 0x1000, ".text"),
            line(1, 0x100, &format!("{bin}:(.text._RNvCs1_19shale_source_zammad4main)")),
            line(1, 0x300, &format!("{bin}:(.text._RINvNtCs2_4core3ptr9drop_glueNtCs3_19shale_source_zammad5ThingE)")),
            line(1, 0x400, &format!("{}:(.text._RNvCs4_18shale_addon_zammad3run)", rlib("shale_addon_zammad"))),
            String::new(),
        ]
        .join("\n")
    }

    // spec: BUILD-069
    #[test]
    fn build_069_the_code_of_a_helper_is_shown_as_its_own_and_not_as_shale() {
        let map = parse_map(helper_fixture().lines()).unwrap();
        let t = totals(&map, &BTreeSet::new(), "shale_source_zammad");
        assert_eq!(t.keys.get("shale_source_zammad"), Some(&0x100));
        assert_eq!(t.keys.get("core"), Some(&0x300), "generic code goes to its crate");
        assert_eq!(t.keys.get("shale_addon_zammad"), Some(&0x400));
        assert!(!t.keys.contains_key(K_SHALE), "{:?}", t.keys);
        assert_eq!((t.shale_objects, t.moved, t.root.as_str()), (0x400, 0x300, "shale_source_zammad"));
        // the same map read as `shale` would call its binary a system object and none of it Shale
        let wrong = totals(&map, &BTreeSet::new(), K_SHALE);
        assert!(!wrong.keys.contains_key(K_SHALE) && wrong.keys.contains_key(K_SYSTEM), "{:?}", wrong.keys);
        let groups = group_sizes(&t.keys, &t.root);
        assert_eq!(groups[0], 0x100 + 0x400, "the binary and the crates of the workspace are the program's own code");
        assert_eq!(crate_name("shale-source-zammad"), "shale_source_zammad");
    }

    fn keys_of(root: &str, list: &[(&str, u64)]) -> Totals {
        Totals { root: root.into(), loaded: list.iter().map(|k| k.1).sum(), keys: list.iter().map(|(k, v)| (k.to_string(), *v)).collect(), ..Totals::default() }
    }

    const KIB: u64 = 1024;

    fn two_programs() -> Report {
        let mut r = report();
        r.totals = keys_of(K_SHALE, &[("shale", 1024 * KIB), ("serde_json", 200 * KIB), ("std", 600 * KIB), ("egui", 300 * KIB), ("[merged strings]", 50 * KIB)]);
        r.programs = vec![Program {
            name: "shale-source-zammad".into(),
            id: None,
            totals: Some(keys_of("shale_source_zammad", &[("shale_source_zammad", 900 * KIB), ("shale_addon_zammad", 400 * KIB), ("serde_json", 150 * KIB), ("std", 500 * KIB), ("[merged strings]", 40 * KIB)])),
            shipped: Some(Shipped { bytes: 3_000_000, gzip: 1_000_000 }),
        }];
        r
    }

    // spec: BUILD-069
    #[test]
    fn build_069_a_crate_in_two_programs_is_listed_with_the_bytes_in_each_and_what_is_there_more_than_once() {
        let md = render(&two_programs());
        for needle in [
            "## Carried by several programs",
            "2 crates are in two or more programs; **650.0 KiB** of them is there more than once",
            "| `std` | `shale` 600.0 KiB, `shale-source-zammad` 500.0 KiB | 1.07 MiB | 500.0 KiB |",
            "| `serde_json` | `shale` 200.0 KiB, `shale-source-zammad` 150.0 KiB | 350.0 KiB | 150.0 KiB |",
        ] {
            assert!(md.contains(needle), "{needle} is missing in\n{md}");
        }
        // a crate of one program, the program's own crate and the linker's labels are not carried
        let from = md.find("## Carried by several programs").unwrap();
        let carried = &md[from..];
        let carried = &carried[..carried[3..].find("\n## ").map_or(carried.len(), |i| i + 3)];
        assert!(!carried.contains("\n| `egui`") && !carried.contains("\n| `shale` ") && !carried.contains("\n| `shale_source_zammad`") && !carried.contains("[merged strings]"), "{carried}");
        // with one measured program there is nothing to compare
        let mut one = two_programs();
        one.programs[0].totals = None;
        assert!(render(&one).contains("Fewer than two programs were measured"));
        assert!(render(&report()).contains("Fewer than two programs were measured"));
    }

    // spec: BUILD-069
    #[test]
    fn build_069_the_shipped_programs_are_a_table_with_the_total_and_the_goal_stays_with_shale() {
        let md = render(&two_programs());
        for needle in [
            "## The shipped programs",
            "Verdict: **goal met (8.72 MB below the goal of 100.00 MB)**",
            "| Program | Unpacked | Compressed (gzip, estimate) |",
            "| `shale` | 91.28 MB (87.05 MiB) | 30.50 MB (29.09 MiB) |",
            "| `shale-source-zammad` | 3.00 MB (2.86 MiB) | 1.00 MB (976.6 KiB) |",
            "| **all together** | **94.28 MB (89.91 MiB)** | 31.50 MB",
            "All programs together are 94.28 MB: 5.72 MB below the 100 MB of the goal. The goal is about `shale` alone",
            "| 0.8.0 | 2026-11-25 | 14.0 KiB | 87.05 MiB | 29.09 MiB | – | 87.05 MiB |",
        ] {
            assert!(md.contains(needle), "{needle} is missing in\n{md}");
        }
        // the shipped programs come before the pie and the helper has a section of its own
        assert!(md.find("## The shipped programs").unwrap() < md.find("![Size by group of crates]").unwrap());
        assert!(md.contains("## The helper program `shale-source-zammad`") && md.contains("| Own code (`shale_source_zammad` and the crates of Shale) |"), "{md}");
        assert!(md.contains("\n| `shale_addon_zammad` | 400.0 KiB |"), "{md}");
        // the total says what is missing, and the sum beyond the goal is a plain number
        let mut more = two_programs();
        more.programs[0].shipped = Some(Shipped { bytes: 20_000_000, gzip: 1 });
        more.programs.push(Program { name: "shale-source-x".into(), id: None, totals: None, shipped: None });
        let md = render(&more);
        assert!(md.contains("| `shale-source-x` | not measured | not measured |"), "{md}");
        assert!(md.contains("All programs together are 111.28 MB (without `shale-source-x`: not measured): 11.28 MB above the 100 MB of the goal."), "{md}");
        assert!(md.contains("Verdict: **goal met") && md.contains("## The helper program `shale-source-x`\n\nNot measured: this run had no linker map of this program"), "{md}");
        // a build with no helper has no such table and no section
        let md = render(&report());
        assert!(!md.contains("| Program |") && !md.contains("## The helper program") && !md.contains("all together"), "{md}");
    }

    // spec: BUILD-069
    #[test]
    fn build_069_the_history_of_the_helpers_is_a_file_that_takes_any_number_and_reads_old_versions() {
        let row = |v: &str, p: &str, bytes: Option<u64>| ProgRow { version: v.into(), program: p.into(), shipped: bytes.map(|bytes| Shipped { bytes, gzip: bytes / 3 }), loaded: bytes.map(|b| b * 2) };
        let rows = with_programs(Vec::new(), "0.9.0", vec![row("0.9.0", "shale-source-a", Some(30)), row("0.9.0", "shale-source-b", None)]);
        let rows = with_programs(rows, "0.9.1", vec![row("0.9.1", "shale-source-a", Some(60))]);
        let rows = with_programs(rows, "0.9.0", vec![row("0.9.0", "shale-source-a", Some(33)), row("0.9.0", "shale-source-b", Some(9)), row("0.9.0", "shale-source-c", Some(4))]);
        assert_eq!(
            rows.iter().map(|r| (r.version.as_str(), r.program.as_str())).collect::<Vec<_>>(),
            [("0.9.1", "shale-source-a"), ("0.9.0", "shale-source-a"), ("0.9.0", "shale-source-b"), ("0.9.0", "shale-source-c")],
            "a rerun replaces all rows of its version"
        );
        let text = programs_tsv_text(&rows);
        assert!(text.starts_with("# size-programs\nversion\tprogram\tunpacked\tcompressed\tloaded\n0.9.1\tshale-source-a\t60\t20\t120\n"), "{text}");
        assert_eq!(parse_programs_tsv(&text), Some(rows.clone()));
        // a program that was not measured has empty cells
        let none = programs_tsv_text(&[row("1", "p", None)]);
        assert!(none.ends_with("1\tp\t\t\t\n"), "{none:?}");
        assert_eq!(parse_programs_tsv(&none).unwrap()[0].shipped, None);
        // an older file with fewer columns is read as not measured; garbage is refused
        let old = parse_programs_tsv("# size-programs\nversion\tprogram\n0.8.0\tshale-source-a\n").unwrap();
        assert_eq!((old[0].shipped, old[0].loaded), (None, None));
        assert_eq!(parse_programs_tsv("version\tprogram\n"), None);
        assert_eq!(parse_programs_tsv("# size-programs\nversion\tprogram\tunpacked\nv\tp\tx\n"), None);
        assert_eq!(parse_programs_tsv("# size-programs\nversion\tprogram\tunpacked\nv\tp\n"), None);
        // the history table adds the helpers of a version and the sum
        let mut r = report();
        r.program_history = vec![row("0.8.0", "shale-source-a", Some(3_000_000)), row("0.8.0", "shale-source-b", Some(1_000_000)), row("0.7.0", "shale-source-a", Some(5))];
        let md = render(&r);
        assert!(md.contains("| 0.8.0 | 2026-11-25 | 14.0 KiB | 87.05 MiB | 29.09 MiB | 3.81 MiB | 90.87 MiB |"), "{md}");
    }

    const GRAPH: &str = r#"{
  "workspace_members": ["s 1", "z 1", "x 1"],
  "packages": [
    {"id": "s 1", "name": "shale", "version": "1", "targets": [{"name": "shale", "kind": ["bin"]}], "dependencies": [], "features": {}},
    {"id": "z 1", "name": "shale-addon-zammad", "version": "1", "targets": [{"name": "shale_addon_zammad", "kind": ["lib"]}, {"name": "shale-source-zammad", "kind": ["bin"]}], "dependencies": [], "features": {}},
    {"id": "x 1", "name": "shale-addon-x", "version": "1", "targets": [{"name": "shale-source-x", "kind": ["bin"]}], "dependencies": [], "features": {}},
    {"id": "d 1", "name": "serde", "version": "1", "targets": [{"name": "serde", "kind": ["lib"]}], "dependencies": [], "features": {}}
  ],
  "resolve": {"root": "s 1", "nodes": [
    {"id": "s 1", "deps": [{"pkg": "d 1", "dep_kinds": [{"kind": null}]}]},
    {"id": "z 1", "deps": [{"pkg": "d 1", "dep_kinds": [{"kind": null}]}]},
    {"id": "x 1", "deps": []},
    {"id": "d 1", "deps": []}
  ]}
}"#;

    // spec: BUILD-069
    #[test]
    fn build_069_a_helper_that_is_added_to_the_workspace_is_found_and_one_without_a_map_is_not_measured() {
        let tmp = Tmp::new(&[("map.txt", fixture().as_bytes()), ("helper.map", helper_fixture().as_bytes()), ("deps.json", GRAPH.as_bytes()), ("zammad", &[0u8; 2048]), ("docs/.keep", b""), ("root/src/main.rs", b"fn main() {}\n")]);
        let (map, out, root, deps) = (tmp.0.join("map.txt"), tmp.0.join("docs/size-report.md"), tmp.0.join("root"), tmp.0.join("deps.json"));
        let helper_map = format!("shale-source-zammad={}", tmp.0.join("helper.map").display());
        let helper_dist = format!("shale-source-zammad={}", tmp.0.join("zammad").display());
        let base = args(&["--map", map.to_str().unwrap(), "--version", "0.9.0", "--out", out.to_str().unwrap(), "--root", root.to_str().unwrap()]);
        // the programs are listed from the graph, not from a list in the code
        assert_eq!(list_programs(&args(&["--list-programs", "--deps", deps.to_str().unwrap()])).unwrap(), "shale-addon-x\tshale-source-x\nshale-addon-zammad\tshale-source-zammad\n");
        assert!(list_programs(&args(&["--list-programs"])).unwrap_err().contains("--deps is missing"));
        assert!(list_programs(&args(&["--deps", "/nonexistent/deps.json"])).unwrap_err().contains("cannot read the dependency graph"));
        // a map for `shale` alone, no graph: no helper, the heavy dependencies are not measured, the report comes
        execute(&base, &tmp.0).unwrap();
        let md = fs::read_to_string(&out).unwrap();
        assert!(md.contains("Not measured: this run had no dependency graph") && !md.contains("## The helper program") && md.contains("Fewer than two programs"), "{md}");
        let docs = tmp.0.join("docs");
        assert_eq!(fs::read_to_string(docs.join(PROGRAMS_TSV_NAME)).unwrap(), "# size-programs\nversion\tprogram\tunpacked\tcompressed\tloaded\n");
        // with the graph: zammad has a map and a shipped file, `shale-source-x` has neither
        let mut full = base.clone();
        full.extend(args(&["--deps", deps.to_str().unwrap(), "--helper-map", &helper_map, "--helper-dist", &helper_dist]));
        execute(&full, &tmp.0).unwrap();
        let md = fs::read_to_string(&out).unwrap();
        assert!(md.contains("## The helper program `shale-source-zammad`") && md.contains("The build of the profile `size-report` of this helper is **4.0 KiB** loaded"), "{md}");
        assert!(md.contains("## The helper program `shale-source-x`\n\nNot measured: this run had no linker map"), "{md}");
        assert!(md.contains("### Heavy dependencies") && md.contains("## Heavy dependencies"), "{md}");
        assert!(md.contains("| `shale-source-x` | not measured | not measured |") && md.contains("| `shale-source-zammad` | 0.00 MB (2.0 KiB) |"), "{md}");
        let rows = parse_programs_tsv(&fs::read_to_string(docs.join(PROGRAMS_TSV_NAME)).unwrap()).unwrap();
        assert_eq!(rows.iter().map(|r| (r.program.as_str(), r.shipped.map(|s| s.bytes), r.loaded)).collect::<Vec<_>>(), [("shale-source-x", None, None), ("shale-source-zammad", Some(2048), Some(0x1000))]);
        // a rerun for the version replaces the rows; a later version keeps the earlier ones
        execute(&full, &tmp.0).unwrap();
        let mut next = full.clone();
        next[3] = "0.9.1".into();
        execute(&next, &tmp.0).unwrap();
        let rows = parse_programs_tsv(&fs::read_to_string(docs.join(PROGRAMS_TSV_NAME)).unwrap()).unwrap();
        assert_eq!(rows.len(), 4);
        // a helper that is not in the graph but is given is reported; a map that is no map is an error that names it
        let mut given = base.clone();
        given.extend(args(&["--helper-map", &format!("shale-source-y={}", tmp.0.join("zammad").display())]));
        assert!(execute(&given, &tmp.0).unwrap_err().contains("zammad: the map has no sections"));
        // a missing file of a helper is not an error: it is not measured
        let mut missing = base;
        missing.extend(args(&["--helper-map", "shale-source-y=/nonexistent/y.map"]));
        execute(&missing, &tmp.0).unwrap();
        let md = fs::read_to_string(&out).unwrap();
        assert!(md.contains("## The helper program `shale-source-y`\n\nNot measured"), "{md}");
    }

    // spec: BUILD-069
    #[test]
    fn build_069_the_arguments_of_the_helpers_and_the_graph_are_read() {
        let a = parse_args(&args(&["--map", "m", "--version", "1", "--out", "o", "--deps", "d.json", "--helper-map", "shale-source-a=a.map", "--helper-map", "shale-source-b=b.map", "--helper-dist", "shale-source-a=a"]), Path::new("/"))
            .unwrap();
        assert_eq!(a.deps.as_deref(), Some(Path::new("d.json")));
        assert_eq!(a.helper_maps, [("shale-source-a".to_string(), PathBuf::from("a.map")), ("shale-source-b".to_string(), PathBuf::from("b.map"))]);
        assert_eq!(a.helper_dists, [("shale-source-a".to_string(), PathBuf::from("a"))]);
        let none = parse_args(&args(&["--map", "m", "--version", "1", "--out", "o"]), Path::new("/")).unwrap();
        assert!(none.deps.is_none() && none.helper_maps.is_empty() && none.helper_dists.is_empty());
        for bad in ["noequals", "=file", "name="] {
            assert!(parse_args(&args(&["--map", "m", "--version", "1", "--out", "o", "--helper-map", bad]), Path::new("/")).unwrap_err().contains("needs NAME=FILE"), "{bad}");
        }
    }
}
