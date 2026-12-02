//! The TeX subset of EDIT-047 as a tree (EDIT-049): what is supported, what is not and why.
//! Letters are already in their math alphabet (italic, bold, double-struck, script) when parsed, so
//! the layout only looks up glyphs.

/// The longest formula, in characters (EDIT-049).
pub const MAX_CHARS: usize = 10_000;
/// The deepest nesting of groups, fractions, scripts … (EDIT-049).
pub const MAX_DEPTH: usize = 64;
/// The character that stands for a place still to fill in the builder's TeX field (EDIT-148). The
/// parser refuses it, so a half-filled formula is no formula anywhere: not in the editor, the
/// preview, an SVG or an export.
pub const PLACEHOLDER: char = '\u{25a1}';

/// Why a formula cannot be typeset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(reason: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError(reason.into()))
}

/// The kind of an atom: how much space it gets next to its neighbours (TeXbook chapter 18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Ord,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
}

/// Whether a big operator puts its scripts above and below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limits {
    /// above and below in display style, beside otherwise
    Default,
    /// `\limits`
    Yes,
    /// `\nolimits`
    No,
}

/// The shape of a matrix-like environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Env {
    Matrix,
    PMatrix,
    BMatrix,
    VMatrix,
    Cases,
    Aligned,
    /// `Bmatrix`: braces
    BraceMatrix,
    /// `Vmatrix`: double bars
    DoubleBarMatrix,
    /// `smallmatrix`: in script size, no delimiters
    SmallMatrix,
    /// `\substack`: centred lines, no gaps (#779, EDIT-197)
    Stack,
}

/// Whether `name` is an environment that stacks lines, which is drawn as `aligned` (EDIT-177).
pub fn stacked_environment(name: &str) -> bool {
    Env::named(name) == Some(Env::Aligned)
}

impl Env {
    fn named(name: &str) -> Option<Env> {
        Some(match name {
            "matrix" => Env::Matrix,
            "pmatrix" => Env::PMatrix,
            "bmatrix" => Env::BMatrix,
            "vmatrix" => Env::VMatrix,
            "Bmatrix" => Env::BraceMatrix,
            "Vmatrix" => Env::DoubleBarMatrix,
            "smallmatrix" => Env::SmallMatrix,
            // an `array` is a matrix without delimiters; its column letters and `\hline` are read and not drawn
            "array" => Env::Matrix,
            "cases" => Env::Cases,
            // the environments of `amsmath` that stack lines are drawn as `aligned` (#779, EDIT-177)
            "aligned" | "gathered" | "alignedat" | "align" | "align*" | "alignat" | "alignat*" | "gather" | "gather*" | "equation" | "equation*" | "split" | "multline" | "multline*" => Env::Aligned,
            _ => return None,
        })
    }
}

/// The size a fraction is forced to (`\dfrac`, `\tfrac`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Force {
    Display,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// one symbol (a letter in its alphabet, a number's digit, an operator …)
    Char(char, Class),
    /// upright running text (`\text`)
    Text(String),
    /// a braced group or a whole row
    Group(Vec<Node>),
    Scripts {
        base: Box<Node>,
        sub: Option<Box<Node>>,
        sup: Option<Box<Node>>,
    },
    Frac {
        num: Box<Node>,
        den: Box<Node>,
        bar: bool,
        force: Option<Force>,
    },
    Sqrt {
        index: Option<Box<Node>>,
        body: Box<Node>,
    },
    /// a big operator (`\sum`: the symbol) or a named one (`\sin`, `\lim`)
    Op {
        symbol: Option<char>,
        name: String,
        limits: Limits,
        wants_limits: bool,
    },
    Delimited {
        left: Option<char>,
        right: Option<char>,
        body: Vec<Node>,
    },
    Accent {
        mark: char,
        body: Box<Node>,
    },
    Line {
        over: bool,
        body: Box<Node>,
    },
    /// a space in em, negative for `\!`
    Space(f32),
    Matrix {
        env: Env,
        rows: Vec<Vec<Node>>,
    },
    /// the rest of a row in another style (`\displaystyle` …): 0 display, 1 text, 2 script, 3 scriptscript
    Styled {
        level: u8,
        body: Vec<Node>,
    },
    /// a delimiter that is a fixed size larger (`\big` … `\Bigg`, level 1 to 4)
    Sized {
        ch: char,
        level: u8,
        class: Class,
    },
    /// `\middle`: a delimiter between `\left` and `\right` that grows with them
    Middle(Option<char>),
    /// a mark stretched over or under its body (`\widehat`, `\overbrace`, `\overrightarrow` …)
    Stretch {
        mark: char,
        over: bool,
        /// scripts go above and below, as with a big operator (the braces)
        limits: bool,
        body: Box<Node>,
    },
    /// `\xrightarrow[under]{over}`: an arrow as long as its labels
    XArrow {
        mark: char,
        over: Box<Node>,
        under: Option<Box<Node>>,
    },
    /// `\overset{over}{base}`, `\underset`, `\stackrel`
    Stack {
        base: Box<Node>,
        over: Option<Box<Node>>,
        under: Option<Box<Node>>,
    },
    /// `\phantom`: room without ink; `width` and `height` say which of the two it keeps
    Phantom {
        body: Box<Node>,
        width: bool,
        height: bool,
    },
    /// `\mathbin{…}` and the like: the body with the spacing of an atom of that class
    Classed {
        class: Class,
        body: Box<Node>,
    },
    /// `\boxed`
    Boxed(Box<Node>),
}

