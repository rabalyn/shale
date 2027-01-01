//! Inserting files with `[!`: path completion (zsh-style) and copying the chosen file into
//! `<vault>/z_media/<year>/<month>/<YYMMDD>_<file name>`.
//!
//! `[!/…`  starts at the vault root, `[!~/…` at the home folder, `[!…` (anything else) at the
//! vault root as well.

pub mod chime;
pub mod clipboard;
#[cfg(target_os = "macos")]
mod clipboard_mac;
pub mod copy_in;
pub mod cover;
pub mod decode;
pub mod dedup;
pub mod download;
pub mod embed;
pub mod engine;
pub mod ffmpeg;
pub mod folder;
#[cfg(test)]
mod folder_tests;
pub mod in_folder;
pub mod intake;
pub mod linked;
pub mod look;
pub mod output;
pub mod outside;
pub mod paste_in;
pub mod picture_file;
pub mod player;
pub mod remake;
pub mod shared_edit;
pub mod take_back;
#[cfg(test)]
pub mod testdata;
#[cfg(test)]
mod ui_tests;
pub mod video;
mod wavfix;
pub mod widget;

pub use player::MediaPlayer;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use folder::MediaFolder;
pub const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];
/// The one list of media file extensions (lower case): sounds. Import (IMP-031), the player
/// (MEDIA-001) and the Git LFS patterns (SYNC-017) all come from `AUDIO_EXTS` and `VIDEO_EXTS` (#206).
pub const AUDIO_EXTS: [&str; 8] = ["mp3", "ogg", "oga", "opus", "m4a", "aac", "wav", "flac"];
/// The one table of sounds' content types (MAIL-241, #579): per extension of `AUDIO_EXTS` the type a
/// mail goes out with and the other names the type is known by. The first entry of a type is the
/// extension `ext_for_mime` gives it (`audio/ogg` is `ogg`; `oga` is the same container). A mail's
/// attachment gets its type from here when it is sent (`audio_mime_for_ext`), and a received
/// attachment its extension from here (`ext_for_mime`), so the two directions cannot drift apart.
const AUDIO_TYPES: [(&str, &str, &[&str]); 8] = [
    ("mp3", "audio/mpeg", &["audio/mp3"]),
    ("ogg", "audio/ogg", &[]),
    ("oga", "audio/ogg", &[]),
    ("opus", "audio/opus", &[]),
    ("m4a", "audio/mp4", &["audio/x-m4a", "audio/m4a"]),
    ("aac", "audio/aac", &["audio/aacp"]),
    ("wav", "audio/wav", &["audio/x-wav", "audio/wave", "audio/vnd.wave"]),
    ("flac", "audio/flac", &["audio/x-flac"]),
];

/// The content type of a sound file by its extension (any case, no dot), None for any other.
pub fn audio_mime_for_ext(ext: &str) -> Option<&'static str> {
    let ext = ext.to_ascii_lowercase();
    AUDIO_TYPES.iter().find(|(e, _, _)| *e == ext).map(|(_, m, _)| *m)
}

/// The extension of `AUDIO_EXTS` for a sound's content type (parameters and case ignored).
pub(crate) fn audio_ext_for_mime(mime: &str) -> Option<&'static str> {
    AUDIO_TYPES.iter().find(|(_, m, aliases)| m.eq_ignore_ascii_case(mime) || aliases.iter().any(|a| a.eq_ignore_ascii_case(mime))).map(|(e, _, _)| *e)
}

/// The sound extension of a mail attachment, None when it is no sound the player can be given (MAIL-240): the
/// extension of its name when that is one of `AUDIO_EXTS` (whatever type the sender wrote, `.wav` often comes
/// as `application/octet-stream`), else the extension of its `audio/*` type (a name without a sound's extension).
pub fn attachment_audio_ext(name: &str, mime: &str) -> Option<&'static str> {
    let from_name = name.rsplit_once('.').and_then(|(_, e)| AUDIO_EXTS.into_iter().find(|a| a.eq_ignore_ascii_case(e)));
    from_name.or_else(|| audio_ext_for_mime(mime.split(';').next().unwrap_or("").trim()))
}

/// The video half of the one list; every one of them has a player (MEDIA-009), decoded by ffmpeg.
pub const VIDEO_EXTS: [&str; 7] = ["mp4", "m4v", "webm", "mkv", "mov", "avi", "ogv"];

/// Every audio and video extension, lower case, in the order of the two lists.
pub fn media_extensions() -> impl Iterator<Item = &'static str> {
    AUDIO_EXTS.into_iter().chain(VIDEO_EXTS)
}

/// What a media file is (imports and pastes bring these in as files, IMP-031, EDIT-019).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Pdf,
    Audio,
    Video,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Image => "Image",
            Kind::Pdf => "PDF",
            Kind::Audio => "Audio",
            Kind::Video => "Video",
        }
    }
}

/// The media kind of a file name (by its extension, any case), None for anything else.
pub fn media_kind(p: &Path) -> Option<Kind> {
    let ext = p.extension()?.to_str()?.to_ascii_lowercase();
    if IMAGE_EXTS.contains(&ext.as_str()) {
        Some(Kind::Image)
    } else if ext == "pdf" {
        Some(Kind::Pdf)
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        Some(Kind::Audio)
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        Some(Kind::Video)
    } else {
        None
    }
}

/// The file extension for a content type of a media file ("image/jpeg" → "jpg"), None if it is none.
#[cfg(target_os = "linux")]
pub fn ext_for_mime(mime: &str) -> Option<&'static str> {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if let Some(ext) = audio_ext_for_mime(&m) {
        return Some(ext);
    }
    Some(match m.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "application/pdf" => "pdf",
        "video/mp4" => "mp4",
        "video/x-m4v" => "m4v",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/quicktime" => "mov",
        "video/x-msvideo" => "avi",
        "video/ogg" => "ogv",
        _ => return None,
    })
}

/// `%XX` decoded (a `%` not followed by two hex digits stays as it is).
pub fn percent_decode(s: &str) -> String {
    let mut bytes = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = |c: u8| (c as char).to_digit(16);
            if let (Some(x), Some(y)) = (h(b[i + 1]), h(b[i + 2])) {
                bytes.push((x * 16 + y) as u8);
                i += 3;
                continue;
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The path of a `file://` address (`file://localhost/…` too, and `file:///C:/…` on Windows), `%XX` decoded; None for any other address.
/// None for a path on another computer or a device path (`file:////host/share/…`, SEC-036): the code that
/// reads or writes files never gets one from an address (`outside::spot` keeps it, only to say so).
pub fn file_uri_path(uri: &str) -> Option<PathBuf> {
    file_uri_path_for(uri, cfg!(windows)).filter(|p| outside::network_host(p).is_none())
}

/// [`file_uri_path`] for Windows (`windows`) or for any other system, so that both forms can be tested everywhere.
pub fn file_uri_path_for(uri: &str, windows: bool) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let path = percent_decode(rest);
    // Windows writes `file:///C:/Users/x`: the slash before the drive letter is not part of the path
    let drive = path.as_bytes().get(1..3).is_some_and(|d| d[0].is_ascii_alphabetic() && d[1] == b':');
    let path = if windows && drive { &path[1..] } else { &path };
    // on Windows the path has the separators of Windows only (`C:\Users\x`, `\\host\share`), so it
    // is shown, compared and joined like any other path of the system
    Some(PathBuf::from(if windows { path.replace('/', "\\") } else { path.to_string() }))
}

/// The paths a pasted text names (EDIT-019): every non-empty line is a `file://` address or an absolute path (also in the double quotes of
/// Windows' "Copy as path"). None for any other text, and for a path on another computer or a device, which is never asked about (SEC-036).
/// Pure text: whether the files are there is [`may_be_files`].
pub fn pasted_paths(text: &str) -> Option<Vec<PathBuf>> {
    pasted_paths_for(text, cfg!(windows))
}

/// [`pasted_paths`] for Windows (`windows`) or for any other system, so that both forms can be tested everywhere.
pub fn pasted_paths_for(text: &str, windows: bool) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let l = l.strip_prefix('"').and_then(|l| l.strip_suffix('"')).unwrap_or(l);
        let path = if l.starts_with("file://") {
            file_uri_path_for(l, windows)?
        } else {
            let b = l.as_bytes();
            let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
            if windows && !drive || !windows && !l.starts_with('/') {
                return None;
            }
            PathBuf::from(l)
        };
        if path.to_string_lossy().starts_with("//") || outside::network_host(&path).is_some() {
            return None;
        }
        out.push(path);
    }
    (!out.is_empty()).then_some(out)
}

