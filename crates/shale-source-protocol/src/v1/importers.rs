//! The importer contribution point (EXT-143 to EXT-148, #1147): what the manifest's `[[importers]]` declares, and the messages
//! of one import run. An importer reads a folder the host unpacked and checked (EXT-145) and **proposes** notes and files; it
//! writes nothing to the vault (EXT-146, EXT-147). Protocol feature `importers` ([`crate::feature::IMPORTERS`]): the methods
//! are used only when both sides list it.

use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_SMALL_LIST, MAX_TEXT};
use crate::BlobHandle;
use serde::{Deserialize, Serialize};

/// What an importer reads (EXT-144).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    /// a folder
    Folder,
    /// an archive of one of the kinds the manifest lists
    Archive,
    /// either
    FolderOrArchive,
}

impl InputKind {
    pub fn takes_folder(self) -> bool {
        matches!(self, InputKind::Folder | InputKind::FolderOrArchive)
    }

    pub fn takes_archive(self) -> bool {
        matches!(self, InputKind::Archive | InputKind::FolderOrArchive)
    }
}

/// The archive kinds the host can unpack (EXT-145).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArchiveKind {
    #[serde(rename = "tar")]
    Tar,
    #[serde(rename = "tar.gz")]
    TarGz,
    #[serde(rename = "tgz")]
    Tgz,
}

impl ArchiveKind {
    /// The file name suffix that goes with the kind.
    pub fn suffix(self) -> &'static str {
        match self {
            ArchiveKind::Tar => ".tar",
            ArchiveKind::TarGz => ".tar.gz",
            ArchiveKind::Tgz => ".tgz",
        }
    }
}

/// What the manifest says an importer takes at most; the host caps it at its own limits (EXT-144).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

/// One `[[importers]]` entry of a manifest (EXT-144).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterDecl {
    /// The key is `<addon-id>/<id>`.
    pub id: String,
    pub name: String,
    /// The menu and palette text, plain, at most 80 characters.
    pub menu_label: String,
    pub input: InputKind,
    /// The archive kinds it takes (the host unpacks them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archive: Vec<ArchiveKind>,
    /// The parts of the input the importer reads, as `/`-separated paths below the input's root (`data/pages`, `conf/local.php`); the
    /// host matches them at the root and below one top folder. A link or a special file anywhere else is not looked at; one inside is
    /// left out and said (EXT-145). Empty: the importer reads everything, and a link anywhere refuses the input.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
    #[serde(default)]
    pub limits: ImporterLimits,
    /// The short word of the command line: `shale import <cli_alias> <source> --folder <new folder>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_alias: Option<String>,
    /// Must be false: an importer reads a folder and has no network (EXT-144, EXT-146).
    #[serde(default)]
    pub network: bool,
}

/// The longest `name` and `menu_label`, in characters (EXT-144).
pub const MAX_LABEL: usize = 80;

pub(crate) fn plain_part(field: &str, text: &str) -> Result<(), ValidationError> {
    let ok = !text.is_empty() && text.len() <= 48 && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') && !text.starts_with(['-', '_']);
    if ok {
        Ok(())
    } else {
        Err(fail(field, format!("{text:?} is not 1 to 48 characters of a-z, 0-9, - and _ that start with a letter or digit")))
    }
}

impl Validate for ImporterDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        plain_part("importers.id", &self.id)?;
        for (field, text) in [("importers.name", &self.name), ("importers.menu_label", &self.menu_label)] {
            if text.trim().is_empty() || text.chars().count() > MAX_LABEL || text.chars().any(char::is_control) {
                return Err(fail(field, format!("is not plain text of 1 to {MAX_LABEL} characters")));
            }
        }
        if let Some(alias) = &self.cli_alias {
            plain_part("importers.cli_alias", alias)?;
        }
        if self.network {
            return Err(fail("importers.network", "an importer reads a folder and has no network"));
        }
        if self.input.takes_archive() && self.archive.is_empty() {
            return Err(fail("importers.archive", "names no archive kind though the importer takes an archive"));
        }
        check_len("importers.archive", self.archive.len(), MAX_SMALL_LIST)?;
        check_len("importers.reads", self.reads.len(), MAX_SMALL_LIST)?;
        for part in &self.reads {
            let ok = !part.is_empty() && part.len() <= 128 && !part.contains('\\') && !part.starts_with('/') && part.split('/').all(|c| !c.is_empty() && c != ".." && c != "." && !c.chars().any(char::is_control));
            if !ok {
                return Err(fail("importers.reads", format!("{part:?} is not a relative path of `/`-separated names")));
            }
        }
        Ok(())
    }
}

/// How many importers a manifest may declare.
pub const MAX_IMPORTERS: usize = 16;

