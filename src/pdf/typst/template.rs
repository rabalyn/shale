//! The Typst templates of the prototype and how a note's properties reach them (TYP-002, ADR-0053).
//!
//! A LaTeX template set has a manifest per kind (`kinds/<kind>.toml`): the class, a mapping (article,
//! book, beamer) and the fields that take a property of the note. A Typst template is a function (a
//! `#show: thesis.with(title: …, author: …)` rule), so the same three things are data here:
//! which function of which file, which [`Kind`] of document it is, and which property goes into which
//! named argument. The three templates below are **stand-ins written for this prototype**, not packages
//! of Typst Universe (nothing was downloaded): `modern-hsh-thesis` and its like would be a [`Template`]
//! of the same shape whose `file` is `@preview/modern-hsh-thesis:1.1.1` and whose `source` is empty (the
//! compile fetches the package, see the report).

use crate::thesis::Lang;

/// The document kinds of the LaTeX template sets (`Mapping`): a thesis is a book (H1 of the note is
/// the title, H2 a chapter), a publication an article (H2 a section), slides a beamer document (H2 a slide).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Thesis,
    Pub,
    Beamer,
}

/// How a property is written as an argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    /// `"text"`
    Text,
    /// `("a", "b")`: the values of a list property, or a comma separated one
    List,
    /// a bare number (`1234567`); text that is no whole number stays `"text"` (the templates of the catalogue use it)
    #[cfg(feature = "typst")]
    Number,
    /// `datetime(year: 2026, month: 11, day: 27)` from `2026-11-27`; any other text stays `"text"`
    Date,
}

/// One value of a template: a property of the note and the named argument that gets it.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub key: &'static str,
    pub arg: &'static str,
    pub kind: Arg,
    pub required: bool,
}

/// A Typst template.
#[derive(Clone, Copy, Debug)]
pub struct Template {
    pub id: &'static str,
    pub kind: Kind,
    /// What `#import` names: a file of the compile (`thesis-lite.typ`) or a package (`@preview/name:1.0.0`).
    pub file: &'static str,
    /// The function the document is shown through.
    pub function: &'static str,
    /// whether the language of the note is passed as `lang:` (the templates of Shale and most packages take it)
    pub pass_lang: bool,
    /// The source of the file, for a template that is a file; empty for a package.
    pub source: &'static str,
    pub fields: &'static [Field],
}

const fn field(key: &'static str, arg: &'static str, kind: Arg, required: bool) -> Field {
    Field { key, arg, kind, required }
}

pub const THESIS: Template = Template {
    id: "thesis-lite",
    kind: Kind::Thesis,
    file: "thesis-lite.typ",
    function: "thesis",
    pass_lang: true,
    source: include_str!("thesis-lite.typ"),
    fields: &[
        field("author", "author", Arg::Text, true),
        field("matriculation", "matriculation", Arg::Text, false),
        field("supervisor", "supervisors", Arg::List, false),
        field("faculty", "faculty", Arg::Text, false),
        field("degree", "degree", Arg::Text, false),
        field("date", "date", Arg::Date, false),
    ],
};

pub const PUB: Template = Template {
    id: "pub-lite",
    kind: Kind::Pub,
    file: "pub-lite.typ",
    function: "article",
    pass_lang: true,
    source: include_str!("pub-lite.typ"),
    fields: &[field("author", "authors", Arg::List, true), field("abstract", "abstract", Arg::Text, false), field("date", "date", Arg::Date, false)],
};

pub const BEAMER: Template = Template {
    id: "beamer-lite",
    kind: Kind::Beamer,
    file: "beamer-lite.typ",
    function: "slides",
    pass_lang: true,
    source: include_str!("beamer-lite.typ"),
    fields: &[field("author", "author", Arg::Text, false), field("institute", "institute", Arg::Text, false), field("date", "date", Arg::Date, false)],
};

/// The template of an id, for the command line.
pub fn named(id: &str) -> Option<&'static Template> {
    let own = [&THESIS, &PUB, &BEAMER].into_iter().find(|t| t.id == id || t.id.split('-').next() == Some(id));
    // a template of the catalogue (Typst Universe, TYP-009) by its id
    #[cfg(feature = "typst")]
    let own = own.or_else(|| super::packages::find(id).map(super::packages::Entry::template));
    own
}

impl Template {
    /// The lines that import the template and show the document through it. A required property the note lacks is a warning, and
    /// the argument is left out (the template's default is used).
    pub fn call(&self, fm: &[(String, Vec<String>)], title: Option<&str>, lang: Lang, warnings: &mut Vec<String>) -> String {
        let q = super::writer::string;
        let mut args = vec![format!("  title: {}", q(title.unwrap_or_default()))];
        if self.pass_lang {
            args.push(format!("  lang: {}", q(lang_code(lang))));
        }
        if title.is_none() {
            warnings.push("The note has neither a title property nor a heading: the title is empty".into());
        }
        for f in self.fields {
            let values: Vec<&String> = fm.iter().filter(|(k, _)| k == f.key).flat_map(|(_, v)| v).collect();
            let Some(first) = values.first() else {
                if f.required {
                    warnings.push(format!("The property {} is missing: {} is left out", f.key, f.arg));
                }
                continue;
            };
            let text = match f.kind {
                Arg::Text => q(first.trim()),
                Arg::List => {
                    let items: Vec<String> = if values.len() > 1 { values.iter().map(|v| v.trim().to_string()).collect() } else { first.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect() };
                    format!("({},)", items.iter().map(|i| q(i)).collect::<Vec<_>>().join(", "))
                }
                Arg::Date => date(first.trim()),
                #[cfg(feature = "typst")]
                Arg::Number if first.trim().parse::<i64>().is_ok() => first.trim().to_string(),
                #[cfg(feature = "typst")]
                Arg::Number => q(first.trim()),
            };
            args.push(format!("  {}: {text}", f.arg));
        }
        format!("#import {}: {f}\n#show: {f}.with(\n{},\n)\n", q(self.file), args.join(",\n"), f = self.function)
    }
}

fn lang_code(lang: Lang) -> &'static str {
    match lang {
        Lang::De => "de",
        Lang::En => "en",
    }
}

/// `2026-11-27` as a Typst `datetime`, any other text as a string.
fn date(text: &str) -> String {
    let parts: Vec<&str> = text.split('-').collect();
    match parts.as_slice() {
        [y, m, d] if y.len() == 4 && [y, m, d].iter().all(|p| p.parse::<u32>().is_ok()) => format!("datetime(year: {}, month: {}, day: {})", y.parse::<u32>().unwrap_or(0), m.parse::<u32>().unwrap_or(0), d.parse::<u32>().unwrap_or(0)),
        _ => super::writer::string(text),
    }
}
