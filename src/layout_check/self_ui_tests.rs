//! The check itself, on small frames made here: each kind of finding, and each thing that is none
//! (DEV-240).

use super::{findings, Kind};
use eframe::egui::{self, Color32, CornerRadius, Pos2, RawInput, Rect, Stroke, StrokeKind, Vec2};

const SCREEN: Vec2 = Vec2::new(400.0, 300.0);

/// The kinds found in one frame that `draw` paints.
fn kinds(draw: impl FnMut(&mut egui::Ui)) -> Vec<Kind> {
    kinds_in(draw, &[])
}

fn kinds_in(mut draw: impl FnMut(&mut egui::Ui), sideways: &[Rect]) -> Vec<Kind> {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    ctx.enable_accesskit();
    let screen = Rect::from_min_size(Pos2::ZERO, SCREEN);
    let mut frame = |time| {
        let raw = RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| draw(ui));
        });
        out.textures_delta.clear();
        out
    };
    frame(0.0);
    let out = frame(1.0);
    findings(&out, screen, sideways).into_iter().map(|f| f.kind).collect()
}

fn text(ui: &egui::Ui, at: Pos2, words: &str) {
    ui.painter().text(at, egui::Align2::LEFT_TOP, words, egui::FontId::proportional(14.0), Color32::WHITE);
}

// spec: DEV-240
#[test]
fn dev_240_a_text_cut_sideways_is_found_and_one_shortened_with_an_ellipsis_is_not() {
    let found = kinds(|ui| {
        let clip = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(40.0, 20.0));
        ui.painter().with_clip_rect(clip).text(clip.min, egui::Align2::LEFT_TOP, "a long line of words", egui::FontId::proportional(14.0), Color32::WHITE);
    });
    assert_eq!(found, [Kind::CutText]);
    let shortened = kinds(|ui| {
        ui.set_max_width(60.0);
        ui.add(egui::Label::new("a long line of words that does not fit").truncate());
    });
    assert_eq!(shortened, []);
}

// spec: DEV-240
#[test]
fn dev_240_texts_over_each_other_are_found_unless_hidden_or_an_imitated_bold() {
    let over = kinds(|ui| {
        text(ui, Pos2::new(20.0, 20.0), "one hint");
        text(ui, Pos2::new(30.0, 20.0), "another hint");
    });
    assert_eq!(over, [Kind::Overlap]);
    let bold = kinds(|ui| {
        text(ui, Pos2::new(20.0, 20.0), "bold");
        text(ui, Pos2::new(20.6, 20.0), "bold");
    });
    assert_eq!(bold, []);
    let dialog = kinds(|ui| {
        text(ui, Pos2::new(20.0, 20.0), "the page");
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(200.0, 60.0)), 0.0, Color32::BLACK);
        text(ui, Pos2::new(30.0, 20.0), "the dialog");
    });
    assert_eq!(dialog, []);
}

// spec: DEV-240
#[test]
fn dev_240_a_control_under_a_text_and_a_dot_over_a_text_are_found() {
    let control = kinds(|ui| {
        let at = ui.button("Show thread").rect;
        text(ui, Pos2::new(at.center().x, at.min.y + 2.0), "12 replies and some more words");
    });
    assert!(control.contains(&Kind::Overlap), "{control:?}");
    let dot = kinds(|ui| {
        text(ui, Pos2::new(20.0, 20.0), "No linked notes yet");
        ui.painter().circle_filled(Pos2::new(60.0, 28.0), 5.0, Color32::RED);
    });
    assert_eq!(dot, [Kind::Mark]);
    let badge = kinds(|ui| {
        ui.painter().circle_filled(Pos2::new(60.0, 60.0), 20.0, Color32::RED);
        text(ui, Pos2::new(56.0, 52.0), "3");
    });
    assert_eq!(badge, []);
}

// spec: DEV-240
#[test]
fn dev_240_a_popup_or_a_control_outside_the_window_is_found() {
    let popup = kinds(|ui| {
        let rect = Rect::from_min_size(Pos2::new(40.0, 250.0), Vec2::new(100.0, 120.0));
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("popup")));
        painter.rect(rect, CornerRadius::same(6), Color32::BLACK, Stroke::new(1.0, Color32::GRAY), StrokeKind::Inside);
    });
    assert_eq!(popup, [Kind::Outside]);
    let button = kinds(|ui| {
        let at = Rect::from_min_size(Pos2::new(380.0, 20.0), Vec2::new(60.0, 20.0));
        ui.put(at, egui::Button::new("Send"));
    });
    assert!(button.contains(&Kind::Outside), "{button:?}");
}

// spec: DEV-240
#[test]
fn dev_240_a_crowded_graph_and_a_sideways_scrolled_area_are_no_findings() {
    let graph = kinds(|ui| {
        for i in 0..14u8 {
            let at = Pos2::new(40.0 + 6.0 * f32::from(i), 60.0);
            ui.painter().circle_filled(at, 4.0, Color32::GRAY);
            text(ui, at, "a note");
        }
    });
    assert_eq!(graph, []);
    let cut = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(40.0, 20.0));
    let lanes = |ui: &mut egui::Ui| {
        ui.painter().with_clip_rect(cut).text(cut.min, egui::Align2::LEFT_TOP, "a long line of words", egui::FontId::proportional(14.0), Color32::WHITE);
    };
    assert_eq!(kinds(lanes), [Kind::CutText]);
    assert_eq!(kinds_in(lanes, &[cut]), []);
}
