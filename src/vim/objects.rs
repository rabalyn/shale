//! Text objects of vim-lite (EDIT-302): `iw aw iW aW`, the quotes `i" a" i' a' i` a``, the brackets `i( a( ib ab i[ a[ i{ a{ iB aB i< a<`.
//! Each gives the char range (start, end exclusive) the operator or the visual mode takes, or `None` when there is no such object
//! (nothing then changes).

use super::motions::{class, line_end, line_start};

pub(super) fn object(c: &[char], pos: usize, inner: bool, ch: char) -> Option<(usize, usize)> {
    match ch {
        'w' | 'W' => word(c, pos, inner, ch == 'W'),
        '"' | '\'' | '`' => quote(c, pos, inner, ch),
        '(' | ')' | 'b' => pair(c, pos, inner, '(', ')'),
        '[' | ']' => pair(c, pos, inner, '[', ']'),
        '{' | '}' | 'B' => pair(c, pos, inner, '{', '}'),
        '<' | '>' => pair(c, pos, inner, '<', '>'),
        _ => None,
    }
}

/// A blank that is no line break.
fn blank(ch: char) -> bool {
    ch != '\n' && ch.is_whitespace()
}

/// The run of equal kind (blanks, word characters, symbols) around `pos`, within its line.
fn run(c: &[char], pos: usize, big: bool) -> (usize, usize) {
    let same = |x: char, k: u8| if k == 0 { blank(x) } else { class(x, big) == k };
    let k = if blank(c[pos]) { 0 } else { class(c[pos], big) };
    let (mut a, mut b) = (pos, pos + 1);
    while a > 0 && same(c[a - 1], k) {
        a -= 1;
    }
    while b < c.len() && same(c[b], k) {
        b += 1;
    }
    (a, b)
}

/// The blanks after `b` (of the same line), or when there are none the blanks before `a`.
fn with_blanks(c: &[char], a: usize, b: usize) -> (usize, usize) {
    let mut e = b;
    while e < c.len() && blank(c[e]) {
        e += 1;
    }
    if e > b {
        return (a, e);
    }
    let mut s = a;
    while s > line_start(c, a) && blank(c[s - 1]) {
        s -= 1;
    }
    (s, b)
}

fn word(c: &[char], pos: usize, inner: bool, big: bool) -> Option<(usize, usize)> {
    if pos >= c.len() || c[pos] == '\n' {
        return None;
    }
    let (a, b) = run(c, pos, big);
    if inner {
        return Some((a, b));
    }
    if blank(c[pos]) {
        // the blanks and the word after them
        return Some(match c.get(b).filter(|&&x| x != '\n') {
            Some(_) => (a, run(c, b, big).1),
            None => (a, b),
        });
    }
    Some(with_blanks(c, a, b))
}

/// The quotes of the cursor's line, in pairs from the line start (an escaped quote, `\"`, is none). The pair the cursor is in (on a
/// quote too), else the first one after the cursor.
fn quote(c: &[char], pos: usize, inner: bool, q: char) -> Option<(usize, usize)> {
    let (s, e) = (line_start(c, pos), line_end(c, pos));
    let marks: Vec<usize> = (s..e).filter(|&i| c[i] == q && (i == s || c[i - 1] != '\\')).collect();
    let pairs: Vec<(usize, usize)> = marks.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect();
    let (a, b) = pairs.iter().copied().find(|&(a, b)| a <= pos && pos <= b).or_else(|| pairs.iter().copied().find(|&(a, _)| a > pos))?;
    Some(if inner { (a + 1, b) } else { with_blanks(c, a, b + 1) })
}

/// The `open` ... `close` around `pos` (on one of them too), nested ones counted, across lines.
fn pair(c: &[char], pos: usize, inner: bool, open: char, close: char) -> Option<(usize, usize)> {
    if pos >= c.len() {
        return None;
    }
    let start = if c[pos] == open { pos } else { back_to_open(c, pos, open, close)? };
    let end = forward_to_close(c, start, open, close)?;
    if !inner {
        return Some((start, end + 1));
    }
    let mut a = start + 1;
    let mut b = end;
    // `{` last on its line and `}` first on its: the inside is the lines between them, whole
    if c.get(a) == Some(&'\n') {
        a += 1;
        let ls = line_start(c, end);
        if ls >= a && c[ls..end].iter().all(|&x| blank(x)) {
            b = ls;
        }
    }
    Some((a, b.max(a)))
}

/// The `open` before `pos` that has no `close` between it and `pos` (a `close` at `pos` itself is the one to match).
fn back_to_open(c: &[char], pos: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = pos;
    while i > 0 {
        i -= 1;
        if c[i] == close {
            depth += 1;
        } else if c[i] == open {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// The `close` that matches the `open` at `start`.
fn forward_to_close(c: &[char], start: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &x) in c.iter().enumerate().skip(start + 1) {
        if x == open {
            depth += 1;
        } else if x == close {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}
