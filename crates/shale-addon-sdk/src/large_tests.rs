//! The reader of a big answer on its own (EXT-110): what is wrong with a chunk or with the whole is an error, and the limit.

use crate::large::{read_large, LargeError};
use base64::Engine as _;
use sha2::{Digest, Sha256};
use shale_source_protocol::{HttpChunk, HttpRead, LargeBody};

const BODY: &[u8] = b"0123456789";

/// What the host announces for [`BODY`].
fn announced() -> LargeBody {
    LargeBody { handle: 7, size: BODY.len() as u64, sha256: Sha256::digest(BODY).iter().map(|b| format!("{b:02x}")).collect() }
}

fn chunk(bytes: &[u8], eof: bool) -> HttpChunk {
    HttpChunk { data_base64: base64::engine::general_purpose::STANDARD.encode(bytes), eof }
}

/// A host that answers with `chunks` in order, then fails; with the offsets it was asked for.
fn run(large: &LargeBody, limit: u64, chunks: Vec<HttpChunk>) -> (Result<Vec<u8>, LargeError>, Vec<u64>) {
    let mut chunks = chunks.into_iter();
    let mut asked = Vec::new();
    let got = read_large(large, limit, |read: &HttpRead| {
        assert_eq!(read.handle, 7);
        asked.push(read.offset);
        chunks.next().ok_or_else(|| "the answer is gone".to_string())
    });
    (got, asked)
}

fn words(got: Result<Vec<u8>, LargeError>) -> String {
    match got {
        Err(LargeError::Failed(words)) => words,
        other => panic!("{other:?}"),
    }
}

// spec: EXT-110
#[test]
fn ext_110_the_chunks_are_joined_and_an_answer_exactly_at_the_limit_is_taken() {
    // the break: in `read_large` write `>=` in the place of `large.size > limit`
    let (got, asked) = run(&announced(), 10, vec![chunk(&BODY[..4], false), chunk(&BODY[4..], true)]);
    assert_eq!((got.unwrap(), asked), (BODY.to_vec(), vec![0, 4]));
}

// spec: EXT-110, FRG-280
#[test]
fn ext_110_an_answer_one_byte_over_the_limit_is_let_go_by_asking_for_its_last_byte() {
    // the break: in `read_large` take out the `read` of the over-limit branch
    for chunks in [vec![chunk(b"9", true)], Vec::new()] {
        let (got, asked) = run(&announced(), 9, chunks);
        assert_eq!(got, Err(LargeError::OverLimit), "whatever the last byte gives, an error too");
        assert_eq!(asked, [9], "one read, of the last byte: the host drops the answer when its end was read");
    }
}

// spec: EXT-110
#[test]
fn ext_110_a_wrong_size_or_hash_is_an_error() {
    // the break: in `read_large` take out one half of the last check
    let longer = LargeBody { size: 11, ..announced() };
    assert!(words(run(&longer, 100, vec![chunk(BODY, true)]).0).contains("not what the host announced"));
    let other = LargeBody { sha256: "0".repeat(64), ..announced() };
    assert!(words(run(&other, 100, vec![chunk(BODY, true)]).0).contains("not what the host announced"));
}

// spec: EXT-110
#[test]
fn ext_110_a_chunk_that_is_missing_empty_too_long_or_no_base64_is_an_error() {
    // the break: in `read_large` take out the check of an empty chunk or of the length, or ignore the error of `read`
    assert_eq!(words(run(&announced(), 100, vec![chunk(&BODY[..4], false)]).0), "the answer is gone");
    let (got, asked) = run(&announced(), 100, vec![chunk(&BODY[..4], false), chunk(b"", false), chunk(&BODY[4..], true)]);
    assert!(words(got).contains("empty chunk"));
    assert_eq!(asked, [0, 4], "nothing is asked after it");
    let short = LargeBody { size: 4, ..announced() };
    assert!(words(run(&short, 100, vec![chunk(BODY, false)]).0).contains("longer than the host said"));
    let bad = HttpChunk { data_base64: "!!!!".into(), eof: true };
    assert_eq!(words(run(&announced(), 100, vec![bad]).0), "a chunk is not base64");
}
