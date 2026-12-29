//! The system `ffmpeg` and `ffprobe` (MEDIA-009, MEDIA-010): where they are, the argument lists
//! for what the video player asks of them, and the child process that is killed and reaped when
//! it is let go. They are run like git (SYNC-001): an argument list, no shell, stdin closed,
//! stderr captured. Shale links no video library (ADR-0015), so without these programs a video
//! is opened by the system's player instead.

use crate::sandbox::policies::MediaRun;
use crate::sandbox::Policy;
use eframe::egui;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

/// The widest picture the player asks ffmpeg for.
pub const MAX_WIDTH: u32 = 1280;
/// The tallest picture the player asks ffmpeg for.
pub const MAX_HEIGHT: u32 = 720;
/// Frames per second the player shows at most.
pub const MAX_FPS: f64 = 30.0;
/// How much of ffmpeg's last words are kept for messages.
const TAIL_BYTES: usize = 2000;

/// What the user is told when the programs are missing.
pub const MISSING_HELP: &str = "ffmpeg is not installed, so videos open in your system's video player. Install it (Linux: your package manager, `apt install ffmpeg`; macOS: `brew install ffmpeg`; Windows: `winget install ffmpeg`; or https://ffmpeg.org/download.html) and open the note again.";

/// The two programs, as paths to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

/// What `ffprobe` says about a video file.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// Length in seconds, when the file says.
    pub duration: Option<f64>,
    /// The size as it is shown (turned by the rotation the file asks for).
    pub width: u32,
    pub height: u32,
    /// Frames per second of the picture.
    pub fps: f64,
    pub has_audio: bool,
}

impl Info {
    /// The frame rate the player asks for: the file's, but not above `MAX_FPS`.
    pub fn play_fps(&self) -> f64 {
        self.fps.clamp(1.0, MAX_FPS)
    }

    /// The size of the pictures ffmpeg is asked for.
    pub fn picture_size(&self) -> (u32, u32) {
        fit_size(self.width, self.height)
    }
}

/// `w` x `h` scaled down to fit `MAX_WIDTH` x `MAX_HEIGHT`, never up, and made even (the
/// pixel formats want it).
pub fn fit_size(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w.max(2) as f64, h.max(2) as f64);
    let k = (MAX_WIDTH as f64 / w).min(MAX_HEIGHT as f64 / h).min(1.0);
    let even = |v: f64| (((v * k).round() as u32) & !1).max(2);
    (even(w), even(h))
}

/// `ffmpeg` and `ffprobe` of this machine, if both are there.
pub fn locate() -> Option<Tools> {
    locate_in(&crate::program::search_dirs(&[]))
}

