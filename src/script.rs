//! The `--keys` script of `--screenshot` runs (BUILD-007): steps joined by `|` that type, press
//! keys and use the mouse in the real window, so a documentation picture can be reproduced.
//!
//! Steps (a *target* is `x,y` in window points, or `@label`: the text of a label drawn in the
//! window, the exact text preferred over a part of it; `@label#2` is the second of several, in
//! the order `dump` lists them). Icon buttons draw no text: their tooltip is their label (`@Outline of
//! the note`, a part is enough), and the tabs are `@Tab 1`, `@Tab 2`, ...):
//!
//! | step | what it does |
//! |---|---|
//! | `text:abc` | types the text |
//! | `key:ctrl+shift+F` | presses a key with any modifiers (`shift`, `alt`, `ctrl`, `cmd`; `ctrl` is the Ctrl key of the platform, BUILD-007) |
//! | `move:T` `hover:T` | moves the pointer (and leaves it there) |
//! | `down:T` `up:T` | presses / releases the left button at the target |
//! | `click:T` `dblclick:T` `rclick:T` | clicks with the left / the right button |
//! | `drag:T1>T2` | presses at T1, moves in steps, releases at T2 |
//! | `scroll:N` | the mouse wheel at the pointer, N points down |
//! | `wait:N` | does nothing for N steps |
//! | `waitfor:@label` | waits until the label is drawn (the next step only then runs); fails the run after the timeout (DEV-080) |
//! | `expect:@label` | the check: passes when the label is drawn (it waits up to the timeout for it), else fails the run (DEV-080) |
//! | `absent:@label` | the check: passes when the label is not drawn (it waits up to the timeout for it to go), else fails the run (DEV-080) |
//! | `expect-file:path~text` | the check: the file (vault-relative, `/`) exists and holds the text; `expect-file:path` alone: it exists (DEV-081) |
//! | `absent-file:path` | the check: the file does not exist (DEV-081) |
//! | `expect-config:text` `absent-config:text` | the check: the settings file of the profile holds the text / does not (`\n` is a line break; DEV-102) |
//! | `write-config:text` | what another program does: replaces the settings file with the text (`\n` is a line break; DEV-102) |
//! | `spawn-mcp:{json}` | starts `shale mcp` of this program in this profile and sends it the JSON-RPC request (DEV-104) |
//! | `server:name` | asks the test runner to run its prepared command `name` (a change in a test server) and waits for its answer (the next steps only then run; fails the run when the command failed or the timeout passes; DEV-105) |
//! | `absent-file:path~text` | the check: the file exists and does not hold the text (a missing file fails: a mistyped path must not pass) (DEV-081) |
//! | `expect-pdf:path~text` `absent-pdf:path~text` | the check: the text of the pages of the PDF (its deflated page streams read back, `script_pdf.rs`) holds the text / does not (DEV-116) |
//! | `timeout:N` | the timeout of the waits and checks that follow, in seconds (default 20; 0: look once) |
//! | `drop:/path` | a file dropped through the window system |
//! | `drop:T:/a;;/b` | files dropped at the target by another program (Linux), so the folder, note or editor under it decides where they go |
//! | `dropdata:mime:data` | data dropped by another program at the pointer (Linux) |
//! | `dump` | prints every label drawn, with its place, to stderr (to find the `@label` of a widget) |
//! | `focus-end` | puts the editor's cursor at the end of the note |
//! | `type:abc` | types the text one character at a time (`pace:type`), for recordings (DEV-141) |
//! | `pace:step=N` `pace:type=N` `pace:glide=N` | the frames between steps (6), between typed characters (3) and of a pointer glide (8) (DEV-140) |
//! | `say:caption` | shows a caption in a strip below the window until the next `say:` (an empty one removes it) (DEV-142) |
//! | `pointer:on` `pointer:off` | draws the pointer; while on, pointer steps glide to their target first (DEV-143) |
//!
//! Steps are joined by `|`. Inside a step `\|` stands for a literal `|` (so `text:[[a\|b]]` types an alias link
//! and `expect-file:T.md~| a \| b |` checks a table row) and `\\` for one backslash (so a step can end in one:
//! `text:C:\\` then `|key:Enter`); a backslash before any other character stays as it is (DEV-081).
//!
//! A script is a test (DEV-080 to DEV-083): the first check (`expect`, `absent`, `expect-file`,
//! `absent-file`) or wait (`waitfor`) that does not hold within the timeout ends the run, no step
//! after it runs, a picture `<out stem>-failed.png` is saved beside the output, the drawn labels,
//! the step and what was expected and seen go to stderr, and the exit code is 4. `--result <file>`
//! writes `{"version":1,"ok":bool,"failure":null|"message","total":N,"steps":[{"index":1,"step":"click:@Sync","ok":true,"ms":12}]}`
//! (`index` from 1; only the steps that ran are listed, so on a failure the last one has `ok`
//! false; `total` is the number of steps of the script), also after a failure.
//!
//! `--events <file.jsonl>` writes the event log of the run (DEV-132 to DEV-137): the input the window got, each step as it was
//! taken (a step that types is only its length), the outcome of each check, and what the window showed. Typed text and note
//! paths are in it only with `--events-content`.

pub mod pace;

use eframe::egui;
use std::path::PathBuf;

/// Where a pointer step acts.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// window points
    At(f32, f32),
    /// the text of a label drawn in the window, and which of several (from 1)
    Label(String, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Text(String),
    Key(String),
    Move(Target),
    Down(Target),
    Up(Target),
    Click(Target, Button),
    DoubleClick(Target),
    Drag(Target, Target),
    Scroll(f32),
    Wait(u32),
    WaitFor(String, usize),
    /// files dropped: through the window system (no place), or at a place the way another
    /// program drops them
    Drop(Option<Target>, Vec<PathBuf>),
    DropData(String),
    Dump,
    FocusEnd,
    /// the check: the label is drawn (DEV-080)
    Expect(String, usize),
    /// the check: the label is not drawn (DEV-080)
    Absent(String, usize),
    /// the check: the vault file exists and holds the text (DEV-081)
    ExpectFile(String, Option<String>),
    /// the check: the vault file does not exist, or with a text: it exists and does not hold it (DEV-081)
    AbsentFile(String, Option<String>),
    /// the check: the text of the pages of the vault's PDF holds the text (DEV-116)
    ExpectPdf(String, String),
    /// the check: the vault's PDF exists and the text of its pages does not hold the text (DEV-116)
    AbsentPdf(String, String),
    /// the timeout of the waits and checks that follow, in seconds (DEV-080)
    Timeout(u32),
    /// the check: the settings file holds the text (DEV-102)
    ExpectConfig(String),
    /// the check: the settings file does not hold the text (DEV-102)
    AbsentConfig(String),
    /// another program replaces the settings file (DEV-102)
    WriteConfig(String),
    /// a second process, `shale mcp`, is started with the request (DEV-104)
    SpawnMcp(String),
    /// the test runner is asked to run its prepared command of this name (DEV-105)
    Server(String),
    /// what `Server` leaves at the front of the script until the runner has answered: the file of the answer, and the name (DEV-105); no step text makes it
    ServerWait(PathBuf, String),
    /// the pace of the script: frames between steps, between typed characters, of a pointer glide (DEV-140)
    Pace(pace::Pace, u32),
    /// types the text one character at a time (DEV-141)
    Type(String),
    /// the caption in the strip below the window; empty: none (DEV-142)
    Say(String),
    /// draws the pointer, and glides it to its targets (DEV-143)
    Pointer(bool),
}

/// How long a wait or check waits when no `timeout:N` step says otherwise.
pub const DEFAULT_TIMEOUT_SECS: u32 = 20;

/// The exit code of a run that a check or wait failed (DEV-082); 3 is a pointer step whose label is
/// not drawn, 2 a script that does not parse.
pub const FAILED_EXIT_CODE: i32 = 4;

/// A vault-relative path as a script writes it: `/` between the parts, nothing absolute, no `..`.
fn vault_rel(raw: &str) -> Result<String, String> {
    let ok = !raw.is_empty() && !raw.contains('\\') && raw.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains(':'));
    if ok {
        Ok(raw.to_string())
    } else {
        Err(format!("`{raw}` is not a path inside the vault (parts joined by /, no .., nothing absolute)"))
    }
}

fn label_target(raw: &str, arg: &str) -> Result<(String, usize), String> {
    match target(arg)? {
        Target::Label(l, n) => Ok((l, n)),
        Target::At(..) => Err(format!("`{raw}`: this step needs `@label`")),
    }
}

fn target(s: &str) -> Result<Target, String> {
    let s = s.trim();
    if let Some(label) = s.strip_prefix('@') {
        if label.is_empty() {
            return Err("an empty label after @".into());
        }
        if let Some((l, n)) = label.rsplit_once('#') {
            if let Ok(n) = n.parse::<usize>() {
                return if n == 0 || l.is_empty() { Err(format!("`{s}`: the number after # counts from 1")) } else { Ok(Target::Label(l.to_string(), n)) };
            }
        }
        return Ok(Target::Label(label.to_string(), 1));
    }
    let v: Vec<f32> = s.split(',').map(|n| n.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("`{s}` is neither x,y nor @label"))?;
    match v[..] {
        [x, y] => Ok(Target::At(x, y)),
        _ => Err(format!("`{s}` is neither x,y nor @label")),
    }
}

