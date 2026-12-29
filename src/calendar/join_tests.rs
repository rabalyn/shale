//! The join link of an event (CAL-055).

use super::link;
use crate::calendar::ics::{parse_ics, Event};

fn event(lines: &str) -> Event {
    parse_ics(&format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:u\r\nDTSTART:20261226T160000Z\r\nSUMMARY:S\r\n{lines}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")).remove(0)
}

fn found(lines: &str) -> Option<String> {
    link(&event(lines)).map(str::to_string)
}

const TEAMS: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x/0?context=1";

// spec: CAL-055
#[test]
fn cal_055_the_meeting_property_wins_and_a_video_conference_before_others() {
    let lines =
        "CONFERENCE;VALUE=URI;FEATURE=PHONE:https://dial.example.com/1\r\nCONFERENCE;VALUE=URI;FEATURE=\"AUDIO,VIDEO\":https://video.example.com/room\r\nX-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\nURL:https://zoom.us/j/1";
    assert_eq!(found(lines).as_deref(), Some("https://video.example.com/room"));
    assert_eq!(found("X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\nURL:https://zoom.us/j/1").as_deref(), Some("https://meet.google.com/abc-defg-hij"));
    for name in ["X-MICROSOFT-SKYPETEAMSMEETINGURL", "X-MICROSOFT-ONLINEMEETINGEXTERNALLINK"] {
        assert_eq!(found(&format!("{name}:{TEAMS}")).as_deref(), Some(TEAMS), "{name}");
    }
    // neither a reminder's property nor one that is no https address
    assert_eq!(found("LOCATION:Room\r\nCONFERENCE:tel:+1-555\r\nX-GOOGLE-CONFERENCE:javascript:alert(1)\r\nBEGIN:VALARM\r\nCONFERENCE:https://alarm.example.com/x\r\nEND:VALARM"), None);
}

// spec: CAL-055
#[test]
fn cal_055_a_known_service_is_found_in_url_location_then_description() {
    for address in [
        "https://us02web.zoom.us/j/123?pwd=a",
        TEAMS,
        "https://teams.live.com/meet/9",
        "https://meet.google.com/abc-defg-hij",
        "https://acme.webex.com/meet/jane",
        "https://acme.webex.com/acme/j.php?MTID=m1",
        "https://meet.jit.si/Room",
        "https://bbb.example.com/b/abc-def-ghi",
        "https://bbb.example.com/rooms/abc-def-ghi-jkl/join",
        "https://global.gotomeeting.com/join/123",
        "https://cloud.example.com/call/a1b2c3d4",
        "https://cloud.example.com/index.php/call/a1b2c3d4",
    ] {
        assert_eq!(found(&format!("LOCATION:Room 4\r\nDESCRIPTION:Join here: <{address}>.")).as_deref(), Some(address), "{address}");
    }
    let both = "URL:https://zoom.us/j/1\r\nLOCATION:https://zoom.us/j/2\r\nDESCRIPTION:https://zoom.us/j/3";
    assert_eq!(found(both).as_deref(), Some("https://zoom.us/j/1"));
    assert_eq!(found("LOCATION:Zoom (https://zoom.us/j/2)\r\nDESCRIPTION:https://zoom.us/j/3").as_deref(), Some("https://zoom.us/j/2"));
    for address in
        ["http://zoom.us/j/1", "https://zoom.us.evil.example/j/1", "https://evilzoom.us/j/1", "https://zoom.us/pricing", "https://meet.google.com/", "https://example.com/call/x", "https://example.com/b/shop", "https://user@zoom.us/j/1"]
    {
        assert_eq!(found(&format!("LOCATION:Room 4\r\nDESCRIPTION:{address}")), None, "{address}");
    }
}

// spec: CAL-055
#[test]
fn cal_055_the_url_is_the_join_link_only_with_no_other_sign() {
    assert_eq!(found("URL:https://example.com/m").as_deref(), Some("https://example.com/m"));
    assert_eq!(found("URL:https://example.com/m\r\nLOCATION:Room 4"), None);
    assert_eq!(found("URL:mailto:a@example.com"), None);
}