/// Whether every path is a file that is there. The disk is asked on a thread of its own, which the caller waits for only briefly: a folder on a
/// mount that does not answer must not hold the window. No answer in time counts as yes: the question is asked, and nothing is read before it
/// is answered.
pub fn may_be_files(paths: &[PathBuf]) -> bool {
    may_be_files_with(paths, std::time::Duration::from_millis(200), Path::is_file)
}

fn may_be_files_with(paths: &[PathBuf], wait: std::time::Duration, is_file: impl Fn(&Path) -> bool + Send + 'static) -> bool {
    let paths = paths.to_vec();
    let answer = crate::jobs::spawn(move || paths.iter().all(|p| is_file(p)), || {});
    answer.recv_timeout(wait).map_or(true, |found| found.unwrap_or(true))
}

/// The lock on the vault's files for a write that the window makes while it draws (a paste, a drop, a picked file), tried once and never waited for
/// (SYNC-147, #1367): `slot` keeps the guard for the rest of the paste, so one paste of several things takes the lock once. False while a sync or
/// another write holds it: the caller writes nothing, puts nothing into the note and tells the person to do it again.
pub fn take_tree(slot: &mut Option<crate::git::TreeGuard>, vault_root: &Path) -> bool {
    if slot.is_none() {
        *slot = crate::git::TreeLock::for_vault(vault_root).try_hold();
    }
    slot.is_some()
}

/// A picture as PNG bytes (RGBA, from the clipboard).
pub(crate) fn png_bytes(img: &eframe::egui::ColorImage) -> Result<Vec<u8>, String> {
    // a picture handed over by the window system (`PasteImage`) is checked here too, before the copy and the encode
    crate::limits::check_bitmap(img.width(), img.height(), img.pixels.len().saturating_mul(4))?;
    let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let buf = image::RgbaImage::from_raw(img.width() as u32, img.height() as u32, rgba).ok_or("the picture has a wrong size")?;
    let mut out = std::io::Cursor::new(Vec::new());
    buf.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// True if pasted text is nothing but one `<img …>` tag: what a browser puts on the clipboard next
/// to the picture when an image is copied (egui pastes that text and never offers the picture).
pub fn is_lone_img_tag(text: &str) -> bool {
    let mut t = text.trim();
    // Firefox puts a `<meta http-equiv=…>` tag in front of the fragment
    while t.len() > 5 && t[..5].eq_ignore_ascii_case("<meta") {
        match t.find('>') {
            Some(end) => t = t[end + 1..].trim_start(),
            None => return false,
        }
    }
    t.len() > 5 && t[..4].eq_ignore_ascii_case("<img") && t[4..5].trim().is_empty() && t.ends_with('>') && t.matches('<').count() == 1
}

/// The picture on the system clipboard, if there is one: `None` for no picture, `Some(Err(sentence))` for one that is
/// too big or does not fit its size (`limits::check_bitmap`, DEV-061).
pub fn clipboard_image() -> Option<Result<eframe::egui::ColorImage, String>> {
    match arboard::Clipboard::new().ok()?.get_image() {
        Ok(img) => Some(bitmap_to_image(img.width, img.height, &img.bytes)),
        // arboard reads a TIFF only on macOS: a screenshot tool or a browser may offer nothing but a PNG
        #[cfg(target_os = "macos")]
        Err(_) => clipboard_mac::png_picture(),
        #[cfg(not(target_os = "macos"))]
        Err(_) => None,
    }
}

/// A PNG from the clipboard as an image, after the check of its size.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn image_of_png(png: &[u8]) -> Result<eframe::egui::ColorImage, String> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(crate::limits::MAX_IMAGE_PIXELS * 4);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
    bitmap_to_image(img.width() as usize, img.height() as usize, img.as_raw())
}

/// A clipboard bitmap (RGBA, four bytes a pixel) as an image, after the check of `limits::check_bitmap` and before
/// anything is allocated for it (DEV-061).
pub fn bitmap_to_image(width: usize, height: usize, bytes: &[u8]) -> Result<eframe::egui::ColorImage, String> {
    crate::limits::check_bitmap(width, height, bytes.len())?;
    Ok(eframe::egui::ColorImage::from_rgba_unmultiplied([width, height], bytes))
}

/// The web page (`text/html`) on the system clipboard, if there is one (CLIP-056).
pub fn clipboard_html() -> Option<String> {
    arboard::Clipboard::new().ok()?.get().html().ok()
}

/// Saves a pasted picture as PNG in the media folder; returns the link to insert.
pub fn paste_image_to_link(tree: &crate::git::TreeGuard, vault_root: &Path, img: &eframe::egui::ColorImage, date: (i32, u32, u32)) -> Result<String, String> {
    let png = png_bytes(img)?;
    let rel = save_bytes(tree, vault_root, "Pasted image.png", &png, date).map_err(|e| format!("could not save the picture: {e}"))?;
    Ok(link_for(&rel))
}

