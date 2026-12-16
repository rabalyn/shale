//! Opening things with another program (browser, mail program, document viewer).
//!
//! This is the only place that starts `xdg-open` (Linux), `open` (macOS) or `ShellExecuteW`
//! (Windows, with no shell: never `cmd /C start`, SEC-022). What it is given can come
//! from a remote server (calendar event links) or from a mail (attachments), so it checks first:
//!
//! - web addresses: only `http`, `https` and `mailto`; `www.…` becomes `https://www.…`;
//! - files: only files inside the vault, copies Shale made in its own private temp folder, and
//!   a PDF Shale just exported; never programs, scripts or `.desktop` files, and never a
//!   file with the executable bit (except known document types, since some mounted disks mark
//!   every file executable).
//!
//! Every program is started with an argument list, never through a shell.

use std::path::{Path, PathBuf};

/// Open a web or mail address in the default program. Returns why not if it is not allowed.
pub fn open_url(url: &str) -> Result<(), String> {
    let url = check_url(url)?;
    launch(url.as_ref())
}

/// Open an OAuth2 sign-in page in the browser. Only `https://` addresses; `http://` only for an
/// address on this computer and only when `allow_local_http` (the Custom provider, MAIL-082).
/// In tests the address goes to the installed "browser" (`set_test_browser`) instead.
pub fn open_signin_url(url: &str, allow_local_http: bool) -> Result<(), String> {
    let url = url.trim();
    let origin = crate::http_curl::Origin::parse(url)?;
    #[cfg(test)]
    let allow_local_http = allow_local_http || (origin.is_local() && *trusted_local_port().lock().unwrap_or_else(|e| e.into_inner()) == Some(origin.port));
    if origin.scheme != "https" && !(allow_local_http && origin.is_local()) {
        return Err("The sign-in address must start with https://".into());
    }
    #[cfg(test)]
    if let Some(b) = test_browser().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        b(url);
        return Ok(());
    }
    open_url(url)
}

/// A pretend browser for tests: gets the sign-in address instead of a real browser.
#[cfg(test)]
pub type TestBrowser = Box<dyn Fn(&str) + Send + Sync>;

#[cfg(test)]
fn test_browser() -> &'static std::sync::Mutex<Option<TestBrowser>> {
    static B: std::sync::Mutex<Option<TestBrowser>> = std::sync::Mutex::new(None);
    &B
}

/// The one local port whose `http://` sign-in addresses the pretend browser accepts (a pretend
/// Mastodon server on this computer): set by [`install_test_browser_for_local_server`].
#[cfg(test)]
fn trusted_local_port() -> &'static std::sync::Mutex<Option<u16>> {
    static P: std::sync::Mutex<Option<u16>> = std::sync::Mutex::new(None);
    &P
}

