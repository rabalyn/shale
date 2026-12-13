//! `Secret`: a password, token or client secret that is wiped from memory when it is dropped
//! (SEC-014, SEC-015).
//!
//! The text lives in a fixed-size heap buffer that never reallocates, so typing into it leaves no
//! stray copies behind (a growing `String` leaves its old, smaller buffers in freed memory). The
//! buffer is locked into RAM with `mlock` where the system allows it, so it is not written to
//! swap (SEC-018 says what happens when it does not), and every byte of it is zeroed when the
//! `Secret` is dropped.
//!
//! `Secret` is also an egui `TextBuffer`: a password field edits the locked buffer directly.

use eframe::egui;
use eframe::egui::text::CharIndex;
use std::fmt;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use zeroize::{Zeroize, Zeroizing};

/// The size of a memory page (buffers are made of whole pages), 4096 if the system does not say.
fn page_size() -> usize {
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| {
        #[cfg(unix)]
        {
            // SAFETY: sysconf only reads a system constant.
            let n = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
            if n > 0 && (n as usize).is_power_of_two() {
                return n as usize;
            }
        }
        #[cfg(windows)]
        {
            // SAFETY: GetSystemInfo fills the struct it is given; an all-zero one is a valid start.
            let info = unsafe {
                let mut info: windows_sys::Win32::System::SystemInformation::SYSTEM_INFO = std::mem::zeroed();
                windows_sys::Win32::System::SystemInformation::GetSystemInfo(&mut info);
                info
            };
            let n = info.dwPageSize as usize;
            if n > 0 && n.is_power_of_two() {
                return n;
            }
        }
        4096
    })
}

/// Whole pages that belong to one `Secret` alone. `mlock` and `munlock` work on pages and do not
/// count: if two secrets shared a page, dropping one would unlock the other. Zeroed when made,
/// never moved or resized, freed on drop.
struct Pages {
    ptr: std::ptr::NonNull<u8>,
    cap: usize,
}

impl Pages {
    /// At least `min` bytes, rounded up to a multiple of the page size, page-aligned.
    fn new(min: usize) -> Pages {
        let page = page_size();
        let cap = min.max(1).div_ceil(page) * page;
        let layout = std::alloc::Layout::from_size_align(cap, page).expect("a page-aligned size");
        // SAFETY: the layout has a non-zero size.
        let raw = unsafe { std::alloc::alloc_zeroed(layout) };
        match std::ptr::NonNull::new(raw) {
            Some(ptr) => Pages { ptr, cap },
            None => std::alloc::handle_alloc_error(layout),
        }
    }
}

impl std::ops::Deref for Pages {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `ptr` points to `cap` initialised (zeroed) bytes owned by `self`.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.cap) }
    }
}

impl std::ops::DerefMut for Pages {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and `&mut self` is the only way in.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.cap) }
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        let layout = std::alloc::Layout::from_size_align(self.cap, page_size()).expect("the layout it was made with");
        // SAFETY: allocated in `new` with this very layout, and freed only here.
        unsafe { std::alloc::dealloc(self.ptr.as_ptr(), layout) };
    }
}

// SAFETY: `Pages` owns its memory exclusively and has no interior mutability.
unsafe impl Send for Pages {}
// SAFETY: shared access only reads; writing needs `&mut`.
unsafe impl Sync for Pages {}

/// What limits locked memory, for the message of SEC-018.
#[cfg(test)] // until a form that takes a password says where it is kept (the CalDAV form that did is the add-on's now)
pub const LOCK_LIMIT: &str = if cfg!(windows) { "the working set limit" } else { "RLIMIT_MEMLOCK" };

/// How many times `mlock` failed in this process (RLIMIT_MEMLOCK too low, or no such call).
static LOCK_FAILURES: AtomicUsize = AtomicUsize::new(0);
/// The debug notice about a failed lock is printed once.
static LOCK_FAILURE_TOLD: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Tests: make `mlock` "fail" on this thread.
    #[cfg(test)]
    static FORCE_LOCK_FAILURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests: how many buffers this thread has wiped (the drop path).
    #[cfg(test)]
    static WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests: make `mlock` fail (or work again) for buffers made on this thread.