/// The importers of a manifest, checked: at most [`MAX_IMPORTERS`], each valid, no id and no alias twice.
pub fn check_importers(list: &[ImporterDecl]) -> Result<(), ValidationError> {
    check_len("manifest.importers", list.len(), MAX_IMPORTERS)?;
    for (i, d) in list.iter().enumerate() {
        d.validate()?;
        if list[..i].iter().any(|o| o.id == d.id) {
            return Err(fail("importers.id", format!("{:?} is declared twice", d.id)));
        }
        if d.cli_alias.is_some() && list[..i].iter().any(|o| o.cli_alias == d.cli_alias) {
            return Err(fail("importers.cli_alias", format!("{:?} is declared twice", d.cli_alias)));
        }
    }
    Ok(())
}

/// The params of `importer/run` (feature `importers`, EXT-146): which importer, and the two folders the helper may use. `input` is
/// the folder the host unpacked and checked, read-only; `output` is the run's own folder, where the helper puts the files it proposes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterRun {
    pub importer: String,
    pub input: String,
    pub output: String,
    /// The name of the new folder the notes go to (the person chose it): the helper may use it in its report. Never a path.
    pub folder_name: String,
    /// The file or folder name of what the person chose (a name only, never a path), for the report.
    #[serde(default)]
    pub source_name: String,
    /// Links and special files of an archive that the host left out and that lie in what the importer reads (`ImporterDecl::reads`),
    /// as paths below the input: the importer says them in its report (EXT-145). A folder is not listed: the importer sees it itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// The task key the helper reports `progress` under and `tasks/cancel` names.
    pub task: String,
}

/// The most proposals in one page (EXT-146).
pub const PAGE_SIZE: usize = 500;

/// One property of a note (EXT-146, EXT-147): the host writes it as one scalar or a list, never trusting the form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    pub key: String,
    #[serde(flatten)]
    pub value: PropertyValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum PropertyValue {
    Text(String),
    /// `YYYY-MM-DD`
    Date(String),
    List(Vec<String>),
}

/// What an importer proposes (EXT-146).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Proposal {
    /// A note: `path` is relative to the new folder, with `.md`, `/` between the parts. `text` is Markdown whose links and embeds are
    /// references (`{{note:<path without .md>}}`, `{{file:<media id>}}`, EXT-147).
    Note {
        path: String,
        name_hint: String,
        text: String,
        #[serde(default)]
        properties: Vec<Property>,
        /// A text too long for one line of the protocol (1 MiB) is a file of the output folder instead, and `text` is empty.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_blob: Option<BlobHandle>,
    },
    /// A file: its id, and a file of the output folder. It has no path of its own: the host names it (EXT-147).
    File { media_id: String, blob: BlobHandle },
}

/// One page of proposals (the answer to `importer/run` and `importer/entries`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterPage {
    pub entries: Vec<Proposal>,
    /// The cursor of the next page for `importer/entries`; none: this is the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// What the run did, in the first page only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<ImporterSummary>,
}

/// What the person is told (EXT-147 point 6): plain text lines, which the host makes one line each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterSummary {
    /// "4 pages (2 of them folder notes) and 2 media files": what was made, as the end of "Imported … into …".
    pub headline: String,
    /// One line for each thing the report note lists.
    #[serde(default)]
    pub lines: Vec<String>,
    /// How many things the report lists.
    #[serde(default)]
    pub findings: u64,
    /// Notes about the source itself (a file left out), shown as warnings.
    #[serde(default)]
    pub notes: Vec<String>,
    /// The path of the report note, relative to the new folder, with `.md`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

/// The params of `importer/entries`: the next page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImporterEntries {
    pub cursor: String,
}

fn check_ref_path(field: &str, path: &str) -> Result<(), ValidationError> {
    let bad = path.is_empty() || path.starts_with('/') || path.contains(['\\', '\0']) || path.split('/').any(|s| s.is_empty() || s == "." || s == "..") || path.as_bytes().get(1) == Some(&b':');
    if bad {
        return Err(fail(field, "is not a plain relative path"));
    }
    check_text(field, path, 1024)
}

impl Validate for Proposal {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Proposal::Note { path, name_hint, text, properties, text_blob } => {
                if let Some(b) = text_blob {
                    b.validate()?;
                }
                check_ref_path("note.path", path)?;
                check_text("note.name_hint", name_hint, MAX_TEXT)?;
                check_len("note.properties", properties.len(), 64)?;
                for p in properties {
                    crate::validate::check_key("note.properties.key", &p.key)?;
                    if let PropertyValue::List(items) = &p.value {
                        check_len("note.properties.value", items.len(), 1000)?;
                    }
                }
                check_text("note.text", text, 4 << 20)
            }
            Proposal::File { media_id, blob } => {
                check_id("file.media_id", media_id)?;
                blob.validate()
            }
        }
    }
}

