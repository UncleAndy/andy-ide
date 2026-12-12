//! The Markdown-image contract, frozen by this cycle's spec-author (task `t_0aaee2f7`).
//!
//! One test per row of the coverage map in `SPEC-NOTES.md`; the criterion each test pins is
//! in its name and mapped there. These tests are frozen from the skeleton commit: they fail
//! on the skeleton because nothing is implemented yet — every failure is a `todo!()` of a
//! named seam — and the implementation turns them green without editing a line here. No
//! `#[ignore]`, no skip, no weakened assertion (A8/A9).
//!
//! The seams these tests drive are the ones the worker thread drives in a real window: a
//! manual cache, jobs pulled by hand, answers filed by hand, and the decoded-content
//! registry recorded by hand after every answer — the same loop the coder's worker runs
//! (S19). No thread, no clock, no environment variable: the `~` seam takes its home as a
//! parameter, so a red test fails for the one reason that it is not implemented.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;

use crate::agent::ImageRef;
use crate::images::{
    DecodeOutcome, HEIGHT_CAP, ImageEntry, ImageFailure, KnownContent, MAX_ENCODED_BYTES,
    SaveError, SaveFlow, SaveFlowState, TranscriptImages, expand_home, fit_image, key,
    run_decode_job, run_source_job, suggested_filename_source,
};
use crate::markdown_images::{ImageSource, MarkdownImage, Segment, split_answer};

/// A tiny deterministic PNG, encoded with the `image` crate the build already carries (the
/// same fixture helper as `image_tests.rs`, kept here so each frozen file stands on its own).
fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut image = image::RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            image.put_pixel(x, y, image::Rgba([200, 40, 90, 255]));
        }
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a tiny PNG encodes");
    bytes.into_inner()
}

