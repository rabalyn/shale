//! The random test of lane 1 (OWN-024): a small note model built only from the functions of `own`, random steps of the person and of an add-on, and
//! the invariant that no word the person wrote is lost. Lanes 2 to 6 repeat it on the real writers.

use super::blocks::{self, Rules};
use super::canon::{valid_id, value};
use super::line::{self, Entry, State};
use super::parts::{decide, heading_is_odd, needs_copy, on_delete, settle, Current, Decision, Settle};
use super::rebase::rebase;

const TOMB: &str = "*Message deleted*";

fn is_start(l: &str) -> bool {
    l.starts_with("## ") || l == "# Tail"
}

fn rules() -> Rules<'static> {
    Rules { is_structure: &|l| l.starts_with("#### "), cut_id: &|l| l.to_string() }
}

/// xorshift64*, as `app::data_fuzz_tests`.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

#[derive(Clone, Debug)]
struct P {
    id: String,
    heading: String,
    body: String,
    blocks: Vec<String>,
}

#[derive(Clone, Debug)]
struct Note {
    parts: Vec<P>,
    tail: String,
}

fn render_body(n: &Note) -> String {
    let mut s = String::from("# Note\n\n");
    for p in &n.parts {
        s.push_str(&format!("{}\n{}\n", p.heading, p.body));
        for b in &p.blocks {
            s.push_str(&format!("\n{}\n", blocks::make(b)));
        }
        s.push('\n');
    }
    s.push_str(&format!("# Tail\n{}\n", n.tail));
    s
}

fn parse_body(text: &str) -> Note {
    let lines: Vec<&str> = text.split('\n').collect();
    let sp = blocks::spans(&lines, &is_start);
    let in_span = |i: usize| sp.iter().any(|s| s.0 <= i && i <= s.1);
    let tail_at = lines.iter().position(|l| *l == "# Tail").unwrap_or(lines.len());
    let mut parts = vec![];
    let mut i = lines.iter().position(|l| l.starts_with("## ")).unwrap_or(tail_at).min(tail_at);
    while i < tail_at {
        let mut j = i + 1;
        while j < tail_at && !lines[j].starts_with("## ") {
            j += 1;
        }
        let body: Vec<&str> = (i + 1..j).filter(|k| !in_span(*k)).map(|k| lines[k]).collect();
        let blocks = sp.iter().filter(|s| s.0 > i && s.0 < j).map(|s| lines[s.0 + 1..s.1].join("\n")).collect();
        let id = lines[i][3..].split(' ').next().unwrap_or("").to_string();
        parts.push(P { id, heading: lines[i].to_string(), body: super::canon::trim_blank_edges(&body.join("\n")), blocks });
        i = j;
    }
    let tail = lines.get(tail_at + 1..).map(|t| super::canon::trim_blank_edges(&t.join("\n"))).unwrap_or_default();
    Note { parts, tail }
}

struct Out {
    text: String,
    copied: bool,
}

fn finish(note: &Note, parts: Vec<Settle>, copied: bool) -> String {
    let entries = settle(&parts, copied);
    let body = render_body(note);
    if entries.is_empty() {
        body
    } else {
        line::attach(&body, &entries)
    }
}

