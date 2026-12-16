//! How the history search of the purge reads git (#1483, CHAT-563): the objects, never a name in a line protocol.
//!
//! A name is bytes and may hold anything but `/` and NUL, so no line of a pipe to git may carry one (`<commit>:<path>` in `cat-file --batch-check` could not say "not
//! there" for a name with a space in it, and a line break cut a name in two). The search asks `git cat-file --batch` for object ids only (`<commit>^{tree}`, then the ids of
//! trees), reads the raw tree objects itself (`<mode> SP <name> NUL <raw id>`; the raw id is half as long as the hex one, so a repository of SHA-256 works) and goes down the
//! wanted paths part by part, level by level in batches, with a memo per tree so that each tree is read once ([`walk`]).
//!
//! [`parse_batch`] is the one strict reader of an answer of `--batch`: as many answers as questions, in order, each of the kind expected, none missing, none cut, nothing left over.
//! Anything else is an error, and it is found before anything is rewritten.

use super::{exec_ok, Repo};
use std::collections::{HashMap, HashSet};

/// How many questions go to one `git cat-file --batch` (the answers of a batch are held in memory).
const BATCH: usize = 4096;

/// An object that `cat-file --batch` gave.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Obj {
    pub oid: String,
    pub content: Vec<u8>,
}

/// Is `s` an object id as git writes it: 40 (SHA-1) or 64 (SHA-256) lowercase hex digits.
pub(super) fn is_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The answer `out` of `git cat-file --batch` to the questions `asked`, each of the kind `kind`: exactly one answer for each question, in order. A question that is an object
/// id is answered with that id. A missing object, an answer of another kind or in a form that is not understood, a cut-off answer and bytes after the last answer are an `Err`.
pub(super) fn parse_batch(out: &[u8], asked: &[String], kind: &str) -> Result<Vec<Obj>, String> {
    let mut at = 0;
    let mut objs = Vec::with_capacity(asked.len());
    for q in asked {
        let rest = &out[at..];
        let nl = rest.iter().position(|c| *c == b'\n').ok_or_else(|| format!("git cat-file gave fewer answers than asked (none for {q})"))?;
        let head = std::str::from_utf8(&rest[..nl]).map_err(|_| format!("git cat-file gave an answer that is not text for {q}"))?;
        let f: Vec<&str> = head.split(' ').collect();
        if f.len() == 2 && f[1] == "missing" {
            return Err(format!("the repository lacks an object that the history needs ({q})"));
        }
        let (true, Ok(size)) = (f.len() == 3 && is_oid(f[0]) && f[1] == kind, f.get(2).copied().unwrap_or("").parse::<usize>()) else {
            return Err(format!("git cat-file gave an answer that was not expected for {q}"));
        };
        if is_oid(q) && f[0] != q {
            return Err(format!("git cat-file answered with another object than asked for ({q})"));
        }
        let start = nl + 1;
        let content = rest.get(start..start.saturating_add(size)).ok_or_else(|| format!("the answer of git cat-file for {q} is cut off"))?;
        if rest.get(start + size) != Some(&b'\n') {
            return Err(format!("the answer of git cat-file for {q} is cut off or longer than it said"));
        }
        objs.push(Obj { oid: f[0].to_string(), content: content.to_vec() });
        at += start + size + 1;
    }
    if at != out.len() {
        return Err("git cat-file gave more answers than asked".into());
    }
    Ok(objs)
}

/// The objects of kind `kind` that `asked` names (ids, or `<commit>^{tree}`), in batches, strictly ([`parse_batch`]).
pub(super) fn read(repo: &Repo, asked: &[String], kind: &str) -> Result<Vec<Obj>, String> {
    let mut all = Vec::with_capacity(asked.len());
    for chunk in asked.chunks(BATCH) {
        let mut input = chunk.join("\n").into_bytes();
        input.push(b'\n');
        let out = exec_ok(repo, &["cat-file", "--batch"], &[], Some(input))?;
        all.extend(parse_batch(&out.stdout, chunk, kind)?);
    }
    Ok(all)
}