/// A sound file, which gets a player when it is embedded (MEDIA-001); the list is the import list.
pub fn is_audio(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

/// The video files that get a player when they are embedded (MEDIA-001, MEDIA-009): all of
/// `VIDEO_EXTS`, the import list.
pub fn is_video(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| VIDEO_EXTS.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

/// A sound or a video: what the media player shows.
pub fn is_media(p: &Path) -> bool {
    is_audio(p) || is_video(p)
}

pub fn is_image(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

/// A picture file for a frame, at once (MEDIA-024): `Loading` while the file is looked up and
/// decoded on a worker, then its texture, loaded once per file version. Large pictures are scaled
/// down to at most 2048 px. `Broken` if it is not there or can't be read.
pub fn picture(ctx: &eframe::egui::Context, abs: &Path) -> look::Pic {
    look::Looks::of(ctx).picture(ctx, abs)
}

/// The texture of a picture file once it is loaded; None while it loads and when it can't be read.
pub fn texture(ctx: &eframe::egui::Context, abs: &Path) -> Option<eframe::egui::TextureHandle> {
    picture(ctx, abs).ready()
}

/// An image widget for a loaded picture, fitted into max_w × max_h.
pub fn fitted(tex: &eframe::egui::TextureHandle, max_w: f32, max_h: f32) -> eframe::egui::Image<'static> {
    eframe::egui::Image::from_texture(eframe::egui::load::SizedTexture::from_handle(tex)).max_width(max_w).max_height(max_h)
}

/// An image widget for a picture file, fitted into max_w × max_h; None while it loads and when it can't be read.
pub fn image_widget(ctx: &eframe::egui::Context, abs: &Path, max_w: f32, max_h: f32) -> Option<eframe::egui::Image<'static>> {
    texture(ctx, abs).map(|tex| fitted(&tex, max_w, max_h))
}

/// If the cursor sits after an unfinished `[!path`, returns (byte where `[!` starts, typed path).
pub fn media_query(text: &str, cursor_byte: usize) -> Option<(usize, String)> {
    // the list keeps its cursor from one frame to the next, and the text may have changed since (#1609)
    let upto = text.get(..cursor_byte)?;
    let line_start = upto.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let before = &upto[line_start..];
    let open = before.rfind("[!")?;
    // in a quote, `[!` starts a callout, and the list of its types opens (EDIT-169)
    if crate::insert_assist::callout_query(text, cursor_byte).is_some() {
        return None;
    }
    // `![` image syntax is not a trigger, only `[!`
    let typed = &before[open + 2..];
    if typed.contains(']') || typed.contains('[') || typed.chars().count() > 300 {
        return None;
    }
    Some((line_start + open, typed.to_string()))
}

/// Where a typed path points: (folder to list, partial name being typed, the typed folder part).
pub fn split_typed(typed: &str, vault_root: &Path, home: &Path) -> (PathBuf, String, String) {
    let (base, rest) = if let Some(r) = typed.strip_prefix("~/") {
        (home.to_path_buf(), r)
    } else if typed == "~" {
        (home.to_path_buf(), "")
    } else if let Some(r) = typed.strip_prefix('/') {
        (vault_root.to_path_buf(), r)
    } else {
        (vault_root.to_path_buf(), typed)
    };
    let (dir_part, partial) = match rest.rfind('/') {
        Some(p) => (&rest[..p + 1], &rest[p + 1..]),
        None => ("", rest),
    };
    let dir = if dir_part.is_empty() { base } else { base.join(dir_part.trim_end_matches('/')) };
    let typed_dir = &typed[..typed.len() - partial.len()];
    (dir, partial.to_string(), typed_dir.to_string())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

/// Entries of `dir` starting with `partial` (case-insensitive). Hidden entries only when the
/// partial name starts with a dot. Folders first.
pub fn list_matches(dir: &Path, partial: &str) -> Vec<Entry> {
    let Ok(rd) = fs::read_dir(dir) else { return vec![] };
    let lp = partial.to_lowercase();
    let mut out: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && !partial.starts_with('.') {
                return None;
            }
            if !name.to_lowercase().starts_with(&lp) {
                return None;
            }
            let is_dir = e.path().is_dir();
            Some(Entry { name, is_dir })
        })
        .collect();
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// Longest common prefix of the names (case-insensitive compare, spelling of the first name).
pub fn common_prefix(entries: &[Entry]) -> String {
    let Some(first) = entries.first() else { return String::new() };
    let mut len = first.name.len();
    for e in &entries[1..] {
        let mut l = 0;
        for ((ia, ca), cb) in first.name.char_indices().zip(e.name.chars()) {
            if ca.to_lowercase().eq(cb.to_lowercase()) {
                l = ia + ca.len_utf8();
            } else {
                break;
            }
        }
        len = len.min(l);
    }
    first.name[..len].to_string()
}

/// What Tab does: returns the new typed path, or None if nothing can be completed.
pub fn tab_complete(typed: &str, vault_root: &Path, home: &Path) -> Option<String> {
    let (dir, partial, typed_dir) = split_typed(typed, vault_root, home);
    let m = list_matches(&dir, &partial);
    match m.len() {
        0 => None,
        1 => {
            let e = &m[0];
            let done = format!("{typed_dir}{}{}", e.name, if e.is_dir { "/" } else { "" });
            (done != typed).then_some(done)
        }
        _ => {
            let cp = common_prefix(&m);
            (cp.chars().count() > partial.chars().count()).then(|| format!("{typed_dir}{cp}"))
        }
    }
}

/// Today's local date (year, month, day), in the computer's time zone (`time::local_offset`).
pub fn local_date() -> (i32, u32, u32) {
    crate::time::civil_from_days(crate::time::today())
}

/// `z_media/2026/11/261112_photo.png` for a file called `photo.png` on 2026-11-12 in the default media folder; with the
/// folder `Pics` that is not dated, `Pics/261112_photo.png` (VAULT-053: the date prefix of the name stays).
pub fn media_rel_path(folder: &MediaFolder, file_name: &str, date: (i32, u32, u32)) -> PathBuf {
    let (y, m, d) = date;
    folder.rel_dir(date).join(format!("{:02}{m:02}{d:02}_{file_name}", y.rem_euclid(100)))
}

/// Bring a file into the vault. Files already inside the vault are linked where they are;
/// files from elsewhere are copied to the media folder (a number is added if the name is taken).
/// Returns the vault-relative path to link to.
pub fn import_file(tree: &crate::git::TreeGuard, vault_root: &Path, src: &Path, date: (i32, u32, u32)) -> io::Result<PathBuf> {
    tree.covers(vault_root)?;
    let root = vault_root.canonicalize().unwrap_or_else(|_| vault_root.to_path_buf());
    let src_c = src.canonicalize()?;
    if let Ok(rel) = src_c.strip_prefix(&root) {
        return Ok(rel.to_path_buf());
    }
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| io::Error::other("not a file"))?;
    let folder = MediaFolder::load(vault_root);
    // a name taken in the meantime (AlreadyExists) is never overwritten: pick the next one
    for _ in 0..MAX_NAME_TRIES {
        let rel = free_media_path(vault_root, &folder, &name, date)?;
        match crate::fsutil::copy_new(src, &vault_root.join(&rel)) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
            Ok(()) => {
                dedup::record(vault_root, &rel);
                return Ok(rel);
            }
        }
    }
    Err(io::Error::other("no free name for the file"))
}

/// [`import_file`] for the Import dialog (IMP-104, IMP-102): a file from outside whose bytes the vault holds already
/// is not copied again, its existing path comes back as [`dedup::Stored::Reused`]; a new file is copied as before
/// (IMP-004's naming) and added to the index. A file that lies in the vault is linked where it is. `reuse` says how the
/// vault's files are looked for: the Import dialog on the window's thread holds what a worker proved (IMP-101).
pub fn import_file_deduped(tree: &crate::git::TreeGuard, vault_root: &Path, src: &Path, date: (i32, u32, u32), reuse: &dedup::Reuse) -> io::Result<dedup::Stored> {
    tree.covers(vault_root)?;
    let root = vault_root.canonicalize().unwrap_or_else(|_| vault_root.to_path_buf());
    if let Ok(rel) = src.canonicalize()?.strip_prefix(&root) {
        return Ok(dedup::Stored::New(rel.to_path_buf()));
    }
    dedup::store_file(vault_root, src, reuse, || import_file(tree, vault_root, src, date))
}

