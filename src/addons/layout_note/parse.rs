//! A note as the merge reads it (EXT-097): the front matter as written, the lines up to the title, the title, the lines
//! under it, the owned sections and the person's part. From `Existing::parse` of today's `zammad/note.rs`, driven by
//! the manifest's layout instead of the constants of Zammad.

use super::LayoutExt as _;
use crate::markdown;
use shale_source_protocol::NoteLayout;

/// One entry of the front matter: its key and its lines as written.
#[derive(Clone, Debug)]
pub struct Entry {
    pub key: String,
    pub lines: Vec<String>,
}

/// One owned section of a note.
#[derive(Clone, Debug)]
pub struct Section {
    /// The id of its block's id line.
    pub id: Option<String>,
    /// The number in its heading.
    pub n: usize,
    /// The heading to the last line, without the blank lines after it.
    pub text: String,
}

/// A note as the merge reads it.
#[derive(Clone, Debug)]
pub struct Existing {
    pub front: Vec<Entry>,
    /// Lines between the front matter and the title (the person's, usually one blank line).
    pub head: Vec<String>,
    pub title: String,
    /// Lines between the title and the first section (kept as they are).
    pub intro: Vec<String>,
    pub sections: Vec<Section>,
    /// The person's heading and everything after it, or what follows the last section when there is none.
    pub tail: Vec<String>,
    pub hash: Option<String>,
    values: Vec<(String, Vec<String>)>,
}

fn is_section_heading(lines: &[&str], i: usize, fence: &str) -> Option<usize> {
    let l = lines[i].strip_prefix("## ")?;
    let (num, _) = l.split_once(". ")?;
    let n: usize = num.parse().ok()?;
    let next = lines[i + 1..].iter().find(|l| !l.trim().is_empty())?;
    next.starts_with(fence).then_some(n)
}

fn section_id(layout: &NoteLayout, text: &str) -> Option<String> {
    let fence = layout.fence();
    let mut lines = text.lines().skip(1).skip_while(|l| !l.starts_with(&fence));
    lines.next()?;
    let key = format!("{}:", layout.block_id_key);
    lines.take_while(|l| !l.starts_with("```")).find_map(|l| l.strip_prefix(key.as_str()).map(|v| v.trim().to_string()))
}

impl Existing {
    /// Read a note; None when it has no front matter.
    pub fn parse(layout: &NoteLayout, text: &str) -> Option<Existing> {
        let n = markdown::front_matter_lines(text);
        if n == 0 {
            return None;
        }
        let all: Vec<&str> = text.split('\n').collect();
        let fm = &all[1..n - 1];
        let mut front: Vec<Entry> = Vec::new();
        for l in fm {
            let top = !l.starts_with([' ', '\t', '-', '#']) && l.contains(':');
            match (top, front.last_mut()) {
                (true, _) => front.push(Entry { key: l.split(':').next().unwrap_or("").trim().to_string(), lines: vec![(*l).to_string()] }),
                (false, Some(e)) => e.lines.push((*l).to_string()),
                (false, None) => {}
            }
        }
        let values = markdown::front_matter_values(text);
        let hash = layout.hash().and_then(|h| values.iter().find(|(k, _)| k.eq_ignore_ascii_case(h)).and_then(|(_, v)| v.first().cloned()));
        let body = &all[n.min(all.len())..];
        let (head, title, rest): (Vec<String>, String, &[&str]) = match body.iter().position(|l| l.starts_with("# ")) {
            Some(t) => (body[..t].iter().map(|s| (*s).to_string()).collect(), body[t].to_string(), &body[t + 1..]),
            None => (vec![], String::new(), body),
        };
        // sections: from a section heading to the next one or to the person's heading
        let fence = layout.fence();
        let person = layout.person_heading.trim_end();
        // (a family with no owned sections has none to find, whatever the person typed)
        let first = layout.has_sections().then(|| (0..rest.len()).find(|&i| is_section_heading(rest, i, &fence).is_some())).flatten();
        let my = rest.iter().position(|l| l.trim_end() == person);
        let (intro_end, owned_end) = match (first, my) {
            (Some(f), Some(m)) if m > f => (f, m),
            (Some(f), _) => (f, rest.len()),
            (None, Some(m)) => (m, m),
            (None, None) => (rest.len(), rest.len()),
        };
        let intro: Vec<String> = rest[..intro_end].iter().map(|s| (*s).to_string()).collect();
        let mut sections = Vec::new();
        let mut i = intro_end;
        while i < owned_end {
            let n = is_section_heading(rest, i, &fence).unwrap_or(0);
            let mut j = i + 1;
            while j < owned_end && is_section_heading(rest, j, &fence).is_none() {
                j += 1;
            }
            let text = rest[i..j].join("\n").trim_end().to_string();
            sections.push(Section { id: section_id(layout, &text), n, text });
            i = j;
        }
        let tail: Vec<String> = rest[owned_end..].iter().map(|s| (*s).to_string()).collect();
        Some(Existing { front, head, title, intro, sections, tail, hash, values })
    }

    /// The values of a key of the front matter (keys are compared without case, as the reader of the front matter does).
    pub fn values(&self, key: &str) -> Vec<String> {
        self.values.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// Changes every value of the front matter by `f` (the values are read once, from the lines, which a caller that rewrites the lines
    /// changes too: a union list keeps these values).
    pub fn map_values(&mut self, f: impl Fn(&str) -> String) {
        for (_, v) in &mut self.values {
            for item in v.iter_mut() {
                *item = f(item);
            }
        }
    }

    /// The first value of a key of the front matter.
    #[cfg(test)]
    pub fn first(&self, key: &str) -> Option<String> {
        self.values(key).into_iter().next()
    }

    /// Whether the front matter has the key.
    pub fn has(&self, key: &str) -> bool {
        self.values.iter().any(|(k, _)| k.eq_ignore_ascii_case(key))
    }

    /// The entries of a list that carry the prefix (the owned ones of a prefix list).
    pub fn prefixed(&self, key: &str, prefix: &str) -> Vec<String> {
        self.values(key).into_iter().filter(|t| t.starts_with(prefix)).collect()
    }

    /// The ids of the sections, in order.
    #[cfg(test)]
    pub fn section_ids(&self) -> Vec<String> {
        self.sections.iter().filter_map(|s| s.id.clone()).collect()
    }

    /// What follows the person's heading, as it is.
    #[cfg(test)]
    pub fn tail_text(&self) -> String {
        self.tail.join("\n")
    }
}
