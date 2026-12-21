//! Tests of the message when the window cannot open (BUILD-079, BUILD-080). Nothing here needs a broken machine: the mapping from what
//! the session and the system say to the text takes its inputs, and the ways to show it take their senders.

use super::desk::{choose, Way};
use super::*;
use std::cell::Cell;
use std::path::PathBuf;

fn failure(cause: Cause) -> Failure {
    Failure::new(cause, "the system's words")
}

fn message(cause: Cause) -> Message {
    Message::of(&failure(cause), None)
}

/// Every cause there is on this system.
fn causes() -> Vec<Cause> {
    Vec::from([
        Cause::Graphics,
        Cause::Other,
        Cause::Closed,
        #[cfg(target_os = "linux")]
        Cause::NoDisplay,
        #[cfg(target_os = "linux")]
        Cause::Connection,
        #[cfg(target_os = "linux")]
        Cause::Keyboard(KeyboardLib::Core),
        #[cfg(target_os = "linux")]
        Cause::Keyboard(KeyboardLib::X11),
    ])
}

// spec: BUILD-079
#[test]
fn build_079_a_window_that_did_not_open_and_one_that_had_to_close_start_with_different_sentences() {
    assert!(message(Cause::Other).title.starts_with("Shale could not open its window"));
    assert!(message(Cause::Graphics).title.starts_with("Shale could not open its window: "));
    assert_eq!(message(Cause::Closed).title, "Shale had to close its window.");
    for cause in causes() {
        let m = message(cause);
        assert!(m.title.starts_with("Shale "), "{cause:?}: a sentence about Shale first");
        assert!(m.title.ends_with('.'), "{cause:?}: {}", m.title);
        assert!(m.body.contains("What to try:"), "{cause:?}: what to try is said: {}", m.body);
        assert!(!m.title.contains('\u{2014}') && !m.body.contains('\u{2014}'), "{cause:?}: no em dash");
    }
}

// spec: BUILD-079
#[test]
fn build_079_the_terminal_gets_the_title_what_is_missing_what_to_try_and_the_details_line() {
    let text = message(Cause::Other).terminal();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert_eq!(lines[0], "shale: Shale could not open its window.");
    assert!(lines[2].starts_with("What to try: "), "{text}");
    assert_eq!(lines[3], "Details: the system's words");
    // no details, no line for them
    assert_eq!(Message::of(&Failure::new(Cause::Other, ""), None).terminal().lines().count(), 3);
}

// spec: BUILD-079, BUILD-080
#[test]
fn build_080_the_dialog_text_of_the_desktop_has_no_details_and_starts_with_a_letter() {
    for cause in causes() {
        let m = message(cause);
        let dialog = m.dialog_text();
        assert!(!dialog.contains("the system's words") && !m.body.contains("the system's words"), "{cause:?}: the raw details stay on the terminal");
        assert!(dialog.starts_with(&m.title), "{cause:?}: {dialog}");
        assert!(dialog.chars().next().is_some_and(char::is_alphabetic), "{cause:?}: a dialog program must not read the text as an option");
        assert!(m.title.chars().next().is_some_and(char::is_alphabetic));
    }
}

// spec: BUILD-079
#[test]
fn build_079_a_graphics_error_is_the_graphics_a_window_that_was_open_is_closed_and_the_rest_is_other() {
    assert_eq!(run_cause("WGPU error: No suitable adapter found", false), Cause::Graphics);
    assert_eq!(run_cause("WGPU error: No suitable adapter found", true), Cause::Closed, "an open window is never a graphics start failure");
    assert_eq!(run_cause("winit error: the OS cannot make a window", false), Cause::Other);
    assert_eq!(run_cause("app creation error: x", false), Cause::Other);
    assert_eq!(run_cause("anything", true), Cause::Closed);
}

// spec: BUILD-079
#[test]
fn build_079_the_event_loop_returning_success_is_a_failure_when_an_error_was_logged_or_no_window_ever_opened() {
    let text = || "WGPU error: no adapter".to_string();
    // an error was logged and the loop returned success: the toolkit's own way
    assert_eq!(outcome_of(Ok(()), Some(text()), false), Some(Failure::new(Cause::Graphics, text())));
    assert_eq!(outcome_of(Ok(()), Some(text()), true), Some(Failure::new(Cause::Closed, text())), "opened versus not opened");
    // an error as the result (the other systems)
    assert_eq!(outcome_of(Err("boom".to_string()), None, false), Some(Failure::new(Cause::Other, "boom")));
    // success with no error and a window that was open: the person closed it
    assert_eq!(outcome_of(Ok(()), None, true), None);
    // success with no error and no window: also a failure
    let none = outcome_of(Ok(()), None, false).expect("a failure");
    assert_eq!(none.cause, Cause::Other);
    assert!(!none.details.is_empty());
}