fn step(raw: &str) -> Result<Step, String> {
    match raw {
        "focus-end" => return Ok(Step::FocusEnd),
        "dump" => return Ok(Step::Dump),
        _ => {}
    }
    let (name, arg) = raw.split_once(':').ok_or_else(|| format!("`{raw}` is not a step"))?;
    Ok(match name {
        "text" => Step::Text(arg.to_string()),
        "type" => Step::Type(arg.to_string()),
        "say" => Step::Say(arg.to_string()),
        "pace" => pace::parse_pace(raw, arg)?,
        "pointer" => pace::parse_pointer(raw, arg)?,
        "key" => {
            let k = split_key(arg, cfg!(target_os = "macos")).1;
            if eframe::egui::Key::from_name(k).is_none() {
                return Err(format!("`{k}` is not a key name"));
            }
            Step::Key(arg.to_string())
        }
        "move" | "hover" => Step::Move(target(arg)?),
        "down" => Step::Down(target(arg)?),
        "up" => Step::Up(target(arg)?),
        "click" => Step::Click(target(arg)?, Button::Left),
        "rclick" => Step::Click(target(arg)?, Button::Right),
        "dblclick" => Step::DoubleClick(target(arg)?),
        "drag" => {
            let (a, b) = arg.split_once('>').ok_or_else(|| format!("`{raw}`: drag needs `from>to`"))?;
            Step::Drag(target(a)?, target(b)?)
        }
        "scroll" => Step::Scroll(arg.trim().parse().map_err(|_| format!("`{arg}` is not a number of points"))?),
        "wait" => Step::Wait(arg.trim().parse().map_err(|_| format!("`{arg}` is not a number of steps"))?),
        "waitfor" => label_target(raw, arg).map(|(l, n)| Step::WaitFor(l, n))?,
        "expect" => label_target(raw, arg).map(|(l, n)| Step::Expect(l, n))?,
        "absent" => label_target(raw, arg).map(|(l, n)| Step::Absent(l, n))?,
        "expect-file" => match arg.split_once('~') {
            Some((_, "")) => return Err(format!("`{raw}`: no text after ~")),
            Some((path, text)) => Step::ExpectFile(vault_rel(path)?, Some(text.to_string())),
            None => Step::ExpectFile(vault_rel(arg)?, None),
        },
        "expect-config" | "absent-config" | "write-config" | "spawn-mcp" if arg.is_empty() => return Err(format!("`{raw}`: no text after the colon")),
        "expect-config" => Step::ExpectConfig(crate::script_live::unescape(arg)),
        "absent-config" => Step::AbsentConfig(crate::script_live::unescape(arg)),
        "write-config" => Step::WriteConfig(crate::script_live::unescape(arg)),
        "spawn-mcp" => Step::SpawnMcp(arg.to_string()),
        "server" if crate::script_live::valid_server_name(arg) => Step::Server(arg.to_string()),
        "server" => return Err(format!("`{raw}`: server needs the name of a command the scenario prepared (lower-case letters, digits and -)")),
        "absent-file" => match arg.split_once('~') {
            Some((_, "")) => return Err(format!("`{raw}`: no text after ~")),
            Some((path, text)) => Step::AbsentFile(vault_rel(path)?, Some(text.to_string())),
            None => Step::AbsentFile(vault_rel(arg)?, None),
        },
        "expect-pdf" | "absent-pdf" => match arg.split_once('~') {
            Some((_, "")) | None => return Err(format!("`{raw}`: needs `path~text`")),
            Some((path, text)) if name == "expect-pdf" => Step::ExpectPdf(vault_rel(path)?, text.to_string()),
            Some((path, text)) => Step::AbsentPdf(vault_rel(path)?, text.to_string()),
        },
        "timeout" => Step::Timeout(arg.trim().parse().map_err(|_| format!("`{arg}` is not a number of seconds"))?),
        "drop" => {
            // `drop:/a` or `drop:T:/a;;/b` (a place, then files separated by `;;`)
            let (at, files) = match arg.split_once(':').and_then(|(t, f)| target(t).ok().map(|t| (t, f))) {
                Some((t, f)) => (Some(t), f),
                None => (None, arg),
            };
            let paths: Vec<PathBuf> = files.split(";;").filter(|f| !f.is_empty()).map(PathBuf::from).collect();
            if paths.is_empty() {
                return Err(format!("`{raw}`: drop needs a file"));
            }
            Step::Drop(at, paths)
        }
        "dropdata" => Step::DropData(arg.to_string()),
        _ => return Err(format!("`{name}` is not a step")),
    })
}

/// The steps of a script as text: split at every `|` that no backslash escapes; `\|` is a `|` and
/// `\\` a backslash inside a step, a backslash before anything else is kept (DEV-081). An empty
/// script has no steps.
fn split_steps(script: &str) -> Vec<String> {
    if script.is_empty() {
        return vec![];
    }
    let mut steps = vec![String::new()];
    let mut chars = script.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().copied()) {
            ('\\', Some(n @ ('|' | '\\'))) => {
                chars.next();
                steps.last_mut().expect("one step at least").push(n);
            }
            ('|', _) => steps.push(String::new()),
            _ => steps.last_mut().expect("one step at least").push(c),
        }
    }
    steps
}

/// The steps of a `--keys` argument; an empty script has no steps.
/// The modifiers and the key of a `key:` step (`ctrl+shift+F`, any number of modifiers before the
/// key; an unknown word ends them). `ctrl` is what a real Ctrl press gives on the platform (BUILD-007):
/// on Linux and Windows `ctrl` together with `command`, on macOS `ctrl` alone; `cmd` is the Command key
/// of macOS (`mac_cmd` with `command`), and the Ctrl key elsewhere.
pub fn split_key(name: &str, mac: bool) -> (egui::Modifiers, &str) {
    let mut mods = egui::Modifiers::NONE;
    let mut k = name;
    while let Some((m, rest)) = k.split_once('+') {
        match m {
            "shift" => mods.shift = true,
            "alt" => mods.alt = true,
            "ctrl" => {
                mods.ctrl = true;
                mods.command |= !mac;
            }
            "cmd" => {
                mods.mac_cmd = mac;
                mods.ctrl |= !mac;
                mods.command = true;
            }
            _ => break,
        }
        k = rest;
    }
    (mods, k)
}

pub fn parse(script: &str) -> Result<Vec<Step>, String> {
    split_steps(script).iter().map(|s| step(s)).collect()
}

/// The point of the `nth` (from 1) text drawn (top layer first) that is exactly `label`; if no
/// text is, the same among the texts that contain it.
/// The scripted input of a run (`--keys`): the steps still to do, the texts drawn in the last
/// frame for the `@label` targets, and when the last step ran.
pub struct ScriptRun {
    pub steps: std::collections::VecDeque<Step>,
    /// the text of every step of the script, for the report
    raw: Vec<String>,
    /// the number of steps taken from the script so far (not those a step made of itself)
    taken: usize,
    /// steps at the front of `steps` that a step put there (a held check, the rest of a drag or wait)
    injected: usize,
    /// since when the check at the front waits
    waiting_since: Option<std::time::Instant>,
    /// the timeout of the waits and checks now
    pub timeout: std::time::Duration,
    pub report: Report,
    /// the texts drawn in the last frame, topmost first
    pub texts: Vec<(String, egui::Rect)>,
    /// the frame of the last script step: the picture waits a moment after it
    pub last_frame: u32,
    /// the second processes the script started (DEV-104)
    pub children: crate::script_live::Children,
    /// the requests to the test runner (DEV-105)
    pub server: crate::script_live::ServerCalls,
    /// the pace, caption and pointer of a recording (DEV-140 to DEV-143)
    pub pace: pace::PaceState,
    /// the input of an event log that `--replay` feeds back (DEV-147); empty in any other run
    pub replay: crate::events::replay::Replay,
    /// the exit code of a run that failed (DEV-082)
    pub exit_code: i32,
}

impl ScriptRun {
    /// The script `raw` (the `--keys` argument) as its parsed `steps`.
    pub fn new(steps: std::collections::VecDeque<Step>, raw: &str) -> Self {
        let raw = split_steps(raw);
        let report = Report::new(raw.len());
        let mut pace = pace::PaceState::default();
        pace.captions = steps.iter().any(|s| matches!(s, Step::Say(t) if !t.is_empty()));
        Self {
            steps,
            raw,
            taken: 0,
            injected: 0,
            waiting_since: None,
            timeout: std::time::Duration::from_secs(u64::from(DEFAULT_TIMEOUT_SECS)),
            report,
            texts: vec![],
            last_frame: 0,
            children: Default::default(),
            server: Default::default(),
            pace,
            replay: Default::default(),
            exit_code: FAILED_EXIT_CODE,
        }
    }

    /// Nothing is left to do: no step, no typing or gliding of a step that is done, and no input of a replay.
    pub fn finished(&self) -> bool {
        self.steps.is_empty() && !self.pace.busy() && self.replay.is_done()
    }

    /// The next step to do. A step of the script starts its entry in the report (and ends the one
    /// before); one that a step made of itself belongs to that step.
    pub fn pop(&mut self) -> Option<Step> {
        let step = self.steps.pop_front()?;
        if self.injected > 0 {
            self.injected -= 1;
        } else {
            let raw = self.raw.get(self.taken).cloned().unwrap_or_default();
            self.taken += 1;
            self.report.begin(self.taken, raw);
        }
        Some(step)
    }

