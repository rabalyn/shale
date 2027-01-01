//! The bytes a drawing writes for a given edit (DRAW-029): scripts of real pointer, key and panel events run on drawings with a
//! fixed random seed. After each part, what the drawing would write, what is on screen (the controls and the painted texts) and
//! what it asked the app to do are compared with a recorded text. Only the `updated` times, which are the clock's, are masked.
//! The recording was made before the editor was separated from the file format and is never made again for a change of the
//! code's structure. (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use eframe::egui::Modifiers;

const WRITTEN: &str = include_str!("../testdata/drawing-written.txt");

/// Elements and keys this editor knows nothing about, and texts with links.
const FOREIGN: &str = r##"{"type":"excalidraw","version":2,"source":"other","elements":[
{"id":"frame1","type":"frame","x":300,"y":150,"width":600,"height":400,"name":"Frame","strokeColor":"#bbbbbb","backgroundColor":"transparent","seed":11,"version":3,"versionNonce":4,"isDeleted":false,"customData":{"a":[1,2,3]}},
{"id":"emb1","type":"embeddable","x":950,"y":200,"width":200,"height":120,"seed":12,"version":1,"versionNonce":1,"isDeleted":false,"link":"https://example.org/page"},
{"id":"box1","type":"rectangle","x":400,"y":600,"width":160,"height":90,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"hachure","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":13,"version":1,"versionNonce":1,"isDeleted":false,"link":"[[Plan]]","locked":false,"index":"a3","somethingNew":{"x":true}},
{"id":"txt1","type":"text","x":700,"y":620,"width":140,"height":25,"text":"see [[Other note]]","originalText":"see [[Other note]]","fontSize":20,"fontFamily":1,"textAlign":"left","verticalAlign":"top","strokeColor":"#1e1e1e","backgroundColor":"transparent","seed":14,"version":1,"versionNonce":1,"isDeleted":false,"containerId":null,"lineHeight":1.25},
{"id":"gone","type":"ellipse","x":0,"y":0,"width":10,"height":10,"seed":15,"version":2,"versionNonce":2,"isDeleted":true}
],"appState":{"viewBackgroundColor":"#fafafa","gridSize":20,"unknownKey":"kept"},"files":{},"extraTopLevel":[true]}"##;

const CANVAS: &str = r##"{"nodes":[
{"id":"a","type":"text","text":"# Title\nsome [[Plan]] text","x":0,"y":0,"width":260,"height":120,"color":"1"},
{"id":"b","type":"file","file":"Other note.md","x":400,"y":0,"width":260,"height":120},
{"id":"c","type":"link","url":"https://example.org","x":0,"y":260,"width":260,"height":80},
{"id":"g","type":"group","label":"Group","x":-40,"y":-40,"width":760,"height":420}
],"edges":[{"id":"e","fromNode":"a","fromSide":"right","toNode":"b","toSide":"left","label":"goes"}]}"##;

/// `text` with every `"updated": <number>` (the time of the change) replaced.
fn masked(text: &str) -> String {
    const KEY: &str = "\"updated\": ";
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(KEY) {
        let after = &rest[at + KEY.len()..];
        out.push_str(&rest[..at + KEY.len()]);
        out.push('0');
        rest = after.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out.push_str(rest);
    out
}

/// The file text to compare: a compressed block of an `.excalidraw.md` file is written out as the JSON it holds (its `updated`
/// times would otherwise change its packed bytes), the rest of the file stays as written.
fn comparable(rel: &std::path::Path, text: &str) -> String {
    const FENCE: &str = "```compressed-json\n";
    let Some(at) = text.find(FENCE) else { return masked(text) };
    let body = at + FENCE.len();
    let end = body + text[body..].find("```").expect("a closing fence");
    let scene = Scene::from_file_text(rel, text).expect("readable");
    format!("{}{}\n{}", &text[..body], masked(&scene.to_json()), &text[end..])
}

/// `text` with each element block that is written a second time, byte for byte, replaced by its number in order of first
/// appearance: the text stays a full account of every byte and is a third of the size.
fn shortened(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let end = if lines[at] == "    {" { lines[at..].iter().position(|l| *l == "    }" || *l == "    },").map(|n| at + n) } else { None };
        let Some(end) = end else {
            out.push(lines[at].to_string());
            at += 1;
            continue;
        };
        let block = lines[at..=end].join("\n");
        match seen.get(&block) {
            Some(n) => out.push(format!("    @{n}")),
            None => {
                seen.insert(block.clone(), seen.len());
                out.push(block);
            }
        }
        at = end + 1;
    }
    out.join("\n")
}

