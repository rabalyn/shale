//! The LFS files of a push (SYNC-250): the pointers among the blobs that the pushed commit names and the history the server
//! is known to hold does not.

use super::*;
use std::io::{BufRead, BufReader, Read, Write};

/// The pointers and a name of each, of `tip` without what `known` reaches (`None`: everything of `tip`).
pub(super) fn pointers(git: &Git, vault: &Path, tip: &str, known: Option<&str>) -> Result<Vec<(Pointer, String)>, String> {
    let mut args: Vec<&OsStr> = vec![OsStr::new("--no-replace-objects"), OsStr::new("rev-list"), OsStr::new("--objects"), OsStr::new("--filter=blob:limit=1025"), OsStr::new(tip)];
    if let Some(known) = known {
        args.extend([OsStr::new("--not"), OsStr::new(known)]);
    }
    let listed = git.ok(vault, &args)?.stdout;
    let mut names = std::collections::HashMap::new();
    let mut ids = Vec::new();
    for line in listed.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let line = String::from_utf8_lossy(line);
        let (id, path) = line.split_once(' ').unwrap_or((&line, ""));
        ids.extend_from_slice(id.as_bytes());
        ids.push(b'\n');
        names.insert(id.to_string(), path.to_string());
    }
    read_pointers(git, vault, &ids, &names)
}

/// `git cat-file --batch` over the objects `ids`: the blobs that are pointers. Read as it comes, so a large tree costs no memory.
fn read_pointers(git: &Git, vault: &Path, ids: &[u8], names: &std::collections::HashMap<String, String>) -> Result<Vec<(Pointer, String)>, String> {
    let (mut command, refused) = git.prepare(vault, args!["--no-replace-objects", "cat-file", "--batch"]);
    if let Some(why) = refused {
        return Err(why);
    }
    command.stdin(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::program::spawn(&mut command).map_err(|e| format!("git could not be started ({e})"))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("git cat-file has no pipes".to_string());
    };
    let found = std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = stdin.write_all(ids);
        });
        let found = answers(BufReader::new(stdout), ids.iter().filter(|b| **b == b'\n').count(), names);
        if found.is_err() {
            let _ = child.kill();
        }
        found
    });
    let status = child.wait().map_err(|e| format!("git did not end well ({e})"))?;
    let found = found?;
    if !status.success() {
        return Err("git cat-file failed, so the files of the push are not known".to_string());
    }
    Ok(found)
}

fn answers(mut out: impl BufRead, count: usize, names: &std::collections::HashMap<String, String>) -> Result<Vec<(Pointer, String)>, String> {
    let bad = || "git did not say what the commits hold, so the files of the push are not known".to_string();
    let mut found = Vec::new();
    for _ in 0..count {
        let mut head = String::new();
        out.read_line(&mut head).map_err(|_| bad())?;
        let mut words = head.split_whitespace();
        let (Some(id), Some(kind), Some(size)) = (words.next(), words.next(), words.next().and_then(|s| s.parse::<u64>().ok())) else { return Err(bad()) };
        let mut body = (&mut out).take(size);
        if kind == "blob" && size <= 1024 {
            let mut bytes = Vec::new();
            body.read_to_end(&mut bytes).map_err(|_| bad())?;
            if let Some(p) = parse_pointer(&bytes) {
                let name = names.get(id).filter(|n| !n.is_empty()).map_or_else(|| p.oid.clone(), Clone::clone);
                found.push((p, name));
            }
        } else {
            std::io::copy(&mut body, &mut std::io::sink()).map_err(|_| bad())?;
        }
        out.read_exact(&mut [0u8]).map_err(|_| bad())?;
    }
    Ok(found)
}
