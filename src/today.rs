//! Today's date as a name. Core service, EXT-040: the trash, the mail store, the recovery folder
//! and the importers name folders and records with it.

/// Today as `YYYY-MM-DD` (local time), for names of backups and quarantined files.
pub fn today_string() -> String {
    let (y, m, d) = crate::calendar::time::civil_from_days(crate::calendar::time::today());
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-040
    #[test]
    fn today_is_a_sortable_date_name() {
        let t = today_string();
        let b = t.as_bytes();
        assert_eq!(b.len(), 10, "{t}");
        assert!(b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }), "{t}");
    }
}