/// The base64 text of some bytes, the way the wire would carry them.
fn base64_of(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A line's image with everything optional left unset — the wire door's line.
fn image_ref(encoded: &str, mime: &str) -> ImageRef {
    ImageRef {
        encoded_data: Arc::from(encoded),
        mime_type: mime.to_owned(),
        source_uri: None,
        agent_filename: None,
    }
}

/// One Markdown image, the way the parser hands it to the cache.
fn markdown_image(alt: &str, source: ImageSource) -> MarkdownImage {
    MarkdownImage {
        alt: alt.to_owned(),
        source,
    }
}

/// Drives a manual cache's worker to completion for the wire door, recording every answer's
/// key into the registry the way the worker loop does (S19).
fn drain_recording(cache: &mut TranscriptImages, known: &mut KnownContent) {
    while let Some(job) = cache.next_job() {
        let answer = run_decode_job(job);
        if let Some(content_key) = answer.key {
            known.record(&content_key);
        }
        cache.apply_result(answer);
    }
}

/// Drives a manual cache's worker to completion for the Markdown door: every queued source
/// job runs with the given home, every answer's key is recorded, every answer is filed.
/// Deterministic — no thread, no clock.
fn drain_sources(cache: &mut TranscriptImages, home: Option<&Path>, known: &mut KnownContent) {
    while let Some(job) = cache.next_source_job() {
        let answer = run_source_job(job, home, known);
        if let Some(content_key) = answer.key {
            known.record(&content_key);
        }
        cache.apply_source_result(answer);
    }
}

/// Runs one Markdown image to its standing through a fresh manual cache.
fn answer_source(image: MarkdownImage, home: Option<&Path>) -> ImageEntry {
    let mut cache = TranscriptImages::manual();
    cache.request_source(&image, cache.generation());
    drain_sources(&mut cache, home, &mut KnownContent::default());
    cache
        .entry_of_source(&image)
        .cloned()
        .expect("the source never answered")
}

/// The CRC32 of a PNG chunk, computed here so the zero-width fixture is honestly well formed
/// (the previous cycle's S11 standard: the header, not the pixels, is what must reject it —
/// so the fixture's every chunk is valid).
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// M01 (A8): the parser takes every accepted source form, and the words around them survive
/// byte for byte.
#[test]
fn m01_every_accepted_source_form_is_recognized_around_verbatim_text() {
    let text = "Here is the chart:\n\n![a chart](file:///tmp/pics/chart.png)\n\nand the sketch \
![pic](/tmp/pic.png), the home one ![shot](~/shots/x.png), the inline one \
![dot](data:image/png;base64,AAA=), the far one ![far](https://example.test/far.png) and the \
plain one ![near](http://example.test/near.png).";
    assert_eq!(
        split_answer(text),
        vec![
            Segment::Text("Here is the chart:\n\n".to_owned()),
            Segment::Image(markdown_image(
                "a chart",
                ImageSource::File(PathBuf::from("/tmp/pics/chart.png"))
            )),
            Segment::Text("\n\nand the sketch ".to_owned()),
            Segment::Image(markdown_image(
                "pic",
                ImageSource::File(PathBuf::from("/tmp/pic.png"))
            )),
            Segment::Text(", the home one ".to_owned()),
            Segment::Image(markdown_image(
                "shot",
                ImageSource::File(PathBuf::from("~/shots/x.png"))
            )),
            Segment::Text(", the inline one ".to_owned()),
            Segment::Image(markdown_image(
                "dot",
                ImageSource::Data {
                    mime_type: "image/png".to_owned(),
                    base64: Arc::from("AAA="),
                }
            )),
            Segment::Text(", the far one ".to_owned()),
            Segment::Image(markdown_image(
                "far",
                ImageSource::Remote {
                    url: "https://example.test/far.png".to_owned(),
                }
            )),
            Segment::Text(" and the plain one ".to_owned()),
            Segment::Image(markdown_image(
                "near",
                ImageSource::Remote {
                    url: "http://example.test/near.png".to_owned(),
                }
            )),
            Segment::Text(".".to_owned()),
        ],
        "the answer did not split into its words and its images"
    );
}

/// M02 (A8): an alt keeps its spaces and its nested brackets, the destination keeps its
/// balanced parentheses, and an empty alt is still an image.
#[test]
fn m02_the_alt_keeps_spaces_and_nested_brackets() {
    let segments = split_answer(
        "![a [nested] alt with spaces](/p/x.png) ![](/p/y.png) ![z](/dir_(x)/pic.png)",
    );
    assert_eq!(
        segments,
        vec![
            Segment::Image(markdown_image(
                "a [nested] alt with spaces",
                ImageSource::File(PathBuf::from("/p/x.png"))
            )),
            Segment::Text(" ".to_owned()),
            Segment::Image(markdown_image(
                "",
                ImageSource::File(PathBuf::from("/p/y.png"))
            )),
            Segment::Text(" ".to_owned()),
            Segment::Image(markdown_image(
                "z",
                ImageSource::File(PathBuf::from("/dir_(x)/pic.png"))
            )),
        ],
        "an alt with brackets, or a balanced destination, stopped an image"
    );
}

/// M03 (A8): nothing that renders as code is an image, and nothing that escapes the
/// exclamation is either — the renderer keeps them, and so does the split.
#[test]
fn m03_code_is_immune_to_image_syntax() {
    for text in [
        "before\n```\n![not an image](/x.png)\n```\nafter",
        "a `code span ![not an image](/x.png)` b",
        "~~~\n![not an image](/x.png)\n~~~",
        "an escaped \\![not an image](/x.png) stays words",
        "![a reference][ref]\n\n[ref]: /x.png",
    ] {
        assert_eq!(
            split_answer(text),
            vec![Segment::Text(text.to_owned())],
            "code or an escape was intercepted as an image: {text:?}"
        );
    }
}

/// M04 (A8/S14): an answer with no image in it is one segment — its whole text unchanged,
/// which is the fast path that keeps yesterday's rendering exactly as it was.
#[test]
fn m04_an_answer_without_images_is_one_unchanged_segment() {
    let text = "A [link](/x.md), some **bold**, a footnote [^1], and no picture of any kind.";
    assert_eq!(
        split_answer(text),
        vec![Segment::Text(text.to_owned())],
        "an answer with no image did not come back whole"
    );
}

/// M05 (A8/S15): a source the panel does not take is refused by name, with the source kept
/// as written — never silently degraded to alt text, never quietly dropped.
#[test]
fn m05_unknown_schemes_and_relative_paths_are_refused_by_name() {
    for (source, written) in [
        ("ftp://host/x.png", "ftp://host/x.png"),
        ("./rel.png", "./rel.png"),
        ("rel.png", "rel.png"),
        ("../up.png", "../up.png"),
        ("file://host/abs.png", "file://host/abs.png"),
        ("data:image/png,AAAA", "data:image/png,AAAA"),
        ("data:text/plain;base64,AAAA", "data:text/plain;base64,AAAA"),
        ("", ""),
        ("  ftp://host/x.png  ", "ftp://host/x.png"),
    ] {
        let segments = split_answer(&format!("![a]({source})"));
        assert_eq!(
            segments,
            vec![Segment::Image(markdown_image(
                "a",
                ImageSource::Unsupported {
                    source: written.to_owned(),
                }
            ))],
            "the source {source:?} was not refused as written"
        );
    }
}

/// M06 (A1/A3, the read half): a Markdown file is read and decoded once for its line —
/// repaints re-read the standing and nothing else; a second line over the same path reads
/// nothing; the fit is the fitter the panel already uses; and `~` resolves through the home
/// the worker holds.
#[test]
fn m06_a_markdown_file_reads_and_decodes_once_for_the_line() {
    // Where `~` stands: the home the caller gives, never an environment variable (S17).
    assert_eq!(
        expand_home(Path::new("~/x/y.png"), Some(Path::new("/home/a"))),
        Some(PathBuf::from("/home/a/x/y.png"))
    );
    assert_eq!(
        expand_home(Path::new("~"), Some(Path::new("/home/a"))),
        Some(PathBuf::from("/home/a"))
    );
    assert_eq!(
        expand_home(Path::new("~alices/x.png"), Some(Path::new("/home/a"))),
        None,
        "another user's home is not this panel's to guess"
    );
    assert_eq!(
        expand_home(Path::new("/abs/x.png"), None),
        Some(PathBuf::from("/abs/x.png"))
    );
    assert_eq!(
        expand_home(Path::new("~/x.png"), None),
        None,
        "a tilde with no home behind it stands nowhere"
    );

    let dir = tempfile::tempdir().expect("a directory for the picture");
    let bytes = png_bytes(80, 640);
    let path = dir.path().join("tall.png");
    std::fs::write(&path, &bytes).expect("the tall fixture");
    let tall = markdown_image("tall chart", ImageSource::File(path.clone()));

    let mut cache = TranscriptImages::manual();
    let generation = cache.generation();
    // Three frames ask for the same line: one read is started, ever.
    cache.request_source(&tall, generation);
    cache.request_source(&tall, generation);
    cache.request_source(&tall, generation);
    assert_eq!(
        cache.source_attempts(),
        1,
        "three frames asked for one source and started more than one read"
    );

    let mut known = KnownContent::default();
    drain_sources(&mut cache, None, &mut known);
    let entry = cache
        .entry_of_source(&tall)
        .expect("the answered source has an entry");
    assert!(
        matches!(
            entry,
            ImageEntry::Ready {
                dimensions: (80, 640),
                ..
            }
        ),
        "the file's own dimensions did not come back: {entry:?}"
    );

    // Repaints re-read the standing; they never read or decode again.
    for _ in 0..3 {
        cache.request_source(&tall, cache.generation());
        let _ = cache.entry_of_source(&tall);
    }
    assert_eq!(
        cache.source_attempts(),
        1,
        "a repaint re-read an answered source"
    );
    assert!(
        cache.next_source_job().is_none(),
        "a repaint queued another source job"
    );

    // A second line over the same path, with its own caption: no second read, and a
    // standing of its own.
    let twin = markdown_image("another caption", ImageSource::File(path.clone()));
    cache.request_source(&twin, cache.generation());
    assert_eq!(
        cache.source_attempts(),
        1,
        "the same path was read again for a second line"
    );
    drain_sources(&mut cache, None, &mut known);
    assert!(
        cache.entry_of_source(&twin).is_some(),
        "the second line over the same path has no standing"
    );

    // The fit is the fitter the panel already uses (A1): the file's true dimensions, the
    // same cap.
    let (w, h) = fit_image((80, 640), 500.0, HEIGHT_CAP).expect("a tall source fits the column");
    assert!(
        (h - HEIGHT_CAP).abs() < 0.01,
        "the fit does not cap the height: {h}"
    );
    assert!(
        (w * 640.0 - h * 80.0).abs() < 0.01 * 640.0,
        "the fit does not keep the ratio: {w}x{h}"
    );

    // And `~` resolves through the home the worker holds: a picture under the given home.
    let home = tempfile::tempdir().expect("a home for the tilde fixture");
    let home_bytes = png_bytes(4, 4);
    std::fs::write(home.path().join("pic.png"), &home_bytes).expect("the home fixture");
    let tilde = markdown_image("home pic", ImageSource::File(PathBuf::from("~/pic.png")));
    cache.request_source(&tilde, cache.generation());
    drain_sources(&mut cache, Some(home.path()), &mut known);
    let entry = cache
        .entry_of_source(&tilde)
        .expect("the tilde source has an entry");
    assert!(
        matches!(
            entry,
            ImageEntry::Ready {
                dimensions: (4, 4),
                ..
            }
        ),
        "the tilde source did not resolve against the given home: {entry:?}"
    );
}

/// M07 (A3/A5, the dedup the criterion names): one file through both doors — one key, one
/// entry, one decode. The Markdown door consults the decoded-content registry and answers
/// `Known`; it does not decode what the wire door already decoded.
#[test]
fn m07_one_file_through_both_doors_decodes_once() {
    let dir = tempfile::tempdir().expect("a directory for the picture");
    let bytes = png_bytes(64, 64);
    let path = dir.path().join("both.png");
    std::fs::write(&path, &bytes).expect("the shared fixture");

    // The wire door first: an image block over the same bytes.
    let wire = image_ref(&base64_of(&bytes), "image/png");
    let md = markdown_image("both doors", ImageSource::File(path));
    let mut cache = TranscriptImages::manual();
    cache.request_image(&wire, cache.generation());
    let mut known = KnownContent::default();
    drain_recording(&mut cache, &mut known);
    let wire_key = cache
        .content_key_of(&wire)
        .expect("the wire door filed its key");

    // The same file, by Markdown link: asked once, answered as known content.
    cache.request_source(&md, cache.generation());
    assert_eq!(
        cache.source_attempts(),
        1,
        "the source door did not ask once"
    );
    let job = cache
        .next_source_job()
        .expect("the source door asks for the file");
    let answer = run_source_job(job, None, &known);
    assert!(
        matches!(answer.outcome, DecodeOutcome::Known),
        "the file the panel already decoded was decoded again: {:?}",
        answer.outcome
    );
    assert_eq!(
        answer.key,
        Some(wire_key),
        "the two doors do not stand under one content key"
    );
    assert!(
        answer.original.is_some(),
        "the read bytes were not kept for saving"
    );
    cache.apply_source_result(answer);
    assert_eq!(
        cache.content_key_of_source(&md),
        Some(wire_key),
        "the Markdown door did not file the shared key"
    );
    assert_eq!(
        cache.entry_of(&wire),
        cache.entry_of_source(&md),
        "the two doors did not share one entry"
    );

    // And the repaint is silent.
    cache.request_source(&md, cache.generation());
    assert!(
        cache.next_source_job().is_none(),
        "a repaint queued another source job for answered content"
    );
}

/// M08 (A2): a `data:` URI is the payload itself — it decodes with no file anywhere — and a
/// base64 text longer than the encoded cap implies is refused before it is decoded at all.
#[test]
fn m08_a_data_uri_needs_no_file_and_respects_the_limits() {
    let bytes = png_bytes(8, 8);
    let inline = markdown_image(
        "inline",
        ImageSource::Data {
            mime_type: "image/png".to_owned(),
            base64: Arc::from(base64_of(&bytes)),
        },
    );
    let mut cache = TranscriptImages::manual();
    cache.request_source(&inline, cache.generation());
    cache.request_source(&inline, cache.generation());
    assert_eq!(
        cache.source_attempts(),
        1,
        "two frames asked for one inline source and started more than one job"
    );
    // No home, and no file: the data door never touches a disk.
    drain_sources(&mut cache, None, &mut KnownContent::default());
    let entry = cache
        .entry_of_source(&inline)
        .expect("the inline source has an entry");
    assert!(
        matches!(
            entry,
            ImageEntry::Ready {
                dimensions: (8, 8),
                ..
            }
        ),
        "the inline payload did not decode: {entry:?}"
    );

    // Over the encoded cap: a base64 text whose implied decode exceeds the cap is refused
    // before it is decoded — nothing is kept, because nothing was decoded to keep.
    let huge = "A".repeat(MAX_ENCODED_BYTES / 3 * 4 + 16);
    let over = markdown_image(
        "over",
        ImageSource::Data {
            mime_type: "image/png".to_owned(),
            base64: Arc::from(huge),
        },
    );
    let entry = answer_source(over, None);
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::SizeLimit,
                original: None
            }
        ),
        "an over-cap inline payload did not refuse by size before decoding: {entry:?}"
    );
    assert!(
        entry.save_bytes().is_none(),
        "an over-cap payload was decoded and kept anyway"
    );
}

