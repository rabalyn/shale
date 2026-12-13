//! Media files of a chat, read within a byte cap **while they stream in** (SEC-059 (b), SEC-B14).
//!
//! The Matrix SDK downloads a media file into one `Vec` before it hands it over (`response.bytes()`), so a
//! hostile homeserver or sender could make Shale buffer a body of any length before any check of the size.
//! The SDK has no size limit in its request configuration, but it lets a client replace the code that
//! fetches media (`MediaFetcher`). [`CappedFetcher`] is that replacement: it builds the same request as the SDK
//! (the authenticated media endpoint when the server has it, else the old one; a file, or a thumbnail), sends it
//! with the client's own HTTP client and reads the body in chunks. It refuses at once when `Content-Length`
//! is above the cap, and stops (the connection is dropped) when the bytes that came pass it, whatever the
//! headers said. An encrypted file is decrypted only after its ciphertext passed the cap.
//!
//! The cap of a call is given with [`get`]; a fetch that comes from inside the SDK, with no cap given (an avatar
//! from the timeline, say), is held to `limits::MAX_CHAT_MEDIA_BYTES` (32 MB). That is the limit for **loading and
//! showing** a chat file; it is a different limit from the one for **sending** an attachment
//! (`MAX_CHAT_ATTACHMENT_BYTES`, 25 MB), and the two are not merged. Thumbnails and avatars are fetched through the
//! same fetcher, so they have the same cap. A file that the SDK gives from its own cache is checked against the cap
//! of the current request too (see [`scoped`]).

use crate::limits::MAX_CHAT_MEDIA_BYTES;
use matrix_sdk::media::{MediaFetcher, MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::api::auth_scheme::SendAccessToken;
use matrix_sdk::ruma::api::client::authenticated_media;
use matrix_sdk::ruma::api::{Metadata, OutgoingRequestExt};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::{BoxFuture, Client, Error};
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

tokio::task_local! {
    /// The most bytes of the file that the current fetch may read.
    static CAP: u64;
    /// The time limits of the current fetch (a test sets short ones).
    static LIMITS: Limits;
}

/// How long a fetch may take.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    /// The longest wait for the answer's head, and between two pieces of its body. The SDK's own default
    /// timeout for a request is 30 s (`DEFAULT_REQUEST_TIMEOUT`); a stall is judged the same.
    pub idle: Duration,
    /// The whole fetch may take this long, plus the time the cap needs at `floor_rate`. The SDK's own media
    /// download has no total limit at all (it sets `Duration::MAX`, as the link and the size are unknown), so
    /// this one is generous: a file within the cap on a slow but steady link (64 KiB/s, below any usable
    /// connection) still finishes, and only a body that trickles in slower than that is stopped.
    pub base: Duration,
    /// Bytes per second that a fetch must reach on average (see `base`).
    pub floor_rate: u64,
}

impl Limits {
    const DEFAULT: Limits = Limits { idle: Duration::from_secs(30), base: Duration::from_secs(60), floor_rate: 64 * 1024 };

    fn overall(&self, cap: u64) -> Duration {
        self.base + Duration::from_secs(cap / self.floor_rate.max(1))
    }
}

/// What the person reads when a file is over the cap.
pub(super) const TOO_LARGE: &str = "The file is too large to open here.";

/// Why a fetch stopped on its own.
#[derive(Debug)]
enum Stop {
    TooLarge,
    Status(u16),
    /// the access token ran out and cannot be renewed (no refresh token, or the server refused it)
    SignedOut,
    Net(String),
    /// the server stalled, or the fetch took longer than its limit
    Timeout,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stop::TooLarge => f.write_str(TOO_LARGE),
            Stop::Status(code) => write!(f, "the server answered {code}"),
            Stop::SignedOut => f.write_str("the sign-in has expired; sign in again"),
            Stop::Net(why) => f.write_str(why),
            Stop::Timeout => f.write_str("the server took too long to send the file"),
        }
    }
}

impl std::error::Error for Stop {}

fn net(e: impl fmt::Display) -> Stop {
    Stop::Net(e.to_string())
}