/// An add-on names these parts with these texts.
fn update(text: &str, props: &[(String, String)], reorder: bool) -> Option<Out> {
    let t = line::take(text, &is_start);
    if t.state == State::Foreign {
        return None;
    }
    let state = t.state.clone();
    let mut note = parse_body(&t.text);
    let rules = rules();
    let mut decisions: Vec<(String, Decision)> = vec![];
    let mut fresh: Vec<P> = vec![];
    for (id, n) in props {
        match note.parts.iter().find(|p| &p.id == id) {
            Some(p) => {
                let cur = Current { body: &p.body, shown: None, heading: Some(&p.heading), odd_heading: heading_is_odd(&p.heading, &format!("## {id}")) };
                decisions.push((id.clone(), decide(state.entry(id), &cur, n, &p.blocks, &rules)));
            }
            None => fresh.push(P { id: id.clone(), heading: format!("## {id}"), body: n.clone(), blocks: vec![] }),
        }
    }
    let copied = needs_copy(&decisions.iter().map(|d| d.1.clone()).collect::<Vec<_>>());
    for (id, d) in &decisions {
        let n = &props.iter().find(|p| &p.0 == id).expect("named").1;
        let p = note.parts.iter_mut().find(|p| &p.id == id).expect("a part");
        match d {
            Decision::Keep | Decision::Adopt { .. } => {}
            Decision::Replace { block, .. } => {
                p.heading = format!("## {id}");
                p.body = n.clone();
                p.blocks.extend(block.clone());
            }
            Decision::ReplaceAfterCopy { .. } => {
                p.heading = format!("## {id}");
                p.body = n.clone();
            }
        }
    }
    let fresh_ids: Vec<String> = fresh.iter().map(|p| p.id.clone()).collect();
    note.parts.extend(fresh);
    if reorder {
        note.parts.reverse();
    }
    let parts = note
        .parts
        .iter()
        .map(|p| {
            let known = match decisions.iter().find(|d| d.0 == p.id) {
                Some((_, d)) => d.entry(&p.id, state.entry(&p.id)),
                None if fresh_ids.contains(&p.id) => Some(Entry::new(p.id.clone(), value(&p.body))),
                None => state.entry(&p.id).cloned(),
            };
            Settle { id: p.id.clone(), known, of_text: value(&p.body) }
        })
        .collect();
    Some(Out { text: finish(&note, parts, copied), copied })
}

/// A message is deleted at the source.
fn delete(text: &str, at: usize) -> Option<Out> {
    let t = line::take(text, &is_start);
    if t.state == State::Foreign {
        return None;
    }
    let mut note = parse_body(&t.text);
    if note.parts.is_empty() {
        return None;
    }
    let at = at % note.parts.len();
    let (id, d) = {
        let p = &note.parts[at];
        let cur = Current { body: &p.body, shown: None, heading: Some(&p.heading), odd_heading: heading_is_odd(&p.heading, &format!("## {}", p.id)) };
        (p.id.clone(), on_delete(t.state.get(&p.id), &cur, TOMB, &p.blocks, &rules()))
    };
    let p = &mut note.parts[at];
    p.heading = format!("## {id}");
    p.body = TOMB.to_string();
    p.blocks.extend(d.block);
    let parts = note.parts.iter().map(|p| Settle { id: p.id.clone(), known: if p.id == id { None } else { t.state.entry(&p.id).cloned() }, of_text: value(&p.body) }).collect();
    Some(Out { text: finish(&note, parts, false), copied: false })
}

struct World {
    text: String,
    copies: Vec<String>,
    issued: Vec<String>,
    next: u32,
    log: Vec<String>,
    /// What the source sent in the last update.
    last: Option<Vec<(String, String)>>,
}

