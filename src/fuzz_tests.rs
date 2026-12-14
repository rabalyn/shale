//! Fuzz stage A (DEV-121): the parsers of foreign files, run on mutated copies of the files the repository already has, for
//! a time. Each input runs under `catch_unwind` and is timed; a panic or an input that takes longer than [`PER_INPUT`] fails
//! the test and the input is written to a file whose path the message names, so it can be kept as a regression test.
//!
//! The tests are `#[ignore]` (they run for [`SHALE_FUZZ_SECS`] seconds each, 10 by default):
//! `cargo test --release -- --ignored dev_fuzz_`. The mutations are the ones of `mail/send_fuzz_tests.rs` (a small xorshift,
//! no dependency): a flipped bit, an inserted byte, a repeated chunk, a deleted chunk and a splice of two seeds.

use std::panic::{catch_unwind, AssertUnwindSafe, RefUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The environment variable that sets how many seconds each target is fuzzed.
const SHALE_FUZZ_SECS: &str = "SHALE_FUZZ_SECS";
/// How long one input may take before the run fails.
const PER_INPUT: Duration = Duration::from_secs(30);
/// The longest input that is made.
const MAX_INPUT: usize = 1 << 20;

/// xorshift64*: small, fixed, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Bytes that mean something to the formats here: markers, quotes, brackets, line ends, escapes.
const INTERESTING: &[u8] = b"\0\xff\x80*&!#%$<>[]{}()\"'`:;,\\/|-=\n\r\t \x1b";

/// One mutated input made of the seeds.
fn mutate(rng: &mut Rng, seeds: &[Vec<u8>]) -> Vec<u8> {
    let mut data = seeds[rng.below(seeds.len())].clone();
    for _ in 0..1 + rng.below(4) {
        let len = data.len();
        match rng.below(5) {
            0 if len > 0 => {
                let at = rng.below(len);
                data[at] ^= 1 << rng.below(8);
            }
            1 => {
                let at = rng.below(len + 1);
                data.insert(at, INTERESTING[rng.below(INTERESTING.len())]);
            }
            2 if len > 0 => {
                // a chunk repeated, so that nesting and long runs are tried
                let start = rng.below(len);
                let end = (start + 1 + rng.below(64)).min(len);
                let chunk = data[start..end].to_vec();
                let times = 2 + rng.below(200);
                let room = MAX_INPUT.saturating_sub(len) / chunk.len().max(1);
                let tail = data.split_off(end);
                for _ in 0..times.min(room) {
                    data.extend_from_slice(&chunk);
                }
                data.extend_from_slice(&tail);
            }
            3 if len > 0 => {
                let start = rng.below(len);
                let end = (start + 1 + rng.below(64)).min(len);
                data.drain(start..end);
            }
            _ => {
                // a piece of another seed put in
                let other = &seeds[rng.below(seeds.len())];
                if !other.is_empty() {
                    let start = rng.below(other.len());
                    let end = (start + 1 + rng.below(256)).min(other.len());
                    let at = rng.below(data.len() + 1);
                    let piece = other[start..end].to_vec();
                    let tail = data.split_off(at);
                    data.extend_from_slice(&piece);
                    data.extend_from_slice(&tail);
                }
            }
        }
        data.truncate(MAX_INPUT);
    }
    data
}

/// How long to fuzz one target.
fn duration() -> Duration {
    let secs = std::env::var(SHALE_FUZZ_SECS).ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(10);
    Duration::from_secs(secs)
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Keep a failing input in a file of the temporary folder and say where.
fn keep(name: &str, input: &[u8]) -> String {
    let path = std::env::temp_dir().join(format!("shale-fuzz-{name}-{}-{}.bin", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    match std::fs::write(&path, input) {
        Ok(()) => format!("the input ({} bytes) is in {}", input.len(), path.display()),
        Err(e) => format!("the input ({} bytes) could not be kept: {e}", input.len()),
    }
}

/// Run `target` on mutations of `seeds` for [`duration`]; the seeds themselves go first. Fails on a panic or a slow input.
fn fuzz(name: &str, seeds: Vec<Vec<u8>>, target: impl Fn(&[u8]) + RefUnwindSafe) {
    assert!(!seeds.is_empty(), "{name} has no seeds");
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ name.len() as u64);
    let deadline = Instant::now() + duration();
    let mut runs = 0u64;
    let mut queue: Vec<Vec<u8>> = seeds.clone();
    while Instant::now() < deadline || !queue.is_empty() {
        let input = queue.pop().unwrap_or_else(|| mutate(&mut rng, &seeds));
        let started = Instant::now();
        let result = catch_unwind(AssertUnwindSafe(|| target(&input)));
        let took = started.elapsed();
        runs += 1;
        if result.is_err() {
            panic!("{name} panicked; {}", keep(name, &input));
        }
        assert!(took < PER_INPUT, "{name} took {took:?} on one input; {}", keep(name, &input));
    }
    eprintln!("{name}: {runs} inputs");
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn seed(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// The start of a file as a seed: a big file makes slow mutations and finds nothing a small one does not.
fn head(bytes: &[u8], at_most: usize) -> Vec<u8> {
    bytes[..bytes.len().min(at_most)].to_vec()
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_bases_read() {
    let seeds = vec![
        seed("filters:\n  and:\n    - file.hasTag(\"project\")\n    - 'status != \"done\"'\nformulas:\n  total: price * quantity\nproperties:\n  status:\n    displayName: State\nviews:\n  - type: table\n    name: All\n    order:\n      - file.name\n      - status\n    groupBy:\n      property: status\n      direction: ASC\n    limit: 10\n"),
        seed("views:\n  - type: cards\n    filters:\n      or:\n        - file.inFolder(\"a\")\n        - not:\n            - file.ext == \"md\"\n    sort:\n      - property: file.mtime\n        direction: DESC\n"),
        seed("a0: &a0 [x, x, x]\na1: &a1 [*a0, *a0, *a0]\nb: *a1\n"),
    ];
    fuzz("bases_read", seeds, |b| {
        let _ = crate::bases::read::read(&text(b));
    });
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_ics() {
    let seeds = vec![
        head(include_bytes!("../tests/caldav-env/seed/data/collection-root/shale/work/recurring.ics"), 8192),
        head(include_bytes!("../tests/caldav-env/seed/data/collection-root/shale/work/allday.ics"), 8192),
        head(include_bytes!("../tests/caldav-env/seed/data/collection-root/shale/work/reminder.ics"), 8192),
        head(include_bytes!("../tests/caldav-env/seed/data/collection-root/shale/private/single-doctor.ics"), 8192),
        head(include_bytes!("../tests/caldav-env/seed/data/collection-root/shale/work/single-umlaut.ics"), 8192),
        seed("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART;TZID=Europe/Berlin:20260105T090000\r\nDTEND:20260105T100000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6\r\nRDATE:20260301T090000Z,20260302T090000Z\r\nEXDATE:20260107T090000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"),
    ];
    let from = crate::time::days_from_civil(2000, 1, 1) * 86_400;
    let to = crate::time::days_from_civil(2040, 1, 1) * 86_400;
    fuzz("ics", seeds, move |b| {
        let cal = crate::calendar::ics::parse_calendar(&text(b));
        for e in &cal.events {
            let _ = crate::calendar::ics::occurrences(e, from, to);
        }
    });
}

/// Small pictures in every format Shale decodes.
fn picture_seeds() -> Vec<Vec<u8>> {
    use image::ImageFormat::{Bmp, Gif, Jpeg, Png, WebP};
    let rgba = image::RgbaImage::from_fn(16, 16, |x, y| image::Rgba([(x * 16) as u8, (y * 16) as u8, 128, 255]));
    let rgb = image::DynamicImage::ImageRgba8(rgba.clone()).to_rgb8();
    let mut out = Vec::new();
    for (format, picture) in [
        (Png, image::DynamicImage::ImageRgba8(rgba.clone())),
        (Jpeg, image::DynamicImage::ImageRgb8(rgb.clone())),
        (Gif, image::DynamicImage::ImageRgba8(rgba.clone())),
        (Bmp, image::DynamicImage::ImageRgb8(rgb)),
        (WebP, image::DynamicImage::ImageRgba8(rgba)),
    ] {
        let mut bytes = std::io::Cursor::new(Vec::new());
        if picture.write_to(&mut bytes, format).is_ok() {
            out.push(bytes.into_inner());
        }
    }
    out
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_image() {
    let seeds = picture_seeds();
    assert!(seeds.len() >= 3, "the pictures of the seeds are made");
    fuzz("image", seeds, |b| {
        let _ = crate::limits::decode_image(b);
    });
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_mail_parse() {
    let seeds = vec![
        head(include_bytes!("../docs/screenshots/fixtures/message.eml"), 16_384),
        head(include_bytes!("../docs/screenshots/fixtures/reply.eml"), 16_384),
        seed("From: =?UTF-8?B?QWRh?= <ada@example.com>\r\nSubject: =?ISO-8859-1?Q?caf=E9?=\r\nContent-Type: multipart/alternative; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello\r\n--b1\r\nContent-Type: text/html\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<p>Hi &amp; <b>there</b></p><blockquote>quoted</blockquote>\r\n--b1--\r\n"),
    ];
    fuzz("mail_parse", seeds, |b| {
        let _ = crate::mail::parse(b);
        let _ = crate::mail::html_to_text(&text(b));
    });
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_xml_limits_parse() {
    let seeds = vec![
        head(include_bytes!("testdata/docx/toc.fodt"), 16_384),
        seed("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>/a/</d:href><d:propstat><d:prop><d:displayname>A</d:displayname><d:getetag>\"1\"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"),
        seed("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>a &lt; b</w:t></w:r></w:p><!-- c --><![CDATA[x]]></w:body></w:document>"),
    ];
    fuzz("xml_limits_parse", seeds, |b| {
        let text = text(b);
        let _ = crate::xml_limits::parse(&text).is_ok();
    });
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_bibliography_parse() {
    let seeds = vec![
        head(include_bytes!("testdata/bib/jabref.bib"), 8192),
        head(include_bytes!("testdata/bib/citavi.bib"), 8192),
        head(include_bytes!("testdata/bib/better-bibtex.bib"), 8192),
        seed("@article{key2026,\n  author = {Ada Lovelace and Charles Babbage},\n  title = {{On} Engines},\n  year = 2026,\n  journal = \"Notes\",\n}\n@string{x = \"y\"}\n@book{b, title = x # \" z\"}\n"),
    ];
    fuzz("bibliography_parse", seeds, |b| {
        let _ = crate::bibliography::reader::parse(&text(b));
    });
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_markdown() {
    let seeds = vec![
        head(include_bytes!("../README.md"), 8192),
        seed("---\ntitle: A note\ntags: [a, b/c]\naliases:\n  - one\n  - \"two: 2\"\n---\n# Heading\n\nSee [[Other note#Section|alias]], ![[pic.png|200]] and [text](<a b.md> \"title\") and `[[code]]`.\n\n```\n[[fenced]]\n```\n"),
        seed("---\ntags: x\n...\n[[a]] [[b|c]] [d](e) ![f](g) [[[[[[ ]]]]]] ``` ` [ ]( ) ![[\n"),
    ];
    fuzz("markdown", seeds, |b| {
        let text = text(b);
        let _ = crate::markdown::front_matter_lines(&text);
        let _ = crate::markdown::front_matter_values(&text);
        let _ = crate::markdown::frontmatter_tags(&text);
        for link in crate::markdown::find_links(&text).iter().take(50) {
            let _ = crate::markdown::written_target(&text, link);
            let _ = crate::markdown::replace_target(&text, link, "new target");
        }
        let _ = crate::markdown::relink_to(&text, "other", "renamed");
        let _ = crate::markdown::link_safe_name(&text);
    });
}

// spec: DEV-121
#[test]
#[ignore = "fuzz: cargo test --release -- --ignored dev_fuzz_"]
fn dev_fuzz_typst_math_of() {
    let seeds = vec![
        seed(r"\frac{a^2 + b^2}{\sqrt{c}} = \sum_{i=0}^{n} x_i \alpha \beta \cdot \mathbf{v}"),
        seed(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix} \left( \int_0^\infty e^{-x} dx \right) \text{ and } \unknowncommand{x}"),
        seed(r"x^{y^{z^{w}}} _{} ^ \\ \{ \} { } \ \frac \sqrt[3]{x} \hat{\vec{a}}"),
    ];
    fuzz("typst_math_of", seeds, |b| {
        let _ = crate::pdf::typst::writer::math_of(&text(b));
    });
}
