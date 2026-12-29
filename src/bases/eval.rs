//! The evaluator of the expressions of a base (QUERY-048, ADR-0052): the formulas of its columns, the
//! filters that the query language cannot say, the sort and group keys and the summaries. It reads the
//! tree of [`super::expr`] and answers a [`Value`] for one note, or says why not; the window shows the
//! reason as an error cell. It is pure (the clock is given in [`Ctx::now_ms`]), it counts its steps and
//! its depth against [`MAX_STEPS`] and [`MAX_DEPTH`], and it never panics.
//!
//! Where Obsidian's own behaviour is not written down, this is the plain reading: a missing property is
//! `null`, a comparison with `null` is false, a duration of months or years is a calendar one when it
//! is added to a date, and every date is read as written (no time zone is applied).

use super::expr::{self, Expr, Op};
use super::Base;
use crate::markdown;
use crate::markdown::export_scope::Scope;
use crate::properties::{infer, is_date, is_datetime, PropType};
use crate::vault::Vault;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

/// The most steps one evaluation takes.
pub const MAX_STEPS: usize = 20_000;
/// The deepest nesting of calls and formulas.
pub const MAX_DEPTH: usize = 40;
/// The longest list or text a function makes.
const MAX_ITEMS: usize = 10_000;

/// What an expression comes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    /// milliseconds since 1970 as written (no zone), and whether it has a time of day
    Date {
        ms: i64,
        time: bool,
    },
    /// a length of time: calendar months and the rest in milliseconds
    Duration {
        months: f64,
        ms: f64,
    },
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
    File(PathBuf),
    Link {
        target: String,
        text: Option<String>,
    },
    Image(String),
    Regex(String, String),
}

/// What an evaluation is about.
pub struct Ctx<'a> {
    pub vault: &'a Vault,
    /// the note a property or `file` is read from
    pub file: &'a Path,
    /// `this`: the base, the note that embeds it, or the active note
    pub this: &'a Path,
    /// the formulas of the base: name and expression
    pub formulas: &'a [(String, String)],
    /// now, in milliseconds since 1970
    pub now_ms: i64,
    /// which notes a value may name (SITE-106): in the website the published ones only; a list of links, the backlinks, a file made from a link and a link made from text hold no other
    pub scope: Scope<'a>,
}

const DAY_MS: i64 = 86_400_000;
const MONTH_MS: f64 = 30.4375 * DAY_MS as f64;

const GLOBALS: [&str; 11] = ["if", "now", "today", "date", "duration", "number", "min", "max", "list", "link", "image"];
const METHODS: [&str; 64] = [
    "isTruthy",
    "toString",
    "isType",
    "contains",
    "containsAll",
    "containsAny",
    "startsWith",
    "endsWith",
    "isEmpty",
    "lower",
    "title",
    "trim",
    "replace",
    "repeat",
    "reverse",
    "slice",
    "split",
    "abs",
    "ceil",
    "floor",
    "round",
    "toFixed",
    "format",
    "date",
    "time",
    "relative",
    "filter",
    "flat",
    "join",
    "map",
    "reduce",
    "sort",
    "unique",
    "asLink",
    "hasLink",
    "hasProperty",
    "hasTag",
    "inFolder",
    "asFile",
    "linksTo",
    "keys",
    "values",
    "matches",
    "mean",
    "sum",
    "median",
    "min",
    "max",
    "upper",
    "length",
    "year",
    "month",
    "day",
    "hour",
    "minute",
    "second",
    "millisecond",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "stddev",
    "isNaN",
];

/// Does every function of `e` exist? The name of the first that does not.
pub fn check(e: &Expr) -> Result<(), String> {
    match e {
        Expr::Call(callee, args) => {
            match &**callee {
                Expr::Ident(f) if !GLOBALS.contains(&f.as_str()) => return Err(format!("There is no function “{f}”")),
                Expr::Member(o, m) => {
                    if !METHODS.contains(&m.as_str()) {
                        return Err(format!("There is no function “{m}”"));
                    }
                    check(o)?;
                }
                _ => {}
            }
            args.iter().try_for_each(check)
        }
        Expr::Member(o, _) | Expr::Not(o) | Expr::Neg(o) => check(o),
        Expr::Index(a, b) | Expr::Binary(_, a, b) => check(a).and(check(b)),
        Expr::List(items) => items.iter().try_for_each(check),
        _ => Ok(()),
    }
}

/// The text of an expression read and evaluated.
pub fn eval_text(ctx: &Ctx, text: &str) -> Result<Value, String> {
    eval(ctx, &expr::parse(text)?)
}

/// `e` evaluated for the note of `ctx`.
pub fn eval(ctx: &Ctx, e: &Expr) -> Result<Value, String> {
    eval_with(ctx, e, &[])
}

/// `e` evaluated with some names bound (`values` of a summary).
pub fn eval_with(ctx: &Ctx, e: &Expr, vars: &[(&str, Value)]) -> Result<Value, String> {
    let mut run = Run { ctx, steps: 0, depth: 0, env: vars.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), formulas: Vec::new() };
    run.ev(e)
}

/// The value of the property `key` as a view names it (`file.path`, `note.status`, `status`, `formula.total`).
pub fn key_value(ctx: &Ctx, key: &str) -> Result<Value, String> {
    eval_text(ctx, key.trim())
}

/// Is the value true as a filter: not null, false, zero, empty text or an empty list.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Num(n) => *n != 0.0 && !n.is_nan(),
        Value::Str(s) => !s.is_empty(),
        Value::List(l) => !l.is_empty(),
        _ => true,
    }
}

/// The value as a cell shows it.
pub fn show(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Num(n) => number_text(*n),
        Value::Str(s) => s.clone(),
        Value::Date { ms, time } => date_text(*ms, *time),
        Value::Duration { months, ms } => duration_text(*months, *ms),
        Value::List(items) => items.iter().map(show).collect::<Vec<_>>().join(", "),
        Value::Object(fields) => fields.iter().map(|(k, v)| format!("{k}: {}", show(v))).collect::<Vec<_>>().join(", "),
        Value::File(p) => crate::query_block::target_of(p),
        Value::Link { target, text } => text.clone().unwrap_or_else(|| target.clone()),
        Value::Image(s) => s.clone(),
        Value::Regex(p, f) => format!("/{p}/{f}"),
    }
}