/// M09 (A5): every way a source can fail answers a named reason, keeps the source visible,
/// and keeps whatever bytes it honestly has — a missing file and a directory have none to
/// keep; a broken or over-dimensioned PNG keeps its bytes for saving; an over-cap file is
/// refused before it is read at all.
#[test]
fn m09_broken_sources_fail_with_named_reasons() {
    let dir = tempfile::tempdir().expect("a directory for the fixtures");

    // A missing file.
    let entry = answer_source(
        markdown_image(
            "gone",
            ImageSource::File(PathBuf::from("/no/such/dir/gone.png")),
        ),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::UnreadableFile,
                original: None
            }
        ),
        "a missing file did not answer its own reason: {entry:?}"
    );
    assert!(
        entry.save_bytes().is_none(),
        "a missing file was offered for saving"
    );

    // A directory is not a picture.
    let entry = answer_source(
        markdown_image("dir", ImageSource::File(dir.path().to_path_buf())),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::UnreadableFile,
                original: None
            }
        ),
        "a directory did not answer as unreadable: {entry:?}"
    );

    // A truncated PNG: corrupt, and the bytes that did arrive stay saveable.
    let mut cut = png_bytes(8, 8);
    cut.truncate(30);
    std::fs::write(dir.path().join("cut.png"), &cut).expect("the truncated fixture");
    let entry = answer_source(
        markdown_image("cut", ImageSource::File(dir.path().join("cut.png"))),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::CorruptPng,
                ..
            }
        ),
        "a truncated PNG did not answer as corrupt: {entry:?}"
    );
    assert!(
        entry.save_bytes().is_some(),
        "a corrupt PNG's bytes were not kept for saving"
    );

    // A zero-width PNG: every chunk well formed, so the header, not the pixels, is what
    // must refuse it (the previous cycle's S11 standard).
    let mut zeroed = png_bytes(4, 4);
    zeroed[16..20].copy_from_slice(&0u32.to_be_bytes());
    let crc = crc32(&zeroed[12..29]).to_be_bytes();
    zeroed[29..33].copy_from_slice(&crc);
    std::fs::write(dir.path().join("zero.png"), &zeroed).expect("the zero-width fixture");
    let entry = answer_source(
        markdown_image("zero", ImageSource::File(dir.path().join("zero.png"))),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::InvalidDimensions,
                ..
            }
        ),
        "a zero-width PNG did not answer by its dimensions: {entry:?}"
    );
    assert!(
        entry.save_bytes().is_some(),
        "a zero-width PNG's bytes were not kept for saving"
    );

    // Over the dimension cap: a real PNG, honestly 4097 pixels wide.
    std::fs::write(dir.path().join("wide.png"), png_bytes(4097, 8))
        .expect("the over-dimension fixture");
    let entry = answer_source(
        markdown_image("wide", ImageSource::File(dir.path().join("wide.png"))),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::SizeLimit,
                ..
            }
        ),
        "an over-dimension PNG did not refuse by size: {entry:?}"
    );
    assert!(
        entry.save_bytes().is_some(),
        "an over-dimension PNG's bytes were not kept"
    );

    // Over the byte cap: a sparse file that stands taller than the cap — refused by its
    // metadata, so nothing of it is ever read, and nothing is kept.
    let big = std::fs::File::create(dir.path().join("big.png")).expect("the sparse fixture");
    big.set_len(MAX_ENCODED_BYTES as u64 + 1024)
        .expect("a sparse file stands taller than the cap");
    drop(big);
    let entry = answer_source(
        markdown_image("big", ImageSource::File(dir.path().join("big.png"))),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::SizeLimit,
                original: None
            }
        ),
        "an over-cap file did not refuse by size before reading: {entry:?}"
    );
    assert!(
        entry.save_bytes().is_none(),
        "an over-cap file was read and offered for saving"
    );

    // A data: URI that is not base64 at all: no bytes exist to keep.
    let entry = answer_source(
        markdown_image(
            "broken",
            ImageSource::Data {
                mime_type: "image/png".to_owned(),
                base64: Arc::from("%%% not base64 %%%"),
            },
        ),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Failed {
                reason: ImageFailure::InvalidBase64,
                original: None
            }
        ),
        "a broken inline payload did not answer as invalid base64: {entry:?}"
    );
    assert!(
        entry.save_bytes().is_none(),
        "an undecodable text was offered for saving"
    );
}