#[cfg(test)]
pub fn fail_locks_on_this_thread(on: bool) {
    FORCE_LOCK_FAILURE.with(|f| f.set(on));
}

/// How many secret buffers could not be locked into memory so far in this run (SEC-018).
#[cfg(test)] // until a form that takes a password says where it is kept (the CalDAV form that did is the add-on's now)
pub fn lock_failures() -> usize {
    LOCK_FAILURES.load(Ordering::Relaxed)
}

/// Try to lock `buf` into RAM. False if that did not work.
fn lock(buf: &[u8]) -> bool {
    #[cfg(test)]
    if FORCE_LOCK_FAILURE.with(|f| f.get()) {
        return false;
    }
    #[cfg(unix)]
    {
        // SAFETY: the pointer and length describe a live allocation owned by the caller.
        unsafe { libc::mlock(buf.as_ptr().cast(), buf.len()) == 0 }
    }
    #[cfg(windows)]
    {
        // SAFETY: the pointer and length describe a live allocation owned by the caller.
        unsafe { windows_sys::Win32::System::Memory::VirtualLock(buf.as_ptr().cast(), buf.len()) != 0 }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = buf;
        false
    }
}

fn unlock(buf: &[u8]) {
    #[cfg(unix)]
    {
        // SAFETY: the pointer and length describe a live allocation that was locked by `lock`.
        // A failure here changes nothing we could do, the memory is freed right after.
        let _ = unsafe { libc::munlock(buf.as_ptr().cast(), buf.len()) };
    }
    #[cfg(windows)]
    {
        // SAFETY: the pointer and length describe a live allocation that was locked by `lock`.
        // A failure here changes nothing we could do, the memory is freed right after.
        let _ = unsafe { windows_sys::Win32::System::Memory::VirtualUnlock(buf.as_ptr().cast(), buf.len()) };
    }
    #[cfg(not(any(unix, windows)))]
    let _ = buf;
}

/// A secret text in a locked, fixed-size buffer that is zeroed on drop.
pub struct Secret {
    /// The whole capacity; never reallocated. Bytes past `len` are always zero.
    buf: Pages,
    /// Bytes in use; `buf[..len]` is valid UTF-8.
    len: usize,
    locked: bool,
}

impl Secret {
    /// A secret holding `text`. The buffer is whole pages of its own (at least one, so 4096 bytes
    /// or more); a longer text gets more pages. It never grows afterwards.
    pub fn new(text: &str) -> Secret {
        let mut buf = Pages::new(text.len());
        let locked = lock(&buf);
        if !locked {
            LOCK_FAILURES.fetch_add(1, Ordering::Relaxed);
            if cfg!(debug_assertions) && !LOCK_FAILURE_TOLD.swap(true, Ordering::Relaxed) {
                eprintln!("shale: secrets could not be locked into memory (RLIMIT_MEMLOCK too low?); they are still wiped when dropped");
            }
        }
        buf[..text.len()].copy_from_slice(text.as_bytes());
        Secret { buf, len: text.len(), locked }
    }