fn number_text(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

// ---- dates ----------------------------------------------------------------------------------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// (year, month, day, hour, minute, second, millisecond, weekday 0 = Sunday) of a moment.
fn parts(ms: i64) -> (i64, i64, i64, i64, i64, i64, i64, i64) {
    let days = ms.div_euclid(DAY_MS);
    let rest = ms.rem_euclid(DAY_MS);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000, (days + 4).rem_euclid(7))
}

fn date_text(ms: i64, time: bool) -> String {
    let (y, m, d, h, mi, s, ..) = parts(ms);
    if time {
        format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

/// A date or a date and time as properties and Obsidian's `date()` read them.
fn parse_date(s: &str) -> Option<(i64, bool)> {
    let s = s.trim();
    let num = |t: &str| t.parse::<i64>().ok();
    if is_date(s) {
        let mut it = s.split('-');
        let (y, m, d) = (num(it.next()?)?, num(it.next()?)?, num(it.next()?)?);
        return Some((days_from_civil(y, m, d) * DAY_MS, false));
    }
    if is_datetime(s) {
        let (date, time) = s.split_once(['T', ' '])?;
        let mut it = date.split('-');
        let (y, m, d) = (num(it.next()?)?, num(it.next()?)?, num(it.next()?)?);
        let clock: &str = &time[..time.find(['Z', '+', '-']).unwrap_or(time.len())];
        let mut c = clock.split(':');
        let (h, mi) = (num(c.next()?)?, num(c.next()?)?);
        let sec = c.next().map(|x| x.split('.').next().unwrap_or("0")).and_then(num).unwrap_or(0);
        return Some((days_from_civil(y, m, d) * DAY_MS + h * 3_600_000 + mi * 60_000 + sec * 1000, true));
    }
    None
}

/// A date moved by months (the day is cut to the month's length) and by milliseconds.
fn shift(ms: i64, months: f64, extra: f64) -> Option<i64> {
    let whole = months.trunc();
    let frac = months - whole;
    if !whole.is_finite() || whole.abs() > 1.0e6 || !extra.is_finite() || extra.abs() > 1.0e17 {
        return None;
    }
    let (y, m, d, ..) = parts(ms);
    let total = y * 12 + (m - 1) + whole as i64;
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let day = d.min(days_in_month(ny, nm));
    let rest = ms.rem_euclid(DAY_MS);
    Some(days_from_civil(ny, nm, day) * DAY_MS + rest + (extra + frac * MONTH_MS) as i64)
}

/// A duration as written (`1d`, `2 weeks`, `1y 2M 3d`): calendar months and the rest.
fn parse_duration(s: &str) -> Option<(f64, f64)> {
    let chars: Vec<char> = s.trim().chars().collect();
    if chars.is_empty() {
        return None;
    }
    let (mut months, mut ms) = (0.0, 0.0);
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || (i == start && (chars[i] == '-' || chars[i] == '+'))) {
            i += 1;
        }
        let n: f64 = chars[start..i].iter().collect::<String>().parse().ok()?;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let ustart = i;
        while i < chars.len() && chars[i].is_alphabetic() {
            i += 1;
        }
        let unit: String = chars[ustart..i].iter().collect();
        match unit.as_str() {
            "y" | "year" | "years" => months += 12.0 * n,
            "M" | "month" | "months" => months += n,
            "w" | "week" | "weeks" => ms += n * 7.0 * DAY_MS as f64,
            "d" | "day" | "days" => ms += n * DAY_MS as f64,
            "h" | "hour" | "hours" => ms += n * 3_600_000.0,
            "m" | "min" | "minute" | "minutes" => ms += n * 60_000.0,
            "s" | "sec" | "second" | "seconds" => ms += n * 1000.0,
            _ => return None,
        }
    }
    Some((months, ms))
}

fn duration_total_ms(months: f64, ms: f64) -> f64 {
    months * MONTH_MS + ms
}

fn duration_text(months: f64, ms: f64) -> String {
    let total = duration_total_ms(months, ms);
    let a = total.abs();
    let (n, unit) = if a >= DAY_MS as f64 {
        (total / DAY_MS as f64, "d")
    } else if a >= 3_600_000.0 {
        (total / 3_600_000.0, "h")
    } else if a >= 60_000.0 {
        (total / 60_000.0, "m")
    } else {
        (total / 1000.0, "s")
    };
    format!("{}{unit}", number_text((n * 100.0).round() / 100.0))
}

