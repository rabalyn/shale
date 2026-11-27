//! The filters of a view, translated into the query language (QUERY-044, ADR-0052). What the query
//! language says exactly is written as a query; every other part is handed back by its text, to be
//! evaluated per note over the notes the query finds (QUERY-048), or to be named in a notice.
//!
//! The rule that keeps a result right: a part is written as a query only when the query finds exactly
//! the notes the expression is true for. A part that is under an `or` or a `not` is translated
//! whole or not at all, because a half of it would make the notes the other half finds go missing.

use super::expr::{self, Expr, Op};
use super::{Base, Filter, View};

/// A query that matches every note (a file name has at least a character).
pub const ALL: &str = "file:/./";

/// What the filters of a view come to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translated {
    /// the query of the parts that translate, in the language of QUERY-001 to QUERY-043
    pub query: String,
    /// the parts that do not translate, as they are written; all of them must be true of a note
    pub residual: Vec<String>,
}

/// The filters of the base and of the view, all of them true (a view's filters are ANDed with the global ones).
pub fn view_filters(base: &Base, view: &View) -> Translated {
    let mut parts = Vec::new();
    let mut residual = Vec::new();
    for f in [&base.filters, &view.filters].into_iter().flatten() {
        conjunction(f, &mut parts, &mut residual);
    }
    let query = if parts.is_empty() { ALL.to_string() } else { parts.join(" AND ") };
    Translated { query, residual }
}

/// The parts of `f` that must all be true: the ones that translate go to `parts`, the others to `residual`.
fn conjunction(f: &Filter, parts: &mut Vec<String>, residual: &mut Vec<String>) {
    match f {
        Filter::And(children) => children.iter().for_each(|c| conjunction(c, parts, residual)),
        Filter::Expr(text) => match expr::parse(text) {
            Ok(e) => expression_conjunction(&e, Some(text), parts, residual),
            Err(why) => residual.push(format!("{text} ({why})")),
        },
        other => match exact(other) {
            Ok(q) => parts.push(q),
            Err(text) => residual.push(text),
        },
    }
}

/// The parts of an expression that must all be true; `original` is its text when it is the whole expression of a filter.
fn expression_conjunction(e: &Expr, original: Option<&str>, parts: &mut Vec<String>, residual: &mut Vec<String>) {
    if let Expr::Binary(Op::And, a, b) = e {
        expression_conjunction(a, None, parts, residual);
        expression_conjunction(b, None, parts, residual);
        return;
    }
    match query_of(e) {
        Ok(q) => parts.push(q),
        Err(()) => residual.push(original.map_or_else(|| e.to_string(), str::to_string)),
    }
}

/// `f` as one query that finds exactly what it says, or its text when it cannot be written as one. The
/// text of a group is the whole group as one expression (`(a || b)`), so that evaluating it is the same
/// as the filter (QUERY-044, QUERY-048); a group that cannot be turned into one says why (`or:` with no filter).
fn exact(f: &Filter) -> Result<String, String> {
    exact_parts(f).map_err(|why| match f {
        Filter::Expr(_) => why,
        Filter::And(c) | Filter::Or(c) | Filter::Not(c) if c.is_empty() => why,
        group => expression_text(group),
    })
}

/// A filter as one expression: its parts joined by `&&`, `||` or `!(… || …)`.
fn expression_text(f: &Filter) -> String {
    let join = |children: &[Filter], op: &str| children.iter().map(|c| format!("({})", expression_text(c))).collect::<Vec<_>>().join(op);
    match f {
        Filter::Expr(text) => text.clone(),
        Filter::And(c) => join(c, " && "),
        Filter::Or(c) => join(c, " || "),
        Filter::Not(c) => format!("!({})", join(c, " || ")),
    }
}

fn exact_parts(f: &Filter) -> Result<String, String> {
    match f {
        Filter::Expr(text) => match expr::parse(text) {
            Ok(e) => query_of(&e).map_err(|()| text.clone()),
            Err(why) => Err(format!("{text} ({why})")),
        },
        Filter::And(children) if children.is_empty() => Ok(ALL.to_string()),
        Filter::And(children) => Ok(format!("({})", children.iter().map(exact).collect::<Result<Vec<_>, _>>()?.join(" AND "))),
        Filter::Or(children) if children.is_empty() => Err("or: with no filter".into()),
        Filter::Or(children) => Ok(format!("({})", children.iter().map(exact).collect::<Result<Vec<_>, _>>()?.join(" OR "))),
        Filter::Not(children) if children.is_empty() => Err("not: with no filter".into()),
        Filter::Not(children) => Ok(format!("NOT ({})", children.iter().map(exact).collect::<Result<Vec<_>, _>>()?.join(" OR "))),
    }
}