    /// The text. Do not copy it into a `String`; pass the `&str` on.
    pub fn expose(&self) -> &str {
        // SAFETY: `buf[..len]` only ever receives whole `&str`s and is cut at char boundaries.
        unsafe { std::str::from_utf8_unchecked(&self.buf[..self.len]) }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Length in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Empty the secret (the used bytes are zeroed).
    pub fn clear(&mut self) {
        self.buf[..self.len].zeroize();
        self.len = 0;
    }

    /// Tests: did `mlock` work for this buffer?
    #[cfg(test)]
    fn is_locked(&self) -> bool {
        self.locked
    }

    /// Zero the whole buffer (the first step of dropping).
    fn wipe(&mut self) {
        self.buf.zeroize();
        self.len = 0;
        #[cfg(test)]
        WIPES.with(|w| w.set(w.get() + 1));
    }

    fn byte_of_char(&self, index: CharIndex) -> usize {
        let s = self.expose();
        s.char_indices().nth(index.0).map_or(s.len(), |(i, _)| i)
    }

    /// Tests: the full buffer, including the unused (zero) tail.
    #[cfg(test)]
    fn raw(&self) -> &[u8] {
        &self.buf
    }
}

impl Default for Secret {
    fn default() -> Secret {
        Secret::new("")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
        if self.locked {
            unlock(&self.buf);
        }
    }
}

impl Clone for Secret {
    /// A new buffer of its own, locked like any other.
    fn clone(&self) -> Secret {
        Secret::new(self.expose())
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Secret) -> bool {
        self.expose() == other.expose()
    }
}
impl Eq for Secret {}

impl PartialEq<str> for Secret {
    fn eq(&self, other: &str) -> bool {
        self.expose() == other
    }
}
impl PartialEq<String> for Secret {
    fn eq(&self, other: &String) -> bool {
        self.expose() == other
    }
}
impl PartialEq<&str> for Secret {
    fn eq(&self, other: &&str) -> bool {
        self.expose() == *other
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl From<&str> for Secret {
    fn from(s: &str) -> Secret {
        Secret::new(s)
    }
}

/// A plain string on the wire: the settings file without a keyring still holds secrets (SEC-003).
impl serde::Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.expose())
    }
}

impl<'de> serde::Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Secret, D::Error> {
        // the intermediate String is zeroed when it goes
        let text = Zeroizing::new(String::deserialize(d)?);
        Ok(Secret::new(&text))
    }
}

impl egui::TextBuffer for Secret {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        self.expose()
    }

    /// Inserts nothing and returns 0 when the text would not fit: the buffer never grows.
    fn insert_text(&mut self, text: &str, char_index: CharIndex) -> usize {
        if self.len + text.len() > self.buf.len() {
            return 0;
        }
        let at = self.byte_of_char(char_index);
        self.buf.copy_within(at..self.len, at + text.len());
        self.buf[at..at + text.len()].copy_from_slice(text.as_bytes());
        self.len += text.len();
        text.chars().count()
    }

    fn delete_char_range(&mut self, char_range: Range<CharIndex>) {
        let (a, b) = (self.byte_of_char(char_range.start), self.byte_of_char(char_range.end));
        if a >= b {
            return;
        }
        self.buf.copy_within(b..self.len, a);
        let new_len = self.len - (b - a);
        // the freed tail must not keep a copy of what was deleted
        self.buf[new_len..self.len].zeroize();
        self.len = new_len;
    }

    fn clear(&mut self) {
        Secret::clear(self);
    }

    /// Replaces the text in place. A text that does not fit is refused (nothing changes): the
    /// buffer never grows. To hold a longer text make a new `Secret`.
    fn replace_with(&mut self, text: &str) {
        if text.len() > self.buf.len() {
            return;
        }
        self.buf[..self.len].zeroize();
        self.buf[..text.len()].copy_from_slice(text.as_bytes());
        self.len = text.len();
    }

    /// The trait wants a `String` back, so this makes an ordinary copy that is not wiped.
    /// Do not call it for secrets; use `expose` and `clear`.
    fn take(&mut self) -> String {
        let s = self.expose().to_owned();
        self.clear();
        s
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
}

/// The parts joined into one `String` that is zeroed when dropped. The string is made with its
/// exact size, so it never reallocates (a `format!` may, and leaves its old buffers unwiped).
pub fn concat(parts: &[&str]) -> Zeroizing<String> {
    let mut s = Zeroizing::new(String::with_capacity(parts.iter().map(|p| p.len()).sum()));
    for p in parts {
        s.push_str(p);
    }
    s
}

