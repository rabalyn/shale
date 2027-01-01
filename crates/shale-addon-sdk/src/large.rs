//! A big answer the host kept for its add-on (feature `http-read`, EXT-110): read from the start in the host's chunks until `eof`, then
//! the size and the SHA-256 the host announced are checked, so a body that is cut or changed on the way is an error and never half an
//! answer. For every add-on that takes such answers (CalDAV, the forge, KitchenOwl).

use base64::Engine as _;
use sha2::{Digest, Sha256};
use shale_source_protocol::{HttpChunk, HttpRead, LargeBody};

/// Why a big answer was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LargeError {
    /// It is bigger than the add-on takes; only its last byte was asked for, so that the host lets it go.
    OverLimit,
    /// A chunk could not be read, or the whole is not what the host announced, in words.
    Failed(String),
}

fn failed(words: &str) -> LargeError {
    LargeError::Failed(words.to_string())
}

/// The whole body of `large`, at most `limit` bytes. `read` asks the host for one chunk (`http/read`); its error is the host's words.
pub fn read_large(large: &LargeBody, limit: u64, mut read: impl FnMut(&HttpRead) -> Result<HttpChunk, String>) -> Result<Vec<u8>, LargeError> {
    if large.size > limit {
        // the host drops an answer when its end was read (EXT-110): what this one read gives does not matter. `size` is at least 1
        let _ = read(&HttpRead { handle: large.handle, offset: large.size - 1 });
        return Err(LargeError::OverLimit);
    }
    let mut body: Vec<u8> = Vec::with_capacity(large.size as usize);
    loop {
        let chunk = read(&HttpRead { handle: large.handle, offset: body.len() as u64 }).map_err(LargeError::Failed)?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(chunk.data_base64.as_bytes()).map_err(|_| failed("a chunk is not base64"))?;
        if bytes.is_empty() && !chunk.eof {
            return Err(failed("the host sent an empty chunk before the end of the answer"));
        }
        body.extend_from_slice(&bytes);
        if body.len() as u64 > large.size {
            return Err(failed("the answer is longer than the host said"));
        }
        if chunk.eof {
            break;
        }
    }
    let hash: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
    if body.len() as u64 != large.size || hash != large.sha256 {
        return Err(failed("the answer is not what the host announced (size or hash)"));
    }
    Ok(body)
}