/// Parse a formula. Never panics and never loops: every step eats input and the nesting is bounded.
pub fn parse(src: &str) -> Result<Node, ParseError> {
    if src.chars().count() > MAX_CHARS {
        return err(format!("the formula is longer than {MAX_CHARS} characters"));
    }
    if src.contains(PLACEHOLDER) {
        return err(format!("a placeholder ({PLACEHOLDER}) is still to be filled"));
    }
    let mut p = Parser { s: src.chars().collect(), i: 0, depth: 0, font: Font::Italic };
    let row = p.row(End::Eof)?;
    Ok(Node::Group(row))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Font {
    Italic,
    Roman,
    Bold,
    Blackboard,
    Script,
    BoldItalic,
    Fraktur,
    Sans,
    Mono,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Eof,
    Brace,
    Right,
    /// inside an environment: ends at `\end`, `&` or `\\`
    Cell,
}

struct Parser {
    s: Vec<char>,
    i: usize,
    depth: usize,
    font: Font,
}

/// What `\over` and its kin make of the two sides of a row.
#[derive(Clone, Copy)]
enum Over {
    Over,
    Atop,
    Choose,
}

/// A switch inside a row that acts on the rest of it (#779, EDIT-197).
#[derive(Clone, Copy)]
enum Mark {
    Style(u8),
    Over(Over),
}

/// A row with its switches applied: `a \over b` is a fraction of what is left and right of it and
/// `\displaystyle x` sets what follows in display style.
fn fold(out: Vec<Node>, marks: Vec<(usize, Mark)>) -> Result<Vec<Node>, ParseError> {
    if marks.is_empty() {
        return Ok(out);
    }
    let overs: Vec<usize> = marks.iter().enumerate().filter(|(_, (_, m))| matches!(m, Mark::Over(_))).map(|(k, _)| k).collect();
    match overs.as_slice() {
        [] => fold_styles(out, &marks),
        [k] => {
            let (at, Mark::Over(kind)) = marks[*k] else { return err("\\over is lost") };
            let styles = |from: usize, to: usize, shift: usize| marks[from..to].iter().map(|&(i, m)| (i - shift, m)).collect::<Vec<_>>();
            let mut left = out;
            let right = left.split_off(at.min(left.len()));
            let frac = Node::Frac { num: Box::new(Node::Group(fold_styles(left, &styles(0, *k, 0))?)), den: Box::new(Node::Group(fold_styles(right, &styles(*k + 1, marks.len(), at))?)), bar: !matches!(kind, Over::Atop), force: None };
            Ok(vec![match kind {
                Over::Choose => Node::Delimited { left: Some('('), right: Some(')'), body: vec![frac] },
                _ => frac,
            }])
        }
        _ => err("ambiguous: two of \\over, \\atop or \\choose in one group"),
    }
}

/// `nodes` with each style switch applying to what follows it; `marks` are the switches and their positions in `nodes`.
fn fold_styles(nodes: Vec<Node>, marks: &[(usize, Mark)]) -> Result<Vec<Node>, ParseError> {
    let Some((&(at, Mark::Style(level)), later)) = marks.split_first() else { return Ok(nodes) };
    let mut head = nodes;
    let tail = head.split_off(at.min(head.len()));
    let rest: Vec<(usize, Mark)> = later.iter().map(|&(i, m)| (i - at, m)).collect();
    head.push(Node::Styled { level, body: fold_styles(tail, &rest)? });
    Ok(head)
}

/// A token ahead.
enum Tok {
    Char(char),
    Command(String),
}

impl Parser {
    fn peek_char(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek_char().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    /// The next token without eating it: its length is returned with it.
    fn look(&self) -> Option<(Tok, usize)> {
        let c = self.peek_char()?;
        if c != '\\' {
            return Some((Tok::Char(c), 1));
        }
        let mut j = self.i + 1;
        match self.s.get(j) {
            None => Some((Tok::Command(String::new()), 1)),
            Some(&n) if n.is_ascii_alphabetic() => {
                let mut name = String::new();
                while let Some(&l) = self.s.get(j).filter(|l| l.is_ascii_alphabetic()) {
                    name.push(l);
                    j += 1;
                }
                Some((Tok::Command(name), j - self.i))
            }
            Some(&n) => Some((Tok::Command(n.to_string()), 2)),
        }
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return err(format!("nested deeper than {MAX_DEPTH} levels"));
        }
        Ok(())
    }

    /// Nodes up to the end that `end` names (a `}` is eaten, the others are left to the caller).
    fn row(&mut self, end: End) -> Result<Vec<Node>, ParseError> {
        self.enter()?;
        let mut out: Vec<Node> = Vec::new();
        // the switches (`\displaystyle`, `\over` …) and where in `out` they stand, folded when the row ends
        let mut marks: Vec<(usize, Mark)> = Vec::new();
        loop {
            self.skip_ws();
            let Some((tok, len)) = self.look() else {
                return match end {
                    End::Eof => break,
                    End::Brace => err("a { is not closed"),
                    End::Right => err("\\left without \\right"),
                    End::Cell => err("\\begin without \\end"),
                };
            };
            match &tok {
                Tok::Char('}') => {
                    if end == End::Brace {
                        self.i += 1;
                        break;
                    }
                    return err("a } without a {");
                }
                Tok::Char('&') => {
                    if end == End::Cell {
                        break;
                    }
                    return err("& outside of an environment");
                }
                Tok::Command(c) if c == "\\" => {
                    if end == End::Cell {
                        break;
                    }
                    return err("\\\\ outside of an environment");
                }
                Tok::Command(c) if c == "right" => {
                    if end == End::Right {
                        break;
                    }
                    return err("\\right without \\left");
                }
                Tok::Command(c) if c == "end" => {
                    if end == End::Cell {
                        break;
                    }
                    return err("\\end without \\begin");
                }
                Tok::Char('^' | '_') => return err("a script without a base"),
                Tok::Command(c) => {
                    let mark = match c.as_str() {
                        "displaystyle" => Some(Mark::Style(0)),
                        "textstyle" => Some(Mark::Style(1)),
                        "scriptstyle" => Some(Mark::Style(2)),
                        "scriptscriptstyle" => Some(Mark::Style(3)),
                        "over" => Some(Mark::Over(Over::Over)),
                        "atop" => Some(Mark::Over(Over::Atop)),
                        "choose" => Some(Mark::Over(Over::Choose)),
                        _ => None,
                    };
                    if let Some(m) = mark {
                        self.i += len;
                        marks.push((out.len(), m));
                        continue;
                    }
                    if c == "middle" {
                        if end != End::Right {
                            return err("\\middle outside of \\left … \\right");
                        }
                        self.i += len;
                        let d = self.delimiter("\\middle")?;
                        out.push(Node::Middle(d));
                        continue;
                    }
                    // the colour is not drawn: the text colour of the theme stays (#779)
                    if c == "color" {
                        self.i += len;
                        self.colour_spec()?;
                        continue;
                    }
                }
                _ => {}
            }
            let atom = self.atom()?;
            let atom = self.scripts(atom)?;
            out.push(atom);
        }
        self.depth -= 1;
        fold(out, marks)
    }

    /// The colour of `\color` or `\textcolor`: a name, `#rrggbb` or `[model]{values}`, read and left out.
    fn colour_spec(&mut self) -> Result<(), ParseError> {
        self.skip_ws();
        if self.peek_char() == Some('[') {
            while let Some(c) = self.peek_char() {
                self.i += 1;
                if c == ']' {
                    break;
                }
            }
        }
        self.skip_ws();
        if self.peek_char() != Some('{') {
            return err("a colour needs a {…} argument");
        }
        self.i += 1;
        loop {
            match self.peek_char() {
                Some('}') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(c) if c.is_ascii_alphanumeric() || "#,.! -".contains(c) => self.i += 1,
                _ => return err("this is not a colour"),
            }
        }
    }

    /// The scripts that follow an atom (`^`, `_`, primes), in either order. `\limits` after a big
    /// operator is read first, so that `\int\limits_a^b` works.
    fn scripts(&mut self, base: Node) -> Result<Node, ParseError> {
        let mut base = base;
        let (mut sub, mut sup): (Option<Node>, Option<Node>) = (None, None);
        let mut primes = 0;
        loop {
            self.skip_ws();
            if let (Some((Tok::Command(c), len)), Node::Op { limits, .. }) = (self.look(), &mut base) {
                if c == "limits" || c == "nolimits" {
                    *limits = if c == "limits" { Limits::Yes } else { Limits::No };
                    self.i += len;
                    continue;
                }
            }
            match self.peek_char() {
                Some('^') => {
                    self.i += 1;
                    if sup.is_some() {
                        return err("a double superscript");
                    }
                    sup = Some(self.argument("^")?);
                }
                Some('_') => {
                    self.i += 1;
                    if sub.is_some() {
                        return err("a double subscript");
                    }
                    sub = Some(self.argument("_")?);
                }
                Some('\'') => {
                    self.i += 1;
                    if sup.is_some() && primes == 0 {
                        return err("a double superscript");
                    }
                    primes += 1;
                    sup = Some(Node::Group(vec![Node::Char(['′', '″', '‴', '⁗'][(primes - 1usize).min(3)], Class::Ord)]));
                }
                _ => break,
            }
        }
        if sub.is_none() && sup.is_none() {
            return Ok(base);
        }
        Ok(Node::Scripts { base: Box::new(base), sub: sub.map(Box::new), sup: sup.map(Box::new) })
    }

    /// The argument of a command or a script: a group, or the next single token.
    fn argument(&mut self, of: &str) -> Result<Node, ParseError> {
        self.skip_ws();
        match self.look() {
            None | Some((Tok::Char('}' | '&' | '^' | '_'), _)) => err(format!("{of} has no argument")),
            Some((Tok::Command(c), _)) if matches!(c.as_str(), "right" | "end" | "\\") => err(format!("{of} has no argument")),
            Some((Tok::Char('{'), _)) => {
                self.i += 1;
                Ok(Node::Group(self.row(End::Brace)?))
            }
            Some(_) => {
                self.enter()?;
                let n = self.atom();
                self.depth -= 1;
                n
            }
        }
    }

    /// The text of `{…}` as it is written, for `\text` and names.
    fn raw_group(&mut self, of: &str) -> Result<String, ParseError> {
        self.skip_ws();
        if self.peek_char() != Some('{') {
            return err(format!("{of} needs a {{…}} argument"));
        }
        self.i += 1;
        let mut out = String::new();
        let mut depth = 0usize;
        loop {
            let Some(c) = self.peek_char() else { return err(format!("the {{ of {of} is not closed")) };
            self.i += 1;
            match c {
                '{' => {
                    depth += 1;
                    out.push(c);
                }
                '}' if depth == 0 => return Ok(out),
                '}' => {
                    depth -= 1;
                    out.push(c);
                }
                '\\' => match self.peek_char() {
                    Some(n @ ('{' | '}' | '$' | '%' | '&' | '#' | '_')) => {
                        self.i += 1;
                        out.push(n);
                    }
                    Some(' ') => {
                        self.i += 1;
                        out.push(' ');
                    }
                    _ => return err(format!("a command inside {of} is not supported")),
                },
                // TeX reads these as commands or errors in running text (`%` comments out the rest of the
                // line, `^^5c` is a backslash): they are text only behind a backslash (TEX-029)
                '%' | '#' | '&' | '^' | '_' | '$' | '~' => return err(format!("{c} inside {of} must be written \\{c}")),
                c if c.is_control() && !c.is_whitespace() => return err(format!("a control character inside {of}")),
                c => out.push(c),
            }
        }
    }

    fn with_font(&mut self, font: Font, of: &str) -> Result<Node, ParseError> {
        let old = std::mem::replace(&mut self.font, font);
        let n = self.argument(of);
        self.font = old;
        n
    }

    /// One atom: a symbol, a group or a command with its arguments.
    fn atom(&mut self) -> Result<Node, ParseError> {
        let Some((tok, len)) = self.look() else { return err("the formula ends early") };
        self.i += len;
        match tok {
            Tok::Char(c) => self.plain(c),
            Tok::Command(name) => self.command(&name),
        }
    }

    fn plain(&mut self, c: char) -> Result<Node, ParseError> {
        Ok(match c {
            '{' => Node::Group(self.row(End::Brace)?),
            'a'..='z' | 'A'..='Z' | '0'..='9' => Node::Char(styled(c, self.font), Class::Ord),
            '+' => Node::Char('+', Class::Bin),
            '-' => Node::Char('\u{2212}', Class::Bin),
            '*' => Node::Char('\u{2217}', Class::Bin),
            '=' | '<' | '>' | ':' => Node::Char(c, Class::Rel),
            '(' | '[' => Node::Char(c, Class::Open),
            ')' | ']' => Node::Char(c, Class::Close),
            ',' | ';' => Node::Char(c, Class::Punct),
            '|' | '/' | '!' | '.' | '?' | '@' => Node::Char(c, Class::Ord),
            '~' => Node::Space(0.25),
            '\u{80}'.. => Node::Char(c, Class::Ord),
            _ => return err(format!("the character {c} is not supported")),
        })
    }

    fn command(&mut self, name: &str) -> Result<Node, ParseError> {
        if let Some((ch, class)) = symbol(name) {
            let greek = ('\u{3b1}'..='\u{3c9}').contains(&ch) || "ϑϰϕϱϖϵ".contains(ch);
            return Ok(Node::Char(if greek { styled(ch, self.font) } else { ch }, class));
        }
        if let Some((symbol, limits)) = big_operator(name) {
            return Ok(Node::Op { symbol: Some(symbol), name: String::new(), limits: Limits::Default, wants_limits: limits });
        }
        if FUNCTIONS.contains(&name) {
            return Ok(Node::Op { symbol: None, name: name.to_string(), limits: Limits::Default, wants_limits: LIMIT_FUNCTIONS.contains(&name) });
        }
        if let Some(em) = space(name) {
            return Ok(Node::Space(em));
        }
        Ok(match name {
            // no equation numbers are drawn: these ask for none, or give one by hand (#779, EDIT-177)
            "nonumber" | "notag" => Node::Group(Vec::new()),
            "tag" => {
                let starred = self.peek_char() == Some('*');
                if starred {
                    self.i += 1;
                }
                let label = self.raw_group("\\tag")?;
                Node::Group(vec![Node::Space(2.0), Node::Text(if starred { label } else { format!("({label})") })])
            }
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                let num = self.argument(name)?;
                let den = self.argument(name)?;
                let force = match name {
                    "dfrac" | "cfrac" | "dbinom" => Some(Force::Display),
                    "tfrac" | "tbinom" => Some(Force::Text),
                    _ => None,
                };
                let binom = name.ends_with("binom");
                let frac = Node::Frac { num: Box::new(num), den: Box::new(den), bar: !binom, force };
                if binom {
                    Node::Delimited { left: Some('('), right: Some(')'), body: vec![frac] }
                } else {
                    frac
                }
            }
            "sqrt" => {
                let index = self.bracket_argument("\\sqrt")?.map(Box::new);
                Node::Sqrt { index, body: Box::new(self.argument("\\sqrt")?) }
            }
            "left" => return self.delimited(),
            "begin" => return self.environment(),
            "operatorname" => {
                let starred = self.peek_char() == Some('*');
                if starred {
                    self.i += 1;
                }
                let name = self.raw_group("\\operatorname")?;
                if name.is_empty() {
                    return err("\\operatorname has no name");
                }
                let wants_limits = starred || LIMIT_FUNCTIONS.contains(&name.as_str());
                Node::Op { symbol: None, name, limits: Limits::Default, wants_limits }
            }
            "text" | "textrm" | "textnormal" | "mbox" => Node::Text(self.raw_group(&format!("\\{name}"))?),
            // the styles of text are the math alphabets of the same look (#779, EDIT-197)
            "textbf" | "textit" | "emph" | "textsf" | "texttt" => {
                let font = match name {
                    "textbf" => Font::Bold,
                    "textit" | "emph" => Font::Italic,
                    "textsf" => Font::Sans,
                    _ => Font::Mono,
                };
                Node::Text(self.raw_group(&format!("\\{name}"))?.chars().map(|c| styled(c, font)).collect())
            }
            "mathrm" => self.with_font(Font::Roman, "\\mathrm")?,
            "mathbf" => self.with_font(Font::Bold, "\\mathbf")?,
            "mathit" | "mathnormal" => self.with_font(Font::Italic, &format!("\\{name}"))?,
            "mathbb" => self.with_font(Font::Blackboard, "\\mathbb")?,
            "mathcal" | "mathscr" => self.with_font(Font::Script, &format!("\\{name}"))?,
            "mathfrak" => self.with_font(Font::Fraktur, "\\mathfrak")?,
            "mathsf" => self.with_font(Font::Sans, "\\mathsf")?,
            "mathtt" => self.with_font(Font::Mono, "\\mathtt")?,
            "boldsymbol" | "bm" | "pmb" => self.with_font(Font::BoldItalic, &format!("\\{name}"))?,
            "hat" | "bar" | "vec" | "dot" | "ddot" | "dddot" | "tilde" | "check" | "acute" | "grave" | "breve" | "mathring" => {
                let mark = match name {
                    "hat" => '\u{2c6}',
                    "bar" => '\u{af}',
                    "vec" => '\u{20d7}',
                    "dot" => '\u{2d9}',
                    "ddot" => '\u{a8}',
                    "dddot" => '\u{20db}',
                    "tilde" => '\u{2dc}',
                    "acute" => '\u{b4}',
                    "grave" => '`',
                    "breve" => '\u{2d8}',
                    "mathring" => '\u{2da}',
                    _ => '\u{2c7}',
                };
                Node::Accent { mark, body: Box::new(self.argument(&format!("\\{name}"))?) }
            }
            "widehat" | "widetilde" | "overrightarrow" | "overleftarrow" | "overleftrightarrow" | "overbrace" | "underbrace" | "underrightarrow" | "underleftarrow" | "underleftrightarrow" => {
                let (mark, over) = match name {
                    "widehat" => ('\u{2c6}', true),
                    "widetilde" => ('\u{2dc}', true),
                    "overrightarrow" => ('\u{2192}', true),
                    "overleftarrow" => ('\u{2190}', true),
                    "overleftrightarrow" => ('\u{2194}', true),
                    "overbrace" => ('\u{23de}', true),
                    "underbrace" => ('\u{23df}', false),
                    "underrightarrow" => ('\u{2192}', false),
                    "underleftarrow" => ('\u{2190}', false),
                    _ => ('\u{2194}', false),
                };
                let limits = name.ends_with("brace");
                Node::Stretch { mark, over, limits, body: Box::new(self.argument(&format!("\\{name}"))?) }
            }
            "xrightarrow" | "xleftarrow" | "xleftrightarrow" | "xRightarrow" | "xLeftarrow" | "xLeftrightarrow" | "xmapsto" | "xhookrightarrow" => {
                let mark = match name {
                    "xrightarrow" => '\u{2192}',
                    "xleftarrow" => '\u{2190}',
                    "xleftrightarrow" => '\u{2194}',
                    "xRightarrow" => '\u{21d2}',
                    "xLeftarrow" => '\u{21d0}',
                    "xLeftrightarrow" => '\u{21d4}',
                    "xmapsto" => '\u{21a6}',
                    _ => '\u{21aa}',
                };
                let under = self.bracket_argument(&format!("\\{name}"))?.map(Box::new);
                Node::XArrow { mark, over: Box::new(self.argument(&format!("\\{name}"))?), under }
            }
            "overset" | "stackrel" | "underset" => {
                let label = Box::new(self.argument(&format!("\\{name}"))?);
                let base = Box::new(self.argument(&format!("\\{name}"))?);
                let (over, under) = if name == "underset" { (None, Some(label)) } else { (Some(label), None) };
                Node::Stack { base, over, under }
            }
            "substack" => {
                let inner = self.balanced_group("\\substack")?;
                let mut sub = Parser { s: format!("{inner}\\end{{substack}}").chars().collect(), i: 0, depth: self.depth, font: self.font };
                Node::Matrix { env: Env::Stack, rows: sub.rows("substack")? }
            }
            "not" => {
                self.skip_ws();
                match self.atom()? {
                    Node::Char(c, class) => match negated(c) {
                        Some(n) => Node::Char(n, class),
                        None => return err(format!("\\not before {c} is not supported")),
                    },
                    _ => return err("\\not needs a relation symbol after it"),
                }
            }
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "Bigl" | "biggl" | "Biggl" | "bigr" | "Bigr" | "biggr" | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                let level = match name.trim_end_matches(['l', 'r', 'm']) {
                    "big" => 1,
                    "Big" => 2,
                    "bigg" => 3,
                    _ => 4,
                };
                let class = match name.chars().last() {
                    Some('l') => Class::Open,
                    Some('r') => Class::Close,
                    Some('m') => Class::Rel,
                    _ => Class::Ord,
                };
                match self.delimiter(&format!("\\{name}"))? {
                    Some(ch) => Node::Sized { ch, level, class },
                    None => Node::Group(Vec::new()),
                }
            }
            "phantom" | "hphantom" | "vphantom" => Node::Phantom { body: Box::new(self.argument(&format!("\\{name}"))?), width: name != "vphantom", height: name != "hphantom" },
            "mathbin" | "mathrel" | "mathord" | "mathopen" | "mathclose" | "mathpunct" => {
                let class = match name {
                    "mathbin" => Class::Bin,
                    "mathrel" => Class::Rel,
                    "mathopen" => Class::Open,
                    "mathclose" => Class::Close,
                    "mathpunct" => Class::Punct,
                    _ => Class::Ord,
                };
                Node::Classed { class, body: Box::new(self.argument(&format!("\\{name}"))?) }
            }
            "boxed" => Node::Boxed(Box::new(self.argument("\\boxed")?)),
            "textcolor" => {
                self.colour_spec()?;
                self.argument("\\textcolor")?
            }
            "bmod" => Node::Group(vec![Node::Space(4.0 / 18.0), mod_name(), Node::Space(4.0 / 18.0)]),
            "mod" | "pmod" => {
                let arg = self.argument(&format!("\\{name}"))?;
                let mut out = vec![Node::Space(1.0)];
                if name == "pmod" {
                    out.push(Node::Char('(', Class::Open));
                }
                out.extend([mod_name(), Node::Space(6.0 / 18.0), arg]);
                if name == "pmod" {
                    out.push(Node::Char(')', Class::Close));
                }
                Node::Group(out)
            }
            "hspace" | "kern" | "mkern" | "hskip" | "mskip" => {
                if name == "hspace" && self.peek_char() == Some('*') {
                    self.i += 1;
                }
                self.skip_ws();
                let text = if self.peek_char() == Some('{') { self.raw_group(&format!("\\{name}"))? } else { self.dimension() };
                Node::Space(em_of(&text, name)?)
            }
            // read and left out: a label names an equation, a rule between rows is not drawn, a strut has no width
            "label" | "hline" | "mathstrut" | "strut" => {
                if name == "label" {
                    self.raw_group("\\label")?;
                }
                Node::Group(Vec::new())
            }
            "overline" => Node::Line { over: true, body: Box::new(self.argument("\\overline")?) },
            "underline" => Node::Line { over: false, body: Box::new(self.argument("\\underline")?) },
            "limits" | "nolimits" => return err(format!("\\{name} needs a big operator right before it")),
            "" => return err("a \\ at the end"),
            other => return err(format!("the command \\{other} is not supported")),
        })
    }

    /// The delimiter after `\left` or `\right`, `None` for `.`.
    fn delimiter(&mut self, of: &str) -> Result<Option<char>, ParseError> {
        self.skip_ws();
        let Some((tok, len)) = self.look() else { return err(format!("{of} has no delimiter")) };
        self.i += len;
        match tok {
            Tok::Char('.') => Ok(None),
            Tok::Char(c @ ('(' | ')' | '[' | ']' | '|' | '/')) => Ok(Some(c)),
            Tok::Char('<') => Ok(Some('\u{27e8}')),
            Tok::Char('>') => Ok(Some('\u{27e9}')),
            Tok::Command(n) => match delimiter_symbol(&n) {
                Some(c) => Ok(Some(c)),
                None => err(format!("\\{n} is not a delimiter after {of}")),
            },
            Tok::Char(c) => err(format!("{c} is not a delimiter after {of}")),
        }
    }

    fn delimited(&mut self) -> Result<Node, ParseError> {
        let left = self.delimiter("\\left")?;
        let body = self.row(End::Right)?;
        // the row stopped before `\right`
        self.skip_ws();
        self.i += 6;
        let right = self.delimiter("\\right")?;
        Ok(Node::Delimited { left, right, body })
    }

    fn environment(&mut self) -> Result<Node, ParseError> {
        let name = self.raw_group("\\begin")?;
        let Some(env) = Env::named(&name) else { return err(format!("the environment {name} is not supported")) };
        // the column letters of an `array` (`{c|c}`) are read; every column is centred
        if name == "array" {
            self.raw_group("\\begin{array}")?;
        }
        Ok(Node::Matrix { env, rows: self.rows(&name)? })
    }

    /// The `[…]` that may follow a command (the index of `\sqrt`, the label under `\xrightarrow`), parsed.
    fn bracket_argument(&mut self, of: &str) -> Result<Option<Node>, ParseError> {
        self.skip_ws();
        if self.peek_char() != Some('[') {
            return Ok(None);
        }
        self.i += 1;
        let start = self.i;
        let mut depth = 0usize;
        while let Some(c) = self.peek_char() {
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                ']' if depth == 0 => break,
                _ => {}
            }
            self.i += 1;
        }
        if self.peek_char() != Some(']') {
            return err(format!("the [ of {of} is not closed"));
        }
        let inner: String = self.s[start..self.i].iter().collect();
        self.i += 1;
        let mut sub = Parser { s: inner.chars().collect(), i: 0, depth: self.depth, font: self.font };
        Ok(Some(Node::Group(sub.row(End::Eof)?)))
    }

    /// The inside of a `{…}` as it is written, braces and commands kept (for `\substack`).
    fn balanced_group(&mut self, of: &str) -> Result<String, ParseError> {
        self.skip_ws();
        if self.peek_char() != Some('{') {
            return err(format!("{of} needs a {{…}} argument"));
        }
        self.i += 1;
        let start = self.i;
        let mut depth = 0usize;
        while let Some(c) = self.peek_char() {
            match c {
                // `\{` and `\}` are no braces
                '\\' => self.i += 1,
                '{' => depth += 1,
                '}' if depth == 0 => {
                    let inner = self.s[start..self.i].iter().collect();
                    self.i += 1;
                    return Ok(inner);
                }
                '}' => depth -= 1,
                _ => {}
            }
            self.i += 1;
        }
        err(format!("the {{ of {of} is not closed"))
    }

    /// A length as `\kern` reads it: a sign, a number and a unit, without braces.
    fn dimension(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek_char().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.')) {
            out.push(c);
            self.i += 1;
        }
        out
    }

    /// The rows of an environment up to its `\end{name}`, which is read.
    fn rows(&mut self, name: &str) -> Result<Vec<Vec<Node>>, ParseError> {
        let mut rows: Vec<Vec<Node>> = vec![Vec::new()];
        loop {
            let cell = self.row(End::Cell)?;
            if let Some(row) = rows.last_mut() {
                row.push(Node::Group(cell));
            }
            self.skip_ws();
            match self.look() {
                Some((Tok::Char('&'), _)) => self.i += 1,
                Some((Tok::Command(c), len)) if c == "\\" => {
                    self.i += len;
                    // the space after a row, `\\[2pt]` or `\\*`, is not drawn
                    if self.peek_char() == Some('*') {
                        self.i += 1;
                    }
                    if self.peek_char() == Some('[') {
                        let close = self.s[self.i..].iter().position(|&c| c == ']');
                        if let Some(n) = close.filter(|&n| self.s[self.i + 1..self.i + n].iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.' | ' '))) {
                            self.i += n + 1;
                        }
                    }
                    rows.push(Vec::new());
                }
                Some((Tok::Command(c), len)) if c == "end" => {
                    self.i += len;
                    let closing = self.raw_group("\\end")?;
                    if closing != name {
                        return err(format!("\\begin{{{name}}} is closed by \\end{{{closing}}}"));
                    }
                    break;
                }
                _ => return err("\\begin without \\end"),
            }
        }
        // a trailing `\\` leaves an empty last row
        if rows.len() > 1 && rows.last().is_some_and(|r| r.len() == 1 && matches!(&r[0], Node::Group(g) if g.is_empty())) {
            rows.pop();
        }
        Ok(rows)
    }
}

