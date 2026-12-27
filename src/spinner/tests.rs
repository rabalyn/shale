//! The spinner asks for few pictures (PERF-082, PERF-083, JOB-043): counted over a simulated minute on egui's clock, no elapsed time (DEV-130).

use super::Spinner;
use eframe::egui::{self, RawInput, Shape, Ui, ViewportId};
use std::path::Path;

/// The most frames one run may draw, so that a spinner that asks without a pause ends the test.
const MOST: usize = 5_000;

/// One frame: when it was drawn and how many dots it painted.
struct Picture {
    at: f64,
    dots: usize,
}

/// Run `draw` as the window does: a frame at 0, then one whenever the last frame asked for it, until `end` seconds. A frame that
/// is asked for at once comes 1/60 s later. `adjust` says what the window system reports.
fn run(end: f64, adjust: impl Fn(&mut RawInput), mut draw: impl FnMut(&mut Ui, f64)) -> Vec<Picture> {
    let ctx = egui::Context::default();
    let mut pictures = Vec::new();
    let mut at = 0.0;
    while at < end && pictures.len() < MOST {
        let mut raw = RawInput { time: Some(at), ..Default::default() };
        adjust(&mut raw);
        let mut out = ctx.run_ui(raw, |ui| draw(ui, at));
        out.textures_delta.clear();
        let dots = out.shapes.iter().filter(|s| matches!(s.shape, Shape::Circle(_))).count();
        pictures.push(Picture { at, dots });
        let delay = out.viewport_output[&ViewportId::ROOT].repaint_delay.as_secs_f64();
        at += delay.max(1.0 / 60.0);
    }
    pictures
}

fn between(pictures: &[Picture], from: f64, to: f64) -> usize {
    pictures.iter().filter(|p| p.at >= from && p.at < to).count()
}

fn spinners(n: usize) -> impl FnMut(&mut Ui, f64) {
    move |ui, _| {
        for _ in 0..n {
            ui.add(Spinner::new().size(14.0));
        }
    }
}

#[test]
fn perf_082_one_spinner_steps_four_times_a_second_and_after_ten_seconds_once() {
    let pictures = run(60.0, |_| {}, spinners(1));
    assert_eq!(between(&pictures, 2.0, 9.0), 7 * 4);
    assert_eq!(between(&pictures, 20.0, 60.0), 40);
    // the whole minute: a few of the first frames, 36 fast steps and 50 slow ones
    assert!(pictures.len() < 100, "{} pictures", pictures.len());
}

#[test]
fn perf_082_ten_spinners_ask_for_the_pictures_of_one() {
    let (one, ten) = (run(60.0, |_| {}, spinners(1)), run(60.0, |_| {}, spinners(10)));
    assert_eq!(ten.len(), one.len());
    assert_eq!(between(&ten, 2.0, 9.0), 7 * 4);
    assert!(ten.iter().filter(|p| p.at >= 2.0).all(|p| p.dots == 80));
}

#[test]
fn perf_082_spinners_that_start_at_different_times_step_together() {
    let pictures = run(
        8.0,
        |_| {},
        |ui, at| {
            ui.add(Spinner::new());
            if at >= 3.0 {
                ui.add(Spinner::new());
            }
        },
    );
    // the second one appears at its own second, between two steps; from then on both step at the quarters
    assert_eq!(between(&pictures, 5.0, 8.0), 3 * 4);
}

#[test]
fn perf_083_work_that_ends_within_a_second_shows_no_spinner() {
    let quick = run(
        2.0,
        |_| {},
        |ui, at| {
            if at < 0.9 {
                ui.add(Spinner::new());
            }
        },
    );
    assert!(quick.iter().all(|p| p.dots == 0));
    assert!(quick.len() <= 4, "{} pictures", quick.len());
    let slow = run(2.0, |_| {}, spinners(1));
    assert!(slow.iter().any(|p| p.dots == 8 && p.at >= 1.0 && p.at < 1.05));
}

#[test]
fn perf_083_work_that_starts_anew_waits_its_second_again() {
    let pictures = run(
        8.0,
        |_| {},
        |ui, at| {
            // gone for a while between 3 and 5 seconds
            if !(3.0..5.0).contains(&at) {
                ui.add(Spinner::new());
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        },
    );
    assert!(pictures.iter().filter(|p| p.at >= 5.0 && p.at < 5.9).all(|p| p.dots == 0));
}

#[test]
fn perf_082_a_window_that_is_not_focused_minimized_or_hidden_is_not_asked_to_draw() {
    type Case = (&'static str, fn(&mut RawInput));
    let cases: [Case; 3] =
        [("unfocused", |raw| raw.focused = false), ("minimized", |raw| raw.viewports.entry(ViewportId::ROOT).or_default().minimized = Some(true)), ("hidden", |raw| raw.viewports.entry(ViewportId::ROOT).or_default().occluded = Some(true))];
    for (name, adjust) in cases {
        let pictures = run(60.0, adjust, spinners(10));
        assert!(between(&pictures, 1.0, 60.0) == 0, "{name}: {}", pictures.len());
    }
}

#[test]
fn perf_082_a_spinner_scrolled_out_of_view_asks_for_nothing() {
    let pictures = run(
        60.0,
        |_| {},
        |ui, _| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(20_000.0);
                ui.add(Spinner::new());
            });
        },
    );
    assert_eq!(between(&pictures, 2.0, 60.0), 0);
}

#[test]
fn perf_084_the_indicator_of_background_work_asks_only_for_the_steps_of_its_spinner() {
    let busy = crate::busy::Busy::default();
    let _task = busy.begin(crate::busy::Key::new("test"), "Working…").expect("an idle key");
    let pictures = run(60.0, |_| {}, |ui, _| crate::busy::ui::indicator(ui.ctx(), &busy, egui::Pos2::new(600.0, 10.0)));
    assert_eq!(between(&pictures, 2.0, 9.0), 7 * 4);
    assert_eq!(between(&pictures, 20.0, 60.0), 40);
}

/// Every `.rs` file below `dir`.
fn sources(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a source folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn job_043_no_source_uses_egui_s_spinner_or_an_animated_progress_bar() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let own = src.join("spinner");
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(files.len() > 100);
    let mut found = Vec::new();
    for file in files.iter().filter(|f| !f.starts_with(&own) && **f != src.join("spinner.rs")) {
        let text = crate::fsutil::read_to_string(file).expect("a source file");
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
            let imported = line.trim_start().starts_with("use ") && line.contains("egui") && line.contains("Spinner");
            if imported || line.contains("egui::Spinner") || line.contains(".spinner()") || line.contains(".animate(true)") {
                found.push(format!("{}:{}", file.display(), n + 1));
            }
        }
    }
    assert!(found.is_empty(), "use crate::spinner::Spinner (#1674): {found:?}");
}
