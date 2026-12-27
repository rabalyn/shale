//! The graph around the open note (#1685): made from the notes near it, the same as the one cut from the graph of the whole vault.

use super::*;
use crate::note_types::Registry;
use crate::vault::{Found, GRAPH_TEXT_READS};
use crate::vault_state::TagScope;

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

const NOTES: usize = 24;

fn name_of(i: usize) -> String {
    format!("f{}/N{i}.md", i % 3)
}

fn target(dice: &mut Dice) -> String {
    match dice.below(12) {
        0 => format!("{}{}", ["ghost", "Ghost", "GHOST"][dice.below(3)], dice.below(4)),
        1 => "pic.png".to_string(),
        2 => "Dup".to_string(),
        3 => "D0.boxes".to_string(),
        _ => format!("N{}", dice.below(NOTES)),
    }
}

fn text(dice: &mut Dice) -> String {
    let mut front = String::new();
    if !dice.one_in(4) {
        front.push_str(&format!("created: {}-0{}-10\n", 2023 + dice.below(3), 1 + dice.below(9)));
    }
    if dice.one_in(3) {
        front.push_str(&format!("type: {}\n", ["person", "email"][dice.below(2)]));
    }
    let mut body = String::new();
    for _ in 0..[0, 1, 1, 2, 3][dice.below(5)] {
        body.push_str(&format!("[[{}]] ", target(dice)));
    }
    if dice.one_in(5) {
        body.push_str(&format!("#t{}", dice.below(4)));
    }
    format!("---\n{front}---\n{body}\n")
}