/// The lines of `git rev-list --parents`: `(commit, parents)`. An id that is not hex of one length is an error (the output is never half read).
pub(super) fn parse_rev_list(listing: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut out = vec![];
    let mut len = None;
    for line in listing.lines() {
        let ids: Vec<&str> = line.split(' ').collect();
        for id in &ids {
            if !is_oid(id) || *len.get_or_insert(id.len()) != id.len() {
                return Err("git rev-list gave a line that is not understood".into());
            }
        }
        out.push((ids[0].to_string(), ids[1..].iter().map(|p| p.to_string()).collect()));
    }
    Ok(out)
}

/// One entry of a raw tree object.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Entry<'a> {
    pub mode: &'a [u8],
    pub name: &'a [u8],
    pub oid: String,
}

/// The entries of the raw tree `raw` of a repository whose ids are `hex_len` hex digits long. A tree that is cut or malformed is an error.
pub(super) fn tree_entries(raw: &[u8], hex_len: usize) -> Result<Vec<Entry<'_>>, String> {
    let bad = || "a tree of the history cannot be read (it is cut off or damaged)".to_string();
    let id_len = hex_len / 2;
    let mut out = vec![];
    let mut at = 0;
    while at < raw.len() {
        let sp = raw[at..].iter().position(|c| *c == b' ').ok_or_else(bad)? + at;
        let nul = raw[sp + 1..].iter().position(|c| *c == 0).ok_or_else(bad)? + sp + 1;
        let mode = &raw[at..sp];
        let name = &raw[sp + 1..nul];
        let id = raw.get(nul + 1..nul + 1 + id_len).ok_or_else(bad)?;
        if mode.is_empty() || !mode.iter().all(u8::is_ascii_digit) || name.is_empty() {
            return Err(bad());
        }
        out.push(Entry { mode, name, oid: id.iter().map(|b| format!("{b:02x}")).collect() });
        at = nul + 1 + id_len;
    }
    Ok(out)
}

/// What the wanted paths look like as a tree of their parts.
struct Trie {
    nodes: Vec<Node>,
}

#[derive(Default)]
struct Node {
    kids: HashMap<Vec<u8>, usize>,
    /// The wanted paths (indexes) that end here.
    ends: Vec<usize>,
}

impl Trie {
    fn new(paths: &[Vec<u8>]) -> Trie {
        let mut t = Trie { nodes: vec![Node::default()] };
        for (i, p) in paths.iter().enumerate() {
            let mut at = 0;
            for part in p.split(|c| *c == b'/') {
                let known = t.nodes[at].kids.get(part).copied();
                at = match known {
                    Some(n) => n,
                    None => {
                        t.nodes.push(Node::default());
                        let n = t.nodes.len() - 1;
                        t.nodes[at].kids.insert(part.to_vec(), n);
                        n
                    }
                };
            }
            t.nodes[at].ends.push(i);
        }
        t
    }
}

/// A wanted path as a commit holds it: the index of the path, the mode of the entry and its object id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub path: usize,
    pub mode: String,
    pub oid: String,
}

/// What one tree holds of the wanted paths below one node of the [`Trie`].
#[derive(Default)]
struct Level {
    found: Vec<Found>,
    /// (node, tree id) of the subtrees to go into.
    down: Vec<(usize, String)>,
}