/// The bytes of the `YYMMDD_` that starts the name of every saved file, in a dated folder or not (VAULT-053).
const DATE_PREFIX_LEN: usize = 7;

/// How many numbered names are tried before a save gives up with an error (SEC-056).
const MAX_NAME_TRIES: u32 = 10_000;

/// A media path for `name` that isn't taken yet (a number is added if needed); makes the folder.
/// The file name is portable (VAULT-027) and at most 127 bytes with its date prefix and number.
fn free_media_path(vault_root: &Path, folder: &MediaFolder, name: &str, date: (i32, u32, u32)) -> io::Result<PathBuf> {
    let mut i = 0;
    let mut rel = numbered_media_path(folder, name, date, i);
    // the media folder is never reached through a link (SEC-047)
    crate::vault::write_path(vault_root, vault_root.join(&rel).parent().unwrap_or(vault_root))?;
    // a name is taken by anything, a dangling link too (`exists` follows the link and says no, SEC-056)
    while fs::symlink_metadata(vault_root.join(&rel)).is_ok() {
        i += 1;
        if i > MAX_NAME_TRIES {
            return Err(io::Error::other("no free name for the file"));
        }
        rel = numbered_media_path(folder, name, date, i);
    }
    if let Some(p) = vault_root.join(&rel).parent() {
        crate::fsutil::make_dirs_in(vault_root, p)?;
    }
    Ok(rel)
}

/// The path a file of this name gets in the media folder: `i` 0 is the plain name, a larger number is
/// the name with ` i` before its extension (the number is part of the 127 bytes).
fn numbered_media_path(folder: &MediaFolder, name: &str, date: (i32, u32, u32), i: u32) -> PathBuf {
    // names have to work inside [[links]]
    let safe = crate::markdown::link_safe_name(name);
    let prefix = DATE_PREFIX_LEN;
    let room = crate::fsutil::MADE_NAME_MAX - prefix;
    // an ending of two parts is kept whole and the cut and the number go before it (EXT-517)
    let split = crate::git::double_ending(safe.as_bytes()).map(|n| safe.split_at(safe.len() - n));
    let (stem, ext) = match split {
        Some((stem, ext)) => (stem.to_string(), ext.to_string()),
        None => {
            let name = crate::fsutil::portable_name(&safe, room);
            let name = if name.trim().is_empty() { "file".to_string() } else { name };
            if i == 0 {
                return media_rel_path(folder, &name, date);
            }
            let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let ext = Path::new(&name).extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
            (stem, ext)
        }
    };
    let suffix = if i == 0 { String::new() } else { format!(" {i}") };
    let stem = crate::fsutil::portable_name(&stem, room.saturating_sub(ext.len() + suffix.len()));
    let stem = if stem.trim().is_empty() { "file".to_string() } else { stem };
    media_rel_path(folder, &format!("{stem}{suffix}{ext}"), date)
}

/// Where a new formula SVG made in the note `note` is written (VAULT-048): `z_media/YYYY/MM/
/// YYMMDD_<note name> formula <N>.svg`, the note name without `.md` and without its own date
/// prefix, N the first number from 1 whose file is not there. The name is portable (VAULT-026) and
/// at most [`crate::fsutil::MADE_NAME_MAX`] bytes with its date prefix: it is the note name that is
/// cut when it is too long, never ` formula N.svg`. Makes the folder. The file does not exist yet:
/// write it with `create_new`, and ask again when that says `AlreadyExists`.
pub fn formula_svg_path(vault_root: &Path, note: &Path, date: (i32, u32, u32)) -> io::Result<PathBuf> {
    let folder = MediaFolder::load(vault_root);
    for n in 1..=u32::MAX {
        let rel = media_rel_path(&folder, &formula_svg_name(note, n), date);
        crate::vault::write_path(vault_root, vault_root.join(&rel).parent().unwrap_or(vault_root))?;
        if fs::symlink_metadata(vault_root.join(&rel)).is_err() {
            if let Some(p) = vault_root.join(&rel).parent() {
                crate::fsutil::make_dirs_in(vault_root, p)?;
            }
            return Ok(rel);
        }
    }
    Err(io::Error::other("no free name for a formula"))
}

/// The file name of formula number `n` of the note `note` without the date prefix (VAULT-048):
/// `<note name> formula <n>.svg`, the note name cut so that the whole name with its prefix stays
/// within [`crate::fsutil::MADE_NAME_MAX`] bytes.
fn formula_svg_name(note: &Path, n: u32) -> String {
    let file = note.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let safe = crate::markdown::link_safe_name(crate::vault::title_of(&file));
    let prefix = DATE_PREFIX_LEN;
    let tail = format!("formula {n}.svg");
    // the room of the note name: what is left of the 127 bytes, and the blank before the tail
    let room = crate::fsutil::MADE_NAME_MAX.saturating_sub(prefix + tail.len() + 1);
    // a dot in the note name is no extension: `.svg` is put behind it to be the one kept
    let named = crate::fsutil::portable_name(&format!("{safe}.svg"), room + 4);
    let stem = named.strip_suffix(".svg").unwrap_or(&named).trim_end();
    if stem.is_empty() {
        tail
    } else {
        format!("{stem} {tail}")
    }
}

/// The new file name of the formula SVG called `file` (a name, not a path) when its note `old`
/// becomes `new` (VAULT-049). `None`: it is not a name `formula_svg_path` makes for `old`
/// (`YYMMDD_<name of old> formula <N>.svg`, so a file name changed by hand stays as it is), or the
/// name stays the same. The date prefix and the number N are kept when that name is free
/// (`taken` says whether a file name is not), else the next free number is used.
pub fn renamed_formula_name(file: &str, old: &Path, new: &Path, taken: impl Fn(&str) -> bool) -> Option<String> {
    let date = crate::vault::date_prefix_of(file)?;
    let rest = &file[date.len()..];
    let n: u32 = rest.strip_suffix(".svg")?.rsplit_once(" formula ")?.1.parse().ok()?;
    if rest != formula_svg_name(old, n) {
        return None;
    }
    (n..=u32::MAX).map(|i| format!("{date}{}", formula_svg_name(new, i))).find(|name| name == file || !taken(name)).filter(|name| name != file)
}

/// The name a file that came from outside is saved under: no invisible characters, no separators, no
/// leading dot, and never a note or a drawing (`.md` and the like get `.txt`, SEC-041). Empty when nothing is left.
pub(crate) fn outside_file_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !crate::opener::is_invisible(*c)).map(|c| if matches!(c, '/' | '\\' | '\0') { '_' } else { c }).collect();
    let clean = clean.trim().trim_start_matches('.');
    if crate::vault::kind_of(Path::new(clean)).is_note_or_drawing() {
        format!("{clean}.txt")
    } else {
        clean.to_string()
    }
}

