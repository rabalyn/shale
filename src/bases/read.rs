//! The reader of `.base` files (QUERY-044, ADR-0052): the YAML of a base turned into [`Base`]. This is
//! the only file that knows YAML (the `serde_yaml` crate; it is deprecated upstream, see ADR-0052, so
//! a later swap touches this file alone). The text is checked against the limits before it is parsed,
//! the parsed tree against its depth and size, and nothing in here panics on any input.

use super::{Base, Filter, GroupBy, Sort, View};
use serde_yaml::Value;

/// The largest `.base` file that is read (QUERY-044).
pub const MAX_BYTES: usize = 256 * 1024;
/// The deepest nesting of the YAML tree.
pub const MAX_DEPTH: usize = 24;
/// The most nodes (keys, values, list items) the YAML tree has.
pub const MAX_NODES: usize = 20_000;
/// The most views a base has.
pub const MAX_VIEWS: usize = 32;
/// The deepest nesting of `and`, `or` and `not` in a filter.
pub const MAX_FILTER_DEPTH: usize = 12;

/// Whether `text` has what looks like a YAML alias (`*name`). The parser expands an alias into a copy of what it names, so a few
/// kilobytes of aliases nest into a tree of billions of values before the checks of size and depth can run; a base has no use for
/// them (QUERY-044), so they are refused before the text is parsed. The scan errs on the safe side: a `*` that starts a node (the
/// first thing of a line, or after `-`, `:`, `?`, `[`, `{` or `,`) and is followed by a name counts; a `*` inside a quoted text,
/// after a `#` that starts a comment or in the middle of a plain text (`price * 2`, `a*b`) does not. A quote counts only where a
/// text starts and ends with its line, so a stray quote in a block text cannot hide an alias that follows it.
fn has_alias(text: &str) -> bool {
    text.split(['\n', '\r']).any(line_has_alias)
}

fn line_has_alias(line: &str) -> bool {
    let bytes = line.as_bytes();
    // the last byte that is not a space or a tab: what a node starts after
    let mut before: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let starts_node = matches!(before, None | Some(b'-' | b':' | b'?' | b'[' | b'{' | b','));
        match c {
            b' ' | b'\t' => {
                i += 1;
                continue;
            }
            b'#' if i == 0 || matches!(bytes[i - 1], b' ' | b'\t') => return false,
            b'*' if starts_node && bytes.get(i + 1).is_some_and(|n| !matches!(n, b' ' | b'\t' | b',' | b']' | b'}')) => return true,
            b'"' if starts_node => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'\'' if starts_node => {
                i += 1;
                while i < bytes.len() && !(bytes[i] == b'\'' && bytes.get(i + 1) != Some(&b'\'')) {
                    i += if bytes[i] == b'\'' { 2 } else { 1 };
                }
            }
            _ => {}
        }
        before = Some(c);
        i += 1;
    }
    false
}

/// Read the text of a `.base` file. The error says what is wrong, for the frame of the view.
pub fn read(text: &str) -> Result<Base, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("The base is larger than {} KiB", MAX_BYTES / 1024));
    }
    if has_alias(text) {
        return Err("A base has no use for YAML aliases (`*name`); write the value out".into());
    }
    let root: Value = serde_yaml::from_str(text).map_err(|e| format!("The base is not valid YAML: {e}"))?;
    let (mut nodes, mut deepest) = (0, 0);
    measure(&root, 1, &mut nodes, &mut deepest);
    if deepest > MAX_DEPTH {
        return Err(format!("The base is nested deeper than {MAX_DEPTH} levels"));
    }
    if nodes > MAX_NODES {
        return Err(format!("The base has more than {MAX_NODES} entries"));
    }
    let map = match &root {
        Value::Mapping(m) => m,
        Value::Null => return Ok(Base::default()),
        _ => return Err("A base is a YAML map with filters, formulas, properties and views".into()),
    };
    let mut base = Base::default();
    if let Some(f) = get(map, "filters") {
        base.filters = Some(filter(f, 1)?);
    }
    base.formulas = pairs(get(map, "formulas"), "formulas")?;
    base.summaries = pairs(get(map, "summaries"), "summaries")?;
    if let Some(Value::Mapping(props)) = get(map, "properties") {
        for (k, v) in props {
            let (Some(key), Value::Mapping(body)) = (scalar(k), v) else { continue };
            if let Some(name) = get(body, "displayName").and_then(scalar) {
                base.properties.insert(key, name);
            }
        }
    }
    match get(map, "views") {
        None | Some(Value::Null) => {}
        Some(Value::Sequence(items)) => {
            if items.len() > MAX_VIEWS {
                return Err(format!("The base has more than {MAX_VIEWS} views"));
            }
            for (i, item) in items.iter().enumerate() {
                base.views.push(view(item, i)?);
            }
        }
        Some(_) => return Err("“views” is a list of views".into()),
    }
    Ok(base)
}

