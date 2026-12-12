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
    todo!("S14/S15 (A8): the Markdown-image parser — the coder's parser card fills this")
}
