//! `link/file` (IMM-005, IMM-008, IMM-009): the bytes go into the host's spool. Small pictures are Immich's thumbnail and preview. The
//! "full" variant is Immich's full size only for a file it converts; for any other that address answers the file as it came, with its
//! location, so the preview is answered instead. A video is only linked. A key that may not do what a variant needs is answered with
//! [`LINK_FILE_FORBIDDEN`], so that the host can take another variant (EXT-433); every other failure is an internal error.
//!
//! `link/picture` (IMM-012) is the small picture of a row or a card: Immich's thumbnail, in the answer itself and never in the spool.

use crate::account::AccountConfig;
use crate::asset::{asset_of, Media};
use crate::card::read;
use crate::net::{file, Failure, Net};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{LinkFileAnswer, LinkPictureAnswer, LinkVariant, LINK_FILE_FORBIDDEN};

const VIEW: &str = "asset.view";
const DOWNLOAD: &str = "asset.download";

fn refused(words: impl Into<String>) -> RpcError {
    RpcError::new(INTERNAL_ERROR, words.into())
}

fn failed(failure: Failure) -> RpcError {
    let code = if matches!(failure, Failure::Forbidden(_)) { LINK_FILE_FORBIDDEN } else { INTERNAL_ERROR };
    RpcError::new(code, failure.words())
}

/// What one variant of an asset needs.
struct Wanted {
    /// what follows `assets/<id>/`
    tail: &'static str,
    permission: &'static str,
    /// the name of the file
    name: String,
    /// what Immich says about the file, only for the original
    sha1: Option<String>,
    size: Option<u64>,
}

impl Wanted {
    fn picture(tail: &'static str, permission: &'static str, name: String) -> Wanted {
        Wanted { tail, permission, name, sha1: None, size: None }
    }
}

fn wanted(net: &dyn Net, account: &AccountConfig, id: &str, variant: &LinkVariant) -> Result<Wanted, RpcError> {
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
        return Ok(Wanted::picture(tail, VIEW, name));
    }
    let asset = read(net, account, id).map_err(failed)?;
    if asset.media != Media::Picture {
        return Err(refused("Only a picture can be downloaded; a video is only linked."));
    }
    let name = asset.file_name();
    Ok(match variant {
        LinkVariant::Original => Wanted { sha1: asset.sha1_hex(), size: asset.size(), ..Wanted::picture("original", DOWNLOAD, name) },
        _ if asset.converted() => Wanted::picture("thumbnail?size=fullsize", VIEW, name),
        _ => Wanted::picture("thumbnail?size=preview", VIEW, name),
    })
}

pub fn run(net: &dyn Net, account: &AccountConfig, url: &str, variant: &LinkVariant) -> Result<LinkFileAnswer, RpcError> {
    let id = asset_of(&account.base, url).ok_or_else(|| refused("This address is not a page of a picture of this Immich."))?;
    let Wanted { tail, permission, name, sha1, size } = wanted(net, account, id, variant)?;
    let blob = file(net, &account.id, account.base.api(&format!("assets/{id}/{tail}")), permission).map_err(failed)?;
    Ok(LinkFileAnswer { blob, name, sha1, size })
}

/// The small picture of the asset at `url`: one `GET` of its thumbnail, without reading the asset.
pub fn picture(net: &dyn Net, account: &AccountConfig, url: &str) -> Result<LinkPictureAnswer, RpcError> {
    let id = asset_of(&account.base, url).ok_or_else(|| refused("This address is not a page of a picture of this Immich."))?;
    let data_base64 = crate::net::picture(net, &account.id, account.base.api(&format!("assets/{id}/thumbnail?size=thumbnail")), VIEW).map_err(failed)?;
    Ok(LinkPictureAnswer { data_base64 })
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
