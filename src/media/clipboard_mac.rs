//! The PNG picture on the macOS pasteboard (MEDIA-033): arboard reads only the TIFF one.

use eframe::egui::ColorImage;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};

/// The picture, when the pasteboard holds a PNG: `Some(Err(sentence))` for one that is too big or cannot be read.
pub fn png_picture() -> Option<Result<ColorImage, String>> {
    // SAFETY: the constant is a static string of AppKit
    let data = NSPasteboard::generalPasteboard().dataForType(unsafe { NSPasteboardTypePNG })?;
    Some(super::image_of_png(&data.to_vec()))
}
