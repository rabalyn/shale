//! Carries the protocol's lines (EXT-008): over any `Read + Write` (the stdio pipes of a helper), and over an
//! in-process pipe that moves exactly the same bytes, so a host and a source can talk inside one process.

use crate::framing::{read_message, write_message, FrameError, Message};
use std::io::{BufReader, Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};

/// One side of a connection: reads messages from `R` and writes them to `W`.
pub struct Endpoint<R: Read, W: Write> {
    reader: BufReader<R>,
    writer: W,
}

impl<R: Read, W: Write> Endpoint<R, W> {
    pub fn new(reader: R, writer: W) -> Endpoint<R, W> {
        Endpoint { reader: BufReader::new(reader), writer }
    }

    pub fn send(&mut self, message: &Message) -> Result<(), FrameError> {
        write_message(&mut self.writer, message)
    }

    /// The next message; `Ok(None)` once the other side has closed. A line that cannot be read is an error value and
    /// the next call goes on with the next line.
    pub fn recv(&mut self) -> Result<Option<Message>, FrameError> {
        read_message(&mut self.reader)
    }
}

/// The write end of an in-process pipe. Dropping it is the end of the stream for the reader.
pub struct PipeWriter(Sender<Vec<u8>>);

/// The read end of an in-process pipe.
pub struct PipeReader {
    rx: Receiver<Vec<u8>>,
    chunk: Vec<u8>,
    at: usize,
}

/// A byte pipe inside the process: what is written to the one end is read from the other, in order.
pub fn pipe() -> (PipeWriter, PipeReader) {
    let (tx, rx) = channel();
    (PipeWriter(tx), PipeReader { rx, chunk: Vec::new(), at: 0 })
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if !buf.is_empty() {
            self.0.send(buf.to_vec()).map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.at == self.chunk.len() {
            match self.rx.recv() {
                Ok(c) => {
                    self.chunk = c;
                    self.at = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.chunk.len() - self.at);
        buf[..n].copy_from_slice(&self.chunk[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// An endpoint over the in-process pipes.
pub type PipeEndpoint = Endpoint<PipeReader, PipeWriter>;

/// Two connected endpoints: what one sends the other receives, as the same JSON lines that stdio would carry.
pub fn in_process() -> (PipeEndpoint, PipeEndpoint) {
    let (a_to_b_w, a_to_b_r) = pipe();
    let (b_to_a_w, b_to_a_r) = pipe();
    (Endpoint::new(b_to_a_r, a_to_b_w), Endpoint::new(a_to_b_r, b_to_a_w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ext_008_the_in_process_pair_carries_messages_both_ways() {
        let (mut a, mut b) = in_process();
        a.send(&Message::request(1, "sync", json!({"x": 1}))).unwrap();
        assert_eq!(b.recv().unwrap(), Some(Message::request(1, "sync", json!({"x": 1}))));
        b.send(&Message::notification("changes", json!([]))).unwrap();
        assert_eq!(a.recv().unwrap(), Some(Message::notification("changes", json!([]))));
    }

    #[test]
    fn ext_008_the_pipe_carries_the_same_lines_as_stdio() {
        let (w, r) = pipe();
        let mut e = Endpoint::new(std::io::empty(), w);
        e.send(&Message::notification("n", json!(1))).unwrap();
        e.send(&Message::notification("n", json!(2))).unwrap();
        drop(e);
        let mut text = String::new();
        let mut r = r;
        r.read_to_string(&mut text).unwrap();
        let mut stdio = Vec::new();
        write_message(&mut stdio, &Message::notification("n", json!(1))).unwrap();
        write_message(&mut stdio, &Message::notification("n", json!(2))).unwrap();
        assert_eq!(text.as_bytes(), stdio.as_slice());
    }

    #[test]
    fn ext_008_a_closed_side_ends_the_stream_and_a_send_to_it_is_an_error_value() {
        let (mut a, b) = in_process();
        drop(b);
        assert!(matches!(a.send(&Message::notification("n", json!(1))), Err(FrameError::Io(_))));
        assert_eq!(a.recv().unwrap(), None);
    }

    #[test]
    fn ext_008_a_generic_endpoint_works_over_any_read_and_write() {
        let mut wire = Vec::new();
        Endpoint::new(std::io::empty(), &mut wire).send(&Message::request(7, "usage", json!(null))).unwrap();
        let mut e = Endpoint::new(wire.as_slice(), Vec::new());
        assert_eq!(e.recv().unwrap(), Some(Message::request(7, "usage", json!(null))));
        assert_eq!(e.recv().unwrap(), None);
    }

    #[test]
    fn ext_008_a_bad_line_is_an_error_and_the_next_one_still_arrives() {
        let (w, r) = pipe();
        let mut raw = w;
        raw.write_all(b"not json\n{\"jsonrpc\":\"2.0\",\"method\":\"ok\"}\n").unwrap();
        let mut e = Endpoint::new(r, Vec::new());
        assert!(matches!(e.recv(), Err(FrameError::InvalidJson(_))));
        assert_eq!(e.recv().unwrap(), Some(Message::notification("ok", serde_json::Value::Null)));
    }
}