/// The name `mod` of `\bmod`, `\pmod` and `\mod`.
fn mod_name() -> Node {
    Node::Op { symbol: None, name: "mod".to_string(), limits: Limits::Default, wants_limits: false }
}

/// A length of TeX in em (a font of 10 pt; a `\kern` or `\hspace` that is not longer than 20 em).
fn em_of(text: &str, of: &str) -> Result<f32, ParseError> {
    let text = text.trim();
    let at = text.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(text.len());
    let (number, unit) = text.split_at(at);
    let n: f32 = number.trim().parse().map_err(|_| ParseError(format!("\\{of} needs a length such as 1em")))?;
    let em = match unit.trim() {
        "em" => n,
        "ex" => n * 0.43,
        "mu" => n / 18.0,
        "pt" => n / 10.0,
        "bp" => n * 1.00375 / 10.0,
        "mm" => n * 2.84527 / 10.0,
        "cm" => n * 28.4527 / 10.0,
        "in" => n * 72.27 / 10.0,
        _ => return err(format!("\\{of} needs a length in em, ex, mu, pt, mm, cm or in")),
    };
    if !em.is_finite() || em.abs() > 20.0 {
        return err(format!("the length of \\{of} is more than 20 em"));
    }
    Ok(em)
}

/// The relation `c` struck through (`\not`), when Unicode has it as one character.
fn negated(c: char) -> Option<char> {
    Some(match c {
        '=' => '\u{2260}',
        '<' => '\u{226e}',
        '>' => '\u{226f}',
        '\u{2264}' => '\u{2270}',
        '\u{2265}' => '\u{2271}',
        '\u{2208}' => '\u{2209}',
        '\u{220b}' => '\u{220c}',
        '\u{2282}' => '\u{2284}',
        '\u{2283}' => '\u{2285}',
        '\u{2286}' => '\u{2288}',
        '\u{2287}' => '\u{2289}',
        '\u{2261}' => '\u{2262}',
        '\u{223c}' => '\u{2241}',
        '\u{2243}' => '\u{2244}',
        '\u{2245}' => '\u{2247}',
        '\u{2248}' => '\u{2249}',
        '\u{2223}' => '\u{2224}',
        '\u{2225}' => '\u{2226}',
        '\u{22a2}' => '\u{22ac}',
        '\u{22a8}' => '\u{22ad}',
        '\u{2203}' => '\u{2204}',
        '\u{2190}' => '\u{219a}',
        '\u{2192}' => '\u{219b}',
        '\u{2194}' => '\u{21ae}',
        '\u{21d0}' => '\u{21cd}',
        '\u{21d2}' => '\u{21cf}',
        '\u{21d4}' => '\u{21ce}',
        '\u{227a}' => '\u{2280}',
        '\u{227b}' => '\u{2281}',
        '\u{2291}' => '\u{22e2}',
        '\u{2292}' => '\u{22e3}',
        '\u{224d}' => '\u{226d}',
        _ => return None,
    })
}

