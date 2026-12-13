//! Whether an IMAP stream is really in `IDLE` (SEC-078, ADR-0065 amendment 4 of 2026-12-13): a client in `IDLE` says
//! nothing for up to 29 minutes (RFC 2177), so the relay's idle timeout would cut it. TLS ends in the host, so the relay
//! sees the plain text both ways; this reads both directions, line by line, and tells the relay when a stream may be
//! exempt from the idle timeout. An add-on that only writes `<tag> IDLE` gets nothing: the server must answer with its
//! continuation (`+ …`) first.
//!
//! The states: `Quiet` (no exemption) -> the extension wrote `<tag> IDLE` -> `Asked` -> the server's next line starts
//! with `+` -> `Idling` (exempt, for at most [`IDLE_MAX`] from the continuation). Any other next server line ends
//! `Asked`. In `Idling` the extension may send only `DONE\r\n` (anything else ends it at once), and the server's tagged
//! reply to the IDLE tag ends it. A server literal (`{n}` at the end of a line) is skipped by its count, not read as
//! lines. Everything is bounded: a line keeps at most [`MAX_LINE`] bytes of its start (and a few of its end, for the
//! literal), the rest is skipped to its end, and a literal count over 2^31 or not digits is a broken line (no exemption).

use std::time::Duration;

/// The longest start of a line that is looked at; the rest of a longer line is skipped to its end.
const MAX_LINE: usize = 128;
/// How much of a line's end is kept to find a literal (`{2147483648+}`, up to 16 digits and the CR fit).
const TAIL: usize = 24;
/// The biggest literal count that is believed.
const MAX_LITERAL: u64 = 1 << 31;
/// What the extension may send in `IDLE`.
const DONE: &[u8] = b"DONE\r\n";

/// One `IDLE` lasts at most this long from the server's continuation (RFC 2177 asks a client to re-issue `IDLE` at
/// least every 29 minutes).
pub const IDLE_MAX: Duration = Duration::from_secs(30 * 60);

/// Which limit of a stream has run out.
#[derive(Debug, PartialEq, Eq)]
pub enum Expired {
    /// Nothing moved for the idle timeout (and the stream is not in `IDLE`).
    Quiet,
    /// The stream is in `IDLE` for longer than [`IDLE_MAX`].
    IdleTooLong,
}

enum Phase {
    Quiet,
    /// The extension wrote `<tag> IDLE`; the server's next line says whether it agrees.
    Asked(Vec<u8>),
    Idling {
        tag: Vec<u8>,
        /// The clock's reading at the continuation.
        since: Duration,
        /// How many bytes of `DONE\r\n` the extension has sent.
        done: usize,
    },
}

/// A line being collected, in one direction.
#[derive(Default)]
struct Lines {
    head: Vec<u8>,
    /// Bytes of the line did not fit in `head`.
    cut: bool,
    tail: Vec<u8>,
}

/// A line that ended with LF.
struct Line {
    /// The start of the line, without the CR when the whole line is here.
    head: Vec<u8>,
    cut: bool,
    /// The end of the line, without the CR.
    tail: Vec<u8>,
    /// The line ended with CRLF.
    crlf: bool,
}

impl Lines {
    fn push(&mut self, b: u8) -> Option<Line> {
        if b != b'\n' {
            if self.head.len() < MAX_LINE {
                self.head.push(b);
            } else {
                self.cut = true;
            }
            if self.tail.len() == TAIL {
                self.tail.remove(0);
            }
            self.tail.push(b);
            return None;
        }
        let mut line = Line { head: std::mem::take(&mut self.head), cut: std::mem::take(&mut self.cut), tail: std::mem::take(&mut self.tail), crlf: false };
        line.crlf = line.tail.last() == Some(&b'\r');
        if line.crlf {
            line.tail.pop();
            if !line.cut {
                line.head.pop();
            }
        }
        Some(line)
    }
}

/// The bytes of a literal that follow a line (`{n}` or `{n+}` at its end); an error when the count is broken.
fn literal(line: &Line) -> Result<u64, ()> {
    let Some(inner) = line.tail.strip_suffix(b"}") else { return Ok(0) };
    let Some(open) = inner.iter().rposition(|&b| b == b'{') else { return Ok(0) };
    let digits = &inner[open + 1..];
    let digits = digits.strip_suffix(b"+").unwrap_or(digits);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(());
    }
    let n = std::str::from_utf8(digits).ok().and_then(|s| s.parse::<u64>().ok()).ok_or(())?;
    if n > MAX_LITERAL {
        return Err(());
    }
    Ok(n)
}

