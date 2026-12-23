//! Where an original says it was taken: the GPS fields of its EXIF, or, when they stand only there, the coordinates of
//! its XMP (EXT-451).

use super::tags::{self, Entry, Value};
use super::Meta;
use crate::limits::MAX_PICTURE_METADATA_BYTES;

/// The XMP namespace of the EXIF properties.
const EXIF_NS: &str = "http://ns.adobe.com/exif/1.0/";

pub(super) enum Place {
    /// The GPS fields to write.
    Found(Vec<Entry>),
    None,
    /// Something that could name a place is there and can't be read.
    Unreadable,
}

pub(super) fn find(meta: &Meta) -> Place {
    let facts = tags::facts(&meta.exif);
    if !facts.place.is_empty() {
        return Place::Found(facts.place);
    }
    let mut unreadable = meta.unread || facts.unreadable;
    for packet in &meta.xmp {
        match from_xmp(packet) {
            Ok(Some(entries)) => return Place::Found(entries),
            Ok(None) => {}
            Err(()) => unreadable = true,
        }
    }
    if unreadable {
        Place::Unreadable
    } else {
        Place::None
    }
}

fn from_xmp(packet: &[u8]) -> Result<Option<Vec<Entry>>, ()> {
    if packet.len() > MAX_PICTURE_METADATA_BYTES {
        return Err(());
    }
    let text = std::str::from_utf8(packet).map_err(|_| ())?;
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0' || c == '\u{feff}');
    let doc = crate::xml_limits::parse(text).map_err(|_| ())?;
    let (mut latitude, mut longitude) = (None, None);
    for node in doc.descendants().filter(|n| n.is_element()) {
        let attributes = node.attributes().filter(|a| a.namespace() == Some(EXIF_NS)).map(|a| (a.name(), a.value()));
        let element = (node.tag_name().namespace() == Some(EXIF_NS)).then(|| (node.tag_name().name(), node.text().unwrap_or("")));
        for (name, value) in attributes.chain(element) {
            match name {
                "GPSLatitude" => latitude = Some(coordinate(value, ('N', 'S'), 90).ok_or(())?),
                "GPSLongitude" => longitude = Some(coordinate(value, ('E', 'W'), 180).ok_or(())?),
                _ => {}
            }
        }
    }
    match (latitude, longitude) {
        (Some((lat_ref, lat)), Some((lon_ref, lon))) => Ok(Some(vec![
            Entry { tag: 0, value: Value::Bytes(vec![2, 3, 0, 0]) },
            Entry { tag: 1, value: Value::Ascii(vec![lat_ref]) },
            Entry { tag: 2, value: Value::Rational(lat) },
            Entry { tag: 3, value: Value::Ascii(vec![lon_ref]) },
            Entry { tag: 4, value: Value::Rational(lon) },
        ])),
        (None, None) => Ok(None),
        _ => Err(()),
    }
}

type Coordinate = (u8, Vec<(u32, u32)>);

/// A coordinate as XMP writes it: `DDD,MM,SSk` or `DDD,MM.mmk` with the hemisphere `k`.
fn coordinate(text: &str, hemispheres: (char, char), most: u32) -> Option<Coordinate> {
    let text = text.trim();
    let hemisphere = text.chars().last()?;
    if hemisphere != hemispheres.0 && hemisphere != hemispheres.1 {
        return None;
    }
    let mut parts = text.strip_suffix(hemisphere)?.split(',');
    let degrees: u32 = parts.next()?.parse().ok().filter(|d| *d <= most)?;
    let part = |text: &str, scale: u32| -> Option<(u32, u32)> {
        let number: f64 = text.parse().ok().filter(|n| (0.0..60.0).contains(n))?;
        Some(((number * f64::from(scale)).round() as u32, scale))
    };
    let (minutes, seconds) = (parts.next()?, parts.next());
    let values = match seconds {
        Some(seconds) => vec![(degrees, 1), part(minutes, 1)?, part(seconds, 10_000)?],
        None => vec![(degrees, 1), part(minutes, 1_000_000)?, (0, 1)],
    };
    parts.next().is_none().then_some((hemisphere as u8, values))
}