/// Holds the pretend browser; the next test that wants one waits for this one to be dropped.
#[cfg(test)]
pub struct BrowserGuard {
    _serial: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Drop for BrowserGuard {
    fn drop(&mut self) {
        *test_browser().lock().unwrap_or_else(|e| e.into_inner()) = None;
        *trusted_local_port().lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Tests only: install the pretend browser used by [`open_signin_url`] until the guard is dropped.
#[cfg(test)]
pub fn install_test_browser(b: TestBrowser) -> BrowserGuard {
    let g = no_test_browser();
    *test_browser().lock().unwrap_or_else(|e| e.into_inner()) = Some(b);
    g
}

/// Tests only: wait until no other test has the pretend browser, and keep it away until the
/// guard is dropped (a test of what happens without one).
#[cfg(test)]
pub fn no_test_browser() -> BrowserGuard {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    BrowserGuard { _serial: SERIAL.lock().unwrap_or_else(|e| e.into_inner()) }
}

/// Tests only: like [`install_test_browser`], and sign-in addresses on `http://127.0.0.1:<port>`
/// of one pretend server on this computer (a Mastodon server of a test) are accepted although the
/// Feeds sign-in is `https` only. Other ports and other hosts are still refused.
#[cfg(test)]
pub fn install_test_browser_for_local_server(port: u16, b: TestBrowser) -> BrowserGuard {
    let g = install_test_browser(b);
    *trusted_local_port().lock().unwrap_or_else(|e| e.into_inner()) = Some(port);
    g
}

/// Open a file of the vault with its default program, when its type is on the list of types that
/// open without a question (SEC-090). Any other type is refused here: the caller asks first
/// ([`vault_file_question`]) and opens it with [`open_vault_file_asked`] after a yes.
pub fn open_vault_file(path: &Path, vault_root: &Path) -> Result<(), String> {
    let real = check_vault_file(path, vault_root)?;
    if vault_file_question(&real).is_some() {
        return Err("Not opened: this type of file is opened only after you confirm".into());
    }
    launch(real.as_ref())
}

/// [`open_vault_file`] for a file the person confirmed: every type but programs.
pub fn open_vault_file_asked(path: &Path, vault_root: &Path) -> Result<(), String> {
    launch(check_vault_file(path, vault_root)?.as_ref())
}

/// What to ask before a vault file opens (SEC-090): `Ok(None)` when its type is on the list that
/// opens at once, `Ok(Some(question))` for any other type, whoever wrote the file, and the reason
/// when the file may not be opened at all (outside the vault, a program).
pub fn vault_file_question_for(path: &Path, vault_root: &Path) -> Result<Option<String>, String> {
    Ok(vault_file_question(&check_vault_file(path, vault_root)?))
}

/// The question for a vault file whose type is not on the list that opens at once (`None` when it is).
fn vault_file_question(real: &Path) -> Option<String> {
    let name = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let clean = clean_name(&name);
    let ext = extension(Path::new(&clean));
    if ATTACHMENT_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let kind = if ext.is_empty() { "a file without a type".to_string() } else { format!("a “.{ext}” file") };
    Some(format!("“{clean}” is {kind}. Shale opens only documents, pictures, sound and video without asking; another program would open this one."))
}

/// Open a media file outside the vault with its default program (MEDIA-017): a picture, PDF, sound
/// or video that a library link or a file link names. Nothing else is opened from there.
pub fn open_outside_media(path: &Path) -> Result<(), String> {
    launch(check_outside_media(path)?.as_ref())
}

/// Open the PDF that was just exported (it may be outside the vault, where the user chose).
pub fn open_exported_pdf(path: &Path) -> Result<(), String> {
    launch(check_exported_pdf(path)?.as_ref())
}

/// Open the Word file that was just exported (it may be outside the vault, where the user chose).
pub fn open_exported_docx(path: &Path) -> Result<(), String> {
    launch(check_exported_docx(path)?.as_ref())
}

/// Open a folder of rescued notes (see `recovery`) in the file manager. Only folders inside the
/// recovery folder are opened.
pub fn open_recovery_folder(path: &Path, recovery_root: &Path) -> Result<(), String> {
    if !crate::recovery::is_inside(recovery_root, path) {
        return Err("Not opened: not a folder of rescued notes".into());
    }
    launch(path.as_os_str())
}

/// Open the folder of crash reports (CRASH-005) in the file manager. Only the folder `root` and the folders inside it are opened.
pub fn open_crash_folder(folder: &Path, root: &Path) -> Result<(), String> {
    if !crate::crash_report::is_inside(root, folder) {
        return Err("Not opened: not the folder of crash reports".into());
    }
    launch(folder.as_os_str())
}

/// Open the themes folder in the file manager; it is made first when it is not there yet.
pub fn open_themes_folder(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not make the themes folder: {e}"))?;
    launch(dir.as_os_str())
}

/// The systems whose file manager Shale can show an item in (SEC-022, VAULT-050).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Linux,
    MacOs,
    Windows,
}

impl System {
    /// The system this build runs on (anything that is neither macOS nor Windows is taken for Linux).
    pub const fn this() -> System {
        if cfg!(windows) {
            System::Windows
        } else if cfg!(target_os = "macos") {
            System::MacOs
        } else {
            System::Linux
        }
    }
}

/// One program start of "show in the file manager": the program, its argument list (never a shell
/// line, SEC-005) and whether a failing exit means the next command of the plan is to be tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevealCommand {
    pub program: &'static str,
    pub args: Vec<std::ffi::OsString>,
    /// Linux D-Bus call: a file manager that does not answer is no reason to fail, `xdg-open` follows.
    /// Such a command is waited for (on a background task); the others are only started.
    pub fallback_on_failure: bool,
    /// Windows: the arguments are handed over as they are (`raw_arg`), not quoted by Rust. Explorer
    /// needs `/select,"C:\a b\x.md"`; Rust would write `"/select,C:\a b\x.md"`, which it does not parse.
    pub raw: bool,
}

/// `file://` address of an absolute path, every byte but the unreserved ones and `/` written as
/// `%XX` (a `,` in it would end an element of `dbus-send`'s array otherwise).
fn file_uri(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().replace('\\', "/").into_bytes();
    let mut uri = String::from("file://");
    if !bytes.starts_with(b"/") {
        uri.push('/');
    }
    for b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            uri.push(char::from(b));
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// What is started to show `path` (checked, absolute) in the system's file manager, in the order
/// to try: a folder is opened; a file is shown selected where the system can (macOS `open -R`,
/// Windows `explorer.exe /select,`, Linux the D-Bus call `FileManager1.ShowItems` with `dbus-send`),
/// on Linux with `xdg-open` of the folder that holds it after. Pure, so every system's list is
/// tested on every system (VAULT-050).
pub fn reveal_commands(system: System, path: &Path, is_dir: bool) -> Vec<RevealCommand> {
    let plain = |program: &'static str, target: &Path| RevealCommand { program, args: vec![target.as_os_str().to_owned()], fallback_on_failure: false, raw: false };
    let parent = path.parent().unwrap_or(path);
    match (system, is_dir) {
        (System::Linux, true) => vec![plain("xdg-open", path)],
        (System::MacOs, true) => vec![plain("open", path)],
        // a folder with spaces is fine for `explorer.exe <dir>` with Rust's normal quoting (`"C:\a b"`)
        (System::Windows, true) => vec![plain("explorer.exe", path)],
        (System::Linux, false) => {
            let args = ["--session", "--print-reply", "--reply-timeout=3000", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"];
            let mut args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
            args.push(format!("array:string:{}", file_uri(path)).into());
            args.push("string:".into());
            vec![RevealCommand { program: "dbus-send", args, fallback_on_failure: true, raw: false }, plain("xdg-open", parent)]
        }
        (System::MacOs, false) => vec![RevealCommand { program: "open", args: vec!["-R".into(), path.as_os_str().to_owned()], fallback_on_failure: false, raw: false }],
        (System::Windows, false) => {
            let mut arg = std::ffi::OsString::from("/select,\"");
            arg.push(path);
            arg.push("\"");
            // Explorer answers with exit code 1 even when it worked, so its status is never read
            vec![RevealCommand { program: "explorer.exe", args: vec![arg], fallback_on_failure: false, raw: true }]
        }
    }
}

/// The item to show in the file manager if it lies inside the vault (or is the vault folder),
/// after resolving links, so a link in the vault pointing outside is refused. Showing is no
/// opening, so a program file may be shown (it is not run). Answers the real path and whether it
/// is a folder.
pub fn check_reveal(path: &Path, vault_root: &Path) -> Result<(PathBuf, bool), String> {
    let real = std::fs::canonicalize(path).map_err(|e| format!("Not shown: {}: {e}", path.display()))?;
    let root = std::fs::canonicalize(vault_root).map_err(|e| format!("Not shown: {e}"))?;
    if !real.starts_with(&root) {
        return Err("Not shown: the item is outside the vault".into());
    }
    if !real.is_dir() && !real.is_file() {
        return Err("Not shown: not a file or a folder".into());
    }
    let dir = real.is_dir();
    Ok((crate::fsutil::plain_path(real), dir))
}

/// What to start to show a file or folder of the vault in the system's file manager (VAULT-050):
/// the checks (SEC-006) run here, at once, so a refusal is known before anything starts; the
/// commands are run by [`run_reveal`], on a background task.
pub fn reveal_plan(path: &Path, vault_root: &Path) -> Result<Vec<RevealCommand>, String> {
    let (real, dir) = check_reveal(path, vault_root)?;
    // tests: nothing starts; the recorder of this thread (`RevealRecorder`) is told what would be shown
    #[cfg(test)]
    {
        REVEALS.with(|r| {
            if let Some(list) = r.borrow_mut().as_mut() {
                list.push((real, !dir));
            }
        });
        // a recorder made with `failing()` gives a plan that run_reveal answers with an error
        Ok(if REVEAL_FAILS.with(|f| f.get()) { vec![RevealCommand { program: "fails-in-tests", args: Vec::new(), fallback_on_failure: false, raw: false }] } else { Vec::new() })
    }
    #[cfg(not(test))]
    Ok(reveal_commands(System::this(), &real, dir))
}

/// Run the plan of [`reveal_plan`] (it may wait for the D-Bus call, so not on the UI thread): the
/// first command that works ends it; when none does, the error says why (a toast, VAULT-050).
pub fn run_reveal(commands: Vec<RevealCommand>) -> Result<(), String> {
    #[cfg(test)]
    {
        match commands.first() {
            Some(c) if c.program == "fails-in-tests" => Err("Could not show it in the file browser: nothing answered".into()),
            _ => Ok(()),
        }
    }
    #[cfg(not(test))]
    run_commands(&commands, &start_reveal)
}

/// How a command was started: `Err` it could not be, `Ok(None)` it runs on and is not waited for,
/// `Ok(Some(worked))` it was waited for.
type Started = Result<Option<bool>, String>;

/// Try the commands in order until one starts and works. Pure apart from `start`, so a failing
/// fallback is tested with a pretend start.
fn run_commands(commands: &[RevealCommand], start: &dyn Fn(&RevealCommand) -> Started) -> Result<(), String> {
    let mut last = String::from("Could not show it in the file browser");
    for c in commands {
        match start(c) {
            Ok(None | Some(true)) => return Ok(()),
            Ok(Some(false)) => last = format!("Could not show it in the file browser: {} did not answer", c.program),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(not(test))]
fn start_reveal(c: &RevealCommand) -> Started {
    let mut command = crate::program::unconfined(c.program, crate::program::Why::OpensForTheUser);
    for a in &c.args {
        #[cfg(windows)]
        if c.raw {
            use std::os::windows::process::CommandExt;
            command.raw_arg(a);
            continue;
        }
        command.arg(a);
    }
    let mut child = command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("Could not show it in the file browser: {}: {e}", c.program))?;
    if c.fallback_on_failure {
        return Ok(Some(child.wait().is_ok_and(|s| s.success())));
    }
    // reap it in the background so it never stays a zombie
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(None)
}

#[cfg(test)]
thread_local! {
    /// What this test thread's [`RevealRecorder`] has been asked to show: the real path, and whether it is a file to select.
    static REVEALS: std::cell::RefCell<Option<Vec<(PathBuf, bool)>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// Whether the recorder of this thread makes the run of the plan fail.
    static REVEAL_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests only: records what [`reveal_plan`] would show on this thread instead of
/// starting a file manager (a test build never starts one, rabalyn/shale#313, #746).
#[cfg(test)]
pub struct RevealRecorder;

#[cfg(test)]
impl RevealRecorder {
    pub fn install() -> RevealRecorder {
        REVEALS.with(|r| *r.borrow_mut() = Some(Vec::new()));
        RevealRecorder
    }

    /// Like `install`, and every plan then fails when it is run (no file manager answered).
    pub fn failing() -> RevealRecorder {
        REVEAL_FAILS.with(|f| f.set(true));
        Self::install()
    }

    /// The items shown so far, oldest first: the path, and whether it is a file selected in its folder (a folder is opened).
    pub fn shown(&self) -> Vec<(PathBuf, bool)> {
        REVEALS.with(|r| r.borrow().clone().unwrap_or_default())
    }
}

#[cfg(test)]
impl Drop for RevealRecorder {
    fn drop(&mut self) {
        REVEALS.with(|r| *r.borrow_mut() = None);
        REVEAL_FAILS.with(|f| f.set(false));
    }
}

/// Save `data` (a mail attachment, say) as `name` in Shale's private temp folder and open that
/// copy, when it is a document or media type (SEC-034). Each call uses a fresh folder, so
/// same-named attachments never clash. What would ask first ([`judge_attachment`]) is refused here;
/// [`open_temp_copy_asked`] is for after the person said yes.
pub fn open_temp_copy(name: &str, data: &[u8]) -> Result<(), String> {
    match judge_attachment(name, data) {
        Opening::Allowed => open_checked_copy(name, data),
        Opening::Ask(_) => Err("Not opened: this type of file is opened only after you confirm".into()),
        Opening::Refused(why) => Err(why),
    }
}

/// [`open_temp_copy`] for a file the person confirmed: every type but programs.
pub fn open_temp_copy_asked(name: &str, data: &[u8]) -> Result<(), String> {
    match judge_attachment(name, data) {
        Opening::Refused(why) => Err(why),
        _ => open_checked_copy(name, data),
    }
}

fn open_checked_copy(name: &str, data: &[u8]) -> Result<(), String> {
    let path = save_temp_copy(name, data)?;
    let checked = match check_temp_file(&path) {
        Ok(p) => p,
        Err(e) => {
            // a refused copy (a program, a .desktop file) is not left lying around
            if let Some(dir) = path.parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
            return Err(e);
        }
    };
    launch(checked.as_ref())
}

/// Removes a temp copy made by `save_temp_copy` with its folder. Nothing outside Shale's temp folder is touched.
pub fn discard_temp_copy(path: &Path) {
    let (Some(dir), Ok(root)) = (path.parent(), temp_root().and_then(|r| std::fs::canonicalize(r).map_err(|e| e.to_string()))) else { return };
    if let Ok(dir) = std::fs::canonicalize(dir) {
        if dir.parent() == Some(root.as_path()) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// The address to open, or why it is refused. Control characters (which could smuggle in a
/// second line or option), blanks inside the address, a user name or password in a web address
/// (`https://shop.example@other.example/` reads like the first host and goes to the second) and
/// unknown schemes are refused (SEC-036). A `mailto:` keeps only its recipient and the keys `to`, `cc`,
/// `bcc`, `subject` and `body` (SEC-092).
pub fn check_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("There is no address to open".into());
    }
    if url.chars().any(|c| c.is_control()) {
        return Err("Not opened: the address contains control characters".into());
    }
    if url.chars().any(|c| c.is_whitespace() || is_invisible(c)) {
        return Err("Not opened: the address contains blanks or invisible characters".into());
    }
    let lower = url.to_ascii_lowercase();
    let url = if lower.starts_with("www.") { format!("https://{url}") } else { url.to_string() };
    let lower = url.to_ascii_lowercase();
    let scheme = lower.split_once(':').map(|(s, _)| s).unwrap_or("");
    match scheme {
        "http" | "https" => {
            let rest = &url[scheme.len() + 1..];
            let authority = rest.strip_prefix("//").map(|r| r.split(['/', '?', '#']).next().unwrap_or("")).unwrap_or("");
            if authority.contains('@') {
                return Err("Not opened: the address has a user name or password in front of the host".into());
            }
            Ok(url)
        }
        "mailto" => Ok(rebuild_mailto(&url)),
        _ => Err(format!("Not opened: only web and mail addresses are opened, not “{}”", url.chars().take(40).collect::<String>())),
    }
}

/// A `mailto:` address rebuilt from its parts (SEC-092): the recipient part is kept, and of the
/// query only the keys `to`, `cc`, `bcc`, `subject` and `body` (compared after percent-decoding and
/// case folding, so `%61ttach` and `ATTACH` are no way round); every other key (`attach`,
/// `attachment`, and whatever a mail program may learn to do with a key) is dropped.
fn rebuild_mailto(url: &str) -> String {
    let rest = &url["mailto:".len()..];
    let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
    let to = to.split('#').next().unwrap_or("");
    let kept: Vec<&str> = query
        .split('#')
        .next()
        .unwrap_or("")
        .split('&')
        .filter(|kv| {
            let key = crate::media::percent_decode(kv.split('=').next().unwrap_or("")).to_ascii_lowercase();
            matches!(key.as_str(), "to" | "cc" | "bcc" | "subject" | "body")
        })
        .collect();
    if kept.is_empty() {
        format!("mailto:{to}")
    } else {
        format!("mailto:{to}?{}", kept.join("&"))
    }
}

/// A character that shows nothing or changes the direction of the text around it (Unicode
/// "format" characters: zero-width, bidi marks and overrides, the byte order mark, tags), which a
/// file name or address may use to look like something else. Removed before a name is checked.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}' | '\u{08E2}' | '\u{180E}'
        | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

/// A file name as the system will read it: invisible characters removed, and the dots and blanks
/// at the end that Windows drops (`a.exe.` is `a.exe` there).
pub fn clean_name(name: &str) -> String {
    let no_invisible: String = name.chars().filter(|c| !is_invisible(*c)).collect();
    no_invisible.trim_end_matches(['.', ' ']).to_string()
}

/// File types that start a program or script. Never opened, whoever offers them.
const PROGRAM_EXTENSIONS: &[&str] = &[
    "desktop",
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "fish",
    "exe",
    "bat",
    "cmd",
    "com",
    "appimage",
    "jar",
    "py",
    "pyc",
    "pl",
    "pm",
    "rb",
    "run",
    "bin",
    "msi",
    "scr",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "cpl",
    "lnk",
    "reg",
    "app",
    "command",
    "workflow",
    "action",
    "pkg",
    "dmg",
    "deb",
    "rpm",
    "php",
    "jnlp",
    "elf",
    "out",
    "so",
    "dll",
    "url",
    "webloc",
    "terminal",
    "service",
    "flatpakref",
    "snap",
    // more Windows program and script types (the list is the same on every system, SEC-022)
    "pif",
    "msp",
    "msc",
    "scf",
    "inf",
    "chm",
    "gadget",
    "application",
    "appref-ms",
    "vb",
    "ws",
    // more types that run code or mount something when opened (SEC-034)
    "pyw",
    "theme",
    "themepack",
    "library-ms",
    "search-ms",
    "searchconnector-ms",
    "settingcontent-ms",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "rdp",
    "appinstaller",
    "appx",
    "appxbundle",
    "msix",
    "msixbundle",
    "xll",
    "xlam",
    "ppam",
    "docm",
    "dotm",
    "xlsm",
    "xltm",
    "pptm",
    "potm",
    "sldm",
    "mht",
    "mhtml",
    "tool",
    "inetloc",
    "fileloc",
    "mobileconfig",
    "wsc",
    "ocx",
    "sys",
    "drv",
    "diagcab",
    "slk",
    "xbap",
    // more Windows types: Python archives, macro-enabled and add-in Office types, Access databases,
    // OneNote, installers and shortcuts that run code. The legacy documents `.doc`, `.xls`, `.ppt` and
    // their templates are common and are not here: they ask first (SEC-090)
    "pyz",
    "pyzw",
    "ppsm",
    "pps",
    "ppa",
    "xlsb",
    "xla",
    "xlm",
    "xlw",
    "mdb",
    "accdb",
    "accde",
    "mde",
    "adp",
    "ade",
    "one",
    "onepkg",
    "vsto",
    "msu",
    "website",
    "ica",
    "sct",
    "psd1",
    "vsdm",
    "pub",
    // macOS: disk images, shortcuts and flat installer packages
    "sparseimage",
    "cdr",
    "afploc",
    "shortcut",
    "mpkg",
    // Linux desktops: repositories, packages and plug-ins that install or run code
    "flatpakrepo",
    "ymp",
    "plasmoid",
    "kwinscript",
];

/// Document types that are safe to open even if the file system marks them executable (where
/// there is an executable bit at all).
#[cfg(unix)]
const DOCUMENT_EXTENSIONS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "txt", "md", "csv", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "mp3", "mp4", "m4v", "m4a", "wav", "ogg", "flac", "mkv", "webm", "mov", "avi",
    "eml", "ics", "vcf", "zip", "epub",
];

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// File types that open without asking, a mail attachment and a file of the vault alike: documents,
/// pictures, sound and video that cannot carry macros or scripts. Everything else asks first, with
/// "No" as the default (SEC-034, SEC-090); a program never opens at all.
const ATTACHMENT_EXTENSIONS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "txt", "md", "csv", "docx", "xlsx", "pptx", "odt", "ods", "odp", "rtf", "mp3", "mp4", "m4v", "m4a", "wav", "ogg", "oga", "opus", "flac", "mkv", "webm", "mov", "avi", "eml", "ics",
    "vcf", "log", "epub", "aac", "ogv", "tif", "tiff", "heic", "heif", "avif", "jfif", "ico", "aif", "aiff", "weba", "wmv", "mpg", "mpeg", "3gp",
];

/// Plain text types: a first line like `#!` is only text there.
const TEXT_EXTENSIONS: &[&str] = &["txt", "md", "csv", "log"];

/// How many bytes of a file are looked at to tell a program from a document.
const SNIFF_LEN: usize = 512;

/// What kind of program the first bytes of a file are, whatever its name says: Windows (`MZ`),
/// ELF, Mach-O, a script with a `#!` line, a `.desktop` or internet shortcut file (SEC-034).
fn sniff_program(head: &[u8], ext: &str) -> Option<&'static str> {
    let text = TEXT_EXTENSIONS.contains(&ext);
    if head.starts_with(b"\x7fELF") {
        return Some("a program");
    }
    if [[0xFE, 0xED, 0xFA, 0xCE], [0xFE, 0xED, 0xFA, 0xCF], [0xCE, 0xFA, 0xED, 0xFE], [0xCF, 0xFA, 0xED, 0xFE], [0xCA, 0xFE, 0xBA, 0xBE], [0xBE, 0xBA, 0xFE, 0xCA]].iter().any(|m| head.starts_with(m)) {
        return Some("a program");
    }
    if !text && head.starts_with(b"MZ") {
        return Some("a Windows program");
    }
    if !text && head.starts_with(b"#!") {
        return Some("a script");
    }
    let trimmed = head.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(head);
    let trimmed = &trimmed[trimmed.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(trimmed.len())..];
    if trimmed.starts_with(b"[Desktop Entry]") || trimmed.starts_with(b"[InternetShortcut]") || trimmed.starts_with(b"[Shortcut]") {
        return Some("a shortcut that starts a program");
    }
    None
}

/// What may be done with a mail attachment (SEC-034).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    /// A document or media type: opens at once.
    Allowed,
    /// Not a type Shale opens by itself: the person is asked first (the question's text is here).
    Ask(String),
    /// A program, whatever the name says: never opened (the reason is here).
    Refused(String),
}

/// Judge an attachment from its name and its first bytes: a program type or program content is
/// refused (the content wins over the extension, and invisible and bidi characters and the dots
/// and blanks Windows drops at the end of a name are taken out first), a document or media type
/// is allowed, anything else asks.
pub fn judge_attachment(name: &str, data: &[u8]) -> Opening {
    let clean = clean_name(name);
    let ext = extension(Path::new(&clean));
    if PROGRAM_EXTENSIONS.contains(&ext.as_str()) {
        return Opening::Refused(format!("Not opened: “.{ext}” files can run programs"));
    }
    if let Some(what) = sniff_program(&data[..data.len().min(SNIFF_LEN)], &ext) {
        return Opening::Refused(format!("Not opened: the file is {what}, whatever its name says"));
    }
    if ATTACHMENT_EXTENSIONS.contains(&ext.as_str()) {
        return Opening::Allowed;
    }
    let kind = if ext.is_empty() { "a file without a type".to_string() } else { format!("a “.{ext}” file") };
    let shown = Path::new(&clean).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| clean.clone());
    Opening::Ask(format!("“{shown}” is {kind}. Shale opens only documents, pictures, sound and video without asking; another program would open this one."))
}