/// The key of a property of the front matter that an expression names: `status`, `note.status`,
/// `note["status"]`. The names `file`, `formula` and `this` are no properties.
fn property(e: &Expr) -> Option<&str> {
    let key = match e {
        Expr::Ident(name) if !matches!(name.as_str(), "file" | "note" | "formula" | "this") => name,
        Expr::Member(o, name) if matches!(&**o, Expr::Ident(n) if n == "note") => name,
        Expr::Index(o, i) if matches!(&**o, Expr::Ident(n) if n == "note") => match &**i {
            Expr::Str(s) => s,
            _ => return None,
        },
        _ => return None,
    };
    let ok = key.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    ok.then_some(key.as_str())
}

/// `file.name` and the like: the member `name` of `file`.
fn file_member(e: &Expr, name: &str) -> bool {
    matches!(e, Expr::Member(o, n) if n == name && matches!(&**o, Expr::Ident(f) if f == "file"))
}

/// The text of a literal as a value of a property term, none when the query language could not read it back.
fn value_text(e: &Expr) -> Option<String> {
    let text = match e {
        Expr::Str(s) => s.trim().to_string(),
        Expr::Num(n) => n.to_string(),
        Expr::Bool(b) => b.to_string(),
        _ => return None,
    };
    let bad = text.is_empty() || text.contains(['[', ']', '\n']) || text.eq_ignore_ascii_case("null");
    (!bad).then_some(text)
}

/// A name of a tag as `#tag`: letters, digits, `_`, `-` and `/`.
fn tag_term(tag: &str) -> Option<String> {
    let tag = tag.trim().trim_start_matches('#');
    let ok = !tag.is_empty() && tag.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'));
    ok.then(|| format!("#{tag}"))
}

/// A word as the value of a field: quoted when it has white space; none when it has a wildcard or a quote.
fn word(text: &str) -> Option<String> {
    if text.is_empty() || text.contains(['*', '?', '"', '(', ')']) {
        return None;
    }
    Some(if text.contains(char::is_whitespace) { format!("\"{text}\"") } else { text.to_string() })
}