/// `c` in the math alphabet of `font`.
fn styled(c: char, font: Font) -> char {
    let at = |base: u32, off: u32| char::from_u32(base + off).unwrap_or(c);
    let greek_italic = |c: char| match c {
        '\u{3b1}'..='\u{3c9}' => at(0x1D6FC, c as u32 - 0x3B1),
        '\u{3d1}' => '\u{1D717}',
        '\u{3f0}' => '\u{1D718}',
        '\u{3d5}' => '\u{1D719}',
        '\u{3f1}' => '\u{1D71A}',
        '\u{3d6}' => '\u{1D71B}',
        '\u{3f5}' => '\u{1D716}',
        c => c,
    };
    let u = c.is_ascii_uppercase().then(|| c as u32 - 'A' as u32);
    let l = c.is_ascii_lowercase().then(|| c as u32 - 'a' as u32);
    let d = c.is_ascii_digit().then(|| c as u32 - '0' as u32);
    match font {
        Font::Roman => c,
        Font::Italic => match (u, l) {
            (Some(u), _) => at(0x1D434, u),
            (_, Some(7)) => '\u{210E}',
            (_, Some(l)) => at(0x1D44E, l),
            _ => greek_italic(c),
        },
        Font::Bold => match (u, l, d) {
            (Some(u), _, _) => at(0x1D400, u),
            (_, Some(l), _) => at(0x1D41A, l),
            (_, _, Some(d)) => at(0x1D7CE, d),
            _ => greek_italic(c),
        },
        Font::Blackboard => match (u, l, d) {
            (Some(u), _, _) => match c {
                'C' => '\u{2102}',
                'H' => '\u{210D}',
                'N' => '\u{2115}',
                'P' => '\u{2119}',
                'Q' => '\u{211A}',
                'R' => '\u{211D}',
                'Z' => '\u{2124}',
                _ => at(0x1D538, u),
            },
            (_, Some(l), _) => at(0x1D552, l),
            (_, _, Some(d)) => at(0x1D7D8, d),
            _ => c,
        },
        Font::BoldItalic => match (u, l, d) {
            (Some(u), _, _) => at(0x1D468, u),
            (_, Some(l), _) => at(0x1D482, l),
            (_, _, Some(d)) => at(0x1D7CE, d),
            _ => match c {
                '\u{3b1}'..='\u{3c9}' => at(0x1D736, c as u32 - 0x3B1),
                c => greek_italic(c),
            },
        },
        Font::Fraktur => match (u, l) {
            (Some(u), _) => match c {
                'C' => '\u{212D}',
                'H' => '\u{210C}',
                'I' => '\u{2111}',
                'R' => '\u{211C}',
                'Z' => '\u{2128}',
                _ => at(0x1D504, u),
            },
            (_, Some(l)) => at(0x1D51E, l),
            _ => c,
        },
        Font::Sans => match (u, l, d) {
            (Some(u), _, _) => at(0x1D5A0, u),
            (_, Some(l), _) => at(0x1D5BA, l),
            (_, _, Some(d)) => at(0x1D7E2, d),
            _ => c,
        },
        Font::Mono => match (u, l, d) {
            (Some(u), _, _) => at(0x1D670, u),
            (_, Some(l), _) => at(0x1D68A, l),
            (_, _, Some(d)) => at(0x1D7F6, d),
            _ => c,
        },
        Font::Script => match (u, l) {
            (Some(u), _) => match c {
                'B' => '\u{212C}',
                'E' => '\u{2130}',
                'F' => '\u{2131}',
                'H' => '\u{210B}',
                'I' => '\u{2110}',
                'L' => '\u{2112}',
                'M' => '\u{2133}',
                'R' => '\u{211B}',
                _ => at(0x1D49C, u),
            },
            (_, Some(l)) => match c {
                'e' => '\u{212F}',
                'g' => '\u{210A}',
                'o' => '\u{2134}',
                _ => at(0x1D4B6, l),
            },
            _ => c,
        },
    }
}