/// What program the first bytes of a file are when its name does not say so (`report.pdf` that is an
/// ELF file, a script or a shortcut), so that an importer can save it under a harmless name
/// (SEC-058). A name that already says program (`.sh`, `.exe`) is not a disguise: `None`.
pub fn disguised_program(name: &str, head: &[u8]) -> Option<&'static str> {
    let ext = extension(Path::new(&clean_name(name)));
    if PROGRAM_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    sniff_program(&head[..head.len().min(SNIFF_LEN)], &ext)
}

/// The first bytes of a file (empty when it cannot be read).
fn head_of(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut buf = vec![0u8; SNIFF_LEN];
    let n = crate::fsutil::open_read(path).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    buf.truncate(n);
    buf
}

/// Why this file must not be handed to another program, if so: a program type, program content
/// (by its first bytes, whatever the name), or marked executable (documents excepted).
fn refuse_program(path: &Path) -> Result<(), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = extension(Path::new(&clean_name(&name)));
    if PROGRAM_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!("Not opened: “.{ext}” files can run programs"));
    }
    if let Some(what) = sniff_program(&head_of(path), &ext) {
        return Err(format!("Not opened: the file is {what}, whatever its name says"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let exec = std::fs::metadata(path).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false);
        if exec && !DOCUMENT_EXTENSIONS.contains(&ext.as_str()) {
            return Err("Not opened: the file is executable".into());
        }
    }
    Ok(())
}

/// A regular file (not a folder, not a device), resolved through links.
fn real_file(path: &Path) -> Result<PathBuf, String> {
    let real = std::fs::canonicalize(path).map_err(|e| format!("Not opened: {}: {e}", path.display()))?;
    if !real.is_file() {
        return Err("Not opened: not a regular file".into());
    }
    Ok(real)
}

/// The file to open if it lies inside the vault (after resolving links, so a link in the vault
/// pointing outside is refused) and is not a program.
pub fn check_vault_file(path: &Path, vault_root: &Path) -> Result<PathBuf, String> {
    let real = real_file(path)?;
    let root = std::fs::canonicalize(vault_root).map_err(|e| format!("Not opened: {e}"))?;
    if !real.starts_with(&root) {
        return Err("Not opened: the file is outside the vault".into());
    }
    refuse_program(path)?;
    refuse_program(&real)?;
    Ok(real)
}

/// The file to open if it is a media file (picture, PDF, sound or video by its name, and not a
/// program), a regular file, after resolving links: the files of outside links are opened with no
/// vault around them, so the kind of file is the check (MEDIA-017).
pub fn check_outside_media(path: &Path) -> Result<PathBuf, String> {
    // before the disk is asked at all: a path on another computer or a device path is never touched (SEC-036)
    if let Some(host) = crate::media::outside::network_host(path) {
        return Err(format!("Not opened: the file is on another computer or a device ({host})"));
    }
    let real = real_file(path)?;
    if crate::media::media_kind(path).is_none() || crate::media::media_kind(&real).is_none() {
        return Err("Not opened: only pictures, PDFs, sounds and videos are opened from outside the vault".into());
    }
    refuse_program(path)?;
    refuse_program(&real)?;
    Ok(real)
}

/// The exported PDF to open: a PDF file that is not executable.
pub fn check_exported_pdf(path: &Path) -> Result<PathBuf, String> {
    let real = real_file(path)?;
    if extension(&real) != "pdf" {
        return Err("Not opened: not a PDF".into());
    }
    refuse_program(&real)?;
    Ok(real)
}

/// The file to open if it is a Word file that exists and not a program.
fn check_exported_docx(path: &Path) -> Result<PathBuf, String> {
    let real = real_file(path)?;
    if extension(&real) != "docx" {
        return Err("Not opened: not a Word file".into());
    }
    refuse_program(&real)?;
    Ok(real)
}

/// The file to open if it is inside Shale's private temp folder and not a program.
fn check_temp_file(path: &Path) -> Result<PathBuf, String> {
    let real = real_file(path)?;
    let root = std::fs::canonicalize(temp_root()?).map_err(|e| format!("Not opened: {e}"))?;
    if !real.starts_with(&root) {
        return Err("Not opened: the file is not in Shale's temp folder".into());
    }
    refuse_program(&real)?;
    Ok(real)
}

/// Shale's own temp folder, owner-only (0700) and owned by the current user. It is in the
/// user's runtime folder when there is one (already private), else in the system temp folder,
/// where an existing folder of that name that is not ours is refused.
fn temp_root() -> Result<PathBuf, String> {
    crate::fsutil::private_temp_root("shale-open").map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { "Not opened: the temp folder is not ours".to_string() } else { format!("Could not make the temp folder: {e}") })
}