/// M10 (A6): a non-PNG file is refused by the format its extension claims, named by
/// `format_name`'s words, and its bytes stay saveable; a PNG under no extension at all
/// decodes, because the bytes, not the name, decide when the name says nothing.
#[test]
fn m10_a_named_non_png_is_named_and_saveable() {
    let dir = tempfile::tempdir().expect("a directory for the fixtures");
    for (name, claimed, magic) in [
        (
            "cat.jpg",
            "JPEG",
            vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'],
        ),
        ("cat.webp", "WebP", b"RIFF\x00\x00\x00\x00WEBPVP8 ".to_vec()),
        ("cat.gif", "GIF", b"GIF89a\x01\x00\x01\x00".to_vec()),
    ] {
        std::fs::write(dir.path().join(name), &magic).expect("the non-PNG fixture");
        let entry = answer_source(
            markdown_image(name, ImageSource::File(dir.path().join(name))),
            None,
        );
        match entry {
            ImageEntry::Failed {
                reason: ImageFailure::UnsupportedFormat { format },
                original,
            } => {
                assert_eq!(
                    format, claimed,
                    "the format was not named as the MIME maps it"
                );
                assert!(
                    original.is_some(),
                    "the {claimed} bytes were not kept for saving"
                );
            }
            other => panic!("a {claimed} file did not refuse itself by name: {other:?}"),
        }
    }

    // A PNG with no extension at all: the name says nothing, so the bytes decide.
    std::fs::write(dir.path().join("plain"), png_bytes(4, 4)).expect("the plain fixture");
    let entry = answer_source(
        markdown_image("plain", ImageSource::File(dir.path().join("plain"))),
        None,
    );
    assert!(
        matches!(
            entry,
            ImageEntry::Ready {
                dimensions: (4, 4),
                ..
            }
        ),
        "a PNG under no extension did not decode: {entry:?}"
    );
}

