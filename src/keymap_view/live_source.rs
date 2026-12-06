//! The keyboard layout the user has switched to right now (KEY-071, rabalyn/shale#934), as the system names it:
//! the part of the lookup of `default_layout.rs` that asks the running session. The text is mapped to a layout
//! by `input_source`.
//!
//! * **Windows**: the keyboard layout id of the calling thread (`GetKeyboardLayoutNameW`, `00000407`), else the
//!   language of its `GetKeyboardLayout` handle. The input locale is the one of the thread that calls, so the
//!   window's own thread has to ask; the layout of another window is not seen.
//! * **macOS**: the id of the current keyboard layout input source (`com.apple.keylayout.German`) from the Text
//!   Input Sources services. Those services have to be asked on the main thread, which is the thread of the window.
//! * **Elsewhere**: no answer. A Wayland compositor tells the layout to the window that has the keyboard in
//!   messages the window toolkit does not pass on, and X11 has it in the server's XKB state, which no crate that
//!   Shale uses reads; GNOME is followed through its settings (KEY-072) and the rest keeps the configured layout.

/// The layout id of Windows from the handle of an input locale (`0x04070407`): its low 16 bits are the language,
/// which `input_source::from_klid` reads from the low 16 bits of an id (the variant of a layout is lost).
#[cfg(any(windows, test))]
fn klid_of_locale(hkl: usize) -> String {
    format!("{:08x}", hkl & 0xFFFF)
}

/// The keyboard layout id of the calling thread.
#[cfg(windows)]
pub fn live_source() -> Option<String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutNameW};
    // KL_NAMELENGTH: eight hexadecimal digits and the NUL
    let mut name = [0u16; 9];
    // SAFETY: the buffer has the KL_NAMELENGTH units the call writes
    if unsafe { GetKeyboardLayoutNameW(name.as_mut_ptr()) } != 0 {
        let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        if let Ok(id) = String::from_utf16(&name[..len]) {
            return Some(id);
        }
    }
    // SAFETY: thread 0 is the calling thread; the call takes no pointer
    let hkl = unsafe { GetKeyboardLayout(0) };
    (!hkl.is_null()).then(|| klid_of_locale(hkl as usize))
}

/// The id of the current keyboard layout input source (`com.apple.keylayout.German`).
#[cfg(target_os = "macos")]
pub fn live_source() -> Option<String> {
    use std::ffi::{c_char, c_void};
    type CfRef = *const c_void;
    const UTF8: u32 = 0x0800_0100;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn TISCopyCurrentKeyboardLayoutInputSource() -> CfRef;
        fn TISGetInputSourceProperty(source: CfRef, key: CfRef) -> CfRef;
        static kTISPropertyInputSourceID: CfRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringGetCString(string: CfRef, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(object: CfRef);
    }
    // SAFETY: the source is a copy, which is released after the property (a string the source owns) is copied
    // into a buffer of the size that is given; a null source or property is no answer
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return None;
        }
        let id = TISGetInputSourceProperty(source, kTISPropertyInputSourceID);
        let mut buffer = [0 as c_char; 256];
        let ok = !id.is_null() && CFStringGetCString(id, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) != 0;
        CFRelease(source);
        ok.then(|| std::ffi::CStr::from_ptr(buffer.as_ptr()).to_str().ok().map(str::to_string)).flatten()
    }
}

/// No session to ask: Linux and the rest.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn live_source() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: KEY-071
    #[test]
    fn key_071_the_language_of_an_input_locale_handle_is_a_layout_id() {
        use crate::keymap_view::input_source::from_klid;
        use crate::keymap_view::Layout;
        assert_eq!(klid_of_locale(0x0407_0407), "00000407");
        assert_eq!(from_klid(&klid_of_locale(0x0409_0409)), Some(Layout::Us));
        assert_eq!(from_klid(&klid_of_locale(0xF007_0407)), Some(Layout::German), "a layout variant is the language of its id");
        assert_eq!(from_klid(&klid_of_locale(0x040C_040C)), Some(Layout::French));
    }

    // spec: KEY-071
    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn key_071_a_session_that_cannot_be_asked_has_no_live_layout() {
        assert_eq!(live_source(), None);
    }

    // spec: KEY-071
    #[cfg(windows)]
    #[test]
    fn key_071_windows_names_the_layout_of_the_calling_thread() {
        let id = live_source().expect("a Windows thread has an input locale");
        assert_eq!(id.len(), 8, "{id}");
        assert!(u32::from_str_radix(&id, 16).is_ok(), "{id}");
    }
}
