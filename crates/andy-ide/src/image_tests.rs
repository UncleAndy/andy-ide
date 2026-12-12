//! The chat-image contract, frozen by this cycle's spec-author (task `t_c79217ee`).
//!
//! One test per row T1–T14 of the coverage map in `PLAN.md` (§4); the identifier each test pins
//! is in its name and mapped to its criterion in `SPEC-NOTES.md`. These tests are frozen from
//! the skeleton commit: they fail on the skeleton because nothing is implemented yet, and the
//! implementation (cards C1–C6) turns them green without editing a line here. No `#[ignore]`,
//! no skip, no weakened assertion (A8).

use std::sync::Arc;

use base64::Engine as _;

use crate::agent::ImageRef;
use crate::images::{
    ContentKey, FitError, HEIGHT_CAP, ImageEntry, ImageFailure, MAX_DECODED_DIM, SaveError,
    SaveFlow, SaveFlowState, TranscriptImages, fit_image, format_name, key, run_decode_job,
    sanitize_filename, suggested_filename,
};

/// A tiny deterministic PNG, encoded with the `image` crate the build already carries (P7:
/// test-only encoding is not the product's no-re-encode rule, which governs display and save).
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

/// A line's image with everything optional left unset.
fn image_ref(encoded: &str, mime: &str) -> ImageRef {
    ImageRef {
        encoded_data: Arc::from(encoded),
        mime_type: mime.to_owned(),
        source_uri: None,
        agent_filename: None,
    }
}

/// Drives a manual cache's worker to completion: every queued job runs, and every answer is
/// filed. Deterministic — no thread, no clock (P8).
fn drain(cache: &mut TranscriptImages) {
    while let Some(job) = cache.next_job() {
        cache.apply_result(run_decode_job(job));
    }
}

/// T1 (A1, card C3): a fit keeps the image's aspect, never upscales, and lands inside the
/// column it was given.
#[test]
fn t01_fit_image_preserves_aspect_and_fits_the_column() {
    // Landscape, wider than the column: the width binds, and the height follows the ratio.
    let (w, h) = fit_image((640, 80), 500.0, HEIGHT_CAP).expect("a wide image fits the column");
    assert!(
        (w - 500.0).abs() < 0.01,
        "a 640-wide image does not fill the column: {w}"
    );
    assert!(
        (h - 62.5).abs() < 0.01,
        "the height does not follow the ratio: {h}"
    );

    // Portrait, taller than the cap allows at full width: still the ratio, never distorted.
    let (w, h) = fit_image((80, 640), 500.0, HEIGHT_CAP).expect("a tall image fits the column");
    assert!(
        (h - HEIGHT_CAP).abs() < 0.01,
        "a tall image is not capped at {HEIGHT_CAP}: {h}"
    );
    assert!(
        (w * 640.0 - h * 80.0).abs() < 0.5,
        "the aspect ratio is not preserved: {w}x{h}"
    );

    // Smaller than the room it is in: drawn at its own size, never enlarged.
    let (w, h) = fit_image((40, 20), 500.0, HEIGHT_CAP).expect("a small image fits");
    assert_eq!(
        (w, h),
        (40.0, 20.0),
        "a small image is drawn at {w}x{h}, not its own size"
    );
}

/// T2 (A1, card C3): the cap holds one image below a panel's worth of height, whatever the
/// source's proportions.
#[test]
fn t02_fit_image_caps_the_height_at_240() {
    for (width, height) in [(100, 2000), (60, 600), (16, 10_000)] {
        let (w, h) = fit_image((width, height), 500.0, HEIGHT_CAP)
            .expect("a tall image still fits, by shrinking");
        assert!(
            h <= HEIGHT_CAP + 0.01,
            "a {width}x{height} image stands {h} tall, above the {HEIGHT_CAP} cap"
        );
        assert!(
            (w * height as f32 - h * width as f32).abs() < 0.5,
            "capping distorted the ratio: {w}x{h}"
        );
        assert!(
            w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite(),
            "the capped size is not usable: {w}x{h}"
        );
    }

    // A tall image in a narrow column: the width binds first, and the cap holds anyway.
    let (_, h) =
        fit_image((80, 640), 20.0, HEIGHT_CAP).expect("a tall image in a narrow column fits");
    assert!(
        h <= HEIGHT_CAP + 0.01,
        "even in a narrow column the cap does not hold: {h}"
    );
}

