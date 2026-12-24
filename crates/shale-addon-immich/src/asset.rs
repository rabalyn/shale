//! One asset of Immich, read from an answer that is not trusted: every value may be missing or of another type. Only the values that are
//! shown, and the checksum and size of the original that a download is checked with, are read; the coordinates of a picture are never read, so nothing that leaves this module can hold them (IMM-007).

use crate::account::Base;
use crate::clean;
use base64::Engine as _;
use serde_json::Value;
use shale_source_protocol::{MAX_LINK_FIELD_TEXT, MAX_LINK_LINE, MAX_LINK_TAGS};

/// A description that is at most this long, on one line, labels a link (IMM-006).
const SHORT: usize = 60;

/// The most people named on a card.
const MAX_PEOPLE: usize = 20;

/// The endings and types of the files that every browser shows: for them Immich's "full size" is the file as it came.
const WEB_ENDINGS: [&str; 8] = ["jpg", "jpeg", "jpe", "png", "webp", "gif", "avif", "bmp"];
const WEB_TYPES: [&str; 7] = ["image/jpeg", "image/png", "image/webp", "image/gif", "image/avif", "image/bmp", "image/x-ms-bmp"];

/// The endings and types of the files that Immich converts into a picture of full size: HEIC, TIFF and RAW.
const CONVERTED_ENDINGS: [&str; 28] = ["heic", "heif", "hif", "tif", "tiff", "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "raw", "rwl", "srw", "x3f", "3fr", "fff", "iiq", "erf", "mef", "mrw"];
const CONVERTED_TYPES: [&str; 4] = ["image/heic", "image/heif", "image/tiff", "image/x-adobe-dng"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    Picture,
    Video,
    Other,
}

impl Media {
    pub fn word(self) -> &'static str {
        match self {
            Media::Picture => "Picture",
            Media::Video => "Video",
            Media::Other => "File",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub id: String,
    pub media: Media,
    pub trashed: bool,
    /// The original's file name, cleaned.
    pub name: String,
    mime: String,
    value: Value,
}

/// Whether `id` is a uuid: nothing else is ever put into a path.
pub fn is_uuid(id: &str) -> bool {
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// The id of the asset whose page `url` is, on the Immich at `base`: exactly `<base>/photos/<uuid>`.
pub fn asset_of<'a>(base: &Base, url: &'a str) -> Option<&'a str> {
    base.below(url)?.strip_prefix("/photos/").filter(|id| is_uuid(id))
}

fn line(value: &Value, max: usize) -> String {
    clean::line(value.as_str().unwrap_or_default(), max)
}

/// A number above zero.
fn positive(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && *n > 0.0)
}

fn rounded(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

/// The day and, when there is one, the time of day of a time text of Immich.
fn day_and_time(text: &str) -> Option<String> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let day = text.get(..10)?;
    let parts: Vec<&str> = day.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || !parts.iter().all(|p| digits(p)) {
        return None;
    }
    let time = text.get(11..16).filter(|t| t.split(':').count() == 2 && t.split(':').all(|p| p.len() == 2 && digits(p)));
    Some(time.map_or_else(|| day.to_string(), |t| format!("{day} {t}")))
}

/// A size in bytes as a person reads it.
fn readable(bytes: u64) -> String {
    for (unit, name) in [(1_000_000_000, "GB"), (1_000_000, "MB"), (1_000, "kB")] {
        if bytes >= unit {
            return format!("{}.{} {name}", bytes / unit, bytes % unit / (unit / 10));
        }
    }
    format!("{bytes} bytes")
}

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

impl Asset {
    /// None for an answer without a proper id: no path is ever built from anything else.
    pub fn from_value(value: &Value) -> Option<Asset> {
        let id = value["id"].as_str().filter(|id| is_uuid(id))?.to_string();
        let media = match value["type"].as_str() {
            Some("IMAGE") => Media::Picture,
            Some("VIDEO") => Media::Video,
            _ => Media::Other,
        };
        let name = line(&value["originalFileName"], MAX_LINK_LINE);
        let mime = line(&value["originalMimeType"], MAX_LINK_LINE).to_ascii_lowercase();
        Some(Asset { id, media, trashed: value["isTrashed"] == true, name, mime, value: value.clone() })
    }

    fn exif(&self, key: &str) -> &Value {
        &self.value["exifInfo"][key]
    }

    /// The name of a file made of this asset: never empty, never a path.
    pub fn file_name(&self) -> String {
        let name = self.name.replace(['/', '\\'], "-");
        if matches!(name.as_str(), "" | "." | "..") {
            "picture".into()
        } else {
            name
        }
    }

    /// Whether Immich makes a picture of full size from this file; for any other its "full size" may be the file as it came,
    /// with its location (IMM-008). Unknown types count as not converted.
    pub fn converted(&self) -> bool {
        let ending = ending(&self.name);
        let web = WEB_TYPES.contains(&self.mime.as_str()) || WEB_ENDINGS.contains(&ending.as_str());
        !web && (CONVERTED_TYPES.contains(&self.mime.as_str()) || CONVERTED_ENDINGS.contains(&ending.as_str()))
    }

