//! Whether an IMAP stream is in `IDLE` (SEC-078, ADR-0065 amendment of 2026-12-12): a client in `IDLE` says nothing for up
//! to 29 minutes (RFC 2177), so the relay's idle timeout would cut it. TLS ends in the host, so the relay sees the
//! extension's commands in plain text; this reads only those, line by line, and tells the relay when `<tag> IDLE` was
//! sent and `DONE` has not. The bytes of a command may arrive in any chunks, and the line kept is bounded.

/// The longest line that is looked at; a longer one is not a command that matters (`<tag> IDLE`) and is skipped to its end.
const MAX_LINE: usize = 128;

/// The state of the commands the extension sent.
#[derive(Default)]
pub struct IdleWatch {
    /// The start of the line that has not ended yet.
    line: Vec<u8>,
    /// The current line was longer than [`MAX_LINE`]: it is skipped to its end.
    skipping: bool,
    idling: bool,
}

impl IdleWatch {
    /// Whether the extension sent `IDLE` and has not sent `DONE`.
    pub fn idling(&self) -> bool {
        self.idling
    }

    /// Takes bytes the extension sent to the server.
    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if b != b'\n' {
                if self.skipping {
                    continue;
                }
                if self.line.len() >= MAX_LINE {
                    self.skipping = true;
                    self.line.clear();
                } else {
                    self.line.push(b);
                }
                continue;
            }
            let skipped = std::mem::take(&mut self.skipping);
            let line = std::mem::take(&mut self.line);
            if !skipped {
                self.complete(&line);
            }
        }
    }

    /// A line that ended with CRLF (what comes before the CR); a line without the CR is no command.
    fn complete(&mut self, line: &[u8]) {
        let Some(line) = line.strip_suffix(b"\r") else { return };
        if self.idling {
            self.idling = !line.eq_ignore_ascii_case(b"DONE");
            return;
        }
        let mut words = line.split(|&b| b == b' ');
        if let (Some(tag), Some(command), None) = (words.next(), words.next(), words.next()) {
            self.idling = !tag.is_empty() && command.eq_ignore_ascii_case(b"IDLE");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fed(chunks: &[&[u8]]) -> IdleWatch {
        let mut w = IdleWatch::default();
        for c in chunks {
            w.feed(c);
        }
        w
    }

    // spec: SEC-078
    #[test]
    fn sec_078_idle_starts_with_a_tag_and_idle_in_any_case_and_ends_with_done() {
        assert!(fed(&[b"a1 IDLE\r\n"]).idling());
        assert!(fed(&[b"A2 idle\r\n"]).idling());
        assert!(fed(&[b"a1 NOOP\r\na2 IdLe\r\n"]).idling());
        assert!(!fed(&[b"a1 IDLE\r\n", b"DONE\r\n"]).idling());
        assert!(!fed(&[b"a1 IDLE\r\ndOnE\r\n"]).idling());
        assert!(fed(&[b"a1 IDLE\r\n", b"done\r\n", b"a2 IDLE\r\n"]).idling(), "a second IDLE starts again");
        assert!(fed(&[b"a1 IDLE\r\n", b"NOOP\r\n"]).idling(), "only DONE ends it");
    }

    // spec: SEC-078
    #[test]
    fn sec_078_a_command_split_across_chunks_is_still_seen_and_other_lines_are_not_idle() {
        assert!(fed(&[b"a1 ID", b"LE", b"\r", b"\n"]).idling());
        assert!(fed(&[b"a", b"1 IDLE\r\n"]).idling());
        assert!(!fed(&[b"a1 IDLE\r\n", b"DO", b"NE", b"\r\n"]).idling());
        for not_idle in [&b"a1 IDLE\n"[..], b"IDLE\r\n", b"a1 IDLE now\r\n", b"a1  IDLE\r\n", b"a1 SELECT IDLE\r\n", b"a1 IDLEX\r\n", b"a1 IDLE"] {
            assert!(!fed(&[not_idle]).idling(), "{:?}", String::from_utf8_lossy(not_idle));
        }
    }

    // spec: SEC-078
    #[test]
    fn sec_078_the_line_kept_is_bounded_and_a_long_line_is_skipped_to_its_end() {
        let mut w = IdleWatch::default();
        for _ in 0..1000 {
            w.feed(&[b'x'; 1000]);
            assert!(w.line.len() <= MAX_LINE);
        }
        w.feed(b" IDLE\r\n");
        assert!(!w.idling(), "the long line is no IDLE");
        w.feed(b"a1 IDLE\r\n");
        assert!(w.idling(), "the next line is looked at again");
    }
}