/// Every number with more than three decimals rounded to three.
fn rounded(text: &str) -> String {
    let mut out = String::new();
    let mut number = String::new();
    let flush = |number: &mut String, out: &mut String| {
        match number.split_once('.') {
            Some((_, part)) if part.len() > 3 && number.parse::<f64>().is_ok() => out.push_str(&format!("{:.3}", number.parse::<f64>().unwrap_or(0.0))),
            _ => out.push_str(number),
        }
        number.clear();
    };
    for c in text.chars() {
        if c.is_ascii_digit() || c == '.' || (c == '-' && number.is_empty()) {
            number.push(c);
        } else {
            flush(&mut number, &mut out);
            out.push(c);
        }
    }
    flush(&mut number, &mut out);
    out
}

/// What a part of 1 is on a slider: by its track, for the control is as wide as the number it shows.
const SLIDER_SPAN: f32 = 115.0;

struct Script {
    h: H,
    d: DrawingDoc,
    written: String,
}

impl Script {
    fn new(name: &str, text: &str) -> Self {
        let mut h = H::new();
        let mut d = DrawingDoc::new(PathBuf::from(name), text);
        d.rng = Rng::new(7);
        h.settle(&mut d);
        Script { h, d, written: String::new() }
    }

    /// What is on screen and what was asked of the app.
    fn screen_state(&mut self) -> String {
        let controls: Vec<String> = self.d.ed.ui_rects.iter().map(|(k, r)| format!("{k}@{:.0},{:.0},{:.0},{:.0}", r.min.x, r.min.y, r.width(), r.height())).collect();
        let asked: Vec<String> = self
            .h
            .actions
            .drain(..)
            .map(|a| match a {
                DrawingAction::ConvertCanvas => "convert".to_string(),
                DrawingAction::Editor(crate::editor::EditorAction::OpenLink { target, heading, new_tab, .. }) => format!("open {target} {heading:?} {new_tab}"),
                DrawingAction::Editor(crate::editor::EditorAction::OpenUrl(url)) => format!("url {url}"),
                DrawingAction::Editor(_) => "other".to_string(),
            })
            .collect();
        format!("tool {:?} locked {} selected {} dirty {}\ncontrols {}\ntexts {}\nasked {}\n", self.d.ed.tool, self.d.ed.tool_locked, self.d.ed.selection.len(), self.d.dirty, controls.join(" "), self.h.texts.join(" | "), asked.join(", "))
    }

    fn record(&mut self, part: &str) {
        let text = match self.d.file_text() {
            Ok(t) => comparable(&self.d.rel, &t),
            Err(e) => format!("not written: {e}\nserved:\n{}", masked(&self.d.scene.to_json())),
        };
        let screen = self.screen_state();
        self.written.push_str(&format!("=== {part}\n{screen}{text}\n"));
    }

    fn key(&mut self, key: egui::Key, mods: Modifiers) {
        self.h.key(&mut self.d, key, mods);
        self.h.settle(&mut self.d);
    }

    /// A control that is not there is noted in the text (the test fails for it) and the script goes on, so one run shows all.
    fn click(&mut self, control: &str) {
        if !self.d.ed.ui_rects.iter().any(|r| r.0 == control) {
            self.written.push_str(&format!("!! no control {control}\n"));
            return;
        }
        self.h.click(&mut self.d, control);
        self.h.settle(&mut self.d);
    }

    fn type_text(&mut self, text: &str) {
        self.h.type_text(&mut self.d, text);
        self.h.settle(&mut self.d);
    }

    /// A click at the screen point.
    fn at(&mut self, x: f32, y: f32) {
        self.h.click_at(&mut self.d, Pos2::new(x, y));
        self.h.settle(&mut self.d);
    }

    fn double(&mut self, x: f32, y: f32) {
        self.h.double_click_at(&mut self.d, Pos2::new(x, y));
    }