    /// Put a step the script is still busy with (the rest of a drag, a held check) back at the front.
    pub fn push_front(&mut self, step: Step) {
        self.steps.push_front(step);
        self.injected += 1;
    }

    /// Judge a check or wait that has just been taken: a passing one ends its wait, a pending one
    /// is put back to be judged again, a failing one ends the run. `None` for any other step.
    pub fn check(&mut self, step: &Step, vault: Option<&std::path::Path>) -> Option<Verdict> {
        let started = *self.waiting_since.get_or_insert_with(std::time::Instant::now);
        let verdict = judge(step, &self.texts, vault, started.elapsed(), self.timeout);
        match &verdict {
            Some(Verdict::Pending) => self.push_front(step.clone()),
            Some(Verdict::Pass) => {
                self.waiting_since = None;
                self.report.passed();
            }
            Some(Verdict::Fail(message)) => {
                self.waiting_since = None;
                self.steps.clear();
                self.report.fail(message.clone());
            }
            None => self.waiting_since = None,
        }
        verdict
    }

    /// Where a script target is in the window. A step whose label is not drawn never gets here: `missing_label`
    /// fails the run before the step acts.
    pub fn point(&self, t: &Target) -> egui::Pos2 {
        match t {
            Target::At(x, y) => egui::pos2(*x, *y),
            Target::Label(l, n) => find_label(&self.texts, l, *n).unwrap_or_default(),
        }
    }

    /// The message for a step that aims at a text that is not drawn (a picture of the wrong state is worse than
    /// none); `None` for every other step.
    pub fn missing_label(&self, step: &Step) -> Option<String> {
        let targets = match step {
            Step::Move(t) | Step::Down(t) | Step::Up(t) | Step::Click(t, _) | Step::DoubleClick(t) | Step::Drop(Some(t), _) => [Some(t), None],
            Step::Drag(from, to) => [Some(from), Some(to)],
            _ => [None, None],
        };
        targets.into_iter().flatten().find_map(|t| match t {
            Target::Label(l, n) if find_label(&self.texts, l, *n).is_none() => Some(format!("no text \"{l}\" (number {n}) in the window")),
            _ => None,
        })
    }

    /// Testing aid (`--keys`): remember where each text of the window was drawn, topmost first,
    /// so that the next step can aim at `@label`.
    pub fn note_texts(&mut self, ctx: &egui::Context) {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let text = t.galley.text();
                    if !text.trim().is_empty() {
                        out.push((text.to_string(), t.galley.rect.translate(t.pos.to_vec2())));
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
        if !layers.contains(&egui::LayerId::background()) {
            layers.insert(0, egui::LayerId::background());
        }
        let mut out = Vec::new();
        ctx.graphics(|g| {
            for l in layers.iter().rev() {
                if let Some(list) = g.get(*l) {
                    for clipped in list.all_entries().collect::<Vec<_>>().into_iter().rev() {
                        walk(&clipped.shape, &mut out);
                    }
                }
            }
        });
        out.extend(take_hints(ctx));
        self.texts = out;
    }
}

/// What a check (or wait) makes of the window now.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Pass,
    /// does not hold yet, and the timeout has not passed
    Pending,
    /// does not hold and the timeout has passed: what was expected and what was seen
    Fail(String),
}

/// Judge the step as a check (DEV-080, DEV-081): `texts` are the texts drawn, `vault` the vault
/// folder (none: no vault is open), `waited` how long the check has waited and `timeout` how long
/// it may. `None` for a step that is no check. A pure decision, so it is tested without a display.
pub fn judge(step: &Step, texts: &[(String, egui::Rect)], vault: Option<&std::path::Path>, waited: std::time::Duration, timeout: std::time::Duration) -> Option<Verdict> {
    let seen_texts = || {
        let list: Vec<String> = texts.iter().take(12).map(|(t, _)| format!("{:?}", t.chars().take(40).collect::<String>())).collect();
        format!("{} texts drawn: {}{}", texts.len(), list.join(", "), if texts.len() > 12 { ", ..." } else { "" })
    };
    let holds: Result<(), String> = match step {
        Step::WaitFor(l, n) | Step::Expect(l, n) => match find_label(texts, l, *n) {
            Some(_) => Ok(()),
            None => Err(format!("expected the text \"{l}\" (number {n}) to be drawn; seen: it is not; {}", seen_texts())),
        },
        Step::Absent(l, n) => match find_label(texts, l, *n) {
            None => Ok(()),
            Some(p) => Err(format!("expected the text \"{l}\" (number {n}) not to be drawn; seen: it is, at {:.0},{:.0}", p.x, p.y)),
        },
        Step::ExpectFile(rel, text) => match vault {
            None => Err(format!("expected the file {rel} in the vault; seen: no vault is open")),
            Some(v) => match crate::fsutil::read(v.join(rel)) {
                Err(e) => Err(format!("expected the file {rel} to exist; seen: {e}")),
                Ok(bytes) => {
                    let content = String::from_utf8_lossy(&bytes);
                    match text {
                        Some(t) if !content.contains(t.as_str()) => Err(format!("expected the file {rel} to contain {t:?}; seen: {} bytes, starting {:?}", bytes.len(), content.chars().take(80).collect::<String>())),
                        _ => Ok(()),
                    }
                }
            },
        },
        Step::ExpectPdf(rel, t) | Step::AbsentPdf(rel, t) => {
            let expect = matches!(step, Step::ExpectPdf(..));
            match vault {
                None => Err(format!("expected the PDF {rel} in the vault; seen: no vault is open")),
                Some(v) => match crate::fsutil::read(v.join(rel)) {
                    Err(e) => Err(format!("expected the PDF {rel} to exist; seen: {e}")),
                    Ok(bytes) => {
                        let text = crate::script_pdf::page_text(&bytes);
                        match (expect, text.contains(t.as_str())) {
                            (true, false) => Err(format!("expected the text of the PDF {rel} to contain {t:?}; seen: {} bytes, the text starts {:?}", bytes.len(), text.chars().take(80).collect::<String>())),
                            (false, true) => Err(format!("expected the text of the PDF {rel} not to contain {t:?}; seen: it does")),
                            _ => Ok(()),
                        }
                    }
                },
            }
        }
        Step::AbsentFile(rel, None) => match vault {
            None => Err(format!("expected no file {rel} in the vault; seen: no vault is open")),
            Some(v) if v.join(rel).exists() => Err(format!("expected the file {rel} not to exist; seen: it does")),
            Some(_) => Ok(()),
        },
        Step::ServerWait(done, name) => match crate::script_live::server_answer(done) {
            Some(Ok(())) => Ok(()),
            // a command that failed ends the run at once: waiting longer cannot change it
            Some(Err(message)) => return Some(Verdict::Fail(format!("the server command {name} failed: {message}"))),
            None => Err(format!("expected the runner to answer the server command {name}; seen: no answer yet")),
        },
        Step::ExpectConfig(text) => crate::script_live::config_holds(text, true),
        Step::AbsentConfig(text) => crate::script_live::config_holds(text, false),
        Step::AbsentFile(rel, Some(t)) => match vault {
            None => Err(format!("expected the file {rel} not to contain {t:?}; seen: no vault is open")),
            Some(v) => match crate::fsutil::read(v.join(rel)) {
                Err(e) => Err(format!("expected the file {rel} to exist and not to contain {t:?}; seen: {e}")),
                Ok(bytes) => {
                    let content = String::from_utf8_lossy(&bytes);
                    if content.contains(t.as_str()) {
                        Err(format!("expected the file {rel} not to contain {t:?}; seen: it does, in {} bytes", bytes.len()))
                    } else {
                        Ok(())
                    }
                }
            },
        },
        _ => return None,
    };
    Some(match holds {
        Ok(()) => Verdict::Pass,
        Err(message) if waited >= timeout => Verdict::Fail(message),
        Err(_) => Verdict::Pending,
    })
}

/// One step of the script in the report of a run.
#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    /// from 1
    pub index: usize,
    pub step: String,
    pub ok: bool,
    /// from when the step was taken until the next one was, in milliseconds
    pub ms: u64,
}

/// What happened in a run, for the event log (DEV-133): a step was taken, or a check ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptEvent {
    /// step `index` (from 1) of the script, as written
    Step { index: usize, step: String },
    /// the outcome of step `index`: a check that held or failed, or a step that failed
    Check { index: usize, ok: bool, message: Option<String> },
}

/// What a run did, for `--result` (DEV-083).
#[derive(Debug)]
pub struct Report {
    total: usize,
    steps: Vec<StepResult>,
    open_since: Option<std::time::Instant>,
    failure: Option<String>,
    /// not yet handed to the event log
    events: Vec<ScriptEvent>,
}

impl Report {
    pub fn new(total: usize) -> Self {
        Self { total, steps: vec![], open_since: None, failure: None, events: vec![] }
    }

    /// Step `index` (from 1) starts; the step before it is over.
    pub fn begin(&mut self, index: usize, step: String) {
        self.close();
        self.events.push(ScriptEvent::Step { index, step: step.clone() });
        self.steps.push(StepResult { index, step, ok: true, ms: 0 });
        self.open_since = Some(std::time::Instant::now());
    }