pub fn locate_in(dirs: &[PathBuf]) -> Option<Tools> {
    Some(Tools { ffmpeg: crate::program::find_in("ffmpeg", dirs)?, ffprobe: crate::program::find_in("ffprobe", dirs)? })
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// The words every ffmpeg run starts with: quiet, no questions, no keyboard.
fn base() -> Vec<OsString> {
    os(&["-hide_banner", "-loglevel", "error", "-nostdin"])
}

/// `ffprobe` asked for the streams' kind, size, rotation and frame rate and the file's length, as JSON.
pub fn probe_args(file: &Path) -> Vec<OsString> {
    probe_args_with(file, PROBE_ENTRIES)
}

const PROBE_ENTRIES: &str = "stream=codec_type,width,height,avg_frame_rate,r_frame_rate:stream_side_data=rotation:stream_tags=rotate:format=duration";
/// For an ffprobe that does not know the section `stream_side_data` (4.x, as on Ubuntu 22.04) and
/// refuses the whole list: those versions give the rotation as the stream tag `rotate` (#299).
const PROBE_ENTRIES_OLD: &str = "stream=codec_type,width,height,avg_frame_rate,r_frame_rate:stream_tags=rotate:format=duration";

/// Only the file itself may be read: a file of a post comes from a stranger (SEC-028), and a
/// clip that names other files or addresses inside itself is not followed.
const LOCAL_ONLY: [&str; 2] = ["-protocol_whitelist", "file"];

/// The container a file starts like, as the name of ffmpeg's demuxer for `-f`, None when it starts like none that
/// is known. With `-f` ffmpeg does not guess from the content, so a playlist or a script that carries a sound's
/// name is not read as one (SEC-028).
pub fn sniff_format(head: &[u8]) -> Option<&'static str> {
    let at = |i: usize, w: &[u8]| head.len() >= i + w.len() && &head[i..i + w.len()] == w;
    if at(0, b"RIFF") && at(8, b"WAVE") {
        return Some("wav");
    }
    if at(0, b"RIFF") && at(8, b"AVI ") {
        return Some("avi");
    }
    if at(0, b"OggS") {
        return Some("ogg");
    }
    if at(0, b"fLaC") {
        return Some("flac");
    }
    if at(0, b"ID3") {
        return Some("mp3");
    }
    if at(4, b"ftyp") {
        return Some("mov");
    }
    if at(0, &[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some("matroska");
    }
    if at(0, b"FORM") && at(8, b"AIFF") {
        return Some("aiff");
    }
    if at(0, &[0, 0, 1, 0xBA]) {
        return Some("mpeg");
    }
    if head.len() >= 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0 {
        // an MPEG audio frame; the layer bits 00 are an ADTS header (AAC)
        return Some(if head[1] & 0x06 == 0 { "aac" } else { "mp3" });
    }
    None
}

/// Text that makes ffmpeg read other files or addresses: a playlist, a file list, a stream description.
fn is_listing(head: &[u8]) -> bool {
    let t = String::from_utf8_lossy(&head[..head.len().min(64)]).trim_start_matches('\u{feff}').trim_start().to_ascii_lowercase();
    ["#extm3u", "ffconcat", "<?xml", "<mpd", "v=0", "ffmetadata", "[playlist]", "file '"].iter().any(|p| t.starts_with(p))
}

/// The first bytes of `file`, empty when it cannot be read.
fn head_of(file: &Path) -> Vec<u8> {
    let mut b = vec![0u8; 64];
    let n = crate::fsutil::open_read(file).and_then(|mut f| f.read(&mut b)).unwrap_or(0);
    b.truncate(n);
    b
}

/// Whether `file` may be handed to ffmpeg: it is not a list of other things to read.
fn check_input(file: &Path) -> Result<(), String> {
    if is_listing(&head_of(file)) {
        return Err("This file is a list of other files or addresses, not a sound or a video.".into());
    }
    Ok(())
}

/// The input of every run (SEC-028): only the file itself is read (`LOCAL_ONLY`), as the container it starts like
/// when that is known (`-f`), then `-i` and the file.
fn input(a: &mut Vec<OsString>, file: &Path) {
    a.extend(os(&LOCAL_ONLY));
    if let Some(f) = sniff_format(&head_of(file)) {
        a.extend(os(&["-f", f]));
    }
    a.push("-i".into());
    a.push(file.into());
}

/// `ffprobe` asked whether a file has a sound and how long it is, as JSON (MEDIA-026).
pub fn audio_probe_args(file: &Path) -> Vec<OsString> {
    let mut a = os(&["-v", "error", "-show_entries", "stream=codec_type:format=duration", "-of", "json"]);
    input(&mut a, file);
    a
}

/// Read what `ffprobe` printed (see `audio_probe_args`): the length when it says, an error when
/// the file has no sound.
pub fn parse_audio_probe(json: &str) -> Result<Option<f64>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "ffprobe did not understand the file".to_string())?;
    if !v["streams"].as_array().is_some_and(|s| s.iter().any(|s| s["codec_type"].as_str() == Some("audio"))) {
        return Err("There is no sound in this file.".into());
    }
    Ok(v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).filter(|d| d.is_finite() && *d > 0.0))
}

fn probe_args_with(file: &Path, entries: &str) -> Vec<OsString> {
    let mut a = os(&["-v", "error", "-show_entries", entries, "-of", "json"]);
    input(&mut a, file);
    a
}

/// The first picture of the file as a PNG on stdout, scaled to `w` x `h`.
pub fn thumbnail_args(file: &Path, w: u32, h: u32) -> Vec<OsString> {
    let mut a = base();
    a.extend(os(&["-ss", "0"]));
    input(&mut a, file);
    a.extend(os(&["-an", "-sn", "-dn", "-frames:v", "1", "-vf"]));
    a.push(format!("scale={w}:{h}").into());
    a.extend(os(&["-f", "image2pipe", "-c:v", "png", "-"]));
    a
}

/// The pictures from `start` seconds on, as raw RGBA frames of `w` x `h` at a steady `fps` on stdout.
pub fn video_args(file: &Path, start: f64, w: u32, h: u32, fps: f64) -> Vec<OsString> {
    let mut a = base();
    a.push("-ss".into());
    a.push(format!("{:.3}", start.max(0.0)).into());
    input(&mut a, file);
    a.extend(os(&["-an", "-sn", "-dn", "-vf"]));
    a.push(format!("fps={fps:.3},scale={w}:{h}").into());
    a.extend(os(&["-pix_fmt", "rgba", "-f", "rawvideo", "-"]));
    a
}

