//! The merge of two versions of a note that has a check line (OWN-025, #1396): the sync merges the notes of two devices; when both devices changed **different parts** of
//! a note the two lines differ and a text merge by lines conflicts only at the last line. This merges the text without the line, the lines entry by entry, and writes one
//! line again, so that no conflict copy is made for it. Pure: text in, text out. What is not settled here (a foreign, damaged or missing line, text changed in the same
//! place on both sides) is `None`, and the caller does what it did before (the conflict copy).

use super::canon::{unix, uses_crlf, with_ends};
use super::line::{self, attach, merge_entries, State};

/// More lines than this (in one of the three) are not merged here.
const MAX_LINES: usize = 3000;

/// The regions where `side` differs from `base`: `(start, end, lines)`, the lines `base[start..end]` are replaced by `lines`.
fn regions(base: &[&str], side: &[&str]) -> Option<Vec<(usize, usize, Vec<String>)>> {
    let (n, m) = (base.len(), side.len());
    if n > MAX_LINES || m > MAX_LINES {
        return None;
    }
    // lcs[i][j]: the length of the longest common run of base[i..] and side[j..]
    let w = m + 1;
    let mut lcs = vec![0u16; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i * w + j] = if base[i] == side[j] { lcs[(i + 1) * w + j + 1] + 1 } else { lcs[(i + 1) * w + j].max(lcs[i * w + j + 1]) };
        }
    }
    let mut out = vec![];
    let (mut i, mut j) = (0, 0);
    let mut cur: Option<(usize, Vec<String>)> = None;
    while i < n || j < m {
        if i < n && j < m && base[i] == side[j] {
            if let Some((s, ins)) = cur.take() {
                out.push((s, i, ins));
            }
            i += 1;
            j += 1;
            continue;
        }
        let c = cur.get_or_insert((i, vec![]));
        if j >= m || (i < n && lcs[(i + 1) * w + j] >= lcs[i * w + j + 1]) {
            i += 1;
        } else {
            c.1.push(side[j].to_string());
            j += 1;
        }
    }
    if let Some((s, ins)) = cur.take() {
        out.push((s, i, ins));
    }
    Some(out)
}

fn refs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// The lines of `ours` and `theirs` merged over `base`; None when both changed the same place differently.
pub(crate) fn merge3(base: &[&str], ours: &[&str], theirs: &[&str]) -> Option<Vec<String>> {
    merge3_with(base, ours, theirs, &mut |_, _, _, _| None)
}

/// A region where both sides changed `base` differently, as [`merge3_with`] hands it to `settle`: where it starts in `ours`, its lines of ours, where it
/// starts in `theirs`, its lines of theirs. The answer is the lines to put there, or None when it is not settled.
pub(crate) type Settle<'a> = dyn FnMut(usize, &[&str], usize, &[&str]) -> Option<Vec<String>> + 'a;

/// One region of a side: `base[start..end]` is replaced by the lines.
type Region = (usize, usize, Vec<String>);

/// `base[from..to]` with the regions `of` (all inside it) applied: the text of one side there.
fn side_text<'a>(base: &[&'a str], of: &'a [Region], from: usize, to: usize) -> Vec<&'a str> {
    let (mut out, mut pos) = (vec![], from);
    for r in of {
        out.extend_from_slice(&base[pos..r.0]);
        out.extend(r.2.iter().map(String::as_str));
        pos = r.1;
    }
    out.extend_from_slice(&base[pos..to]);
    out
}

/// Where line `at` of `base` starts in a side whose regions before `at` are `before`.
fn side_start(before: &[Region], at: usize) -> usize {
    before.iter().fold(at, |n, r| n + r.2.len() - (r.1 - r.0))
}