use crate::time::MONTHS;
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// `ms` written by a pattern of Moment's tokens (`YYYY-MM-DD HH:mm`, `MMMM D`, `ddd`).
fn format_date(ms: i64, pattern: &str) -> String {
    let (y, m, d, h, mi, s, milli, wd) = parts(ms);
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let run = chars[i..].iter().take_while(|x| **x == c).count();
        let text = match (c, run) {
            ('Y', 4..) => Some(format!("{y:04}")),
            ('Y', 2) => Some(format!("{:02}", y.rem_euclid(100))),
            ('M', 4..) => Some(MONTHS[(m - 1) as usize].to_string()),
            ('M', 3) => Some(MONTHS[(m - 1) as usize][..3].to_string()),
            ('M', 2) => Some(format!("{m:02}")),
            ('M', 1) => Some(m.to_string()),
            ('D', 2) => Some(format!("{d:02}")),
            ('D', 1) => Some(d.to_string()),
            ('d', 4..) => Some(WEEKDAYS[wd as usize].to_string()),
            ('d', 3) => Some(WEEKDAYS[wd as usize][..3].to_string()),
            ('H', 2) => Some(format!("{h:02}")),
            ('H', 1) => Some(h.to_string()),
            ('h', 2) => Some(format!("{:02}", if h % 12 == 0 { 12 } else { h % 12 })),
            ('h', 1) => Some((if h % 12 == 0 { 12 } else { h % 12 }).to_string()),
            ('m', 2) => Some(format!("{mi:02}")),
            ('m', 1) => Some(mi.to_string()),
            ('s', 2) => Some(format!("{s:02}")),
            ('s', 1) => Some(s.to_string()),
            ('S', 3) => Some(format!("{milli:03}")),
            ('A', 1) => Some(if h < 12 { "AM" } else { "PM" }.to_string()),
            ('a', 1) => Some(if h < 12 { "am" } else { "pm" }.to_string()),
            _ => None,
        };
        match text {
            Some(t) => {
                out.push_str(&t);
                i += run;
            }
            None => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

fn relative(ms: i64, now: i64) -> String {
    let diff = ms - now;
    let a = diff.abs();
    let (n, unit) = if a >= 365 * DAY_MS {
        (a / (365 * DAY_MS), "year")
    } else if a >= 30 * DAY_MS {
        (a / (30 * DAY_MS), "month")
    } else if a >= DAY_MS {
        (a / DAY_MS, "day")
    } else if a >= 3_600_000 {
        (a / 3_600_000, "hour")
    } else if a >= 60_000 {
        (a / 60_000, "minute")
    } else {
        return "just now".to_string();
    };
    let plural = if n == 1 { "" } else { "s" };
    if diff < 0 {
        format!("{n} {unit}{plural} ago")
    } else {
        format!("in {n} {unit}{plural}")
    }
}

// ---- the evaluator --------------------------------------------------------------------------

struct Run<'a, 'b> {
    ctx: &'b Ctx<'a>,
    steps: usize,
    depth: usize,
    /// the names a call of `filter`, `map` or `reduce` binds (`value`, `index`, `acc`) and the like
    env: Vec<(String, Value)>,
    /// the formulas being evaluated, to catch one that reads itself
    formulas: Vec<String>,
}

fn num(v: &Value, what: &str) -> Result<f64, String> {
    match v {
        Value::Num(n) => Ok(*n),
        other => Err(format!("{what} needs a number, not {}", kind(other))),
    }
}

fn text<'v>(v: &'v Value, what: &str) -> Result<&'v str, String> {
    match v {
        Value::Str(s) => Ok(s),
        other => Err(format!("{what} needs text, not {}", kind(other))),
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "nothing",
        Value::Bool(_) => "a boolean",
        Value::Num(_) => "a number",
        Value::Str(_) => "text",
        Value::Date { .. } => "a date",
        Value::Duration { .. } => "a duration",
        Value::List(_) => "a list",
        Value::Object(_) => "an object",
        Value::File(_) => "a file",
        Value::Link { .. } => "a link",
        Value::Image(_) => "an image",
        Value::Regex(..) => "a regular expression",
    }
}

/// A date for a comparison: a date, or text that reads as one.
fn as_date(v: &Value) -> Option<(i64, bool)> {
    match v {
        Value::Date { ms, time } => Some((*ms, *time)),
        Value::Str(s) => parse_date(s),
        _ => None,
    }
}

fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => x.partial_cmp(y),
        (Value::Str(x), Value::Str(y)) if !(parse_date(x).is_some() && parse_date(y).is_some()) => Some(x.to_lowercase().cmp(&y.to_lowercase())),
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
        (Value::Duration { months: m1, ms: a1 }, Value::Duration { months: m2, ms: a2 }) => duration_total_ms(*m1, *a1).partial_cmp(&duration_total_ms(*m2, *a2)),
        _ => match (as_date(a), as_date(b)) {
            (Some((x, _)), Some((y, _))) => Some(x.cmp(&y)),
            _ => None,
        },
    }
}

fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::List(x), Value::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| equal(p, q)),
        (Value::File(x), Value::File(y)) => x == y,
        (Value::Str(x), Value::Str(y)) if parse_date(x).is_none() => x == y,
        _ => compare(a, b) == Some(Ordering::Equal),
    }
}

fn regex(pattern: &str, flags: &str) -> Result<regex::Regex, String> {
    regex::RegexBuilder::new(pattern)
        .case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'))
        .size_limit(1 << 18)
        .build()
        .map_err(|e| format!("The regular expression is not valid: {e}"))
}