/// T3 (A1, card C3): invalid input is a refusal, never a division by zero.
#[test]
fn t03_fit_image_refuses_invalid_input() {
    // The control: valid input answers. Without it, the refusals below would prove nothing.
    fit_image((100, 50), 500.0, HEIGHT_CAP)
        .expect("valid input answers; without this the refusals below prove nothing");

    for source in [(0, 0), (0, 100), (100, 0)] {
        assert!(
            matches!(
                fit_image(source, 500.0, HEIGHT_CAP),
                Err(FitError::InvalidSource)
            ),
            "source {source:?} is not refused as invalid"
        );
    }
    for limits in [
        (0.0, 240.0),
        (500.0, 0.0),
        (f32::NAN, 240.0),
        (f32::INFINITY, 240.0),
        (500.0, f32::NEG_INFINITY),
    ] {
        assert!(
            matches!(
                fit_image((100, 50), limits.0, limits.1),
                Err(FitError::InvalidLimits)
            ),
            "limits {limits:?} are not refused as invalid"
        );
    }
}

/// T4 (A2, card C4): the content key is the SHA-256 of the decoded original bytes, pinned to
/// the published FIPS 180-2 vectors — an in-crate fallback hash has to match the real thing
/// (PLAN P5).
#[test]
fn t04_the_content_key_is_sha256_of_the_original_bytes() {
    assert_eq!(
        key(b"abc"),
        [
            186, 120, 22, 191, 143, 1, 207, 234, 65, 65, 64, 222, 93, 174, 34, 35, 176, 3, 97, 163,
            150, 23, 122, 156, 180, 16, 255, 97, 242, 0, 21, 173
        ],
        "SHA-256(\"abc\") is not the FIPS 180-2 vector"
    );
    assert_eq!(
        key(b""),
        [
            227, 176, 196, 66, 152, 252, 28, 20, 154, 251, 244, 200, 153, 111, 185, 36, 39, 174,
            65, 228, 100, 155, 147, 76, 164, 149, 153, 27, 120, 82, 184, 85
        ],
        "SHA-256(\"\") is not the FIPS 180-2 vector"
    );
    // Same bytes, one key; different bytes, different keys.
    assert_eq!(
        key(b"same"),
        key(b"same"),
        "the same bytes answer with two keys"
    );
    assert_ne!(
        key(b"abc"),
        key(b"abd"),
        "different bytes answer with one key"
    );
}

/// T5 (A2, card C4): one decode per content, across repeated requests and repaints.
#[test]
fn t05_one_content_one_decode_across_repaints() {
    let original = png_bytes(8, 8);
    let image = image_ref(&base64_of(&original), "image/png");
    let mut cache = TranscriptImages::manual();
    let generation = cache.generation();

    // Two frames ask for the same line.
    cache.request_image(&image, generation);
    cache.request_image(&image, generation);
    assert_eq!(
        cache.decode_attempts(),
        1,
        "two frames asked for one image and started more than one decode"
    );

    drain(&mut cache);
    let entry = cache
        .entry_of(&image)
        .expect("the answered image has an entry");
    assert!(
        matches!(entry, ImageEntry::Ready { .. }),
        "the first answer did not decode: {entry:?}"
    );
    assert_eq!(
        cache
            .get(&key(&original))
            .map(|entry| matches!(entry, ImageEntry::Ready { .. })),
        Some(true),
        "the entry is not filed under its content key"
    );

    // Repaints re-read; they never ask again.
    for _ in 0..3 {
        cache.request_image(&image, cache.generation());
        let _ = cache.entry_of(&image);
    }
    assert_eq!(
        cache.decode_attempts(),
        1,
        "a repaint re-decoded an answered image"
    );
    assert_eq!(cache.next_job(), None, "a repaint queued another job");
}