/// Read the body of an answer in chunks: at once `TooLarge` when its `Content-Length` is above `cap`, and
/// `TooLarge` as soon as the running total passes `cap`, whatever the headers said. The rest is not read: the
/// answer is dropped, which closes the connection.
async fn read_capped(mut response: matrix_sdk::reqwest::Response, cap: u64, idle: Duration) -> Result<Vec<u8>, Stop> {
    let status = response.status();
    if !status.is_success() {
        return Err(Stop::Status(status.as_u16()));
    }
    let claimed = response.content_length();
    if claimed.is_some_and(|n| n > cap) {
        return Err(Stop::TooLarge);
    }
    // a claimed length only sizes the first allocation, and never above one MiB
    let mut body = Vec::with_capacity(usize::try_from(claimed.unwrap_or(0).min(cap).min(1 << 20)).unwrap_or(0));
    while let Some(chunk) = tokio::time::timeout(idle, response.chunk()).await.map_err(|_| Stop::Timeout)?.map_err(net)? {
        if (body.len() as u64).saturating_add(chunk.len() as u64) > cap {
            return Err(Stop::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The request of a file or a thumbnail at the server's older, unauthenticated media endpoint (the one the SDK
/// uses for a server below Matrix 1.11), written out here because the SDK's types for it are deprecated.
fn legacy_request(client: &Client, request: &MediaRequestParameters) -> Result<matrix_sdk::reqwest::RequestBuilder, Stop> {
    let uri = match &request.source {
        MediaSource::Encrypted(file) => &file.url,
        MediaSource::Plain(uri) => uri,
    };
    let (server, media_id) = uri.parts().map_err(net)?;
    let base = client.homeserver();
    let mut url = base.clone();
    let thumbnail = match &request.format {
        MediaFormat::Thumbnail(s) if matches!(request.source, MediaSource::Plain(_)) => Some(s),
        _ => None,
    };
    url.path_segments_mut().map_err(|()| net("the homeserver address cannot hold a path"))?.pop_if_empty().extend(["_matrix", "media", "v3", if thumbnail.is_some() { "thumbnail" } else { "download" }, server.as_str(), media_id]);
    if let Some(s) = thumbnail {
        url.query_pairs_mut().append_pair("width", &s.width.to_string()).append_pair("height", &s.height.to_string()).append_pair("method", s.method.as_str()).append_pair("animated", &s.animated.to_string());
    }
    let mut builder = client.http_client().raw().get(url);
    if let Some(token) = client.access_token() {
        builder = builder.bearer_auth(token);
    }
    Ok(builder)
}

/// The bytes of a file as they are on the server (the ciphertext of an encrypted file), at most `cap`.
async fn download(client: &Client, request: &MediaRequestParameters, cap: u64, limits: Limits) -> Result<Vec<u8>, Stop> {
    tokio::time::timeout(limits.overall(cap), async {
        let versions = client.supported_versions().await.map_err(net)?;
        let mut response = send(client, request, versions.clone(), limits.idle).await?;
        // The access token ran out (a session with a refresh token): refresh it once, as the SDK does for its own
        // requests (the refresh of concurrent fetches is one: the SDK holds a lock), and ask once more. Never more.
        if response.status() == matrix_sdk::reqwest::StatusCode::UNAUTHORIZED && is_unknown_token(&mut response, limits.idle).await {
            // The SDK retries a refresh that failed on the server or the network again and again, so it is bounded
            // here by the time a single answer may take.
            match tokio::time::timeout(limits.idle, client.refresh_access_token()).await {
                Ok(done) => done.map_err(|e| refresh_stop(&e))?,
                Err(_) => return Err(Stop::Net("the sign-in could not be renewed: the server did not answer in time".to_string())),
            }
            response = send(client, request, versions, limits.idle).await?;
        }
        read_capped(response, cap, limits.idle).await
    })
    .await
    .map_err(|_| Stop::Timeout)?
}

/// Why a refresh of the access token failed. Only a sign-in that really cannot be renewed is `SignedOut`: there
/// is no refresh token, or the server answered 401 `M_UNKNOWN_TOKEN` to the one it was given (the same test as
/// the SDK's own `session_rejection`). A network failure, a server error and the like keep their own reason, so
/// the person reads what happened and is not told to sign in again. (Shale signs in with the Matrix login only,
/// so an OAuth refresh error is one of those too.)
fn refresh_stop(error: &matrix_sdk::RefreshTokenError) -> Stop {
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk::RefreshTokenError;
    match error {
        RefreshTokenError::RefreshTokenRequired => Stop::SignedOut,
        RefreshTokenError::MatrixAuth(e) if e.as_client_api_error().is_some_and(|api| api.status_code.as_u16() == 401) && matches!(e.client_api_error_kind(), Some(ErrorKind::UnknownToken(_))) => Stop::SignedOut,
        other => Stop::Net(format!("the sign-in could not be renewed: {other}")),
    }
}

/// Whether the body of a 401 says `M_UNKNOWN_TOKEN` (the first 4 KiB of it are read, no more).
async fn is_unknown_token(response: &mut matrix_sdk::reqwest::Response, idle: Duration) -> bool {
    let mut body = Vec::new();
    while body.len() < 4096 {
        match tokio::time::timeout(idle, response.chunk()).await {
            Ok(Ok(Some(chunk))) => body.extend_from_slice(&chunk),
            _ => break,
        }
    }
    String::from_utf8_lossy(&body).contains("M_UNKNOWN_TOKEN")
}

/// Send the request of a file once, with the client's token as it is now, and wait for the head of the answer.
async fn send(client: &Client, request: &MediaRequestParameters, versions: matrix_sdk::ruma::api::SupportedVersions, idle: Duration) -> Result<matrix_sdk::reqwest::Response, Stop> {
    let sent = if authenticated_media::get_content::v1::Request::PATH_BUILDER.is_supported(&versions) {
        let token = client.access_token();
        let token = token.as_deref().map_or(SendAccessToken::None, SendAccessToken::IfRequired);
        let homeserver = client.homeserver().to_string();
        let built = match (&request.source, &request.format) {
            (MediaSource::Plain(uri), MediaFormat::Thumbnail(s)) => {
                let mut r = authenticated_media::get_content_thumbnail::v1::Request::from_uri(uri, s.width, s.height).map_err(net)?;
                r.method = Some(s.method.clone());
                r.animated = Some(s.animated);
                r.try_into_http_request::<Vec<u8>>(&homeserver, token, Cow::Owned(versions)).map_err(net)?
            }
            (MediaSource::Encrypted(file), _) => authenticated_media::get_content::v1::Request::from_uri(&file.url).map_err(net)?.try_into_http_request::<Vec<u8>>(&homeserver, token, Cow::Owned(versions)).map_err(net)?,
            (MediaSource::Plain(uri), _) => authenticated_media::get_content::v1::Request::from_uri(uri).map_err(net)?.try_into_http_request::<Vec<u8>>(&homeserver, token, Cow::Owned(versions)).map_err(net)?,
        };
        let built = matrix_sdk::reqwest::Request::try_from(built).map_err(net)?;
        tokio::time::timeout(idle, super::net::bodyless(client.http_client().raw().execute(built))).await
    } else {
        tokio::time::timeout(idle, super::net::bodyless(legacy_request(client, request)?.send())).await
    };
    sent.map_err(|_| Stop::Timeout)?.map_err(|e| Stop::Net(super::net::explain(&e)))
}

/// The `MediaFetcher` of the chat: the SDK's, with a cap on the bytes read.
#[derive(Debug)]
pub(super) struct CappedFetcher;

impl MediaFetcher for CappedFetcher {
    fn fetch_media_content<'a>(&'a self, client: &'a Client, request: &'a MediaRequestParameters) -> BoxFuture<'a, Result<Vec<u8>, Error>> {
        Box::pin(async move {
            // no scope: a call from inside the SDK, held to the limit for loading a chat file (not the sending limit)
            let cap = CAP.try_with(|c| *c).unwrap_or(MAX_CHAT_MEDIA_BYTES as u64);
            let limits = LIMITS.try_with(|l| *l).unwrap_or(Limits::DEFAULT);
            let bytes = download(client, request, cap, limits).await.map_err(|e| Error::UnknownError(Box::new(e)))?;
            match &request.source {
                // only what passed the cap is decrypted
                MediaSource::Encrypted(file) => {
                    use std::io::Read;
                    let mut cursor = std::io::Cursor::new(bytes);
                    let mut reader = matrix_sdk_base::crypto::AttachmentDecryptor::new(&mut cursor, file.as_ref().clone().into()).map_err(|e| Error::UnknownError(Box::new(e)))?;
                    let mut plain = Vec::new();
                    reader.read_to_end(&mut plain).map_err(|e| Error::UnknownError(Box::new(e)))?;
                    Ok(plain)
                }
                MediaSource::Plain(_) => Ok(bytes),
            }
        })
    }

    fn fetch_media_content_with_config<'a>(&'a self, client: &'a Client, request: &'a MediaRequestParameters, _config: matrix_sdk::config::RequestConfig) -> BoxFuture<'a, Result<Vec<u8>, Error>> {
        self.fetch_media_content(client, request)
    }
}