// spec: BUILD-079
#[test]
fn build_079_the_home_folder_is_replaced_and_the_details_are_limited() {
    let home = PathBuf::from("/home/ann");
    let one = |raw: &str| clean_details(raw, Some(&home));
    assert_eq!(one("cannot read /home/ann/.config/x and /home/ann"), "cannot read ~/.config/x and ~");
    assert_eq!(one("/home/anna/x stays, it is another folder"), "/home/anna/x stays, it is another folder");
    assert_eq!(one("a\nb\r\n\tc\0d"), "a b c d", "line breaks and control characters become one space");
    assert_eq!(clean_details("/x/y", Some(Path::new("/"))), "/x/y", "a home of one character replaces nothing");
    assert_eq!(clean_details("/home/ann/x", None), "/home/ann/x");
    // a Windows home, in both spellings of the separator
    let win = PathBuf::from(r"C:\Users\Ann");
    assert_eq!(clean_details(r"C:\Users\Ann\AppData and C:/Users/Ann/x", Some(&win)), r"~\AppData and ~/x");
    // the length is limited in characters, not bytes
    let long = "é".repeat(MAX_DETAILS + 50);
    let cut = one(&long);
    assert_eq!(cut.chars().count(), MAX_DETAILS);
    assert!(cut.ends_with('…'));
    assert_eq!(one(&"x".repeat(MAX_DETAILS)).chars().count(), MAX_DETAILS, "a text of exactly the limit is not cut");
}

// spec: BUILD-079
#[test]
fn build_079_the_message_names_no_home_folder_in_its_details() {
    let home = PathBuf::from("/home/ann");
    let m = Message::of(&Failure::new(Cause::Other, "no such file /home/ann/Notes/secret.md"), Some(&home));
    assert!(m.terminal().contains("Details: no such file ~/Notes/secret.md"), "{}", m.terminal());
    assert!(!m.terminal().contains("/home/ann"));
}

// spec: BUILD-079
#[test]
fn build_079_every_failure_ends_with_the_exit_code_1() {
    assert_eq!(EXIT_CODE, 1);
}

// spec: BUILD-080
#[test]
fn build_080_the_first_way_that_works_is_the_only_one() {
    let m = message(Cause::Other);
    let second_called = Cell::new(false);
    let way = choose(
        &m,
        false,
        |_, _| Ok(()),
        |_, _| {
            second_called.set(true);
            Ok("zenity".to_string())
        },
    );
    assert_eq!(way, Way::First);
    assert!(!second_called.get(), "the program is not started when the notification worked");
}

// spec: BUILD-080
#[test]
fn build_080_when_the_first_way_fails_the_second_is_tried_and_when_both_fail_only_the_terminal_remains() {
    let m = message(Cause::Other);
    assert_eq!(choose(&m, false, |_, _| Err("no bus".to_string()), |_, _| Ok("kdialog".to_string())), Way::Second("kdialog".to_string()));
    assert_eq!(choose(&m, false, |_, _| Err("no bus".to_string()), |_, _| Err("none found".to_string())), Way::Nothing);
}

// spec: BUILD-080
#[test]
fn build_080_a_run_of_the_testing_aids_says_nothing_on_the_desktop() {
    let m = message(Cause::Graphics);
    let touched = Cell::new(0);
    let way = choose(
        &m,
        true,
        |_, _| {
            touched.set(touched.get() + 1);
            Ok(())
        },
        |_, _| {
            touched.set(touched.get() + 1);
            Ok("zenity".to_string())
        },
    );
    assert_eq!(way, Way::Skipped);
    assert_eq!(touched.get(), 0, "neither way is tried");
}