/// T6 (A2, card C4): the cache dies with its transcript, and a worker answer that comes back
/// for a transcript that is gone is discarded instead of resurrecting an entry.
#[test]
fn t06_the_cache_dies_with_the_transcript_and_discards_late_answers() {
    let original = png_bytes(4, 4);
    let image = image_ref(&base64_of(&original), "image/png");
    let mut cache = TranscriptImages::manual();
    let era = cache.generation();
    cache.request_image(&image, era);

    // The job is out with the worker when the transcript is left.
    let job = cache
        .next_job()
        .expect("an asked-for image has a job for the worker");
    cache.clear();
    assert_eq!(
        cache.entry_of(&image),
        None,
        "a cleared transcript still knows an image"
    );
    assert_ne!(
        cache.generation(),
        era,
        "clearing the transcript did not move on to a new era"
    );

    // The answer comes back for an era that is gone: it is not filed.
    let late = run_decode_job(job);
    cache.apply_result(late);
    assert_eq!(
        cache.get(&key(&original)),
        None,
        "a late answer recreated a dropped transcript's entry"
    );
    assert_eq!(
        cache.entry_of(&image),
        None,
        "a late answer showed on a dropped transcript's line"
    );
}

/// T7 (A3, card C6): the suggestion follows its priority — the agent's name, then a usable
/// leaf of the URI, then the content's own name — and the MIME decides the extension.
#[test]
fn t07_the_suggestion_follows_the_priority_and_the_mime() {
    let of = |name: Option<&str>, uri: Option<&str>, mime: &str| ImageRef {
        encoded_data: Arc::from("aGVsbG8="),
        mime_type: mime.to_owned(),
        source_uri: uri.map(str::to_owned),
        agent_filename: name.map(str::to_owned),
    };
    // The key of no bytes at all: e3b0c44298fc1c14…, whose first twelve hex the fallback name
    // carries.
    let empty: ContentKey = key(&[]);

    // The agent's own name, when it gave one.
    assert_eq!(
        suggested_filename(
            &of(
                Some("report.png"),
                Some("https://example.test/x/other.png"),
                "image/png"
            ),
            Some(&empty)
        ),
        Some("report.png".to_owned()),
        "an explicit agent name is not the first choice"
    );
    // Else a usable leaf of the URI.
    assert_eq!(
        suggested_filename(
            &of(
                None,
                Some("https://example.test/a/b/sunset.png"),
                "image/png"
            ),
            Some(&empty)
        ),
        Some("sunset.png".to_owned()),
        "a URI with a usable leaf is not the second choice"
    );
    // Else the content's own name: twelve hex of its key, with the MIME's extension.
    assert_eq!(
        suggested_filename(&of(None, None, "image/png"), Some(&empty)),
        Some("image-e3b0c44298fc.png".to_owned()),
        "no name and no URI: twelve hex of the key and the MIME's extension"
    );
    // The MIME decides the extension; an unknown one falls back to `bin`.
    for (mime, extension) in [
        ("image/png", "png"),
        ("image/jpeg", "jpg"),
        ("image/webp", "webp"),
        ("image/gif", "gif"),
        ("image/x-targa", "bin"),
    ] {
        assert_eq!(
            suggested_filename(&of(None, None, mime), Some(&empty)),
            Some(format!("image-e3b0c44298fc.{extension}")),
            "the {mime} extension is not {extension}"
        );
    }
    // Nothing to derive a name from and no key: no suggestion — the person types one.
    assert_eq!(
        suggested_filename(&of(None, None, "image/png"), None),
        None,
        "a suggestion was invented with no name, URI or key"
    );
    // An agent name that is not a usable leaf is stripped to its leaf, not dropped.
    assert_eq!(
        suggested_filename(
            &of(Some("notes/../pic.png"), None, "image/png"),
            Some(&empty)
        ),
        Some("pic.png".to_owned()),
        "an agent name with path components is not stripped to its leaf"
    );
}

/// T8 (A3, card C6): the suggestion is safe to hand to a filesystem — components and control
/// characters stripped, and the names a directory means something else by refused.
#[test]
fn t08_the_suggestion_is_a_safe_leaf() {
    for (raw, safe) in [
        ("dir/pic.png", "pic.png"),
        ("a\\b.png", "b.png"),
        ("pic\n.png", "pic.png"),
        ("..hidden.png", "..hidden.png"),
    ] {
        assert_eq!(
            sanitize_filename(raw),
            Some(safe.to_owned()),
            "{raw:?} is not stripped to {safe:?}"
        );
    }
    for refused in [".", "..", "", "/"] {
        assert_eq!(
            sanitize_filename(refused),
            None,
            "{refused:?} is offered as a file name"
        );
    }
}

