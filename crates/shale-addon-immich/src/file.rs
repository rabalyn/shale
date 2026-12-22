//! `link/file` (IMM-005, IMM-008, IMM-009): the bytes go into the host's spool. Small pictures are Immich's thumbnail and preview. The
//! "full" variant is Immich's full size only for a file it converts; for any other that address answers the file as it came, with its
//! location, so the preview is answered instead. A video is only linked. A key that may not do what a variant needs is answered with
//! [`LINK_FILE_FORBIDDEN`], so that the host can take another variant (EXT-433); every other failure is an internal error.

use crate::account::AccountConfig;
use crate::asset::{asset_of, Media};
use crate::card::read;
use crate::net::{file, Failure, Net};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{LinkFileAnswer, LinkVariant, LINK_FILE_FORBIDDEN};

const VIEW: &str = "asset.view";
const DOWNLOAD: &str = "asset.download";

fn refused(words: impl Into<String>) -> RpcError {
    RpcError::new(INTERNAL_ERROR, words.into())
}

fn failed(failure: Failure) -> RpcError {
    let code = if matches!(failure, Failure::Forbidden(_)) { LINK_FILE_FORBIDDEN } else { INTERNAL_ERROR };
    RpcError::new(code, failure.words())
}

/// What follows `assets/<id>/`, the permission it needs and the name of the file.
fn wanted(net: &dyn Net, account: &AccountConfig, id: &str, variant: &LinkVariant) -> Result<(&'static str, &'static str, String), RpcError> {
    let small = match variant {
        LinkVariant::Thumb => Some("thumbnail?size=thumbnail"),
        LinkVariant::Preview => Some("thumbnail?size=preview"),
        LinkVariant::Full | LinkVariant::Original => None,
        LinkVariant::Other(_) => return Err(refused("Immich has no such variant of a picture.")),
    };
    if let Some(tail) = small {
        // a picture of the list or a card: its name is known from there, else it is read
        let name = match account.name_of(id) {
            Some(name) => name,
            None => read(net, account, id).map_err(failed)?.file_name(),
        };
        return Ok((tail, VIEW, name));
    }
    let asset = read(net, account, id).map_err(failed)?;
    if asset.media != Media::Picture {
        return Err(refused("Only a picture can be downloaded; a video is only linked."));
    }
    let (tail, permission) = match variant {
        LinkVariant::Original => ("original", DOWNLOAD),
        _ if asset.converted() => ("thumbnail?size=fullsize", VIEW),
        _ => ("thumbnail?size=preview", VIEW),
    };
    Ok((tail, permission, asset.file_name()))
}

pub fn run(net: &dyn Net, account: &AccountConfig, url: &str, variant: &LinkVariant) -> Result<LinkFileAnswer, RpcError> {
    let id = asset_of(&account.base, url).ok_or_else(|| refused("This address is not a page of a picture of this Immich."))?;
    let (tail, permission, name) = wanted(net, account, id, variant)?;
    let blob = file(net, &account.id, account.base.api(&format!("assets/{id}/{tail}")), permission).map_err(failed)?;
    Ok(LinkFileAnswer { blob, name })
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