/// M11 (A4): a remote URL is never loaded — no job exists to load it with. Its standing is
/// filed on the UI thread the moment it is asked for, and a refused source is treated the
/// same way: refused before anything could read it.
#[test]
fn m11_a_remote_url_is_never_loaded() {
    let mut cache = TranscriptImages::manual();
    for (alt, source, url_or_source) in [
        (
            "https",
            ImageSource::Remote {
                url: "https://example.test/x.png".to_owned(),
            },
            "https://example.test/x.png",
        ),
        (
            "http",
            ImageSource::Remote {
                url: "http://example.test/x.png".to_owned(),
            },
            "http://example.test/x.png",
        ),
        (
            "refused",
            ImageSource::Unsupported {
                source: "ftp://example.test/x.png".to_owned(),
            },
            "ftp://example.test/x.png",
        ),
    ] {
        let image = markdown_image(alt, source);
        cache.request_source(&image, cache.generation());
        assert_eq!(
            cache.source_attempts(),
            0,
            "a source the panel never loads was dispatched: {url_or_source}"
        );
        assert!(
            cache.next_source_job().is_none(),
            "a source the panel never loads left a job in the queue: {url_or_source}"
        );
        assert!(
            cache.next_job().is_none(),
            "a refused source left a wire job in the queue: {url_or_source}"
        );
        let entry = cache
            .entry_of_source(&image)
            .unwrap_or_else(|| panic!("the source never got a standing: {url_or_source}"));
        let expected = if alt == "refused" {
            matches!(
                entry,
                ImageEntry::Failed {
                    reason: ImageFailure::UnsupportedSource,
                    ..
                }
            )
        } else {
            matches!(
                entry,
                ImageEntry::Failed {
                    reason: ImageFailure::ExternalUrl,
                    ..
                }
            )
        };
        assert!(
            expected,
            "a never-loaded source did not answer its own reason: {entry:?}"
        );
        assert!(
            entry.save_bytes().is_none(),
            "a never-loaded source was offered for saving"
        );
    }
}