/// A file name that is safe to create: no folders in it, no invisible or bidi characters, no
/// characters Windows forbids (`:` would name a stream of another file), nothing hidden, no
/// dots or blanks at the end, no device name (`CON`), not empty.
fn safe_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !is_invisible(*c)).map(|c| if c.is_control() || matches!(c, '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    let clean = clean.trim().trim_start_matches('.').chars().take(120).collect::<String>();
    let clean = clean.trim_end_matches(['.', ' ']).to_string();
    let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit());
    if clean.is_empty() {
        "file".into()
    } else if device {
        format!("_{clean}")
    } else {
        clean
    }
}

/// What `com.apple.quarantine` is set to for a file Shale saved from outside: flags `0083` (a
/// downloaded file, the user may open it after the system's question), the time in hex, the
/// program and an id; Gatekeeper then asks before it runs anything.
#[cfg(any(target_os = "macos", test))]
fn quarantine_value(now_secs: u64) -> String {
    format!("0083;{now_secs:x};Shale;{now_secs:016x}")
}

/// The text of the `Zone.Identifier` stream Windows keeps for a file from the internet
/// (`ZoneId=3`): Explorer, Office and SmartScreen treat the file as downloaded. With the address
/// the file came from, the stream names it (`HostUrl`); an address with a control character is left out.
#[cfg(any(windows, test))]
fn zone_identifier(source: Option<&str>) -> String {
    let mut text = "[ZoneTransfer]\r\nZoneId=3\r\n".to_string();
    if let Some(url) = source.map(str::trim).filter(|u| !u.is_empty() && !u.chars().any(char::is_control)) {
        text.push_str(&format!("HostUrl={url}\r\n"));
    }
    text
}

/// What is added to the name of a file from a server whose type is not on the list that opens at
/// once (SEC-091): the system then finds no program or document type in the name.
const DOWNLOAD_SUFFIX: &str = ".download";

/// The name a file from a server (a chat, a ticket, a mail, a document store) is saved under
/// (SEC-091): invisible characters and the dots and blanks Windows drops removed, and `.download`
/// added when its type is not on the list that opens at once, so that `setup.pyz` is saved as
/// `setup.pyz.download` and no system treats it as something to run. Documents, pictures, sound and
/// video keep their names, and so do names that carry a harmless suffix already (`.bin` from the
/// importer's rename of a disguised program, SEC-058, and `.download`).
pub fn remote_file_name(name: &str) -> String {
    let clean = clean_name(name);
    let ext = extension(Path::new(&clean));
    if ATTACHMENT_EXTENSIONS.contains(&ext.as_str()) || ext == "bin" || ext == "download" {
        clean
    } else {
        format!("{clean}{DOWNLOAD_SUFFIX}")
    }
}

/// Mark a file Shale saved from a mail or a server as coming from outside (Mark of the Web, SEC-035):
/// Windows gets the `Zone.Identifier` stream, macOS the `com.apple.quarantine` attribute; Linux has
/// no such mark. `source` is the address the file came from, when there is one (Windows keeps it in the
/// stream). A file system without streams or attributes fails; callers go on without the mark.
pub fn mark_downloaded(path: &Path, source: Option<&str>) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        std::fs::write(stream, zone_identifier(source))
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        // the quarantine attribute has no place for the address
        let _ = source;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let value = quarantine_value(now);
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        // SAFETY: both strings are NUL-terminated and outlive the call; the value is passed with its length.
        let r = unsafe { libc::setxattr(c_path.as_ptr(), c"com.apple.quarantine".as_ptr(), value.as_ptr().cast(), value.len(), 0, 0) };
        if r == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (path, source);
        Ok(())
    }
}

/// A private temp copy of `data` (a folder of its own in Shale's owner-only temp folder, SEC-006), not
/// opened: the mail reading pane plays an audio attachment from it (MAIL-240). Remove it with
/// `discard_temp_copy`.
pub fn save_temp_copy(name: &str, data: &[u8]) -> Result<PathBuf, String> {
    let root = temp_root()?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = root.join(format!("{}-{nanos:x}", std::process::id()));
    crate::fsutil::ensure_private_dir(&dir).map_err(|e| format!("Could not make the temp folder: {e}"))?;
    let path = dir.join(safe_name(name));
    crate::fsutil::create_new(&path, data).map_err(|e| format!("Could not save the file: {e}"))?;
    // a copy of what a mail brought is marked as from outside, so the system asks before it runs anything (SEC-035)
    let _ = mark_downloaded(&path, None);
    Ok(path)
}

/// A Windows path without the verbatim prefix that `canonicalize` adds (`\\?\C:\x` becomes
/// `C:\x`, `\\?\UNC\host\share` becomes `\\host\share`): the shell does not understand it.
/// Anything else is returned unchanged. Works on UTF-16 text, so no path is ever altered by a
/// conversion.
#[cfg(any(windows, test))]
fn strip_verbatim(path: &[u16]) -> Vec<u16> {
    let wide = |t: &str| t.encode_utf16().collect::<Vec<u16>>();
    let unc = wide(r"\\?\UNC\");
    if path.starts_with(&unc) {
        return [wide(r"\\"), path[unc.len()..].to_vec()].concat();
    }
    let verbatim = wide(r"\\?\");
    // only the drive form: other verbatim names (devices, volume GUIDs) are left alone
    let drive = path.len() >= verbatim.len() + 2 && path[verbatim.len() + 1] == u16::from(b':') && char::from_u32(u32::from(path[verbatim.len()])).is_some_and(|c| c.is_ascii_alphabetic());
    if path.starts_with(&verbatim) && drive {
        return path[verbatim.len()..].to_vec();
    }
    path.to_vec()
}

/// What the Windows shell is asked: the verb `open` and the file or address, both as
/// NUL-terminated UTF-16 text, the verbatim prefix removed (SEC-022). Everything but the call
/// itself, so tests on every system can check it.
#[cfg(any(windows, test))]
fn shell_request(target: &[u16]) -> (Vec<u16>, Vec<u16>) {
    let file = strip_verbatim(target).into_iter().chain(std::iter::once(0)).collect();
    let verb = "open".encode_utf16().chain(std::iter::once(0)).collect();
    (verb, file)
}

/// Windows: hand the address or file to the shell's "open" verb. No command line is built, so
/// nothing in `target` can be taken for a switch or a second command (SEC-005).
#[cfg(windows)]
fn launch_windows(target: &std::ffi::OsStr) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let raw: Vec<u16> = target.encode_wide().collect();
    let (verb, file) = shell_request(&raw);
    // tests: a recording fake on this thread only (`FakeXdgOpen`) gets the verb and file instead of the shell
    #[cfg(test)]
    if record_shell_open(&verb, &file) {
        return Ok(());
    }
    // a thread of its own: the shell wants COM set up on the calling thread, and it may take a moment
    let code = std::thread::spawn(move || {
        // SAFETY: the strings are NUL-terminated and outlive the call; the other arguments are null.
        unsafe {
            let hr = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as _);
            let r = ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) as usize;
            if hr >= 0 {
                CoUninitialize();
            }
            r
        }
    })
    .join()
    .map_err(|_| "Could not open it: the shell call failed".to_string())?;
    // ShellExecuteW answers with a value above 32 when it worked, an error code up to 32 if not
    if code > 32 {
        Ok(())
    } else {
        Err(format!("Could not open it: the system answered {code}"))
    }
}

/// Start the system's opener for an address or a file that has been checked.
fn launch(target: &std::ffi::OsStr) -> Result<(), String> {
    // tests: the pretend program gets what would be opened (nothing starts). A recording fake
    // `xdg-open` of this thread (`FakeXdgOpen`) comes first: it tests the real start-up.
    #[cfg(test)]
    if !fake_opener_installed() {
        if let Some(b) = test_browser().lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            b(&target.to_string_lossy());
            return Ok(());
        }
        // a test build never starts the real opener (#313): without a fake the call is only noted
        unfaked_opens().lock().unwrap_or_else(|e| e.into_inner()).push(target.to_string_lossy().into_owned());
        return Ok(());
    }
    #[cfg(windows)]
    {
        launch_windows(target)
    }
    #[cfg(not(windows))]
    {
        launch_program(target)
    }
}

/// Linux and macOS: the opener program, started with the target as its only argument.
#[cfg(not(windows))]
fn launch_program(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        #[cfg(target_os = "linux")]
        let program = "xdg-open";
        #[cfg(target_os = "macos")]
        let program = "open";
        let mut command = crate::program::unconfined(program, crate::program::Why::OpensForTheUser);
        // tests: a recording fake on this thread only (`FakeXdgOpen`), so parallel tests never see it
        #[cfg(test)]
        if let Some(fake) = fake_opener_command() {
            command = fake;
        }
        let mut child = command.arg(target).spawn().map_err(|e| format!("Could not open it: {e}"))?;
        // reap it in the background so it never stays a zombie
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = target;
        Err("Could not open it: unsupported".to_string())
    }
}

#[cfg(all(test, unix))]
thread_local! {
    /// The script of the fake opener of this test thread.
    static FAKE_OPENER: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, windows))]
thread_local! {
    /// The calls (one file each) the fake shell of this test thread has got.
    static FAKE_OPENER: std::cell::RefCell<Option<Vec<Vec<String>>>> = const { std::cell::RefCell::new(None) };
}

/// Tests: what was opened with no fake and no pretend browser installed; nothing was started (#313).
#[cfg(test)]
fn unfaked_opens() -> &'static std::sync::Mutex<Vec<String>> {
    static OPENS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    &OPENS
}

#[cfg(test)]
fn fake_opener_installed() -> bool {
    FAKE_OPENER.with(|f| f.borrow().is_some())
}

#[cfg(all(test, not(windows)))]
fn fake_opener_command() -> Option<std::process::Command> {
    // run through `sh`, never by executing the written file (a parallel test's fork could hold
    // it open for writing, which makes starting it fail with "text file busy")
    FAKE_OPENER.with(|f| {
        f.borrow().as_ref().map(|script| {
            let mut c = std::process::Command::new("sh");
            c.arg(script).arg("--");
            c
        })
    })
}

/// Windows tests: what the shell would have got (verb and file, NUL-terminated) goes to the
/// fake of this thread, if there is one. Answers whether it did.
#[cfg(all(test, windows))]
fn record_shell_open(verb: &[u16], file: &[u16]) -> bool {
    let text = |w: &[u16]| String::from_utf16_lossy(w.strip_suffix(&[0]).unwrap_or(w));
    assert_eq!(text(verb), "open", "the shell is always asked for the open verb");
    FAKE_OPENER.with(|f| match f.borrow_mut().as_mut() {
        Some(calls) => {
            calls.push(vec![text(file)]);
            true
        }
        None => false,
    })
}