    /// Drag between screen points.
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.h.drag(&mut self.d, Pos2::new(from.0, from.1), Pos2::new(to.0, to.1));
    }

    fn with(&mut self, mods: Modifiers, run: impl FnOnce(&mut Self)) {
        self.h.mods = mods;
        run(self);
        self.h.mods = Modifiers::NONE;
    }

    fn tool(&mut self, t: Tool) {
        self.click(&format!("tool:{t:?}"));
    }

    fn slider(&mut self, control: &str, part: f32) {
        if !self.d.ed.ui_rects.iter().any(|r| r.0 == control) {
            self.written.push_str(&format!("!! no control {control}\n"));
            return;
        }
        let r = H::rect(&self.d, control);
        self.at(r.min.x + 4.0 + SLIDER_SPAN * part, r.center().y);
    }

    /// Where the world point is on screen now.
    fn screen(&self, x: f64, y: f64) -> (f32, f32) {
        let p = H::screen(&self.d, Pos2::new(x as f32, y as f32));
        (p.x, p.y)
    }

    /// The screen point of the first or last point of the selected line.
    fn end(&mut self, start: bool) -> (f32, f32) {
        let Some(l) = self.d.scene.live().find(|e| self.d.ed.selection.contains(&e.id) && e.points.len() > 1).cloned() else {
            self.written.push_str("!! no selected line\n");
            return (0.0, 0.0);
        };
        let p = if start { l.points[0] } else { l.points[l.points.len() - 1] };
        self.screen(l.x + p[0], l.y + p[1])
    }

    /// Select, by a click, the `nth` element of `kind` on screen (a label or other bound text does not count).
    fn pick(&mut self, kind: &str, nth: usize) {
        let e = self.d.scene.live().filter(|e| e.kind == kind && !(e.kind == "text" && e.extra.get("containerId").is_some_and(|c| c.is_string()))).nth(nth).cloned();
        let Some(e) = e else {
            self.written.push_str(&format!("!! no {kind} {nth}\n"));
            return;
        };
        let (x, y) = match e.kind.as_str() {
            "line" | "arrow" => (e.x + (e.points[0][0] + e.points[1][0]) / 2.0, e.y + (e.points[0][1] + e.points[1][1]) / 2.0),
            "text" => (e.x + e.width / 2.0, e.y + e.height / 2.0),
            "freedraw" => (e.x + e.points[e.points.len() / 2][0], e.y + e.points[e.points.len() / 2][1]),
            "diamond" => (e.x + e.width / 4.0, e.y + e.height / 4.0),
            "ellipse" => (e.x + e.width / 2.0, e.y),
            _ => (e.x + e.width / 4.0, e.y),
        };
        let p = self.screen(x, y);
        self.at(p.0, p.1);
        if !self.d.ed.selection.contains(&e.id) {
            self.written.push_str(&format!("!! the click at {p:?} did not select the {kind} {nth}\n"));
        }
    }

    /// Drag the lower right resize handle of the selection by (dx, dy).
    fn resize(&mut self, dx: f32, dy: f32) {
        let Some(b) = self.d.selection_bounds() else {
            self.written.push_str("!! nothing to resize\n");
            return;
        };
        let c = self.screen(b.max.x as f64, b.max.y as f64);
        self.drag((c.0 + 4.0, c.1 + 4.0), (c.0 + 4.0 + dx, c.1 + 4.0 + dy));
    }
}

/// Create every kind of element, by drag and by click.
fn create(s: &mut Script) {
    use Modifiers as M;
    s.tool(Tool::Rectangle);
    s.drag((400.0, 200.0), (540.0, 290.0));
    s.tool(Tool::Diamond);
    s.with(M::SHIFT, |s| s.drag((700.0, 200.0), (800.0, 260.0)));
    s.key(egui::Key::O, M::NONE);
    s.drag((980.0, 200.0), (1140.0, 300.0));
    s.key(egui::Key::A, M::NONE);
    s.drag((540.0, 245.0), (700.0, 250.0));
    s.record("arrow snapped to two shapes");
    s.key(egui::Key::L, M::NONE);
    s.with(M::SHIFT, |s| s.drag((400.0, 420.0), (600.0, 450.0)));
    s.key(egui::Key::P, M::NONE);
    s.drag((700.0, 420.0), (820.0, 500.0));
    s.key(egui::Key::T, M::NONE);
    s.at(980.0, 440.0);
    s.type_text("free text");
    s.key(egui::Key::Escape, M::NONE);
    // a plain click drops a shape of the default size
    s.tool(Tool::Rectangle);
    s.at(470.0, 600.0);
    s.click("lock");
    s.tool(Tool::Ellipse);
    s.at(700.0, 600.0);
    s.at(900.0, 600.0);
    s.click("lock");
    s.tool(Tool::Arrow);
    s.at(1100.0, 600.0);
    s.tool(Tool::Draw);
    s.at(600.0, 760.0);
    s.tool(Tool::Hand);
    s.drag((900.0, 800.0), (900.0, 800.5));
    s.tool(Tool::Select);
    s.record("created");
}