    /// The last step is over.
    pub fn close(&mut self) {
        if let (Some(since), Some(last)) = (self.open_since.take(), self.steps.last_mut()) {
            last.ms = u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX);
        }
    }

    /// The step that runs now failed.
    pub fn fail(&mut self, message: String) {
        self.close();
        if let Some(last) = self.steps.last_mut() {
            last.ok = false;
            self.events.push(ScriptEvent::Check { index: last.index, ok: false, message: Some(message.clone()) });
        }
        self.failure = Some(message);
    }

    /// The check that runs now held.
    pub fn passed(&mut self) {
        if let Some(last) = self.steps.last() {
            self.events.push(ScriptEvent::Check { index: last.index, ok: true, message: None });
        }
    }

    /// The events since the last call, for the event log.
    pub fn take_events(&mut self) -> Vec<ScriptEvent> {
        std::mem::take(&mut self.events)
    }

    /// The run failed at no step (it did not end).
    pub fn fail_run(&mut self, message: String) {
        self.close();
        self.failure = Some(message);
    }

    /// Why the run failed, at a step or at none.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// The step that failed: its number and text.
    pub fn failed_step(&self) -> Option<&StepResult> {
        self.steps.iter().find(|s| !s.ok)
    }

    /// The JSON of the `--result` file (see the module documentation).
    pub fn to_json(&self) -> String {
        let steps: Vec<serde_json::Value> = self.steps.iter().map(|s| serde_json::json!({"index": s.index, "step": s.step, "ok": s.ok, "ms": s.ms})).collect();
        let doc = serde_json::json!({"version": 1, "ok": self.failure.is_none(), "failure": self.failure, "total": self.total, "steps": steps});
        serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n"
    }
}

pub fn find_label(texts: &[(String, egui::Rect)], label: &str, nth: usize) -> Option<egui::Pos2> {
    let nth = nth.max(1) - 1;
    let exact = texts.iter().filter(|(t, _)| t.trim() == label).nth(nth);
    exact.or_else(|| texts.iter().filter(|(t, _)| t.contains(label)).nth(nth)).map(|(_, r)| r.center())
}

/// Icon buttons draw no text, so they tell the script their tooltip and place instead: the
/// tooltip is their `@label`. The hints live in the `Context` of the window that runs the script
/// (not in a global), so another window, or a headless test drawing the same buttons, neither
/// feeds nor takes them. `None` = no script runs here and nothing is kept.
#[derive(Clone, Default)]
struct Hints(Option<Vec<(String, egui::Rect)>>);

/// A script runs in this context: start keeping the hints of icon buttons.
pub fn collect_hints(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, Hints(Some(Vec::new()))));
}

/// An icon button (or other widget without text) of this frame, found by its tooltip.
pub fn hint(ctx: &egui::Context, tip: &str, rect: egui::Rect) {
    ctx.data_mut(|d| {
        if let Some(v) = d.get_temp_mut_or_default::<Hints>(egui::Id::NULL).0.as_mut() {
            if v.len() < 2000 {
                v.push((tip.to_string(), rect));
            }
        }
    });
}

