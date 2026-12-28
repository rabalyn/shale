//! Many files of one batch answer by one run of curl (SYNC-250): which of them go together, and what the result lines of
//! the run say. In doubt a file is not done, and it is then asked for on its own.

use super::batch;
use crate::http_curl::{Origin, Tally, RESULT_MARK};

/// The most files of one run: the most one batch answer has.
pub(super) const MAX_FILES: usize = batch::MAX_OBJECTS;
/// The most bytes of files of one run. curl gives its results as the files end, and a run that is stopped can lose them: this
/// bounds what is then moved again, and what a server can make curl write before the files are checked.
pub(super) const MAX_BYTES: u64 = 64 << 20;

/// The runs of curl for `files` (the server and the size of each): their positions, in order, one server a run, within
/// [`MAX_FILES`] and [`MAX_BYTES`]. A file that is bigger than a run, or alone in one, is left out: it goes on its own.
pub(super) fn split(files: &[(&Origin, u64)]) -> Vec<Vec<usize>> {
    let mut groups: Vec<(&Origin, u64, Vec<usize>)> = Vec::new();
    for (at, &(origin, size)) in files.iter().enumerate() {
        if size > MAX_BYTES {
            continue;
        }
        match groups.iter_mut().rev().find(|group| group.0 == origin) {
            Some(group) if group.2.len() < MAX_FILES && group.1 + size <= MAX_BYTES => {
                group.1 += size;
                group.2.push(at);
            }
            _ => groups.push((origin, size, vec![at])),
        }
    }
    groups.into_iter().map(|group| group.2).filter(|files| files.len() > 1).collect()
}

/// What `out` says of the files of a run, `sizes` in the order of the run. A file is done only with one whole line of its
/// own, curl's exit code 0 for it, a status of success and all of its bytes moved (`upload`: sent, else received).
pub(super) fn results(out: &[u8], sizes: &[u64], upload: bool) -> Tally {
    let mut lines = vec![0u32; sizes.len()];
    let mut tally = Tally { done: vec![false; sizes.len()], sent: 0, received: 0 };
    for line in String::from_utf8_lossy(out).split_inclusive('\n') {
        // a line with no end was cut off
        let Some(fields) = line.strip_suffix('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).and_then(|l| l.strip_prefix(RESULT_MARK)) else { continue };
        let numbers: Option<Vec<u64>> = fields.split(' ').map(|field| field.parse().ok()).collect();
        let Some(&[group, number, status, exit, down, up]) = numbers.as_deref() else { continue };
        let Some(at) = usize::try_from(number).ok().filter(|&at| group == number && at < sizes.len()) else { continue };
        lines[at] = lines[at].saturating_add(1);
        tally.sent = tally.sent.saturating_add(up);
        tally.received = tally.received.saturating_add(down);
        let moved = if upload { up } else { down };
        tally.done[at] = lines[at] == 1 && exit == 0 && (200..=299).contains(&status) && moved == sizes[at];
    }
    tally
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(out: &str) -> Vec<bool> {
        results(out.as_bytes(), &[5, 7], false).done
    }

    // spec: SYNC-250
    #[test]
    fn sync_250_a_file_is_done_only_with_its_own_line_of_success() {
        let good = "\n__SHALE__0 0 200 0 5 0\n\n__SHALE__1 1 206 0 7 0\n";
        assert_eq!(done(good), [true, true]);
        assert_eq!(done(&good.replace('\n', "\r\n")), [true, true], "curl on Windows ends lines with CR LF");
        let tally = results(good.as_bytes(), &[5, 7], false);
        assert_eq!((tally.sent, tally.received), (0, 12));
        for bad in [
            "",
            "\n__SHALE__0 0 200 0 5 0",
            "__SHALE__0 0 200 18 5 0\n",
            "__SHALE__0 0 302 0 5 0\n",
            "__SHALE__0 0 401 0 5 0\n",
            "__SHALE__0 0 000 7 5 0\n",
            "__SHALE__0 0 200 0 4 0\n",
            "__SHALE__0 0 200 0 5\n",
            "__SHALE__0 0 200 0 5 0 1\n",
            "__SHALE__0 0 200 0 -5 0\n",
            "__SHALE__1 0 200 0 5 0\n",
            "__SHALE__2 2 200 0 5 0\n",
            "0 0 200 0 5 0\n",
            "x__SHALE__0 0 200 0 5 0\n",
            "__SHALE__0 0 200 0 5 0\n__SHALE__0 0 200 0 5 0\n",
            "__SHALE__0 0 500 0 5 0\n__SHALE__0 0 200 0 5 0\n",
            "__SHALE__0 0 200 0 5 0\n__SHALE__0 0 200 0 5 0\n__SHALE__0 0 200 0 5 0\n",
        ] {
            assert_eq!(done(bad), [false, false], "{bad:?}");
        }
        // an upload is done when all of it went
        assert_eq!(results(b"__SHALE__0 0 200 0 0 5\n__SHALE__1 1 200 0 0 3\n", &[5, 7], true).done, [true, false]);
    }

    // spec: SYNC-250
    #[test]
    fn sync_250_files_are_grouped_by_server_count_and_bytes() {
        let [a, b] = ["https://a.example/x", "https://a.example:8443/x"].map(|u| Origin::parse(u).unwrap());
        assert_eq!(split(&[(&a, 1), (&b, 1), (&a, 1), (&b, 1)]), [vec![0, 2], vec![1, 3]]);
        let many: Vec<(&Origin, u64)> = (0..MAX_FILES + 2).map(|_| (&a, 1)).collect();
        assert_eq!(split(&many).iter().map(Vec::len).collect::<Vec<_>>(), [MAX_FILES, 2]);
        let half = MAX_BYTES / 2;
        assert_eq!(split(&[(&a, half), (&a, half), (&a, 1), (&a, 1)]), [vec![0, 1], vec![2, 3]]);
        // a file above the limit goes on its own and does not end the run of the others; so does one that is alone
        assert_eq!(split(&[(&a, 1), (&a, MAX_BYTES + 1), (&a, 1)]), [vec![0, 2]]);
        assert!(split(&[(&a, MAX_BYTES + 1), (&a, MAX_BYTES + 1)]).is_empty());
        assert!(split(&[(&a, 1), (&b, 1)]).is_empty());
        assert!(split(&[]).is_empty());
    }
}