/// Make the client fetch every media file through the cap.
pub(super) async fn install(client: &Client) {
    client.set_media_fetcher(Arc::new(CappedFetcher)).await;
}

/// A file (or a thumbnail) of the client, at most `cap` bytes. `use_cache` is the SDK's: whether the file may come
/// from, and is put into, its cache of media. The error is in words for the person.
pub(super) async fn get(client: &Client, request: &MediaRequestParameters, cap: u64, use_cache: bool) -> Result<Vec<u8>, String> {
    scoped(client, request, cap, Limits::DEFAULT, use_cache).await
}

/// `get` with the time limits of a test.
#[cfg(test)]
pub(super) async fn get_within(client: &Client, request: &MediaRequestParameters, cap: u64, limits: Limits) -> Result<Vec<u8>, String> {
    scoped(client, request, cap, limits, false).await
}

async fn scoped(client: &Client, request: &MediaRequestParameters, cap: u64, limits: Limits, use_cache: bool) -> Result<Vec<u8>, String> {
    let bytes = LIMITS.scope(limits, CAP.scope(cap, client.media().get_media_content(request, use_cache))).await.map_err(|e| match &e {
        Error::UnknownError(inner) if matches!(inner.downcast_ref::<Stop>(), Some(Stop::TooLarge)) => TOO_LARGE.to_string(),
        _ => format!("The file could not be loaded: {e}"),
    })?;
    // A file from the SDK's cache never went through the fetcher: it may have been cached by an earlier request with a
    // larger cap (the archive's, from the settings), so the length is checked against this request's cap too.
    if bytes.len() as u64 > cap {
        return Err(TOO_LARGE.to_string());
    }
    Ok(bytes)
}
