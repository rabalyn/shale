//! `--replay <file.jsonl>` (DEV-147, #1261): the input of an event log, fed back into the window frame by frame.
//!
//! The reader is pure: [`parse`] turns the text of a `shale-events` version 1 file into a queue of egui events per frame, and
//! [`Replay::due`] hands out what belongs to the frame the window is in. Only `input` lines act. Every other kind (`ui`,
//! `state`, `step`, `check`, `vim`, `span`, ...) is read as text and dropped, so a log from outside can do no more than a
//! person at the keyboard could (the log is untrusted; DEV-147 allows it only in the fenced runs of the UI tests).

use eframe::egui;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;

/// The biggest log that is read (bytes).
const MAX_FILE: u64 = 64 * 1024 * 1024;

/// A pause between two inputs longer than this many frames (10 seconds of a recording) is cut to it, so a log whose frame
/// numbers are far apart cannot hold a run for hours.
const MAX_GAP: u32 = 300;

/// A text of `len` characters without content is at most this long (a log from outside cannot ask for a gigabyte of `x`).
const MAX_TEXT: usize = 100_000;

/// The input of a log, per frame, and where the run is in it.
#[derive(Debug, Default)]
pub struct Replay {
    /// (frame since the first input, events of that frame), in order
    frames: VecDeque<(u32, Vec<egui::Event>)>,
    /// the frame of the window in which the replay began
    start: Option<u32>,
    /// what the replay could not do exactly, for one line on stderr
    pub note: Option<String>,
}

impl Replay {
    /// No input is left to feed.
    pub fn is_done(&self) -> bool {
        self.frames.is_empty()
    }

    /// The events that belong to window frame `frame` (and to earlier ones that were skipped), in the order of the log. The
    /// first call is the first frame of the replay.
    pub fn due(&mut self, frame: u32) -> Vec<egui::Event> {
        let start = *self.start.get_or_insert(frame);
        let at = frame.saturating_sub(start);
        let mut out = Vec::new();
        while self.frames.front().is_some_and(|(f, _)| *f <= at) {
            if let Some((_, mut events)) = self.frames.pop_front() {
                out.append(&mut events);
            }
        }
        out
    }
}

/// Read the log at `path`. The errors say what is wrong, with the file named; nothing of the window has started yet.
pub fn load(path: &Path) -> Result<Replay, String> {
    let name = path.display().to_string();
    let meta = std::fs::metadata(path).map_err(|e| format!("--replay {name}: {e}"))?;
    if meta.len() > MAX_FILE {
        return Err(format!("--replay {name}: the file is bigger than {} MiB", MAX_FILE / (1024 * 1024)));
    }
    let text = crate::fsutil::read_to_string(path).map_err(|e| format!("--replay {name}: {e}"))?;
    parse(&text, &name, cfg!(target_os = "macos"))
}

