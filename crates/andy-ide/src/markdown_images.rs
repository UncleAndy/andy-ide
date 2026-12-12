//! The image a text-only agent can still deliver: the Markdown link in its answer.
//!
//! The image block is one door into the panel, and release 0.3.0 built it; the agent this
//! panel actually talks to never opens it — Hermes answers in text, and hands a picture over
//! as `![alt](…)` in the words of its answer. Rendered as Markdown, that degrades to the alt
//! text: `egui_commonmark` is built without `load-images`, deliberately — a renderer that
//! fetches is exactly what an external URL must never be allowed to do. So the panel reads
//! the link itself, before the renderer would drop it, and walks the picture in through the
//! same corridor an image block takes: the read and the decode happen off the UI thread
//! ([`crate::images::run_source_job`]), the answer is filed in the transcript's one image
//! cache keyed by the content's SHA-256, and the thumbnail is fitted, drawn and saved by the
//! code that already does all of that for image blocks (SPEC-NOTES S14, task `t_0aaee2f7`).
//!
//! What is here is the text half of that corridor, and only the text half: reading a file,
//! decoding a byte or touching the cache is [`crate::images`]'s business. This module is a
//! pure function of the words: it never reads the clock, the network or a disk, which is
//! what makes its every rule a unit test's to freeze (S24).

use std::path::PathBuf;
use std::sync::Arc;

/// One image the agent asked for in its answer's Markdown: words and a source, and nothing
/// else — no bytes, no texture, no floats — so it identifies a line in the image cache the
/// way [`crate::agent::ImageRef`] identifies an image block's line.
///
/// `alt` is kept verbatim, spaces and nested brackets included: it is the caption under a
/// placeholder or a failure, and the name the save form is prefilled with (S20, S21).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MarkdownImage {
    /// The alt text, exactly as written — the caption and the default save name.
    pub alt: String,
    /// The classified source (S15): what the panel may do with this picture is decided by
    /// what it is, and only then.
    pub source: ImageSource,
}

/// What a Markdown image's source turned out to be (S15). The classification is the whole
/// policy: a `File` is read off the UI thread, a `Data` never touches a disk, a `Remote` is
/// never loaded at all, and everything the panel does not take is refused with the source
/// kept visible rather than silently degraded.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageSource {
    /// A file this machine holds: `file:///…` with an empty host, a bare absolute path, or
    /// `~/…` — the path is kept exactly as written, `~` and all; the read expands it
    /// ([`crate::images::expand_home`]) on the worker side, never here.
    File(PathBuf),
    /// The payload itself, inline: `data:<image mime>;base64,<text>`. The MIME and the base64
    /// are kept verbatim — this is the same work an image block's payload is, and it needs
    /// no file at all (A2).
    Data {
        /// The MIME the URI claims, exactly.
        mime_type: String,
        /// The base64 text, exactly.
        base64: Arc<str>,
    },
    /// An external URL, `http://` or `https://`: never loaded, on principle (A4). The URL is
    /// kept whole — the placeholder shows it, so the person can take the link wherever they
    /// want it, and no request is ever made.
    Remote { url: String },
    /// A source this panel does not take — an unknown scheme, a relative path, a `file://`
    /// with a host, a `data:` that is not a base64 image — refused before anything is read
    /// (A8). The source is kept as written, and stays visible.
    Unsupported { source: String },
}

/// One piece of an answer that was split around its images: the words, or one image.
///
/// An answer with no image in it answers exactly one segment, its whole text unchanged
/// (S14's fast path: the renderer that drew it before draws it the same way after) — and
/// the words of every answer come back byte for byte, so splitting never costs a letter of
/// what the agent said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// Words to render as the answer's Markdown, exactly as they stood.
    Text(String),
    /// One image to walk in through the image corridor.
    Image(MarkdownImage),
}

/// Cuts an answer into its segments around the images its Markdown asks for (S14, S15).
///
/// Only the inline form is taken — `![alt](source)` with balanced brackets in the alt and a
/// balanced destination in the parentheses; a reference-style `![alt][ref]` is left to the
/// renderer, and so is an escaped `\!`. Nothing inside a code span or a code fence is an
/// image, however much it looks like one. The source is trimmed of the whitespace Markdown
/// allows around it and classified by S15's rule; it is not otherwise rewritten — no
/// percent-decoding, no invented scheme.
///
/// Placeholder: no parsing exists yet. The frozen tests in `markdown_image_tests.rs` and the
/// window tests in `gui_tests.rs::markdown_images_gui` turn green when the coder's parser
/// card fills this, and nothing else calls it first (the `Line::Agent` arm's interception is
/// the coder's wiring, S14).
pub fn split_answer(text: &str) -> Vec<Segment> {
    let bytes = text.as_bytes();
    let mut segments = Vec::new();
    let mut text_start = 0usize;
    let mut index = 0usize;
    let mut fence: Option<(u8, usize)> = None;

    while index < bytes.len() {
        let byte = bytes[index];
        if let Some((fence_byte, fence_len)) = fence {
            // A fence closes on a line of its own: the same character, at least as many of
            // them, and nothing but space after.
            if byte == fence_byte && at_line_start(bytes, index) {
                let run = run_length(bytes, index, fence_byte);
                if run >= fence_len && only_space_to_eol(bytes, index + run) {
                    index += run;
                    while index < bytes.len() && bytes[index] != b'\n' {
                        index += 1;
                    }
                    fence = None;
                    continue;
                }
            }
            index += 1;
            continue;
        }
        if at_line_start(bytes, index) && (byte == b'`' || byte == b'~') {
            let run = run_length(bytes, index, byte);
            if run >= 3 {
                fence = Some((byte, run));
                index += run;
                continue;
            }
        }
        match byte {
            // A code span is not an image's home: skip to its closing run, or past the
            // opening one when nothing closes it.
            b'`' => {
                let run = run_length(bytes, index, b'`');
                index = match closing_run(bytes, index + run, b'`', run) {
                    Some(close) => close + run,
                    None => index + run,
                };
            }
            b'!' if bytes.get(index + 1) == Some(&b'[') && !is_escaped(bytes, index) => {
                if let Some((image, end)) = image_at(text, index) {
                    if text_start < index {
                        segments.push(Segment::Text(text[text_start..index].to_owned()));
                    }
                    segments.push(Segment::Image(image));
                    text_start = end;
                    index = end;
                } else {
                    index += 1;
                }
            }
            _ => index += 1,
        }
    }

    if segments.is_empty() {
        // S14's fast path: an answer with no image is its own whole text, untouched.
        return vec![Segment::Text(text.to_owned())];
    }
    if text_start < text.len() {
        segments.push(Segment::Text(text[text_start..].to_owned()));
    }
    segments
}

