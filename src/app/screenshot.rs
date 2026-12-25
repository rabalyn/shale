//! Screenshot mode (`--screenshot`) and recording mode (`--record`, DEV-019): the state of the run that
//! draws some frames, saves a picture or a clip and exits.

use super::ShaleApp;
use crate::recorder::{self, Recorder};
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// The frame the recording starts at: a beat before the first script step (frame 30).
const RECORD_FROM: u32 = 24;
/// The frames the clip goes on after the last script step: the end state is shown for a second.
const RECORD_TAIL: u32 = 30;

/// What the callbacks of the frame captures share with the app.
#[derive(Default)]
pub(super) struct RecState {
    recorder: Option<Recorder>,
    error: Option<String>,
    /// the captures that have arrived
    arrived: u32,
}

impl RecState {
    /// One captured frame goes to the clip at `path`; the first one starts the encoder, when the window has the
    /// size `asked` for (`--size`): a window that the display made smaller is no take of that size (DEV-019).
    fn take_frame(&mut self, asked: Option<[usize; 2]>, path: &Path, size: [usize; 2], rgba: &[u8]) {
        self.arrived += 1;
        if self.error.is_some() {
            return;
        }
        let pushed = match self.recorder.as_mut() {
            Some(r) => r.push(size, rgba),
            None => match asked.filter(|want| *want != size) {
                Some([w, h]) => Err(format!("the window is {}x{}, --size asked for {w}x{h}", size[0], size[1])),
                None => Recorder::start(recorder::FFMPEG, path, size).and_then(|mut r| {
                    let pushed = r.push(size, rgba);
                    self.recorder = Some(r);
                    pushed
                }),
            },
        };
        if let Err(e) = pushed {
            self.error = Some(e);
        }
    }
}

/// The state of a `--screenshot` or `--record` run: where the picture or clip goes, and whether it was
/// asked for and saved.
pub(super) struct ScreenshotRun {
    /// where the picture (or, with the extension `.webm`, the clip) goes (none: a normal run)
    pub(super) path: Option<PathBuf>,
    pub(super) requested: bool,
    pub(super) done: Arc<AtomicBool>,
    /// recording: what the captures share, and how many were asked for
    rec: Arc<Mutex<RecState>>,
    asked: u32,
    /// `--result`: where the report of the script goes (DEV-083)
    pub(super) result: Option<PathBuf>,
    /// a check failed: the frame the picture of the failure was asked for, and whether it is saved (DEV-082)
    failed_at: Option<u32>,
    failed_done: Arc<AtomicBool>,
    /// the frames a recording may have asked for (`--record-limit`, DEV-144)
    max_frames: u32,
    /// the size a clip must have, in pixels (`--size`); none: the window's own
    pub(super) size: Option<[usize; 2]>,
}

impl ScreenshotRun {
    pub(super) fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            requested: false,
            done: Arc::new(AtomicBool::new(false)),
            rec: Arc::default(),
            asked: 0,
            result: None,
            failed_at: None,
            failed_done: Arc::new(AtomicBool::new(false)),
            max_frames: recorder::DEFAULT_LIMIT_SECS * recorder::FPS,
            size: None,
        }
    }

    /// The longest a recording may be, in seconds (`--record-limit`).
    pub(super) fn set_limit_seconds(&mut self, seconds: u32) {
        self.max_frames = seconds.clamp(1, recorder::MAX_LIMIT_SECS) * recorder::FPS;
    }

    /// A screenshot or recording is being made (the text cursor then stays steady).
    pub(super) fn active(&self) -> bool {
        self.path.is_some()
    }

    pub(super) fn recording(&self) -> bool {
        self.path.as_deref().is_some_and(recorder::is_clip)
    }
}

/// The PNG of a `--screenshot` picture from its `w`×`h` sRGB RGBA pixels: lossless and small, because
/// every version of a guide picture stays in the history (DEV-007): RGB when every pixel is opaque,
/// and the encoder's default compression instead of the image crate's fast default.
pub(super) fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};
    if rgba.len() as u64 != u64::from(w) * u64::from(h) * 4 {
        return Err(format!("{} bytes are not {w}x{h} RGBA pixels", rgba.len()));
    }
    let (pixels4, _) = rgba.as_chunks::<4>();
    let opaque = pixels4.iter().all(|p| p[3] == 255);
    let rgb: Vec<u8>;
    let (pixels, kind) = if opaque {
        rgb = pixels4.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        (&rgb[..], ExtendedColorType::Rgb8)
    } else {
        (rgba, ExtendedColorType::Rgba8)
    };
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Default, FilterType::Adaptive).write_image(pixels, w, h, kind).map_err(|e| e.to_string())?;
    Ok(png)
}