    /// The description when it is short enough to label a link.
    fn short_description(&self) -> Option<String> {
        let raw = self.exif("description").as_str()?.trim();
        let short = !raw.contains(['\n', '\r']) && raw.chars().count() <= SHORT;
        Some(clean::line(raw, SHORT)).filter(|text| short && !text.is_empty())
    }

    /// The label of a link: the short description, else the file name without its ending (IMM-006); and whether it is the former.
    pub fn label(&self) -> (String, bool) {
        if let Some(text) = self.short_description() {
            return (text, true);
        }
        let stem = self.name.rsplit_once('.').map_or(self.name.as_str(), |(stem, _)| stem);
        let text = [stem, self.name.as_str(), self.media.word()].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
        (text.to_string(), false)
    }

    /// Day and time taken, in the time of the place.
    pub fn taken(&self) -> String {
        let times = [&self.value["localDateTime"], self.exif("dateTimeOriginal"), &self.value["fileCreatedAt"]];
        times.into_iter().find_map(|t| day_and_time(t.as_str()?)).unwrap_or_default()
    }

    pub fn day(&self) -> String {
        self.taken().chars().take(10).collect()
    }

    pub fn city(&self) -> String {
        line(self.exif("city"), MAX_LINK_LINE)
    }

    /// What a word of a search of several is compared with (IMM-014): the file name, the whole description, the day, the city, the
    /// country and the kind.
    pub fn searched(&self) -> [String; 6] {
        let description = self.exif("description").as_str().unwrap_or_default().to_string();
        [self.name.clone(), description, self.day(), self.city(), line(self.exif("country"), MAX_LINK_LINE), self.media.word().into()]
    }

    pub fn place(&self) -> String {
        let parts = ["city", "state", "country"].map(|key| line(self.exif(key), MAX_LINK_LINE));
        parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
    }

    pub fn camera(&self) -> String {
        let (make, model) = (line(self.exif("make"), MAX_LINK_LINE), line(self.exif("model"), MAX_LINK_LINE));
        if model.starts_with(&make) {
            model
        } else {
            format!("{make} {model}").trim().to_string()
        }
    }

    pub fn lens(&self) -> String {
        line(self.exif("lensModel"), MAX_LINK_LINE)
    }

    /// For example "1/250 s · f/2.8 · ISO 100 · 35 mm".
    pub fn exposure(&self) -> String {
        let time = line(self.exif("exposureTime"), 20);
        let parts = [
            (!time.is_empty()).then(|| format!("{time} s")),
            positive(self.exif("fNumber")).map(|n| format!("f/{}", rounded(n))),
            positive(self.exif("iso")).map(|n| format!("ISO {n}")),
            positive(self.exif("focalLength")).map(|n| format!("{} mm", rounded(n))),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }

    pub fn pixels(&self) -> String {
        let pair = |width: &Value, height: &Value| Some((width.as_u64().filter(|n| *n > 0)?, height.as_u64().filter(|n| *n > 0)?));
        let said = pair(&self.value["width"], &self.value["height"]).or_else(|| pair(self.exif("exifImageWidth"), self.exif("exifImageHeight")));
        said.map(|(w, h)| format!("{w} × {h} pixels")).unwrap_or_default()
    }

    pub fn bytes(&self) -> String {
        self.exif("fileSizeInByte").as_u64().map(readable).unwrap_or_default()
    }

    /// The SHA-1 of the original's bytes as lowercase hex, from Immich's base64 `checksum` (IMM-009). None for a file of an external
    /// library (`libraryId` is set): Immich makes its checksum of the text `path:<path>`, not of the bytes. None also when the checksum is
    /// hidden or malformed.
    pub fn sha1_hex(&self) -> Option<String> {
        if !self.value["libraryId"].is_null() {
            return None;
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(self.value["checksum"].as_str()?).ok()?;
        (bytes.len() == 20).then(|| bytes.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// The size of the original as Immich read it, when it is known.
    pub fn size(&self) -> Option<u64> {
        self.exif("fileSizeInByte").as_u64().filter(|n| *n > 0)
    }

    fn list(&self, key: &str) -> &[Value] {
        self.value[key].as_array().map(Vec::as_slice).unwrap_or_default()
    }

    /// The named people that are not hidden.
    pub fn people(&self) -> String {
        let shown = self.list("people").iter().filter(|p| p["isHidden"] != true);
        let names: Vec<String> = shown.map(|p| line(&p["name"], MAX_LINK_LINE)).filter(|n| !n.is_empty()).take(MAX_PEOPLE).collect();
        clean::line(&names.join(", "), MAX_LINK_FIELD_TEXT)
    }

    /// The tags by their full path.
    pub fn tags(&self) -> Vec<String> {
        self.list("tags").iter().map(|t| line(&t["value"], MAX_LINK_LINE)).filter(|t| !t.is_empty()).take(MAX_LINK_TAGS).collect()
    }

    pub fn description(&self) -> String {
        clean::block(self.exif("description").as_str().unwrap_or_default(), MAX_LINK_FIELD_TEXT)
    }
}

#[cfg(test)]
#[path = "asset_tests.rs"]
mod tests;