/// A part of an expression as a query that finds exactly the notes it is true for.
fn query_of(e: &Expr) -> Result<String, ()> {
    match e {
        Expr::Binary(Op::And, a, b) => Ok(format!("({} AND {})", query_of(a)?, query_of(b)?)),
        Expr::Binary(Op::Or, a, b) => Ok(format!("({} OR {})", query_of(a)?, query_of(b)?)),
        Expr::Not(x) => Ok(format!("NOT ({})", query_of(x)?)),
        Expr::Binary(op @ (Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge), l, r) => {
            // the property on the left; `5 < x` is `x > 5`
            let (key, op, value) = match (property(l), property(r)) {
                (Some(k), None) => (k, *op, &**r),
                (None, Some(k)) => (k, op.flipped(), &**l),
                _ => return Err(()),
            };
            if matches!(value, Expr::Null) {
                return match op {
                    Op::Eq => Ok(format!("(NOT [{key}] OR [{key}:null])")),
                    Op::Ne => Ok(format!("([{key}] AND NOT [{key}:null])")),
                    _ => Err(()),
                };
            }
            let text = value_text(value).ok_or(())?;
            // a value that the query would read as a comparison or a pattern is not a plain value
            if matches!(op, Op::Eq | Op::Ne) && (text.starts_with(['<', '>', '!', '/']) || (text.len() > 1 && text.starts_with('='))) {
                return Err(());
            }
            // (a date is only compared with a date: `due` is the property of the day terms, QUERY-003)
            Ok(match op {
                Op::Eq => format!("[{key}:{text}]"),
                Op::Ne => format!("NOT [{key}:{text}]"),
                Op::Lt => format!("[{key}:<{text}]"),
                Op::Le => format!("[{key}:<={text}]"),
                Op::Gt => format!("[{key}:>{text}]"),
                _ => format!("[{key}:>={text}]"),
            })
        }
        Expr::Call(callee, args) => {
            let Expr::Member(object, method) = &**callee else { return Err(()) };
            let texts: Vec<&str> = args.iter().map(|a| if let Expr::Str(s) = a { Ok(s.as_str()) } else { Err(()) }).collect::<Result<_, _>>()?;
            match (method.as_str(), &**object, texts.as_slice()) {
                ("hasTag", Expr::Ident(f), tags) if f == "file" && !tags.is_empty() => {
                    let terms = tags.iter().map(|t| tag_term(t)).collect::<Option<Vec<_>>>().ok_or(())?;
                    Ok(if terms.len() == 1 { terms[0].clone() } else { format!("({})", terms.join(" OR ")) })
                }
                ("inFolder", Expr::Ident(f), [folder]) if f == "file" => {
                    let folder = folder.trim().trim_matches('/');
                    if folder.is_empty() {
                        return Ok(ALL.to_string());
                    }
                    Ok(format!("path:{}", word(&format!("{folder}/")).ok_or(())?))
                }
                ("contains", object, [tag]) if file_member(object, "tags") || matches!(object, Expr::Ident(n) if n == "tags") || matches!(object, Expr::Member(o, n) if n == "tags" && matches!(&**o, Expr::Ident(i) if i == "note")) => {
                    tag_term(tag).ok_or(())
                }
                ("contains", object, [part]) if file_member(object, "name") => Ok(format!("file:{}", word(part.trim()).ok_or(())?)),
                _ => Err(()),
            }
        }
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bases::read::read;

    /// The filters of the first view of a base whose YAML is `yaml`.
    fn first(yaml: &str) -> Translated {
        let base = read(yaml).expect("a base");
        view_filters(&base, &base.views[0])
    }

    fn of(filter: &str) -> Translated {
        first(&format!("filters:\n  and:\n    - {filter}\nviews:\n  - type: table\n"))
    }

    // spec: QUERY-044
    #[test]
    fn query_044_tags_folders_and_properties_translate() {
        assert_eq!(of("'file.hasTag(\"project\")'").query, "#project");
        assert_eq!(of("'file.hasTag(\"a\", \"b\")'").query, "(#a OR #b)");
        assert_eq!(of("'file.inFolder(\"Projects\")'").query, "path:Projects/");
        assert_eq!(of("'file.inFolder(\"My Projects/\")'").query, "path:\"My Projects/\"");
        assert_eq!(of("'status == \"done\"'").query, "[status:done]");
        assert_eq!(of("'note.status != \"done\"'").query, "NOT [status:done]");
        assert_eq!(of("'price > 5'").query, "[price:>5]");
        assert_eq!(of("'5 <= price'").query, "[price:>=5]");
        assert_eq!(of("'note[\"rank\"] < 3.5'").query, "[rank:<3.5]");
        assert_eq!(of("'file.name.contains(\"meeting\")'").query, "file:meeting");
        assert_eq!(of("'tags.contains(\"x\")'").query, "#x");
        assert_eq!(of("'status == null'").query, "(NOT [status] OR [status:null])");
        assert!(of("'status != null'").residual.is_empty());
        assert!(of("'file.hasTag(\"project\")'").residual.is_empty());
    }

    // spec: QUERY-044
    #[test]
    fn query_044_and_or_not_combine_and_a_view_adds_to_the_global_filters() {
        let t = first("filters:\n  and:\n    - file.hasTag(\"a\")\n    - or:\n        - status == \"x\"\n        - status == \"y\"\n    - not:\n        - file.hasTag(\"b\")\nviews:\n  - type: table\n    filters:\n      and:\n        - 'file.inFolder(\"F\")'\n");
        assert_eq!(t.query, "#a AND ([status:x] OR [status:y]) AND NOT (#b) AND path:F/");
        assert!(t.residual.is_empty());
        assert_eq!(first("views:\n  - type: table\n").query, ALL);
        assert_eq!(of("'file.hasTag(\"a\") && status == \"b\"'").query, "#a AND [status:b]");
    }

    // spec: QUERY-044, QUERY-048
    #[test]
    fn query_044_a_group_that_does_not_translate_is_handed_back_whole_so_that_evaluating_it_is_the_filter() {
        let t = first("filters:\n  or:\n    - file.hasTag(\"a\")\n    - not:\n        - due < today()\n        - 'price * 2 > 3'\nviews:\n  - type: table\n");
        assert_eq!(t.query, ALL);
        assert_eq!(t.residual, vec!["(file.hasTag(\"a\")) || (!((due < today()) || (price * 2 > 3)))".to_string()]);
        assert!(expr::parse(&t.residual[0]).is_ok());
    }

    // spec: QUERY-044
    #[test]
    fn query_044_what_does_not_translate_is_handed_back_by_its_text() {
        let t = of("'file.ext == \"md\"'");
        assert_eq!(t.query, ALL);
        assert_eq!(t.residual, vec!["file.ext == \"md\"".to_string()]);
        let t = of("'file.hasTag(\"a\") && price * 2 > 3'");
        assert_eq!(t.query, "#a");
        assert_eq!(t.residual, vec!["((price * 2) > 3)".to_string()]);
        // under an `or`, a part that does not translate takes the whole group with it
        let t = first("filters:\n  or:\n    - file.hasTag(\"a\")\n    - due < today()\nviews:\n  - type: table\n");
        assert_eq!(t.query, ALL);
        assert_eq!(t.residual.len(), 1);
        let t = of("'status =='");
        assert!(t.residual[0].contains("status =="), "{:?}", t.residual);
        // a value the query language would read as something else stays an expression
        assert!(!of("'status == \"<5\"'").residual.is_empty());
        assert!(!of("'status == \"null\"'").residual.is_empty());
    }
}