/// [`merge3`] that asks `settle` about a region that both sides changed differently (SYNC-129).
pub(crate) fn merge3_with(base: &[&str], ours: &[&str], theirs: &[&str], settle: &mut Settle) -> Option<Vec<String>> {
    let (ro, rt) = (regions(base, ours)?, regions(base, theirs)?);
    let mut out: Vec<String> = vec![];
    let mut pos = 0;
    let (mut a, mut b) = (0, 0);
    let apply = |r: &Region, out: &mut Vec<String>, pos: &mut usize| {
        out.extend(base[*pos..r.0].iter().map(|l| (*l).to_string()));
        out.extend(r.2.iter().cloned());
        *pos = r.1;
    };
    let touch = |r: &Region, from: usize, to: usize| r.0 <= to && from <= r.1;
    loop {
        match (ro.get(a), rt.get(b)) {
            (None, None) => break,
            (Some(r), None) => {
                apply(r, &mut out, &mut pos);
                a += 1;
            }
            (None, Some(s)) => {
                apply(s, &mut out, &mut pos);
                b += 1;
            }
            (Some(r), Some(s)) => {
                if touch(r, s.0, s.1) {
                    if r == s {
                        apply(r, &mut out, &mut pos);
                        a += 1;
                        b += 1;
                        continue;
                    }
                    // the whole run of regions of both sides that touch one another
                    let (from, mut to) = (r.0.min(s.0), r.1.max(s.1));
                    let (first_a, first_b) = (a, b);
                    let (mut a2, mut b2) = (a + 1, b + 1);
                    loop {
                        if let Some(n) = ro.get(a2).filter(|n| touch(n, from, to)) {
                            to = to.max(n.1);
                            a2 += 1;
                        } else if let Some(n) = rt.get(b2).filter(|n| touch(n, from, to)) {
                            to = to.max(n.1);
                            b2 += 1;
                        } else {
                            break;
                        }
                    }
                    let (mine, other) = (side_text(base, &ro[first_a..a2], from, to), side_text(base, &rt[first_b..b2], from, to));
                    let lines = settle(side_start(&ro[..first_a], from), &mine, side_start(&rt[..first_b], from), &other)?;
                    out.extend(base[pos..from].iter().map(|l| (*l).to_string()));
                    out.extend(lines);
                    pos = to;
                    a = a2;
                    b = b2;
                } else if r.0 < s.0 {
                    apply(r, &mut out, &mut pos);
                    a += 1;
                } else {
                    apply(s, &mut out, &mut pos);
                    b += 1;
                }
            }
        }
    }
    out.extend(base[pos..].iter().map(|l| (*l).to_string()));
    Some(out)
}