/// Spaces in em (`\,` is 3/18 em).
fn space(name: &str) -> Option<f32> {
    Some(match name {
        "," => 3.0 / 18.0,
        ":" | ">" => 4.0 / 18.0,
        ";" => 5.0 / 18.0,
        "!" => -3.0 / 18.0,
        " " => 0.25,
        "quad" => 1.0,
        "qquad" => 2.0,
        "enspace" => 0.5,
        "thinspace" => 3.0 / 18.0,
        "medspace" => 4.0 / 18.0,
        "thickspace" => 5.0 / 18.0,
        "negthinspace" => -3.0 / 18.0,
        "negmedspace" => -4.0 / 18.0,
        "negthickspace" => -5.0 / 18.0,
        _ => return None,
    })
}

/// The delimiters that `\left` and `\right` take as commands.
fn delimiter_symbol(name: &str) -> Option<char> {
    Some(match name {
        "{" | "lbrace" => '{',
        "}" | "rbrace" => '}',
        "langle" => '\u{27e8}',
        "rangle" => '\u{27e9}',
        "lfloor" => '\u{230a}',
        "rfloor" => '\u{230b}',
        "lceil" => '\u{2308}',
        "rceil" => '\u{2309}',
        "|" | "Vert" => '\u{2016}',
        "vert" | "lvert" | "rvert" => '|',
        "backslash" => '\\',
        "uparrow" => '\u{2191}',
        "downarrow" => '\u{2193}',
        "Uparrow" => '\u{21d1}',
        "Downarrow" => '\u{21d3}',
        "updownarrow" => '\u{2195}',
        "Updownarrow" => '\u{21d5}',
        "lVert" | "rVert" => '\u{2016}',
        "lbrack" => '[',
        "rbrack" => ']',
        _ => return None,
    })
}