/// Whether `index` stands at the first thing on its line, indented by at most three spaces —
/// where a code fence may begin or end.
fn at_line_start(bytes: &[u8], index: usize) -> bool {
    let mut start = index;
    while start > 0 && bytes[start - 1] == b' ' && index - start < 3 {
        start -= 1;
    }
    start == 0 || bytes[start - 1] == b'\n'
}

/// How many `byte`s run from `index`.
fn run_length(bytes: &[u8], index: usize, byte: u8) -> usize {
    bytes[index..]
        .iter()
        .take_while(|candidate| **candidate == byte)
        .count()
}

/// Whether nothing but space stands between `index` and the end of its line.
fn only_space_to_eol(bytes: &[u8], index: usize) -> bool {
    bytes[index..]
        .iter()
        .take_while(|candidate| **candidate != b'\n')
        .all(|candidate| *candidate == b' ' || *candidate == b'\t')
}

/// The start of the next run of exactly `length` `byte`s at or after `from`.
fn closing_run(bytes: &[u8], from: usize, byte: u8, length: usize) -> Option<usize> {
    let mut index = from;
    while index < bytes.len() {
        if bytes[index] == byte {
            let run = run_length(bytes, index, byte);
            if run == length {
                return Some(index);
            }
            index += run;
        } else {
            index += 1;
        }
    }
    None
}

/// Whether an odd number of backslashes stands before `index`: the character is escaped, and
/// an escaped `!` is a letter of the answer, not an image's opening.
fn is_escaped(bytes: &[u8], index: usize) -> bool {
    let mut backslashes = 0;
    let mut cursor = index;
    while cursor > 0 && bytes[cursor - 1] == b'\\' {
        backslashes += 1;
        cursor -= 1;
    }
    backslashes % 2 == 1
}

/// The inline image beginning at `index`'s `!`, and the index just past it — or nothing when
/// the brackets or the destination do not close, in which case the renderer keeps the words.
fn image_at(text: &str, index: usize) -> Option<(MarkdownImage, usize)> {
    let bytes = text.as_bytes();
    let mut depth = 1usize;
    let mut cursor = index + 2;
    loop {
        match *bytes.get(cursor)? {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    let alt = &text[index + 2..cursor];
    let open = cursor + 1;
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut depth = 1usize;
    let mut cursor = open + 1;
    loop {
        match *bytes.get(cursor)? {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    let written = text[open + 1..cursor].trim();
    Some((
        MarkdownImage {
            alt: alt.to_owned(),
            source: classify_source(written),
        },
        cursor + 1,
    ))
}

/// S15's rule, and the whole of the policy: what this panel may do with a picture is decided
/// by what its source is, and only then. Nothing is rewritten — no percent-decoding, no
/// scheme invented — and what the panel does not take is kept as written.
fn classify_source(written: &str) -> ImageSource {
    if let Some(rest) = written.strip_prefix("file://") {
        // `file:///abs` has an empty host and stands for a path; `file://host/…` names a
        // machine this panel does not reach.
        if rest.starts_with('/') {
            return ImageSource::File(PathBuf::from(rest));
        }
    } else if let Some(rest) = written.strip_prefix("data:") {
        if let Some((mime_type, payload)) = rest.split_once(";base64,")
            && mime_type.starts_with("image/")
            && mime_type.len() > "image/".len()
        {
            return ImageSource::Data {
                mime_type: mime_type.to_owned(),
                base64: Arc::from(payload),
            };
        }
    } else if written.starts_with("http://") || written.starts_with("https://") {
        return ImageSource::Remote {
            url: written.to_owned(),
        };
    } else if written.starts_with('/') || written == "~" || written.starts_with("~/") {
        return ImageSource::File(PathBuf::from(written));
    }
    ImageSource::Unsupported {
        source: written.to_owned(),
    }
}
