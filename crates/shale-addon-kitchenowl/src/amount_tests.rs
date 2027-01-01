use super::*;

fn parsed(text: &str) -> (Option<String>, Option<Unit>) {
    let amount = read(text).expect("an amount");
    (amount.number, amount.unit)
}

// spec: KOW-019
#[test]
fn kow_019_one_number_and_at_most_one_unit_are_read() {
    let cases = [
        ("2", "2", None),
        ("007", "7", None),
        ("2x", "2", Some(Unit::Piece)),
        ("2 X", "2", Some(Unit::Piece)),
        ("500 g", "500", Some(Unit::G)),
        ("500G", "500", Some(Unit::G)),
        ("3 mg", "3", Some(Unit::Mg)),
        ("1 KG", "1", Some(Unit::Kg)),
        ("250 ml", "250", Some(Unit::Ml)),
        ("2 l", "2", Some(Unit::L)),
        ("0.5 l", "0.5", Some(Unit::L)),
        ("0,5 l", "0.5", Some(Unit::L)),
        ("0,250 kg", "0.250", Some(Unit::Kg)),
        ("1,5", "1.5", None),
        ("12,34", "12.34", None),
        ("1,0000 g", "1.0000", Some(Unit::G)),
        ("1/2", "0.5", None),
        ("3/4 l", "0.75", Some(Unit::L)),
        ("4/2", "2", None),
        ("9/8 kg", "1.125", Some(Unit::Kg)),
    ];
    for (text, number, unit) in cases {
        assert_eq!(parsed(text), (Some(number.to_string()), unit), "{text}");
    }
}

// spec: KOW-019
#[test]
fn kow_019_what_is_not_one_number_and_unit_or_reads_two_ways_stays_text() {
    for text in ["2 bottles", "1 l + 2x", "a handful", "1,000 g", "10.000", "1.000,5 g", "1 000 g", "1..5", "1,", ",5", ".5", "1/3", "1/0", "1 1/2", "1/2/3", "-2", "2 lx", "g", "4 x 40 mm", "grit 120", "1234567890", "½ l"] {
        let amount = read(text).expect("an amount");
        assert_eq!((amount.number, amount.unit), (None, None), "{text}");
        assert_eq!(amount.raw, text);
    }
}

// spec: KOW-019
#[test]
fn kow_019_an_empty_text_is_no_amount_and_raw_is_the_cleaned_text() {
    assert!(read("").is_none() && read("  \n ").is_none() && read("\u{200B}").is_none());
    assert_eq!(read(" 2\n l ").unwrap().raw, "2 l");
    let long = read(&format!("2 {}", "l".repeat(MAX_LIST_RAW))).unwrap();
    assert_eq!((long.raw.chars().count(), long.number), (MAX_LIST_RAW, None));
}
