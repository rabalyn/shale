//! A value longer than one entry of `device/state` may be (EXT-485): it is kept as parts under their own keys, with a head
//! under the key itself. The keys of a document that uses this have no `#`.

use super::MAX_STATE_ENTRY;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const PARTS: &str = "$parts";
const TAG: &str = "$tag";
/// The characters of one part: at most six bytes each as JSON, so that a part always fits into an entry.
const PART_CHARS: usize = 64 * 1024;

/// FNV-1a, to tell the parts of one content from those of another.
fn tag_of(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

/// The entries of `value` under `key`: itself, or its parts and then the head.
pub fn split_entry(key: &str, value: Value) -> Vec<(String, Value)> {
    let text = value.to_string();
    if text.len() <= MAX_STATE_ENTRY {
        return vec![(key.to_string(), value)];
    }
    let tag = tag_of(&text);
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(String, Value)> = chars.chunks(PART_CHARS).enumerate().map(|(i, c)| (format!("{key}#{tag}#{i}"), Value::String(c.iter().collect()))).collect();
    let count = out.len();
    out.push((key.to_string(), json!({ PARTS: count, TAG: tag })));
    out
}

/// The values of a document as [`split_entry`] wrote them. Parts that no head names are left out.
pub fn join_entries(mut entries: BTreeMap<String, Value>) -> Result<BTreeMap<String, Value>, String> {
    let heads: Vec<String> = entries.keys().filter(|k| !k.contains('#')).cloned().collect();
    let mut out = BTreeMap::new();
    for key in heads {
        let Some(value) = entries.remove(&key) else { continue };
        let (Some(count), Some(tag)) = (value.get(PARTS).and_then(Value::as_u64), value.get(TAG).and_then(Value::as_str)) else {
            out.insert(key, value);
            continue;
        };
        let broken = || format!("the parts of {key:?} are not all there");
        let mut text = String::new();
        for i in 0..count {
            let part = entries.remove(&format!("{key}#{tag}#{i}")).ok_or_else(broken)?;
            text.push_str(part.as_str().ok_or_else(broken)?);
        }
        out.insert(key.clone(), serde_json::from_str(&text).map_err(|_| broken())?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-485
    #[test]
    fn ext_485_a_value_longer_than_an_entry_is_kept_in_parts_and_comes_back_whole() {
        let big = json!({"addresses": ["\u{1}ä\"".repeat(200_000)]});
        let parts = split_entry("7", big.clone());
        assert!(parts.len() > 2, "{}", parts.len());
        assert!(parts.iter().all(|(_, v)| v.to_string().len() <= MAX_STATE_ENTRY));
        assert_eq!(parts.last().unwrap().0, "7", "the head comes after the parts");
        let mut held: BTreeMap<String, Value> = parts.into_iter().collect();
        held.insert("8".into(), json!(true));
        held.insert("9#0000000000000000#0".into(), json!("left over"));
        let back = join_entries(held.clone()).unwrap();
        assert_eq!(back, BTreeMap::from([("7".to_string(), big), ("8".to_string(), json!(true))]));
        let a_part = held.keys().find(|k| k.starts_with("7#")).unwrap().clone();
        held.remove(&a_part);
        assert!(join_entries(held).is_err(), "a missing part is not read as a shorter value");
    }
}