/// The big operators: the command, its symbol and whether it has limits above and below in display style.
pub const BIG_OPERATORS: &[(&str, char, bool)] = &[
    ("sum", '\u{2211}', true),
    ("prod", '\u{220f}', true),
    ("coprod", '\u{2210}', true),
    ("bigcup", '\u{22c3}', true),
    ("bigcap", '\u{22c2}', true),
    ("bigvee", '\u{22c1}', true),
    ("bigwedge", '\u{22c0}', true),
    ("bigoplus", '\u{2a01}', true),
    ("bigotimes", '\u{2a02}', true),
    ("bigsqcup", '\u{2a06}', true),
    ("bigodot", '\u{2a00}', true),
    ("biguplus", '\u{2a04}', true),
    ("int", '\u{222b}', false),
    ("iint", '\u{222c}', false),
    ("iiint", '\u{222d}', false),
    ("oint", '\u{222e}', false),
];

/// A big operator: its symbol and whether it has limits above and below in display style.
fn big_operator(name: &str) -> Option<(char, bool)> {
    BIG_OPERATORS.iter().find(|(n, ..)| *n == name).map(|(_, c, l)| (*c, *l))
}

pub const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth", "log", "ln", "lg", "exp", "lim", "limsup", "liminf", "max", "min", "sup", "inf", "det", "gcd", "deg", "dim", "ker", "arg", "Pr",
    "hom", "injlim", "projlim",
];

/// The named operators that have limits above and below in display style.
pub(super) const LIMIT_FUNCTIONS: &[&str] = &["injlim", "projlim", "lim", "limsup", "liminf", "max", "min", "sup", "inf", "det", "gcd", "Pr"];

/// The Greek letters and what they are called.
pub const GREEK: [(&str, char); 31] = [
    ("alpha", '\u{3b1}'),
    ("beta", '\u{3b2}'),
    ("gamma", '\u{3b3}'),
    ("delta", '\u{3b4}'),
    ("varepsilon", '\u{3b5}'),
    ("zeta", '\u{3b6}'),
    ("eta", '\u{3b7}'),
    ("theta", '\u{3b8}'),
    ("iota", '\u{3b9}'),
    ("kappa", '\u{3ba}'),
    ("lambda", '\u{3bb}'),
    ("mu", '\u{3bc}'),
    ("nu", '\u{3bd}'),
    ("xi", '\u{3be}'),
    ("omicron", '\u{3bf}'),
    ("pi", '\u{3c0}'),
    ("rho", '\u{3c1}'),
    ("varsigma", '\u{3c2}'),
    ("sigma", '\u{3c3}'),
    ("tau", '\u{3c4}'),
    ("upsilon", '\u{3c5}'),
    ("varphi", '\u{3c6}'),
    ("chi", '\u{3c7}'),
    ("psi", '\u{3c8}'),
    ("omega", '\u{3c9}'),
    ("epsilon", '\u{3f5}'),
    ("vartheta", '\u{3d1}'),
    ("varkappa", '\u{3f0}'),
    ("phi", '\u{3d5}'),
    ("varrho", '\u{3f1}'),
    ("varpi", '\u{3d6}'),
];

/// The capital Greek letters that are not Latin ones.
pub const CAPITALS: [(&str, char); 11] =
    [("Gamma", '\u{393}'), ("Delta", '\u{394}'), ("Theta", '\u{398}'), ("Lambda", '\u{39b}'), ("Xi", '\u{39e}'), ("Pi", '\u{3a0}'), ("Sigma", '\u{3a3}'), ("Upsilon", '\u{3a5}'), ("Phi", '\u{3a6}'), ("Psi", '\u{3a8}'), ("Omega", '\u{3a9}')];

