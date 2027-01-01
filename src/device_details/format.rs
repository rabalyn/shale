//! The TOML of the two files. Reading is hostile input; writing has one order, one line per string and one line per list entry, so that a
//! sync or git sees a changed value as a changed line. Everything in the table is written, known or not.

use super::{Broken, DEVICE_FIELDS, MAX_FILE_BYTES, PORT_FIELDS};
use toml::{Table, Value};

/// The format of the files this program writes.
pub(super) const FORMAT: i64 = 1;

/// The order of the keys of one own field.
const FIELD_KEYS: [&str; 5] = ["id", "label", "kind", "choices", "unique"];

/// Parse a file of at most 64 KiB; a file without `format` counts as this one.
pub(super) fn parse(bytes: &[u8]) -> Result<Table, Broken> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Broken::TooBig);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Broken::NotText)?;
    let line_of = |at: usize| text.bytes().take(at).filter(|&b| b == b'\n').count() + 1;
    let table: Table = toml::from_str(text).map_err(|e| Broken::Syntax { line: line_of(e.span().map_or(0, |s| s.start)) })?;
    match table.get("format") {
        None | Some(Value::Integer(FORMAT)) => Ok(table),
        Some(Value::Integer(n)) if *n > FORMAT => Err(Broken::Newer { format: *n }),
        Some(_) => Err(Broken::Syntax { line: text.lines().position(|l| l.trim_start().starts_with("format")).map_or(1, |n| n + 1) }),
    }
}

/// A one-line basic string.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn key(k: &str) -> String {
    let bare = !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if bare {
        k.to_string()
    } else {
        quoted(k)
    }
}

/// The entries of a table: the keys of `order` first, the others sorted.
fn ordered<'a>(table: &'a Table, order: &[&str]) -> Vec<(&'a String, &'a Value)> {
    let mut out: Vec<_> = table.iter().collect();
    out.sort_by_key(|(k, _)| (order.iter().position(|o| o == k).unwrap_or(order.len()), k.as_str()));
    out
}

/// A value on one line.
fn inline(v: &Value) -> String {
    match v {
        Value::String(s) => quoted(s),
        Value::Integer(n) => n.to_string(),
        Value::Float(n) if n.is_nan() => "nan".to_string(),
        Value::Float(n) => format!("{n:?}"),
        Value::Boolean(b) => b.to_string(),
        Value::Datetime(d) => d.to_string(),
        Value::Array(items) => format!("[{}]", items.iter().map(inline).collect::<Vec<_>>().join(", ")),
        Value::Table(t) => format!("{{ {} }}", ordered(t, &[]).iter().map(|(k, v)| format!("{} = {}", key(k), inline(v))).collect::<Vec<_>>().join(", ")),
    }
}

/// `key = value`, a list with one entry per line.
fn line(out: &mut String, k: &str, v: &Value) {
    match v {
        Value::Array(items) if !items.is_empty() => {
            out.push_str(&format!("{} = [\n", key(k)));
            for item in items {
                out.push_str(&format!("  {},\n", inline(item)));
            }
            out.push_str("]\n");
        }
        _ => out.push_str(&format!("{} = {}\n", key(k), inline(v))),
    }
}

fn section(out: &mut String, header: &str, table: &Table, order: &[&str]) {
    out.push_str(header);
    out.push('\n');
    for (k, v) in ordered(table, order) {
        line(out, k, v);
    }
}

/// The top values that are no table, after `format`.
fn head(table: &Table, order: &[&str], skip: &str) -> String {
    let mut out = format!("format = {FORMAT}\n");
    for (k, v) in ordered(table, order) {
        if k != "format" && k != skip && !v.is_table() {
            line(&mut out, k, v);
        }
    }
    out
}

/// The text of a device file.
pub(super) fn device_text(table: &Table) -> String {
    let order: Vec<&str> = DEVICE_FIELDS.iter().map(|(n, _)| *n).collect();
    let port_order: Vec<&str> = PORT_FIELDS.iter().map(|(n, _)| *n).collect();
    let mut out = head(table, &order, "");
    if let Some(Value::Table(own)) = table.get("own") {
        section(&mut out, "[own]", own, &[]);
    }
    if let Some(Value::Table(ports)) = table.get("ports") {
        let plain: Table = ports.iter().filter(|(_, v)| !v.is_table()).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !plain.is_empty() || ports.is_empty() {
            section(&mut out, "[ports]", &plain, &[]);
        }
        for (name, port) in ordered(ports, &[]) {
            if let Value::Table(port) = port {
                section(&mut out, &format!("[ports.{}]", quoted(name)), port, &port_order);
            }
        }
    }
    for (k, v) in ordered(table, &order) {
        match v {
            Value::Table(t) if k != "own" && k != "ports" => section(&mut out, &format!("[{}]", key(k)), t, &[]),
            _ => {}
        }
    }
    out
}

/// The text of the file of the own fields: the definitions in their order as `[[field]]`.
pub(super) fn fields_text(table: &Table) -> String {
    let fields = table.get("field").and_then(Value::as_array).filter(|a| !a.is_empty() && a.iter().all(Value::is_table));
    let mut out = head(table, &[], if fields.is_some() { "field" } else { "" });
    for field in fields.into_iter().flatten().filter_map(Value::as_table) {
        section(&mut out, "[[field]]", field, &FIELD_KEYS);
    }
    for (k, v) in ordered(table, &[]) {
        match v {
            Value::Table(t) if k != "field" => section(&mut out, &format!("[{}]", key(k)), t, &[]),
            _ => {}
        }
    }
    out
}
