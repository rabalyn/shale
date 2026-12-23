//! Tests of `media::remake` (EXT-449, EXT-451, EXT-452).

use super::samples::*;
use super::*;
use exif::{Context, In, Reader, Tag};
use image::{Rgb, RgbImage};

const SMALL: (u32, u32) = (8, 4);

fn choice(size: Size, location: Location) -> Choice {
    Choice { size, location }
}

/// The GPS latitude that a reader finds, and whether any GPS field or a second directory is there.
fn read_back(out: &[u8]) -> (Option<Vec<(u32, u32)>>, bool) {
    let Ok(read) = Reader::new().read_from_container(&mut std::io::Cursor::new(out)) else { return (None, false) };
    let latitude = read.get_field(Tag::GPSLatitude, In::PRIMARY).and_then(|f| match &f.value {
        exif::Value::Rational(r) => Some(r.iter().map(|r| (r.num, r.denom)).collect()),
        _ => None,
    });
    let more = read.fields().any(|f| f.tag.context() == Context::Gps || f.ifd_num != In::PRIMARY);
    (latitude, more)
}

fn assert_without_location(out: &[u8], what: &str) {
    assert!(!holds(out, SECRET), "{what}: a block that names the place is left");
    assert_eq!(read_back(out), (None, false), "{what}");
    for name in blocks(out) {
        assert!(ALLOWED_BLOCKS.contains(&name.as_str()), "{what}: the block {name} is left");
    }
}

#[test]
fn ext_449_the_choices_have_the_words_of_the_settings_and_default_to_2048_without_location() {
    assert_eq!(Size::ALL.map(Size::word), ["original", "1024", "2048", "4096"]);
    assert_eq!(Location::ALL.map(Location::word), ["keep", "remove"]);
    assert!(Size::ALL.iter().all(|s| Size::from_word(s.word()) == Some(*s)));
    assert!(Location::ALL.iter().all(|l| Location::from_word(l.word()) == Some(*l)));
    assert_eq!((Size::from_word("800"), Location::from_word("")), (None, None));
    assert_eq!(Choice::default(), choice(Size::Px2048, Location::Remove));
}

#[test]
fn ext_449_every_size_and_location_for_every_format() {
    for format in FORMATS {
        let source = sample(format, &Spot::all(format), None, false, SMALL);
        for size in Size::ALL {
            for location in Location::ALL {
                let what = format!("{format:?} {size:?} {location:?}");
                let made = remake(&source, Source::Original, choice(size, location)).unwrap_or_else(|e| panic!("{what}: {e}"));
                assert_eq!(made.pixels, Some(SMALL), "{what}");
                match (size, location) {
                    (Size::Original, Location::Keep) => assert_eq!((made.bytes == source, made.location), (true, Told::Kept), "{what}"),
                    (_, Location::Remove) => {
                        assert_eq!(made.location, Told::Removed, "{what}");
                        assert_without_location(&made.bytes, &what);
                        assert!(crate::limits::decode_image(&made.bytes).is_some(), "{what}");
                    }
                    (_, Location::Keep) => {
                        assert_eq!(made.location, Told::Kept, "{what}");
                        assert!(!holds(&made.bytes, SECRET), "{what}");
                        assert_eq!(read_back(&made.bytes).0, Some(vec![(12, 1), (34, 1), (5678, 100)]), "{what}");
                    }
                }
            }
        }
    }
}

#[test]
fn ext_451_a_location_in_any_one_place_is_removed() {
    for format in FORMATS {
        for spot in Spot::all(format) {
            let source = sample(format, &[spot], None, false, SMALL);
            assert!(holds(&source, SECRET) || spot == Spot::Exif || spot == Spot::Xmp, "{format:?} {spot:?}");
            for size in [Size::Original, Size::Px1024] {
                let made = remake(&source, Source::Original, choice(size, Location::Remove)).unwrap_or_else(|e| panic!("{format:?} {spot:?}: {e}"));
                assert_without_location(&made.bytes, &format!("{format:?} {spot:?} {size:?}"));
            }
        }
    }
}

#[test]
fn ext_451_a_kept_location_is_read_from_xmp_when_it_stands_only_there() {
    for format in FORMATS {
        for spot in [Spot::Xmp, Spot::ExtendedXmp].into_iter().filter(|s| s.fits(format)) {
            let source = sample(format, &[spot], None, false, SMALL);
            let made = remake(&source, Source::Original, choice(Size::Px1024, Location::Keep)).unwrap_or_else(|e| panic!("{format:?} {spot:?}: {e}"));
            assert_eq!(made.location, Told::Kept);
            assert_eq!(read_back(&made.bytes).0, Some(vec![(12, 1), (34_500_000, 1_000_000), (0, 1)]), "{format:?} {spot:?}");
            assert!(!holds(&made.bytes, SECRET));
        }
    }
}