impl Run<'_, '_> {
    fn ev(&mut self, e: &Expr) -> Result<Value, String> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err("The expression takes too many steps".into());
        }
        if self.depth >= MAX_DEPTH {
            return Err("The expression is nested too deeply".into());
        }
        self.depth += 1;
        let out = self.ev_inner(e);
        self.depth -= 1;
        out
    }

    fn ev_inner(&mut self, e: &Expr) -> Result<Value, String> {
        match e {
            Expr::Null => Ok(Value::Null),
            Expr::Bool(b) => Ok(Value::Bool(*b)),
            Expr::Num(n) => Ok(Value::Num(*n)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::Regex(p, f) => Ok(Value::Regex(p.clone(), f.clone())),
            Expr::List(items) => Ok(Value::List(items.iter().map(|i| self.ev(i)).collect::<Result<_, _>>()?)),
            Expr::Ident(name) => self.ident(name),
            Expr::Member(object, name) => {
                match &**object {
                    Expr::Ident(n) if n == "note" => return Ok(self.property(self.ctx.file, name)),
                    Expr::Ident(n) if n == "formula" => return self.formula(name),
                    _ => {}
                }
                let o = self.ev(object)?;
                self.member(&o, name)
            }
            Expr::Index(object, index) => {
                let i = self.ev(index)?;
                if matches!(&**object, Expr::Ident(n) if n == "note") {
                    return Ok(self.property(self.ctx.file, text(&i, "note[…]")?));
                }
                if matches!(&**object, Expr::Ident(n) if n == "formula") {
                    return self.formula(text(&i, "formula[…]")?);
                }
                match (self.ev(object)?, i) {
                    (Value::List(items), Value::Num(n)) => Ok(if n >= 0.0 { items.get(n as usize).cloned().unwrap_or(Value::Null) } else { Value::Null }),
                    (o, Value::Str(k)) => self.member(&o, &k),
                    (_, i) => Err(format!("Cannot look up {} here", kind(&i))),
                }
            }
            Expr::Not(x) => Ok(Value::Bool(!truthy(&self.ev(x)?))),
            Expr::Neg(x) => match self.ev(x)? {
                Value::Num(n) => Ok(Value::Num(-n)),
                Value::Duration { months, ms } => Ok(Value::Duration { months: -months, ms: -ms }),
                other => Err(format!("Cannot negate {}", kind(&other))),
            },
            Expr::Binary(Op::And, a, b) => Ok(Value::Bool(truthy(&self.ev(a)?) && truthy(&self.ev(b)?))),
            Expr::Binary(Op::Or, a, b) => Ok(Value::Bool(truthy(&self.ev(a)?) || truthy(&self.ev(b)?))),
            Expr::Binary(op, a, b) => {
                let (x, y) = (self.ev(a)?, self.ev(b)?);
                self.binary(*op, x, y)
            }
            Expr::Call(callee, args) => self.call(callee, args),
        }
    }

    fn ident(&mut self, name: &str) -> Result<Value, String> {
        if let Some((_, v)) = self.env.iter().rev().find(|(k, _)| k == name) {
            return Ok(v.clone());
        }
        match name {
            "file" => Ok(Value::File(self.ctx.file.to_path_buf())),
            "this" => Ok(Value::File(self.ctx.this.to_path_buf())),
            "note" => Ok(Value::Object(Vec::new())),
            "formula" => Ok(Value::Object(Vec::new())),
            other => Ok(self.property(self.ctx.file, other)),
        }
    }

    /// The property `name` of the front matter of `rel`, typed as EDIT-178 types it; null when there is none.
    fn property(&self, rel: &Path, name: &str) -> Value {
        let Some(note) = self.ctx.vault.notes.get(rel) else { return Value::Null };
        let key = name.to_lowercase();
        let Some((k, values, plain)) = markdown::front_matter_entries(&note.text).into_iter().find(|(k, ..)| *k == key) else { return Value::Null };
        if values.is_empty() {
            return Value::Null;
        }
        match infer(&k, &values, plain) {
            PropType::Checkbox => Value::Bool(values[0].trim() == "true"),
            PropType::Number => values[0].trim().parse().map(Value::Num).unwrap_or(Value::Null),
            PropType::Date | PropType::DateTime => parse_date(&values[0]).map(|(ms, time)| Value::Date { ms, time }).unwrap_or(Value::Null),
            PropType::List => Value::List(values.into_iter().map(Value::Str).collect()),
            PropType::Text => Value::Str(values.join(", ")),
        }
    }

    fn formula(&mut self, name: &str) -> Result<Value, String> {
        let Some((_, text)) = self.ctx.formulas.iter().find(|(n, _)| n == name) else { return Err(format!("There is no formula “{name}”")) };
        if self.formulas.iter().any(|f| f == name) {
            return Err(format!("The formula “{name}” reads itself"));
        }
        let parsed = expr::parse(text)?;
        self.formulas.push(name.to_string());
        let out = self.ev(&parsed);
        self.formulas.pop();
        out
    }

    /// Whether a link that resolves to `to` may be listed: in the website only a link to a published note (a link to a note that is not there, or to a file, could be the name of a note that is not published).
    fn names(&self, to: Option<&Path>) -> bool {
        matches!(self.ctx.scope, Scope::All) || to.is_some_and(|r| self.ctx.scope.note(r))
    }

    /// The value of `link(target, text)`: in the website a link to a note that is not published has no target, and no text of its own is its null.
    fn made_link(&self, target: String, text: Option<String>) -> Value {
        if matches!(self.ctx.scope, Scope::All) || self.ctx.vault.resolve(&target, Some(self.ctx.file)).is_some_and(|r| self.ctx.scope.note(&r)) {
            return Value::Link { target, text };
        }
        text.map_or(Value::Null, |text| Value::Link { target: String::new(), text: Some(text) })
    }

    fn file_value(&self, rel: &Path, name: &str) -> Value {
        let vault = self.ctx.vault;
        let Some(file) = vault.file(rel) else { return Value::Null };
        let stamp = |t: Option<std::time::SystemTime>| t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| Value::Date { ms: d.as_millis() as i64, time: true }).unwrap_or(Value::Null);
        let link = |t: &str| Value::Link { target: t.to_string(), text: None };
        match name {
            "name" | "basename" => Value::Str(file.display_name()),
            "path" => Value::Str(crate::query_block::target_of(rel)),
            "folder" => Value::Str(rel.parent().map(crate::query_block::target_of).unwrap_or_default()),
            "ext" => Value::Str(rel.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()),
            "size" => vault.notes.get(rel).map(|n| Value::Num(n.text.len() as f64)).unwrap_or(Value::Null),
            "ctime" => stamp(file.created.or(file.modified)),
            "mtime" => stamp(file.modified),
            "tags" => Value::List(vault.notes.get(rel).map(|n| n.tags.iter().map(|t| Value::Str(t.trim_start_matches('#').to_string())).collect()).unwrap_or_default()),
            "links" => Value::List(vault.notes.get(rel).map(|n| n.links.iter().zip(&n.resolved).filter(|(_, to)| self.names(to.as_deref())).map(|(l, _)| link(&l.target)).collect()).unwrap_or_default()),
            "backlinks" => Value::List(vault.backlinks(rel).into_iter().filter(|(from, _)| self.ctx.scope.note(from)).map(|(from, _)| Value::Link { target: crate::query_block::target_of(&from), text: None }).collect()),
            "embeds" => Value::List(Vec::new()),
            "properties" => Value::Object(
                vault
                    .notes
                    .get(rel)
                    .map(|n| {
                        markdown::front_matter_entries(&n.text)
                            .into_iter()
                            .map(|(k, ..)| {
                                let v = self.property(rel, &k);
                                (k, v)
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            _ => Value::Null,
        }
    }

    fn member(&mut self, o: &Value, name: &str) -> Result<Value, String> {
        match o {
            Value::File(rel) => {
                if name == "file" {
                    return Ok(o.clone());
                }
                let v = self.file_value(rel, name);
                Ok(if matches!(v, Value::Null) { self.property(rel, name) } else { v })
            }
            Value::Object(fields) => Ok(fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).unwrap_or(Value::Null)),
            Value::Str(s) if name == "length" => Ok(Value::Num(s.chars().count() as f64)),
            Value::List(l) if name == "length" => Ok(Value::Num(l.len() as f64)),
            Value::Date { ms, .. } => {
                let (y, m, d, h, mi, s, milli, _) = parts(*ms);
                Ok(Value::Num(match name {
                    "year" => y,
                    "month" => m,
                    "day" => d,
                    "hour" => h,
                    "minute" => mi,
                    "second" => s,
                    "millisecond" => milli,
                    _ => return Err(format!("A date has no “{name}”")),
                } as f64))
            }
            Value::Duration { months, ms } => {
                let total = duration_total_ms(*months, *ms);
                let unit = match name {
                    "days" => DAY_MS as f64,
                    "hours" => 3_600_000.0,
                    "minutes" => 60_000.0,
                    "seconds" => 1000.0,
                    "milliseconds" => 1.0,
                    _ => return Err(format!("A duration has no “{name}”")),
                };
                Ok(Value::Num((total / unit).trunc()))
            }
            Value::Null => Ok(Value::Null),
            other => Err(format!("{} has no “{name}”", kind(other))),
        }
    }

    fn binary(&mut self, op: Op, x: Value, y: Value) -> Result<Value, String> {
        use Value::*;
        match op {
            Op::Eq => Ok(Bool(equal(&x, &y))),
            Op::Ne => Ok(Bool(!equal(&x, &y))),
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                if matches!(x, Null) || matches!(y, Null) {
                    return Ok(Bool(false));
                }
                let Some(order) = compare(&x, &y) else { return Err(format!("Cannot compare {} with {}", kind(&x), kind(&y))) };
                Ok(Bool(match op {
                    Op::Lt => order.is_lt(),
                    Op::Le => order.is_le(),
                    Op::Gt => order.is_gt(),
                    _ => order.is_ge(),
                }))
            }
            Op::Add => match (x, y) {
                (Num(a), Num(b)) => Ok(Num(a + b)),
                (Date { ms, time }, Duration { months, ms: extra }) | (Duration { months, ms: extra }, Date { ms, time }) => shift(ms, months, extra).map(|ms| Date { ms, time }).ok_or_else(|| "The date is out of range".to_string()),
                (Date { ms, time }, Str(s)) => {
                    let (months, extra) = parse_duration(&s).ok_or_else(|| format!("“{s}” is no duration"))?;
                    shift(ms, months, extra).map(|ms| Date { ms, time }).ok_or_else(|| "The date is out of range".to_string())
                }
                (Duration { months: m1, ms: a1 }, Duration { months: m2, ms: a2 }) => Ok(Duration { months: m1 + m2, ms: a1 + a2 }),
                (List(mut a), List(b)) => {
                    a.extend(b);
                    Ok(List(a))
                }
                (Str(a), b) => Ok(Str(a + show(&b).as_str())),
                (a, Str(b)) => Ok(Str(show(&a) + b.as_str())),
                (Null, b) => Ok(b),
                (a, Null) => Ok(a),
                (a, b) => Err(format!("Cannot add {} and {}", kind(&a), kind(&b))),
            },
            Op::Sub => match (x, y) {
                (Num(a), Num(b)) => Ok(Num(a - b)),
                (Date { ms: a, .. }, Date { ms: b, .. }) => Ok(Duration { months: 0.0, ms: (a - b) as f64 }),
                (Date { ms, time }, Duration { months, ms: extra }) => shift(ms, -months, -extra).map(|ms| Date { ms, time }).ok_or_else(|| "The date is out of range".to_string()),
                (Date { ms, time }, Str(s)) => {
                    let (months, extra) = parse_duration(&s).ok_or_else(|| format!("“{s}” is no duration"))?;
                    shift(ms, -months, -extra).map(|ms| Date { ms, time }).ok_or_else(|| "The date is out of range".to_string())
                }
                (Duration { months: m1, ms: a1 }, Duration { months: m2, ms: a2 }) => Ok(Duration { months: m1 - m2, ms: a1 - a2 }),
                (a, b) => Err(format!("Cannot subtract {} from {}", kind(&b), kind(&a))),
            },
            Op::Mul => match (x, y) {
                (Num(a), Num(b)) => Ok(Num(a * b)),
                (Duration { months, ms }, Num(n)) | (Num(n), Duration { months, ms }) => Ok(Duration { months: months * n, ms: ms * n }),
                (a, b) => Err(format!("Cannot multiply {} and {}", kind(&a), kind(&b))),
            },
            Op::Div => match (x, y) {
                (Num(_), Num(0.0)) => Err("Division by zero".into()),
                (Num(a), Num(b)) => Ok(Num(a / b)),
                (Duration { months, ms }, Num(n)) if n != 0.0 => Ok(Duration { months: months / n, ms: ms / n }),
                (a, b) => Err(format!("Cannot divide {} by {}", kind(&a), kind(&b))),
            },
            Op::Rem => match (x, y) {
                (Num(_), Num(0.0)) => Err("Division by zero".into()),
                (Num(a), Num(b)) => Ok(Num(a % b)),
                (a, b) => Err(format!("Cannot take {} modulo {}", kind(&a), kind(&b))),
            },
            Op::And | Op::Or => Ok(Null),
        }
    }

    fn args(&mut self, args: &[Expr]) -> Result<Vec<Value>, String> {
        args.iter().map(|a| self.ev(a)).collect()
    }

    fn call(&mut self, callee: &Expr, args: &[Expr]) -> Result<Value, String> {
        match callee {
            Expr::Ident(name) => self.global(name, args),
            Expr::Member(object, method) => {
                let o = self.ev(object)?;
                self.method(&o, method, args)
            }
            _ => Err("Only a function can be called".into()),
        }
    }

    fn global(&mut self, name: &str, args: &[Expr]) -> Result<Value, String> {
        use Value::*;
        let ctx = self.ctx;
        if !GLOBALS.contains(&name) {
            return Err(format!("There is no function “{name}”"));
        }
        match name {
            "if" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err("if takes a condition, a value and an optional other value".into());
                }
                if truthy(&self.ev(&args[0])?) {
                    self.ev(&args[1])
                } else if let Some(other) = args.get(2) {
                    self.ev(other)
                } else {
                    Ok(Null)
                }
            }
            "now" => Ok(Date { ms: ctx.now_ms, time: true }),
            "today" => Ok(Date { ms: ctx.now_ms.div_euclid(DAY_MS) * DAY_MS, time: false }),
            _ => {
                let v = self.args(args)?;
                match (name, v.as_slice()) {
                    ("date", [Str(s)]) => parse_date(s).map(|(ms, time)| Date { ms, time }).ok_or_else(|| format!("“{s}” is no date")),
                    ("date", [d @ Date { .. }]) => Ok(d.clone()),
                    ("duration", [Str(s)]) => parse_duration(s).map(|(months, ms)| Duration { months, ms }).ok_or_else(|| format!("“{s}” is no duration")),
                    ("number", [x]) => match x {
                        Num(n) => Ok(Num(*n)),
                        Str(s) => s.trim().parse().map(Num).map_err(|_| format!("“{s}” is no number")),
                        Bool(b) => Ok(Num(f64::from(u8::from(*b)))),
                        Date { ms, .. } => Ok(Num(*ms as f64)),
                        other => Err(format!("Cannot read {} as a number", kind(other))),
                    },
                    ("min" | "max", items) if !items.is_empty() => {
                        let nums = items.iter().map(|i| num(i, name)).collect::<Result<Vec<_>, _>>()?;
                        Ok(Num(nums.into_iter().reduce(|a, b| if name == "min" { a.min(b) } else { a.max(b) }).unwrap_or(0.0)))
                    }
                    ("list", [List(l)]) => Ok(List(l.clone())),
                    ("list", [x]) => Ok(List(vec![x.clone()])),
                    ("link", [t]) => Ok(self.made_link(show(t), None)),
                    ("link", [t, d]) => Ok(self.made_link(show(t), Some(show(d)))),
                    ("image", [t]) => Ok(Image(show(t))),
                    _ => Err(format!("{name} is called with the wrong arguments")),
                }
            }
        }
    }

    /// A value bound for the body of a `filter`, `map` or `reduce`, taken off again after.
    fn with<T>(&mut self, bound: Vec<(&str, Value)>, body: impl FnOnce(&mut Self) -> T) -> T {
        let at = self.env.len();
        self.env.extend(bound.into_iter().map(|(k, v)| (k.to_string(), v)));
        let out = body(self);
        self.env.truncate(at);
        out
    }

    fn method(&mut self, o: &Value, name: &str, args: &[Expr]) -> Result<Value, String> {
        use Value::*;
        // the three whose argument is a body evaluated per item
        if let (List(items), "filter" | "map" | "reduce") = (o, name) {
            let Some(body) = args.first() else { return Err(format!("{name} takes an expression")) };
            let mut out = Vec::new();
            match name {
                "reduce" => {
                    let mut acc = match args.get(1) {
                        Some(init) => self.ev(init)?,
                        None => Null,
                    };
                    for (i, item) in items.iter().enumerate() {
                        acc = self.with(vec![("value", item.clone()), ("index", Num(i as f64)), ("acc", acc)], |r| r.ev(body))?;
                    }
                    return Ok(acc);
                }
                _ => {
                    for (i, item) in items.iter().enumerate() {
                        let r = self.with(vec![("value", item.clone()), ("index", Num(i as f64))], |r| r.ev(body))?;
                        if name == "map" {
                            out.push(r);
                        } else if truthy(&r) {
                            out.push(item.clone());
                        }
                    }
                    return Ok(List(out));
                }
            }
        }
        let a = self.args(args)?;
        let a = a.as_slice();
        match (name, o, a) {
            ("isTruthy", _, []) => Ok(Bool(truthy(o))),
            ("toString", _, []) => Ok(Str(show(o))),
            ("isType", _, [Str(t)]) => Ok(Bool(matches!(
                (t.as_str(), o),
                ("string", Str(_))
                    | ("number", Num(_))
                    | ("boolean", Bool(_))
                    | ("list", List(_))
                    | ("object", Object(_))
                    | ("date", Date { .. })
                    | ("duration", Duration { .. })
                    | ("null", Null)
                    | ("link", Link { .. })
                    | ("file", File(_))
                    | ("regexp", Regex(..))
            ))),
            ("isEmpty", Null, []) => Ok(Bool(true)),
            ("isEmpty", Str(s), []) => Ok(Bool(s.is_empty())),
            ("isEmpty", List(l), []) => Ok(Bool(l.is_empty())),
            ("isEmpty", Object(f), []) => Ok(Bool(f.is_empty())),
            // text
            ("contains", Str(s), [Str(t)]) => Ok(Bool(s.contains(t.as_str()))),
            ("containsAll", Str(s), items) => Ok(Bool(items.iter().all(|i| matches!(i, Str(t) if s.contains(t.as_str()))))),
            ("containsAny", Str(s), items) => Ok(Bool(items.iter().any(|i| matches!(i, Str(t) if s.contains(t.as_str()))))),
            ("startsWith", Str(s), [Str(t)]) => Ok(Bool(s.starts_with(t.as_str()))),
            ("endsWith", Str(s), [Str(t)]) => Ok(Bool(s.ends_with(t.as_str()))),
            ("lower", Str(s), []) => Ok(Str(s.to_lowercase())),
            ("upper", Str(s), []) => Ok(Str(s.to_uppercase())),
            ("title", Str(s), []) => Ok(Str(s
                .split(' ')
                .map(|w| {
                    let mut c = w.chars();
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str().to_lowercase().as_str()).unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" "))),
            ("trim", Str(s), []) => Ok(Str(s.trim().to_string())),
            ("replace", Str(s), [Str(p), Str(r)]) => Ok(Str(s.replace(p.as_str(), r))),
            ("replace", Str(s), [Regex(p, f), Str(r)]) => {
                let re = regex(p, f)?;
                Ok(Str(if f.contains('g') { re.replace_all(s, r.as_str()).into_owned() } else { re.replace(s, r.as_str()).into_owned() }))
            }
            ("repeat", Str(s), [Num(n)]) if *n >= 0.0 && s.chars().count() as f64 * n <= MAX_ITEMS as f64 => Ok(Str(s.repeat(*n as usize))),
            ("reverse", Str(s), []) => Ok(Str(s.chars().rev().collect())),
            ("slice", Str(s), [Num(from)]) => Ok(Str(slice_chars(s, *from, None))),
            ("slice", Str(s), [Num(from), Num(to)]) => Ok(Str(slice_chars(s, *from, Some(*to)))),
            ("split", Str(s), [Str(sep)]) if !sep.is_empty() => Ok(List(s.split(sep.as_str()).take(MAX_ITEMS).map(|p| Str(p.to_string())).collect())),
            ("split", Str(s), [Str(sep), Num(n)]) if !sep.is_empty() && *n >= 0.0 => Ok(List(s.split(sep.as_str()).take((*n as usize).min(MAX_ITEMS)).map(|p| Str(p.to_string())).collect())),
            ("split", Str(s), [Regex(p, f)]) => Ok(List(regex(p, f)?.split(s).take(MAX_ITEMS).map(|p| Str(p.to_string())).collect())),
            // numbers
            ("abs", Num(n), []) => Ok(Num(n.abs())),
            ("ceil", Num(n), []) => Ok(Num(n.ceil())),
            ("floor", Num(n), []) => Ok(Num(n.floor())),
            ("round", Num(n), []) => Ok(Num(n.round())),
            ("round", Num(n), [Num(d)]) if (0.0..=15.0).contains(d) => {
                let k = 10f64.powi(*d as i32);
                Ok(Num((n * k).round() / k))
            }
            ("toFixed", Num(n), [Num(d)]) if (0.0..=20.0).contains(d) => Ok(Str(format!("{n:.*}", *d as usize))),
            ("isNaN", Num(n), []) => Ok(Bool(n.is_nan())),
            // dates
            ("format", Date { ms, .. }, [Str(p)]) => Ok(Str(format_date(*ms, p))),
            ("date", Date { ms, .. }, []) => Ok(Date { ms: ms.div_euclid(DAY_MS) * DAY_MS, time: false }),
            ("time", Date { ms, .. }, []) => Ok(Str(format_date(*ms, "HH:mm:ss"))),
            ("relative", Date { ms, .. }, []) => Ok(Str(relative(*ms, self.ctx.now_ms))),
            // lists
            ("contains", List(l), [x]) => Ok(Bool(l.iter().any(|i| equal(i, x)))),
            ("containsAll", List(l), items) => Ok(Bool(items.iter().all(|x| l.iter().any(|i| equal(i, x))))),
            ("containsAny", List(l), items) => Ok(Bool(items.iter().any(|x| l.iter().any(|i| equal(i, x))))),
            ("flat", List(l), []) => Ok(List(l.iter().flat_map(|i| if let List(inner) = i { inner.clone() } else { vec![i.clone()] }).take(MAX_ITEMS).collect())),
            ("join", List(l), [Str(sep)]) => Ok(Str(l.iter().map(show).collect::<Vec<_>>().join(sep))),
            ("reverse", List(l), []) => Ok(List(l.iter().rev().cloned().collect())),
            ("slice", List(l), [Num(from)]) => Ok(List(slice_items(l, *from, None))),
            ("slice", List(l), [Num(from), Num(to)]) => Ok(List(slice_items(l, *from, Some(*to)))),
            ("sort", List(l), []) => {
                let mut items = l.clone();
                items.sort_by(|a, b| compare(a, b).unwrap_or(Ordering::Equal));
                Ok(List(items))
            }
            ("unique", List(l), []) => {
                let mut out: Vec<Value> = Vec::new();
                for i in l {
                    if !out.iter().any(|o| equal(o, i)) {
                        out.push(i.clone());
                    }
                }
                Ok(List(out))
            }
            ("sum" | "mean" | "min" | "max" | "median" | "stddev", List(l), []) => {
                let nums: Vec<f64> = l.iter().filter_map(|i| if let Num(n) = i { Some(*n) } else { None }).collect();
                Ok(stat(name, &nums).map(Num).unwrap_or(Null))
            }
            // files
            ("asLink", File(rel), []) => Ok(Link { target: crate::query_block::target_of(rel), text: None }),
            ("asLink", File(rel), [d]) => Ok(Link { target: crate::query_block::target_of(rel), text: Some(show(d)) }),
            ("hasProperty", File(rel), [Str(p)]) => Ok(Bool(!matches!(self.property(rel, p), Null))),
            ("hasTag", File(rel), tags) => {
                let have: Vec<String> = self.ctx.vault.notes.get(rel).map(|n| n.tags.iter().map(|t| t.trim_start_matches('#').to_lowercase()).collect()).unwrap_or_default();
                Ok(Bool(tags.iter().any(|t| {
                    let want = show(t).trim_start_matches('#').to_lowercase();
                    have.iter().any(|h| *h == want || h.starts_with(&format!("{want}/")))
                })))
            }
            ("inFolder", File(rel), [Str(f)]) => {
                let folder = f.trim().trim_matches('/').to_lowercase();
                let dir = rel.parent().map(crate::query_block::target_of).unwrap_or_default().to_lowercase();
                Ok(Bool(folder.is_empty() || dir == folder || dir.starts_with(&format!("{folder}/"))))
            }
            ("hasLink", File(rel), [other]) => {
                let Some(want) = self.as_rel(other, rel) else { return Ok(Bool(false)) };
                let links: Vec<String> = self.ctx.vault.notes.get(rel).map(|n| n.links.iter().map(|l| l.target.clone()).collect()).unwrap_or_default();
                Ok(Bool(links.iter().any(|t| self.ctx.vault.resolve(t, Some(rel)).as_deref() == Some(want.as_path()))))
            }
            // links
            ("asFile", Link { target, .. }, []) => Ok(self.ctx.vault.resolve(target, Some(self.ctx.file)).filter(|r| self.ctx.scope.note(r)).map(File).unwrap_or(Null)),
            ("linksTo", Link { target, .. }, [other]) => {
                let from = self.ctx.vault.resolve(target, Some(self.ctx.file)).filter(|r| self.ctx.scope.note(r));
                let (Some(from), Some(want)) = (from.clone(), from.as_ref().and_then(|f| self.as_rel(other, f))) else { return Ok(Bool(false)) };
                let links: Vec<String> = self.ctx.vault.notes.get(&from).map(|n| n.links.iter().map(|l| l.target.clone()).collect()).unwrap_or_default();
                Ok(Bool(links.iter().any(|t| self.ctx.vault.resolve(t, Some(&from)).as_deref() == Some(want.as_path()))))
            }
            // objects
            ("keys", Object(f), []) => Ok(List(f.iter().map(|(k, _)| Str(k.clone())).collect())),
            ("values", Object(f), []) => Ok(List(f.iter().map(|(_, v)| v.clone()).collect())),
            // regular expressions
            ("matches", Regex(p, f), [Str(s)]) => Ok(Bool(regex(p, f)?.is_match(s))),
            (_, Null, _) => Ok(Null),
            _ => Err(if METHODS.contains(&name) { format!("{name} does not work on {} with these arguments", kind(o)) } else { format!("There is no function “{name}”") }),
        }
    }

    /// The file a value names: a file, or a link or a name that resolves from `from`.
    fn as_rel(&self, v: &Value, from: &Path) -> Option<PathBuf> {
        match v {
            Value::File(p) => Some(p.clone()),
            Value::Link { target, .. } => self.ctx.vault.resolve(target, Some(from)),
            Value::Str(s) => self.ctx.vault.resolve(s, Some(from)),
            _ => None,
        }
    }
}

