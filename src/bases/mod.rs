//! Bases (#744, ADR-0052, QUERY-044 to QUERY-048): Obsidian's `.base` files, read-only.
//!
//! * [`read`] turns the YAML of a file into a [`Base`] (the only place that knows YAML);
//! * [`expr`] reads the expressions of its filters and formulas;
//! * [`translate`] turns the filters of a view into a query of the search worker (QUERY-001 to
//!   QUERY-043), and says which parts it cannot;
//! * [`plan`] makes of a view what the query block draws: the query, the columns, the sort.
//!
//! A base is only read: nothing here writes a `.base` file.

use std::collections::HashMap;

pub mod eval;
pub mod expr;
pub mod plan;
pub mod read;
pub mod tab;
pub mod translate;

/// The extension of a base file.
pub const EXTENSION: &str = "base";

/// Is `path` a `.base` file?
pub fn is_base_path(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION)) && path.file_stem().is_some_and(|s| !s.is_empty())
}

/// A filter: an expression, or `and`, `or` and `not` over more filters.
#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    Expr(String),
    /// every one is true
    And(Vec<Filter>),
    /// at least one is true
    Or(Vec<Filter>),
    /// none is true
    Not(Vec<Filter>),
}

/// How a view is ordered: a property, up or down.
#[derive(Clone, Debug, PartialEq)]
pub struct Sort {
    pub property: String,
    pub descending: bool,
}

/// How a view is grouped (`groupBy`, and `groupOrder` when the file has one).
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct GroupBy {
    pub property: String,
    pub descending: bool,
    /// the groups to show, in this order; none stands for the notes with no value (`null` in the file)
    pub order: Option<Vec<Option<String>>>,
}

/// One view of a base.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// `table`, `cards`, `list`, `map`, …: as the file says
    pub kind: String,
    pub name: String,
    pub filters: Option<Filter>,
    /// the properties shown, in order (`file.name`, `note.status`, `status`, `formula.total`)
    pub order: Vec<String>,
    pub sort: Vec<Sort>,
    pub group_by: Option<GroupBy>,
    pub limit: Option<usize>,
    /// property -> the name of a summary
    pub summaries: Vec<(String, String)>,
    /// the property that holds the cover image of a card
    pub image: Option<String>,
    pub card_size: Option<f64>,
}

impl View {
    /// The name the switcher shows: the view's own, or its type with a number.
    pub fn title(&self, at: usize) -> String {
        if self.name.trim().is_empty() {
            let mut kind = self.kind.clone();
            if let Some(c) = kind.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            format!("{kind} {}", at + 1)
        } else {
            self.name.clone()
        }
    }
}

/// A `.base` file as far as Shale reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Base {
    /// the filters of every view
    pub filters: Option<Filter>,
    /// name -> expression
    pub formulas: Vec<(String, String)>,
    /// property -> display name
    pub properties: HashMap<String, String>,
    /// name -> the formula of a custom summary
    pub summaries: Vec<(String, String)>,
    pub views: Vec<View>,
}

impl Base {
    /// The view named `name` (any case), or the first one when there is no name.
    pub fn find_view(&self, name: Option<&str>) -> Option<usize> {
        match name.map(str::trim).filter(|n| !n.is_empty()) {
            None => (!self.views.is_empty()).then_some(0),
            Some(n) => self.views.iter().enumerate().position(|(i, v)| v.title(i).to_lowercase() == n.to_lowercase()),
        }
    }

    /// The header of the column of `property`: its display name, or the name without its prefix.
    pub fn header(&self, property: &str) -> String {
        let bare = property.strip_prefix("note.").unwrap_or(property);
        self.properties.get(property).or_else(|| self.properties.get(bare)).cloned().unwrap_or_else(|| bare.strip_prefix("formula.").or_else(|| bare.strip_prefix("file.")).unwrap_or(bare).to_string())
    }
}

#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod view_tests;