/// What the two directions of one `imap` stream have said, as far as `IDLE` goes.
pub struct IdleWatch {
    phase: Phase,
    from_extension: Lines,
    from_server: Lines,
    /// Bytes of a server literal still to skip.
    skip: u64,
}

impl Default for IdleWatch {
    fn default() -> Self {
        IdleWatch { phase: Phase::Quiet, from_extension: Lines::default(), from_server: Lines::default(), skip: 0 }
    }
}

impl IdleWatch {
    /// Takes bytes the extension sent to the server.
    pub fn client(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if let Phase::Idling { done, .. } = &mut self.phase {
                if b.eq_ignore_ascii_case(&DONE[*done]) {
                    *done += 1;
                    if *done == DONE.len() {
                        self.phase = Phase::Quiet;
                    }
                    continue;
                }
            }
            // any other byte ends `IDLE`, and a byte before the server answered ends the question
            self.phase = Phase::Quiet;
            if let Some(line) = self.from_extension.push(b) {
                self.command(&line);
            }
        }
    }

    /// A line of the extension, read while nothing is asked: `<tag> IDLE` and nothing else.
    fn command(&mut self, line: &Line) {
        if !line.crlf || line.cut {
            return;
        }
        let mut words = line.head.split(|&b| b == b' ');
        if let (Some(tag), Some(command), None) = (words.next(), words.next(), words.next()) {
            if !tag.is_empty() && command.eq_ignore_ascii_case(b"IDLE") {
                self.phase = Phase::Asked(tag.to_vec());
            }
        }
    }

    /// Takes bytes the server sent, `now` being the clock's reading.
    pub fn server(&mut self, bytes: &[u8], now: Duration) {
        let mut i = 0;
        while i < bytes.len() {
            if self.skip > 0 {
                let n = usize::try_from(self.skip).unwrap_or(usize::MAX).min(bytes.len() - i);
                self.skip -= n as u64;
                i += n;
                continue;
            }
            if let Some(line) = self.from_server.push(bytes[i]) {
                self.reply(&line, now);
            }
            i += 1;
        }
    }

    /// A line of the server.
    fn reply(&mut self, line: &Line, now: Duration) {
        let Ok(skip) = literal(line) else {
            self.phase = Phase::Quiet;
            return;
        };
        self.skip = skip;
        self.phase = match std::mem::replace(&mut self.phase, Phase::Quiet) {
            Phase::Asked(tag) if line.crlf && line.head.starts_with(b"+") => Phase::Idling { tag, since: now, done: 0 },
            Phase::Idling { tag, .. } if line.head.starts_with(&tag) && line.head.get(tag.len()) == Some(&b' ') => Phase::Quiet,
            other @ Phase::Idling { .. } => other,
            _ => Phase::Quiet,
        };
    }

    /// The limit that has run out at `now`, if any: the idle timeout `idle` after the last bytes in either direction at
    /// `last_move`, or, in `IDLE`, [`IDLE_MAX`] after the continuation (which is no idle timeout).
    pub fn expired(&self, now: Duration, last_move: Duration, idle: Duration, max: Duration) -> Option<Expired> {
        match &self.phase {
            Phase::Idling { since, .. } => (now.saturating_sub(*since) >= max).then_some(Expired::IdleTooLong),
            _ => (now.saturating_sub(last_move) >= idle).then_some(Expired::Quiet),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Duration = Duration::ZERO;

    impl IdleWatch {
        fn idling(&self) -> bool {
            matches!(self.phase, Phase::Idling { .. })
        }
    }

    /// A watch after the extension wrote `a1 IDLE` and the server said `reply`.
    fn asked(reply: &[u8]) -> IdleWatch {
        let mut w = IdleWatch::default();
        w.client(b"a1 IDLE\r\n");
        w.server(reply, T0);
        w
    }

    fn idling() -> IdleWatch {
        let w = asked(b"+ idling\r\n");
        assert!(w.idling());
        w
    }

    // spec: SEC-078
    #[test]
    fn sec_078_idle_starts_only_with_the_servers_continuation_after_the_tag_and_idle() {
        assert!(idling().idling());
        assert!(asked(b"+\r\n").idling(), "a bare continuation counts");
        let mut w = IdleWatch::default();
        w.client(b"A2 idle\r\n");
        w.server(b"+ go\r\n", T0);
        assert!(w.idling(), "any case");
        let mut w = IdleWatch::default();
        w.server(b"+ idling\r\n", T0);
        assert!(!w.idling(), "a continuation nobody asked for");
        for reply in [&b"a1 NO not now\r\n"[..], b"a1 BAD no\r\n", b"* OK hello\r\n", b"+ idling\n", b"x+ idling\r\n"] {
            assert!(!asked(reply).idling(), "{:?}", String::from_utf8_lossy(reply));
        }
        let mut w = asked(b"a1 NO x\r\n");
        w.server(b"+ idling\r\n", T0);
        assert!(!w.idling(), "only the next line counts");
        let mut w = IdleWatch::default();
        w.client(b"a1 IDLE\r\n");
        w.client(b"x");
        w.server(b"+ idling\r\n", T0);
        assert!(!w.idling(), "the extension went on before the server answered");
    }

    // spec: SEC-078
    #[test]
    fn sec_078_only_a_tag_and_idle_alone_on_a_crlf_line_asks_for_idle() {
        for not_idle in [&b"a1 IDLE\n"[..], b"IDLE\r\n", b"a1 IDLE now\r\n", b"a1  IDLE\r\n", b"a1 SELECT IDLE\r\n", b"a1 IDLEX\r\n", b"a1 IDLE"] {
            let mut w = IdleWatch::default();
            w.client(not_idle);
            w.server(b"+ idling\r\n", T0);
            assert!(!w.idling(), "{:?}", String::from_utf8_lossy(not_idle));
        }
        let mut w = IdleWatch::default();
        w.client(b"a1 NOOP\r\na2 IdLe\r\n");
        w.server(b"+ idling\r\n", T0);
        assert!(w.idling());
    }

    // spec: SEC-078
    #[test]
    fn sec_078_in_idle_only_done_is_allowed_and_ends_it_and_any_other_byte_ends_it_at_once() {
        let mut w = idling();
        w.client(b"dOnE\r\n");
        assert!(!w.idling());
        let mut w = idling();
        w.client(b"DON");
        assert!(w.idling());
        w.client(b"E\r\n");
        assert!(!w.idling(), "DONE in pieces");
        for other in [&b"NOOP\r\n"[..], b"x", b"\r\n", b"DONEX", b"DONE\n", b" DONE\r\n"] {
            let mut w = idling();
            w.client(other);
            assert!(!w.idling(), "{:?}", String::from_utf8_lossy(other));
        }
        let mut w = idling();
        w.client(b"DONE\r\n");
        w.server(b"+ idling\r\n", T0);
        assert!(!w.idling(), "a new IDLE needs a new IDLE command");
        w.client(b"a2 IDLE\r\n");
        w.server(b"+ idling\r\n", T0);
        assert!(w.idling());
    }

    // spec: SEC-078
    #[test]
    fn sec_078_the_servers_tagged_reply_ends_idle_but_untagged_lines_and_other_tags_do_not() {
        let mut w = idling();
        w.server(b"* 3 EXISTS\r\n* 1 RECENT\r\n", T0);
        assert!(w.idling());
        w.server(b"a10 OK x\r\na1x OK x\r\n+ more\r\n", T0);
        assert!(w.idling(), "another tag, a longer tag, a continuation");
        w.server(b"a1 OK IDLE terminated\r\n", T0);
        assert!(!w.idling());
        let mut w = idling();
        w.server(b"a1 BAD no\r\n", T0);
        assert!(!w.idling());
    }

    // spec: SEC-078
    #[test]
    fn sec_078_a_server_literal_is_skipped_by_its_length_and_does_not_start_or_end_idle() {
        let lit = b"\r\na1 OK fake\r\n+ x\r\n* 2 EXISTS\r\n";
        for open in [format!("* 1 FETCH (BODY[] {{{}}}\r\n", lit.len()), format!("* 1 FETCH (BODY[] {{{}+}}\r\n", lit.len())] {
            let mut w = idling();
            w.server(open.as_bytes(), T0);
            w.server(lit, T0);
            w.server(b")\r\n", T0);
            assert!(w.idling(), "{open}");
            w.server(b"a1 OK done\r\n", T0);
            assert!(!w.idling(), "the line after the literal is read again");
        }
        // a literal between the question and an answer: the "+ " inside is no continuation
        let mut w = IdleWatch::default();
        w.client(b"a1 IDLE\r\n");
        w.server(b"* 1 FETCH (BODY[] {5}\r\n+ ok\r", T0);
        w.server(b"\n)\r\n", T0);
        assert!(!w.idling());
        // a literal of zero length and a count in pieces
        let mut w = idling();
        for piece in [&b"* 1 FETCH {"[..], b"0}", b"\r", b"\n", b"* 2 EXISTS\r\n"] {
            w.server(piece, T0);
        }
        assert!(w.idling());
        let mut w = idling();
        w.server(b"* 1 FETCH {4}\r\na1 ", T0);
        w.server(b"OK\r\n", T0);
        assert!(w.idling(), "the literal's bytes may come in other chunks than its line");
    }

    // spec: SEC-078
    #[test]
    fn sec_078_a_broken_literal_count_ends_the_exemption() {
        for broken in ["* 1 FETCH {2147483649}\r\n", "* 1 FETCH {abc}\r\n", "* 1 FETCH {}\r\n", "* 1 FETCH {+}\r\n", "* 1 FETCH {-5}\r\n", "* 1 FETCH {99999999999999}\r\n"] {
            let mut w = idling();
            w.server(broken.as_bytes(), T0);
            assert!(!w.idling(), "{broken}");
        }
        let mut w = idling();
        w.server(b"* 1 FETCH {2147483648}\r\n", T0);
        assert!(w.idling(), "2^31 itself is believed");
        assert!(!matches!(w.skip, 0));
    }

    // spec: SEC-078
    #[test]
    fn sec_078_both_directions_work_in_any_chunks() {
        let mut w = IdleWatch::default();
        for piece in [&b"a1 ID"[..], b"LE", b"\r", b"\n"] {
            w.client(piece);
        }
        for piece in [&b"+ id"[..], b"ling\r", b"\n"] {
            w.server(piece, T0);
        }
        assert!(w.idling());
        for piece in [&b"DO"[..], b"NE", b"\r\n"] {
            w.client(piece);
        }
        assert!(!w.idling());
    }

    // spec: SEC-078
    #[test]
    fn sec_078_the_line_kept_is_bounded_in_both_directions_and_a_long_line_is_skipped_to_its_end() {
        let mut w = IdleWatch::default();
        for _ in 0..1000 {
            w.client(&[b'x'; 1000]);
            w.server(&[b'y'; 1000], T0);
            assert!(w.from_extension.head.len() <= MAX_LINE && w.from_extension.tail.len() <= TAIL);
            assert!(w.from_server.head.len() <= MAX_LINE && w.from_server.tail.len() <= TAIL);
        }
        w.client(b" IDLE\r\n");
        w.server(b"+ idling\r\n", T0);
        assert!(!w.idling(), "the long line is no IDLE command");
        w.client(b"a1 IDLE\r\n");
        w.server(&[b'+'; 5000], T0);
        w.server(b"\r\n", T0);
        assert!(w.idling(), "a long continuation line is still a continuation, and the next line is looked at again");
        // a literal marker at the end of a long server line is still found
        let mut long = vec![b'z'; 500];
        long.extend_from_slice(b" {3}\r\n+ x");
        let mut w = idling();
        w.server(&long, T0);
        assert!(w.idling() && w.skip == 0, "the literal was skipped");
        w.server(b"\r\na1 OK\r\n", T0);
        assert!(!w.idling());
    }

    // spec: SEC-078
    #[test]
    fn sec_078_the_limit_is_the_idle_timeout_from_the_last_bytes_or_30_minutes_from_the_continuation_in_idle() {
        let s = Duration::from_secs;
        let (idle, max) = (s(120), s(1800));
        let w = IdleWatch::default();
        assert_eq!(w.expired(s(119), T0, idle, max), None);
        assert_eq!(w.expired(s(120), T0, idle, max), Some(Expired::Quiet));
        assert_eq!(w.expired(s(220), s(100), idle, max), Some(Expired::Quiet));
        let mut w = IdleWatch::default();
        w.client(b"a1 IDLE\r\n");
        assert_eq!(w.expired(s(120), T0, idle, max), Some(Expired::Quiet), "asked, not answered");
        w.server(b"+ idling\r\n", s(10));
        assert_eq!(w.expired(s(1000), s(10), idle, max), None, "exempt in IDLE");
        assert_eq!(w.expired(s(1809), s(1700), idle, max), None, "traffic does not move the cap");
        assert_eq!(w.expired(s(1810), s(1809), idle, max), Some(Expired::IdleTooLong));
    }
}