#[test]
fn ext_452_a_picture_without_location_is_saved_and_says_so_and_an_unreadable_one_is_not_reduced() {
    let none = sample(Format::Jpeg, &[Spot::Iptc], None, false, SMALL);
    for size in [Size::Original, Size::Px1024] {
        let made = remake(&none, Source::Original, choice(size, Location::Keep)).unwrap();
        assert_eq!(made.location, Told::NoneFound);
    }
    // the hex profiles of ImageMagick are not read
    let hidden = sample(Format::Png, &[Spot::Iptc], None, false, SMALL);
    assert_eq!(remake(&hidden, Source::Original, choice(Size::Original, Location::Keep)).unwrap().location, Told::Unknown);
    assert_eq!(remake(&hidden, Source::Original, choice(Size::Px1024, Location::Keep)).unwrap_err(), Refusal::CannotKeep);
}

/// The sample with the degrees of latitude and longitude written as 0/0.
fn without_fix(mut bytes: Vec<u8>) -> Vec<u8> {
    for degrees in [12u32, 98] {
        let value = [degrees.to_be_bytes(), 1u32.to_be_bytes()].concat();
        let at = bytes.windows(8).position(|w| w == value).unwrap();
        bytes[at..at + 8].fill(0);
    }
    bytes
}

#[test]
fn ext_452_coordinates_with_a_zero_denominator_are_no_location() {
    for format in [Format::Jpeg, Format::WebP] {
        let source = without_fix(sample(format, &[Spot::Exif], None, false, SMALL));
        let same = remake(&source, Source::Original, choice(Size::Original, Location::Keep)).unwrap();
        assert_eq!((same.bytes == source, same.location), (true, Told::NoneFound), "{format:?}");
        let reduced = remake(&source, Source::Original, choice(Size::Px1024, Location::Keep)).unwrap();
        assert_eq!(reduced.location, Told::NoneFound, "{format:?}");
        assert_eq!(read_back(&reduced.bytes), (None, false), "{format:?}");
        // a place that the XMP names is still taken
        let both = without_fix(sample(format, &[Spot::Exif, Spot::Xmp], None, false, SMALL));
        let made = remake(&both, Source::Original, choice(Size::Px1024, Location::Keep)).unwrap();
        assert_eq!(made.location, Told::Kept, "{format:?}");
    }
}

#[test]
fn ext_451_the_original_without_location_keeps_the_compressed_data_byte_for_byte() {
    for format in FORMATS {
        let plain = base(format, 8, 4);
        let data = match format {
            Format::Jpeg => {
                let at = plain.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
                &plain[at..]
            }
            // from the first picture chunk up to the end chunk
            Format::Png => {
                let at = plain.windows(4).position(|w| w == b"IDAT").unwrap();
                &plain[at - 4..plain.len() - 12]
            }
            _ => &plain[12..],
        };
        let source = sample(format, &Spot::all(format), Some(6), true, SMALL);
        let made = remake(&source, Source::Original, choice(Size::Original, Location::Remove)).unwrap();
        assert!(holds(&made.bytes, data), "{format:?}");
        // not turned, so the orientation stays, and the size told is the one shown
        assert_eq!(made.pixels, Some((4, 8)), "{format:?}");
        let read = Reader::new().read_from_container(&mut std::io::Cursor::new(&made.bytes)).unwrap();
        assert_eq!(read.get_field(Tag::Orientation, In::PRIMARY).and_then(|f| f.value.get_uint(0)), Some(6), "{format:?}");
        for kept in [Tag::Make, Tag::Model, Tag::DateTimeOriginal, Tag::ExposureTime] {
            assert!(read.get_field(kept, In::PRIMARY).is_some(), "{format:?} {kept}");
        }
    }
}

#[test]
fn ext_451_a_reduced_picture_is_turned_upright_for_every_orientation() {
    // where the pixel in the top left corner of a 4 by 2 picture ends up
    let ends = [(1, (4, 2), (0, 0)), (2, (4, 2), (3, 0)), (3, (4, 2), (3, 1)), (4, (4, 2), (0, 1)), (5, (2, 4), (0, 0)), (6, (2, 4), (1, 0)), (7, (2, 4), (1, 3)), (8, (2, 4), (0, 3))];
    let img = RgbImage::from_fn(4, 2, |x, y| if (x, y) == (0, 0) { Rgb([255, 0, 0]) } else { Rgb([0, 0, 0]) });
    let plain = encoded(&image::DynamicImage::ImageRgb8(img), image::ImageFormat::Png);
    for (turn, size, (x, y)) in ends {
        let source = [&plain[..33], &chunk(b"eXIf", &tiff(&[], Some(turn))), &plain[33..]].concat();
        let made = remake(&source, Source::Original, choice(Size::Px1024, Location::Remove)).unwrap();
        let out = crate::limits::decode_image(&made.bytes).unwrap().to_rgb8();
        assert_eq!((made.pixels, out.dimensions()), (Some(size), size), "orientation {turn}");
        assert_eq!(out.get_pixel(x, y), &Rgb([255, 0, 0]), "orientation {turn}");
        let read = Reader::new().read_from_container(&mut std::io::Cursor::new(&made.bytes)).unwrap();
        assert!(read.get_field(Tag::Orientation, In::PRIMARY).is_none(), "orientation {turn}");
    }
}

