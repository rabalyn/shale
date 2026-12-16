//! A diagram of an add-on's file format in the LaTeX export (EXT-393): its page is a PNG next to the `.tex` and an `\includegraphics` of it, named by a digest of the page; a diagram that cannot be had
//! is a line and a warning, never a failed export; without the add-on the file is what it always was.

use super::writer_tests::doc_with;
use crate::diagram_embed::test_source::{FakeSource, Mode};
use crate::diagram_embed::{use_service, Service};
use crate::pdf::export::ExportOptions;

fn doc(text: &str) -> Result<super::writer::Document, String> {
    doc_with(text, "pub", &ExportOptions::for_note(), &[("author", "Ada")], &[("a.fake", b"abcd")])
}

// spec: EXT-393
#[test]
fn ext_393_a_diagram_is_a_png_next_to_the_tex_and_an_includegraphics_of_it_named_by_its_page() {
    let source = FakeSource::new();
    let own = Service::standard();
    own.set_source(Some(source.clone()));
    let _use = use_service(own);
    let d = doc("# T\n\n![[a.fake]]\n\n![[a.fake#Second|200]]\n\n![[a.fake]]\n").unwrap();
    let pictures: Vec<&(String, Vec<u8>)> = d.files.iter().filter(|(n, _)| n.starts_with("diagram-") && n.ends_with(".png")).collect();
    assert_eq!(pictures.len(), 2, "two pages, one file each: {:?}", d.files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert!(pictures.iter().all(|(_, bytes)| bytes.starts_with(b"\x89PNG")));
    for (name, _) in &pictures {
        assert!(d.tex.contains(&format!("keepaspectratio]{{{name}}}")), "{}", d.tex);
    }
    assert_eq!(d.tex.matches("\\includegraphics[width=").count(), 3, "{}", d.tex);
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!(source.fetched(), 2);
}

// spec: EXT-393
#[test]
fn ext_393_a_diagram_that_failed_is_a_line_and_a_warning_and_without_the_add_on_it_is_as_it_was() {
    let source = FakeSource::new();
    let own = Service::standard();
    own.set_source(Some(source.clone()));
    let _use = use_service(own);
    let d = doc("# T\n\n![[a.fake#Nope]]\n\nafter\n").unwrap();
    assert!(d.tex.contains("not shown: a.fake"), "{}", d.tex);
    assert!(d.tex.contains("after"));
    assert!(d.warnings.iter().any(|w| w.contains("The diagram a.fake is not in the export: There is no page named Nope.")), "{:?}", d.warnings);
    assert!(!d.files.iter().any(|(n, _)| n.starts_with("diagram-")));
    source.set(Mode::Absent);
    let plain = doc("# T\n\n![[a.fake]]\n").unwrap();
    assert!(plain.tex.contains("not in a PDF"), "any other file cannot be on paper: {}", plain.tex);
    assert!(!plain.files.iter().any(|(n, _)| n.starts_with("diagram-")));
}

// spec: EXT-393
#[test]
fn ext_393_a_diagram_with_a_picture_has_the_picture_in_the_png_of_the_work_folder() {
    let source = FakeSource::new();
    source.pictures.lock().unwrap().push(("pic.png".into(), shale_source_protocol::PictureMedia::Png, crate::media::png_bytes(&eframe::egui::ColorImage::new([4, 4], vec![eframe::egui::Color32::RED; 16])).unwrap()));
    let own = Service::standard();
    own.set_source(Some(source));
    let _use = use_service(own);
    let d = doc("# T\n\n![[a.fake]]\n").unwrap();
    let (_, bytes) = d.files.iter().find(|(n, _)| n.starts_with("diagram-") && n.ends_with(".png")).expect("the picture file");
    let img = image::load_from_memory(bytes).unwrap().to_rgba8();
    assert!(img.pixels().any(|p| p.0 == [255, 0, 0, 255]), "the red picture of the page is in it");
}
