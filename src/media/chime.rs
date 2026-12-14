//! A short sound that is played once, with no player in the window: the end of a phase of the
//! focus timer (FOCUS-009). The sound is a chime Shale makes itself, or an audio file of the
//! person's, decoded the way the players decode (`decode`) and played through the same output
//! (`output`); both run on a thread of their own, so the window never waits for the sound card.

use super::engine::Shared;
use super::output::{self, Output};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What is played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tone {
    /// the chime Shale makes
    Chime,
    /// an audio file
    File(PathBuf),
}

/// How long a file is played at most: a long song is cut off.
const MAX_FILE: Duration = Duration::from_secs(30);
/// How long the chime lasts.
const CHIME_SECS: f32 = 1.4;
/// The sound card has what was pushed a little later: wait before the output is closed.
const TAIL: Duration = Duration::from_millis(250);

/// The chime as interleaved samples for an output of `rate` and `channels`: two bell-like tones
/// (A5, then E6) that ring out. At full scale it peaks at 0.8; the volume is the output's.
pub fn chime_samples(rate: u32, channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let frames = (CHIME_SECS * rate as f32) as usize;
    let mut out = Vec::with_capacity(frames * channels);
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        // the second note comes in after 0.35 s; each rings out with its own decay
        let note = |hz: f32, start: f32, decay: f32| {
            let u = t - start;
            if u < 0.0 {
                return 0.0;
            }
            let attack = (u / 0.01).min(1.0);
            // the fundamental and a soft second partial
            attack * (-u * decay).exp() * ((std::f32::consts::TAU * hz * u).sin() + 0.3 * (std::f32::consts::TAU * 2.0 * hz * u).sin())
        };
        let s = 0.45 * (note(880.0, 0.0, 3.2) + note(1318.5, 0.35, 3.2));
        out.extend(std::iter::repeat_n(s.clamp(-0.8, 0.8), channels));
    }
    // the last frames fade to zero, so the end makes no click
    let fade = (0.02 * rate as f32) as usize;
    for k in 0..fade.min(frames) {
        let gain = k as f32 / fade as f32;
        let at = (frames - 1 - k) * channels;
        out[at..at + channels].iter_mut().for_each(|s| *s *= gain);
    }
    out
}

/// Play `tone` into `output` at `volume` (0.0 to 1.0) and return when it is over (the file
/// ended, `MAX_FILE` passed, or the file could not be played: then the reason).
pub fn play_on(tone: &Tone, volume: f32, output: &Output) -> Result<(), String> {
    let shared = &output.shared;
    shared.set_volume(volume);
    shared.set_playing(true);
    let stop = AtomicBool::new(false);
    let result = match tone {
        Tone::Chime => {
            let epoch = shared.epoch();
            let samples = chime_samples(shared.rate, shared.channels);
            for part in samples.chunks(shared.rate as usize * shared.channels / 20) {
                if !super::decode::push_all(shared, epoch, part, &stop) {
                    break;
                }
            }
            shared.set_eof(epoch);
            wait_until_finished(shared, Duration::from_secs(10), || false);
            Ok(())
        }
        Tone::File(path) => std::thread::scope(|s| {
            let decoder = s.spawn(|| super::decode::run(path, shared, &stop));
            wait_until_finished(shared, MAX_FILE, || decoder.is_finished());
            stop.store(true, Ordering::Relaxed);
            decoder.join().unwrap_or_else(|_| Err("the decoder stopped unexpectedly".into()))
        }),
    };
    std::thread::sleep(TAIL);
    result
}

/// Wait until everything that was pushed has been played, `give_up` says so, or `max` has passed.
fn wait_until_finished(shared: &Shared, max: Duration, give_up: impl Fn() -> bool) {
    let start = Instant::now();
    while !shared.is_finished() && !give_up() && start.elapsed() < max {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Play `tone` once, in the background, on the default sound output. A machine without a sound
/// card plays nothing and says nothing: the end of a phase is also on the screen.
pub fn play(tone: Tone, volume: f32) {
    std::thread::spawn(move || {
        if let Ok(out) = output::open() {
            let _ = play_on(&tone, volume, &out);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16-bit mono PCM WAV of `secs` of a 440 Hz tone at 8 kHz.
    fn wav(secs: f32) -> Vec<u8> {
        let rate = 8000u32;
        let n = (secs * rate as f32) as usize;
        let data: Vec<u8> = (0..n).flat_map(|i| (((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3 * 32_767.0) as i16).to_le_bytes()).collect();
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        for v in [1u16, 1] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [rate, rate * 2] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [2u16, 16] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    // spec: FOCUS-009
    #[test]
    fn focus_009_the_chime_is_a_short_quiet_ending_sound_in_any_channel_count() {
        for (rate, ch) in [(48_000u32, 2usize), (44_100, 1), (96_000, 6)] {
            let s = chime_samples(rate, ch);
            assert_eq!(s.len(), (CHIME_SECS * rate as f32) as usize * ch, "{rate} Hz, {ch} channels: {CHIME_SECS} s");
            let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.2 && peak <= 0.8, "audible and never clipping: {peak}");
            assert!(s.iter().all(|v| v.is_finite()));
            assert!(s[s.len() - ch..].iter().all(|v| v.abs() < 0.01), "it ends on silence, with no click");
            assert!(s[..ch].iter().all(|v| v.abs() < 0.01), "and starts on it");
            // every channel of a frame is the same
            assert!(s.chunks(ch).all(|f| f.iter().all(|v| *v == f[0])));
        }
    }

    // spec: FOCUS-009
    #[test]
    fn focus_009_the_chime_plays_through_an_output_without_a_device_and_then_returns() {
        let out = Output::without_device();
        let start = Instant::now();
        play_on(&Tone::Chime, 0.5, &out).unwrap();
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(1200), "it plays in real time: {took:?}");
        assert!(took < Duration::from_secs(60), "and returns when it is over (a guard against a hang, DEV-130): {took:?}");
        assert!(out.shared.is_finished());
    }

    // spec: FOCUS-009, FOCUS-013
    #[test]
    fn focus_013_an_audio_file_of_the_person_is_decoded_and_played_to_its_end() {
        let file = super::super::testdata::temp_file("ding.wav", &wav(0.6));
        let out = Output::without_device();
        let start = Instant::now();
        play_on(&Tone::File(file.to_path_buf()), 1.0, &out).unwrap();
        assert!(start.elapsed() >= Duration::from_millis(500), "the whole file plays: {:?}", start.elapsed());
        assert!(out.shared.is_finished());
    }

    // spec: FOCUS-013
    #[test]
    fn focus_013_a_file_that_is_not_there_or_not_sound_is_an_error_not_a_hang() {
        let dir = test_dir::TestDir::new("chime-bad");
        let out = Output::without_device();
        assert!(play_on(&Tone::File(dir.join("missing.wav")), 1.0, &out).is_err());
        let text = super::super::testdata::temp_file("not-sound.wav", b"this is text, not a sound");
        let start = Instant::now();
        assert!(play_on(&Tone::File(text.to_path_buf()), 1.0, &out).is_err());
        assert!(start.elapsed() < Duration::from_secs(60), "an error, not a hang (a guard, DEV-130): {:?}", start.elapsed());
    }
}