/// The hints of the frame so far (they are forgotten).
pub fn take_hints(ctx: &egui::Context) -> Vec<(String, egui::Rect)> {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Hints>(egui::Id::NULL).0.as_mut().map(std::mem::take).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DEV-099
    #[test]
    fn dev_099_ctrl_is_a_real_ctrl_press_of_the_platform_and_cmd_the_command_key() {
        use eframe::egui::{Key, Modifiers};
        let ctrl_command = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        // Linux and Windows: Ctrl is ctrl and command together, so both Ctrl+J and Ctrl+Z match
        let (m, k) = split_key("ctrl+shift+J", false);
        assert_eq!((m, k), (Modifiers { shift: true, ..ctrl_command }, "J"));
        assert!(m.matches_logically(Modifiers::CTRL) && m.matches_logically(Modifiers::COMMAND));
        // macOS: Ctrl is ctrl alone (it matches CTRL, not COMMAND), Cmd is the command key
        let (m, _) = split_key("ctrl+J", true);
        assert!(m.matches_logically(Modifiers::CTRL) && !m.matches_logically(Modifiers::COMMAND));
        let (m, k) = split_key("cmd+alt+Z", true);
        assert_eq!(k, "Z");
        assert!(m.alt && m.matches_logically(Modifiers::COMMAND) && m.matches_logically(Modifiers::MAC_CMD) && !m.ctrl);
        assert_eq!(split_key("cmd+Z", false).0, ctrl_command);
        assert_eq!(split_key("Tab", false), (Modifiers::NONE, "Tab"));
        // the events a step makes reach `consume_key(Modifiers::CTRL, J)` as a real press does
        let ctx = egui::Context::default();
        let (mods, _) = split_key("ctrl+J", cfg!(target_os = "macos"));
        let key = Key::J;
        let events = vec![egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: mods }];
        let mut seen = false;
        let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            seen = ui.input_mut(|i| i.consume_key(Modifiers::CTRL, key));
        });
        out.textures_delta.clear();
        assert!(seen);
        assert!(parse("key:cmd+Z|key:ctrl+J").is_ok());
        assert!(parse("key:meta+Z").is_err());
    }

    // spec: DEV-007
    #[test]
    fn the_old_steps_still_parse() {
        let s = parse("focus-end|text:[!/|key:ArrowDown|key:ctrl+shift+F|click:10,20.5|dblclick:1,2|scroll:-40|drop:/tmp/a.png").unwrap();
        assert_eq!(s.len(), 8);
        assert_eq!(s[0], Step::FocusEnd);
        assert_eq!(s[1], Step::Text("[!/".into()));
        assert_eq!(s[4], Step::Click(Target::At(10.0, 20.5), Button::Left));
        assert_eq!(s[6], Step::Scroll(-40.0));
        assert!(parse("").unwrap().is_empty());
    }

    // spec: DEV-007
    #[test]
    fn pointer_steps_take_coordinates_or_labels() {
        assert_eq!(parse("rclick:@Welcome").unwrap(), vec![Step::Click(Target::Label("Welcome".into(), 1), Button::Right)]);
        assert_eq!(parse("click:@Welcome#2").unwrap(), vec![Step::Click(Target::Label("Welcome".into(), 2), Button::Left)]);
        assert_eq!(parse("hover:5,6").unwrap(), vec![Step::Move(Target::At(5.0, 6.0))]);
        assert_eq!(parse("drag:@Calendar>900,300").unwrap(), vec![Step::Drag(Target::Label("Calendar".into(), 1), Target::At(900.0, 300.0))]);
        assert_eq!(parse("wait:3|waitfor:@Sync").unwrap(), vec![Step::Wait(3), Step::WaitFor("Sync".into(), 1)]);
    }

    // spec: DEV-007
    #[test]
    fn a_wrong_step_is_an_error_not_a_silent_skip() {
        for bad in ["click:12", "click:a,b", "click:@", "drag:1,2", "drag:@a", "key:Nonsense", "key:ctrl+", "jump:1,1", "waitfor:Sync", "waitfor:5,5", "click:@a#0", "scroll:x", "nothing"] {
            assert!(parse(bad).is_err(), "{bad} should not parse");
        }
    }

    // spec: DEV-007
    // spec: BUILD-007
    #[test]
    fn build_007_an_icon_button_is_found_by_its_tooltip_and_only_while_a_script_runs() {
        let ctx = egui::Context::default();
        let r = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(30.0, 30.0));
        hint(&ctx, "Outline of the note", r);
        assert!(take_hints(&ctx).is_empty(), "nothing is kept without a script");
        collect_hints(&ctx);
        hint(&ctx, "Outline of the note", r);
        let mut texts = vec![("Outline".to_string(), egui::Rect::from_min_size(egui::pos2(100.0, 5.0), egui::vec2(10.0, 10.0)))];
        texts.extend(take_hints(&ctx));
        assert_eq!(find_label(&texts, "Outline of the note", 1), Some(egui::pos2(25.0, 35.0)));
        assert_eq!(find_label(&texts, "Outline", 1), Some(egui::pos2(105.0, 10.0)), "a drawn text is preferred");
        assert!(take_hints(&ctx).iter().all(|(t, _)| t != "Outline of the note"), "forgotten once taken");
    }

    // spec: BUILD-007
    #[test]
    fn build_007_the_hints_belong_to_the_context_of_the_script_that_runs() {
        let (running, other) = (egui::Context::default(), egui::Context::default());
        let r = egui::Rect::from_min_size(egui::pos2(1.0, 2.0), egui::vec2(3.0, 3.0));
        collect_hints(&running);
        hint(&other, "Elsewhere", r);
        hint(&running, "Here", r);
        assert!(take_hints(&other).is_empty(), "a context without a script keeps nothing, whatever runs in another");
        hint(&other, "Elsewhere", r);
        assert_eq!(take_hints(&running).iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["Here"], "only its own hints");
        collect_hints(&other);
        hint(&other, "Elsewhere", r);
        assert!(take_hints(&running).is_empty(), "collecting in another context collects nothing here");
        assert_eq!(take_hints(&other).len(), 1);
    }

    // spec: DEV-140
    #[test]
    fn dev_140_the_pacing_steps_parse_with_the_escapes_of_every_step() {
        use pace::Pace;
        assert_eq!(
            parse("pace:step=15|pace:type=2|pace:glide=10|type:a\\|b|say:Open a link|say:|pointer:on|pointer:off").unwrap(),
            vec![Step::Pace(Pace::Step, 15), Step::Pace(Pace::Type, 2), Step::Pace(Pace::Glide, 10), Step::Type("a|b".into()), Step::Say("Open a link".into()), Step::Say(String::new()), Step::Pointer(true), Step::Pointer(false)]
        );
        assert_eq!(parse("type:[[").unwrap(), vec![Step::Type("[[".into())]);
        for bad in ["pace:step", "pace:step=0", "pace:fast=3", "pointer:maybe", "pointer"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    // spec: BUILD-007, DEV-080
    #[test]
    fn dev_080_the_check_steps_parse() {
        assert_eq!(parse("expect:@Sync|absent:@Sync#2|timeout:5|waitfor:@Sync").unwrap(), vec![Step::Expect("Sync".into(), 1), Step::Absent("Sync".into(), 2), Step::Timeout(5), Step::WaitFor("Sync".into(), 1)]);
        for bad in ["expect:Sync", "expect:1,2", "absent:@", "absent:3,4", "timeout:x", "timeout:-1", "timeout:1.5", "timeout:", "expect:@a#0"] {
            assert!(parse(bad).is_err(), "{bad} should not parse");
        }
    }

    // spec: DEV-081
    #[test]
    fn dev_081_the_file_steps_take_a_vault_path_and_a_text() {
        assert_eq!(parse("expect-file:a/b.md").unwrap(), vec![Step::ExpectFile("a/b.md".into(), None)]);
        assert_eq!(parse("expect-file:a/b.md~Hello ~ there").unwrap(), vec![Step::ExpectFile("a/b.md".into(), Some("Hello ~ there".into()))]);
        assert_eq!(parse("absent-file:Notes/x.md").unwrap(), vec![Step::AbsentFile("Notes/x.md".into(), None)]);
        for bad in [
            "expect-file:",
            "expect-file:~text",
            "expect-file:a.md~",
            "expect-file:/etc/passwd",
            "expect-file:../x.md",
            "expect-file:a/../x.md",
            "expect-file:a//b.md",
            "expect-file:C:/x.md",
            "expect-file:a\\b.md",
            "absent-file:",
            "absent-file:/a",
        ] {
            assert!(parse(bad).is_err(), "{bad} should not parse");
        }
    }

    // spec: DEV-102, DEV-104
    #[test]
    fn dev_102_the_config_steps_parse_and_a_check_is_judged_against_the_file() {
        assert_eq!(
            parse("expect-config:a = 1\\nb|absent-config:c|write-config:x = 2\\n|spawn-mcp:{\"id\":1}").unwrap(),
            vec![Step::ExpectConfig("a = 1\nb".into()), Step::AbsentConfig("c".into()), Step::WriteConfig("x = 2\n".into()), Step::SpawnMcp("{\"id\":1}".into())]
        );
        for bad in ["expect-config:", "absent-config:", "write-config:", "spawn-mcp:"] {
            assert!(parse(bad).is_err(), "{bad} should not parse");
        }
        let t = crate::config::testing::TestConfig::new("script-judge-config");
        crate::config::write_private(&t.file(), b"toolbar_size = 120\n").unwrap();
        let limit = std::time::Duration::from_secs(1);
        let judged = |s: &str, waited: u64| judge(&parse(s).unwrap()[0], &[], None, std::time::Duration::from_secs(waited), limit);
        assert_eq!((judged("expect-config:size = 120", 0), judged("absent-config:size = 99", 0)), (Some(Verdict::Pass), Some(Verdict::Pass)));
        assert_eq!(judged("expect-config:size = 99", 0), Some(Verdict::Pending), "it waits for the file within the timeout");
        assert!(matches!(judged("expect-config:size = 99", 1), Some(Verdict::Fail(m)) if m.contains("size = 99")));
        assert!(matches!(judged("absent-config:size = 120", 1), Some(Verdict::Fail(m)) if m.contains("not to contain")));
        // a step that writes or starts something is no check
        assert_eq!(judged("write-config:a", 5), None);
    }

    // spec: DEV-105
    #[test]
    fn dev_105_the_server_step_parses_only_a_name_and_its_wait_judges_the_answer() {
        assert_eq!(parse("server:change-one|server:x2").unwrap(), vec![Step::Server("change-one".into()), Step::Server("x2".into())]);
        for bad in ["server:", "server:Change", "server:a b", "server:a/b", "server:change one --now", "server:../x"] {
            assert!(parse(bad).is_err(), "{bad} should not parse");
        }
        let d = test_dir::TestDir::new("script-judge-server");
        let wait = Step::ServerWait(d.join("1.done"), "change-one".into());
        let limit = std::time::Duration::from_secs(1);
        let judged = |waited: u64| judge(&wait, &[], None, std::time::Duration::from_secs(waited), limit);
        assert_eq!(judged(0), Some(Verdict::Pending));
        assert!(matches!(judged(1), Some(Verdict::Fail(m)) if m.contains("answer the server command change-one")));
        std::fs::write(d.join("1.done"), "ok\n").unwrap();
        assert_eq!(judged(0), Some(Verdict::Pass));
        // a failure ends the run at once, with the runner's text
        std::fs::write(d.join("1.done"), "failed (exit 1)\nno event titled Lunch\n").unwrap();
        assert!(matches!(judged(0), Some(Verdict::Fail(m)) if m.contains("change-one failed") && m.contains("no event titled Lunch")));
        // the step that asks is no check
        assert_eq!(judge(&Step::Server("change-one".into()), &[], None, limit, limit), None);
    }

    fn drawn(labels: &[&str]) -> Vec<(String, egui::Rect)> {
        labels.iter().map(|l| (l.to_string(), egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(10.0, 10.0)))).collect()
    }

    // spec: DEV-080
    #[test]
    fn dev_080_a_label_check_passes_waits_or_fails_by_the_text_and_the_time() {
        use std::time::Duration;
        let (soon, late, limit) = (Duration::from_secs(1), Duration::from_secs(10), Duration::from_secs(10));
        let texts = drawn(&["Sync", "Welcome"]);
        let expect = |l: &str, n, waited| judge(&Step::Expect(l.into(), n), &texts, None, waited, limit);
        assert_eq!(expect("Sync", 1, soon), Some(Verdict::Pass));
        assert_eq!(expect("Nope", 1, soon), Some(Verdict::Pending), "not yet: it may still be drawn");
        assert!(matches!(expect("Nope", 1, late), Some(Verdict::Fail(m)) if m.contains("expected the text \"Nope\"") && m.contains("2 texts drawn") && m.contains("\"Sync\"")));
        assert!(matches!(expect("Sync", 2, late), Some(Verdict::Fail(_))), "the second one is not there");
        let absent = |l: &str, waited| judge(&Step::Absent(l.into(), 1), &texts, None, waited, limit);
        assert_eq!(absent("Nope", soon), Some(Verdict::Pass));
        assert_eq!(absent("Sync", soon), Some(Verdict::Pending), "it may still go");
        assert!(matches!(absent("Sync", late), Some(Verdict::Fail(m)) if m.contains("not to be drawn") && m.contains("at 15,25")));
        // a wait is judged like an expect, and a timeout of 0 looks once
        assert_eq!(judge(&Step::WaitFor("Nope".into(), 1), &texts, None, soon, limit), Some(Verdict::Pending));
        assert!(matches!(judge(&Step::WaitFor("Nope".into(), 1), &texts, None, Duration::ZERO, Duration::ZERO), Some(Verdict::Fail(_))));
        // anything else is no check
        assert_eq!(judge(&Step::Dump, &texts, None, late, limit), None);
        assert_eq!(judge(&Step::Timeout(3), &texts, None, late, limit), None);
    }

    // spec: DEV-081
    #[test]
    fn dev_081_a_backslash_escapes_the_bar_and_itself_in_a_step() {
        // `\|` is a bar inside the step, in typed text, in expect: and in an expect-file text
        assert_eq!(parse(r"text:[[a\|b]]|key:Enter").unwrap(), vec![Step::Text("[[a|b]]".into()), Step::Key("Enter".into())]);
        assert_eq!(parse(r"expect:@a\|b").unwrap(), vec![Step::Expect("a|b".into(), 1)]);
        assert_eq!(parse(r"expect-file:T.md~\| a \| b \|").unwrap(), vec![Step::ExpectFile("T.md".into(), Some("| a | b |".into()))]);
        assert_eq!(parse(r"absent-file:T.md~x \| y").unwrap(), vec![Step::AbsentFile("T.md".into(), Some("x | y".into()))]);
        // `\\` is one backslash, so a step can end in one; a lone backslash or one before another character stays
        assert_eq!(parse(r"text:C:\\|key:Enter").unwrap(), vec![Step::Text(r"C:\".into()), Step::Key("Enter".into())]);
        assert_eq!(parse(r"text:a\\\|b").unwrap(), vec![Step::Text(r"a\|b".into())]);
        assert_eq!(parse(r"text:a\nb\").unwrap(), vec![Step::Text(r"a\nb\".into())]);
        // the backslash key at the end of a step takes two
        assert_eq!(parse(r"key:ctrl+\\|wait:3").unwrap(), vec![Step::Key(r"ctrl+\".into()), Step::Wait(3)]);
        // a bar that no backslash escapes still splits
        assert_eq!(parse("text:a|text:b").unwrap(), vec![Step::Text("a".into()), Step::Text("b".into())]);
        assert_eq!(parse(r"text:a\\|text:b").unwrap(), vec![Step::Text(r"a\".into()), Step::Text("b".into())]);
        // the report names the steps as they were meant
        let run = ScriptRun::new(parse(r"text:a\|b|dump").unwrap().into(), r"text:a\|b|dump");
        assert_eq!(run.raw, vec!["text:a|b".to_string(), "dump".to_string()]);
    }

    // spec: DEV-081
    #[test]
    fn dev_081_an_absent_file_check_with_a_text_needs_the_file_and_not_the_text() {
        use std::time::Duration;
        let dir = test_dir::TestDir::new("script-absent-text");
        std::fs::write(dir.join("a.md"), "Hello there").unwrap();
        let v = Some(dir.path());
        let (soon, late, limit) = (Duration::ZERO, Duration::from_secs(10), Duration::from_secs(10));
        let absent = |rel: &str, text: &str, waited| judge(&Step::AbsentFile(rel.into(), Some(text.into())), &[], v, waited, limit);
        assert_eq!(parse("absent-file:a.md~Bye").unwrap(), vec![Step::AbsentFile("a.md".into(), Some("Bye".into()))]);
        assert!(parse("absent-file:a.md~").is_err());
        assert!(parse("absent-file:../a.md~x").is_err());
        assert_eq!(absent("a.md", "Bye", soon), Some(Verdict::Pass));
        assert_eq!(absent("a.md", "there", soon), Some(Verdict::Pending));
        assert!(matches!(absent("a.md", "there", late), Some(Verdict::Fail(m)) if m.contains("not to contain \"there\"") && m.contains("11 bytes")));
        // a missing file is not "without the text": it fails, with the reason
        assert!(matches!(absent("b.md", "Bye", late), Some(Verdict::Fail(m)) if m.contains("to exist and not to contain")));
        assert!(matches!(judge(&Step::AbsentFile("a.md".into(), Some("x".into())), &[], None, late, limit), Some(Verdict::Fail(m)) if m.contains("no vault")));
    }

    // spec: DEV-081
    #[test]
    fn dev_081_a_file_check_passes_waits_or_fails_by_the_file_and_the_time() {
        use std::time::Duration;
        let dir = test_dir::TestDir::new("script-file-check");
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("Sub").join("a.md"), "Hello there").unwrap();
        let v = Some(dir.path());
        let (soon, late, limit) = (Duration::ZERO, Duration::from_secs(10), Duration::from_secs(10));
        let file = |rel: &str, text: Option<&str>, waited| judge(&Step::ExpectFile(rel.into(), text.map(str::to_string)), &[], v, waited, limit);
        assert_eq!(file("Sub/a.md", None, soon), Some(Verdict::Pass));
        assert_eq!(file("Sub/a.md", Some("there"), soon), Some(Verdict::Pass));
        assert_eq!(file("Sub/a.md", Some("Bye"), soon), Some(Verdict::Pending));
        assert!(matches!(file("Sub/a.md", Some("Bye"), late), Some(Verdict::Fail(m)) if m.contains("to contain \"Bye\"") && m.contains("11 bytes") && m.contains("Hello there")));
        assert!(matches!(file("Sub/b.md", None, late), Some(Verdict::Fail(m)) if m.contains("to exist")));
        let absent = |rel: &str, waited| judge(&Step::AbsentFile(rel.into(), None), &[], v, waited, limit);
        assert_eq!(absent("Sub/b.md", soon), Some(Verdict::Pass));
        assert_eq!(absent("Sub/a.md", soon), Some(Verdict::Pending));
        assert!(matches!(absent("Sub/a.md", late), Some(Verdict::Fail(m)) if m.contains("not to exist")));
        // no vault open: nothing can hold
        assert!(matches!(judge(&Step::ExpectFile("a.md".into(), None), &[], None, late, limit), Some(Verdict::Fail(m)) if m.contains("no vault")));
        assert!(matches!(judge(&Step::AbsentFile("a.md".into(), None), &[], None, late, limit), Some(Verdict::Fail(m)) if m.contains("no vault")));
    }

    // spec: DEV-116
    #[test]
    fn dev_116_the_pdf_steps_take_a_vault_path_and_a_text() {
        assert_eq!(parse("expect-pdf:exports/a.pdf~Hello ~ there").unwrap(), vec![Step::ExpectPdf("exports/a.pdf".into(), "Hello ~ there".into())]);
        assert_eq!(parse("absent-pdf:a.pdf~Bye").unwrap(), vec![Step::AbsentPdf("a.pdf".into(), "Bye".into())]);
        for bad in ["expect-pdf:", "expect-pdf:a.pdf", "expect-pdf:a.pdf~", "expect-pdf:~text", "expect-pdf:/etc/a.pdf~x", "expect-pdf:../a.pdf~x", "absent-pdf:a.pdf", "absent-pdf:a\\b.pdf~x"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    // spec: DEV-116
    #[test]
    fn dev_116_a_pdf_check_reads_the_text_of_the_pages_and_waits_for_the_file() {
        use crate::pdf::write::{Doc, FontKind, Rgba, TextStyle};
        use std::time::Duration;
        let dir = test_dir::TestDir::new("script-pdf-check");
        let mut doc = Doc::new("Test");
        let p = doc.add_page(300.0, 200.0);
        doc.page(p).text(TextStyle::plain(FontKind::Sans, 12.0, Rgba::BLACK), 10.0, 50.0, "Chapter one text");
        std::fs::write(dir.join("a.pdf"), doc.finish()).unwrap();
        std::fs::write(dir.join("b.txt"), "not a pdf").unwrap();
        let v = Some(dir.path());
        let (soon, late, limit) = (Duration::ZERO, Duration::from_secs(10), Duration::from_secs(10));
        let expect = |rel: &str, text: &str, waited| judge(&Step::ExpectPdf(rel.into(), text.into()), &[], v, waited, limit);
        let absent = |rel: &str, text: &str, waited| judge(&Step::AbsentPdf(rel.into(), text.into()), &[], v, waited, limit);
        assert_eq!(expect("a.pdf", "one text", soon), Some(Verdict::Pass));
        assert_eq!(expect("a.pdf", "two", soon), Some(Verdict::Pending));
        assert!(matches!(expect("a.pdf", "two", late), Some(Verdict::Fail(m)) if m.contains("to contain \"two\"") && m.contains("Chapter one text")));
        assert!(matches!(expect("b.txt", "pdf", late), Some(Verdict::Fail(m)) if m.contains("to contain")), "a file without PDF text has none");
        assert!(matches!(expect("none.pdf", "x", late), Some(Verdict::Fail(m)) if m.contains("to exist")));
        assert_eq!(absent("a.pdf", "two", soon), Some(Verdict::Pass));
        assert_eq!(absent("a.pdf", "one", soon), Some(Verdict::Pending));
        assert!(matches!(absent("a.pdf", "one", late), Some(Verdict::Fail(m)) if m.contains("not to contain")));
        // a missing file is not "without the text"
        assert!(matches!(absent("none.pdf", "x", late), Some(Verdict::Fail(m)) if m.contains("to exist")));
        assert!(matches!(judge(&Step::ExpectPdf("a.pdf".into(), "x".into()), &[], None, late, limit), Some(Verdict::Fail(m)) if m.contains("no vault")));
        assert!(matches!(judge(&Step::AbsentPdf("a.pdf".into(), "x".into()), &[], None, late, limit), Some(Verdict::Fail(m)) if m.contains("no vault")));
    }

    // spec: DEV-083
    #[test]
    fn dev_083_the_run_counts_its_own_steps_and_reports_them_as_json() {
        let keys = "drag:1,1>2,2|timeout:0|expect:@Nope|text:never";
        let mut run = ScriptRun::new(parse(keys).unwrap().into(), keys);
        run.texts = drawn(&["Sync"]);
        // a step that puts steps of its own in front of the script is still one step
        let drag = run.pop().unwrap();
        assert!(matches!(drag, Step::Drag(..)));
        run.push_front(Step::Wait(1));
        run.push_front(Step::Wait(1));
        assert_eq!((run.pop(), run.pop()), (Some(Step::Wait(1)), Some(Step::Wait(1))));
        let timeout = run.pop().unwrap();
        assert_eq!(run.check(&timeout, None), None, "no check");
        run.timeout = std::time::Duration::ZERO; // what the app does for the step
        let expect = run.pop().unwrap();
        assert!(matches!(run.check(&expect, None), Some(Verdict::Fail(_))));
        assert!(run.steps.is_empty(), "the rest of the script is dropped");
        let json: serde_json::Value = serde_json::from_str(&run.report.to_json()).unwrap();
        assert_eq!((json["version"].as_u64(), json["ok"].as_bool(), json["total"].as_u64()), (Some(1), Some(false), Some(4)), "{json}");
        let steps = json["steps"].as_array().unwrap();
        assert_eq!(steps.iter().map(|s| (s["index"].as_u64().unwrap(), s["step"].as_str().unwrap(), s["ok"].as_bool().unwrap())).collect::<Vec<_>>(), [(1, "drag:1,1>2,2", true), (2, "timeout:0", true), (3, "expect:@Nope", false)]);
        assert!(steps.iter().all(|s| s["ms"].is_u64()));
        assert!(json["failure"].as_str().is_some_and(|m| m.contains("Nope")));
        assert_eq!(run.report.failed_step().map(|s| s.index), Some(3));
    }

    // spec: DEV-083
    #[test]
    fn dev_083_a_run_that_passes_says_so_and_a_run_that_stalls_has_no_failed_step() {
        let mut run = ScriptRun::new(parse("dump").unwrap().into(), "dump");
        assert_eq!(run.pop(), Some(Step::Dump));
        run.report.close();
        let json: serde_json::Value = serde_json::from_str(&run.report.to_json()).unwrap();
        assert_eq!((json["ok"].as_bool(), json["failure"].is_null()), (Some(true), true));
        assert_eq!(run.report.failed_step(), None);
        run.report.fail_run("the run timed out".into());
        assert_eq!((run.report.failure(), run.report.failed_step()), (Some("the run timed out"), None));
        // a script with no step reports no step
        let empty = ScriptRun::new(parse("").unwrap().into(), "");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&empty.report.to_json()).unwrap()["total"], 0);
    }

    #[test]
    fn a_label_is_found_exactly_before_by_a_part_of_its_text() {
        let r = |x: f32| egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(10.0, 10.0));
        let texts = vec![("Search mail (from:)".to_string(), r(0.0)), ("Mail".to_string(), r(100.0))];
        assert_eq!(find_label(&texts, "Mail", 1), Some(egui::pos2(105.0, 5.0)));
        assert_eq!(find_label(&texts, "from:", 1), Some(egui::pos2(5.0, 5.0)));
        assert_eq!(find_label(&texts, "Nope", 1), None);
        assert_eq!(find_label(&texts, "Mail", 2), None);
        assert_eq!(find_label(&texts, "ail", 2), Some(egui::pos2(105.0, 5.0)));
    }

    /// One `[name]` section of `docs/screenshots/recipes.conf`.
    struct Recipe {
        name: String,
        keys: std::collections::HashMap<String, String>,
    }

    fn root() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn recipes() -> Vec<Recipe> {
        recipes_of("recipes.conf", &["size", "view", "steps", "vault", "env", "docs"])
    }

    /// The recipes of the clips (`clips.conf`, DEV-019): the same keys, but a guide note instead of docs.
    fn clips() -> Vec<Recipe> {
        recipes_of("clips.conf", &["size", "view", "steps", "vault", "env", "note"])
    }

    fn recipes_of(file: &str, allowed: &[&str]) -> Vec<Recipe> {
        let text = std::fs::read_to_string(root().join("docs/screenshots").join(file)).unwrap();
        let mut out: Vec<Recipe> = vec![];
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                out.push(Recipe { name: name.to_string(), keys: Default::default() });
            } else {
                let (k, v) = line.split_once('=').unwrap_or_else(|| panic!("{file}: `{line}` is neither [name] nor key = value"));
                let r = out.last_mut().expect("a key before the first [name]");
                assert!(allowed.contains(&k.trim()), "{file}: unknown key `{}` in [{}]", k.trim(), r.name);
                assert!(r.keys.insert(k.trim().to_string(), v.trim().to_string()).is_none(), "{file}: `{}` twice in [{}]", k.trim(), r.name);
            }
        }
        out
    }

    // spec: DEV-007
    #[test]
    fn dev_007_every_screenshot_has_a_recipe_and_every_recipe_a_picture_shown_in_the_docs() {
        let recipes = recipes();
        let mut names: Vec<&str> = recipes.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        let mut unique = names.clone();
        unique.dedup();
        assert_eq!(names, unique, "a recipe name twice");

        let pictures: std::collections::BTreeSet<String> = std::fs::read_dir(root().join("docs/userguide/z_media/screenshots")).unwrap().filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".webp").map(str::to_string)).collect();
        let recipe_names: std::collections::BTreeSet<String> = recipes.iter().map(|r| r.name.clone()).collect();
        assert_eq!(pictures.difference(&recipe_names).collect::<Vec<_>>(), Vec::<&String>::new(), "a picture without a recipe");
        assert_eq!(recipe_names.difference(&pictures).collect::<Vec<_>>(), Vec::<&String>::new(), "a recipe whose picture is missing (run docs/screenshots/regen.sh <name>)");

        for r in &recipes {
            let docs: Vec<&str> = r.keys.get("docs").map(|d| d.split_whitespace().collect()).unwrap_or_default();
            assert!(!docs.is_empty(), "[{}] says no document that shows it", r.name);
            for d in docs {
                let text = std::fs::read_to_string(root().join(d)).unwrap_or_else(|e| panic!("[{}]: {d}: {e}", r.name));
                assert!(text.contains(&format!("screenshots/{}.webp", r.name)), "[{}]: {d} does not show screenshots/{}.webp", r.name, r.name);
            }
        }
    }

    // spec: DEV-007
    #[test]
    fn dev_007_every_recipe_parses_and_points_at_files_that_exist() {
        for r in recipes() {
            let k = |key: &str| r.keys.get(key).map(String::as_str);
            if let Some(size) = k("size") {
                assert!(crate::parse_size(size).is_some(), "[{}] size {size}", r.name);
            }
            if let Some(view) = k("view") {
                let known = [
                    "tasks",
                    "focus-timer",
                    "focus-break",
                    "focus-settings",
                    "notifications",
                    "notification-banner",
                    "notification-calendar",
                    "notification-mail",
                    "notification-dnd",
                    "graph",
                    "unlinked",
                    "trash",
                    "boards",
                    "drawing",
                    "reading",
                    "calendar",
                    "calendar-side",
                    "mail",
                    "keybindings",
                    "keymap",
                    "settings-file",
                    "data-usage",
                    "settings-data",
                    "social",
                    "social-import",
                    "social-thread",
                    "social-notifications",
                    "forge",
                    "chat",
                    "chat-rooms",
                    "chat-thread",
                    "chat-settings",
                    "zammad-settings",
                    "netbox-settings",
                    "immich-settings",
                    "link-sources",
                    "chat-verify",
                    "chat-recovery",
                    "chat-incoming",
                    "chat-compose",
                    "chat-emoji",
                    "chat-confirm",
                    "chat-edit",
                    "chat-delete",
                    "chat-reply",
                    "chat-thread-box",
                    "search",
                    "start",
                    "shared-lists",
                ];
                assert!(known.contains(&view) || view.starts_with("keymap:") || ["open:", "read-only:", "convert:", "link-sources:"].iter().any(|p| view.starts_with(p)), "[{}] view {view}", r.name);
            }
            if let Some(v) = k("vault") {
                assert!(root().join("docs/screenshots").join(v).is_dir(), "[{}] vault {v}", r.name);
            }
            let steps = k("steps").unwrap_or("").replace("{fixtures}", root().join("docs/screenshots/fixtures").to_str().unwrap());
            let parsed = parse(&steps).unwrap_or_else(|e| panic!("[{}] steps: {e}", r.name));
            for s in parsed {
                if let Step::Drop(_, paths) = s {
                    for p in paths {
                        assert!(p.is_file(), "[{}] drops {}", r.name, p.display());
                    }
                }
            }
        }
    }

    // spec: DEV-007
    #[test]
    fn dev_007_the_recipes_cover_the_screens_the_new_layout_needs() {
        let recipes = recipes();
        let steps_of = |n: &str| recipes.iter().find(|r| r.name == n).unwrap_or_else(|| panic!("no recipe {n}")).keys.get("steps").cloned().unwrap_or_default();
        // a split right sidebar (LAY-009) needs a drag, a pinned tab (NAV-016) a right click, an open mail a key and a wait
        assert!(steps_of("sidebar-split").starts_with("drag:"));
        assert!(steps_of("tab-pinned-menu").contains("rclick:"));
        assert!(steps_of("mail-view").contains("waitfor:") && steps_of("mail-view").contains("key:Enter"));
        assert!(recipes.iter().any(|r| r.name == "keybindings"));
    }

    // spec: DEV-007
    #[test]
    fn dev_007_the_docs_show_no_picture_that_has_no_recipe() {
        let names: std::collections::BTreeSet<String> = recipes().into_iter().map(|r| r.name).collect();
        for doc in ["README.md", "docs/FEATURES.md", "docs/IMPLEMENTATION.md"] {
            let text = std::fs::read_to_string(root().join(doc)).unwrap();
            for part in text.split("screenshots/").skip(1) {
                if let Some((name, _)) = part.split_once(".webp") {
                    if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                        assert!(names.contains(name), "{doc} shows screenshots/{name}.webp, which has no recipe");
                    }
                }
            }
        }
    }

    // spec: BUILD-007
    #[test]
    fn build_007_a_drop_step_takes_files_and_a_place() {
        let one = |p: &str| vec![PathBuf::from(p)];
        assert_eq!(parse("drop:/tmp/a.png").unwrap(), vec![Step::Drop(None, one("/tmp/a.png"))]);
        assert_eq!(parse("drop:C:\\x\\a.png").unwrap(), vec![Step::Drop(None, one("C:\\x\\a.png"))]);
        assert_eq!(parse("drop:10,20.5:/tmp/a b.md").unwrap(), vec![Step::Drop(Some(Target::At(10.0, 20.5)), one("/tmp/a b.md"))]);
        assert_eq!(parse("drop:@Welcome#2:/a;;/b c").unwrap(), vec![Step::Drop(Some(Target::Label("Welcome".into(), 2)), vec![PathBuf::from("/a"), PathBuf::from("/b c")])]);
        assert!(parse("drop:").is_err() && parse("drop:1,2:").is_err());
    }

    // spec: DEV-019
    #[test]
    fn dev_019_every_clip_has_a_recipe_and_every_recipe_a_clip_that_its_guide_note_embeds() {
        let clips = clips();
        let mut names: Vec<&str> = clips.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        let mut unique = names.clone();
        unique.dedup();
        assert_eq!(names, unique, "a clip name twice");
        assert!(clips.len() >= 3, "the guide shows at least three clips");

        let files: std::collections::BTreeSet<String> = std::fs::read_dir(root().join("docs/userguide/z_media/clips")).unwrap().filter_map(|e| e.ok()?.file_name().to_str().map(str::to_string)).collect();
        let wanted: std::collections::BTreeSet<String> = clips.iter().map(|r| format!("{}.webm", r.name)).collect();
        assert_eq!(files.difference(&wanted).collect::<Vec<_>>(), Vec::<&String>::new(), "a clip without a recipe");
        assert_eq!(wanted.difference(&files).collect::<Vec<_>>(), Vec::<&String>::new(), "a recipe whose clip is missing (run docs/screenshots/regen-clips.sh <name>)");

        for r in &clips {
            let note = r.keys.get("note").unwrap_or_else(|| panic!("[{}] says no guide note that embeds it", r.name));
            let text = std::fs::read_to_string(root().join("docs/userguide").join(format!("{note}.md"))).unwrap_or_else(|e| panic!("[{}]: guide note {note}: {e}", r.name));
            assert!(text.contains(&format!("![[{}.webm]]", r.name)), "[{}]: the guide note {note} does not embed ![[{}.webm]]", r.name, r.name);
            let size = std::fs::metadata(root().join("docs/userguide/z_media/clips").join(format!("{}.webm", r.name))).unwrap().len();
            assert!(size < 1_000_000, "[{}] is {size} bytes: a clip is short and small", r.name);
        }
    }

    // spec: DEV-019
    #[test]
    fn dev_019_every_clip_recipe_parses_and_its_script_ends() {
        for r in clips() {
            let k = |key: &str| r.keys.get(key).map(String::as_str);
            if let Some(size) = k("size") {
                assert!(crate::parse_size(size).is_some(), "[{}] size {size}", r.name);
            }
            if let Some(v) = k("vault") {
                assert!(root().join("docs/screenshots").join(v).is_dir(), "[{}] vault {v}", r.name);
            }
            let steps = parse(k("steps").unwrap_or("")).unwrap_or_else(|e| panic!("[{}] steps: {e}", r.name));
            assert!(!steps.is_empty(), "[{}] has no steps: a clip shows something happening", r.name);
            // a clip is at most a minute of 30 frames per second, a step every 6 frames
            let frames: u32 = 30 + steps.iter().map(|s| if let Step::Wait(n) = s { 6 * (n + 1) } else { 6 }).sum::<u32>();
            assert!(frames < 20 * crate::recorder::FPS, "[{}] is {frames} frames long: a clip is a few seconds", r.name);
        }
    }

    // spec: DEV-019
    #[test]
    fn dev_019_the_regen_scripts_name_the_clips_and_the_recorder() {
        let regen = std::fs::read_to_string(root().join("docs/screenshots/regen.sh")).unwrap();
        assert!(regen.contains("--clips") && regen.contains("--record") && regen.contains("clips.conf"));
        let wrapper = std::fs::read_to_string(root().join("docs/screenshots/regen-clips.sh")).unwrap();
        assert!(wrapper.contains("regen.sh\" --clips"), "{wrapper}");
        // the command lists the recipe names without a display (needs bash and ffmpeg, which regen.sh checks for)
        if cfg!(unix) && crate::recorder::probe(crate::recorder::FFMPEG).is_ok() {
            let out = std::process::Command::new("bash").arg(root().join("docs/screenshots/regen-clips.sh")).arg("--list").output().unwrap();
            let listed: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect();
            let names: Vec<String> = clips().into_iter().map(|r| r.name).collect();
            assert_eq!(listed, names, "{}", String::from_utf8_lossy(&out.stderr));
        } else {
            eprintln!("skipping: bash or ffmpeg is missing");
        }
    }

    /// The recipes of the review videos (`videos.conf`, DEV-145): the keys of a clip, but no guide note, and what the video shows.
    fn videos() -> Vec<Recipe> {
        recipes_of("videos.conf", &["size", "view", "steps", "vault", "env", "title", "feature", "spec", "limit", "overlay", "fence", "stacks", "config", "secrets", "addons"])
    }

    /// The frames a recording of `steps` takes at the pace the script sets: a slot per step, the characters typed, the glides.
    fn paced_frames(steps: &[Step]) -> u32 {
        use pace::Pace;
        let (mut step, mut typing, mut glide, mut pointer) = (pace::DEFAULT_STEP, pace::DEFAULT_TYPE, pace::DEFAULT_GLIDE, false);
        let mut frames = 30;
        for s in steps {
            frames += step;
            match s {
                Step::Pace(Pace::Step, n) => step = *n,
                Step::Pace(Pace::Type, n) => typing = *n,
                Step::Pace(Pace::Glide, n) => glide = *n,
                Step::Pointer(on) => pointer = *on,
                Step::Wait(n) => frames += step * n.saturating_sub(1),
                Step::Type(t) => frames += typing * t.chars().count() as u32,
                Step::Move(_) | Step::Click(..) | Step::Down(_) | Step::Up(_) | Step::DoubleClick(_) if pointer => frames += glide,
                _ => {}
            }
        }
        frames
    }

    // spec: DEV-145, DEV-174, DEV-222
    #[test]
    fn dev_145_every_review_recipe_parses_names_what_it_shows_and_fits_its_limit() {
        let videos = videos();
        let mut names: Vec<&str> = videos.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        let mut unique = names.clone();
        unique.dedup();
        assert_eq!(names, unique, "a video name twice");
        assert!(videos.len() >= 2, "the first recipes are there");
        let features = std::fs::read_to_string(root().join("docs/FEATURES.md")).unwrap();
        let specs: String = std::fs::read_dir(root().join("docs/spec")).unwrap().filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok()).collect();
        for r in &videos {
            let k = |key: &str| r.keys.get(key).map(String::as_str);
            assert!(k("title").is_some_and(|t| !t.is_empty()), "[{}] has no title", r.name);
            let feature = k("feature").unwrap_or_else(|| panic!("[{}] names no feature", r.name));
            assert!(features.lines().any(|l| l.trim_start_matches('#').trim() == feature && l.starts_with('#')), "[{}]: docs/FEATURES.md has no section {feature}", r.name);
            let rows: Vec<&str> = k("spec").unwrap_or_default().split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            assert!(!rows.is_empty(), "[{}] names no spec rows it shows", r.name);
            for id in rows {
                assert!(specs.contains(&format!("| {id} |")), "[{}]: no spec row {id}", r.name);
            }
            let (w, h) = k("size").and_then(|s| s.split_once('x')).map(|(w, h)| (w.parse::<u32>().unwrap(), h.parse::<u32>().unwrap())).unwrap_or((1920, 1080));
            assert!(crate::parse_size(k("size").unwrap_or("1920x1080")).is_some() && w <= 1920 && h <= 1080, "[{}] size", r.name);
            if let Some(v) = k("vault") {
                assert!(root().join("docs/screenshots").join(v).is_dir(), "[{}] vault {v}", r.name);
            }
            // the keys of the fence (DEV-222, DEV-174): the files are there, the add-ons are ids
            for key in ["config", "secrets"] {
                if let Some(f) = k(key) {
                    assert!(!f.starts_with('/') && !f.split('/').any(|p| p == ".."), "[{}] {key} {f}: below the fixtures only", r.name);
                    assert!(root().join("docs/screenshots/fixtures").join(f).is_file(), "[{}] {key} {f} is not a file", r.name);
                }
            }
            assert!(k("addons").unwrap_or_default().split_whitespace().all(|id| id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')), "[{}] addons", r.name);
            let steps = parse(k("steps").unwrap_or("")).unwrap_or_else(|e| panic!("[{}] steps: {e}", r.name));
            assert!(steps.iter().any(|s| matches!(s, Step::Say(t) if !t.is_empty())), "[{}] has no caption: a review video says what it shows", r.name);
            let limit: u32 = k("limit").map_or(crate::recorder::DEFAULT_LIMIT_SECS, |l| l.parse().unwrap_or_else(|_| panic!("[{}] limit {l}", r.name)));
            assert!((1..=crate::recorder::MAX_LIMIT_SECS).contains(&limit), "[{}] limit {limit}", r.name);
            let frames = paced_frames(&steps) + 30;
            assert!(frames <= limit * crate::recorder::FPS, "[{}] takes about {frames} frames, more than its limit of {limit} s", r.name);
        }
    }
}