/// The sound from `start` seconds on, as f32 little-endian samples in `channels` and at `rate` on stdout.
pub fn audio_args(file: &Path, start: f64, rate: u32, channels: usize) -> Vec<OsString> {
    let mut a = base();
    a.push("-ss".into());
    a.push(format!("{:.3}", start.max(0.0)).into());
    input(&mut a, file);
    a.extend(os(&["-vn", "-sn", "-dn", "-ac"]));
    a.push(channels.to_string().into());
    a.push("-ar".into());
    a.push(rate.to_string().into());
    a.extend(os(&["-f", "f32le", "-acodec", "pcm_f32le", "-"]));
    a
}

/// `30000/1001` as a number; None for `0/0` and nonsense.
fn fraction(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/').unwrap_or((s, "1"));
    let (n, d): (f64, f64) = (n.trim().parse().ok()?, d.trim().parse().ok()?);
    (d != 0.0 && n > 0.0 && (n / d).is_finite()).then_some(n / d)
}

/// Read what `ffprobe` printed (see `probe_args`).
pub fn parse_probe(json: &str) -> Result<Info, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "ffprobe did not understand the file".to_string())?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let kind = |s: &serde_json::Value| s["codec_type"].as_str().unwrap_or("").to_string();
    let video = streams.iter().find(|s| kind(s) == "video" && s["width"].as_u64().unwrap_or(0) > 0).ok_or("There is no picture in this file.")?;
    let (mut width, mut height) = (video["width"].as_u64().unwrap_or(0) as u32, video["height"].as_u64().unwrap_or(0) as u32);
    let rotation = video["side_data_list"].as_array().and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64())).or_else(|| video["tags"]["rotate"].as_str().and_then(|r| r.trim().parse::<f64>().ok())).unwrap_or(0.0);
    if (rotation.rem_euclid(180.0) - 90.0).abs() < 1.0 {
        std::mem::swap(&mut width, &mut height);
    }
    let fps = video["avg_frame_rate"].as_str().and_then(fraction).or_else(|| video["r_frame_rate"].as_str().and_then(fraction)).filter(|f| *f <= 240.0).unwrap_or(30.0);
    let duration = v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).filter(|d| d.is_finite() && *d > 0.0);
    Ok(Info { duration, width, height, fps, has_audio: streams.iter().any(|s| kind(s) == "audio") })
}

impl Tools {
    /// The command for `program` on the one file `input`: it reads that file and the system and writes nothing (SEC-060).
    fn command(program: &Path, input: &Path, args: &[OsString], run: MediaRun) -> Command {
        Self::command_with(program, &crate::sandbox::policies::media(program, input, run), args)
    }

