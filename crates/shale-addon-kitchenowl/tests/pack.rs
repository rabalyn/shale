//! The pictures of the add-on (KOW-020, KOW-021): the table of KitchenOwl's icon names, the drawings and the pack agree, and the pack
//! keeps the limits of EXT-574.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;

fn file(parts: &[&str]) -> String {
    let path = parts.iter().fold(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("icons"), |path, part| path.join(part));
    std::fs::read_to_string(path).unwrap()
}

struct Row {
    name: String,
    source: String,
    picture: String,
    quality: String,
}

fn table() -> Vec<Row> {
    let text = file(&["icons.tsv"]);
    let rows = text.lines().skip(1).map(|line| {
        let cells: Vec<&str> = line.split('\t').collect();
        assert_eq!(cells.len(), 5, "{line}");
        Row { name: cells[0].into(), source: cells[2].into(), picture: cells[3].into(), quality: cells[4].into() }
    });
    rows.collect()
}

fn pack() -> Value {
    serde_json::from_str(&file(&["pack", "icons.json"])).unwrap()
}

// spec: KOW-020
#[test]
fn kow_020_every_one_of_the_404_names_is_in_the_table_and_the_pack() {
    let rows = table();
    let names: BTreeSet<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!((rows.len(), names.len()), (404, 404));
    let pack = pack();
    let packed: BTreeSet<&str> = pack["pictures"].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(packed, names);
}

// spec: KOW-021
#[test]
fn kow_021_the_table_and_the_pack_agree_on_each_picture() {
    let (pack, tabler): (Value, Value) = (pack(), serde_json::from_str(&file(&["tabler.json"])).unwrap());
    for row in table() {
        let entry = &pack["pictures"][row.name.as_str()];
        let drawn = !entry["paths"].as_array().unwrap().is_empty();
        assert_eq!(drawn, row.quality != "none", "{}", row.name);
        assert_eq!(entry["stand_in"] == true, row.quality == "stand_in", "{}", row.name);
        assert!(["fits", "close", "stand_in", "none"].contains(&row.quality.as_str()), "{}", row.name);
        match row.source.as_str() {
            "own" => assert!(!file(&["own", &format!("{}.svg", row.picture)]).is_empty()),
            "tabler" => assert_eq!(tabler["pictures"][row.picture.as_str()], entry["paths"], "{}", row.name),
            source => assert_eq!((source, row.picture.as_str(), drawn), ("-", "-", false), "{}", row.name),
        }
    }
}

// spec: KOW-021
#[test]
fn kow_021_each_drawing_is_used_and_the_licences_are_there() {
    let used: BTreeSet<String> = table().into_iter().filter(|r| r.source == "own").map(|r| format!("{}.svg", r.picture)).collect();
    let own = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("icons").join("own");
    let drawings: BTreeSet<String> = std::fs::read_dir(own).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(drawings, used);
    let licences = file(&["pack", "LICENSES.txt"]);
    assert!(licences.contains("Tabler") && licences.contains("MIT"));
    assert!(file(&["LICENSE-MIT"]).contains("MIT") && !file(&["LICENSE-tabler"]).is_empty());
}

// spec: KOW-020
#[test]
fn kow_020_the_pack_keeps_the_limits_of_the_protocol() {
    assert!(file(&["pack", "icons.json"]).len() <= 512 * 1024);
    let pack = pack();
    assert_eq!(pack["grid"], 24);
    assert!((1.0..=3.0).contains(&pack["line"].as_f64().unwrap()));
    let pictures = pack["pictures"].as_object().unwrap();
    assert!(pictures.len() <= 1000);
    for (name, picture) in pictures {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-';
        assert!(!name.is_empty() && name.len() <= 64 && name.chars().all(plain), "{name}");
        let paths: Vec<&str> = picture["paths"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        assert!(paths.iter().map(|p| p.len()).sum::<usize>() <= 4096, "{name}");
        assert!(paths.iter().flat_map(|p| p.chars()).filter(char::is_ascii_alphabetic).count() <= 200, "{name}");
        for path in paths {
            assert!(path.chars().all(|c| "MLHVCZ. ".contains(c) || c.is_ascii_digit()), "{name}: {path}");
            let numbers = path.split(|c: char| c == ' ' || c.is_ascii_alphabetic()).filter(|n| !n.is_empty());
            assert!(numbers.map(|n| n.parse::<f64>().unwrap()).all(|n| (0.0..=24.0).contains(&n)), "{name}: {path}");
        }
    }
}