/// The queue of `text`, the lines of a `shale-events` version 1 file called `name`. `mac`: the Command key of the system is `cmd`.
pub fn parse(text: &str, name: &str, mac: bool) -> Result<Replay, String> {
    let mut lines = text.lines().enumerate();
    let Some((_, first)) = lines.next() else { return Err(format!("{name}: the file is empty, not a shale-events log")) };
    let header: Value = serde_json::from_str(first).map_err(|_| format!("{name}:1: not a shale-events log (the first line is no JSON)"))?;
    if header.get("format").and_then(Value::as_str) != Some("shale-events") {
        return Err(format!("{name}:1: not a shale-events log (format is not \"shale-events\")"));
    }
    match header.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        other => return Err(format!("{name}:1: shale-events version {} is not supported (this Shale reads version 1)", other.map_or("?".to_string(), |v| v.to_string()))),
    }
    let content = header.get("content").and_then(Value::as_bool).unwrap_or(false);
    let mut inputs: Vec<(u32, Vec<egui::Event>)> = Vec::new();
    let (mut without_text, mut skipped) = (0usize, 0usize);
    for (i, line) in lines {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(line).map_err(|_| format!("{name}:{}: not JSON", i + 1))?;
        if v.get("kind").and_then(Value::as_str) != Some("input") {
            continue;
        }
        let f = v.get("f").and_then(Value::as_u64).and_then(|f| u32::try_from(f).ok());
        let (Some(f), Some(event)) = (f, input_event(&v, content, mac, &mut without_text)) else {
            skipped += 1;
            continue;
        };
        match inputs.last_mut() {
            Some((last, events)) if *last == f => events.push(event),
            _ => inputs.push((f, vec![event])),
        }
    }
    // frames in the order of the log, counted from the first input, long pauses cut
    inputs.sort_by_key(|(f, _)| *f);
    let mut frames: VecDeque<(u32, Vec<egui::Event>)> = VecDeque::new();
    let (mut at, mut prev) = (0u32, inputs.first().map_or(0, |(f, _)| *f));
    for (f, events) in inputs {
        at = at.saturating_add((f - prev).min(MAX_GAP));
        prev = f;
        match frames.back_mut() {
            Some((last, all)) if *last == at => all.extend(events),
            _ => frames.push_back((at, events)),
        }
    }
    let mut notes = Vec::new();
    if without_text > 0 {
        notes.push(format!("{without_text} typed or pasted texts have no content in the log: replayed as the same number of x"));
    }
    if skipped > 0 {
        notes.push(format!("{skipped} input lines were skipped (a key that is only called char, or one this Shale does not know)"));
    }
    let note = (!notes.is_empty()).then(|| notes.join("; "));
    Ok(Replay { frames, start: None, note })
}

/// The egui event of an `input` line, or `None` when it has none (a key called `char`, an unknown name, a line without its fields).
fn input_event(v: &Value, content: bool, mac: bool, without_text: &mut usize) -> Option<egui::Event> {
    let num = |k: &str| v.get(k).and_then(Value::as_f64);
    let flag = |k: &str| v.get(k).and_then(Value::as_bool);
    let pos = || Some(egui::pos2(num("x")? as f32, num("y")? as f32));
    // a text: its content when the log has it, else `len` times x
    let text = |without_text: &mut usize| -> Option<String> {
        if content {
            if let Some(t) = v.get("text").and_then(Value::as_str) {
                return Some(t.to_string());
            }
        }
        let len = usize::try_from(v.get("len")?.as_u64()?).ok()?.min(MAX_TEXT);
        *without_text += 1;
        Some("x".repeat(len))
    };
    Some(match v.get("what")?.as_str()? {
        "key" => {
            let key = egui::Key::from_name(v.get("key")?.as_str()?)?;
            egui::Event::Key { key, physical_key: Some(key), pressed: flag("pressed")?, repeat: flag("repeat").unwrap_or(false), modifiers: modifiers(v.get("mods").and_then(Value::as_str).unwrap_or(""), mac) }
        }
        "text" => egui::Event::Text(text(without_text)?),
        "paste" => egui::Event::Paste(text(without_text)?),
        "move" => egui::Event::PointerMoved(pos()?),
        "button" => {
            let button = match v.get("button")?.as_str()? {
                "primary" => egui::PointerButton::Primary,
                "secondary" => egui::PointerButton::Secondary,
                "middle" => egui::PointerButton::Middle,
                "extra1" => egui::PointerButton::Extra1,
                "extra2" => egui::PointerButton::Extra2,
                _ => return None,
            };
            egui::Event::PointerButton { pos: pos()?, button, pressed: flag("pressed")?, modifiers: egui::Modifiers::NONE }
        }
        "scroll" => {
            egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(num("dx")? as f32, num("dy")? as f32), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }
        }
        "focus" => egui::Event::WindowFocused(flag("focused")?),
        _ => return None,
    })
}

/// The modifiers of `ctrl+alt+shift+cmd` (a log's `mods`), as the keys of a script get them (`script::split_key`).
fn modifiers(mods: &str, mac: bool) -> egui::Modifiers {
    let mut m = egui::Modifiers::NONE;
    for word in mods.split('+') {
        match word {
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            "ctrl" => {
                m.ctrl = true;
                m.command |= !mac;
            }
            "cmd" => {
                m.mac_cmd = mac;
                m.ctrl |= !mac;
                m.command = true;
            }
            _ => {}
        }
    }
    m
}