/// Labels, moving and resizing.
fn edit(s: &mut Script) {
    use Modifiers as M;
    s.key(egui::Key::Escape, M::NONE);
    s.double(470.0, 245.0);
    s.type_text("Idea");
    s.record("label being typed");
    s.at(1250.0, 800.0);
    s.at(1060.0, 250.0);
    s.key(egui::Key::Enter, M::NONE);
    s.type_text("Note");
    s.key(egui::Key::Escape, M::NONE);
    s.double(620.0, 247.0);
    s.type_text("goes");
    s.tool(Tool::Select);
    s.double(1250.0, 800.0);
    s.type_text("on empty ground");
    s.key(egui::Key::Escape, M::NONE);
    s.key(egui::Key::Escape, M::NONE);
    s.drag((420.0, 210.0), (430.0, 320.0));
    s.record("labelled and one shape moved");
    s.at(1250.0, 900.0);
    s.drag((950.0, 150.0), (1200.0, 340.0));
    s.record("marquee");
    s.with(M::SHIFT, |s| s.at(470.0, 600.0));
    s.drag((470.0, 600.0), (480.0, 630.0));
    s.record("two moved");
    s.resize(60.0, 40.0);
    s.record("two resized");
    s.at(1250.0, 900.0);
    s.pick("ellipse", 2);
    s.resize(-30.0, 40.0);
    s.record("one resized");
    s.at(1250.0, 900.0);
    s.pick("freedraw", 0);
    s.resize(50.0, -20.0);
    s.record("scribble resized");
    s.at(1250.0, 900.0);
    s.pick("text", 0);
    s.resize(40.0, 25.0);
    s.record("text resized");
    s.at(1250.0, 900.0);
}

/// The ends of an arrow: moved free, attached and detached.
fn ends(s: &mut Script) {
    use Modifiers as M;
    s.key(egui::Key::Escape, M::NONE);
    s.pick("line", 0);
    let from = s.end(false);
    s.drag(from, (1060.0, 260.0));
    s.record("line end attached");
    let from = s.end(true);
    s.drag(from, (900.0, 800.0));
    s.record("line start moved free");
    let from = s.end(false);
    s.with(M::SHIFT, |s| s.drag(from, (1000.0, 700.0)));
    s.record("line end detached and locked to 45 degrees");
    let from = s.end(true);
    s.drag(from, (750.0, 210.0));
    s.record("line start attached");
    let (a, b) = (s.end(true), s.end(false));
    // grabbed a quarter along: a drag of the mark in the middle would add a point there (DRAW-066); the line moves by the same
    let grab = (a.0 + (b.0 - a.0) / 4.0, a.1 + (b.1 - a.1) / 4.0);
    s.drag(grab, (grab.0 + 30.0, grab.1 + 30.0));
    s.record("attached line moved");
}