/// A vault with links of every kind: missing notes written in different cases, an attachment, a name that two notes have, a conflict
/// copy, tags, types, dates, and diagrams that are on and off.
fn made(seed: u64) -> (Vault, test_dir::TestDir) {
    let mut dice = Dice(seed);
    let dir = test_dir::TestDir::new("graph-near");
    for folder in ["f0", "f1", "f2"] {
        std::fs::create_dir(dir.join(folder)).unwrap();
    }
    for i in 0..NOTES {
        std::fs::write(dir.join(name_of(i)), text(&mut dice)).unwrap();
    }
    for name in ["f0/Dup.md", "f1/Dup.md", "f1/N1.sync-conflict-20261121-142440.md"] {
        std::fs::write(dir.join(name), text(&mut dice)).unwrap();
    }
    for name in ["pic.png", "D0.boxes", "D1.boxes"] {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    let mut vault = Vault::open(&dir).unwrap();
    vault.set_diagram_suffixes(vec![".boxes".to_string()]);
    let found = [("D0.boxes", true), ("D1.boxes", !dice.one_in(2))].map(|(rel, on)| Found { rel: PathBuf::from(rel), text: format!("see [[{}]] [[{}]]", target(&mut dice), target(&mut dice)), pages: vec!["p1".to_string()], on });
    vault.put_diagrams(found.to_vec());
    (vault, dir)
}

fn filter(dice: &mut Dice) -> GraphFilter {
    let mut f = GraphFilter::default();
    if dice.one_in(3) {
        f.years_off = vec![2023 + dice.below(3) as i32];
    }
    if dice.one_in(4) {
        f.types_off = vec!["mail".to_string(), "person".to_string()];
    }
    f.undated_off = dice.one_in(6);
    f.tags = dice.one_in(2);
    f.tag_scope = [TagScope::All, TagScope::All, TagScope::Open, TagScope::OpenLinked][dice.below(4)];
    f
}

// spec: PERF-089
#[test]
fn perf_089_the_graph_around_a_note_is_the_one_cut_from_the_whole_vault() {
    let registry = Registry::new(&[]);
    let mut smaller = 0;
    for seed in 0..40 {
        let (vault, _dir) = made(seed);
        let mut dice = Dice(seed + 1000);
        for case in 0..12 {
            let focus = PathBuf::from(match dice.below(8) {
                0 => "D0.boxes".to_string(),
                1 => "f0/Dup.md".to_string(),
                2 => "pic.png".to_string(),
                _ => name_of(dice.below(NOTES)),
            });
            let left_out: Vec<String> = if dice.one_in(3) { vec![name_of(dice.below(NOTES)), name_of(dice.below(NOTES))] } else { vec![] };
            let filter = filter(&mut dice);
            let want = build::Wanted {
                show_missing: !dice.one_in(4),
                show_orphans: !dice.one_in(3),
                focus: Some((&focus, 1 + dice.below(3))),
                limit: dice.one_in(3).then_some(5),
                left_out: &left_out,
                filter: &filter,
                newest: dice.one_in(2),
                registry: &registry,
                by: if dice.one_in(3) { DateBy::Modified } else { DateBy::Created },
                tags: None,
                search: None,
            };
            let at = format!("seed {seed} case {case}: {focus:?}, depth {:?}, {filter:?}, left out {left_out:?}", want.focus.map(|f| f.1));
            let whole = build::build_whole(&vault, &want);
            let mut near = build::build(&vault, &want);
            assert!(near.facts.partial, "{at}");
            assert_eq!(near.nodes, whole.nodes, "{at}");
            assert_eq!(near.edges, whole.edges, "{at}");
            assert_eq!((near.notes, near.links, near.total), (whole.notes, whole.links, whole.total), "{at}");
            near.facts.complete(&build::vault_facts(&vault, want.show_missing, want.by, &registry));
            assert_eq!(near.facts, whole.facts, "{at}");
            let tags = want.filter.tags && want.filter.tag_scope == TagScope::All;
            smaller += usize::from(vault.graph_near(want.show_missing, &focus, 1, tags).0.len() < vault.graph(want.show_missing).0.len());
        }
    }
    assert!(smaller > 100, "the walk left notes out in {smaller} of 480 cases");
}

// spec: PERF-089
#[test]
fn perf_089_a_missing_note_is_named_as_the_first_path_that_links_it_writes_it_even_out_of_reach() {
    let dir = test_dir::TestDir::new("graph-near-label");
    for (name, text) in [("Hub.md", "[[m]]"), ("m.md", "[[GHOST]]"), ("a_far.md", "[[ghost]]")] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let vault = Vault::open(&dir).unwrap();
    let (nodes, edges) = vault.graph_near(true, Path::new("Hub.md"), 2, false);
    assert_eq!(nodes.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(), ["Hub", "m", "ghost"]);
    assert_eq!(edges, [(0, 1), (1, 2)]);
}

/// `Hub -> A -> B -> C` and `D -> Hub`, and a chain of other notes up to `total`.
fn around_a_hub(total: usize) -> (Vault, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("graph-near-{total}"));
    for (name, links) in [("Hub", "[[A]]"), ("A", "[[B]]"), ("B", "[[C]]"), ("C", ""), ("D", "[[Hub]]")] {
        std::fs::write(dir.join(format!("{name}.md")), format!("---\ncreated: 2024-03-10\n---\n{links}\n")).unwrap();
    }
    for i in 0..total - 5 {
        std::fs::write(dir.join(format!("z{i}.md")), format!("---\ncreated: 2023-03-10\ntype: person\n---\n[[z{}]]\n", i + 1)).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

fn side_graph(vault: &Vault) -> GraphView {
    let mut g = GraphView::new(true);
    g.focus = Some(PathBuf::from("Hub.md"));
    g.depth = 2;
    g.lean = true;
    g.rebuild(vault);
    g
}

fn reads_of(f: impl FnOnce()) -> usize {
    GRAPH_TEXT_READS.with(|c| c.set(0));
    f();
    GRAPH_TEXT_READS.with(std::cell::Cell::get)
}

// spec: PERF-090
#[test]
fn perf_090_the_small_graph_reads_the_text_of_the_notes_it_draws_however_large_the_vault_is() {
    let reads = [20, 500].map(|total| {
        let (vault, _dir) = around_a_hub(total);
        let mut drawn = 0;
        let reads = reads_of(|| drawn = side_graph(&vault).nodes.len());
        assert_eq!(drawn, 4, "Hub, A, B and D");
        reads
    });
    assert_eq!(reads, [8, 8], "the dates and the type of each note that is drawn");
}

// spec: PERF-091
#[test]
fn perf_091_the_facts_of_the_whole_vault_are_worked_out_only_when_asked_and_once_for_a_state_of_it() {
    let (vault, _dir) = around_a_hub(20);
    let mut g = side_graph(&vault);
    assert!(g.facts.partial && g.facts.years.is_empty(), "nothing asked for them");
    g.filter.years_off = vec![2023];
    g.rebuild(&vault);
    assert!(!g.facts.partial);
    assert_eq!(g.facts.years, [(2024, 5), (2023, 15)], "a year that is off is counted against the years of the vault");
    assert_eq!(reads_of(|| g.rebuild(&vault)), 8, "the vault did not change: only the notes that are drawn are read again");
}
