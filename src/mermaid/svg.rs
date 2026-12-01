//! A diagram as an SVG file (MERM-012, MERM-014): the paint list written as a small, self-contained picture, by a
//! writer of its own (no dependency). The site export embeds the file as an image and the Typst export includes it.
//! Everything that came from the diagram goes through [`xml`]: text is element content, nothing of it is an attribute
//! or a link, and the file has no script, no `href`, no style sheet and no font to load (a viewer uses its own
//! sans-serif and monospace fonts; the fit of a label to its node is made with the metrics of Shale's PDF fonts, which
//! are close to them).

use super::export::fit_text;
use super::paint::{Align, Item, PaintList, Rgba, Stroke};
use crate::pdf::write::{text_width, FontKind};
use std::fmt::Write;

/// `s` as XML text or attribute content: the five characters of markup escaped and the characters XML cannot hold left out.
fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

fn num(v: f32) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

fn paint(attr: &str, c: Option<Rgba>) -> String {
    match c {
        Some(c) if c.alpha() > 0 => {
            let opacity = if c.alpha() < 255 { format!(" {attr}-opacity=\"{}\"", num(f32::from(c.alpha()) / 255.0)) } else { String::new() };
            format!(" {attr}=\"{}\"{opacity}", c.hex())
        }
        _ => format!(" {attr}=\"none\""),
    }
}

fn outline(s: Option<Stroke>) -> String {
    match s {
        Some(s) if s.color.alpha() > 0 && s.width > 0.0 => {
            let dash = s.dash.map(|[d, g]| format!(" stroke-dasharray=\"{} {}\"", num(d), num(g))).unwrap_or_default();
            format!("{} stroke-width=\"{}\" stroke-linejoin=\"round\"{dash}", paint("stroke", Some(s.color)), num(s.width))
        }
        _ => " stroke=\"none\"".to_string(),
    }
}

fn points(pts: &[[f32; 2]]) -> String {
    pts.iter().map(|p| format!("{},{}", num(p[0]), num(p[1]))).collect::<Vec<_>>().join(" ")
}

/// The file for `list`: its size in pixels, one element per item in drawing order.
pub fn write(list: &PaintList) -> String {
    let (w, h) = (list.width.max(1.0), list.height.max(1.0));
    let mut out = String::new();
    let _ = writeln!(out, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\" role=\"img\">", num(w), num(h), num(w), num(h));
    for item in &list.items {
        match item {
            Item::Rect { x, y, w, h, radius, fill, stroke } => {
                let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
                let rx = if r > 0.0 { format!(" rx=\"{}\"", num(r)) } else { String::new() };
                let _ = writeln!(out, "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{rx}{}{}/>", num(*x), num(*y), num(*w), num(*h), paint("fill", *fill), outline(*stroke));
            }
            Item::Ellipse { cx, cy, rx, ry, fill, stroke } => {
                let _ = writeln!(out, "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"{}{}/>", num(*cx), num(*cy), num(*rx), num(*ry), paint("fill", *fill), outline(*stroke));
            }
            Item::Polygon { points: pts, fill, stroke } => {
                let _ = writeln!(out, "<polygon points=\"{}\"{}{}/>", points(pts), paint("fill", *fill), outline(*stroke));
            }
            Item::Line { points: pts, stroke } => {
                let _ = writeln!(out, "<polyline points=\"{}\" fill=\"none\"{}/>", points(pts), outline(Some(*stroke)));
            }
            Item::Sector { cx, cy, r, start, end, fill, stroke } => {
                let at = |a: f32| (cx + r * a.cos(), cy + r * a.sin());
                let (a, b) = (at(*start), at(*end));
                // a full circle is two half arcs: one arc cannot start and end at the same point
                let sweep = end - start;
                let d = if sweep.abs() >= std::f32::consts::TAU - 1e-4 {
                    let m = at(start + std::f32::consts::PI);
                    format!("M {} {} A {r1} {r1} 0 1 1 {} {} A {r1} {r1} 0 1 1 {} {} Z", num(a.0), num(a.1), num(m.0), num(m.1), num(a.0), num(a.1), r1 = num(*r))
                } else {
                    let large = u8::from(sweep.abs() > std::f32::consts::PI);
                    let dir = u8::from(sweep > 0.0);
                    format!("M {} {} L {} {} A {r1} {r1} 0 {large} {dir} {} {} Z", num(*cx), num(*cy), num(a.0), num(a.1), num(b.0), num(b.1), r1 = num(*r))
                };
                let _ = writeln!(out, "<path d=\"{d}\"{}{}/>", paint("fill", *fill), outline(*stroke));
            }
            Item::Text { x, y, text, size, bold, italic, mono, color, align, clip } => {
                let kind = if *mono { FontKind::Mono } else { FontKind::Sans };
                let (shown, size) = fit_text(|s, sz| text_width(kind, sz, s), text, *size, *clip);
                let anchor = match align {
                    Align::Left => "start",
                    Align::Center => "middle",
                    Align::Right => "end",
                };
                let family = if *mono { "monospace" } else { "sans-serif" };
                let weight = if *bold { " font-weight=\"bold\"" } else { "" };
                let style = if *italic { " font-style=\"italic\"" } else { "" };
                let _ = writeln!(
                    out,
                    "<text x=\"{}\" y=\"{}\" font-family=\"{family}\" font-size=\"{}\"{weight}{style}{} text-anchor=\"{anchor}\" dominant-baseline=\"central\">{}</text>",
                    num(*x),
                    num(*y),
                    num(size),
                    paint("fill", Some(*color)),
                    xml(&shown)
                );
            }
        }
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
#[path = "svg_tests.rs"]
mod tests;