/// Every control of the style panel.
fn style(s: &mut Script) {
    use Modifiers as M;
    let command = M::CTRL | M::COMMAND;
    s.key(egui::Key::Escape, M::NONE);
    s.key(egui::Key::A, command);
    s.record("all selected");
    for c in ["stroke:#e03131", "bg:#a5d8ff", "fill:Cross", "width:Extra", "rough:Wobbly", "corners:Sharp", "font:Code", "size:L"] {
        s.click(c);
    }
    s.record("all styled");
    for c in ["fill:Solid", "fill:Hatch", "width:Thin", "width:Bold", "rough:Neat", "rough:Sketchy", "corners:Round", "font:Normal", "font:Hand-drawn", "size:S", "size:XL", "size:M"] {
        s.click(c);
    }
    s.record("all styled again");
    s.key(egui::Key::Escape, M::NONE);
    s.pick("rectangle", 0);
    for c in ["textcolor:#1971c2", "labelbg:#ffec99", "align:Left", "align:Right", "align:Center", "stroke:#2f9e44", "bg:transparent", "bg:#b2f2bb", "fill:Solid"] {
        s.click(c);
    }
    s.slider("width-slider", 0.5);
    s.slider("opacity-slider", 0.4);
    s.click("pattern");
    s.click("pattern:Dashed");
    s.record("one shape styled");
    s.click("action:To back");
    s.record("to back");
    s.click("action:To front");
    s.click("action:Edit label");
    s.type_text("!");
    s.key(egui::Key::Escape, M::NONE);
    s.record("to front and label edited");
    s.click("action:Duplicate");
    s.record("duplicated by the button");
    s.click("action:Remove");
    s.record("removed by the button");
    s.key(egui::Key::Escape, M::NONE);
    s.pick("arrow", 1);
    s.click("start-head");
    s.click("start-head:Dot (filled)");
    s.click("end-head");
    s.click("end-head:Triangle (filled)");
    s.click("pattern");
    s.click("pattern:Dotted");
    s.record("line heads");
    // the choices of the panel are kept for the next element
    s.key(egui::Key::Escape, M::NONE);
    s.tool(Tool::Arrow);
    s.drag((900.0, 850.0), (1100.0, 900.0));
    s.key(egui::Key::Escape, M::NONE);
    s.tool(Tool::Rectangle);
    s.click("stroke:#9c36b5");
    s.click("bg:#ffc9c9");
    s.click("width:Thin");
    s.tool(Tool::Rectangle);
    s.drag((400.0, 850.0), (520.0, 950.0));
    s.key(egui::Key::Escape, M::NONE);
    s.tool(Tool::Text);
    s.click("textcolor:#f08c00");
    s.click("size:L");
    s.tool(Tool::Text);
    s.at(600.0, 880.0);
    s.type_text("styled text");
    s.key(egui::Key::Escape, M::NONE);
    s.record("new elements with the kept style");
    let free = s.d.scene.live().filter(|e| e.kind == "text" && !e.extra.get("containerId").is_some_and(|c| c.is_string())).count();
    let last = free.saturating_sub(1);
    s.pick("text", last);
    s.click("align:Center");
    s.click("labelbg:#eebefa");
    s.click("font:Code");
    s.record("free text styled");
}

/// Copies, order, groups, arrangement, erasing, deleting and undo.
fn arrange(s: &mut Script) {
    use Modifiers as M;
    let command = M::CTRL | M::COMMAND;
    s.key(egui::Key::Escape, M::NONE);
    s.drag((360.0, 150.0), (880.0, 380.0));
    s.key(egui::Key::D, command);
    s.record("duplicated");
    s.key(egui::Key::G, command);
    s.record("grouped");
    s.at(1250.0, 1000.0);
    let grouped = |e: &&Element| e.kind == "diamond" && e.extra.get("groupIds").and_then(|g| g.as_array()).is_some_and(|g| !g.is_empty());
    let at = s.d.scene.live().find(grouped).map(|e| (e.x + e.width / 2.0, e.y + e.height / 2.0));
    if at.is_none() {
        s.written.push_str("!! no grouped diamond\n");
    }
    let (x, y) = at.unwrap_or_default();
    let p = s.screen(x, y);
    s.at(p.0, p.1);
    s.record("group picked");
    s.double(p.0, p.1);
    s.record("group entered");
    // one level each (DRAW-069): the part, the group, the selection
    for _ in 0..3 {
        s.key(egui::Key::Escape, M::NONE);
    }
    s.at(p.0, p.1);
    s.resize(46.0, 26.0);
    s.record("group resized");
    s.key(egui::Key::D, command);
    s.key(egui::Key::G, command | M::SHIFT);
    s.record("group copied and ungrouped");
    s.key(egui::Key::Escape, M::NONE);
    s.click("spread");
    s.record("spread");
    s.click("pull");
    s.record("pulled");
    s.click("arrange");
    s.record("arranged");
    s.click("undo");
    s.record("undone");
    s.click("redo");
    s.key(egui::Key::Z, command);
    s.key(egui::Key::Z, command);
    s.key(egui::Key::Y, command);
    s.key(egui::Key::Z, command | M::SHIFT);
    s.record("undone and redone");
    s.tool(Tool::Eraser);
    s.drag((400.0, 650.0), (900.0, 450.0));
    s.record("erased by drag");
    let left = s.d.scene.live().find(|e| e.kind == "rectangle").map(|e| (e.x + e.width / 4.0, e.y));
    if left.is_none() {
        s.written.push_str("!! no rectangle to erase\n");
    }
    let (x, y) = left.unwrap_or_default();
    let q = s.screen(x, y);
    s.at(q.0, q.1);
    s.record("erased by click");
    s.key(egui::Key::V, M::NONE);
    s.drag((360.0, 150.0), (1300.0, 340.0));
    s.key(egui::Key::Delete, M::NONE);
    s.record("deleted");
    s.key(egui::Key::A, command);
    s.key(egui::Key::Backspace, M::NONE);
    s.record("all deleted");
}