/// Store data (an e-mail attachment, a message) in the media folder under `name`.
pub fn save_bytes(tree: &crate::git::TreeGuard, vault_root: &Path, name: &str, data: &[u8], date: (i32, u32, u32)) -> io::Result<PathBuf> {
    tree.covers(vault_root)?;
    let clean = outside_file_name(name);
    let clean = clean.as_str();
    let folder = MediaFolder::load(vault_root);
    for _ in 0..MAX_NAME_TRIES {
        let rel = free_media_path(vault_root, &folder, if clean.is_empty() { "file" } else { clean }, date)?;
        match crate::fsutil::create_new(&vault_root.join(&rel), data) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
            Ok(()) => {
                dedup::record(vault_root, &rel);
                return Ok(rel);
            }
        }
    }
    Err(io::Error::other("no free name for the file"))
}

/// [`save_bytes`] for the Import dialog (IMP-104, IMP-102): bytes that the vault holds already are not written again,
/// the existing path comes back as [`dedup::Stored::Reused`]; new bytes are saved as before and added to the index.
/// `reuse` says how the vault's files are looked for (IMP-101).
pub fn save_bytes_deduped(tree: &crate::git::TreeGuard, vault_root: &Path, name: &str, data: &[u8], date: (i32, u32, u32), reuse: &dedup::Reuse) -> io::Result<dedup::Stored> {
    tree.covers(vault_root)?;
    dedup::store(vault_root, data, reuse, || save_bytes(tree, vault_root, name, data, date))
}

/// The markdown to insert: images, sounds and videos are embedded `![[…]]` (so they show a picture or
/// a player, MEDIA-001), other files linked `[[…]]`.
pub fn link_for(rel: &Path) -> String {
    let s = crate::vault::rel_to_string(rel);
    if is_image(rel) || is_media(rel) {
        format!("![[{s}]]")
    } else {
        format!("[[{s}]]")
    }
}

