//! The expression language of a base (QUERY-044, QUERY-048): the parser of the strings of filters,
//! formulas and the like (`status == "done"`, `file.hasTag("a", "b")`, `price * 2 > 10`). It makes the
//! tree [`Expr`] that [`super::translate`] turns into a query and the evaluator of phase 3 reads. The text has a
//! length limit and the tree a depth limit, so no input makes it loop or recurse without bound.

use std::fmt;

/// The longest expression that is read.
pub const MAX_CHARS: usize = 2000;
/// The deepest nesting of an expression.
pub const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl Op {
    pub fn text(self) -> &'static str {
        match self {
            Op::Or => "||",
            Op::And => "&&",
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
            Op::Rem => "%",
        }
    }

    /// The operator that gives the same answer with its sides swapped (`1 < x` is `x > 1`).
    pub fn flipped(self) -> Op {
        match self {
            Op::Lt => Op::Gt,
            Op::Le => Op::Ge,
            Op::Gt => Op::Lt,
            Op::Ge => Op::Le,
            other => other,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    /// a regular expression `/…/flags`
    Regex(String, String),
    /// a name: `status`, `file`, `note`, `formula`, `this`, `value`
    Ident(String),
    /// `a.b`
    Member(Box<Expr>, String),
    /// `a["b"]`
    Index(Box<Expr>, Box<Expr>),
    /// `f(a, b)` and `a.f(b)`: the callee is an `Ident` or a `Member`
    Call(Box<Expr>, Vec<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::Null => write!(f, "null"),
            Expr::Bool(b) => write!(f, "{b}"),
            Expr::Num(n) => write!(f, "{n}"),
            Expr::Str(s) => write!(f, "{s:?}"),
            Expr::Regex(p, flags) => write!(f, "/{p}/{flags}"),
            Expr::Ident(n) => write!(f, "{n}"),
            Expr::Member(o, n) => write!(f, "{o}.{n}"),
            Expr::Index(o, i) => write!(f, "{o}[{i}]"),
            Expr::Call(c, args) => {
                write!(f, "{c}(")?;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{a}")?;
                }
                write!(f, ")")
            }
            Expr::Not(e) => write!(f, "!{e}"),
            Expr::Neg(e) => write!(f, "-{e}"),
            Expr::Binary(op, a, b) => write!(f, "({a} {} {b})", op.text()),
            Expr::List(items) => {
                write!(f, "[")?;
                for (i, a) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{a}")?;
                }
                write!(f, "]")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Regex(String, String),
    Ident(String),
    Op(Op),
    Bang,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Dot,
}

/// Read an expression; the error says what is wrong, for a notice.
pub fn parse(text: &str) -> Result<Expr, String> {
    if text.chars().count() > MAX_CHARS {
        return Err(format!("an expression has at most {MAX_CHARS} characters"));
    }
    let toks = tokenize(text)?;
    if toks.is_empty() {
        return Err("the expression is empty".into());
    }
    let mut p = Parser { toks, pos: 0 };
    let e = p.or(0)?;
    match p.toks.get(p.pos) {
        None => Ok(e),
        Some(t) => Err(format!("unexpected {}", describe(t))),
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Num(n) => n.to_string(),
        Tok::Str(s) => format!("{s:?}"),
        Tok::Regex(p, _) => format!("/{p}/"),
        Tok::Ident(i) => i.clone(),
        Tok::Op(o) => o.text().into(),
        Tok::Bang => "!".into(),
        Tok::LParen => "(".into(),
        Tok::RParen => ")".into(),
        Tok::LBracket => "[".into(),
        Tok::RBracket => "]".into(),
        Tok::Comma => ",".into(),
        Tok::Dot => ".".into(),
    }
}

fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && next.is_some_and(|n| n.is_ascii_digit()) && !matches!(out.last(), Some(Tok::Ident(_) | Tok::RParen | Tok::RBracket))) {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                // `1.toFixed` is not a number with a dot: a dot needs a digit after it
                if chars[i] == '.' && !chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()) {
                    break;
                }
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            out.push(Tok::Num(s.parse().map_err(|_| format!("{s} is not a number"))?));
        } else if c == '"' || c == '\'' {
            let mut s = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("a string is not closed".into()),
                    Some('\\') => {
                        let Some(e) = chars.get(i + 1) else { return Err("a string is not closed".into()) };
                        s.push(match e {
                            'n' => '\n',
                            't' => '\t',
                            other => *other,
                        });
                        i += 2;
                    }
                    Some(q) if *q == c => {
                        i += 1;
                        break;
                    }
                    Some(ch) => {
                        s.push(*ch);
                        i += 1;
                    }
                }
            }
            out.push(Tok::Str(s));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                i += 1;
            }
            out.push(Tok::Ident(chars[start..i].iter().collect()));
        } else if c == '/' && !matches!(out.last(), Some(Tok::Num(_) | Tok::Str(_) | Tok::Ident(_) | Tok::RParen | Tok::RBracket)) {
            // a regular expression literal: up to the next slash that is not escaped
            let mut p = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("a regular expression is not closed".into()),
                    Some('\\') => {
                        p.push('\\');
                        if let Some(e) = chars.get(i + 1) {
                            p.push(*e);
                        }
                        i += 2;
                    }
                    Some('/') => {
                        i += 1;
                        break;
                    }
                    Some(ch) => {
                        p.push(*ch);
                        i += 1;
                    }
                }
            }
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            out.push(Tok::Regex(p, chars[start..i].iter().collect()));
        } else {
            let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let (tok, len) = match two.as_str() {
                "==" => (Tok::Op(Op::Eq), 2),
                "!=" => (Tok::Op(Op::Ne), 2),
                "<=" => (Tok::Op(Op::Le), 2),
                ">=" => (Tok::Op(Op::Ge), 2),
                "&&" => (Tok::Op(Op::And), 2),
                "||" => (Tok::Op(Op::Or), 2),
                _ => match c {
                    '<' => (Tok::Op(Op::Lt), 1),
                    '>' => (Tok::Op(Op::Gt), 1),
                    '+' => (Tok::Op(Op::Add), 1),
                    '-' => (Tok::Op(Op::Sub), 1),
                    '*' => (Tok::Op(Op::Mul), 1),
                    '/' => (Tok::Op(Op::Div), 1),
                    '%' => (Tok::Op(Op::Rem), 1),
                    '!' => (Tok::Bang, 1),
                    '(' => (Tok::LParen, 1),
                    ')' => (Tok::RParen, 1),
                    '[' => (Tok::LBracket, 1),
                    ']' => (Tok::RBracket, 1),
                    ',' => (Tok::Comma, 1),
                    '.' => (Tok::Dot, 1),
                    other => return Err(format!("“{other}” is not part of an expression")),
                },
            };
            out.push(tok);
            i += len;
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

/// The binding strength of the binary operators, weakest first.
fn level(op: Op) -> u8 {
    match op {
        Op::Or => 0,
        Op::And => 1,
        Op::Eq | Op::Ne => 2,
        Op::Lt | Op::Le | Op::Gt | Op::Ge => 3,
        Op::Add | Op::Sub => 4,
        Op::Mul | Op::Div | Op::Rem => 5,
    }
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    /// Binary operators of the level `min` and above (precedence climbing).
    fn or(&mut self, depth: usize) -> Result<Expr, String> {
        self.binary(0, depth)
    }

    fn binary(&mut self, min: u8, depth: usize) -> Result<Expr, String> {
        if depth > MAX_DEPTH {
            return Err(format!("the expression is nested deeper than {MAX_DEPTH} levels"));
        }
        let mut left = self.unary(depth)?;
        while let Some(Tok::Op(op)) = self.peek().cloned() {
            if level(op) < min {
                break;
            }
            self.pos += 1;
            let right = self.binary(level(op) + 1, depth + 1)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self, depth: usize) -> Result<Expr, String> {
        if depth > MAX_DEPTH {
            return Err(format!("the expression is nested deeper than {MAX_DEPTH} levels"));
        }
        match self.peek() {
            Some(Tok::Bang) => {
                self.pos += 1;
                Ok(Expr::Not(Box::new(self.unary(depth + 1)?)))
            }
            Some(Tok::Op(Op::Sub)) => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.unary(depth + 1)?)))
            }
            _ => self.postfix(depth),
        }
    }

    fn postfix(&mut self, depth: usize) -> Result<Expr, String> {
        let mut e = self.primary(depth)?;
        loop {
            match self.peek() {
                Some(Tok::Dot) => {
                    self.pos += 1;
                    match self.toks.get(self.pos) {
                        Some(Tok::Ident(name)) => {
                            e = Expr::Member(Box::new(e), name.clone());
                            self.pos += 1;
                        }
                        _ => return Err("a name is missing after the dot".into()),
                    }
                }
                Some(Tok::LBracket) => {
                    self.pos += 1;
                    let i = self.binary(0, depth + 1)?;
                    self.expect(Tok::RBracket, "]")?;
                    e = Expr::Index(Box::new(e), Box::new(i));
                }
                Some(Tok::LParen) => {
                    if !matches!(e, Expr::Ident(_) | Expr::Member(..)) {
                        return Err("only a function can be called".into());
                    }
                    self.pos += 1;
                    let args = self.list(Tok::RParen, depth)?;
                    e = Expr::Call(Box::new(e), args);
                }
                _ => return Ok(e),
            }
        }
    }

    fn expect(&mut self, tok: Tok, shown: &str) -> Result<(), String> {
        if self.peek() == Some(&tok) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("“{shown}” is missing"))
        }
    }

    /// Comma separated expressions up to `close` (which is taken).
    fn list(&mut self, close: Tok, depth: usize) -> Result<Vec<Expr>, String> {
        let mut items = Vec::new();
        if self.peek() == Some(&close) {
            self.pos += 1;
            return Ok(items);
        }
        loop {
            items.push(self.binary(0, depth + 1)?);
            match self.peek() {
                Some(Tok::Comma) => self.pos += 1,
                Some(t) if *t == close => {
                    self.pos += 1;
                    return Ok(items);
                }
                _ => return Err(format!("“{}” is missing", describe(&close))),
            }
        }
    }

    fn primary(&mut self, depth: usize) -> Result<Expr, String> {
        let Some(tok) = self.toks.get(self.pos).cloned() else { return Err("the expression ends too early".into()) };
        self.pos += 1;
        match tok {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Regex(p, f) => Ok(Expr::Regex(p, f)),
            Tok::Ident(name) => Ok(match name.as_str() {
                "true" => Expr::Bool(true),
                "false" => Expr::Bool(false),
                "null" => Expr::Null,
                _ => Expr::Ident(name),
            }),
            Tok::LParen => {
                let e = self.binary(0, depth + 1)?;
                self.expect(Tok::RParen, ")")?;
                Ok(e)
            }
            Tok::LBracket => Ok(Expr::List(self.list(Tok::RBracket, depth)?)),
            other => Err(format!("unexpected {}", describe(&other))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> String {
        parse(text).unwrap_or_else(|e| panic!("{text:?}: {e}")).to_string()
    }

    // spec: QUERY-044
    #[test]
    fn query_044_expressions_read_with_the_precedence_of_the_syntax_page() {
        assert_eq!(shown("a || b && c"), "(a || (b && c))");
        assert_eq!(shown("a == 1 && b != 2"), "((a == 1) && (b != 2))");
        assert_eq!(shown("1 + 2 * 3 > 6"), "((1 + (2 * 3)) > 6)");
        assert_eq!(shown("!a && b"), "(!a && b)");
        assert_eq!(shown("-1 + x"), "(-1 + x)");
        assert_eq!(shown("a - b"), "(a - b)");
    }

    // spec: QUERY-044
    #[test]
    fn query_044_calls_members_indexes_lists_and_literals() {
        assert_eq!(shown("file.hasTag(\"a\", 'b')"), "file.hasTag(\"a\", \"b\")");
        assert_eq!(shown("note[\"my prop\"] == null"), "(note[\"my prop\"] == null)");
        assert_eq!(shown("[1, 2.5, true].contains(x)"), "[1, 2.5, true].contains(x)");
        assert_eq!(shown("name.matches(/^a\\/b/i)"), "name.matches(/^a\\/b/i)");
        assert_eq!(shown("price.toFixed(2)"), "price.toFixed(2)");
        assert_eq!(shown("10 / 4"), "(10 / 4)");
        assert_eq!(shown("(1.5).round()"), "1.5.round()");
        assert_eq!(shown("\"a\\\"b\""), "\"a\\\"b\"");
    }

    // spec: QUERY-044
    #[test]
    fn query_044_a_bad_expression_says_what_is_wrong() {
        assert!(parse("").unwrap_err().contains("empty"));
        assert!(parse("a ==").unwrap_err().contains("early"));
        assert!(parse("(a").unwrap_err().contains(')'));
        assert!(parse("\"a").unwrap_err().contains("closed"));
        assert!(parse("a b").unwrap_err().contains("unexpected b"));
        assert!(parse("1(2)").unwrap_err().contains("function"));
        assert!(parse("a @ b").unwrap_err().contains('@'));
        assert!(parse(&"(".repeat(100)).unwrap_err().contains("deeper"));
        assert!(parse(&"a".repeat(MAX_CHARS + 1)).unwrap_err().contains("at most"));
    }

    mod property {
        use super::*;
        use crate::property_test_support;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(property_test_support::config())]
            // spec: QUERY-011
            #[test]
            fn query_011_any_expression_is_refused_or_read_and_nothing_panics(text in "[a-z0-9 .()\\[\\]\"'/!&|=<>+*%,-]{0,300}|\\PC{0,100}") {
                let _ = parse(&text);
            }
        }
    }
}
