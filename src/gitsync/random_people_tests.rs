//! A randomised check of the merge of person notes (SYNC-138, #1443), in the style of `random_sync_tests`: two, then three devices over one bare remote, a seeded run
//! of edits of the keys, list entries and text of the notes of an address book, new notes (now and then two of one name) and syncs. After three rounds every device
//! stands on the remote's commit with the same bytes, no file has conflict markers or a key twice, and every value that anybody wrote is in a file (the note or a
//! conflict copy, or a waiting file of PPL-062) or was removed or replaced on purpose by a device that had it.
//!
//! The run is counted, not timed (DEV-130): a failure names the seed, and the same seed replays the same run.

use crate::git::tests::{assert_no_markers, read, write, Env};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Steps of one run.
const STEPS: usize = 40;
/// Devices and seed of each run.
const RUNS: [(usize, u64); 4] = [(2, 7), (2, 19), (3, 23), (3, 41)];
const KEYS: [&str; 4] = ["city", "org", "title", "nick"];
const LISTS: [&str; 2] = ["emails", "phones"];
const PEOPLE: [&str; 2] = ["Anna", "Bert"];

/// A small deterministic generator (xorshift): the same seed, the same run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// A note as the test writes it: every value is one word `vN-`, written once in the whole run.
#[derive(Default)]
struct Note {
    keys: Vec<(String, String)>,
    lists: Vec<(String, Vec<String>)>,
    body: Vec<String>,
}

impl Note {
    fn parse(text: &str) -> Note {
        let (front, body) = text.strip_prefix("---\n").and_then(|t| t.split_once("---\n")).expect("a note with properties");
        let mut note = Note { body: body.lines().map(str::to_string).collect(), ..Note::default() };
        for line in front.lines() {
            if let Some(entry) = line.strip_prefix("  - ") {
                note.lists.last_mut().expect("an entry of a list").1.push(entry.to_string());
            } else if let Some(name) = line.strip_suffix(':') {
                note.lists.push((name.to_string(), vec![]));
            } else if let Some((name, value)) = line.split_once(": ") {
                if value != "[]" {
                    note.keys.push((name.to_string(), value.to_string()));
                } else {
                    note.lists.push((name.to_string(), vec![]));
                }
            }
        }
        note
    }

    fn text(&self) -> String {
        let mut out = String::from("---\n");
        self.keys.iter().for_each(|(k, v)| out.push_str(&format!("{k}: {v}\n")));
        for (k, entries) in &self.lists {
            out.push_str(&if entries.is_empty() { format!("{k}: []\n") } else { format!("{k}:\n") });
            entries.iter().for_each(|e| out.push_str(&format!("  - {e}\n")));
        }
        out.push_str("---\n");
        self.body.iter().for_each(|l| out.push_str(&format!("{l}\n")));
        out
    }
}

struct Run {
    env: Env,
    remote: PathBuf,
    devs: Vec<PathBuf>,
    rng: Rng,
    written: usize,
    /// The values that a device removed or replaced while its note held them.
    removed: BTreeSet<String>,
}