/// Where the picture of a failed run goes: `<stem of the output>-failed.png` beside the output (DEV-082).
pub(super) fn failed_picture(out: &Path) -> PathBuf {
    let stem = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "shale".into());
    out.with_file_name(format!("{stem}-failed.png"))
}

/// Save a captured window as a PNG at `path` (the folder is made); a failure is only said.
pub(super) fn save_png(img: &egui::ColorImage, path: &Path) {
    let [w, h] = img.size;
    let mut bytes = Vec::with_capacity(w * h * 4);
    for p in &img.pixels {
        bytes.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let saved = encode_png(w as u32, h as u32, &bytes).and_then(|png| crate::fsutil::write_atomic_follow(path, &png).map_err(|e| e.to_string()));
    if let Err(e) = saved {
        eprintln!("could not save screenshot: {e}");
    }
}

/// A clip that cannot be finished ends the run with exit code 1.
fn failed(message: &str) -> ! {
    eprintln!("record: {message}");
    std::process::exit(1);
}

impl ShaleApp {
    /// One frame of a `--record` run: capture it while the script runs, and when it has ended and the
    /// last captures have arrived, finish the clip and close the window.
    pub(super) fn record_tick(&mut self, ui: &Ui, path: PathBuf) {
        let broken = self.shot.rec.lock().unwrap_or_else(|e| e.into_inner()).error.take();
        if let Some(e) = broken {
            self.run_failed(&format!("record: {e}"));
            return;
        }
        {
            let mut s = self.shot.rec.lock().unwrap_or_else(|e| e.into_inner());
            if self.shot.requested && s.arrived == self.shot.asked && !self.shot.done.load(std::sync::atomic::Ordering::SeqCst) {
                match s.recorder.take().map(Recorder::finish) {
                    Some(Ok(frames)) => eprintln!("record: {} frames ({:.1} s) to {}", frames, f64::from(frames) / f64::from(recorder::FPS), path.display()),
                    Some(Err(e)) => failed(&e),
                    None => failed("no frame was captured"),
                }
                self.shot.done.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let ended = self.script.finished() && self.frames >= self.script.last_frame.max(30) + RECORD_TAIL;
        if ended && !self.shot.requested {
            self.shot.requested = true;
            self.write_report();
        }
        if self.shot.requested {
            return;
        }
        if self.shot.asked >= self.shot.max_frames {
            self.run_failed(&format!("record: the script did not end within {} frames ({} s; --record-limit allows up to {} s)", self.shot.max_frames, self.shot.max_frames / recorder::FPS, recorder::MAX_LIMIT_SECS));
            return;
        }
        if self.frames < RECORD_FROM {
            return;
        }
        self.shot.asked += 1;
        let (shared, size) = (self.shot.rec.clone(), self.shot.size);
        ui.ctx().request_screenshot(move |img| {
            let mut bytes = Vec::with_capacity(img.size[0] * img.size[1] * 4);
            for p in &img.pixels {
                bytes.extend_from_slice(&p.to_srgba_unmultiplied());
            }
            shared.lock().unwrap_or_else(|e| e.into_inner()).take_frame(size, &path, img.size, &bytes);
        });
    }

    /// The run cannot go on, at no step of the script: say why, write the report, and leave the picture of the
    /// window and the exit code 1 to `failed_tick` (DEV-082).
    pub(super) fn run_failed(&mut self, message: &str) {
        eprintln!("{message}");
        self.script.steps.clear();
        self.script.report.fail_run(message.to_string());
        self.script.exit_code = 1;
        self.write_report();
    }

    /// Write the report of the script to the `--result` file, if one was asked for (DEV-083); a file
    /// that cannot be written ends the run with exit code 1.
    pub(super) fn write_report(&mut self) {
        self.script.report.close();
        let Some(path) = &self.shot.result else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = crate::fsutil::write_atomic_follow(path, self.script.report.to_json().as_bytes()) {
            eprintln!("shale: could not write the result {}: {e}", path.display());
            std::process::exit(1);
        }
    }

    /// One frame after the run failed (DEV-082): save the picture of the window as it is, beside the
    /// output, then end the run with its exit code. A clip in the making is dropped.
    pub(super) fn failed_tick(&mut self, ui: &Ui, out: &Path) {
        let asked = *self.shot.failed_at.get_or_insert(self.frames);
        if asked == self.frames {
            {
                let mut s = self.shot.rec.lock().unwrap_or_else(|e| e.into_inner());
                s.recorder = None;
                s.error = Some("the run failed".into());
            }
            let (target, done) = (failed_picture(out), self.shot.failed_done.clone());
            ui.ctx().request_screenshot(move |img| {
                save_png(&img, &target);
                done.store(true, std::sync::atomic::Ordering::SeqCst);
            });
        }
        // (the picture is a frame or two away; a window that never draws again must not hold the run)
        if self.shot.failed_done.load(std::sync::atomic::Ordering::SeqCst) || self.frames > asked + 120 {
            std::process::exit(self.script.exit_code);
        }
    }

    /// The picture or clip of this run is complete when the window may close.
    pub(super) fn send_close_when_done(&self, ui: &Ui) {
        if self.shot.done.load(std::sync::atomic::Ordering::SeqCst) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{encode_png, failed_picture, RecState, ScreenshotRun};
    use crate::recorder;
    use std::path::Path;

    // spec: DEV-082
    #[test]
    fn dev_082_the_picture_of_a_failure_is_named_after_the_output() {
        assert_eq!(failed_picture(&Path::new("out").join("shot.png")), Path::new("out").join("shot-failed.png"));
        assert_eq!(failed_picture(Path::new("clip.webm")), Path::new("clip-failed.png"));
    }

    /// A made-up screen: flat panels, a gradient and a few lines of "text" (sharp, many colours).
    fn screen(w: u32, h: u32, alpha: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let text = y % 16 < 10 && (x * 7 + y * 3) % 11 < 4 && x > w / 4;
                let rgb = if text {
                    [20, 20, 30]
                } else if x < w / 4 {
                    [40, 44, 52]
                } else {
                    [250, 250, (200 + y % 50) as u8]
                };
                px.extend_from_slice(&[rgb[0], rgb[1], rgb[2], alpha(x, y)]);
            }
        }
        px
    }

    fn fast_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_raw(w, h, rgba.to_vec()).unwrap().write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.into_inner()
    }

    // spec: DEV-007
    #[test]
    fn dev_007_an_opaque_screenshot_is_a_small_lossless_rgb_png() {
        let (w, h) = (320, 200);
        let rgba = screen(w, h, |_, _| 255);
        let png = encode_png(w, h, &rgba).unwrap();
        let back = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
        assert_eq!(back.color(), image::ColorType::Rgb8, "an opaque picture needs no alpha channel");
        assert_eq!(back.to_rgba8().into_raw(), rgba, "the pixels come back unchanged");
        let fast = fast_png(w, h, &rgba);
        assert!(png.len() * 10 < fast.len() * 9, "at least 10% smaller than the fast RGBA encoding: {} vs {}", png.len(), fast.len());
        assert_eq!(encode_png(w, h, &rgba).unwrap(), png, "two runs give the same bytes");
    }

    // spec: DEV-007
    #[test]
    fn dev_007_a_translucent_screenshot_keeps_its_alpha() {
        let (w, h) = (64, 40);
        let rgba = screen(w, h, |x, _| if x == 3 { 128 } else { 255 });
        let back = image::load_from_memory(&encode_png(w, h, &rgba).unwrap()).unwrap();
        assert_eq!(back.color(), image::ColorType::Rgba8);
        assert_eq!(back.to_rgba8().into_raw(), rgba);
        assert!(encode_png(w, h, &rgba[4..]).is_err(), "too few pixels for the size is an error, not a broken file");
    }

    // spec: DEV-144
    #[test]
    fn dev_144_a_recording_may_last_a_minute_unless_the_limit_says_more_and_never_more_than_half_an_hour() {
        let mut run = ScreenshotRun::new(None);
        assert_eq!(run.max_frames, 60 * recorder::FPS);
        run.set_limit_seconds(600);
        assert_eq!(run.max_frames, 600 * recorder::FPS);
        run.set_limit_seconds(100_000);
        assert_eq!(run.max_frames, 1800 * recorder::FPS);
        run.set_limit_seconds(0);
        assert_eq!(run.max_frames, recorder::FPS, "at least a second");
    }

    // spec: DEV-019, DEV-145
    #[test]
    fn dev_019_a_window_of_another_size_than_asked_for_makes_no_clip() {
        let dir = test_dir::TestDir::new("rec-size");
        let clip = dir.join("take.webm");
        let mut s = RecState::default();
        s.take_frame(Some([1920, 1080]), &clip, [1280, 1024], &vec![0; 1280 * 1024 * 4]);
        assert_eq!(s.error.as_deref(), Some("the window is 1280x1024, --size asked for 1920x1080"));
        assert!(s.recorder.is_none() && !clip.exists(), "no encoder is started");
        assert_eq!(s.arrived, 1, "the frame has arrived all the same");
    }
}