/// M12 (A7, the seam half): the save flow for a Markdown image is prefilled by the alt, and
/// its commit writes exactly the source file's original bytes — never a thumbnail, never a
/// re-encode — without replacing what is already on disk.
#[test]
fn m12_the_save_flow_writes_the_original_bytes_under_the_alts_name() {
    let file_source = ImageSource::File(PathBuf::from("/somewhere/pic.png"));

    // The alt first — the caption is the agent's own name for its picture.
    let named = markdown_image("my chart [v2].png", file_source.clone());
    assert_eq!(
        suggested_filename_source(&named, None),
        Some("my chart [v2].png".to_owned()),
        "the alt did not prefill the name"
    );
    // A slash-bearing alt is sanitized to its leaf, not dropped wholesale (S10's rule).
    let slashed = markdown_image("dir/pic.png", file_source.clone());
    assert_eq!(
        suggested_filename_source(&slashed, None),
        Some("pic.png".to_owned()),
        "an alt with a path in it was not sanitized to a leaf"
    );
    // An unusable alt falls through to the file's own leaf.
    let unusable = markdown_image("..", file_source);
    assert_eq!(
        suggested_filename_source(&unusable, None),
        Some("pic.png".to_owned()),
        "an unusable alt did not fall through to the source leaf"
    );
    // A data: source yields no leaf, so the content names itself, by S1's extension map.
    let content = key(b"payload");
    let hex: String = content
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let data = markdown_image(
        "",
        ImageSource::Data {
            mime_type: "image/jpeg".to_owned(),
            base64: Arc::from(base64_of(b"payload")),
        },
    );
    assert_eq!(
        suggested_filename_source(&data, Some(&content)),
        Some(format!("image-{hex}.jpg")),
        "the content key did not name an inline image"
    );
    assert_eq!(
        suggested_filename_source(&data, None),
        None,
        "a name was invented with nothing to derive it from"
    );

    // The roundtrip: the form opens for a Markdown image, and its commit writes the file's
    // own bytes, byte for byte, under the alt's name.
    let source_dir = tempfile::tempdir().expect("a directory the picture lives in");
    let save_dir = tempfile::tempdir().expect("a directory to save into");
    let bytes = png_bytes(8, 8);
    let path = source_dir.path().join("the real picture.png");
    std::fs::write(&path, &bytes).expect("the original fixture");
    let picture = markdown_image("the answer.png", ImageSource::File(path));

    let mut flow = SaveFlow::open_source(&picture, Some(&key(&bytes)), Some(save_dir.path()));
    assert_eq!(
        flow.state(),
        &SaveFlowState::Editing,
        "the form did not open in its editing phase"
    );
    flow.commit(Arc::from(bytes.clone()));
    assert_eq!(
        flow.state(),
        &SaveFlowState::Done,
        "the commit did not write: {:?}",
        flow.state()
    );
    let written = std::fs::read(save_dir.path().join("the answer.png")).expect("the written file");
    assert_eq!(written, bytes, "the save did not write the original bytes");

    // An existing target is an error, never an overwrite.
    let mut flow = SaveFlow::open_source(&picture, Some(&key(&bytes)), Some(save_dir.path()));
    flow.commit(Arc::from(bytes.clone()));
    assert_eq!(
        flow.state(),
        &SaveFlowState::Failed(SaveError::TargetExists),
        "an existing target was not said so: {:?}",
        flow.state()
    );
    let kept = std::fs::read(save_dir.path().join("the answer.png"))
        .expect("the existing target was deleted");
    assert_eq!(kept, bytes, "an existing target was overwritten");
}
