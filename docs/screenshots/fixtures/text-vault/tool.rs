//! A small word counter, the kind of file a vault keeps next to its notes.

use std::collections::BTreeMap;

/// How often each word occurs in `text`, words in lower case.
pub fn count_words(text: &str) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        *counts.entry(word.to_lowercase()).or_insert(0) += 1;
    }
    counts
}

/// The `n` words that occur most often, the most frequent first.
pub fn top(counts: &BTreeMap<String, usize>, n: usize) -> Vec<(&str, usize)> {
    let mut all: Vec<(&str, usize)> = counts.iter().map(|(w, c)| (w.as_str(), *c)).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    all.truncate(n);
    all
}

fn main() {
    let text = std::fs::read_to_string("notes.txt").unwrap_or_default();
    for (word, count) in top(&count_words(&text), 10) {
        println!("{count:>5}  {word}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_counted_without_case() {
        assert_eq!(count_words("A a b")["a"], 2);
    }
}