#[test]
fn ext_449_a_reduced_picture_has_the_chosen_long_side_and_is_never_enlarged() {
    let wide = base(Format::Jpeg, 1500, 10);
    let made = |size| remake(&wide, Source::Original, choice(size, Location::Remove)).unwrap().pixels;
    assert_eq!(made(Size::Px1024), Some((1024, 7)));
    assert_eq!(made(Size::Px2048), Some((1500, 10)));
    assert_eq!(made(Size::Px4096), Some((1500, 10)));
    assert_eq!(made(Size::Original), Some((1500, 10)));
}

#[test]
fn ext_451_the_colour_profile_survives() {
    for format in FORMATS {
        let source = sample(format, &[Spot::Exif], None, true, SMALL);
        for size in [Size::Original, Size::Px1024] {
            let made = remake(&source, Source::Original, choice(size, Location::Remove)).unwrap();
            let kept = inspect(Format::of(&made.bytes).unwrap(), &made.bytes).unwrap().icc;
            assert_eq!(kept, Some(profile()), "{format:?} {size:?}");
            assert!(!holds(&made.bytes, SECRET), "the name of the profile");
        }
    }
}

// spec: IMM-008
#[test]
fn ext_449_a_picture_of_the_server_is_made_anew_and_only_smaller_without_location() {
    let server = sample(Format::Jpeg, &Spot::all(Format::Jpeg), None, false, SMALL);
    let made = remake(&server, Source::ServerMade, Choice::default()).unwrap();
    assert_ne!(made.bytes, server);
    assert_without_location(&made.bytes, "server");
    for refused in [choice(Size::Original, Location::Keep), choice(Size::Original, Location::Remove), choice(Size::Px1024, Location::Keep)] {
        assert_eq!(remake(&server, Source::ServerMade, refused).unwrap_err(), Refusal::ServerPicture, "{refused:?}");
    }
}

fn animated() -> Vec<Vec<u8>> {
    let frame = |v| image::Frame::new(image::RgbaImage::from_pixel(2, 2, image::Rgba([v, 0, 0, 255])));
    let mut gif = Vec::new();
    image::codecs::gif::GifEncoder::new(&mut gif).encode_frames([frame(0), frame(200)]).unwrap();
    let plain = base(Format::Png, 2, 2);
    let png = [&plain[..33], &chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]), &plain[33..]].concat();
    let webp = riff(&[riff_chunk(b"VP8X", &[0x02, 0, 0, 0, 1, 0, 0, 1, 0, 0]), riff_chunk(b"ANIM", &[0; 6])]);
    vec![gif, png, webp]
}

#[test]
fn ext_452_what_shale_cannot_be_sure_of_is_refused_and_saved_only_as_it_came() {
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heicSECRETPLACE".to_vec();
    let avif = b"\0\0\0\x18ftypavif\0\0\0\0".to_vec();
    let raw = b"II*\0\x08\0\0\0\0\0\0\0\0\0".to_vec();
    let other = b"BM not a picture Shale saves".to_vec();
    let mut huge = base(Format::Png, 2, 2);
    huge = [&huge[..8], &chunk(b"IHDR", &[0, 0, 0x4E, 0x20, 0, 0, 0x4E, 0x20, 8, 2, 0, 0, 0]), &huge[33..]].concat();
    let cut = base(Format::Jpeg, 8, 4)[..40].to_vec();
    let mut cases = vec![(heic, Refusal::CannotOpen(Format::Heic)), (avif, Refusal::CannotOpen(Format::Avif)), (raw, Refusal::CannotOpen(Format::Tiff))];
    cases.extend([(other, Refusal::Unknown), (huge, Refusal::TooLarge), (cut, Refusal::Broken)]);
    cases.extend(animated().into_iter().map(|a| (a, Refusal::Animated)));
    for (source, refusal) in cases {
        let asked = choice(Size::Original, Location::Remove);
        let got = remake(&source, Source::Original, asked).unwrap_err();
        // a GIF is refused at its original size before its frames are counted
        let wanted = if Format::of(&source) == Some(Format::Gif) { Refusal::CannotOpen(Format::Gif) } else { refusal };
        assert_eq!(got, wanted);
        assert!(got.to_string().contains("original with the location kept"), "{got}");
        assert_eq!(remake(&source, Source::Original, Choice::default()).unwrap_err(), refusal);
        assert!(refusal.server_picture_may_do(Choice::default()) && !refusal.server_picture_may_do(asked));
        let same = remake(&source, Source::Original, choice(Size::Original, Location::Keep)).unwrap();
        assert_eq!(same.bytes, source);
    }
}