impl Validate for ImporterPage {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("importer.entries", self.entries.len(), PAGE_SIZE.min(MAX_ENTRIES))?;
        self.entries.iter().try_for_each(Validate::validate)?;
        if let Some(n) = &self.next {
            check_id("importer.next", n)?;
        }
        if let Some(s) = &self.summary {
            check_text("importer.summary.headline", &s.headline, MAX_TEXT)?;
            check_len("importer.summary.lines", s.lines.len(), 1000)?;
            check_len("importer.summary.notes", s.notes.len(), 1000)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{feature, Manifest};

    const TOML: &str = r#"
id = "wiki"
version = "0.1.0"

[protocol]
min = "1.0"
max = "1.1"

[[importers]]
id = "import"
name = "A wiki"
menu_label = "Import a wiki…"
input = "folder_or_archive"
archive = ["tar", "tar.gz", "tgz"]
cli_alias = "wiki"
network = false
future_field = 3
"#;

    // spec: EXT-144
    #[test]
    fn ext_144_a_manifest_with_an_importer_reads_and_an_old_reader_ignores_it() {
        let m: Manifest = toml::from_str(TOML).unwrap();
        assert_eq!(m.importers.len(), 1);
        let d = &m.importers[0];
        assert_eq!((d.id.as_str(), d.input, d.cli_alias.as_deref(), d.network), ("import", InputKind::FolderOrArchive, Some("wiki"), false));
        assert_eq!(d.archive, [ArchiveKind::Tar, ArchiveKind::TarGz, ArchiveKind::Tgz]);
        assert_eq!(d.menu_label, "Import a wiki…");
        check_importers(&m.importers).unwrap();
        m.validate().unwrap();
        // a manifest without the table has none
        let none: Manifest = toml::from_str("id = \"x\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n").unwrap();
        assert!(none.importers.is_empty());
        // an old reader (a model without the field) ignores the table: it is plain data under an unknown key
        let table: toml::Table = toml::from_str(TOML).unwrap();
        assert!(table.contains_key("importers"));
        // it round trips as JSON
        let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again.importers, m.importers);
    }

    // spec: EXT-144
    #[test]
    fn ext_144_an_importer_with_a_network_a_bad_id_a_long_label_or_no_archive_kind_is_refused() {
        let ok: Manifest = toml::from_str(TOML).unwrap();
        let d = ok.importers[0].clone();
        let bad = |f: &dyn Fn(&mut ImporterDecl)| {
            let mut x = d.clone();
            f(&mut x);
            x.validate().is_err()
        };
        assert!(bad(&|x| x.network = true));
        assert!(bad(&|x| x.id = "Big".into()));
        assert!(bad(&|x| x.id = String::new()));
        assert!(bad(&|x| x.menu_label = "x".repeat(81)));
        assert!(bad(&|x| x.name = "a\nb".into()));
        assert!(bad(&|x| x.cli_alias = Some("a b".into())));
        assert!(bad(&|x| x.archive.clear()));
        let mut folder_only = d.clone();
        folder_only.input = InputKind::Folder;
        folder_only.archive.clear();
        folder_only.validate().unwrap();
        assert!(check_importers(&[d.clone(), d.clone()]).is_err(), "an id twice");
        assert!(toml::from_str::<Manifest>(&TOML.replace("folder_or_archive", "zip")).is_err(), "an unknown input kind");
        assert!(toml::from_str::<Manifest>(&TOML.replace("\"tgz\"", "\"zip\"")).is_err(), "an unknown archive kind");
    }

    // spec: EXT-146
    #[test]
    fn ext_146_the_importer_messages_round_trip_and_a_bad_proposal_is_refused() {
        assert_eq!(feature::IMPORTERS, "importers");
        let note = Proposal::Note {
            path: "a/b.md".into(),
            name_hint: "b".into(),
            text: "x".into(),
            properties: vec![Property { key: "created".into(), value: PropertyValue::Date("2024-03-09".into()) }, Property { key: "tags".into(), value: PropertyValue::List(vec!["a".into()]) }],
            text_blob: None,
        };
        let file = Proposal::File { media_id: "ns:x.png".into(), blob: BlobHandle { path: "media/0".into(), size: 3, sha256: "0".repeat(64) } };
        let page = ImporterPage { entries: vec![note.clone(), file], next: Some("2".into()), summary: Some(ImporterSummary { headline: "2 pages".into(), ..ImporterSummary::default() }) };
        page.validate().unwrap();
        let text = serde_json::to_string(&page).unwrap();
        assert!(text.contains("\"kind\":\"note\"") && text.contains("\"type\":\"date\""), "{text}");
        assert_eq!(serde_json::from_str::<ImporterPage>(&text).unwrap(), page);
        for path in ["", "/a.md", "../a.md", "a/../b.md", "a//b.md", "a\\b.md", "C:/a.md"] {
            let p = Proposal::Note { path: path.into(), name_hint: String::new(), text: String::new(), properties: Vec::new(), text_blob: None };
            assert!(p.validate().is_err(), "{path:?}");
        }
        let too_many = ImporterPage { entries: vec![note; PAGE_SIZE + 1], ..ImporterPage::default() };
        assert!(too_many.validate().is_err());
        let bad_blob = Proposal::File { media_id: "x".into(), blob: BlobHandle { path: "../x".into(), size: 1, sha256: "0".repeat(64) } };
        assert!(bad_blob.validate().is_err());
    }
}