// spec: BUILD-080
#[test]
fn build_080_the_desktop_gets_the_title_and_the_body_and_the_dialog_the_whole_text() {
    let m = message(Cause::Other);
    let seen = std::cell::RefCell::new(Vec::new());
    choose(
        &m,
        false,
        |t, b| {
            seen.borrow_mut().push((t.to_string(), b.to_string()));
            Err("x".to_string())
        },
        |t, x| {
            seen.borrow_mut().push((t.to_string(), x.to_string()));
            Err("x".to_string())
        },
    );
    let seen = seen.into_inner();
    assert_eq!(seen[0], (m.title.clone(), m.body.clone()));
    assert_eq!(seen[1], (m.title.clone(), m.dialog_text()));
}

#[cfg(target_os = "linux")]
mod linux {
    use super::super::capture;
    use super::super::desk::{dialog_args, first_program, start_dialog, with_limit};
    use super::super::session::{preflight_with, Session};
    use super::*;
    use std::time::Duration;

    fn vars(list: &[(&str, &str)]) -> Session {
        let list: Vec<(String, String)> = list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Session::from_vars(move |name| list.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()))
    }

    fn all_there(_: KeyboardLib) -> bool {
        true
    }

    // spec: BUILD-079
    #[test]
    fn build_079_no_display_variable_is_a_start_without_a_desktop_session() {
        let none = preflight_with(vars(&[]), all_there).expect("a failure");
        assert_eq!(none.cause, Cause::NoDisplay);
        // the same rule as winit: an empty value counts as not set
        assert_eq!(preflight_with(vars(&[("DISPLAY", ""), ("WAYLAND_DISPLAY", ""), ("WAYLAND_SOCKET", "")]), all_there).map(|f| f.cause), Some(Cause::NoDisplay));
        for ok in [&[("DISPLAY", ":0")][..], &[("WAYLAND_DISPLAY", "wayland-0")], &[("WAYLAND_SOCKET", "3")], &[("WAYLAND_DISPLAY", ""), ("WAYLAND_SOCKET", "3")]] {
            assert_eq!(preflight_with(vars(ok), all_there), None, "{ok:?}");
        }
        let m = message(Cause::NoDisplay);
        assert_eq!(m.title, "Shale could not open its window: there is no screen.");
        assert!(m.body.contains("without a desktop session"), "{}", m.body);
    }

    // spec: BUILD-079
    #[test]
    fn build_079_a_missing_keyboard_library_is_found_before_the_event_loop_is_made() {
        let x11 = vars(&[("DISPLAY", ":0")]);
        let wayland = vars(&[("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")]);
        let core_missing = |lib: KeyboardLib| lib != KeyboardLib::Core;
        let x11_missing = |lib: KeyboardLib| lib != KeyboardLib::X11;
        assert_eq!(preflight_with(x11, core_missing).map(|f| f.cause), Some(Cause::Keyboard(KeyboardLib::Core)));
        assert_eq!(preflight_with(wayland, core_missing).map(|f| f.cause), Some(Cause::Keyboard(KeyboardLib::Core)));
        assert_eq!(preflight_with(x11, x11_missing).map(|f| f.cause), Some(Cause::Keyboard(KeyboardLib::X11)), "an X11 session needs the x11 library too");
        assert_eq!(preflight_with(wayland, x11_missing), None, "a Wayland session does not");
        // no display is said before any library is looked for
        let asked = Cell::new(0);
        let _ = preflight_with(vars(&[]), |_| {
            asked.set(asked.get() + 1);
            true
        });
        assert_eq!(asked.get(), 0);
    }

    // spec: BUILD-079
    #[test]
    fn build_079_the_texts_of_the_linux_causes_name_what_is_missing_with_the_packages_of_three_systems() {
        let connection = message(Cause::Connection);
        assert_eq!(connection.title, "Shale could not open its window: it cannot connect to the screen.");
        for needle in ["Wayland or X11 libraries", "sudo pacman -S wayland libx11", "sudo apt install libwayland-client0 libx11-6", "sudo dnf install libwayland-client libX11"] {
            assert!(connection.body.contains(needle), "{needle}: {}", connection.body);
        }
        let core = message(Cause::Keyboard(KeyboardLib::Core));
        assert!(core.body.contains("libxkbcommon.so.0") && core.body.contains("pacman -S libxkbcommon.") && core.body.contains("apt install libxkbcommon0.") && core.body.contains("dnf install libxkbcommon."), "{}", core.body);
        let x11 = message(Cause::Keyboard(KeyboardLib::X11));
        assert!(x11.body.contains("libxkbcommon-x11.so.0") && x11.body.contains("pacman -S libxkbcommon-x11.") && x11.body.contains("apt install libxkbcommon-x11-0.") && x11.body.contains("dnf install libxkbcommon-x11."), "{}", x11.body);
        let graphics = message(Cause::Graphics);
        for needle in ["Vulkan or OpenGL", "sudo pacman -S mesa", "sudo apt install mesa-vulkan-drivers", "sudo dnf install mesa-dri-drivers", "WGPU_BACKEND=gl", "WGPU_BACKEND=vulkan"] {
            assert!(graphics.body.contains(needle), "{needle}: {}", graphics.body);
        }
    }

    // spec: BUILD-079
    #[test]
    fn build_079_an_event_loop_that_cannot_be_made_is_the_connection_with_the_system_words() {
        let f = Failure::connection("the X11 library could not be opened");
        assert_eq!((f.cause, f.details.as_str()), (Cause::Connection, "the X11 library could not be opened"));
        assert!(Message::of(&f, None).terminal().ends_with("Details: the X11 library could not be opened"));
    }

    // spec: BUILD-080
    #[test]
    fn build_080_the_dialog_programs_get_the_text_as_one_argument_and_markup_stays_text() {
        let text = "Shale <b>bold</b> & \"quoted\" 'single' $(rm -rf ~) `x`; \\n";
        let zenity = dialog_args("zenity", "Shale", text);
        assert!(zenity.contains(&"--no-markup".to_string()), "zenity reads no markup");
        assert_eq!(zenity.iter().filter(|a| a.as_str() == text).count(), 1, "the text is one argument, unchanged: {zenity:?}");
        assert_eq!(dialog_args("kdialog", "T", text), ["--error", text, "--title", "T"]);
        assert_eq!(dialog_args("xmessage", "T", text), ["-center", text]);
    }

    // spec: BUILD-080
    #[test]
    fn build_080_the_first_dialog_program_on_the_path_is_the_one_started() {
        let a = test_dir::TestDir::new("window-error-a");
        let b = test_dir::TestDir::new("window-error-b");
        let dirs = [a.to_path_buf(), b.to_path_buf()];
        assert_eq!(first_program(&dirs), None);
        for name in ["xmessage", "kdialog"] {
            crate::fsutil::create_new(&b.join(name), b"x").unwrap();
        }
        assert_eq!(first_program(&dirs), Some(("kdialog", b.join("kdialog"))), "zenity, then kdialog, then xmessage");
        crate::fsutil::create_new(&a.join("zenity"), b"x").unwrap();
        assert_eq!(first_program(&dirs), Some(("zenity", a.join("zenity"))));
        assert_eq!(start_dialog("T", "text", &[]).unwrap_err(), "no dialog program found", "none found: no start, only the terminal");
    }

    // spec: BUILD-080
    #[test]
    fn build_080_a_notification_service_that_does_not_answer_cannot_hold_the_end_of_the_program() {
        assert_eq!(with_limit(Duration::from_secs(60), || Ok(())), Ok(()));
        assert_eq!(with_limit(Duration::from_secs(60), || Err("no bus".to_string())), Err("no bus".to_string()));
        // a job that never ends: the sender is kept alive by the test until the end, so the wait can only end by the limit
        let (keep, hang) = std::sync::mpsc::channel::<()>();
        let result = with_limit(Duration::from_millis(100), move || {
            let _ = hang.recv();
            Ok(())
        });
        assert_eq!(result, Err("the notification service did not answer".to_string()));
        drop(keep);
    }

    // spec: BUILD-079
    #[test]
    fn build_079_nothing_is_recorded_before_a_window_failed() {
        // the real logger is process wide and no test installs it, so nothing is kept
        assert_eq!(capture::recorded(), None);
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::super::desk::osascript_args;

    // spec: BUILD-080
    #[test]
    fn build_080_osascript_gets_a_fixed_script_and_the_text_as_arguments() {
        let text = "Shale \"quoted\" & 'single' <b>";
        let args = osascript_args("Shale", text);
        assert_eq!(&args[args.len() - 2..], ["Shale", text]);
        assert!(!args[..args.len() - 2].iter().any(|a| a.contains("quoted")), "the text is never in the script");
        assert!(args[..args.len() - 2].iter().any(|a| a == "on run argv"));
    }
}