#[test]
fn ext_452_a_still_gif_is_reduced_to_png_and_its_location_is_neither_read_nor_carried() {
    let gif = encoded(&image::DynamicImage::new_rgb8(3, 2), image::ImageFormat::Gif);
    let made = remake(&gif, Source::Original, Choice::default()).unwrap();
    assert_eq!((Format::of(&made.bytes), made.pixels), (Some(Format::Png), Some((3, 2))));
    assert_eq!(remake(&gif, Source::Original, choice(Size::Px1024, Location::Keep)).unwrap_err(), Refusal::CannotKeep);
    let same = remake(&gif, Source::Original, choice(Size::Original, Location::Keep)).unwrap();
    assert_eq!((same.location, Format::of(&same.bytes)), (Told::Unknown, Some(Format::Gif)));
}

#[test]
fn ext_451_the_second_reader_refuses_a_result_that_still_names_a_place() {
    for format in FORMATS {
        for spot in Spot::all(format) {
            let source = sample(format, &[spot], None, false, SMALL);
            // the sample itself has blocks outside the allow-list, or a location
            assert!(!check::clean(&source, None), "{format:?} {spot:?}");
        }
    }
}

/// Every byte flipped in two ways and the file cut before every byte: a refusal or a clean result, never a panic.
fn mutate(format: Format) {
    let source = sample(format, &Spot::all(format), Some(3), true, SMALL);
    let choices = [choice(Size::Original, Location::Remove), Choice::default()];
    let look = |bytes: &[u8], what: &str| {
        for asked in choices {
            if let Ok(made) = remake(bytes, Source::Original, asked) {
                assert_eq!(read_back(&made.bytes), (None, false), "{format:?} {what} {asked:?}");
                for name in blocks(&made.bytes) {
                    assert!(ALLOWED_BLOCKS.contains(&name.as_str()), "{format:?} {what} {asked:?}: {name}");
                }
            }
        }
        // the choices that keep must not panic either
        let _ = remake(bytes, Source::Original, choice(Size::Original, Location::Keep));
        let _ = remake(bytes, Source::Original, choice(Size::Px1024, Location::Keep));
    };
    for at in 0..source.len() {
        for flip in [0xFF, 0x01] {
            let mut bytes = source.clone();
            bytes[at] ^= flip;
            look(&bytes, &format!("byte {at} ^ {flip:#x}"));
        }
        look(&source[..at], &format!("cut at {at}"));
    }
}

#[test]
fn ext_452_a_damaged_jpeg_is_refused_or_clean() {
    mutate(Format::Jpeg);
}

#[test]
fn ext_452_a_damaged_png_is_refused_or_clean() {
    mutate(Format::Png);
}

#[test]
fn ext_452_a_damaged_webp_is_refused_or_clean() {
    mutate(Format::WebP);
}

// spec: EXT-452
#[test]
fn ext_452_only_a_picture_that_goes_on_to_its_end_is_known_to_be_whole() {
    let still = |format: Format| base(format, 8, 4);
    let mut all: Vec<(Vec<u8>, &str)> = FORMATS.iter().map(|f| (still(*f), f.extension())).collect();
    let mut moving = animated().swap_remove(0);
    all.push((moving.clone(), "animated gif"));
    let mut one = Vec::new();
    image::codecs::gif::GifEncoder::new(&mut one).encode_frames([image::Frame::new(image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 0, 0, 255])))]).unwrap();
    all.push((one, "gif"));
    for (bytes, what) in all {
        assert!(reads_to_its_end(&bytes), "{what}");
        for keep in [bytes.len() - 1, bytes.len() / 2, 12] {
            assert!(!reads_to_its_end(&bytes[..keep]), "{what} cut at {keep}");
        }
    }
    // a cut animation is also said to be maybe incomplete when it is saved as it came
    moving.pop();
    assert!(remake(&moving, Source::Original, choice(Size::Original, Location::Keep)).unwrap().incomplete);
    for unreadable in [&b"\0\0\0\x18ftypheic\0\0\0\0mif1heic"[..], b"<html></html>", b""] {
        assert!(!reads_to_its_end(unreadable));
    }
}