/// What an entry of a tree is, by its mode as git reads it: octal, leading zeros do not matter (`040000` is a tree to git, old tools wrote it).
enum Kind {
    Tree,
    Gitlink,
    /// A regular file or a symlink, with the mode in the form git writes it.
    File(&'static str),
}

fn kind_of(mode: &[u8]) -> Result<Kind, String> {
    let bad = || format!("a tree of the history has an entry of a mode that is not understood ({})", String::from_utf8_lossy(mode));
    let n = u32::from_str_radix(std::str::from_utf8(mode).map_err(|_| bad())?, 8).map_err(|_| bad())?;
    match n & 0o170000 {
        0o040000 => Ok(Kind::Tree),
        0o160000 => Ok(Kind::Gitlink),
        0o120000 => Ok(Kind::File("120000")),
        0o100000 if n & 0o111 != 0 => Ok(Kind::File("100755")),
        0o100000 => Ok(Kind::File("100644")),
        _ => Err(bad()),
    }
}

/// An entry that is neither a tree nor a gitlink counts as the file (as it always did); a tree is gone into, a gitlink is nothing. A mode that is none of these is an error.
fn look(trie: &Trie, node: usize, tree: &Obj) -> Result<Level, String> {
    #[cfg(test)]
    TREES_READ.with(|c| c.set(c.get() + 1));
    let mut level = Level::default();
    for e in tree_entries(&tree.content, tree.oid.len())? {
        let Some(&child) = trie.nodes[node].kids.get(e.name) else { continue };
        match kind_of(e.mode)? {
            Kind::Tree => level.down.push((child, e.oid)),
            Kind::Gitlink => {}
            Kind::File(mode) => level.found.extend(trie.nodes[child].ends.iter().map(|p| Found { path: *p, mode: mode.to_string(), oid: e.oid.clone() })),
        }
    }
    Ok(level)
}

/// Tests: how many trees [`walk`] looked into on this thread (work, not time).
#[cfg(test)]
thread_local!(static TREES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

type Memo = HashMap<(usize, String), Level>;

fn gather_found(memo: &Memo, node: usize, tree: &str, out: &mut Vec<Found>) {
    if let Some(level) = memo.get(&(node, tree.to_string())) {
        out.extend(level.found.iter().cloned());
        for (n, t) in &level.down {
            gather_found(memo, *n, t, out);
        }
    }
}

/// For every commit of `commits`, what it holds of `paths` (each a name of bytes with `/` between the parts): the files found, with their mode and object id. A path that is
/// not there is not in the answer. Every tree is read once (a memo by tree id and place), a level at a time in batches. An object that is missing is an error.
pub(super) fn walk(repo: &Repo, commits: &[String], paths: &[Vec<u8>]) -> Result<Vec<Vec<Found>>, String> {
    if commits.is_empty() || paths.is_empty() {
        return Ok(vec![vec![]; commits.len()]);
    }
    let trie = Trie::new(paths);
    let mut memo = Memo::new();
    let mut next: Vec<(usize, String)> = vec![];
    let mut root_ids: Vec<String> = Vec::with_capacity(commits.len());
    // (nothing of the raw content of a tree outlives its chunk: only the id and what `look` made of it are kept)
    for chunk in commits.chunks(BATCH) {
        let asked: Vec<String> = chunk.iter().map(|c| format!("{c}^{{tree}}")).collect();
        for root in read(repo, &asked, "tree")? {
            if !memo.contains_key(&(0, root.oid.clone())) {
                let level = look(&trie, 0, &root)?;
                next.extend(level.down.iter().cloned());
                memo.insert((0, root.oid.clone()), level);
            }
            root_ids.push(root.oid);
        }
    }
    while !next.is_empty() {
        // the trees to read, each once, and the places (nodes) each one is looked at for
        let mut ids: Vec<String> = vec![];
        let mut at: HashMap<String, Vec<usize>> = HashMap::new();
        for (node, tree) in next.drain(..) {
            if memo.contains_key(&(node, tree.clone())) {
                continue;
            }
            let nodes = at.entry(tree.clone()).or_default();
            if nodes.is_empty() {
                ids.push(tree);
            }
            if !nodes.contains(&node) {
                nodes.push(node);
            }
        }
        for chunk in ids.chunks(BATCH) {
            for tree in read(repo, chunk, "tree")? {
                for node in &at[&tree.oid] {
                    let level = look(&trie, *node, &tree)?;
                    next.extend(level.down.iter().cloned());
                    memo.insert((*node, tree.oid.clone()), level);
                }
            }
        }
    }
    Ok(root_ids
        .iter()
        .map(|root| {
            let mut out = vec![];
            gather_found(&memo, 0, root, &mut out);
            out
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0123456789abcdef0123456789abcdef01234567";
    const B: &str = "fedcba9876543210fedcba9876543210fedcba98";

    fn answer(oid: &str, kind: &str, content: &[u8]) -> Vec<u8> {
        let mut v = format!("{oid} {kind} {}\n", content.len()).into_bytes();
        v.extend_from_slice(content);
        v.push(b'\n');
        v
    }

    fn asked(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|i| i.to_string()).collect()
    }

    // spec: CHAT-563
    #[test]
    fn chat_563_the_strict_reader_takes_exactly_the_answers_that_were_asked_for() {
        // the break: in `parse_batch` leave out the check `at != out.len()` (an answer too many), or the check of the kind, or give `Ok` for "missing"
        let mut two = answer(A, "blob", b"one\ntwo");
        two.extend(answer(B, "blob", b""));
        let got = parse_batch(&two, &asked(&[A, B]), "blob").unwrap();
        assert_eq!((got[0].content.as_slice(), got[1].content.as_slice(), got[1].oid.as_str()), (&b"one\ntwo"[..], &b""[..], B));
        assert_eq!(parse_batch(b"", &[], "blob").unwrap(), vec![]);
        // one answer too few
        assert!(parse_batch(&answer(A, "blob", b"x"), &asked(&[A, B]), "blob").unwrap_err().contains("fewer answers"));
        // one too many
        assert!(parse_batch(&two, &asked(&[A]), "blob").unwrap_err().contains("more answers"));
        // a missing object
        assert!(parse_batch(format!("{B} missing\n").as_bytes(), &asked(&[B]), "blob").unwrap_err().contains("lacks an object"));
        assert!(parse_batch(b"HEAD^{tree} missing\n", &asked(&["HEAD^{tree}"]), "tree").is_err());
        // a cut-off answer (the content is shorter than the size, or the line break after it is not there)
        let whole = answer(A, "blob", b"abcdef");
        assert!(parse_batch(&whole[..whole.len() - 3], &asked(&[A]), "blob").is_err());
        assert!(parse_batch(&whole[..whole.len() - 1], &asked(&[A]), "blob").is_err());
        assert!(parse_batch(format!("{A} blob 6").as_bytes(), &asked(&[A]), "blob").is_err());
        // a wrong kind, another object than asked for, a header that is no header
        assert!(parse_batch(&answer(A, "tree", b"x"), &asked(&[A]), "blob").is_err());
        assert!(parse_batch(&answer(B, "blob", b"x"), &asked(&[A]), "blob").is_err());
        assert!(parse_batch(b"nonsense\nx\n", &asked(&[A]), "blob").is_err());
        assert!(parse_batch(format!("{A} blob x\n").as_bytes(), &asked(&[A]), "blob").is_err());
        // `<commit>^{tree}` is answered with the id of the tree
        assert_eq!(parse_batch(&answer(B, "tree", b"t"), &asked(&["HEAD^{tree}"]), "tree").unwrap()[0].oid, B);
    }

    // spec: CHAT-563
    #[test]
    fn chat_563_the_lines_of_rev_list_are_ids_of_one_length() {
        // the break: in `parse_rev_list` accept any word as an id, or leave out the check of the one length
        let two = format!("{A} {B}\n{B}\n");
        assert_eq!(parse_rev_list(&two).unwrap(), vec![(A.to_string(), vec![B.to_string()]), (B.to_string(), vec![])]);
        assert_eq!(parse_rev_list("").unwrap(), vec![]);
        for bad in [format!("{A} nonsense\n"), format!("{}\n", A.to_uppercase()), format!("{A}0\n"), format!("{A}\n{}\n", "a".repeat(64)), "\n".to_string(), format!("{A}  {B}\n")] {
            assert!(parse_rev_list(&bad).is_err(), "{bad:?}");
        }
        assert!(parse_rev_list(&format!("{}\n", "a".repeat(64))).is_ok(), "SHA-256");
    }

    // spec: CHAT-563
    #[test]
    fn chat_563_a_raw_tree_is_read_with_names_of_any_bytes_and_ids_of_both_lengths() {
        // the break: in `tree_entries` read the name as text up to the first line break, or take 20 bytes for the id whatever the length of the hex id is
        let mut raw = b"100644 a b\n\"\xff.md\0".to_vec();
        raw.extend([0xab; 20]);
        raw.extend(b"40000 dir\0");
        raw.extend([0x01; 20]);
        let e = tree_entries(&raw, 40).unwrap();
        assert_eq!((e[0].mode, e[0].name, e[0].oid.as_str()), (&b"100644"[..], &b"a b\n\"\xff.md"[..], "ab".repeat(20).as_str()));
        assert_eq!((e[1].mode, e[1].name), (&b"40000"[..], &b"dir"[..]));
        let mut wide = b"100644 x\0".to_vec();
        wide.extend([0x0f; 32]);
        assert_eq!(tree_entries(&wide, 64).unwrap()[0].oid, "0f".repeat(32));
        assert_eq!(tree_entries(b"", 40).unwrap(), vec![]);
        for cut in [&raw[..3], &raw[..12], &raw[..raw.len() - 5], b"100644 \0".as_slice(), b"x44 a\0".as_slice()] {
            assert!(tree_entries(cut, 40).is_err(), "{cut:?}");
        }
    }

    fn raw(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut v = vec![];
        for (mode, name) in entries {
            v.extend(format!("{mode} {name}\0").into_bytes());
            v.extend([0x0a; 20]);
        }
        v
    }

    // spec: CHAT-563
    #[test]
    fn chat_563_a_folder_with_a_zero_padded_mode_is_gone_into_and_every_mode_is_written_as_git_writes_it() {
        // the break: in `kind_of` compare the mode with the text "40000" (a tree written as `040000` is then taken for the file, nothing is descended into and the run is clean)
        let trie = Trie::new(&[b"keep/x.md".to_vec(), b"y.md".to_vec(), b"z.md".to_vec(), b"l.md".to_vec(), b"g.md".to_vec()]);
        let tree = Obj { oid: A.into(), content: raw(&[("040000", "keep"), ("100664", "y.md"), ("100775", "z.md"), ("120000", "l.md"), ("160000", "g.md"), ("40000", "other")]) };
        let level = look(&trie, 0, &tree).unwrap();
        assert_eq!(level.down.len(), 1, "keep is gone into");
        let modes: Vec<&str> = level.found.iter().map(|f| f.mode.as_str()).collect();
        assert_eq!(modes, ["100644", "100755", "120000"], "a gitlink is nothing");
        // a mode that is no tree, gitlink, file or symlink is an error, never "not there"
        for bad in ["010000", "20000", "0", "10x644"] {
            let t = Obj { oid: A.into(), content: raw(&[(bad, "y.md")]) };
            assert!(look(&trie, 0, &t).is_err(), "{bad:?}");
        }
        // an entry that is not wanted is not looked at, whatever its mode
        assert!(look(&trie, 0, &Obj { oid: A.into(), content: raw(&[("010000", "unwanted")]) }).is_ok());
    }

    // spec: CHAT-563
    #[test]
    fn chat_563_a_tree_that_many_commits_share_is_read_once_and_more_commits_add_only_root_trees() {
        use crate::git::tests::Env;
        // the break: in `walk` look into every (node, tree) again for each commit (leave out the memo or the `at` map), so the shared folders are read for every commit
        let env = Env::new("objects-walk-work");
        let vault = env.folder("vault");
        env.git(&vault, &["init", "--quiet"]);
        std::fs::create_dir_all(vault.join("keep/sub")).unwrap();
        std::fs::write(vault.join("keep/sub/x.md"), "x").unwrap();
        let repo = Repo { git: env.git.clone(), vault: vault.clone(), git_dir: None };
        let mut made = 0;
        let mut commits = |n: usize| {
            for _ in 0..n {
                made += 1;
                std::fs::write(vault.join("r.txt"), format!("{made}")).unwrap();
                env.git(&vault, &["add", "-A"]);
                env.git(&vault, &["-c", "user.name=t", "-c", "user.email=t@x", "commit", "-q", "-m", "c"]);
            }
            env.git(&vault, &["rev-list", "--reverse", "HEAD"]).lines().map(String::from).collect::<Vec<_>>()
        };
        let work = |shas: &[String]| {
            TREES_READ.with(|c| c.set(0));
            let found = walk(&repo, shas, &[b"keep/sub/x.md".to_vec()]).unwrap();
            assert!(found.iter().all(|f| f.len() == 1 && f[0].mode == "100644"));
            TREES_READ.with(|c| c.get())
        };
        let n = 6;
        let small = work(&commits(n));
        assert_eq!(small, n + 2, "n root trees, and `keep` and `sub` once");
        let big = work(&commits(n));
        assert_eq!(big - small, n, "n more commits that do not touch the folder add n root trees and nothing else");
    }
}