/// Unknown elements and keys stay; links are followed and rewritten.
fn foreign(s: &mut Script) {
    use Modifiers as M;
    s.record("opened");
    let p = s.screen(402.0, 602.0);
    s.with(M::CTRL | M::COMMAND, |s| s.at(p.0, p.1));
    let mark = s.screen(560.0, 600.0);
    s.at(mark.0, mark.1);
    s.record("link followed");
    let p = s.screen(480.0, 645.0);
    s.at(p.0, p.1);
    s.drag(p, (p.0 + 40.0, p.1 + 30.0));
    s.click("stroke:#1971c2");
    s.click("action:To front");
    s.record("linked shape moved and styled");
    assert!(s.d.relink_text("Other note", "2026 Other note"));
    s.h.settle(&mut s.d);
    s.record("link rewritten");
    s.key(egui::Key::Escape, M::NONE);
    s.key(egui::Key::A, M::CTRL | M::COMMAND);
    s.key(egui::Key::D, M::CTRL | M::COMMAND);
    s.record("unknown elements copied");
    s.key(egui::Key::Delete, M::NONE);
    s.click("undo");
    s.record("deleted and brought back");
}

/// A canvas: shown, panned, links followed, never written.
fn canvas(s: &mut Script) {
    use Modifiers as M;
    s.record("canvas opened");
    s.drag((900.0, 900.0), (930.0, 940.0));
    s.key(egui::Key::A, M::CTRL | M::COMMAND);
    s.key(egui::Key::Delete, M::NONE);
    s.click("zoom-in");
    s.click("fit");
    let e = s.d.scene.live().find(|e| e.extra.get("link").is_some()).cloned().expect("a card with a link");
    let p = s.screen(e.x + e.width / 2.0, e.y + e.height - 6.0);
    s.at(p.0, p.1);
    s.click("convert");
    s.record("canvas used");
    let rel = std::path::Path::new("Board.canvas");
    let converted = crate::drawing::canvas::converted_file(rel, CANVAS).expect("converted");
    s.written.push_str(&format!("=== converted\n{}\n", comparable(std::path::Path::new("Board.excalidraw.md"), &converted)));
}

fn run() -> String {
    let mut s = Script::new("bytes.excalidraw", "");
    create(&mut s);
    edit(&mut s);
    ends(&mut s);
    style(&mut s);
    arrange(&mut s);
    let mut plugin = Script::new("Plan.excalidraw.md", include_str!("../testdata/plugin-drawing.excalidraw.md"));
    plugin.record("plugin file opened");
    plugin.tool(Tool::Rectangle);
    plugin.drag((600.0, 700.0), (760.0, 780.0));
    plugin.key(egui::Key::Enter, Modifiers::NONE);
    plugin.type_text("a label [[Plan]]");
    plugin.key(egui::Key::Escape, Modifiers::NONE);
    plugin.record("plugin file with a new labelled shape");
    plugin.tool(Tool::Text);
    plugin.at(900.0, 900.0);
    plugin.type_text("still typing");
    plugin.record("plugin file with an open text box");
    let mut other = Script::new("other.excalidraw", FOREIGN);
    foreign(&mut other);
    let mut cards = Script::new("Board.canvas", CANVAS);
    canvas(&mut cards);
    shortened(&[s.written, plugin.written, other.written, cards.written].concat())
}

// spec: DRAW-029
#[test]
fn draw_029_the_bytes_written_for_a_script_of_edits_are_the_recorded_ones() {
    let got = run();
    let missed: Vec<&str> = got.lines().filter(|l| l.starts_with("!!")).collect();
    // the recording was made on x86_64 Linux; elsewhere the last digits of a float may differ
    let exact = cfg!(all(target_os = "linux", target_arch = "x86_64"));
    let same = if exact { got == WRITTEN } else { rounded(&got) == rounded(WRITTEN) };
    if !same || !missed.is_empty() {
        // kept after the test, to compare with the recording
        let path = test_dir::TestDir::new("drawing-written").keep().join("drawing-written.txt");
        crate::fsutil::write_atomic(&path, got.as_bytes()).expect("the difference is written down");
        panic!("the written bytes differ from testdata/drawing-written.txt (script problems: {missed:?}); see {}", path.display());
    }
}