/// Make the process refuse core dumps and reads of its memory by other processes of the same
/// user, but only for a release build: debug builds stay debuggable (SEC-019, SEC-023).
/// Linux: `PR_SET_DUMPABLE` 0. macOS: no core file (`RLIMIT_CORE` 0) and no debugger may attach
/// (`PT_DENY_ATTACH`). Windows: a process security descriptor that gives other processes of the same
/// user no memory access, and a crash report without the heap (SEC-023).
pub fn harden_process(release: bool) -> std::io::Result<()> {
    if !release {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: PR_SET_DUMPABLE takes plain integers and touches no memory of ours.
        if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    #[cfg(target_os = "macos")]
    {
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: setrlimit reads the struct it is given, which lives through the call.
        if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: PT_DENY_ATTACH takes no address and no data; it only changes this process's flags.
        if unsafe { libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    #[cfg(windows)]
    harden_windows_process()?;
    Ok(())
}

/// The access that other processes of the same user keep on Shale's process (the SDDL ACE for the
/// Owner Rights SID): `PROCESS_TERMINATE` (0x1), `PROCESS_QUERY_LIMITED_INFORMATION` (0x1000),
/// `READ_CONTROL` (0x20000) and `SYNCHRONIZE` (0x100000): the task manager can list and end Shale,
/// but nothing can read or write its memory, create a thread in it or duplicate a handle from it.
/// `SYSTEM` keeps full access.
#[cfg(windows)]
const PROCESS_DACL: &str = "D:P(A;;GA;;;SY)(A;;0x121001;;;OW)";

/// Windows (SEC-023): replace the DACL of the process, so that `OpenProcess` with `PROCESS_VM_READ`
/// from another process of the same user fails, and ask Windows Error Reporting to leave the heap
/// out of a crash report (`WerSetFlags`, for this process only: no registry change).
#[cfg(windows)]
fn harden_windows_process() -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows_sys::Win32::Security::{SetKernelObjectSecurity, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    use windows_sys::Win32::System::ErrorReporting::{WerSetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let sddl: Vec<u16> = PROCESS_DACL.encode_utf16().chain(std::iter::once(0)).collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `sddl` is a NUL-terminated UTF-16 string that lives through the call; on success the
    // function allocates `descriptor`, which is freed with `LocalFree` below.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the pseudo handle of the current process is always valid and has `WRITE_DAC`; the
    // descriptor was made above and is read only.
    let set = unsafe { SetKernelObjectSecurity(GetCurrentProcess(), DACL_SECURITY_INFORMATION, descriptor) };
    let err = std::io::Error::last_os_error();
    // SAFETY: `descriptor` came from the conversion above and is not used after this.
    unsafe { LocalFree(descriptor) };
    if set == 0 {
        return Err(err);
    }
    // SAFETY: WerSetFlags takes a flag value only.
    let hr = unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) };
    if hr < 0 {
        return Err(std::io::Error::other(format!("WerSetFlags failed (HRESULT {hr:#x})")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::TextBuffer;

    fn typed(s: &mut Secret, text: &str) {
        for c in text.chars() {
            let at = CharIndex(s.as_str().chars().count());
            assert_eq!(s.insert_text(&c.to_string(), at), 1);
        }
    }

    // spec: SEC-014
    #[test]
    fn a_buffer_is_whole_page_aligned_pages() {
        let page = page_size();
        assert!(page.is_power_of_two() && page >= 4096);
        for (len, pages) in [(0, 1), (1, 1), (page, 1), (page + 1, 2), (3 * page, 3)] {
            let s = Secret::new(&"a".repeat(len));
            assert_eq!(s.raw().len(), pages * page, "{len} bytes");
            assert_eq!(s.raw().as_ptr() as usize % page, 0, "page-aligned");
            assert_eq!(s.expose().len(), len, "a long text is kept whole");
        }
    }

    // spec: SEC-014, SEC-018
    #[test]
    fn two_secrets_never_share_a_page_so_dropping_one_cannot_unlock_the_other() {
        let page = page_size();
        // (mlock does not count: if they shared a page, munlock of one would unlock the other.
        // Reading the kernel's locked-page count in a test would be disturbed by the other tests
        // that run at the same time, so the property is checked on the address ranges.)
        let all: Vec<Secret> = (0..16).map(|i| Secret::new(&format!("secret-{i}"))).collect();
        let mut pages: Vec<usize> = all.iter().flat_map(|s| (0..s.raw().len() / page).map(move |k| s.raw().as_ptr() as usize / page + k)).collect();
        let n = pages.len();
        pages.sort_unstable();
        pages.dedup();
        assert_eq!(pages.len(), n, "no page belongs to two secrets");
        let (mut a, b) = (Secret::new("one"), Secret::new("two"));
        let locked = b.is_locked();
        a.clear();
        drop(a);
        assert_eq!(b.is_locked(), locked, "the other one is as locked as before");
        assert_eq!(b.expose(), "two");
    }

    // spec: SEC-014
    #[test]
    fn typing_up_to_the_capacity_never_moves_or_grows_the_buffer() {
        let mut s = Secret::new("");
        let (addr, cap) = (s.raw().as_ptr(), s.raw().len());
        typed(&mut s, &"x".repeat(cap));
        assert_eq!(s.len(), cap);
        assert_eq!((s.raw().as_ptr(), s.raw().len()), (addr, cap));
        // a move of the struct leaves the bytes where they are
        let moved = Box::new(s);
        assert_eq!(moved.raw().as_ptr(), addr);
    }

    // spec: SEC-014, SEC-015
    #[test]
    fn an_insert_beyond_the_capacity_is_refused() {
        let cap = page_size();
        let mut s = Secret::new(&"y".repeat(cap - 1));
        assert_eq!(s.insert_text("zz", CharIndex(10)), 0, "two bytes do not fit into one");
        assert_eq!(s.expose(), "y".repeat(cap - 1));
        assert_eq!(s.insert_text("z", CharIndex(cap - 1)), 1);
        assert_eq!(s.insert_text("z", CharIndex(0)), 0, "full");
        assert_eq!(s.len(), cap);
        assert_eq!(s.raw().len(), cap);
    }

    // spec: SEC-014, SEC-015
    #[test]
    fn inserting_and_deleting_in_the_middle_handles_multibyte_text() {
        let mut s = Secret::new("aöb");
        assert_eq!(s.insert_text("€", CharIndex(2)), 1);
        assert_eq!(s.expose(), "aö€b");
        s.delete_char_range(CharIndex(1)..CharIndex(3));
        assert_eq!(s.expose(), "ab");
        s.delete_char_range(CharIndex(1)..CharIndex(1));
        assert_eq!(s.expose(), "ab", "an empty range deletes nothing");
        s.delete_char_range(CharIndex(1)..CharIndex(99));
        assert_eq!(s.expose(), "a", "past the end is the end");
        assert_eq!(s.insert_text("!", CharIndex(99)), 1);
        assert_eq!(s.expose(), "a!");
    }

    // spec: SEC-014, SEC-015
    #[test]
    fn deleting_zeroes_the_freed_tail() {
        let mut s = Secret::new("hunter2-hunter2");
        s.delete_char_range(CharIndex(0)..CharIndex(8));
        assert_eq!(s.expose(), "hunter2");
        assert!(s.raw()[7..].iter().all(|b| *b == 0), "nothing of the deleted text is left");
        s.clear();
        assert!(s.is_empty());
        assert!(s.raw().iter().all(|b| *b == 0));
    }

    // spec: SEC-014, SEC-015
    #[test]
    fn replace_with_works_in_place_and_refuses_a_text_that_does_not_fit() {
        let mut s = Secret::new("a-longer-old-secret");
        let addr = s.raw().as_ptr();
        s.replace_with("new");
        assert_eq!(s.expose(), "new");
        assert!(s.raw()[3..].iter().all(|b| *b == 0), "no rest of the old text");
        assert_eq!(s.raw().as_ptr(), addr);
        s.replace_with(&"q".repeat(page_size() + 1));
        assert_eq!(s.expose(), "new", "refused: the buffer never grows");
    }

    // spec: SEC-014
    #[test]
    fn take_gives_the_text_and_wipes_the_buffer() {
        let mut s = Secret::new("tok");
        assert_eq!(s.take(), "tok");
        assert!(s.is_empty() && s.raw().iter().all(|b| *b == 0));
        assert!(s.is_mutable());
        let _ = s.type_id();
    }

    // spec: SEC-014
    #[test]
    fn dropping_wipes_the_whole_buffer() {
        let mut s = Secret::new("hunter2");
        // the function the drop runs first
        s.wipe();
        assert!(s.raw().iter().all(|b| *b == 0) && s.is_empty());
        // and a drop really runs it
        let before = WIPES.with(|w| w.get());
        drop(Secret::new("another"));
        assert_eq!(WIPES.with(|w| w.get()), before + 1);
    }

    // spec: SEC-014
    #[test]
    fn debug_and_display_never_show_the_content() {
        let s = Secret::new("hunter2");
        assert_eq!(format!("{s:?}"), "Secret(***)");
        assert_eq!(format!("{s}"), "Secret(***)");
        assert_eq!(format!("{:?}", Some(&s)), "Some(Secret(***))");
    }

    // spec: SEC-003, SEC-014
    #[test]
    fn it_is_a_plain_string_in_json_and_back() {
        let s = Secret::new("p\"w\u{e4}");
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, "\"p\\\"w\u{e4}\"");
        let back: Secret = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        assert!(serde_json::from_str::<Secret>("5").is_err());
    }

    // spec: SEC-017
    #[test]
    fn concat_joins_without_growing() {
        let s = concat(&["AUTH ", "PLAIN", " ", "abc", "\r\n"]);
        assert_eq!(*s, "AUTH PLAIN abc\r\n");
        assert_eq!(s.capacity(), s.len(), "made with its exact size");
        assert_eq!(*concat(&[]), "");
    }

    // spec: SEC-014
    #[test]
    fn clone_and_compare() {
        let a = Secret::new("one");
        let b = a.clone();
        assert_eq!(a, b);
        assert_ne!(a.raw().as_ptr(), b.raw().as_ptr(), "a clone has its own buffer");
        assert_ne!(a, Secret::new("two"));
        assert_eq!(a, "one");
        assert!(a == *"one");
        assert_eq!(Secret::from("x").expose(), "x");
        assert!(Secret::default().is_empty());
    }

    // spec: SEC-014, SEC-018, SEC-023
    #[test]
    fn a_buffer_is_locked_when_the_system_lets_it_and_still_works_when_not() {
        let before = lock_failures();
        let s = Secret::new("abc");
        // either it worked, or it was counted
        assert!(s.is_locked() || lock_failures() > before);
        drop(s);
        fail_locks_on_this_thread(true);
        let before = lock_failures();
        let mut s = Secret::new("abc");
        fail_locks_on_this_thread(false);
        assert!(!s.is_locked(), "the lock was made to fail");
        assert!(lock_failures() > before, "and it was counted");
        assert_eq!(s.expose(), "abc", "an unlocked secret works the same");
        typed(&mut s, "def");
        assert_eq!(s.expose(), "abcdef");
        drop(s);
    }

    // spec: SEC-018
    #[test]
    fn a_failed_lock_is_told_once_in_a_debug_build_and_never_in_a_release_build() {
        fail_locks_on_this_thread(true);
        let before = lock_failures();
        let s = Secret::new("abc");
        fail_locks_on_this_thread(false);
        assert!(lock_failures() > before);
        // the note is printed by the first failure of the run (other tests may have been first)
        assert_eq!(LOCK_FAILURE_TOLD.load(Ordering::Relaxed), cfg!(debug_assertions));
        drop(s);
    }

    // spec: SEC-019
    #[test]
    fn harden_process_does_nothing_in_a_debug_build() {
        harden_process(false).unwrap();
        #[cfg(target_os = "linux")]
        // SAFETY: PR_GET_DUMPABLE reads one integer.
        assert_eq!(unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) }, 1, "still dumpable");
    }

    // spec: SEC-019, SEC-023
    #[cfg(target_os = "macos")]
    #[test]
    fn harden_process_gives_a_release_process_no_core_file() {
        // the limit is a property of the whole process, so look at it in a child
        if std::env::var("SHALE_HARDEN_CHILD").is_ok() {
            harden_process(true).unwrap();
            let mut lim = libc::rlimit { rlim_cur: 1, rlim_max: 1 };
            // SAFETY: getrlimit fills the struct it is given.
            assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut lim) }, 0);
            println!("core={}", lim.rlim_cur);
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe).args(["--exact", "secret::tests::harden_process_gives_a_release_process_no_core_file", "--nocapture"]).env("SHALE_HARDEN_CHILD", "1").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("core=0"), "{text}{}", String::from_utf8_lossy(&out.stderr));
    }

    /// Whether the token of this process has `SeDebugPrivilege` switched on, and switches it off (an elevated administrator may
    /// have it on: `OpenProcess` then ignores the descriptor of any process, which no descriptor can prevent). `None` when
    /// the token does not have the privilege at all.
    #[cfg(windows)]
    fn switch_off_debug_privilege() -> Option<bool> {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LUID};
        use windows_sys::Win32::Security::{AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, TokenPrivileges, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let name: Vec<u16> = "SeDebugPrivilege".encode_utf16().chain(std::iter::once(0)).collect();
        let mut luid = LUID { LowPart: 0, HighPart: 0 };
        // SAFETY: `name` is NUL-terminated; `luid` is a live local the call fills
        if unsafe { LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) } == 0 {
            return None;
        }
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo handle of the process is valid; the token is closed below
        assert!(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES, &mut token) } != 0, "the token of the process can be opened");
        let mut size = 0u32;
        // SAFETY: the first call only asks for the size
        unsafe { GetTokenInformation(token, TokenPrivileges, std::ptr::null_mut(), 0, &mut size) };
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer has `size` bytes, aligned for the structure
        assert!(unsafe { GetTokenInformation(token, TokenPrivileges, buffer.as_mut_ptr().cast(), size, &mut size) } != 0, "the privileges of the token can be read");
        let privileges = buffer.as_ptr().cast::<TOKEN_PRIVILEGES>();
        // SAFETY: the call filled the buffer with the count and that many entries
        let held = unsafe { std::slice::from_raw_parts(std::ptr::addr_of!((*privileges).Privileges).cast::<LUID_AND_ATTRIBUTES>(), (*privileges).PrivilegeCount as usize) };
        let found = held.iter().find(|p| p.Luid.LowPart == luid.LowPart && p.Luid.HighPart == luid.HighPart);
        let enabled = found.map(|p| p.Attributes & SE_PRIVILEGE_ENABLED != 0);
        if enabled == Some(true) {
            let off = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: 0 }] };
            // SAFETY: `off` is a live structure with one entry
            assert!(unsafe { AdjustTokenPrivileges(token, 0, &off, 0, std::ptr::null_mut(), std::ptr::null_mut()) } != 0, "the privilege can be switched off");
        }
        // SAFETY: opened above
        unsafe { CloseHandle(token) };
        enabled
    }

    /// The DACL of this process as SDDL text.
    #[cfg(windows)]
    fn process_dacl_text() -> String {
        use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
        use windows_sys::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT};
        use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: the pseudo handle is valid; only the descriptor is asked for, which is freed below
        let code = unsafe { GetSecurityInfo(GetCurrentProcess(), SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut descriptor) };
        assert_eq!(code, ERROR_SUCCESS, "the descriptor of the process can be read");
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: `descriptor` is the valid descriptor above; the text is freed below
        assert!(unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, std::ptr::null_mut()) } != 0);
        // SAFETY: the conversion gives a NUL-terminated string
        let result = unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(text, (0..).take_while(|&i| *text.add(i) != 0).count())) };
        // SAFETY: both were allocated with `LocalAlloc` by the calls above
        unsafe {
            LocalFree(text.cast());
            LocalFree(descriptor);
        }
        result
    }

    // spec: SEC-019, SEC-023
    #[cfg(windows)]
    #[test]
    fn harden_process_denies_other_processes_of_the_user_the_memory_of_a_release_process() {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED};
        use windows_sys::Win32::System::ErrorReporting::{WerGetFlags, WER_FAULT_REPORTING_FLAG_NOHEAP};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};
        // the descriptor is checked against the token of the asker, which here is the same user as the
        // owner of the process, as for any other process of the user; run in a child that hardens
        // itself, so the other tests of this binary keep their access
        if std::env::var_os("SHALE_HARDEN_CHILD").is_some() {
            // SAFETY: OpenProcess takes plain integers; the handle it returns is closed below.
            let open = |access| unsafe { OpenProcess(access, 0, GetCurrentProcessId()) };
            let before = open(PROCESS_VM_READ);
            assert!(!before.is_null(), "a debug process is readable before it is hardened");
            // SAFETY: the handle was just opened and is closed once.
            unsafe { CloseHandle(before) };
            harden_process(true).unwrap();
            // what the descriptor says, whoever asks: only SYSTEM and the owner's rights of `PROCESS_DACL` are in it, and no
            // right of the owner reaches the memory (this part holds for an elevated runner as it does for anyone)
            let dacl = process_dacl_text();
            assert!(dacl.starts_with("D:P"), "the descriptor does not inherit: {dacl}");
            let aces: Vec<&str> = dacl.split('(').skip(1).map(|a| a.trim_end_matches(')')).collect();
            assert_eq!(aces.len(), 2, "SYSTEM and the owner, nobody else: {dacl}");
            for ace in &aces {
                let f: Vec<&str> = ace.split(';').collect();
                match f.get(5).copied() {
                    Some("SY") => assert_eq!(f[0], "A"),
                    Some("OW") => assert_eq!((f[0], f[2]), ("A", "0x121001"), "the owner may list and end the process and nothing more: {dacl}"),
                    other => panic!("an entry for {other:?}: {dacl}"),
                }
            }
            // what an asker meets: the holder of `SeDebugPrivilege` (the token of an elevated administrator may have it on, as the
            // one of GitHub's runner seems to) is let in by `OpenProcess` whatever the descriptor says; that is Windows' rule for
            // administrators and no hole of this process, so it is switched off for the asking and the check is made without it
            let debug = switch_off_debug_privilege();
            println!("note: SeDebugPrivilege of this token: {debug:?} (Some(true) was on and is off for the check)");
            let denied = open(PROCESS_VM_READ);
            // SAFETY: GetLastError reads the thread's last error only.
            let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            assert!(denied.is_null() && code == ERROR_ACCESS_DENIED, "reading the memory is refused (error {code}, SeDebugPrivilege {debug:?}, descriptor {dacl})");
            let limited = open(PROCESS_QUERY_LIMITED_INFORMATION);
            assert!(!limited.is_null(), "the task manager can still list the process");
            // SAFETY: the handle was just opened and is closed once.
            unsafe { CloseHandle(limited) };
            let mut flags = 0u32;
            // SAFETY: the pseudo handle is valid and `flags` lives through the call.
            let hr = unsafe { WerGetFlags(GetCurrentProcess(), &mut flags) };
            assert!(hr >= 0 && flags & WER_FAULT_REPORTING_FLAG_NOHEAP != 0, "no heap in a crash report (flags {flags}, hr {hr:#x})");
            println!("hardened=1");
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe).args(["--exact", "secret::tests::harden_process_denies_other_processes_of_the_user_the_memory_of_a_release_process", "--nocapture"]).env("SHALE_HARDEN_CHILD", "1").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        // the note of the child (the state of the privilege) goes to the log of the run
        println!("{}", text.lines().filter(|l| l.starts_with("note:")).collect::<Vec<_>>().join("\n"));
        assert!(out.status.success() && text.contains("hardened=1"), "{text}{}", String::from_utf8_lossy(&out.stderr));
    }

    // spec: SEC-019, SEC-023
    #[cfg(target_os = "linux")]
    #[test]
    fn harden_process_makes_a_release_process_not_dumpable() {
        // dumpable is a property of the whole process, so look at it in a child
        if std::env::var("SHALE_HARDEN_CHILD").is_ok() {
            harden_process(true).unwrap();
            // SAFETY: PR_GET_DUMPABLE reads one integer.
            let d = unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) };
            println!("dumpable={d}");
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe).args(["--exact", "secret::tests::harden_process_makes_a_release_process_not_dumpable", "--nocapture"]).env("SHALE_HARDEN_CHILD", "1").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("dumpable=0"), "{text}");
    }
}