/// The depth and the number of nodes of a value.
fn measure(v: &Value, depth: usize, nodes: &mut usize, deepest: &mut usize) {
    *nodes += 1;
    *deepest = (*deepest).max(depth);
    if *nodes > MAX_NODES || depth > MAX_DEPTH {
        return;
    }
    match v {
        Value::Sequence(items) => items.iter().for_each(|i| measure(i, depth + 1, nodes, deepest)),
        Value::Mapping(m) => m.iter().for_each(|(k, i)| {
            measure(k, depth + 1, nodes, deepest);
            measure(i, depth + 1, nodes, deepest);
        }),
        Value::Tagged(t) => measure(&t.value, depth + 1, nodes, deepest),
        _ => {}
    }
}

fn get<'a>(map: &'a serde_yaml::Mapping, key: &str) -> Option<&'a Value> {
    map.get(key)
}

/// A scalar as text (a number or a boolean as it would be written); none for a map, a list or null.
fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `name: text` pairs of a map (the formulas, the summaries), in file order.
fn pairs(v: Option<&Value>, what: &str) -> Result<Vec<(String, String)>, String> {
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Mapping(m)) => Ok(m.iter().filter_map(|(k, v)| Some((scalar(k)?, scalar(v)?))).collect()),
        Some(_) => Err(format!("“{what}” is a map of names and expressions")),
    }
}

/// A filter: a string, or a map with one of `and`, `or`, `not` that holds a list of filters.
fn filter(v: &Value, depth: usize) -> Result<Filter, String> {
    if depth > MAX_FILTER_DEPTH {
        return Err(format!("A filter is nested deeper than {MAX_FILTER_DEPTH} levels"));
    }
    match v {
        Value::String(s) => Ok(Filter::Expr(s.clone())),
        Value::Bool(b) => Ok(Filter::Expr(b.to_string())),
        Value::Mapping(m) => {
            let mut found = None;
            for (k, items) in m {
                let key = scalar(k).unwrap_or_default();
                if !matches!(key.as_str(), "and" | "or" | "not") {
                    return Err(format!("A filter has and, or or not, not “{key}”"));
                }
                if found.is_some() {
                    return Err("A filter has one of and, or and not".into());
                }
                let Value::Sequence(items) = items else { return Err(format!("“{key}” is a list of filters")) };
                let children = items.iter().map(|i| filter(i, depth + 1)).collect::<Result<Vec<_>, _>>()?;
                found = Some(match key.as_str() {
                    "and" => Filter::And(children),
                    "or" => Filter::Or(children),
                    _ => Filter::Not(children),
                });
            }
            found.ok_or_else(|| "A filter is a string or has and, or or not".to_string())
        }
        _ => Err("A filter is a string or has and, or or not".into()),
    }
}

/// A sort or a group: `property` and `direction` (`ASC` or `DESC`).
fn direction(map: &serde_yaml::Mapping) -> bool {
    get(map, "direction").and_then(scalar).is_some_and(|d| d.eq_ignore_ascii_case("desc"))
}

fn view(v: &Value, at: usize) -> Result<View, String> {
    let Value::Mapping(m) = v else { return Err(format!("View {} is not a map", at + 1)) };
    let mut view = View { kind: get(m, "type").and_then(scalar).unwrap_or_else(|| "table".into()), name: get(m, "name").and_then(scalar).unwrap_or_default(), ..View::default() };
    if let Some(f) = get(m, "filters") {
        view.filters = Some(filter(f, 1)?);
    }
    if let Some(Value::Sequence(items)) = get(m, "order") {
        view.order = items.iter().filter_map(scalar).collect();
    }
    if let Some(Value::Sequence(items)) = get(m, "sort") {
        for item in items {
            if let Value::Mapping(s) = item {
                if let Some(property) = get(s, "property").and_then(scalar) {
                    view.sort.push(Sort { property, descending: direction(s) });
                }
            }
        }
    }
    if let Some(Value::Mapping(g)) = get(m, "groupBy") {
        if let Some(property) = get(g, "property").and_then(scalar) {
            view.group_by = Some(GroupBy { property, descending: direction(g), order: None });
        }
    }
    // `groupOrder` is a key of the view: the groups to show and their order, `null` for no value
    if let (Some(Value::Sequence(items)), Some(g)) = (get(m, "groupOrder"), view.group_by.as_mut()) {
        g.order = Some(items.iter().map(scalar).collect());
    }
    view.limit = get(m, "limit").and_then(|l| l.as_u64()).map(|n| n as usize);
    view.summaries = pairs(get(m, "summaries"), "summaries")?;
    view.image = get(m, "image").and_then(scalar);
    view.card_size = get(m, "cardSize").and_then(|c| c.as_f64());
    Ok(view)
}