/// T9 (A3, card C6): what lands on disk is the agent's own file, byte for byte — never a
/// re-encoding, never a thumbnail.
#[test]
fn t09_the_saved_file_is_the_original_bytes() {
    let dir = tempfile::tempdir().expect("a directory to save into");
    let original = png_bytes(12, 6);
    let image = image_ref(&base64_of(&original), "image/png");
    let mut flow = SaveFlow::open(&image, Some(&key(&original)), Some(dir.path()));
    flow.filename = "pic.png".to_owned();

    flow.commit(Arc::from(original.clone()));
    assert_eq!(
        flow.state(),
        &SaveFlowState::Done,
        "the save did not finish: {:?}",
        flow.state()
    );

    let written = std::fs::read(dir.path().join("pic.png")).expect("nothing was written");
    assert_eq!(
        written, original,
        "the file on disk is not the bytes the agent delivered"
    );
}

/// T10 (A4, card C6): cancelling before the commit point writes nothing — the directory is
/// exactly as it was.
#[test]
fn t10_cancelling_writes_nothing() {
    let dir = tempfile::tempdir().expect("a directory to leave alone");
    let image = image_ref(&base64_of(&png_bytes(8, 8)), "image/png");
    let mut flow = SaveFlow::open(&image, None, Some(dir.path()));
    flow.filename = "pic.png".to_owned();

    flow.cancel();
    assert_eq!(
        flow.state(),
        &SaveFlowState::Cancelled,
        "cancel did not close the form: {:?}",
        flow.state()
    );
    let entries = std::fs::read_dir(dir.path())
        .expect("the directory to count")
        .count();
    assert_eq!(entries, 0, "a cancelled save left {entries} files behind");
}

/// T11 (A4, card C6): a save that cannot happen says so — an existing target is an error and
/// never an overwrite, a missing directory is an error too, and neither is a panic.
#[test]
fn t11_a_save_that_cannot_happen_says_so() {
    // The target already exists: the error names it, and the file that was there still is.
    let dir = tempfile::tempdir().expect("a directory with a file in it");
    std::fs::write(dir.path().join("pic.png"), b"the person's own pic.png")
        .expect("the existing target");
    let image = image_ref(&base64_of(&png_bytes(8, 8)), "image/png");
    let mut flow = SaveFlow::open(&image, None, Some(dir.path()));
    flow.filename = "pic.png".to_owned();
    flow.commit(Arc::from(png_bytes(8, 8)));
    assert_eq!(
        flow.state(),
        &SaveFlowState::Failed(SaveError::TargetExists),
        "an existing target is not the error it must be: {:?}",
        flow.state()
    );
    let kept = std::fs::read(dir.path().join("pic.png")).expect("the existing target was deleted");
    assert_eq!(
        kept, b"the person's own pic.png",
        "an existing target was overwritten"
    );
    let litter = std::fs::read_dir(dir.path())
        .expect("the directory to count")
        .count();
    assert_eq!(litter, 1, "the failed save left {litter} files behind");

    // The directory is gone: an error, not a panic, and still nothing written.
    let missing = dir.path().join("no").join("such").join("directory");
    let mut flow = SaveFlow::open(&image, None, Some(&missing));
    flow.filename = "pic.png".to_owned();
    flow.commit(Arc::from(png_bytes(8, 8)));
    assert!(
        matches!(flow.state(), SaveFlowState::Failed(_)),
        "a save into a missing directory is not an error: {:?}",
        flow.state()
    );
}

