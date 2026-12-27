use super::*;
use crate::property_test_support::config;
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use std::cell::RefCell;
use unicode_normalization::UnicodeNormalization;

/// Names of every kind: umlauts composed and decomposed, the four characters of [`alias`], Greek with its final sigma,
/// scripts without case and without ASCII.
const NAMES: [&str; 12] = ["Plan", "Müller", "Jose\u{301}", "Kiwi", "İstanbul", "Straße", "ΟΔΟΣ", "Привет", "東京大学", "a;b`c", "Å\u{212A}e", "Éa"];

/// The forms a name is written in: as it is, in upper and lower case, decomposed, composed and with the other characters
/// that fold to the same ones.
fn forms(name: &str) -> Vec<String> {
    let swapped = name.replace(['k', 'K'], "\u{212A}").replace('i', "\u{130}").replace(';', "\u{37E}").replace('`', "\u{1FEF}");
    vec![name.to_string(), name.to_uppercase(), name.to_lowercase(), name.nfd().collect(), name.nfc().collect(), swapped]
}

fn text() -> impl Strategy<Value = String> {
    let mentions: Vec<String> = NAMES.iter().flat_map(|n| forms(n)).collect();
    let others = ["\n", "\r\n", " ", "[[", "]]", "|", "x", "s", "ς", "Σ", "\u{301}", "\u{308}", "\u{323}", "\u{307}", "i\u{307}", "ẞ", "\u{2126}", "é"];
    let piece = prop_oneof![
        3 => prop::sample::select(mentions),
        4 => prop::sample::select(others.to_vec()).prop_map(str::to_string),
        1 => "\\PC{0,3}",
    ];
    prop::collection::vec(piece, 0..16).prop_map(|p| p.concat())
}

/// The search without the quick question: every line normalised.
fn slow(keys: &[String], n: &NoteIndex) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    for (li, (off, line)) in markdown::lines_with_offsets(&n.text).into_iter().enumerate() {
        let lower = name_key(line);
        let hit = if lower.len() != line.len() {
            keys.iter().any(|k| lower.contains(k.as_str())) && !n.links.iter().any(|l| l.range.start >= off && l.range.end <= off + line.len())
        } else {
            keys.iter().any(|k| {
                let mut start = 0;
                while let Some(p) = lower[start..].find(k.as_str()) {
                    if !n.links.iter().any(|l| l.range.contains(&(off + start + p))) {
                        return true;
                    }
                    start += p + k.len();
                }
                false
            })
        };
        if hit {
            lines.push((li, line.trim().to_string()));
        }
    }
    lines
}

fn vault(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("mentions-{tag}"));
    for (p, t) in files {
        crate::fsutil::write_atomic(&dir.join(p), t.as_bytes()).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

// spec: PERF-087
#[test]
fn perf_087_the_quick_question_loses_no_mention_of_any_generated_text() {
    let (v, _dir) = vault("generated", &[("B.md", "")]);
    let v = RefCell::new(v);
    let names = prop::collection::vec(prop::sample::select(NAMES.to_vec()), 1..3);
    let mut runner = TestRunner::new(config());
    runner
        .run(&(names, text()), |(names, text)| {
            let b = Path::new("B.md");
            v.borrow_mut().set_note_text(b, &text);
            let note = v.borrow().notes[b].clone();
            let keys: Vec<String> = names.iter().map(|n| name_key(n)).filter(|k| k.len() >= 3).collect();
            let search = MentionSearch { names: keys.iter().cloned().map(Name::new).collect(), notes: vec![(b.to_path_buf(), note.clone())] };
            let got = search.run(&AtomicBool::new(false)).pop().map(|(_, lines)| lines).unwrap_or_default();
            prop_assert_eq!(got, slow(&keys, &note), "{:?} in {:?}", names, note.text);
            Ok(())
        })
        .unwrap();
}

// spec: PERF-087
#[test]
fn perf_087_only_the_four_known_characters_outside_ascii_fold_to_ascii() {
    for c in (0x80..=u32::from(char::MAX)).filter_map(char::from_u32) {
        let one = c.to_string();
        for a in name_key(&one).bytes().filter(u8::is_ascii) {
            assert_eq!(alias(a), Some(one.as_str()), "U+{:04X} folds to {:?}", u32::from(c), a as char);
        }
    }
}

/// The notes and lines the search for the mentions of `target` reads in a vault of `others` notes full of umlauts that do not
/// name it, and one that does.
fn work(target: &str, others: usize) -> (usize, usize) {
    let (mut v, _dir) = vault("work", &[(target, "")]);
    let filler = "Über die Bäume.\nSchöne Grüße aus Köln.\nÄpfel und Öl.\n";
    for i in 0..others {
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new(&format!("n{i}.md")), filler).unwrap();
    }
    let naming = format!("{filler}Gestern bei {}.\n{filler}", target.trim_end_matches(".md"));
    v.create_file(crate::git::TreeGuard::shared_test(), Path::new("naming.md"), &naming).unwrap();
    MENTION_NOTES_LOOKED_AT.with(|c| c.set(0));
    MENTION_LINES_NORMALISED.with(|c| c.set(0));
    assert_eq!(v.unlinked_mentions(Path::new(target)).len(), 1);
    (MENTION_NOTES_LOOKED_AT.with(|c| c.get()), MENTION_LINES_NORMALISED.with(|c| c.get()))
}

// spec: PERF-087
#[test]
fn perf_087_the_lines_normalised_do_not_grow_with_a_vault_that_does_not_name_the_note() {
    // a name without a run of ASCII has no bytes to look for in a line: the one note that names it has its 7 lines with
    // characters outside ASCII normalised, however many notes there are
    for (target, lines) in [("Plan.md", 1), ("Müller.md", 1), ("Привет.md", 7)] {
        assert_eq!(work(target, 10), (11, lines), "{target}");
        assert_eq!(work(target, 200), (201, lines), "{target}");
    }
}

// spec: PERF-088
#[test]
fn perf_088_a_cancelled_search_looks_at_no_further_note() {
    let (v, _dir) = vault("cancel", &[("Plan.md", ""), ("a.md", "Plan\n"), ("b.md", "Plan\n")]);
    MENTION_NOTES_LOOKED_AT.with(|c| c.set(0));
    let found = v.mention_search(Path::new("Plan.md")).unwrap().run(&AtomicBool::new(true));
    assert!(found.is_empty());
    assert_eq!(MENTION_NOTES_LOOKED_AT.with(|c| c.get()), 0);
}