impl World {
    fn new() -> World {
        let note = Note { parts: (1..=3).map(|i| P { id: format!("s{i}"), heading: format!("## s{i}"), body: format!("text {i}\n\nmore {i}"), blocks: vec![] }).collect(), tail: "my notes".into() };
        let entries: Vec<Entry> = note.parts.iter().map(|p| Entry::new(p.id.clone(), value(&p.body))).collect();
        World { text: line::attach(&render_body(&note), &entries), copies: vec![], issued: vec![], next: 1, log: vec![], last: None }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Note)) {
        let t = line::take(&self.text, &is_start);
        if t.state == State::Foreign {
            return;
        }
        let mut note = parse_body(&t.text);
        f(&mut note);
        let body = render_body(&note);
        // the person saves the note: the line is not touched
        self.text = match t.state {
            State::Entries(e) => line::attach(&body, &e),
            _ => body,
        };
    }

    fn host_rewrites(&mut self) {
        let t = line::take(&self.text, &is_start);
        let State::Entries(entries) = &t.state else { return };
        let mut note = parse_body(&t.text);
        let parts = |n: &Note| -> Vec<(String, String)> { n.parts.iter().map(|p| (p.id.clone(), p.body.clone())).collect() };
        let before = parts(&note);
        note.parts.iter_mut().for_each(|p| p.body = p.body.replace("source text", "source txt"));
        let rebased = rebase(entries, &before, &parts(&note));
        let body = render_body(&note);
        self.text = if rebased.is_empty() { body } else { line::attach(&body, &rebased) };
    }

    fn source_again(&mut self) {
        let Some(props) = self.last.clone() else { return };
        let t = line::take(&self.text, &is_start);
        let State::Entries(entries) = &t.state else { return };
        let note = parse_body(&t.text);
        let known = props.iter().all(|(id, n)| {
            let hn = value(n);
            note.parts.iter().any(|p| &p.id == id) && entries.iter().any(|e| &e.id == id && (e.value == hn || e.source.as_deref() == Some(hn.as_str())))
        });
        if known {
            let o = update(&self.text, &props, false).expect("a note that reads");
            assert_eq!(line::take(&o.text, &is_start).text, render_body(&note), "the same text again changes nothing of the note: {:?}", self.log);
            assert!(!o.copied);
            self.text = o.text;
        }
    }

    fn step(&mut self, rng: &mut Rng) {
        let op = rng.below(15);
        // only a step in which the person writes a word issues a token
        let tok = format!("P{}x", self.next);
        self.next += 1;
        let pick = rng.below(4);
        self.log.push(format!("op {op} part {pick} {tok}"));
        match op {
            // text added below a part, sometimes with a line that looks like a heading
            0 => {
                let extra = if rng.below(3) == 0 { format!("#### 09:12 · Ben {tok}") } else { format!("added {tok}") };
                self.edit(|n| {
                    let len = n.parts.len();
                    if let Some(p) = n.parts.get_mut(pick % len.max(1)) {
                        p.body = format!("{}\n\n{extra}", p.body);
                    }
                })
            }
            // a change inside a line of a part
            1 => self.edit(|n| {
                let len = n.parts.len();
                if let Some(p) = n.parts.get_mut(pick % len.max(1)) {
                    p.body = p.body.replacen("text", &format!("text-{tok}"), 1);
                    if !p.body.contains(&tok) {
                        p.body.push_str(&format!(" {tok}"));
                    }
                }
            }),
            2 => self.edit(|n| {
                let len = n.parts.len();
                if let Some(p) = n.parts.get_mut(pick % len.max(1)) {
                    p.heading = format!("{} {tok}", p.heading);
                }
            }),
            // typing at the end of the note, below the hidden line
            3 => {
                let before = line::take(&self.text, &is_start).state;
                self.text.push_str(&format!("below {tok}\n"));
                let after = line::take(&self.text, &is_start).state;
                if matches!(before, State::Entries(_)) {
                    assert_eq!(before, after, "typing below the line makes no doubt about the state: {:?}", self.text);
                }
            }
            4 => self.edit(|n| {
                let len = n.parts.len();
                if let Some(p) = n.parts.get_mut(pick % len.max(1)) {
                    p.blocks.push(format!("my own block {tok}"));
                }
            }),
            // the person deletes a line: a marker, the check line, a word of their own
            5 => {
                let lines: Vec<String> = self.text.split('\n').map(String::from).collect();
                let at = rng.below(lines.len());
                if lines[at] != "# Tail" && !lines[at].starts_with("## ") {
                    for t in self.issued.clone() {
                        if lines[at].contains(&t) {
                            self.issued.retain(|i| *i != t);
                        }
                    }
                    self.text = lines.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, l)| l.as_str()).collect::<Vec<_>>().join("\n");
                }
            }
            6 | 7 => {
                let mut props: Vec<(String, String)> = vec![];
                for i in 0..=rng.below(4) {
                    let id = format!("s{}", 1 + (pick + i) % 4);
                    if !props.iter().any(|p| p.0 == id) {
                        let v = rng.below(3);
                        props.push((id, format!("source text {i} v{v}")));
                    }
                }
                let reorder = rng.below(4) == 0;
                if let Some(first) = update(&self.text, &props, reorder) {
                    let second = update(&first.text, &props, false).expect("the same state");
                    assert_eq!(second.text, first.text, "a second run of the same update changes nothing: {:?}", self.log);
                    assert!(!second.copied, "and copies nothing");
                    if first.copied {
                        self.copies.push(self.text.clone());
                    }
                    self.text = first.text;
                    self.last = Some(props);
                }
            }
            8 => {
                if let Some(o) = delete(&self.text, pick) {
                    self.text = o.text;
                }
            }
            // an older Shale rewrites the parts and knows no blocks and no line: it keeps its own copy first
            9 => {
                self.copies.push(self.text.clone());
                let t = line::take(&self.text, &is_start);
                let mut note = parse_body(&t.text);
                for p in &mut note.parts {
                    p.blocks.clear();
                    p.body = format!("older {}", p.id);
                }
                self.text = render_body(&note);
            }
            // the person breaks the line
            10 => self.text = self.text.replace(" -->\n", "\n"),
            // the host rewrites a link in the parts, as a rename does: a part that matched keeps matching and remembers what the source gave (OWN-013)
            13 => self.host_rewrites(),
            // the source sends again what it sent last: when the note holds every part it names, or the host corrected it since, nothing of the text changes (#1408)
            14 => self.source_again(),
            // the person types right at the end of the line, or in front of it
            _ => {
                let before = line::take(&self.text, &is_start).state;
                if let Some(l) = self.text.lines().rev().find(|l| line::is_shaped(l)).map(String::from) {
                    let glued = if op == 11 { format!("{l}{tok}") } else { format!("{tok}{l}") };
                    self.text = self.text.replacen(&l, &glued, 1);
                    if matches!(before, State::Entries(_)) {
                        assert_eq!(before, line::take(&self.text, &is_start).state, "typing at the line makes no doubt about the state");
                    }
                } else {
                    self.text.push_str(&format!("{tok}\n"));
                }
            }
        }
        if matches!(op, 0..=4 | 11 | 12) {
            assert!(self.text.contains(&tok), "the step wrote {tok}: {:?}\n{}", self.log, self.text);
            self.issued.push(tok);
        }
    }

    fn check(&self, seed: u64) {
        let all = format!("{}\n{}", self.text, self.copies.join("\n"));
        for t in &self.issued {
            assert!(all.contains(t.as_str()), "seed {seed}: {t} was lost\n{:?}\n{}", self.log, self.text);
        }
        // every part once, and no heading twice
        let (rest, _) = blocks::extract(&self.text, &is_start);
        let note = parse_body(&line::take(&rest, &is_start).text);
        for p in &note.parts {
            assert!(valid_id(&p.id), "seed {seed}: {:?}", p.id);
            assert_eq!(note.parts.iter().filter(|q| q.id == p.id).count(), 1, "seed {seed}: part {} twice\n{}", p.id, self.text);
            assert!(self.text.lines().filter(|l| *l == format!("## {}", p.id)).count() <= 1, "seed {seed}: heading twice\n{}", self.text);
        }
        // the line reads or is not there
        let t = line::take(&self.text, &is_start);
        assert!(matches!(t.state, State::Entries(_) | State::Missing | State::Damaged), "seed {seed}");
    }
}

