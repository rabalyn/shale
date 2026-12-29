//! Callouts in the LaTeX export (TEX-068, #730): one `tcolorbox` style for each built-in type and the attendee list,
//! written once in the preamble of every set, with the fixed print palette of ADR-0044 and the
//! icon of the type (EDIT-161) drawn as a TikZ path in its title.

use crate::callout::icons::{self, Seg};
use crate::callout::{palette, Kind};
use crate::thesis::Lang;
use eframe::egui::Color32;
use std::fmt::Write;

/// The name of the box of a type, which is also the end of the names of its colours and icon: the English name of the
/// built-in type it is drawn as, in lower case (a custom type is the type of its icon).
pub fn name(kind: Kind) -> String {
    // a carousel is drawn as a note (EDIT-158): it has no box of its own
    let shape = match kind.shape() {
        Kind::Carousel => Kind::Note,
        k => k,
    };
    shape.label(Lang::En).to_lowercase()
}

/// The environment that draws a callout of `kind`: `\begin{shalecallwarning}{Title}`.
pub fn env(kind: Kind) -> String {
    format!("shalecall{}", name(kind))
}

fn rgb(c: Color32) -> String {
    format!("{},{},{}", c.r(), c.g(), c.b())
}

/// The path of the icon of `kind` as TikZ, on the grid of 24 by 24 of the shapes.
fn tikz_path(kind: Kind) -> String {
    let mut out = String::new();
    for seg in icons::segments(icons::path(kind)) {
        match seg {
            Seg::Move(x, y) => {
                let _ = write!(out, "({x},{y}) ");
            }
            Seg::Line(x, y) => {
                let _ = write!(out, "-- ({x},{y}) ");
            }
            Seg::Cubic([x1, y1, x2, y2, x, y]) => {
                let _ = write!(out, ".. controls ({x1},{y1}) and ({x2},{y2}) .. ({x},{y}) ");
            }
            Seg::Close => out.push_str("-- cycle "),
        }
    }
    out.trim_end().to_string()
}

/// The definitions of every type, for the preamble: its three colours, the command that draws its icon and the box. `breakable`:
/// a box that may break across pages, where a table may (as the one of code).
pub fn preamble(breakable: bool) -> String {
    let mut t = String::new();
    // a group block is drawn with the box of the attendee list (`Kind::shape`), so it has none of its own
    for kind in Kind::BUILTIN.into_iter().chain([Kind::Attendees]) {
        let (n, c) = (name(kind), palette::print(kind));
        let _ = writeln!(t, "\\definecolor{{shalecallbar{n}}}{{RGB}}{{{}}}\\definecolor{{shalecalltint{n}}}{{RGB}}{{{}}}\\definecolor{{shalecalltitle{n}}}{{RGB}}{{{}}}", rgb(c.bar), rgb(c.tint), rgb(c.title));
        // 24 units of the grid are 1.2 em; the baseline of the icon is 5 units above its bottom
        let _ = writeln!(
            t,
            "\\newcommand{{\\shalecallicon{n}}}{{\\begin{{tikzpicture}}[x=0.05em,y=-0.05em,line width=0.0875em,line cap=round,line join=round,baseline={{(0,19)}}]\\draw[color=shalecallbar{n}] {};\\end{{tikzpicture}}}}",
            tikz_path(kind)
        );
        let _ = writeln!(
            t,
            "\\newtcolorbox{{shalecall{n}}}[1]{{enhanced,{}colback=shalecalltint{n},colframe=shalecalltint{n},boxrule=0pt,arc=1pt,borderline west={{3pt}}{{0pt}}{{shalecallbar{n}}},colbacktitle=shalecalltint{n},coltitle=shalecalltitle{n},fonttitle=\\bfseries,toptitle=0.2em,bottomtitle=0.1em,left=0.9em,right=0.6em,top=0.4em,bottom=0.4em,before skip=\\medskipamount,after skip=\\medskipamount,title={{\\shalecallicon{n}\\hspace{{0.4em}}#1}}}}",
            if breakable { "breakable," } else { "" }
        );
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    // spec: TEX-068, EDIT-467
    #[test]
    fn tex_068_each_command_and_box_is_defined_once_and_every_type_has_its_box() {
        crate::callout::custom::set(&[crate::callout::custom::CustomType { name: "idea".into(), colour: "#e0a030".into(), icon: "tip".into(), ..Default::default() }]);
        let t = preamble(true);
        let mut defined: HashMap<&str, usize> = HashMap::new();
        for start in ["\\newcommand{", "\\newtcolorbox{"] {
            for part in t.split(start).skip(1) {
                *defined.entry(part.split('}').next().unwrap_or_default()).or_default() += 1;
            }
        }
        assert!(defined.iter().all(|(_, n)| *n == 1), "{defined:?}");
        for kind in Kind::BUILTIN.into_iter().chain([Kind::Attendees, Kind::Group, Kind::Carousel, Kind::Custom(0)]) {
            assert!(defined.contains_key(env(kind).as_str()), "{kind:?}: {}", env(kind));
        }
        assert_eq!(palette::print(Kind::Group).bar, palette::print(Kind::Attendees).bar);
        crate::callout::custom::set(&[]);
    }
}