/// The merged note, or None when it is not settled here: a line that is foreign, damaged or missing on one side, a base line that is damaged or foreign, or text that both
/// sides changed in the same place. `base` is the common ancestor (None when the two sides have none: both added the note). The entries are settled one by one (OWN-025): a
/// value changed on one side is that value, changed on both sides to different values it is left out (the part is of unknown state, OWN-017), the same on both is kept; a
/// value of a part that one side deleted is left out (OWN-016). The line ends are those of `ours`.
pub fn note(base: Option<&str>, ours: &str, theirs: &str) -> Option<String> {
    let crlf = uses_crlf(ours);
    let (o, t) = (unix(ours), unix(theirs));
    let b = base.map(unix);
    let never = |_: &str| false;
    let (to, tt) = (line::take(&o, &never), line::take(&t, &never));
    let tb = b.as_ref().map(|b| line::take(b, &never));
    let (State::Entries(eo), State::Entries(et)) = (&to.state, &tt.state) else { return None };
    let eb = match tb.as_ref().map(|x| &x.state) {
        None | Some(State::Missing) => vec![],
        Some(State::Entries(e)) => e.clone(),
        Some(_) => return None,
    };
    let base_text = tb.as_ref().map(|x| x.text.clone()).unwrap_or_default();
    let lines = |s: &str| -> Vec<String> { s.split('\n').map(str::to_string).collect() };
    let (lb, lo, lt) = (lines(&base_text), lines(&to.text), lines(&tt.text));
    let text = merge3(&refs(&lb), &refs(&lo), &refs(&lt))?.join("\n");
    let entries = merge_entries(&eb, eo, et);
    let merged = if entries.is_empty() { text } else { attach(&text, &entries) };
    Some(with_ends(&merged, crlf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::canon::value;
    use crate::own::line::Entry;

    fn part(i: usize, text: &str) -> String {
        format!("p{i} {text}")
    }

    fn doc(texts: &[&str]) -> String {
        let parts: Vec<String> = texts.iter().enumerate().map(|(i, t)| part(i, t)).collect();
        let entries: Vec<Entry> = parts.iter().enumerate().map(|(i, p)| Entry::new(format!("p{i}"), value(p))).collect();
        attach(&format!("{}\n", parts.join("\n\n")), &entries)
    }

    fn entries(text: &str) -> Vec<(String, String)> {
        match line::take(&unix(text), &|_| false).state {
            State::Entries(e) => e.into_iter().map(|e| (e.id, e.value)).collect(),
            State::Missing => vec![],
            other => panic!("{other:?}"),
        }
    }

    // spec: OWN-025
    #[test]
    fn own_025_two_devices_that_updated_different_parts_make_one_note_with_one_line() {
        let base = doc(&["a", "b", "c", "d"]);
        // one device: the add-on updated part 0 (text and value), the other: the person edited part 3 (text only)
        let ours = base.replace("p0 a", "p0 a2").replace(&format!("p0={}", value("p0 a")), &format!("p0={}", value("p0 a2")));
        let theirs = base.replace("p3 d", "p3 d, mine");
        let m = note(Some(&base), &ours, &theirs).unwrap();
        assert!(m.contains("p0 a2\n") && m.contains("p3 d, mine\n") && m.matches("shale: check").count() == 1, "{m}");
        let e = entries(&m);
        assert_eq!(e.iter().find(|x| x.0 == "p0").unwrap().1, value("p0 a2"), "the value of the updated part");
        assert_eq!(e.iter().find(|x| x.0 == "p3").unwrap().1, value("p3 d"), "the edited part keeps what Shale wrote, so it stays an edit");
        // the other way round gives the same note
        assert_eq!(note(Some(&base), &theirs, &ours).unwrap().lines().filter(|l| !l.starts_with("<!--")).collect::<Vec<_>>(), m.lines().filter(|l| !l.starts_with("<!--")).collect::<Vec<_>>());
    }

    // spec: OWN-025
    #[test]
    fn own_025_the_same_part_changed_on_both_sides_the_deletion_the_damaged_and_the_foreign_line_are_not_merged_blindly() {
        let base = doc(&["a", "b", "c"]);
        let (x, y) = (base.replace("p0 a", "p0 x"), base.replace("p0 a", "p0 y"));
        assert_eq!(note(Some(&base), &x, &y), None, "the same place, different text");
        assert_eq!(note(Some(&base), &x, &x).map(|m| m.contains("p0 x")), Some(true), "the same change on both");
        // different line versions: a line that is missing, damaged or foreign on one side
        let plain = line::take(&base, &|_| false).text;
        assert_eq!(note(Some(&base), &x, &plain), None);
        assert_eq!(note(Some(&base), &x, &base.replace("check 1", "check 2")), None);
        assert_eq!(note(Some(&base), &x, &format!("{plain}<!-- shale: check 1 sha256-64 p0=zz")), None);
        // a part deleted on one side: its value is gone from the line
        let gone = base.replace("p1 b\n", "").replace(&format!(" p1={}", value("p1 b")), "");
        let m = note(Some(&base), &x, &gone).unwrap();
        assert!(!m.contains("p1 b") && entries(&m).iter().all(|e| e.0 != "p1") && m.contains("p0 x"), "{m}");
        // both sides changed a value to different values: the value is left out
        let (vx, vy) = (x.replace(&format!("p0={}", value("p0 a")), &format!("p0={}", value("p0 x"))), y.replace(&format!("p0={}", value("p0 a")), &format!("p0={}", value("p0 y"))));
        assert_eq!(note(Some(&base), &vx, &vy), None, "the text conflicts first");
        // no ancestor: both added the note; equal lines merge, the text must be equal
        assert_eq!(note(None, &base, &base).map(|m| m == base), Some(true));
    }

    // spec: OWN-025
    #[test]
    fn own_025_line_ends_are_those_of_our_side_and_a_big_note_is_not_merged() {
        let base = doc(&["a", "b", "c"]);
        let ours = base.replace("p0 a", "p0 A").replace('\n', "\r\n");
        let theirs = base.replace("p2 c", "p2 C");
        let m = note(Some(&base), &ours, &theirs).unwrap();
        assert!(!m.replace("\r\n", "").contains(['\n', '\r']) && m.contains("p0 A") && m.contains("p2 C"), "{m:?}");
        let big: Vec<String> = (0..MAX_LINES + 1).map(|i| format!("l{i}")).collect();
        let big = format!("{}\n", big.join("\n"));
        assert_eq!(note(Some(&big), &big, &big), None);
    }

    // spec: OWN-025, OWN-024
    #[test]
    fn own_025_random_two_devices_never_lose_a_change_and_never_claim_an_edit_was_written_by_shale() {
        let seeds: u64 = std::env::var("OWN_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
        let mut merged = 0;
        for seed in 1..=seeds {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut rnd = move |n: u64| {
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1)
            };
            let n = 3 + rnd(4) as usize;
            let texts: Vec<String> = (0..n).map(|i| format!("t{i}")).collect();
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            let base = doc(&refs);
            // each side: for every part nothing, an update by the add-on (text and value), an edit of the person (text only) or a deletion
            let side = |rnd: &mut dyn FnMut(u64) -> u64, tag: &str| {
                let mut out = base.clone();
                let mut did: Vec<(usize, u64)> = vec![];
                for (i, text) in texts.iter().enumerate().take(n) {
                    let k = rnd(5);
                    let old = part(i, text);
                    match k {
                        1 => {
                            let new = part(i, &format!("{text} {tag} update"));
                            out = out.replace(&format!("{old}\n"), &format!("{new}\n")).replace(&format!("p{i}={}", value(&old)), &format!("p{i}={}", value(&new)));
                        }
                        2 => out = out.replace(&format!("{old}\n"), &format!("{old} {tag} mine\n")),
                        3 => out = out.replace(&format!("{old}\n"), "").replace(&format!(" p{i}={}", value(&old)), ""),
                        _ => {}
                    }
                    did.push((i, k));
                }
                (out, did)
            };
            let (ours, d1) = side(&mut rnd, "A");
            let (theirs, d2) = side(&mut rnd, "B");
            let Some(m) = note(Some(&base), &ours, &theirs) else { continue };
            merged += 1;
            let e = entries(&m);
            for i in 0..n {
                let old = part(i, &texts[i]);
                let (k1, k2) = (d1[i].1, d2[i].1);
                let kinds = [k1, k2];
                // an edit of the person is never lost, unless the part was deleted on a side
                for (kind, tag) in [(k1, "A"), (k2, "B")] {
                    if kind == 2 && !kinds.contains(&3) {
                        assert!(m.contains(&format!("{old} {tag} mine")), "seed {seed}: lost an edit of part {i}\n{m}");
                    }
                }
                // a deleted part is gone with its value
                if kinds.contains(&3) && !kinds.iter().any(|k| *k == 1 || *k == 2) {
                    assert!(!m.contains(&format!("p{i} ")) && e.iter().all(|x| x.0 != format!("p{i}")), "seed {seed}: part {i} stays\n{m}");
                }
                // a value in the line is what Shale wrote: a part with an edit has never the value of its edited text
                if let Some(v) = e.iter().find(|x| x.0 == format!("p{i}")) {
                    let shown = m.lines().find(|l| l.starts_with(&format!("p{i} ")));
                    if kinds.contains(&2) {
                        assert!(shown.is_none_or(|s| value(s) != v.1), "seed {seed}: the edit of part {i} counts as written by Shale\n{m}");
                    }
                }
            }
            assert_eq!(m.matches("shale: check").count(), if e.is_empty() { 0 } else { 1 }, "seed {seed}\n{m}");
        }
        assert!(merged * 10 >= seeds, "the test merges: {merged} of {seeds}");
    }
}