// spec: OWN-024
#[test]
fn own_024_the_persons_lines_are_never_lost() {
    for seed in 1..=std::env::var("OWN_SEEDS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(400) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut w = World::new();
        for _ in 0..30 {
            w.step(&mut rng);
            w.check(seed);
        }
    }
}

// spec: OWN-025
#[test]
fn own_025_a_merged_line_takes_each_value_from_the_side_that_changed_it() {
    let mut rng = Rng(7);
    let e = |id: &str, v: usize| Entry::new(id, format!("{v:016x}"));
    for _ in 0..500 {
        let ids = ["a", "b", "c", "d"];
        let side = |rng: &mut Rng, base: &[Entry]| -> Vec<Entry> {
            ids.iter()
                .filter_map(|id| match rng.below(3) {
                    0 => base.iter().find(|b| b.id == *id).cloned(),
                    1 => Some(e(id, rng.below(3))),
                    _ => None,
                })
                .collect()
        };
        let base: Vec<Entry> = ids.iter().filter(|_| rng.below(2) == 0).map(|id| e(id, 9)).collect();
        let (ours, theirs) = (side(&mut rng, &base), side(&mut rng, &base));
        let merged = line::merge_entries(&base, &ours, &theirs);
        let get = |l: &[Entry], id: &str| l.iter().find(|x| x.id == id).map(|x| x.value.clone());
        for id in ids {
            let (b, o, t, m) = (get(&base, id), get(&ours, id), get(&theirs, id), get(&merged, id));
            if o == t {
                assert_eq!(m, o);
            } else if o == b {
                assert_eq!(m, t);
            } else if t == b {
                assert_eq!(m, o);
            } else {
                assert_eq!(m, None, "changed on both sides differently: unknown state");
            }
        }
    }
}