/// T12 (A5, card C4): what cannot be drawn still has a name and a face — each broken payload
/// answers with the failure that names it, and its bytes stay saveable whenever any existed.
#[test]
fn t12_broken_payloads_fail_with_named_reasons() {
    let whole = png_bytes(8, 8);
    let truncated = whole[..whole.len() / 2].to_vec();
    // A PNG whose every chunk is well formed but whose header claims a zero width: the
    // dimensions are refused from the header, before any pixel is allocated (ARCH, limits).
    let zero_width: Vec<u8> = vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 0, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 240, 215, 175, 183, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    for (case, encoded, reason, saveable) in [
        (
            "invalid base64",
            "not base64 at all!!".to_owned(),
            ImageFailure::InvalidBase64,
            false,
        ),
        (
            "a truncated PNG",
            base64_of(&truncated),
            ImageFailure::CorruptPng,
            true,
        ),
        (
            "a zero-width PNG",
            base64_of(&zero_width),
            ImageFailure::InvalidDimensions,
            true,
        ),
        (
            "an over-limit PNG",
            base64_of(&png_bytes(MAX_DECODED_DIM + 1, 1)),
            ImageFailure::SizeLimit,
            true,
        ),
    ] {
        let mut cache = TranscriptImages::manual();
        let image = image_ref(&encoded, "image/png");
        cache.request_image(&image, cache.generation());
        drain(&mut cache);
        let entry = cache
            .entry_of(&image)
            .unwrap_or_else(|| panic!("{case}: the broken payload has no entry at all"));
        let ImageEntry::Failed {
            reason: found,
            original,
        } = entry
        else {
            panic!("{case}: the broken payload answered as {entry:?}");
        };
        assert_eq!(
            found, &reason,
            "{case}: the failure does not name what is wrong"
        );
        assert_eq!(
            original.is_some(),
            saveable,
            "{case}: the original bytes are kept the wrong way"
        );
        assert_eq!(
            entry.save_bytes().is_some(),
            saveable,
            "{case}: the bytes are not offered for saving the way they must be"
        );
    }
}

/// T13 (A6, card C4): a format this build cannot decode is named as it arrived, and its bytes
/// stay saveable.
#[test]
fn t13_unsupported_formats_are_named_and_saveable() {
    // Byte blobs with the right magic numbers, which a PNG-only build must refuse to decode
    // (P7).
    let jpeg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'];
    let webp: &[u8] = b"RIFF\x04\x00\x00\x00WEBPVP8 ";
    let gif: &[u8] = b"GIF89a\x01\x00\x01\x00";

    for (mime, name, bytes) in [
        ("image/jpeg", "JPEG", jpeg),
        ("image/webp", "WebP", webp),
        ("image/gif", "GIF", gif),
    ] {
        let mut cache = TranscriptImages::manual();
        let image = image_ref(&base64_of(bytes), mime);
        cache.request_image(&image, cache.generation());
        drain(&mut cache);
        let entry = cache
            .entry_of(&image)
            .unwrap_or_else(|| panic!("a {name} payload has no entry at all"));
        let ImageEntry::Failed { reason, original } = entry else {
            panic!("a {name} payload answered as {entry:?}");
        };
        let ImageFailure::UnsupportedFormat { format } = reason else {
            panic!("a {name} payload does not name its format: {reason:?}");
        };
        assert_eq!(
            format, name,
            "the supplied format is not named as it arrived"
        );
        assert!(
            original.is_some(),
            "a {name} payload's bytes are not kept saveable"
        );
    }

    // The name comes from the MIME, and an unknown MIME is named as itself.
    assert_eq!(format_name("image/png"), "PNG");
    assert_eq!(format_name("image/jpeg"), "JPEG");
    assert_eq!(format_name("image/webp"), "WebP");
    assert_eq!(format_name("image/gif"), "GIF");
    assert_eq!(
        format_name("image/x-targa"),
        "image/x-targa",
        "an unknown MIME is not named as it arrived"
    );
}

/// T14 (A5, card C6): a line with nothing to show says the file is missing, never fetches the
/// URI, and offers no save.
#[test]
fn t14_nothing_received_is_a_missing_file_that_cannot_be_saved() {
    let mut cache = TranscriptImages::manual();
    let image = ImageRef {
        encoded_data: Arc::from(""),
        mime_type: "image/png".to_owned(),
        source_uri: Some("https://example.test/gone/ref.png".to_owned()),
        agent_filename: None,
    };
    cache.request_image(&image, cache.generation());
    drain(&mut cache);
    let entry = cache
        .entry_of(&image)
        .unwrap_or_else(|| panic!("a line with nothing received has no entry at all"));
    let ImageEntry::Failed { reason, original } = entry else {
        panic!("a line with nothing received answered as {entry:?}");
    };
    assert_eq!(
        reason,
        &ImageFailure::MissingFile,
        "the missing file is not named as such"
    );
    assert!(
        original.is_none(),
        "bytes were invented for a file that never arrived"
    );
    assert_eq!(
        entry.save_bytes(),
        None,
        "a missing file is offered for saving"
    );
}