/// Tests only: a recording fake opener for the calling thread, whatever the system. On Linux
/// and macOS (`xdg-open` / `open`) everything the opener starts on this thread goes to a small
/// shell script that writes the arguments it got to a file; the real chokepoint (checks, temp
/// copies, the argument list, starting a child) is exercised. It needs a Unix shell. On Windows
/// the fake takes the place of the `ShellExecuteW` call only: it records the file the shell
/// would have been given (verbatim prefix already removed), after the verb was checked to be
/// `open`.
#[cfg(test)]
pub struct FakeXdgOpen {
    #[cfg(unix)]
    _dir: test_dir::TestDir,
}

#[cfg(test)]
impl FakeXdgOpen {
    #[cfg(unix)]
    pub fn install() -> FakeXdgOpen {
        let dir = test_dir::TestDir::new("fake-xdg-open");
        std::fs::create_dir_all(dir.join("calls")).unwrap();
        // one file per call (written whole, then renamed), one argument per line
        let script = dir.join("xdg-open");
        let text = format!("#!/bin/sh\nshift\nf=\"{d}/calls/$$.tmp\"\nprintf '%s\\n' \"$@\" > \"$f\" && mv \"$f\" \"{d}/calls/$$.call\"\n", d = dir.display());
        std::fs::write(&script, text).unwrap();
        FAKE_OPENER.with(|f| *f.borrow_mut() = Some(script));
        FakeXdgOpen { _dir: dir }
    }

    #[cfg(windows)]
    pub fn install() -> FakeXdgOpen {
        FAKE_OPENER.with(|f| *f.borrow_mut() = Some(Vec::new()));
        FakeXdgOpen {}
    }

    /// Wait until `n` calls have come in (at most 10 s) and return the argument lists, oldest
    /// first. Fails the test when there are fewer, or more.
    pub fn calls(&self, n: usize) -> Vec<Vec<String>> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let got = self.recorded();
            if got.len() >= n || std::time::Instant::now() > deadline {
                assert_eq!(got.len(), n, "the fake xdg-open got these calls: {got:?}");
                return got;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// The calls so far (nothing is waited for): one argument list each, oldest first.
    #[cfg(unix)]
    pub fn recorded(&self) -> Vec<Vec<String>> {
        let mut v: Vec<_> = std::fs::read_dir(self._dir.join("calls"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "call"))
            .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap(), std::fs::read_to_string(e.path()).unwrap().lines().map(String::from).collect::<Vec<_>>()))
            .collect();
        v.sort_by_key(|(t, _)| *t);
        v.into_iter().map(|(_, a)| a).collect()
    }

    #[cfg(windows)]
    pub fn recorded(&self) -> Vec<Vec<String>> {
        FAKE_OPENER.with(|f| f.borrow().clone().unwrap_or_default())
    }
}

#[cfg(test)]
impl Drop for FakeXdgOpen {
    fn drop(&mut self) {
        FAKE_OPENER.with(|f| *f.borrow_mut() = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("opener-{tag}"))
    }

    // spec: SEC-006
    #[test]
    fn only_web_and_mail_addresses_are_opened() {
        for ok in ["http://example.com", "https://example.com/a?b=c#d", "HTTPS://Example.com", "HtTp://x.y", "mailto:ada@example.com", "MAILTO:a@b.c", "  https://example.com  "] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
        assert_eq!(check_url("www.example.com").unwrap(), "https://www.example.com");
        assert_eq!(check_url("WWW.Example.com").unwrap(), "https://WWW.Example.com");
        for bad in [
            "",
            "   ",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ftp://example.com",
            "data:text/html,hi",
            "smb://host/share",
            "ssh://host",
            "tel:123",
            "vscode://open",
            "/etc/passwd",
            "example.com",
            "-n",
            "--help",
            "https://example.com\nfile:///etc/passwd",
            "https://exa\0mple.com",
            "http://x\r\ny",
            "https://a\u{7f}b",
            "ht tp://x",
            "https//x",
            "x-scheme:http://a",
        ] {
            assert!(check_url(bad).is_err(), "{bad:?} must be refused");
        }
    }

