use super::*;
use std::sync::mpsc::Receiver;

/// A pipe to the host that is gone, or one that takes everything.
struct To(bool);

impl Write for To {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0 {
            Ok(bytes.len())
        } else {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn ask(out: &Outbox) -> Receiver<Answer> {
    let (tx, rx) = channel();
    out.request_with(methods::DEVICE_STATE, json!({}), move |answer| {
        let _ = tx.send(answer);
    });
    rx
}

// spec: EXT-251
// `try_recv`: the answer is there when the call returns, or nobody will ever give it
#[test]
fn ext_251_a_request_after_the_host_closed_fails_at_once() {
    let out = Outbox::new(Box::new(To(true)));
    let waiting = ask(&out);
    assert!(waiting.try_recv().is_err(), "it waits while the host is there");
    out.close();
    for rx in [waiting, ask(&out)] {
        let e = rx.try_recv().expect("answered").unwrap_err();
        assert!(e.message.contains("closed"), "{e}");
    }
    assert_eq!(out.pending_count(), 0);
}

// spec: EXT-251
#[test]
fn ext_251_a_request_that_cannot_be_written_fails_at_once() {
    let out = Outbox::new(Box::new(To(false)));
    let e = ask(&out).try_recv().expect("answered").unwrap_err();
    assert!(e.message.contains("closed"), "{e}");
    assert_eq!(out.pending_count(), 0);
}