    /// The command for `program` under `policy`, with the pipes of every run.
    fn command_with(program: &Path, policy: &Policy, args: &[OsString]) -> Command {
        let mut c = crate::program::confined(program, policy);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    /// Run to the end and return stdout; the error is a sentence with ffmpeg's last words.
    fn capture(program: &Path, input: &Path, args: &[OsString], run: MediaRun) -> Result<Vec<u8>, String> {
        Self::capture_with(program, &crate::sandbox::policies::media(program, input, run), args, run)
    }

    /// [`Self::capture`] under the given policy (a test gives a budget that a small program exceeds).
    fn capture_with(program: &Path, policy: &Policy, args: &[OsString], run: MediaRun) -> Result<Vec<u8>, String> {
        let mut cmd = Self::command_with(program, policy, args);
        let started = crate::program::spawn(&mut cmd).map_err(|e| format!("{} could not be started: {e}", program.display()))?;
        let o = started.wait_with_output().map_err(|e| format!("{} could not be read: {e}", program.display()))?;
        if o.status.success() {
            Ok(o.stdout)
        } else {
            let stderr = String::from_utf8_lossy(&o.stderr);
            Err(limit_reason(&o.status, &stderr, run).unwrap_or_else(|| last_words(&stderr)))
        }
    }

    /// Length, size, frame rate and sound of a video file.
    pub fn probe(&self, file: &Path) -> Result<Info, String> {
        check_input(file)?;
        let out = match Self::capture(&self.ffprobe, file, &probe_args(file), MediaRun::Probe) {
            // an older ffprobe refuses the entry list itself, before it looks at the file (#299)
            Err(e) if e.contains("'show_entries'") => Self::capture(&self.ffprobe, file, &probe_args_with(file, PROBE_ENTRIES_OLD), MediaRun::Probe),
            r => r,
        }
        .map_err(|e| if e.contains("could not be started") { e } else { "The file is damaged or not a video that ffmpeg can read.".to_string() })?;
        parse_probe(&String::from_utf8_lossy(&out))
    }

    /// The length of a sound file that ffmpeg can read (None when it does not say); an error when
    /// ffprobe cannot read the file or it has no sound (MEDIA-026).
    pub fn audio_length(&self, file: &Path) -> Result<Option<f64>, String> {
        check_input(file)?;
        parse_audio_probe(&String::from_utf8_lossy(&Self::capture(&self.ffprobe, file, &audio_probe_args(file), MediaRun::Probe)?))
    }

    /// The first frame of the file, at the size the player will show.
    pub fn thumbnail(&self, file: &Path, info: &Info) -> Result<egui::ColorImage, String> {
        check_input(file)?;
        let (w, h) = info.picture_size();
        let png = Self::capture(&self.ffmpeg, file, &thumbnail_args(file, w, h), MediaRun::Thumbnail)?;
        super::cover::decode(&png).ok_or_else(|| "The first picture of the video can't be read.".to_string())
    }

    /// Start ffmpeg on the frames from `start` seconds.
    pub fn frames(&self, file: &Path, start: f64, info: &Info) -> Result<Proc, String> {
        check_input(file)?;
        let (w, h) = info.picture_size();
        Proc::spawn(Self::command(&self.ffmpeg, file, &video_args(file, start, w, h, info.play_fps()), MediaRun::Playback), &self.ffmpeg, MediaRun::Playback)
    }

    /// Start ffmpeg on the sound from `start` seconds, in the output's rate and channel count.
    pub fn sound(&self, file: &Path, start: f64, rate: u32, channels: usize) -> Result<Proc, String> {
        check_input(file)?;
        Proc::spawn(Self::command(&self.ffmpeg, file, &audio_args(file, start, rate, channels), MediaRun::Playback), &self.ffmpeg, MediaRun::Playback)
    }
}

/// The last line ffmpeg said, as a sentence for the player.
fn last_words(stderr: &str) -> String {
    match stderr.lines().rev().find(|l| !l.trim().is_empty()) {
        Some(l) => format!("ffmpeg says: {}", l.trim()),
        None => "ffmpeg could not read the file.".into(),
    }
}

/// Why a run that a limit of its budget (MEDIA-032) stopped says so, in words for the person: `None` when the run did not end
/// that way. The CPU limit ends a run with `SIGKILL` (Linux: the soft and the hard limit are one) or `SIGXCPU` (macOS); a run
/// without a CPU budget (`Playback`) that is killed is not blamed on one. The address-space limit shows as ffmpeg's own
/// "Cannot allocate memory" (every system) or as the crash of a program that did not check an allocation. Windows ends a
/// run at the job's limits with an exit code and no signal, so there only the words of ffmpeg tell the memory.
fn limit_reason(status: &std::process::ExitStatus, stderr: &str, run: MediaRun) -> Option<String> {
    let budget = crate::sandbox::policies::media_budget(run);
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(status);
    #[cfg(not(unix))]
    let signal: Option<i32> = {
        let _ = status;
        None
    };
    limit_reason_of(signal, stderr, budget.cpu_secs.is_some(), budget.address_space.is_some())
}

/// [`limit_reason`] for the signal that ended the run, whether its budget has a CPU limit and an address-space limit.
fn limit_reason_of(signal: Option<i32>, stderr: &str, cpu_limit: bool, memory_limit: bool) -> Option<String> {
    let lower = stderr.to_lowercase();
    let out_of_memory = lower.contains("cannot allocate memory") || lower.contains("out of memory");
    #[cfg(unix)]
    let (cpu_signal, crash) = (signal.is_some_and(|s| s == libc::SIGXCPU || (s == libc::SIGKILL && cpu_limit)), signal.is_some_and(|s| [libc::SIGSEGV, libc::SIGABRT, libc::SIGBUS].contains(&s)));
    #[cfg(not(unix))]
    let (cpu_signal, crash) = (signal.is_some() && cpu_limit, false);
    if cpu_signal {
        Some("ffmpeg was stopped: it used more than its CPU time budget. The file may be damaged or too demanding.".into())
    } else if memory_limit && out_of_memory {
        Some("ffmpeg was stopped: it used more than its memory budget. The file may be damaged or too demanding.".into())
    } else if memory_limit && crash {
        Some("ffmpeg stopped: it crashed, possibly at its memory budget. The file may be damaged or too demanding.".into())
    } else {
        None
    }
}

/// A running ffmpeg. Dropping it kills the process and waits for it, so none is left behind.
pub struct Proc {
    child: Child,
    stdout: ChildStdout,
    tail: Arc<Mutex<String>>,
    run: MediaRun,
}

impl Proc {
    /// `program` is the program's name for the message: the command's own may be the sandbox's wrapper.
    fn spawn(mut cmd: Command, program: &Path, run: MediaRun) -> Result<Proc, String> {
        let program = program.display();
        let mut child = crate::program::spawn(&mut cmd).map_err(|e| format!("{program} could not be started: {e}"))?;
        let stdout = child.stdout.take().ok_or("ffmpeg has no output")?;
        let tail = Arc::new(Mutex::new(String::new()));
        if let Some(mut err) = child.stderr.take() {
            // read all the time, so ffmpeg never blocks on a full pipe; only the end is kept
            let keep = tail.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 1024];
                while let Ok(n) = err.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut t = keep.lock().unwrap_or_else(|e| e.into_inner());
                    t.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if t.len() > TAIL_BYTES {
                        let mut cut = t.len() - TAIL_BYTES;
                        while !t.is_char_boundary(cut) {
                            cut += 1;
                        }
                        t.drain(..cut);
                    }
                }
            });
        }
        Ok(Proc { child, stdout, tail, run })
    }

    pub fn stdout(&mut self) -> &mut ChildStdout {
        &mut self.stdout
    }

    #[cfg(all(test, unix))]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// What ffmpeg said last, as a sentence (after its output ended without any data).
    /// A budget that stopped it (MEDIA-032) is named instead.
    pub fn last_words(&mut self) -> String {
        // the process is ending: give the reader of its stderr a moment to catch up
        std::thread::sleep(std::time::Duration::from_millis(30));
        let tail = self.tail.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let reason = self.child.try_wait().ok().flatten().and_then(|status| limit_reason(&status, &tail, self.run));
        reason.unwrap_or_else(|| last_words(&tail))
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(a: &[OsString]) -> Vec<String> {
        a.iter().map(|s| s.to_string_lossy().into_owned()).collect()
    }

    // spec: SEC-028
    #[test]
    fn sec_028_a_file_is_read_as_the_container_it_starts_like_and_a_listing_is_refused() {
        let dir = test_dir::TestDir::new("ffmpeg-sniff");
        let wav = dir.join("a.mp3");
        std::fs::write(&wav, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
        let a = strs(&audio_probe_args(&wav));
        let at = a.iter().position(|s| s == "-i").unwrap();
        assert_eq!(a[at - 2..at], ["-f", "wav"], "the content decides, not the name: {a:?}");
        assert!(a.windows(2).any(|w| w == ["-protocol_whitelist", "file"]), "{a:?}");
        let list = dir.join("b.mp3");
        std::fs::write(&list, b"#EXTM3U\n#EXT-X-VERSION:3\n").unwrap();
        assert!(check_input(&list).is_err(), "a playlist is not a sound");
        assert!(check_input(&wav).is_ok());
        for (head, f) in [(&b"OggS"[..], "ogg"), (b"fLaC", "flac"), (b"ID3\x04", "mp3"), (b"\0\0\0\x20ftypM4A ", "mov"), (&[0xFF, 0xFB][..], "mp3"), (&[0xFF, 0xF1][..], "aac")] {
            assert_eq!(sniff_format(head), Some(f));
        }
        assert_eq!(sniff_format(b"hello"), None);
    }

    // spec: MEDIA-009
    // ffprobe 4.4 (Ubuntu 22.04) refuses the section stream_side_data with these words and exit 1;
    // the probe asks again without it and reads the video (#299)
    #[cfg(unix)]
    #[test]
    fn an_ffprobe_that_does_not_know_the_side_data_section_still_reads_the_video() {
        let Some(real) = locate() else {
            println!("skipping: ffmpeg and ffprobe are not installed");
            return;
        };
        let dir = test_dir::TestDir::new("old-ffprobe");
        let old = dir.join("ffprobe");
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in *stream_side_data*) echo \"No match for section 'stream_side_data'\" >&2; echo \"Failed to set value '...' for option 'show_entries': Invalid argument\" >&2; exit 1;; esac\nexec '{}' \"$@\"\n",
            real.ffprobe.display()
        );
        crate::test_exec::write_script(&old, &script);
        let tools = Tools { ffmpeg: real.ffmpeg.clone(), ffprobe: old };
        let clip = super::super::testdata::fixture("clip.mp4");
        let info = tools.probe(&clip).expect("read with the older entry list");
        assert_eq!(info, real.probe(&clip).unwrap(), "the same as with a newer ffprobe");
        // a missing file is still named as unreadable, not as a refused entry list
        assert_eq!(tools.probe(Path::new("/does/not/exist.mp4")).unwrap_err(), "The file is damaged or not a video that ffmpeg can read.");
    }

    // spec: MEDIA-026
    #[test]
    fn media_026_the_sound_probe_gives_the_length_and_refuses_a_file_without_sound() {
        let a = strs(&audio_probe_args(Path::new("x y.wav")));
        assert_eq!(a[a.len() - 2..], ["-i", "x y.wav"], "the file is one argument after -i");
        assert_eq!(parse_audio_probe(r#"{"streams":[{"codec_type":"audio"}],"format":{"duration":"24.8"}}"#), Ok(Some(24.8)));
        assert_eq!(parse_audio_probe(r#"{"streams":[{"codec_type":"audio"}],"format":{}}"#), Ok(None), "no length is not an error");
        assert_eq!(parse_audio_probe(r#"{"streams":[{"codec_type":"audio"}],"format":{"duration":"0.0"}}"#), Ok(None));
        assert!(parse_audio_probe(r#"{"streams":[{"codec_type":"video"}],"format":{"duration":"3"}}"#).unwrap_err().contains("no sound"));
        assert!(parse_audio_probe("{}").is_err());
        assert!(parse_audio_probe("nonsense").unwrap_err().contains("did not understand"));
    }

    // spec: MEDIA-026
    #[test]
    fn media_026_the_length_of_a_sound_file_comes_from_ffprobe_and_a_file_without_sound_is_refused() {
        let Some(tools) = locate() else {
            println!("skipping: ffmpeg and ffprobe are not installed");
            return;
        };
        let d = tools.audio_length(&crate::media::testdata::fixture("tone.opus")).unwrap().expect("a length");
        assert!((0.9..1.2).contains(&d), "{d}");
        assert!(tools.audio_length(&crate::media::testdata::fixture("clip-silent.mp4")).is_err(), "a video without sound");
        assert!(tools.audio_length(Path::new("/does/not/exist.wav")).is_err());
    }

    // spec: MEDIA-009, SEC-028
    #[test]
    fn the_arguments_are_a_list_with_the_file_after_dash_i_and_never_a_shell_line() {
        let odd = Path::new("/vault/my video; rm -rf $HOME `x`.mp4");
        for args in [probe_args(odd), thumbnail_args(odd, 640, 360), video_args(odd, 12.5, 640, 360, 25.0), audio_args(odd, 12.5, 48_000, 2)] {
            let a = strs(&args);
            let at = a.iter().position(|s| s == "-i").expect("-i");
            assert_eq!(a[at + 1], odd.to_string_lossy(), "the name is one argument, as it is");
            assert!(a[..at].windows(2).any(|w| w == ["-protocol_whitelist", "file"]), "only the file itself is read: {a:?}");
            assert_eq!(a.iter().filter(|s| s.contains("rm -rf")).count(), 1, "and only there");
        }
        let v = strs(&video_args(odd, 12.5, 640, 360, 29.97));
        assert!(v.windows(2).any(|w| w == ["-ss", "12.500"]), "{v:?}");
        assert!(v.iter().any(|s| s == "fps=29.970,scale=640:360"), "{v:?}");
        assert!(v.windows(2).any(|w| w == ["-f", "rawvideo"]) && v.contains(&"rgba".to_string()) && v.contains(&"-an".to_string()), "{v:?}");
        let a = strs(&audio_args(odd, 3.0, 44_100, 2));
        assert!(a.windows(2).any(|w| w == ["-ar", "44100"]) && a.windows(2).any(|w| w == ["-ac", "2"]) && a.windows(2).any(|w| w == ["-f", "f32le"]) && a.contains(&"-vn".to_string()), "{a:?}");
        let t = strs(&thumbnail_args(odd, 640, 360));
        assert!(t.windows(2).any(|w| w == ["-frames:v", "1"]) && t.windows(2).any(|w| w == ["-ss", "0"]), "{t:?}");
        assert_eq!(strs(&video_args(odd, -4.0, 2, 2, 25.0))[5], "0.000", "no start before the beginning");
        assert!(strs(&video_args(odd, 0.0, 2, 2, 25.0)).contains(&"-nostdin".to_string()));
    }

    // spec: MEDIA-009
    #[test]
    fn ffprobe_output_gives_length_size_rate_and_sound() {
        let json = r#"{"streams":[{"codec_type":"video","width":640,"height":360,"r_frame_rate":"30000/1001","avg_frame_rate":"30000/1001"},{"codec_type":"audio"}],"format":{"duration":"12.480000"}}"#;
        let i = parse_probe(json).unwrap();
        assert_eq!((i.width, i.height, i.has_audio, i.duration), (640, 360, true, Some(12.48)));
        assert!((i.fps - 29.97).abs() < 0.01);
        let silent = r#"{"streams":[{"codec_type":"video","width":320,"height":240,"avg_frame_rate":"0/0","r_frame_rate":"25/1"}],"format":{"duration":"N/A"}}"#;
        let i = parse_probe(silent).unwrap();
        assert_eq!((i.has_audio, i.duration, i.fps), (false, None, 25.0), "the other rate when the average is 0/0, no length when it says N/A");
        let nonsense = r#"{"streams":[{"codec_type":"video","width":320,"height":240}],"format":{}}"#;
        assert_eq!(parse_probe(nonsense).unwrap().fps, 30.0, "no rate: 30");
    }

    // spec: MEDIA-009
    #[test]
    fn a_phone_video_that_is_turned_is_shown_turned() {
        let side = r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"30/1","side_data_list":[{"side_data_type":"Display Matrix","rotation":-90}]}],"format":{"duration":"2"}}"#;
        let i = parse_probe(side).unwrap();
        assert_eq!((i.width, i.height), (1080, 1920));
        let tag = r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"30/1","tags":{"rotate":"270"}}],"format":{"duration":"2"}}"#;
        assert_eq!(parse_probe(tag).unwrap().width, 1080);
        let upside_down = r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"30/1","side_data_list":[{"rotation":180}]}],"format":{}}"#;
        assert_eq!(parse_probe(upside_down).unwrap().width, 1920, "180 degrees keeps the size");
    }

    // spec: MEDIA-009
    #[test]
    fn a_file_without_a_picture_or_not_json_is_an_error_with_a_sentence() {
        assert_eq!(parse_probe(r#"{"streams":[{"codec_type":"audio"}],"format":{}}"#).unwrap_err(), "There is no picture in this file.");
        assert!(parse_probe(r#"{}"#).is_err());
        assert!(parse_probe("this is not json").unwrap_err().contains("did not understand"));
    }

    // spec: MEDIA-009
    #[test]
    fn pictures_are_scaled_down_to_the_limits_never_up_and_stay_even() {
        assert_eq!(fit_size(1920, 1080), (1280, 720));
        assert_eq!(fit_size(3840, 2160), (1280, 720));
        assert_eq!(fit_size(640, 360), (640, 360), "small pictures stay as they are");
        assert_eq!(fit_size(1080, 1920), (404, 720), "a tall picture is held by the height");
        assert_eq!(fit_size(641, 361), (640, 360), "odd sizes are made even");
        assert_eq!(fit_size(0, 0), (2, 2));
        let i = Info { duration: None, width: 1920, height: 1080, fps: 60.0, has_audio: true };
        assert_eq!((i.play_fps(), i.picture_size()), (30.0, (1280, 720)), "60 frames a second are shown as 30");
    }

    // spec: MEDIA-010
    #[test]
    fn the_programs_are_found_in_a_folder_or_not_at_all() {
        let dir = test_dir::TestDir::new("ffmpeg-find");
        let ext = if cfg!(windows) { ".exe" } else { "" };
        assert_eq!(locate_in(&[dir.to_path_buf()]), None, "an empty folder has neither");
        std::fs::write(dir.join(format!("ffmpeg{ext}")), b"").unwrap();
        assert_eq!(locate_in(&[dir.to_path_buf()]), None, "ffmpeg without ffprobe is not enough");
        std::fs::write(dir.join(format!("ffprobe{ext}")), b"").unwrap();
        let t = locate_in(&[PathBuf::from("/does/not/exist"), dir.to_path_buf()]).unwrap();
        assert_eq!((t.ffmpeg, t.ffprobe), (dir.join(format!("ffmpeg{ext}")), dir.join(format!("ffprobe{ext}"))));
        assert!(MISSING_HELP.contains("ffmpeg.org") && MISSING_HELP.contains("brew install ffmpeg"));
    }

    // spec: MEDIA-009
    #[test]
    fn a_program_that_does_not_exist_is_an_error_not_a_panic() {
        let gone = Tools { ffmpeg: "/does/not/exist/ffmpeg".into(), ffprobe: "/does/not/exist/ffprobe".into() };
        assert!(gone.probe(Path::new("x.mp4")).unwrap_err().contains("could not be started"));
        assert!(gone.sound(Path::new("x.mp4"), 0.0, 48_000, 2).err().unwrap().contains("could not be started"));
    }

    #[test]
    fn last_words_are_the_last_line_or_a_plain_sentence() {
        assert_eq!(last_words("one\nMoov atom not found\n\n"), "ffmpeg says: Moov atom not found");
        assert_eq!(last_words(""), "ffmpeg could not read the file.");
    }

    // spec: MEDIA-009
    #[cfg(unix)]
    #[test]
    fn a_process_that_is_let_go_is_killed_and_reaped() {
        // a program that would run for a minute
        let mut c = Command::new("sleep");
        c.arg("60").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let p = Proc::spawn(c, Path::new("sleep"), MediaRun::Playback).unwrap();
        let pid = p.pid();
        let proc_dir = PathBuf::from(format!("/proc/{pid}"));
        if proc_dir.exists() {
            assert!(proc_dir.join("stat").exists(), "it runs");
        }
        drop(p);
        // reaped: not even a zombie is left
        assert!(!proc_dir.exists(), "the process {pid} is gone");
    }

    // spec: MEDIA-032
    #[cfg(unix)]
    #[test]
    fn media_032_the_signals_of_the_limits_and_the_words_of_a_failed_allocation_are_named_and_others_are_not() {
        let (xcpu, kill, segv) = (libc::SIGXCPU, libc::SIGKILL, libc::SIGSEGV);
        let cpu = |signal: i32, cpu_limit: bool| limit_reason_of(Some(signal), "", cpu_limit, true);
        assert!(cpu(xcpu, true).unwrap().contains("CPU time budget"), "macOS sends SIGXCPU");
        assert!(cpu(kill, true).unwrap().contains("CPU time budget"), "Linux kills a run at its CPU limit");
        assert_eq!(cpu(kill, false), None, "a playback has no CPU limit: a kill is not blamed on one");
        let memory = limit_reason_of(None, "[h264 @ 0x1] Cannot allocate memory\n", false, true).unwrap();
        assert!(memory.contains("memory budget"), "{memory}");
        let crash = limit_reason_of(Some(segv), "", false, true).unwrap();
        assert!(crash.contains("crashed, possibly at its memory budget"), "a crash under the address-space limit is not claimed for sure: {crash}");
        assert_eq!(limit_reason_of(Some(segv), "", false, false), None, "no memory limit, no blame on it");
        assert_eq!(limit_reason_of(None, "Moov atom not found", true, true), None, "an ordinary failure keeps ffmpeg's words");
        assert_eq!(limit_reason_of(Some(libc::SIGTERM), "", true, true), None, "another signal is not a limit");
    }

    // spec: MEDIA-032
    #[cfg(unix)]
    #[test]
    fn media_032_a_run_over_its_cpu_budget_ends_with_the_words_for_it() {
        let dir = test_dir::TestDir::new("media-cpu-budget");
        let input = dir.join("a.mp4");
        std::fs::write(&input, b"x").unwrap();
        let sh = Path::new("/bin/sh");
        let mut policy = crate::sandbox::policies::media(sh, &input, MediaRun::Probe);
        // the real budget is 10 s; a shell that only loops reaches one second at once, whatever the machine
        policy.budget.cpu_secs = Some(1);
        let args = [OsString::from("-c"), OsString::from("while :; do :; done")];
        let err = Tools::capture_with(sh, &policy, &args, MediaRun::Probe).unwrap_err();
        assert!(err.contains("CPU time budget"), "{err}");
        // the same shell under the budget ends with its own words, not with the budget's
        let args = [OsString::from("-c"), OsString::from("echo 'Moov atom not found' >&2; exit 1")];
        let err = Tools::capture_with(sh, &policy, &args, MediaRun::Probe).unwrap_err();
        assert_eq!(err, "ffmpeg says: Moov atom not found");
    }
}