/// The summary statistic `name` of some numbers; none when there are none.
pub fn stat(name: &str, nums: &[f64]) -> Option<f64> {
    if nums.is_empty() {
        return None;
    }
    let n = nums.len() as f64;
    let mean = nums.iter().sum::<f64>() / n;
    Some(match name {
        "sum" => nums.iter().sum(),
        "mean" => mean,
        "min" => nums.iter().copied().fold(f64::INFINITY, f64::min),
        "max" => nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        "median" => {
            let mut s = nums.to_vec();
            s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
            if s.len() % 2 == 1 {
                s[s.len() / 2]
            } else {
                (s[s.len() / 2 - 1] + s[s.len() / 2]) / 2.0
            }
        }
        "stddev" => (nums.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt(),
        _ => return None,
    })
}

/// The range `from..to` of a length, a negative number counting from the end.
fn bounds(len: usize, from: f64, to: Option<f64>) -> (usize, usize) {
    let at = |x: f64| if x < 0.0 { (len as f64 + x).max(0.0) as usize } else { (x as usize).min(len) };
    let (a, b) = (at(from), to.map_or(len, at));
    (a.min(b), b)
}

fn slice_chars(s: &str, from: f64, to: Option<f64>) -> String {
    let chars: Vec<char> = s.chars().collect();
    let (a, b) = bounds(chars.len(), from, to);
    chars[a..b].iter().collect()
}

fn slice_items(l: &[Value], from: f64, to: Option<f64>) -> Vec<Value> {
    let (a, b) = bounds(l.len(), from, to);
    l[a..b].to_vec()
}

/// A summary of a view (QUERY-047) over the values of a column, or why it cannot be made.
pub fn summarize(ctx: &Ctx, base: &Base, name: &str, values: &[Value]) -> Result<Value, String> {
    let nums: Vec<f64> = values.iter().filter_map(|v| if let Value::Num(n) = v { Some(*n) } else { None }).collect();
    let dates: Vec<i64> = values.iter().filter_map(|v| as_date(v).map(|(ms, _)| ms)).collect();
    let filled = |v: &&Value| !matches!(v, Value::Null) && !matches!(v, Value::Str(s) if s.is_empty()) && !matches!(v, Value::List(l) if l.is_empty());
    let num = |x: Option<f64>| x.map(Value::Num).unwrap_or(Value::Null);
    Ok(match name {
        "Average" => num(stat("mean", &nums)),
        "Min" => num(stat("min", &nums)),
        "Max" => num(stat("max", &nums)),
        "Sum" => num(stat("sum", &nums)),
        "Median" => num(stat("median", &nums)),
        "Stddev" => num(stat("stddev", &nums)),
        "Range" => num(stat("max", &nums).zip(stat("min", &nums)).map(|(a, b)| a - b)),
        "Earliest" => dates.iter().min().map(|ms| Value::Date { ms: *ms, time: false }).unwrap_or(Value::Null),
        "Latest" => dates.iter().max().map(|ms| Value::Date { ms: *ms, time: false }).unwrap_or(Value::Null),
        "Checked" => Value::Num(values.iter().filter(|v| matches!(v, Value::Bool(true))).count() as f64),
        "Unchecked" => Value::Num(values.iter().filter(|v| matches!(v, Value::Bool(false))).count() as f64),
        "Empty" => Value::Num(values.iter().filter(|v| !filled(v)).count() as f64),
        "Filled" => Value::Num(values.iter().filter(filled).count() as f64),
        "Unique" => {
            let mut seen: Vec<&Value> = Vec::new();
            for v in values.iter().filter(filled) {
                if !seen.iter().any(|s| equal(s, v)) {
                    seen.push(v);
                }
            }
            Value::Num(seen.len() as f64)
        }
        custom => {
            let Some((_, formula)) = base.summaries.iter().find(|(n, _)| n == custom) else { return Err(format!("There is no summary “{custom}”")) };
            let e = expr::parse(formula)?;
            check(&e)?;
            eval_with(ctx, &e, &[("values", Value::List(values.to_vec()))])?
        }
    })
}

#[cfg(test)]
mod tests;