/// The other symbols: relations, arrows, binary operators, ordinary symbols and delimiters.
pub const SYMBOLS: &[(&str, char, Class)] = &[
    // relations
    ("le", '\u{2264}', Class::Rel),
    ("leq", '\u{2264}', Class::Rel),
    ("ge", '\u{2265}', Class::Rel),
    ("geq", '\u{2265}', Class::Rel),
    ("ne", '\u{2260}', Class::Rel),
    ("neq", '\u{2260}', Class::Rel),
    ("approx", '\u{2248}', Class::Rel),
    ("equiv", '\u{2261}', Class::Rel),
    ("sim", '\u{223c}', Class::Rel),
    ("simeq", '\u{2243}', Class::Rel),
    ("cong", '\u{2245}', Class::Rel),
    ("propto", '\u{221d}', Class::Rel),
    ("ll", '\u{226a}', Class::Rel),
    ("gg", '\u{226b}', Class::Rel),
    ("in", '\u{2208}', Class::Rel),
    ("notin", '\u{2209}', Class::Rel),
    ("ni", '\u{220b}', Class::Rel),
    ("subset", '\u{2282}', Class::Rel),
    ("supset", '\u{2283}', Class::Rel),
    ("subseteq", '\u{2286}', Class::Rel),
    ("supseteq", '\u{2287}', Class::Rel),
    ("perp", '\u{22a5}', Class::Rel),
    ("parallel", '\u{2225}', Class::Rel),
    ("mid", '\u{2223}', Class::Rel),
    ("vdash", '\u{22a2}', Class::Rel),
    ("models", '\u{22a8}', Class::Rel),
    ("prec", '\u{227a}', Class::Rel),
    ("succ", '\u{227b}', Class::Rel),
    ("colon", ':', Class::Punct),
    // arrows
    ("to", '\u{2192}', Class::Rel),
    ("rightarrow", '\u{2192}', Class::Rel),
    ("leftarrow", '\u{2190}', Class::Rel),
    ("gets", '\u{2190}', Class::Rel),
    ("leftrightarrow", '\u{2194}', Class::Rel),
    ("Rightarrow", '\u{21d2}', Class::Rel),
    ("Leftarrow", '\u{21d0}', Class::Rel),
    ("Leftrightarrow", '\u{21d4}', Class::Rel),
    ("implies", '\u{27f9}', Class::Rel),
    ("iff", '\u{27fa}', Class::Rel),
    ("mapsto", '\u{21a6}', Class::Rel),
    ("longrightarrow", '\u{27f6}', Class::Rel),
    ("longleftarrow", '\u{27f5}', Class::Rel),
    ("uparrow", '\u{2191}', Class::Rel),
    ("downarrow", '\u{2193}', Class::Rel),
    ("Uparrow", '\u{21d1}', Class::Rel),
    ("Downarrow", '\u{21d3}', Class::Rel),
    ("nearrow", '\u{2197}', Class::Rel),
    ("searrow", '\u{2198}', Class::Rel),
    ("hookrightarrow", '\u{21aa}', Class::Rel),
    ("rightleftharpoons", '\u{21cc}', Class::Rel),
    // binary operators
    ("pm", '\u{b1}', Class::Bin),
    ("mp", '\u{2213}', Class::Bin),
    ("times", '\u{d7}', Class::Bin),
    ("div", '\u{f7}', Class::Bin),
    ("cdot", '\u{22c5}', Class::Bin),
    ("ast", '\u{2217}', Class::Bin),
    ("star", '\u{22c6}', Class::Bin),
    ("circ", '\u{2218}', Class::Bin),
    ("bullet", '\u{2219}', Class::Bin),
    ("cup", '\u{222a}', Class::Bin),
    ("cap", '\u{2229}', Class::Bin),
    ("setminus", '\u{2216}', Class::Bin),
    ("wedge", '\u{2227}', Class::Bin),
    ("land", '\u{2227}', Class::Bin),
    ("vee", '\u{2228}', Class::Bin),
    ("lor", '\u{2228}', Class::Bin),
    ("oplus", '\u{2295}', Class::Bin),
    ("ominus", '\u{2296}', Class::Bin),
    ("otimes", '\u{2297}', Class::Bin),
    ("oslash", '\u{2298}', Class::Bin),
    ("odot", '\u{2299}', Class::Bin),
    ("sqcup", '\u{2294}', Class::Bin),
    ("sqcap", '\u{2293}', Class::Bin),
    ("uplus", '\u{228e}', Class::Bin),
    // ordinary symbols
    ("infty", '\u{221e}', Class::Ord),
    ("partial", '\u{2202}', Class::Ord),
    ("nabla", '\u{2207}', Class::Ord),
    ("emptyset", '\u{2205}', Class::Ord),
    ("varnothing", '\u{2205}', Class::Ord),
    ("forall", '\u{2200}', Class::Ord),
    ("exists", '\u{2203}', Class::Ord),
    ("nexists", '\u{2204}', Class::Ord),
    ("neg", '\u{ac}', Class::Ord),
    ("lnot", '\u{ac}', Class::Ord),
    ("angle", '\u{2220}', Class::Ord),
    ("triangle", '\u{25b3}', Class::Ord),
    ("hbar", '\u{210f}', Class::Ord),
    ("ell", '\u{2113}', Class::Ord),
    ("Re", '\u{211c}', Class::Ord),
    ("Im", '\u{2111}', Class::Ord),
    ("aleph", '\u{2135}', Class::Ord),
    ("wp", '\u{2118}', Class::Ord),
    ("prime", '\u{2032}', Class::Ord),
    ("top", '\u{22a4}', Class::Ord),
    ("bot", '\u{22a5}', Class::Ord),
    ("ldots", '\u{2026}', Class::Ord),
    ("dots", '\u{2026}', Class::Ord),
    ("cdots", '\u{22ef}', Class::Ord),
    ("vdots", '\u{22ee}', Class::Ord),
    ("ddots", '\u{22f1}', Class::Ord),
    ("therefore", '\u{2234}', Class::Rel),
    ("because", '\u{2235}', Class::Rel),
    ("square", '\u{25a1}', Class::Ord),
    ("degree", '\u{b0}', Class::Ord),
    ("backslash", '\\', Class::Ord),
    ("|", '\u{2016}', Class::Ord),
    // #779 (EDIT-197): relations
    ("leqslant", '\u{2a7d}', Class::Rel),
    ("geqslant", '\u{2a7e}', Class::Rel),
    ("leqq", '\u{2266}', Class::Rel),
    ("geqq", '\u{2267}', Class::Rel),
    ("lneqq", '\u{2268}', Class::Rel),
    ("gneqq", '\u{2269}', Class::Rel),
    ("lesssim", '\u{2272}', Class::Rel),
    ("gtrsim", '\u{2273}', Class::Rel),
    ("lessgtr", '\u{2276}', Class::Rel),
    ("gtrless", '\u{2277}', Class::Rel),
    ("lll", '\u{22d8}', Class::Rel),
    ("ggg", '\u{22d9}', Class::Rel),
    ("less", '<', Class::Rel),
    ("gtr", '>', Class::Rel),
    ("nleq", '\u{2270}', Class::Rel),
    ("ngeq", '\u{2271}', Class::Rel),
    ("nless", '\u{226e}', Class::Rel),
    ("ngtr", '\u{226f}', Class::Rel),
    ("nsubseteq", '\u{2288}', Class::Rel),
    ("nsupseteq", '\u{2289}', Class::Rel),
    ("nmid", '\u{2224}', Class::Rel),
    ("nparallel", '\u{2226}', Class::Rel),
    ("nsim", '\u{2241}', Class::Rel),
    ("ncong", '\u{2247}', Class::Rel),
    ("nvdash", '\u{22ac}', Class::Rel),
    ("nvDash", '\u{22ad}', Class::Rel),
    ("nprec", '\u{2280}', Class::Rel),
    ("nsucc", '\u{2281}', Class::Rel),
    ("preceq", '\u{2aaf}', Class::Rel),
    ("succeq", '\u{2ab0}', Class::Rel),
    ("precsim", '\u{227e}', Class::Rel),
    ("succsim", '\u{227f}', Class::Rel),
    ("preccurlyeq", '\u{227c}', Class::Rel),
    ("succcurlyeq", '\u{227d}', Class::Rel),
    ("sqsubset", '\u{228f}', Class::Rel),
    ("sqsupset", '\u{2290}', Class::Rel),
    ("sqsubseteq", '\u{2291}', Class::Rel),
    ("sqsupseteq", '\u{2292}', Class::Rel),
    ("subsetneq", '\u{228a}', Class::Rel),
    ("supsetneq", '\u{228b}', Class::Rel),
    ("subseteqq", '\u{2ac5}', Class::Rel),
    ("supseteqq", '\u{2ac6}', Class::Rel),
    ("Subset", '\u{22d0}', Class::Rel),
    ("Supset", '\u{22d1}', Class::Rel),
    ("asymp", '\u{224d}', Class::Rel),
    ("doteq", '\u{2250}', Class::Rel),
    ("doteqdot", '\u{2251}', Class::Rel),
    ("fallingdotseq", '\u{2252}', Class::Rel),
    ("risingdotseq", '\u{2253}', Class::Rel),
    ("circeq", '\u{2257}', Class::Rel),
    ("triangleq", '\u{225c}', Class::Rel),
    ("approxeq", '\u{224a}', Class::Rel),
    ("backsim", '\u{223d}', Class::Rel),
    ("eqsim", '\u{2242}', Class::Rel),
    ("bumpeq", '\u{224f}', Class::Rel),
    ("Bumpeq", '\u{224e}', Class::Rel),
    ("thicksim", '\u{223c}', Class::Rel),
    ("thickapprox", '\u{2248}', Class::Rel),
    ("bowtie", '\u{22c8}', Class::Rel),
    ("Join", '\u{22c8}', Class::Rel),
    ("smile", '\u{2323}', Class::Rel),
    ("frown", '\u{2322}', Class::Rel),
    ("vDash", '\u{22a8}', Class::Rel),
    ("Vdash", '\u{22a9}', Class::Rel),
    ("dashv", '\u{22a3}', Class::Rel),
    ("between", '\u{226c}', Class::Rel),
    ("pitchfork", '\u{22d4}', Class::Rel),
    ("trianglelefteq", '\u{22b4}', Class::Rel),
    ("trianglerighteq", '\u{22b5}', Class::Rel),
    ("vartriangleleft", '\u{22b2}', Class::Rel),
    ("vartriangleright", '\u{22b3}', Class::Rel),
    ("lessdot", '\u{22d6}', Class::Rel),
    ("gtrdot", '\u{22d7}', Class::Rel),
    // arrows
    ("longleftrightarrow", '\u{27f7}', Class::Rel),
    ("Longrightarrow", '\u{27f9}', Class::Rel),
    ("Longleftarrow", '\u{27f8}', Class::Rel),
    ("Longleftrightarrow", '\u{27fa}', Class::Rel),
    ("longmapsto", '\u{27fc}', Class::Rel),
    ("updownarrow", '\u{2195}', Class::Rel),
    ("Updownarrow", '\u{21d5}', Class::Rel),
    ("nwarrow", '\u{2196}', Class::Rel),
    ("swarrow", '\u{2199}', Class::Rel),
    ("hookleftarrow", '\u{21a9}', Class::Rel),
    ("leftharpoonup", '\u{21bc}', Class::Rel),
    ("leftharpoondown", '\u{21bd}', Class::Rel),
    ("rightharpoonup", '\u{21c0}', Class::Rel),
    ("rightharpoondown", '\u{21c1}', Class::Rel),
    ("leftrightharpoons", '\u{21cb}', Class::Rel),
    ("upharpoonright", '\u{21be}', Class::Rel),
    ("upharpoonleft", '\u{21bf}', Class::Rel),
    ("downharpoonright", '\u{21c2}', Class::Rel),
    ("downharpoonleft", '\u{21c3}', Class::Rel),
    ("leftrightarrows", '\u{21c6}', Class::Rel),
    ("rightleftarrows", '\u{21c4}', Class::Rel),
    ("rightrightarrows", '\u{21c9}', Class::Rel),
    ("leftleftarrows", '\u{21c7}', Class::Rel),
    ("twoheadrightarrow", '\u{21a0}', Class::Rel),
    ("twoheadleftarrow", '\u{219e}', Class::Rel),
    ("rightarrowtail", '\u{21a3}', Class::Rel),
    ("leftarrowtail", '\u{21a2}', Class::Rel),
    ("looparrowright", '\u{21ac}', Class::Rel),
    ("looparrowleft", '\u{21ab}', Class::Rel),
    ("curvearrowright", '\u{21b7}', Class::Rel),
    ("curvearrowleft", '\u{21b6}', Class::Rel),
    ("circlearrowright", '\u{21bb}', Class::Rel),
    ("circlearrowleft", '\u{21ba}', Class::Rel),
    ("leadsto", '\u{21dd}', Class::Rel),
    ("rightsquigarrow", '\u{21dd}', Class::Rel),
    ("Rrightarrow", '\u{21db}', Class::Rel),
    ("Lleftarrow", '\u{21da}', Class::Rel),
    ("dashrightarrow", '\u{21e2}', Class::Rel),
    ("dashleftarrow", '\u{21e0}', Class::Rel),
    ("nrightarrow", '\u{219b}', Class::Rel),
    ("nleftarrow", '\u{219a}', Class::Rel),
    ("nleftrightarrow", '\u{21ae}', Class::Rel),
    ("nRightarrow", '\u{21cf}', Class::Rel),
    ("nLeftarrow", '\u{21cd}', Class::Rel),
    ("nLeftrightarrow", '\u{21ce}', Class::Rel),
    // binary operators
    ("diamond", '\u{22c4}', Class::Bin),
    ("bigtriangleup", '\u{25b3}', Class::Bin),
    ("bigtriangledown", '\u{25bd}', Class::Bin),
    ("triangleleft", '\u{25c1}', Class::Bin),
    ("triangleright", '\u{25b7}', Class::Bin),
    ("lhd", '\u{22b2}', Class::Bin),
    ("rhd", '\u{22b3}', Class::Bin),
    ("wr", '\u{2240}', Class::Bin),
    ("amalg", '\u{2a3f}', Class::Bin),
    ("dagger", '\u{2020}', Class::Bin),
    ("ddagger", '\u{2021}', Class::Bin),
    ("circledast", '\u{229b}', Class::Bin),
    ("circledcirc", '\u{229a}', Class::Bin),
    ("circleddash", '\u{229d}', Class::Bin),
    ("boxplus", '\u{229e}', Class::Bin),
    ("boxminus", '\u{229f}', Class::Bin),
    ("boxtimes", '\u{22a0}', Class::Bin),
    ("boxdot", '\u{22a1}', Class::Bin),
    ("dotplus", '\u{2214}', Class::Bin),
    ("divideontimes", '\u{22c7}', Class::Bin),
    ("ltimes", '\u{22c9}', Class::Bin),
    ("rtimes", '\u{22ca}', Class::Bin),
    ("leftthreetimes", '\u{22cb}', Class::Bin),
    ("rightthreetimes", '\u{22cc}', Class::Bin),
    ("curlywedge", '\u{22cf}', Class::Bin),
    ("curlyvee", '\u{22ce}', Class::Bin),
    ("veebar", '\u{22bb}', Class::Bin),
    ("barwedge", '\u{22bc}', Class::Bin),
    ("Cap", '\u{22d2}', Class::Bin),
    ("Cup", '\u{22d3}', Class::Bin),
    ("cdotp", '\u{22c5}', Class::Bin),
    // ordinary symbols
    ("checkmark", '\u{2713}', Class::Ord),
    ("imath", '\u{1d6a4}', Class::Ord),
    ("jmath", '\u{1d6a5}', Class::Ord),
    ("hslash", '\u{210f}', Class::Ord),
    ("sharp", '\u{266f}', Class::Ord),
    ("flat", '\u{266d}', Class::Ord),
    ("natural", '\u{266e}', Class::Ord),
    ("clubsuit", '\u{2663}', Class::Ord),
    ("diamondsuit", '\u{2662}', Class::Ord),
    ("heartsuit", '\u{2661}', Class::Ord),
    ("spadesuit", '\u{2660}', Class::Ord),
    ("mho", '\u{2127}', Class::Ord),
    ("Box", '\u{25a1}', Class::Ord),
    ("lozenge", '\u{25ca}', Class::Ord),
    ("blacksquare", '\u{25a0}', Class::Ord),
    ("blacktriangle", '\u{25b2}', Class::Ord),
    ("blacktriangledown", '\u{25bc}', Class::Ord),
    ("blacktriangleleft", '\u{25c0}', Class::Ord),
    ("blacktriangleright", '\u{25b6}', Class::Ord),
    ("vartriangle", '\u{25b3}', Class::Ord),
    ("triangledown", '\u{25bd}', Class::Ord),
    ("complement", '\u{2201}', Class::Ord),
    ("eth", '\u{f0}', Class::Ord),
    ("beth", '\u{2136}', Class::Ord),
    ("gimel", '\u{2137}', Class::Ord),
    ("daleth", '\u{2138}', Class::Ord),
    ("measuredangle", '\u{2221}', Class::Ord),
    ("sphericalangle", '\u{2222}', Class::Ord),
    ("surd", '\u{221a}', Class::Ord),
    ("S", '\u{a7}', Class::Ord),
    ("P", '\u{b6}', Class::Ord),
    ("copyright", '\u{a9}', Class::Ord),
    ("dotsb", '\u{22ef}', Class::Ord),
    ("dotsc", '\u{2026}', Class::Ord),
    ("dotsm", '\u{22ef}', Class::Ord),
    ("dotsi", '\u{22ef}', Class::Ord),
    ("dotso", '\u{2026}', Class::Ord),
    ("ldotp", '.', Class::Punct),
    ("lbrack", '[', Class::Open),
    ("rbrack", ']', Class::Close),
    ("lVert", '\u{2016}', Class::Open),
    ("rVert", '\u{2016}', Class::Close),
    // delimiters and escaped characters
    ("{", '{', Class::Open),
    ("}", '}', Class::Close),
    ("lbrace", '{', Class::Open),
    ("rbrace", '}', Class::Close),
    ("langle", '\u{27e8}', Class::Open),
    ("rangle", '\u{27e9}', Class::Close),
    ("lfloor", '\u{230a}', Class::Open),
    ("rfloor", '\u{230b}', Class::Close),
    ("lceil", '\u{2308}', Class::Open),
    ("rceil", '\u{2309}', Class::Close),
    ("lvert", '|', Class::Open),
    ("rvert", '|', Class::Close),
    ("vert", '|', Class::Ord),
    ("Vert", '\u{2016}', Class::Ord),
    ("%", '%', Class::Ord),
    ("$", '$', Class::Ord),
    ("&", '&', Class::Ord),
    ("#", '#', Class::Ord),
    ("_", '_', Class::Ord),
];

/// A symbol command: the character and its class.
fn symbol(name: &str) -> Option<(char, Class)> {
    if let Some((_, c)) = GREEK.iter().chain(CAPITALS.iter()).find(|(n, _)| *n == name) {
        return Some((*c, Class::Ord));
    }
    SYMBOLS.iter().find(|(n, ..)| *n == name).map(|(_, c, k)| (*c, *k))
}
