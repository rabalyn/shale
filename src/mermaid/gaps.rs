//! The gaps of the crate (MERM-020): what `mermaid-rs-renderer` 0.3.1 drops silently or refuses is found in the block
//! text before the layout, so the diagram is shown as its code block with a line that says why, and is never drawn
//! wrong. Not detected, and stated in the user guide: `->` is drawn like `->>` and `actor` like `participant`.

/// A gap of the crate that a block text runs into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// a sequence message with `-x`, `--x`, `-)` or `--)`: the crate drops it
    SequenceMessage,
    /// an invisible link `~~~` of a flowchart: the crate drops the node that only it reaches
    InvisibleLink,
    /// a class annotation `<<interface>>`: a parse error in the crate
    ClassAnnotation,
}

impl Gap {
    /// The line that is shown under the code block.
    pub fn reason(self) -> &'static str {
        match self {
            Gap::SequenceMessage => "Shale's renderer cannot draw the messages `-x`, `--x`, `-)` and `--)` of this sequence diagram yet",
            Gap::InvisibleLink => "Shale's renderer cannot draw the invisible link `~~~` of this flowchart yet",
            Gap::ClassAnnotation => "Shale's renderer cannot draw the annotation `<<...>>` of this class diagram yet",
        }
    }
}

/// The words that start a line of a sequence diagram that is not a message.
const SEQUENCE_WORDS: [&str; 22] =
    ["participant", "actor", "note", "title", "autonumber", "activate", "deactivate", "loop", "alt", "else", "opt", "par", "and", "end", "rect", "critical", "option", "break", "box", "link", "links", "create"];

/// The lines of the diagram itself: the block text without front matter, `%%{init}%%` directives and comment lines.
fn diagram_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut front = false;
    let mut init = false;
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if n == 0 && t == "---" {
            front = true;
            continue;
        }
        if front {
            front = t != "---";
            continue;
        }
        if init {
            init = !t.contains("}%%");
            continue;
        }
        if t.starts_with("%%{") {
            init = !t.contains("}%%");
            continue;
        }
        if t.starts_with("%%") || t.is_empty() {
            continue;
        }
        lines.push(t);
    }
    lines
}

/// `line` without what is inside double quotes.
fn without_quotes(line: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted {
            out.push(c);
        }
    }
    out
}

fn is_sequence_gap(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    if SEQUENCE_WORDS.contains(&first.as_str()) {
        return false;
    }
    // the names of actors cannot hold `-`, `>` or `:`: the arrow starts at the first `-` before the colon
    let Some((head, _)) = line.split_once(':') else { return false };
    let Some(at) = head.find('-') else { return false };
    let arrow = &head[at..];
    ["-x", "--x", "-)", "--)"].iter().any(|a| arrow.starts_with(a))
}

/// The gap of the crate that the block text runs into (MERM-020), or `None`.
pub fn find(text: &str) -> Option<Gap> {
    let lines = diagram_lines(text);
    let head = lines.first()?.to_ascii_lowercase();
    if head.starts_with("sequencediagram") {
        return lines[1..].iter().any(|l| is_sequence_gap(l)).then_some(Gap::SequenceMessage);
    }
    if head.starts_with("flowchart") || head.starts_with("graph") {
        return lines[1..].iter().any(|l| without_quotes(l).contains("~~~")).then_some(Gap::InvisibleLink);
    }
    if head.starts_with("classdiagram") {
        return lines[1..]
            .iter()
            .any(|l| {
                let l = without_quotes(l);
                l.find("<<").is_some_and(|at| l[at..].contains(">>"))
            })
            .then_some(Gap::ClassAnnotation);
    }
    None
}

#[cfg(test)]
#[path = "gaps_tests.rs"]
mod tests;
