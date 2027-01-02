//! DATA-064: a calendar file of the vault on a drive that is away.

use super::local_save;
use crate::calendar::ics::Event;

// spec: DATA-064
#[test]
fn data_064_a_calendar_of_the_vault_is_not_written_to_a_drive_that_is_away() {
    // the break: `local_write` without `refuse_write`
    let d = test_dir::TestDir::new("calendar-drive");
    crate::git::drives::testing::away_drive(&d, "Drive");
    let file = d.join("Drive").join("cal").join("home.ics");
    let event = Event { uid: "e1".into(), summary: "Dentist".into(), start: 1_800_000_000, end: 1_800_003_600, ..Default::default() };
    let e = local_save(&file, Some(&d), "Home", &[event]).unwrap_err();
    assert!(e.contains("is away now"), "{e}");
    assert_eq!(std::fs::read_dir(d.join("Drive")).unwrap().count(), 0);
}