    // spec: SEC-006
    #[test]
    fn vault_files_are_checked() {
        let root = tmp("vault");
        let out = tmp("outside");
        fs::write(root.join("doc.pdf"), "x").unwrap();
        fs::write(root.join("Photo.PNG"), "x").unwrap();
        fs::write(out.join("secret.txt"), "x").unwrap();
        assert!(check_vault_file(&root.join("doc.pdf"), &root).is_ok());
        assert!(check_vault_file(&root.join("Photo.PNG"), &root).is_ok());
        // outside the vault, also through a ../ path
        assert!(check_vault_file(&out.join("secret.txt"), &root).is_err());
        let sneaky = root.join("..").join(out.file_name().unwrap()).join("secret.txt");
        assert!(check_vault_file(&sneaky, &root).is_err());
        // missing files and folders
        assert!(check_vault_file(&root.join("nope.pdf"), &root).is_err());
        assert!(check_vault_file(&root, &root).is_err());
        // a link inside the vault that points outside
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(out.join("secret.txt"), root.join("link.txt")).unwrap();
            assert!(check_vault_file(&root.join("link.txt"), &root).is_err());
        }
    }

    // spec: SEC-006
    #[test]
    fn programs_and_desktop_files_are_never_opened() {
        let root = tmp("programs");
        for name in [
            "a.desktop",
            "run.sh",
            "setup.EXE",
            "x.bat",
            "x.cmd",
            "x.com",
            "app.AppImage",
            "t.jar",
            "s.py",
            "s.pl",
            "s.rb",
            "i.run",
            "d.bin",
            "m.msi",
            "p.ps1",
            "v.vbs",
            "j.js",
            "l.lnk",
            "Thing.app",
            "a.command",
            "x.deb",
            "x.rpm",
            "x.service",
        ] {
            fs::write(root.join(name), "x").unwrap();
            assert!(check_vault_file(&root.join(name), &root).is_err(), "{name} must be refused");
        }
        // a harmless looking name on a link to a program is refused as well
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("run.sh"), root.join("innocent.txt")).unwrap();
            assert!(check_vault_file(&root.join("innocent.txt"), &root).is_err());
        }
    }

    // spec: SEC-006
    #[cfg(unix)]
    #[test]
    fn executable_files_are_refused_but_documents_are_not() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp("exec");
        for (name, ok) in [("tool", false), ("noext.", false), ("data.xyz", false), ("report.pdf", true), ("pic.jpg", true)] {
            let p = root.join(name);
            fs::write(&p, "x").unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(check_vault_file(&p, &root).is_ok(), ok, "{name}");
        }
    }

    // spec: DOCX-002
    #[test]
    fn an_exported_word_file_is_a_docx() {
        let d = tmp("export-docx");
        fs::write(d.join("a.docx"), "x").unwrap();
        fs::write(d.join("a.pdf"), "x").unwrap();
        fs::write(d.join("b.sh"), "x").unwrap();
        assert!(check_exported_docx(&d.join("a.docx")).is_ok());
        assert!(check_exported_docx(&d.join("a.pdf")).is_err());
        assert!(check_exported_docx(&d.join("b.sh")).is_err());
        assert!(check_exported_docx(&d.join("missing.docx")).is_err());
    }

    // spec: SEC-006
    #[test]
    fn an_exported_pdf_is_a_pdf() {
        let d = tmp("export");
        fs::write(d.join("a.pdf"), "x").unwrap();
        fs::write(d.join("a.txt"), "x").unwrap();
        fs::write(d.join("b.sh"), "x").unwrap();
        assert!(check_exported_pdf(&d.join("a.pdf")).is_ok());
        assert!(check_exported_pdf(&d.join("a.txt")).is_err());
        assert!(check_exported_pdf(&d.join("b.sh")).is_err());
        assert!(check_exported_pdf(&d.join("missing.pdf")).is_err());
    }

    // spec: SEC-006, MEDIA-017
    #[test]
    fn a_file_outside_the_vault_is_opened_only_when_it_is_media() {
        let d = tmp("outside-media");
        for name in ["a.mp4", "A.PDF", "b.png", "c.flac", "notes.txt", "d.docx", "run.sh", "e.desktop", "f.exe"] {
            fs::write(d.join(name), "x").unwrap();
        }
        for ok in ["a.mp4", "A.PDF", "b.png", "c.flac"] {
            assert!(check_outside_media(&d.join(ok)).is_ok(), "{ok}");
        }
        for bad in ["notes.txt", "d.docx", "run.sh", "e.desktop", "f.exe", "missing.mp4"] {
            assert!(check_outside_media(&d.join(bad)).is_err(), "{bad}");
        }
        assert!(check_outside_media(&d).is_err(), "a folder");
        #[cfg(unix)]
        {
            // a media name that is a link to something else, and an executable one
            std::os::unix::fs::symlink(d.join("run.sh"), d.join("link.mp4")).unwrap();
            assert!(check_outside_media(&d.join("link.mp4")).is_err(), "the link is judged by what it points to");
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(d.join("a.mp4"), fs::Permissions::from_mode(0o755)).unwrap();
            assert!(check_outside_media(&d.join("a.mp4")).is_ok(), "a document type may carry the executable bit");
        }
        let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = opened.clone();
        let _guard = install_test_browser(Box::new(move |t| sink.lock().unwrap().push(t.to_string())));
        assert!(open_outside_media(&d.join("a.mp4")).is_ok());
        assert!(open_outside_media(&d.join("run.sh")).is_err());
        let opened = opened.lock().unwrap();
        assert_eq!(opened.len(), 1, "only the media file was handed over: {opened:?}");
        assert!(opened[0].ends_with("a.mp4"));
    }

    // spec: SEC-006, MAIL-054, SEC-013
    #[test]
    fn temp_copies_live_in_a_private_folder_and_are_checked() {
        let p = save_temp_copy("../../evil name.pdf", b"%PDF").unwrap();
        assert!(check_temp_file(&p).is_ok());
        assert_eq!(fs::read(&p).unwrap(), b"%PDF");
        assert!(p.file_name().unwrap().to_string_lossy().ends_with("evil name.pdf"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(temp_root().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        // same name again: a new folder, nothing overwritten
        let q = save_temp_copy("../../evil name.pdf", b"other").unwrap();
        assert_ne!(p, q);
        assert_eq!(fs::read(&p).unwrap(), b"%PDF");
        // programs are refused even in the temp folder, and files elsewhere are not "temp copies"
        let s = save_temp_copy("run.sh", b"#!/bin/sh").unwrap();
        assert!(check_temp_file(&s).is_err());
        let d = tmp("elsewhere");
        fs::write(d.join("a.pdf"), "x").unwrap();
        assert!(check_temp_file(&d.join("a.pdf")).is_err());
        for f in [&p, &q, &s] {
            let _ = fs::remove_dir_all(f.parent().unwrap());
        }
    }

    // spec: SEC-022
    #[test]
    fn the_verbatim_prefix_is_removed_before_a_path_goes_to_the_windows_shell() {
        let w = |t: &str| t.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(strip_verbatim(&w(r"\\?\C:\Users\me\a.pdf")), w(r"C:\Users\me\a.pdf"));
        assert_eq!(strip_verbatim(&w(r"\\?\UNC\host\share\a.pdf")), w(r"\\host\share\a.pdf"));
        // everything else stays as it is
        for same in [r"C:\Users\me\a.pdf", r"\\host\share\a.pdf", r"\\?\Volume{1234}\a.pdf", r"\\?\", r"\\?\C", "https://example.com/?a=1", ""] {
            assert_eq!(strip_verbatim(&w(same)), w(same), "{same}");
        }
    }

    // spec: SEC-022
    #[test]
    fn the_windows_shell_is_asked_for_the_open_verb_and_a_file_without_the_verbatim_prefix() {
        let w = |t: &str| t.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        for (given, file) in [(r"\\?\C:\Users\me\a b.pdf", r"C:\Users\me\a b.pdf"), (r"\\?\UNC\host\share\a.pdf", r"\\host\share\a.pdf"), (r"C:\a.pdf", r"C:\a.pdf"), ("https://example.com/a?b=c&d", "https://example.com/a?b=c&d")] {
            let raw: Vec<u16> = given.encode_utf16().collect();
            assert_eq!(shell_request(&raw), (w("open"), w(file)), "{given}");
        }
    }

    // spec: SEC-022
    #[test]
    fn program_types_of_every_system_are_refused_on_every_system() {
        let root = tmp("types");
        for name in ["a.exe", "a.BAT", "a.cmd", "a.ps1", "a.msi", "a.lnk", "a.hta", "a.app", "a.command", "a.desktop", "a.sh", "a.jar", "a.vbs", "a.scr", "a.pif", "a.chm"] {
            fs::write(root.join(name), "x").unwrap();
            assert!(check_vault_file(&root.join(name), &root).is_err(), "{name}");
        }
    }

    // spec: MAIL-054
    #[test]
    fn temp_names_are_made_safe() {
        assert_eq!(safe_name("a/b\\c.txt"), "a_b_c.txt");
        assert_eq!(safe_name(".hidden"), "hidden");
        assert_eq!(safe_name("..."), "file");
        assert_eq!(safe_name(""), "file");
        assert_eq!(safe_name("a\nb"), "a_b");
        assert!(safe_name(&"x".repeat(500)).len() <= 120);
    }

    // spec: SEC-034
    #[test]
    fn names_lose_invisible_characters_windows_only_characters_and_device_names() {
        assert_eq!(safe_name("report\u{202E}fdp.exe"), "reportfdp.exe", "a direction override is taken out");
        assert_eq!(safe_name("a.exe\u{200B}"), "a.exe");
        assert_eq!(safe_name("a.exe. "), "a.exe", "dots and blanks at the end are dropped by Windows, so here");
        assert_eq!(safe_name("a.png:evil.exe"), "a.png_evil.exe", "no stream of another file");
        assert_eq!(safe_name("CON"), "_CON");
        assert_eq!(safe_name("com1.txt"), "_com1.txt");
        assert_eq!(safe_name("console.txt"), "console.txt");
        assert_eq!(clean_name("x\u{FEFF}.\u{200B}exe"), "x.exe");
    }

    // spec: SEC-034
    #[test]
    fn an_attachment_is_allowed_asked_or_refused_by_its_type_and_its_first_bytes() {
        let pdf = b"%PDF-1.4 hello".as_slice();
        for name in ["a.pdf", "A.PNG", "b.docx", "c.mp3", "d.ics", "e.eml"] {
            assert_eq!(judge_attachment(name, pdf), Opening::Allowed, "{name}");
        }
        // not on the list: asks (a macro-capable Office type, a web page, an archive, no type at all)
        for name in ["a.doc", "a.xls", "a.html", "a.svg", "a.zip", "a.7z", "readme", "a.unknownthing"] {
            assert!(matches!(judge_attachment(name, pdf), Opening::Ask(_)), "{name}");
        }
        // programs and the types the old list missed
        for name in
            ["a.exe", "a.pyw", "a.theme", "a.themepack", "a.library-ms", "a.search-ms", "a.iso", "a.vhdx", "a.rdp", "a.appinstaller", "a.msix", "a.xll", "a.docm", "a.xlsm", "a.tool", "a.inetloc", "a.fileloc", "a.mobileconfig", "a.mht"]
        {
            assert!(matches!(judge_attachment(name, pdf), Opening::Refused(_)), "{name}");
        }
        // a name made to hide its type
        for name in ["a.exe\u{200B}", "a.\u{200B}exe", "a.exe.", "a.exe ", "rep\u{202E}fdp.exe", "a.pdf.exe"] {
            assert!(matches!(judge_attachment(name, pdf), Opening::Refused(_)), "{name:?}");
        }
        // what the file is wins over what it is called
        let program: [&[u8]; 7] = [b"MZ\x90\x00", b"\x7fELF\x02", &[0xCF, 0xFA, 0xED, 0xFE, 7], &[0xCA, 0xFE, 0xBA, 0xBE, 0], b"#!/bin/sh\n", b"[Desktop Entry]\nExec=x", b"[InternetShortcut]\nURL=x"];
        for head in program {
            for name in ["a.pdf", "a.png", "a", "a.txt"] {
                let text_only = name == "a.txt" && (head.starts_with(b"MZ") || head.starts_with(b"#!"));
                let verdict = judge_attachment(name, head);
                if text_only {
                    assert_eq!(verdict, Opening::Allowed, "{name} with text that only looks like a program");
                } else {
                    assert!(matches!(verdict, Opening::Refused(_)), "{name} {head:?}");
                }
            }
        }
    }

    // spec: SEC-034
    #[test]
    fn a_confirmed_attachment_opens_but_never_a_program_and_an_unconfirmed_one_never() {
        let fake = FakeXdgOpen::install();
        assert!(open_temp_copy("page.html", b"<html>").is_err(), "asks first: not opened by the plain call");
        assert!(open_temp_copy_asked("setup.exe", b"x").is_err(), "a program stays refused after a yes");
        assert!(open_temp_copy_asked("a.pdf", b"MZ\x90\x00").is_err(), "so does a program in a document's clothes");
        assert!(fake.recorded().is_empty(), "{:?}", fake.recorded());
        open_temp_copy_asked("page.html", b"<html>").unwrap();
        let calls = fake.calls(1);
        let _ = fs::remove_dir_all(PathBuf::from(&calls[0][0]).parent().unwrap());
    }

    // spec: SEC-034
    #[test]
    fn files_of_the_vault_are_refused_by_their_first_bytes_too() {
        let root = tmp("sniff");
        let note = root.join("pic.png");
        fs::write(&note, b"MZ\x90\x00").unwrap();
        assert!(check_vault_file(&note, &root).is_err());
        fs::write(&note, b"\x89PNG\r\n").unwrap();
        assert!(check_vault_file(&note, &root).is_ok());
        let named = root.join("run.tool");
        fs::write(&named, b"x").unwrap();
        assert!(check_vault_file(&named, &root).is_err());
    }

    // spec: SEC-090
    #[test]
    fn sec_090_a_vault_file_opens_at_once_only_when_its_type_is_on_the_list_a_program_never_and_any_other_type_asks() {
        let root = tmp("sec090");
        let judge = |name: &str| {
            fs::write(root.join(name), b"x").unwrap();
            vault_file_question_for(&root.join(name), &root)
        };
        // documents, pictures, sound and video: no question, in any case
        for name in ["a.pdf", "A.PDF", "pic.png", "scan.tiff", "photo.heic", "song.mp3", "voice.aac", "clip.mp4", "clip.ogv", "clip.mkv", "doc.docx", "sheet.xlsx", "slides.pptx", "book.epub", "note.txt"] {
            assert_eq!(judge(name), Ok(None), "{name}");
        }
        // every audio, video and picture type the media player knows is on the list
        for ext in crate::media::media_extensions().chain(crate::media::IMAGE_EXTS.iter().copied()) {
            assert!(ATTACHMENT_EXTENSIONS.contains(&ext), "{ext}");
        }
        // any other type asks, and the question names the file and its type: legacy Office files, pages, archives, no type at all
        for (name, kind) in [
            ("old.doc", "a “.doc” file"),
            ("old.xls", "a “.xls” file"),
            ("old.ppt", "a “.ppt” file"),
            ("tmpl.dot", "a “.dot” file"),
            ("page.html", "a “.html” file"),
            ("x.svg", "a “.svg” file"),
            ("data.zip", "a “.zip” file"),
            ("odd.xyz", "a “.xyz” file"),
            ("noext", "a file without a type"),
        ] {
            let q = judge(name).unwrap().unwrap_or_else(|| panic!("{name} must ask"));
            assert!(q.contains(name) && q.contains(kind), "{q}");
        }
        // a program type is refused outright, with no question: the types added by this rule too
        for name in [
            "setup.pyz",
            "x.pyzw",
            "show.ppsm",
            "show.pps",
            "x.ppa",
            "book.xlsb",
            "x.xla",
            "x.xlm",
            "x.xlw",
            "db.mdb",
            "db.accdb",
            "db.accde",
            "db.mde",
            "x.adp",
            "x.ade",
            "n.one",
            "n.onepkg",
            "x.vsto",
            "x.msu",
            "x.website",
            "x.ica",
            "x.sct",
            "x.psd1",
            "x.vsdm",
            "x.pub",
            "d.sparseimage",
            "d.cdr",
            "x.afploc",
            "x.shortcut",
            "x.mpkg",
            "x.flatpakrepo",
            "x.ymp",
            "x.plasmoid",
            "x.kwinscript",
        ] {
            assert!(judge(name).is_err(), "{name} must be refused");
        }
        // a name that hides its type does not get round the question
        assert!(judge("report.pdf.html").unwrap().is_some());
        // the plain open refuses what asks; after a yes it opens (programs stay refused)
        assert!(open_vault_file(&root.join("odd.xyz"), &root).is_err());
        let fake = FakeXdgOpen::install();
        open_vault_file_asked(&root.join("odd.xyz"), &root).unwrap();
        assert_eq!(fake.calls(1).len(), 1);
        assert!(open_vault_file_asked(&root.join("setup.pyz"), &root).is_err(), "a program stays refused after a yes");
        assert_eq!(fake.recorded().len(), 1, "{:?}", fake.recorded());
    }

    // spec: SEC-091
    #[test]
    fn sec_091_a_file_from_a_server_whose_type_is_not_on_the_list_is_saved_with_a_harmless_suffix() {
        for (given, saved) in [
            ("setup.pyz", "setup.pyz.download"),
            ("run.EXE", "run.EXE.download"),
            ("invoice.doc", "invoice.doc.download"),
            ("noext", "noext.download"),
            ("page.html", "page.html.download"),
            ("setup.pyz.", "setup.pyz.download"),
            ("set\u{200B}up.pyz ", "setup.pyz.download"),
            ("report.pdf", "report.pdf"),
            ("Photo.JPG", "Photo.JPG"),
            ("clip.mp4", "clip.mp4"),
            ("report.pdf.", "report.pdf"),
            ("report.pdf.bin", "report.pdf.bin"),
            ("setup.pyz.download", "setup.pyz.download"),
        ] {
            assert_eq!(remote_file_name(given), saved, "{given:?}");
        }
    }

    // spec: SEC-091
    #[test]
    fn sec_091_the_download_mark_carries_the_address_and_never_a_line_break() {
        assert_eq!(zone_identifier(None), "[ZoneTransfer]\r\nZoneId=3\r\n");
        assert_eq!(zone_identifier(Some("https://a.example/f")), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://a.example/f\r\n");
        assert_eq!(zone_identifier(Some("https://a.example/\n[Other]")), zone_identifier(None));
        assert_eq!(zone_identifier(Some("  ")), zone_identifier(None));
    }

    // spec: SEC-035
    #[test]
    fn the_marks_for_a_file_from_outside_are_what_windows_and_macos_read() {
        assert_eq!(zone_identifier(None), "[ZoneTransfer]\r\nZoneId=3\r\n");
        // spec: SEC-091 (the address the file came from is named; one with a line break is left out)
        assert_eq!(zone_identifier(Some("https://matrix.example/_matrix/media/x")), "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://matrix.example/_matrix/media/x\r\n");
        assert_eq!(zone_identifier(Some("https://a.example/\r\n[Other]")), zone_identifier(None));
        let q = quarantine_value(0x6745_1234);
        let parts: Vec<&str> = q.split(';').collect();
        assert_eq!(parts.len(), 4, "{q}");
        assert_eq!((parts[0], parts[1], parts[2]), ("0083", "67451234", "Shale"));
        // on Windows the stream is there; elsewhere the call is harmless
        let dir = tmp("motw");
        let f = dir.join("a.pdf");
        fs::write(&f, b"x").unwrap();
        let marked = mark_downloaded(&f, Some("https://files.example/a.pdf"));
        #[cfg(windows)]
        {
            marked.unwrap();
            let mut stream = f.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            assert_eq!(fs::read_to_string(stream).unwrap(), zone_identifier(Some("https://files.example/a.pdf")));
        }
        #[cfg(not(windows))]
        let _ = marked;
        assert_eq!(fs::read(&f).unwrap(), b"x", "the file itself is untouched");
    }

    // spec: SEC-092
    #[test]
    fn sec_092_a_mail_address_keeps_only_the_recipient_and_the_keys_to_cc_bcc_subject_and_body() {
        for (given, kept) in [
            ("mailto:a@b.c?attach=/home/x/secret", "mailto:a@b.c"),
            ("mailto:a@b.c?%61ttach=/home/x/secret", "mailto:a@b.c"),
            ("mailto:a@b.c?%41TTACH=/home/x/secret", "mailto:a@b.c"),
            ("MAILTO:a@b.c?subject=x&Attachment=/etc/hosts", "mailto:a@b.c?subject=x"),
            ("mailto:a@b.c?ATTACH=/x&Subject=hi&attachment=/y&BODY=text&cc=d@e.f&bcc=g@h.i&x-other=1", "mailto:a@b.c?Subject=hi&BODY=text&cc=d@e.f&bcc=g@h.i"),
            ("mailto:a@b.c?%73ubject=hi&at%74ach=/x", "mailto:a@b.c?%73ubject=hi"),
            ("mailto:a@b.c?subject=hi&body=text", "mailto:a@b.c?subject=hi&body=text"),
            ("mailto:a@b.c", "mailto:a@b.c"),
            ("mailto:?to=a@b.c&attach=/x", "mailto:?to=a@b.c"),
        ] {
            assert_eq!(check_url(given).as_deref(), Ok(kept), "{given}");
        }
    }

    // spec: SEC-036
    #[test]
    fn an_address_has_no_blanks_and_no_user_name() {
        for bad in
            ["https://exa mple.com", "https://example.com/a b", "https://shop.example.com@evil.example/", "http://user:pw@example.com/", "www.a.com@evil.example", "https://example.com\u{200B}.evil.example", "https://example.com\u{202E}/x"]
        {
            assert!(check_url(bad).is_err(), "{bad:?}");
        }
        for ok in ["https://example.com/a@b", "https://example.com/?u=a@b", "https://example.com#x@y", "mailto:a@b.c?subject=hi&body=text", "mailto:a@b.c"] {
            assert!(check_url(ok).is_ok(), "{ok}");
        }
    }

    // spec: SEC-036
    #[test]
    fn a_path_on_another_computer_is_refused_before_the_disk_is_asked() {
        for p in [r"\\nas\share\a.mp4", r"\\?\UNC\nas\share\a.mp4", r"\\?\C:\a.mp4", r"\\.\PhysicalDrive0", "/net/nas/a.mp4", "/Network/Servers/nas/a.mp4"] {
            let e = check_outside_media(Path::new(p)).unwrap_err();
            assert!(e.contains("another computer"), "{p}: {e}");
        }
    }

    // spec: SEC-006, SEC-005, SEC-022
    #[test]
    fn no_other_code_starts_an_opener() {
        let mut bad = Vec::new();
        let mut stack = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for e in fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if !name.ends_with(".rs") || name == "opener.rs" {
                    continue;
                }
                let text = fs::read_to_string(&p).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap_or("");
                for (i, line) in code.lines().enumerate() {
                    let l = line.trim_start();
                    if !l.starts_with("//") && (l.contains("\"xdg-open\"") || l.contains("Command::new(\"open\")") || l.contains("command(\"open\")") || l.contains("\"/C\"") || l.contains("ShellExecute")) {
                        bad.push(format!("{name}:{}: {l}", i + 1));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "open things through opener instead:\n{}", bad.join("\n"));
    }

    fn args(c: &RevealCommand) -> Vec<String> {
        c.args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    // spec: VAULT-050, SEC-005, SEC-022
    #[test]
    fn the_command_lines_that_show_an_item_in_the_file_manager_are_right_for_every_system() {
        let file = Path::new("/v/My notes/a,b.md");
        let dir = Path::new("/v/My notes");
        // a folder is opened
        for (system, program) in [(System::Linux, "xdg-open"), (System::MacOs, "open"), (System::Windows, "explorer.exe")] {
            let c = reveal_commands(system, dir, true);
            assert_eq!(c.len(), 1);
            assert_eq!((c[0].program, args(&c[0]), c[0].fallback_on_failure), (program, vec![dir.to_string_lossy().into_owned()], false));
        }
        // macOS: open -R <file>
        let c = reveal_commands(System::MacOs, file, false);
        assert_eq!((c.len(), c[0].program, args(&c[0])), (1, "open", vec!["-R".to_string(), file.to_string_lossy().into_owned()]));
        // Windows: explorer.exe with the one argument /select,<file>
        let c = reveal_commands(System::Windows, file, false);
        assert_eq!((c.len(), c[0].program, args(&c[0]), c[0].fallback_on_failure, c[0].raw), (1, "explorer.exe", vec![format!("/select,\"{}\"", file.display())], false, true));
        let spaced = reveal_commands(System::Windows, Path::new(r"C:\a b\x.md"), false);
        assert_eq!(args(&spaced[0]), [r#"/select,"C:\a b\x.md""#]);
        // Linux: the D-Bus call with the file's address (one element for the array: the comma is escaped), then xdg-open of the folder
        let c = reveal_commands(System::Linux, file, false);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].program, "dbus-send");
        assert!(c[0].fallback_on_failure);
        let a = args(&c[0]);
        assert!(a.contains(&"--dest=org.freedesktop.FileManager1".to_string()) && a.contains(&"org.freedesktop.FileManager1.ShowItems".to_string()), "{a:?}");
        assert!(a.contains(&"array:string:file:///v/My%20notes/a%2Cb.md".to_string()) && a.last().map(String::as_str) == Some("string:"), "{a:?}");
        assert_eq!((c[1].program, args(&c[1]), c[1].fallback_on_failure), ("xdg-open", vec![dir.to_string_lossy().into_owned()], false));
        // this build's own list is the one of its system
        assert_eq!(
            reveal_commands(System::this(), dir, true)[0].program,
            if cfg!(windows) {
                "explorer.exe"
            } else if cfg!(target_os = "macos") {
                "open"
            } else {
                "xdg-open"
            }
        );
    }

    // spec: VAULT-050, SEC-005
    #[test]
    fn the_first_command_that_works_ends_the_plan_and_a_failing_fallback_is_an_error() {
        let plan = reveal_commands(System::Linux, Path::new("/v/a.md"), false);
        let calls = std::cell::RefCell::new(Vec::new());
        let run = |answers: [Started; 2]| {
            calls.borrow_mut().clear();
            run_commands(&plan, &|c| {
                calls.borrow_mut().push(c.program);
                answers[calls.borrow().len() - 1].clone()
            })
        };
        assert_eq!(run([Ok(Some(true)), Ok(None)]), Ok(()));
        assert_eq!(*calls.borrow(), ["dbus-send"]);
        assert_eq!(run([Ok(Some(false)), Ok(None)]), Ok(()));
        assert_eq!(*calls.borrow(), ["dbus-send", "xdg-open"]);
        assert_eq!(run([Err("no dbus-send".into()), Err("no xdg-open".into())]), Err("no xdg-open".to_string()));
        let e = run([Ok(Some(false)), Err("Could not show it in the file browser: xdg-open: not found".into())]).unwrap_err();
        assert!(e.contains("xdg-open"), "{e}");
    }

    // spec: VAULT-050, SEC-006, SEC-022
    #[test]
    fn only_items_inside_the_vault_are_shown_in_the_file_manager() {
        let root = tmp("reveal");
        let outside = tmp("reveal-outside");
        std::fs::create_dir_all(root.join("Box")).unwrap();
        std::fs::write(root.join("Box").join("a.md"), "x").unwrap();
        std::fs::write(outside.join("b.md"), "x").unwrap();
        let real = std::fs::canonicalize(&root).unwrap();
        let (p, dir) = check_reveal(&root.join("Box").join("a.md"), &root).unwrap();
        assert_eq!((p, dir), (crate::fsutil::plain_path(real.join("Box").join("a.md")), false));
        assert!(check_reveal(&root.join("Box"), &root).unwrap().1);
        assert!(check_reveal(&root, &root).unwrap().1, "the vault folder itself");
        for bad in [outside.join("b.md"), outside.to_path_buf(), root.join(".."), root.join("..").join(outside.file_name().unwrap()), root.join("gone.md")] {
            assert!(check_reveal(&bad, &root).unwrap_err().starts_with("Not shown"), "{} must be refused", bad.display());
        }
        let shown = RevealRecorder::install();
        assert!(reveal_plan(&outside.join("b.md"), &root).is_err());
        assert!(shown.shown().is_empty());
        reveal_plan(&root.join("Box").join("a.md"), &root).unwrap();
        assert_eq!(shown.shown().len(), 1);
    }
}

// spec: SEC-006, SEC-022
/// SEC-006 end to end: the real opener starts a (fake, recording) `xdg-open` (on Windows: asks a
/// recording fake shell), so the checks, the argument list and the start of the child are all
/// exercised, not only `check_url` and friends. SEC-022: runs on every system.
#[cfg(test)]
mod real_opener_tests {
    use super::*;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    /// What the opener hands over for a real path: on Windows the shell gets it without the
    /// verbatim prefix that `canonicalize` adds, elsewhere as it is.
    fn handed(path: &Path) -> PathBuf {
        let wide: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
        PathBuf::from(String::from_utf16_lossy(&strip_verbatim(&wide)))
    }

    /// A fresh folder of this test (counter, not only the process id).
    fn folder(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("opener-real-{tag}"))
    }

    // spec: SEC-022
    #[test]
    fn a_test_build_without_a_fake_starts_no_opener_and_answers_ok() {
        assert!(!fake_opener_installed());
        let _no_browser = no_test_browser();
        // the copy lives in a folder of its own, so the name only has to be this test's
        let name = "shale-no-opener.pdf".to_string();
        // with no fake the real `xdg-open` would start, open a viewer and fail once the copy is gone
        assert_eq!(open_temp_copy(&name, b"%PDF-1.4 x"), Ok(()));
        let noted = unfaked_opens().lock().unwrap().clone();
        let path = noted.iter().find(|p| p.ends_with(&name)).unwrap_or_else(|| panic!("the call is only noted: {noted:?}"));
        let _ = fs::remove_dir_all(Path::new(path).parent().unwrap());
        // the fake of the thread still gets the real start-up
        let fake = FakeXdgOpen::install();
        open_url("https://example.com/x").unwrap();
        assert_eq!(fake.calls(1), [vec!["https://example.com/x".to_string()]]);
    }

    // spec: SEC-006
    #[test]
    fn the_fake_xdg_open_gets_exactly_the_allowed_web_and_mail_addresses_as_one_argument() {
        let fake = FakeXdgOpen::install();
        let mut want = vec![];
        for (given, passed) in [
            ("https://example.com/a?b=c&d=e#f", "https://example.com/a?b=c&d=e#f"),
            ("http://example.com", "http://example.com"),
            ("HTTPS://Example.com/X", "HTTPS://Example.com/X"),
            ("mailto:ada@example.com?subject=Hi%20there", "mailto:ada@example.com?subject=Hi%20there"),
            ("  https://example.com/trimmed  ", "https://example.com/trimmed"),
            ("www.example.com", "https://www.example.com"),
            ("https://example.com/a%20b;rm%20-rf%20$HOME%20`x`", "https://example.com/a%20b;rm%20-rf%20$HOME%20`x`"),
        ] {
            open_url(given).unwrap_or_else(|e| panic!("{given}: {e}"));
            want.push(vec![passed.to_string()]);
            assert_eq!(fake.calls(want.len()), want, "{given}");
        }
    }

    // spec: SEC-006
    #[test]
    fn the_fake_xdg_open_never_gets_other_schemes_or_addresses_with_control_characters() {
        let fake = FakeXdgOpen::install();
        for bad in [
            "file:///etc/passwd",
            "FILE:///etc/passwd",
            "javascript:alert(1)",
            // a scheme a calendar server may put into an event link
            "ftp://files.example.com/a.sh",
            "data:text/html,hi",
            "smb://host/share",
            "-n",
            "--help",
            "/etc/passwd",
            "https://example.com\nfile:///etc/passwd",
            "https://exa\0mple.com",
            "",
        ] {
            assert!(open_url(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(fake.recorded().is_empty(), "nothing was started: {:?}", fake.recorded());
        // the sign-in address has its own rule and the same chokepoint
        assert!(open_signin_url("http://example.com/auth", true).is_err());
        assert!(open_signin_url("file:///etc/passwd", true).is_err());
        assert!(fake.recorded().is_empty());
        // the opener still works afterwards, and what it got is only this one
        open_url("https://example.com/sentinel").unwrap();
        assert_eq!(fake.calls(1), vec![vec!["https://example.com/sentinel".to_string()]]);
    }

    // spec: SEC-006
    #[test]
    fn the_fake_xdg_open_gets_a_vault_file_by_its_real_path_and_never_a_file_outside_a_program_or_a_desktop_file() {
        let fake = FakeXdgOpen::install();
        let root = folder("vault");
        let outside = folder("outside");
        fs::write(root.join("my doc.pdf"), "x").unwrap();
        fs::write(outside.join("secret.txt"), "x").unwrap();
        fs::write(root.join("run.sh"), "#!/bin/sh").unwrap();
        fs::write(root.join("evil.desktop"), "[Desktop Entry]\nExec=sh").unwrap();
        fs::write(root.join("scan.pdf"), "x").unwrap();
        let refused = vec![
            ("a file outside the vault", outside.join("secret.txt")),
            ("a path that climbs out of the vault", root.join("..").join(outside.file_name().unwrap()).join("secret.txt")),
            ("a script", root.join("run.sh")),
            ("a .desktop file", root.join("evil.desktop")),
            ("a folder", root.to_path_buf()),
            ("a missing file", root.join("missing.pdf")),
        ];
        // Unix only: the executable bit and links. The vault is then reached through a link: the argument is the real path
        #[cfg(unix)]
        let (via, _via_dir, unix_only) = {
            fs::write(root.join("tool"), "x").unwrap();
            fs::set_permissions(root.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
            fs::set_permissions(root.join("scan.pdf"), fs::Permissions::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("link.txt")).unwrap();
            let via_dir = folder("via-link");
            let via = via_dir.join("v");
            std::os::unix::fs::symlink(&root, &via).unwrap();
            (via, via_dir, vec![("a link out of the vault", root.join("link.txt")), ("an executable file", root.join("tool"))])
        };
        #[cfg(not(unix))]
        let (via, _via_dir, unix_only): (PathBuf, (), Vec<(&str, PathBuf)>) = (root.to_path_buf(), (), vec![]);

        open_vault_file(&via.join("my doc.pdf"), &via).unwrap();
        let real = handed(&fs::canonicalize(root.join("my doc.pdf")).unwrap());
        assert_eq!(fake.calls(1), vec![vec![real.to_string_lossy().into_owned()]], "one argument, with the space in it");
        // a document that a mounted disk marks executable is still a document
        open_vault_file(&root.join("scan.pdf"), &root).unwrap();
        assert_eq!(fake.calls(2).len(), 2);

        for (what, path) in refused.into_iter().chain(unix_only) {
            assert!(open_vault_file(&path, &root).is_err(), "{what} must be refused");
        }
        assert_eq!(fake.recorded().len(), 2, "the refused files never reached xdg-open: {:?}", fake.recorded());
    }

    // spec: SEC-006, MAIL-054
    #[test]
    fn a_mail_attachment_is_opened_as_a_private_temp_copy_and_programs_are_refused() {
        let fake = FakeXdgOpen::install();
        open_temp_copy("../../report 1.pdf", b"%PDF-1.4 hello").unwrap();
        let calls = fake.calls(1);
        let path = PathBuf::from(&calls[0][0]);
        assert_eq!(calls[0].len(), 1);
        assert_eq!(fs::read(&path).unwrap(), b"%PDF-1.4 hello", "the copy has the attachment's bytes");
        assert_eq!(path.file_name().unwrap(), "_.._report 1.pdf", "folders in the name are made harmless");
        assert!(path.starts_with(handed(&fs::canonicalize(temp_root().unwrap()).unwrap())), "{path:?} is in Shale's temp folder");
        #[cfg(unix)]
        assert_eq!(fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        // the same name again: a copy of its own
        open_temp_copy("report 1.pdf", b"other").unwrap();
        let calls = fake.calls(2);
        assert_ne!(calls[0][0], calls[1][0]);
        assert_eq!(fs::read(&calls[0][0]).unwrap(), b"%PDF-1.4 hello", "the first copy is untouched");
        // programs and .desktop files are refused, whatever the mail says they are
        for name in ["setup.EXE", "run.sh", "evil.desktop", "x.AppImage", "s.py", "l.lnk"] {
            assert!(open_temp_copy(name, b"x").is_err(), "{name} must be refused");
        }
        assert_eq!(fake.recorded().len(), 2, "{:?}", fake.recorded());
        // ... and their copies are not left in the temp folder
        // (the temp folder is shared by every process of the user, so the name is this run's own
        // (the time): another test process's refused copy, caught between written and removed, must not count)
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let own = format!("only-in-this-test-{nanos:x}.desktop");
        assert!(open_temp_copy(&own, b"x").is_err());
        let left = fs::read_dir(temp_root().unwrap()).unwrap().flatten().filter(|e| e.path().join(&own).exists()).count();
        assert_eq!(left, 0, "a refused copy was removed");
        for c in &calls {
            let _ = fs::remove_dir_all(PathBuf::from(&c[0]).parent().unwrap());
        }
    }

    // spec: SEC-006
    #[test]
    fn the_exported_pdf_and_a_recovery_folder_go_to_the_fake_xdg_open_only_when_they_qualify() {
        let fake = FakeXdgOpen::install();
        let d = folder("export");
        let recovery = folder("recovery");
        let rescued = recovery.join("2024-05-01 rescue");
        fs::create_dir_all(&rescued).unwrap();
        fs::write(d.join("a.pdf"), "x").unwrap();
        fs::write(d.join("a.txt"), "x").unwrap();
        open_exported_pdf(&d.join("a.pdf")).unwrap();
        assert_eq!(fake.calls(1), vec![vec![handed(&fs::canonicalize(d.join("a.pdf")).unwrap()).to_string_lossy().into_owned()]]);
        assert!(open_exported_pdf(&d.join("a.txt")).is_err());
        open_recovery_folder(&rescued, &recovery).unwrap();
        assert!(open_recovery_folder(&d, &recovery).is_err(), "a folder outside the recovery folder");
        assert!(open_recovery_folder(&recovery.join("missing"), &recovery).is_err());
        let calls = fake.calls(2);
        assert_eq!(calls[1], vec![rescued.to_string_lossy().into_owned()]);
    }

    // spec: SEC-006
    #[test]
    fn a_fake_xdg_open_belongs_to_its_test_thread() {
        let fake = FakeXdgOpen::install();
        // another thread has none: its opener is the installed pretend browser or the real one, never this fake
        let other = std::thread::spawn(fake_opener_installed).join().unwrap();
        assert!(!other);
        open_url("https://example.com/mine").unwrap();
        assert_eq!(fake.calls(1).len(), 1);
        drop(fake);
        assert!(!fake_opener_installed(), "dropping it removes it");
    }
}