#[cfg(test)]
mod tests {
    // spec: EXT-517
    #[test]
    fn ext_517_a_numbered_or_cut_media_name_keeps_an_ending_of_two_parts() {
        let folder = MediaFolder::default();
        let date = (2026, 1, 2);
        let name_of = |name: &str, i: u32| numbered_media_path(&folder, name, date, i).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name_of("Plan.drawio.xml", 0), "260102_Plan.drawio.xml");
        assert_eq!(name_of("Plan.drawio.xml", 1), "260102_Plan 1.drawio.xml");
        assert_eq!(name_of("photo.png", 1), "260102_photo 1.png");
        for i in [0, 12] {
            let cut = name_of(&format!("{}.drawio.xml", "a".repeat(300)), i);
            assert!(cut.ends_with(".drawio.xml") && cut.len() <= crate::fsutil::MADE_NAME_MAX, "{cut}");
        }
    }

    // spec: DEV-061
    #[test]
    fn dev_061_a_clipboard_bitmap_with_too_many_pixels_is_refused_without_a_buffer() {
        // the numbers are checked first: no buffer of this size exists (the slice is empty)
        let err = super::bitmap_to_image(100_000, 100_000, &[]).unwrap_err();
        assert!(err.contains("too big"), "{err}");
        assert!(crate::limits::check_bitmap(8_001, 8_000, 0).is_err(), "just over the pixel cap");
    }

    // spec: DEV-061
    #[test]
    fn dev_061_a_clipboard_bitmap_whose_size_overflows_is_refused() {
        assert!(crate::limits::check_bitmap(usize::MAX, 2, 0).is_err());
        assert!(crate::limits::check_bitmap(usize::MAX, usize::MAX, usize::MAX).is_err());
    }

    // spec: DEV-061
    #[test]
    fn dev_061_a_clipboard_bitmap_whose_buffer_does_not_match_its_size_is_refused() {
        assert!(super::bitmap_to_image(2, 2, &[0; 15]).unwrap_err().contains("does not match"));
        assert!(super::bitmap_to_image(2, 2, &[0; 17]).is_err());
        assert!(super::bitmap_to_image(2, 2, &[]).is_err());
    }

    // spec: DEV-061
    #[test]
    fn dev_061_a_small_clipboard_bitmap_is_taken_in_and_pasted_as_before() {
        let img = super::bitmap_to_image(2, 1, &[1, 2, 3, 255, 4, 5, 6, 255]).expect("a small bitmap is accepted");
        assert_eq!(img.size, [2, 1]);
        let d = test_dir::TestDir::new("media-clip-bitmap");
        let link = super::paste_image_to_link(crate::git::TreeGuard::shared_test(), &d, &img, (2026, 1, 2)).expect("pasted");
        assert!(link.starts_with("![["), "{link}");
    }

    // spec: DEV-061
    #[test]
    fn dev_061_a_picture_from_the_window_system_is_checked_before_it_is_encoded() {
        let big = eframe::egui::ColorImage { size: [8_001, 8_000], source_size: eframe::egui::vec2(8_001.0, 8_000.0), pixels: vec![] };
        assert!(super::png_bytes(&big).is_err());
    }

    // spec: SEC-056
    #[test]
    fn sec_056_a_dangling_link_as_the_next_free_name_does_not_loop() {
        let d = test_dir::TestDir::new("media-dangling");
        let date = (2026, 1, 2);
        let first = super::numbered_media_path(&MediaFolder::default(), "pic.png", date, 0);
        std::fs::create_dir_all(d.join(&first).parent().unwrap()).unwrap();
        let gone = d.join("gone");
        if !crate::fsutil::try_link(&gone, &d.join(&first)) {
            println!("sec_056: no link can be made here, skipped");
            return;
        }
        let rel = super::save_bytes(crate::git::TreeGuard::shared_test(), &d, "pic.png", b"x", date).unwrap();
        assert_ne!(rel, first, "the link's name is taken");
        assert!(!gone.exists(), "nothing was written behind the link");
        assert_eq!(std::fs::read(d.join(&rel)).unwrap(), b"x");
        let free = super::free_media_path(&d, &MediaFolder::default(), "pic.png", date).unwrap();
        assert_ne!(free, first);
    }

    // spec: EDIT-019
    #[test]
    fn only_a_lone_img_tag_is_a_browser_picture_paste() {
        assert!(super::is_lone_img_tag("<img src=\"image.png\">"));
        assert!(super::is_lone_img_tag("  <IMG src=\"a.png\" alt=\"x\"/>\n"));
        assert!(super::is_lone_img_tag(" <meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\"><img width=\"30\" src=\"https://x/logo.svg\" alt=\"Logo\" aria-hidden=\"true\">"));
        assert!(!super::is_lone_img_tag("<meta charset=\"utf-8\">"));
        assert!(!super::is_lone_img_tag("<img>"));
        assert!(!super::is_lone_img_tag("text <img src=\"a.png\">"));
        assert!(!super::is_lone_img_tag("<img src=\"a.png\"><img src=\"b.png\">"));
        assert!(!super::is_lone_img_tag("<imgx src=\"a.png\">"));
    }

    use super::*;

    // spec: EDIT-019, SEC-036
    #[test]
    fn edit_019_pasted_paths_of_every_system() {
        let of = |text: &str, windows: bool| pasted_paths_for(text, windows).map(|p| p.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>());
        let one = |path: &str| Some(vec![path.to_string()]);
        // Windows: a drive letter with either slash, "Copy as path" in quotes, a file address
        assert_eq!(of(r"C:\Users\a b\x.pdf", true), one(r"C:\Users\a b\x.pdf"));
        assert_eq!(of("\"D:/x.pdf\"\r\n", true), one("D:/x.pdf"));
        assert_eq!(of("file:///C:/Users/a%20b/x.pdf", true), one(r"C:\Users\a b\x.pdf"));
        // Linux and macOS
        assert_eq!(of("/Users/a b/x.pdf", false), one("/Users/a b/x.pdf"));
        assert_eq!(of("file:///Users/a%20b/x.pdf\nfile://localhost/tmp/y", false), Some(vec!["/Users/a b/x.pdf".into(), "/tmp/y".into()]));
        // another computer or a device is never looked at, and any other text is text
        for (text, windows) in [
            (r"\\host\share\x", true),
            ("//host/share/x", true),
            (r"\\?\C:\x", true),
            ("file://host/share/x", true),
            ("file:////host/share/x", false),
            ("/net/host/x", false),
            ("/Network/Servers/x", false),
            ("//host/x", false),
            (r"C:\x", false),
            ("/x", true),
            (r"\x", true),
            ("x.pdf", false),
            ("~/x.pdf", false),
            ("see /etc", false),
            ("/a\nwords", false),
            ("", false),
            (" \n ", true),
        ] {
            assert_eq!(of(text, windows), None, "{text:?} {windows}");
        }
    }

    // spec: EDIT-019
    #[test]
    fn edit_019_a_disk_that_does_not_answer_counts_as_there() {
        use std::time::Duration;
        let paths = vec![PathBuf::from("/x")];
        let (go, wait_for_go) = std::sync::mpsc::channel::<()>();
        let wait_for_go = std::sync::Mutex::new(wait_for_go);
        let hanging = move |_: &Path| wait_for_go.lock().is_ok_and(|w| w.recv().is_ok() && false);
        assert!(may_be_files_with(&paths, Duration::from_millis(1), hanging), "asked, and nothing read");
        drop(go);
        assert!(!may_be_files_with(&paths, Duration::from_secs(60), |_| false));
        assert!(may_be_files_with(&paths, Duration::from_secs(60), |_| true));
    }

    // spec: MAIL-241
    #[test]
    fn mail_241_every_audio_extension_has_a_type_and_the_two_directions_agree() {
        for ext in AUDIO_EXTS {
            let mime = audio_mime_for_ext(ext).unwrap_or_else(|| panic!("no content type for .{ext}"));
            assert!(mime.starts_with("audio/"), "{ext}: {mime}");
            // `oga` is the same container as `ogg`: a received audio/ogg gets the first of the two
            let back = audio_ext_for_mime(mime).unwrap_or_else(|| panic!("no extension for {mime}"));
            assert!(back == ext || (ext, back) == ("oga", "ogg"), "{ext} → {mime} → {back}");
            assert!(AUDIO_EXTS.contains(&back));
            assert_eq!(audio_mime_for_ext(&ext.to_ascii_uppercase()), Some(mime), "any case");
        }
        // the other names of a type give the same extension, with parameters and in any case
        for (mime, ext) in [("audio/x-wav", "wav"), ("audio/WAVE", "wav"), ("audio/mp3", "mp3"), ("audio/x-m4a", "m4a"), ("audio/x-flac", "flac")] {
            assert_eq!(audio_ext_for_mime(mime), Some(ext), "{mime}");
        }
        assert_eq!(audio_mime_for_ext("txt"), None);
        assert_eq!(audio_ext_for_mime("audio/x-nothing"), None);
        assert_eq!(attachment_audio_ext("voice", "audio/ogg; codecs=vorbis"), Some("ogg"));
        assert_eq!(attachment_audio_ext("memo.WAV", "application/octet-stream"), Some("wav"));
        assert_eq!(attachment_audio_ext("notes.txt", "text/plain"), None);
        // ext_for_mime (the import from programs, Linux) reads the same table and still answers the other kinds
        #[cfg(target_os = "linux")]
        {
            assert_eq!(ext_for_mime("audio/WAVE; x=1"), Some("wav"));
            assert_eq!(ext_for_mime("image/jpeg"), Some("jpg"));
            assert_eq!(ext_for_mime("video/mp4"), Some("mp4"));
        }
    }

    // spec: VAULT-012
    #[test]
    fn saved_names_work_in_links() {
        let root = test_dir::TestDir::new("media-hash");
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &root, "Your receipt from Shop, Limited #2583-3353.eml", b"x", (2026, 11, 12)).unwrap();
        assert_eq!(crate::vault::rel_to_string(&rel), "z_media/2026/11/261112_Your receipt from Shop, Limited 2583-3353.eml");
        let mut v = crate::vault::Vault::open(&root).unwrap();
        v.rescan();
        let link = link_for(&rel);
        let l = &crate::markdown::find_links(&link)[0];
        assert_eq!(v.resolve(&l.target, None), Some(rel.clone()), "the link is blue");
        // an older file that still has the # in its name is found as well
        fs::write(root.join("z_media/2026/11/261112_Old #1.eml"), b"x").unwrap();
        v.rescan();
        let l = &crate::markdown::find_links("[[z_media/2026/11/261112_Old #1.eml]]")[0];
        assert!(v.resolve(&l.target, None).is_some());
    }

    fn tmp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("media-{tag}"))
    }

    // spec: EDIT-002
    #[test]
    fn query_detection() {
        assert_eq!(media_query("x [!~/Pic", 9), Some((2, "~/Pic".into())));
        assert_eq!(media_query("[!/", 3), Some((0, "/".into())));
        assert_eq!(media_query("[!", 2), Some((0, "".into())));
        // a place of another text is none: behind the end, or inside a letter
        assert_eq!(media_query("[!", 7), None);
        assert_eq!(media_query("[!é", 3), None);
        assert_eq!(media_query("![[a]] [x]", 10), None);
        assert_eq!(media_query("[!/a] after", 11), None);
    }

    // spec: EDIT-002
    #[test]
    fn splitting_paths() {
        let v = Path::new("/vault");
        let h = Path::new("/home/me");
        assert_eq!(split_typed("~/Pic", v, h), (PathBuf::from("/home/me"), "Pic".into(), "~/".into()));
        assert_eq!(split_typed("~/Pictures/ca", v, h), (PathBuf::from("/home/me/Pictures"), "ca".into(), "~/Pictures/".into()));
        assert_eq!(split_typed("/", v, h), (PathBuf::from("/vault"), "".into(), "/".into()));
        assert_eq!(split_typed("/Projects/G", v, h), (PathBuf::from("/vault/Projects"), "G".into(), "/Projects/".into()));
    }

    // spec: EDIT-002
    #[test]
    fn tab_completion_like_a_shell() {
        let home = tmp("home");
        fs::create_dir_all(home.join("Pictures/holiday")).unwrap();
        fs::create_dir_all(home.join("Projects")).unwrap();
        fs::write(home.join("Pictures/cat.png"), b"x").unwrap();
        fs::write(home.join("Pictures/castle.jpg"), b"x").unwrap();
        let vault = tmp("vault");
        // "~/P" matches Pictures and Projects: nothing common beyond "P"
        assert_eq!(tab_complete("~/P", &vault, &home), None);
        assert_eq!(tab_complete("~/Pi", &vault, &home), Some("~/Pictures/".into()));
        assert_eq!(tab_complete("~/Pictures/c", &vault, &home), Some("~/Pictures/ca".into()));
        assert_eq!(tab_complete("~/Pictures/cat", &vault, &home), Some("~/Pictures/cat.png".into()));
        assert_eq!(tab_complete("~/Pictures/h", &vault, &home), Some("~/Pictures/holiday/".into()));
    }

    // spec: EDIT-003
    #[test]
    fn importing_copies_into_dated_media_folder() {
        let home = tmp("src");
        let vault = tmp("dst");
        fs::write(home.join("cat.png"), b"meow").unwrap();
        let date = (2026, 11, 12);
        assert_eq!(media_rel_path(&MediaFolder::default(), "cat.png", date), PathBuf::from("z_media/2026/11/261112_cat.png"));
        let rel = import_file(crate::git::TreeGuard::shared_test(), &vault, &home.join("cat.png"), date).unwrap();
        assert_eq!(rel, PathBuf::from("z_media/2026/11/261112_cat.png"));
        assert_eq!(fs::read(vault.join(&rel)).unwrap(), b"meow");
        // same name again gets a number
        let rel2 = import_file(crate::git::TreeGuard::shared_test(), &vault, &home.join("cat.png"), date).unwrap();
        assert_eq!(rel2, PathBuf::from("z_media/2026/11/261112_cat 1.png"));
        // files already in the vault are linked in place
        fs::write(vault.join("in.pdf"), b"pdf").unwrap();
        assert_eq!(import_file(crate::git::TreeGuard::shared_test(), &vault, &vault.join("in.pdf"), date).unwrap(), PathBuf::from("in.pdf"));
        assert_eq!(link_for(&rel), "![[z_media/2026/11/261112_cat.png]]");
        assert_eq!(link_for(Path::new("in.pdf")), "[[in.pdf]]");
        // spec: MEDIA-001
        assert_eq!(link_for(Path::new("z_media/a b.MP3")), "![[z_media/a b.MP3]]");
        assert_eq!(link_for(Path::new("clip.mp4")), "![[clip.mp4]]");
    }

    // spec: EDIT-003, CAL-018
    #[test]
    fn local_date_is_sane() {
        let (y, m, d) = local_date();
        assert!(y >= 2024 && (1..=12).contains(&m) && (1..=31).contains(&d));
    }

    // spec: VAULT-027
    #[test]
    fn saved_media_names_are_portable_within_127_bytes_and_the_link_has_the_real_name() {
        let root = tmp("portable");
        let date = (2026, 11, 17);
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &root, "Plan: v2? <final>.pdf", b"x", date).unwrap();
        assert_eq!(crate::vault::rel_to_string(&rel), "z_media/2026/11/261117_Plan- v2- -final-.pdf");
        assert!(link_for(&rel).contains("261117_Plan- v2- -final-.pdf"), "the link uses the name the file got");
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &root, "NUL.txt", b"x", date).unwrap();
        assert!(rel.ends_with("261117_NUL_.txt"), "a device name gets its underscore: {rel:?}");
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &root, "name...", b"x", date).unwrap();
        assert!(rel.ends_with("261117_name"), "{rel:?}");
        // long names keep their extension and a number fits as well
        let long = format!("{}.pdf", "ä".repeat(200));
        let (a, b) = (save_bytes(crate::git::TreeGuard::shared_test(), &root, &long, b"1", date).unwrap(), save_bytes(crate::git::TreeGuard::shared_test(), &root, &long, b"2", date).unwrap());
        for r in [&a, &b] {
            let n = r.file_name().unwrap().to_string_lossy().into_owned();
            assert!(n.len() <= 127 && n.ends_with(".pdf"), "{n} is {} bytes", n.len());
        }
        assert_ne!(a, b);
        assert!(b.file_name().unwrap().to_string_lossy().ends_with(" 1.pdf"));
        // a file from elsewhere is copied under a portable name too
        let src_dir = tmp("portable-src");
        let src = src_dir.join("Scan: 1?.png");
        fs::write(&src, b"png").unwrap();
        let rel = import_file(crate::git::TreeGuard::shared_test(), &root, &src, date).unwrap();
        assert_eq!(crate::vault::rel_to_string(&rel), "z_media/2026/11/261117_Scan- 1-.png");
        assert!(root.join(&rel).exists());
    }

    fn formula_name(root: &Path, note: &str) -> String {
        let rel = formula_svg_path(root, Path::new(note), (2026, 11, 25)).unwrap();
        let name = rel.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.len() <= 127, "{name} is {} bytes", name.len());
        assert!(name.ends_with(".svg") && rel.starts_with("z_media/2026/11"), "{rel:?}");
        assert!(root.join(&rel).parent().unwrap().is_dir(), "the folder is made");
        name
    }

    // spec: VAULT-048
    #[test]
    fn vault_048_the_name_is_the_note_name_without_its_date_prefix_and_formula_n_counting_up_over_clashes() {
        let root = tmp("formula-plain");
        assert_eq!(formula_name(&root, "Notes/261117_Thesis.md"), "261125_Thesis formula 1.svg");
        assert_eq!(formula_name(&root, "Thesis.md"), "261125_Thesis formula 1.svg", "no prefix, no folder");
        let rel = formula_svg_path(&root, Path::new("a/Thesis.md"), (2026, 11, 25)).unwrap();
        assert_eq!(crate::vault::rel_to_string(&rel), "z_media/2026/11/261125_Thesis formula 1.svg");
        // N is the first number whose file is not there, from 1
        for n in [1, 2, 4] {
            fs::write(root.join(media_rel_path(&MediaFolder::default(), &format!("Thesis formula {n}.svg"), (2026, 11, 25))), "x").unwrap();
        }
        assert_eq!(formula_name(&root, "261117_Thesis.md"), "261125_Thesis formula 3.svg");
        fs::write(root.join(media_rel_path(&MediaFolder::default(), "Thesis formula 3.svg", (2026, 11, 25))), "x").unwrap();
        assert_eq!(formula_name(&root, "Thesis.md"), "261125_Thesis formula 5.svg");
        // another day is another name
        let rel = formula_svg_path(&root, Path::new("Thesis.md"), (2026, 12, 1)).unwrap();
        assert!(crate::vault::rel_to_string(&rel).ends_with("z_media/2026/12/261201_Thesis formula 1.svg"), "{rel:?}");
        // a note that is nothing but a prefix keeps it; a note without a name has none to use
        assert_eq!(formula_name(&root, "261117_.md"), "261125_261117_ formula 1.svg");
        assert_eq!(formula_name(&root, ""), "261125_formula 1.svg");
        let _ = fs::remove_dir_all(&root);
    }

    // spec: VAULT-048
    #[test]
    fn vault_048_a_very_long_note_name_is_cut_and_formula_n_svg_stays_whole_within_127_bytes() {
        let root = tmp("formula-long");
        let long = format!("{}.md", "Long title ".repeat(40));
        let first = formula_name(&root, &long);
        assert!(first.ends_with(" formula 1.svg") && first.starts_with("261125_Long title Long"), "{first}");
        assert!(first.len() >= 120, "as much of the name as fits: {} bytes", first.len());
        assert!(!first.contains("  "), "no blank is left doubled where it was cut: {first}");
        // clashes up to a number with several digits: the number counts in the 127 bytes
        for n in 1..=120 {
            let rel = formula_svg_path(&root, Path::new(&long), (2026, 11, 25)).unwrap();
            fs::write(root.join(&rel), "x").unwrap();
            let name = rel.file_name().unwrap().to_string_lossy().into_owned();
            assert!(name.ends_with(&format!(" formula {n}.svg")) && name.len() <= 127, "{name}");
        }
        // a note name of a single very long word, and one with dots in it (a dot is no extension)
        let word = formula_name(&root, &format!("{}.md", "x".repeat(300)));
        assert!(word.ends_with("x formula 1.svg") || word.ends_with("xx formula 1.svg"), "{word}");
        let dotted = formula_name(&root, &format!("v1.2 {}.md", "y".repeat(200)));
        assert!(dotted.starts_with("261125_v1.2 yyy") && dotted.ends_with("y formula 1.svg"), "{dotted}");
        let _ = fs::remove_dir_all(&root);
    }

    // spec: VAULT-048
    #[test]
    fn vault_048_multi_byte_characters_are_cut_at_a_boundary() {
        let root = tmp("formula-utf8");
        for ch in ["ä", "日", "😀"] {
            let name = formula_name(&root, &format!("{}.md", ch.repeat(100)));
            assert!(name.ends_with(&format!("{ch} formula 1.svg")), "{name}");
            assert!(name.is_char_boundary(name.len()) && name.len() <= 127 && name.len() > 110, "{} bytes", name.len());
            assert!(std::str::from_utf8(name.as_bytes()).is_ok());
        }
        assert_eq!(formula_name(&root, "Übergänge – 日本語.md"), "261125_Übergänge – 日本語 formula 1.svg");
        let _ = fs::remove_dir_all(&root);
    }

    // spec: VAULT-048
    #[test]
    fn vault_048_a_windows_device_name_and_forbidden_characters_are_made_safe() {
        let root = tmp("formula-safe");
        assert_eq!(formula_name(&root, "CON.md"), "261125_CON_ formula 1.svg");
        assert_eq!(formula_name(&root, "261117_nul.md"), "261125_nul_ formula 1.svg");
        assert_eq!(formula_name(&root, "COM1.md"), "261125_COM1_ formula 1.svg");
        // characters that Windows forbids become `-`, those that break a [[link]] go or change
        assert_eq!(formula_name(&root, "Plan: v2? <final>.md"), "261125_Plan- v2- -final- formula 1.svg");
        assert_eq!(formula_name(&root, "A|B^C #1 [x].md"), "261125_A-B-C 1 (x) formula 1.svg");
        // the name is one a [[link]] can hold
        let rel = formula_svg_path(&root, Path::new("A|B^C #1 [x].md"), (2026, 11, 25)).unwrap();
        let s = crate::vault::rel_to_string(&rel);
        assert!(!s.contains(['|', '^', '#', '[', ']']) || s.contains("(x)"), "{s}");
        let _ = fs::remove_dir_all(&root);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_a_formula_name_follows_its_note_when_it_is_still_the_name_made_for_it() {
        let free = |_: &str| false;
        let r = |file: &str, old: &str, new: &str| renamed_formula_name(file, Path::new(old), Path::new(new), free);
        // the date prefix and the number are kept, the note name is the new one
        assert_eq!(r("261125_Thesis formula 3.svg", "a/Thesis.md", "b/Paper.md").as_deref(), Some("261125_Paper formula 3.svg"));
        // the date prefix of a note is no part of its formula name (VAULT-048)
        assert_eq!(r("261125_Thesis formula 1.svg", "260101_Thesis.md", "Paper.md").as_deref(), Some("261125_Paper formula 1.svg"));
        // the same name (a move, or a new date prefix): nothing to rename
        assert_eq!(r("261125_Thesis formula 1.svg", "a/Thesis.md", "b/Thesis.md"), None);
        assert_eq!(r("261125_Thesis formula 1.svg", "260101_Thesis.md", "270202_Thesis.md"), None);
        // a name changed by hand, a formula of another note, a number that is no number, no date prefix
        assert_eq!(r("261125_my equation.svg", "Thesis.md", "Paper.md"), None);
        assert_eq!(r("261125_Other formula 1.svg", "Thesis.md", "Paper.md"), None);
        assert_eq!(r("261125_Thesis formula x.svg", "Thesis.md", "Paper.md"), None);
        assert_eq!(r("261125_Thesis formula 01.svg", "Thesis.md", "Paper.md"), None);
        assert_eq!(r("Thesis formula 1.svg", "Thesis.md", "Paper.md"), None);
        assert_eq!(r("261125_Thesis formula 1.png", "Thesis.md", "Paper.md"), None);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_a_taken_formula_name_counts_up_from_its_number_and_long_names_stay_within_127_bytes() {
        let taken = |n: &str| n == "261125_Paper formula 2.svg" || n == "261125_Paper formula 3.svg";
        assert_eq!(renamed_formula_name("261125_Thesis formula 2.svg", Path::new("Thesis.md"), Path::new("Paper.md"), taken).as_deref(), Some("261125_Paper formula 4.svg"));
        assert_eq!(renamed_formula_name("261125_Thesis formula 1.svg", Path::new("Thesis.md"), Path::new("Paper.md"), taken).as_deref(), Some("261125_Paper formula 1.svg"));
        // the name of a very long note is cut as VAULT-048 says, and the file name stays within 127 bytes
        let long = format!("{}.md", "n".repeat(300));
        let old = formula_svg_name(Path::new("Thesis.md"), 12);
        let name = renamed_formula_name(&format!("261125_{old}"), Path::new("Thesis.md"), Path::new(&long), |_| false).unwrap();
        assert!(name.len() <= 127 && name.ends_with(" formula 12.svg") && name.starts_with("261125_nnn"), "{name} is {} bytes", name.len());
        // and the name made for the long note is found again when that note is renamed
        assert_eq!(renamed_formula_name(&name, Path::new(&long), Path::new("Short.md"), |_| false).as_deref(), Some("261125_Short formula 12.svg"));
    }

    // spec: SEC-041
    #[test]
    fn a_saved_markdown_file_from_outside_is_a_file_and_not_a_note() {
        let d = test_dir::TestDir::new("media-md-attachment");
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &d, "plan\u{202E}.md", b"# x", (2026, 11, 12)).unwrap();
        assert!(rel.to_string_lossy().ends_with("plan.md.txt"), "{rel:?}");
        let kind = crate::vault::kind_of(&rel);
        assert!(!kind.is_note_or_drawing(), "{rel:?} is {kind:?}");
        assert!(matches!(kind, crate::vault::FileKind::Text | crate::vault::FileKind::Other), "{rel:?} is {kind:?}");
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &d, "Sketch.excalidraw.md", b"x", (2026, 11, 12)).unwrap();
        let kind = crate::vault::kind_of(&rel);
        assert!(!kind.is_note_or_drawing(), "{rel:?} is {kind:?}");
        assert!(matches!(kind, crate::vault::FileKind::Text | crate::vault::FileKind::Other), "{rel:?} is {kind:?}");
        assert!(save_bytes(crate::git::TreeGuard::shared_test(), &d, "a.pdf", b"x", (2026, 11, 12)).unwrap().to_string_lossy().ends_with("a.pdf"));
    }
}