impl Run {
    fn new(devices: usize, seed: u64) -> Run {
        let env = Env::new(&format!("people-random-{seed}"));
        let remote = env.bare();
        let devs: Vec<PathBuf> = (0..devices).map(|i| env.vault(&format!("d{i}"), &remote)).collect();
        let mut run = Run { env, remote, devs, rng: Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1), written: 0, removed: BTreeSet::new() };
        for who in PEOPLE {
            let mut note = Note { body: vec!["# Notes".into()], ..Note::default() };
            for k in KEYS.iter().take(2) {
                note.keys.push((k.to_string(), run.value()));
            }
            for k in LISTS {
                note.lists.push((k.to_string(), vec![run.value(), run.value()]));
            }
            write(&run.devs[0], &format!("Adressbuch/{who}.md"), &note.text());
        }
        for d in 0..devices {
            run.sync(0);
            run.sync(d);
        }
        run
    }

    fn value(&mut self) -> String {
        self.written += 1;
        format!("v{}-", self.written - 1)
    }

    fn sync(&mut self, d: usize) {
        self.env.sync(&self.devs[d]);
        assert_no_markers(&self.devs[d]);
    }

    fn edit(&mut self, d: usize) {
        let rel = format!("Adressbuch/{}.md", PEOPLE[self.rng.below(PEOPLE.len())]);
        let mut note = Note::parse(&read(&self.devs[d], &rel));
        match self.rng.below(6) {
            // a key set, or added
            0 | 1 => {
                let key = KEYS[self.rng.below(KEYS.len())];
                let value = self.value();
                match note.keys.iter_mut().find(|(k, _)| k == key) {
                    Some(k) => {
                        self.removed.insert(std::mem::replace(&mut k.1, value));
                    }
                    None => note.keys.push((key.to_string(), value)),
                }
            }
            // a key removed
            2 => {
                if !note.keys.is_empty() {
                    let at = self.rng.below(note.keys.len());
                    self.removed.insert(note.keys.remove(at).1);
                }
            }
            // an entry of a list added (at any place), or removed
            3 | 4 => {
                let name = LISTS[self.rng.below(LISTS.len())];
                let place = self.rng.below(1000);
                let remove = self.rng.below(3) == 0;
                if !note.lists.iter().any(|(k, _)| k == name) {
                    note.lists.push((name.to_string(), vec![]));
                }
                let entries = &mut note.lists.iter_mut().find(|(k, _)| k == name).expect("just added").1;
                if remove && !entries.is_empty() {
                    self.removed.insert(entries.remove(place % entries.len()));
                } else {
                    let value = self.value();
                    entries.insert(place % (entries.len() + 1), value);
                }
            }
            // a line of text
            _ => {
                let line = self.value();
                let at = 1 + self.rng.below(note.body.len());
                note.body.insert(at, line);
            }
        }
        write(&self.devs[d], &rel, &note.text());
    }

    fn step(&mut self, step: usize) {
        let d = self.rng.below(self.devs.len());
        match self.rng.below(10) {
            0..=5 => self.edit(d),
            6..=8 => self.sync(d),
            // a new person, now and then one that another device makes too
            _ => {
                let rel = format!("Adressbuch/New {}.md", step / 8);
                if !self.devs[d].join(&rel).exists() {
                    let value = self.value();
                    write(&self.devs[d], &rel, &Note { keys: vec![("city".into(), value)], ..Note::default() }.text());
                }
            }
        }
    }
}

/// Every file of the address book of `dir`, with its text.
fn book(dir: &Path) -> Vec<(String, String)> {
    let folder = dir.join("Adressbuch");
    let names = |f: &Path| -> Vec<String> { std::fs::read_dir(f).into_iter().flatten().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect() };
    let mut out: Vec<(String, String)> = names(&folder).into_iter().filter(|n| n != ".waiting").map(|n| (n.clone(), read(&folder, &n))).collect();
    let waiting = folder.join(".waiting");
    out.extend(names(&waiting).into_iter().map(|n| (format!(".waiting/{n}"), read(&waiting, &n))));
    out.sort();
    out
}

// spec: SYNC-138, PPL-062
#[test]
fn sync_138_random_edits_of_people_on_several_devices_end_the_same_everywhere_and_lose_no_value() {
    for (devices, seed) in RUNS {
        let mut run = Run::new(devices, seed);
        for step in 0..STEPS {
            run.step(step);
        }
        for _ in 0..3 {
            for d in 0..devices {
                run.sync(d);
            }
        }
        let at = format!("{devices} devices, seed {seed}");
        let files = book(&run.devs[0]);
        let head = run.env.git(&run.remote, &["rev-parse", "main"]);
        for d in &run.devs {
            assert_eq!(book(d), files, "{at}: the same bytes on every device");
            assert_eq!(run.env.git(d, &["rev-parse", "HEAD"]), head, "{at}");
            assert_eq!(run.env.git(d, &["status", "--porcelain"]), "", "{at}");
        }
        for (name, text) in files.iter().filter(|(n, _)| n.ends_with(".md")) {
            let keys: Vec<&str> = text.split("---\n").nth(1).unwrap().lines().filter(|l| !l.starts_with(' ')).filter_map(|l| l.split(':').next()).collect();
            assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), keys.len(), "{at}: a key twice in {name}: {text}");
        }
        for n in 0..run.written {
            let value = format!("v{n}-");
            assert!(run.removed.contains(&value) || files.iter().any(|(_, t)| t.contains(&value)), "{at}: {value} is lost: {files:#?}");
        }
    }
}
