//! The images of a conversation: fitted, decoded once, and saved exactly as they arrived.
//!
//! Spec-author skeleton (task `t_c79217ee`, PLAN cards C3–C6): the types, constants and
//! signatures of the chat-image contract, with placeholder bodies and no logic. Every public
//! item here is pinned by a frozen test in `image_tests.rs` or `image_gui_tests.rs` and mapped
//! to its acceptance criterion in `SPEC-NOTES.md`. Card C4 fills the cache and the worker, C3
//! the sizing, C6 the save; nothing here decides those cards' internals for them.
//!
//! Who owns what (ARCH, cache API): the UI thread owns this cache and every texture in it;
//! base64 decoding, hashing and PNG pixel decoding happen only on the worker side, inside
//! [`run_decode_job`]; the two sides meet only through [`DecodeJob`]s and [`DecodeResult`]s.
//! One cache belongs to one transcript (ARCH D4): it is dropped with it, and its generation
//! moves on so a late worker answer is discarded instead of resurrecting an entry.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use sha2::{Digest, Sha256};

use crate::agent::ImageRef;
use crate::markdown_images::MarkdownImage;

/// The identity of one image's content: SHA-256 over exactly the base64-decoded original file
/// bytes — never over the base64 text, a MIME, a URI, a filename, pixels or any resized
/// representation (A2, ARCH cache API).
pub type ContentKey = [u8; 32];

/// The tallest a thumbnail may stand, in logical points: one image must not fill the panel (A1).
pub const HEIGHT_CAP: f32 = 240.0;

/// The widest (and tallest) a decoded image may be, in pixels (A2 limits).
pub const MAX_DECODED_DIM: u32 = 4096;

/// The most decoded pixels accepted, checked before any allocation.
pub const MAX_PIXELS: u64 = 16_777_216;

/// The most bytes of decoded RGBA accepted.
pub const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;

/// The most encoded original bytes accepted.
pub const MAX_ENCODED_BYTES: usize = 32 * 1024 * 1024;

/// The background decode budget, in milliseconds: a design target stated as a number (P8), not
/// a measurement — no frozen test asserts a wall clock.
// P8 records these as targets the spec deliberately leaves unmeasured, so no code path reads
// them; the allow is per item, and removing it would mean inventing the wall clock P8 forbids.
#[allow(dead_code)]
pub const DECODE_BUDGET_MS: u64 = 100;

/// The most image work one UI frame may carry, texture upload included: a design target (P8).
// Same as above: a recorded frame budget with no measurement behind it (P8).
#[allow(dead_code)]
pub const FRAME_BUDGET_MS: u64 = 4;

/// Which era of the transcript a decode belongs to: moved on when the transcript is cleared or
/// dropped, so an answer from another era is discarded and never recreates an entry (A2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionGeneration(u64);

/// The content key of some original bytes: the SHA-256 of exactly those bytes (A2).
pub fn key(original: &[u8]) -> ContentKey {
    let mut hasher = Sha256::new();
    hasher.update(original);
    hasher.finalize().into()
}

/// Why a fit could not be computed: a placeholder error, never a division by zero (A1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitError {
    /// The source's dimensions are zero or otherwise unusable.
    InvalidSource,
    /// The available width or the height cap is not finite and positive.
    InvalidLimits,
}

/// The size an image is drawn at, in logical points (A1): scaled by
/// `min(1.0, available_width / w, height_cap / h)` — never upscaled, aspect preserved, neither
/// output beyond its limit, both finite and positive. Invalid input answers [`FitError`].
pub fn fit_image(
    source_px: (u32, u32),
    available_width: f32,
    height_cap: f32,
) -> Result<(f32, f32), FitError> {
    let (source_width, source_height) = source_px;
    if source_width == 0 || source_height == 0 {
        return Err(FitError::InvalidSource);
    }
    if !available_width.is_finite()
        || !height_cap.is_finite()
        || available_width <= 0.0
        || height_cap <= 0.0
    {
        return Err(FitError::InvalidLimits);
    }
    // Never upscale: the cap that binds is the narrower of the room, the height cap and 1.0.
    let scale = 1.0f32
        .min(available_width / source_width as f32)
        .min(height_cap / source_height as f32);
    Ok((source_width as f32 * scale, source_height as f32 * scale))
}

/// Why an image could not be shown, in the words its placeholder names (A5, A6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageFailure {
    /// The received text was not base64: no original bytes exist, so nothing can be saved.
    InvalidBase64,
    /// Nothing was received to show: the source is displayed, never fetched, and saving is
    /// disabled.
    MissingFile,
    /// The payload's PNG framing is broken, or it ended early: any decoded bytes stay saveable.
    CorruptPng,
    /// The header's dimensions are zero or otherwise unusable.
    InvalidDimensions,
    /// Over a limit of [`MAX_DECODED_DIM`], [`MAX_PIXELS`], [`MAX_RGBA_BYTES`] or
    /// [`MAX_ENCODED_BYTES`]: rejected before any allocation; any bytes stay saveable.
    SizeLimit,
    /// A format this build cannot decode — it decodes PNG only — named as supplied (A6).
    UnsupportedFormat { format: String },
    /// (task t_0aaee2f7) A file source that could not be read — missing, unreadable, or not a
    /// file: nothing was fetched to show, the source stays visible, and there are no bytes to
    /// save (A5, S17).
    UnreadableFile,
    /// (task t_0aaee2f7) An `http(s)` source: never loaded, on principle — no request is ever
    /// made, and the URL stays visible in the placeholder (A4, S15).
    ExternalUrl,
    /// (task t_0aaee2f7) A source this panel does not take — an unknown scheme, a relative
    /// path, a `file://` with a host, a `data:` that is not a base64 image — refused before
    /// anything is read; the source stays visible (A8, S15).
    UnsupportedSource,
}

/// The human name for a supplied MIME type — `JPEG`, `WebP`, `GIF`, `PNG` — or the raw MIME
/// when it is not one of the formats the protocol delivers (A6: what arrived is named, never a
/// silent nothing).
pub fn format_name(mime: &str) -> String {
    match mime {
        "image/png" => "PNG".to_owned(),
        "image/jpeg" => "JPEG".to_owned(),
        "image/webp" => "WebP".to_owned(),
        "image/gif" => "GIF".to_owned(),
        other => other.to_owned(),
    }
}

/// One image's standing in the cache: `Pending` becomes `Ready` or `Failed`, and a repaint
/// re-reads it — it never re-decodes (A2).
///
/// `Clone` is derived; `Debug` and `PartialEq` below are manual (S13): the `Ready` texture is
/// an opaque UI-thread artifact — `egui::TextureHandle` implements neither trait — so it is
/// never formatted and never compared. Two entries stand equal when their content stands
/// equal: same kept bytes and dimensions for `Ready`, same reason and kept bytes for `Failed`.
#[derive(Clone)]
pub enum ImageEntry {
    /// Asked for; the worker has not answered yet.
    ///
    /// The wait is tracked per line (S7), so nothing builds this standing yet; it stays part of
    /// the enum because the save path, the equality below and the formatting below all name it.
    #[allow(dead_code)]
    Pending,
    /// Decoded once: the original bytes (saved exactly as received, never re-encoded), their
    /// size, and the texture the UI thread uploaded — `None` until that upload, which is
    /// UI-thread work.
    Ready {
        original: Arc<[u8]>,
        dimensions: (u32, u32),
        texture: Option<egui::TextureHandle>,
    },
    /// Answered with a reason to show. `original` carries the base64-decoded payload whenever
    /// one exists: an image that cannot be drawn is still the agent's file, and stays saveable
    /// (A5).
    Failed {
        reason: ImageFailure,
        original: Option<Arc<[u8]>>,
    },
}

impl ImageEntry {
    /// The bytes a save would write, when there are any to write (A3, A5).
    pub fn save_bytes(&self) -> Option<&Arc<[u8]>> {
        match self {
            Self::Pending => None,
            Self::Ready { original, .. } => Some(original),
            Self::Failed { original, .. } => original.as_ref(),
        }
    }
}

/// S13: entries compare by the standing they name. The texture a frame happened to upload is
/// opaque and takes no part: whether the UI thread has uploaded one yet does not change what
/// the entry is — the same decoded content in the same size.
impl PartialEq for ImageEntry {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pending, Self::Pending) => true,
            (
                Self::Ready {
                    original: left_original,
                    dimensions: left_dimensions,
                    ..
                },
                Self::Ready {
                    original: right_original,
                    dimensions: right_dimensions,
                    ..
                },
            ) => left_original == right_original && left_dimensions == right_dimensions,
            (
                Self::Failed {
                    reason: left_reason,
                    original: left_original,
                },
                Self::Failed {
                    reason: right_reason,
                    original: right_original,
                },
            ) => left_reason == right_reason && left_original == right_original,
            _ => false,
        }
    }
}

/// S13: a diagnosis names the standing, the reason and how many bytes were kept — never the
/// bytes themselves (an original can be 32 MiB) and never the texture, which carries no
/// readable content at all.
impl std::fmt::Debug for ImageEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pending => f.write_str("Pending"),
            Self::Ready {
                original,
                dimensions,
                ..
            } => write!(
                f,
                "Ready {{ original: {} bytes, dimensions: {dimensions:?} }}",
                original.len()
            ),
            Self::Failed { reason, original } => match original {
                Some(bytes) => write!(
                    f,
                    "Failed {{ reason: {reason:?}, original: {} bytes }}",
                    bytes.len()
                ),
                None => write!(f, "Failed {{ reason: {reason:?}, original: none }}"),
            },
        }
    }
}

/// A cache insert that would have shown the wrong image: surfaced, never guessed (A2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheError {
    /// The key is already held by different original bytes.
    Collision,
}

/// One decode, handed to the worker side: nothing here borrows the cache or egui (ARCH, cache
/// API). `PartialEq` (S13) is derived — a job is the image and the era it was asked in, both
/// comparable — so a test can assert the queue holds nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodeJob {
    /// The line's image, exactly as received.
    pub image: ImageRef,
    /// The transcript era the request belongs to.
    pub generation: SessionGeneration,
}

/// A worker's answer for one job.
#[derive(Clone, Debug)]
pub struct DecodeResult {
    /// The era the job was asked in: a result from another era is discarded (A2).
    pub generation: SessionGeneration,
    /// The content key, when the payload decoded to bytes at all.
    pub key: Option<ContentKey>,
    /// The decoded original bytes, when there are any: immutable, saved exactly as received.
    pub original: Option<Arc<[u8]>>,
    /// What became of the decode.
    pub outcome: DecodeOutcome,
}

/// What a worker found. Base64 decoding, hashing, limit checks and PNG pixel decoding happen
/// only on the worker side, inside [`run_decode_job`] (A2).
#[derive(Clone, Debug)]
pub enum DecodeOutcome {
    /// Decoded: the pixels for the UI thread to upload, and their size.
    Decoded { pixels: image::RgbaImage },
    /// Not decoded, with the reason the placeholder names; the result's `original` says whether
    /// any bytes were kept.
    Failed { reason: ImageFailure },
    /// (task t_0aaee2f7, S19) The content was already decoded — by the other door, or an
    /// earlier job in the same era: no second pixel decode happens, the bytes are kept for
    /// saving, and the line is filed under the entry the key already holds. Only
    /// [`run_source_job`] answers this; the image-block door never does.
    Known,
}

/// The bytes of a PNG's IHDR header after the 8-byte signature, as a flat slice — the four
/// width and height bytes, which is all the limit checks need, and nothing more.
fn png_header_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 8 + 4 + 4 + 13 {
        return None;
    }
    // Signature, then the first chunk: 4 length bytes, "IHDR", 13 data bytes.
    if bytes[..8] != [137, 80, 78, 71, 13, 10, 26, 10] {
        return None;
    }
    if &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// Runs one job to its answer. Called on the worker side only — the UI thread never calls this
/// (A2).
pub fn run_decode_job(job: DecodeJob) -> DecodeResult {
    let generation = job.generation;
    let image = &job.image;

    // Nothing received: the source is displayed, never fetched — no filename, no bytes, no save.
    if image.encoded_data.trim().is_empty() {
        return DecodeResult {
            generation,
            key: None,
            original: None,
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::MissingFile,
            },
        };
    }

    // Base64, exactly as the wire carried it.
    let bytes = match base64::engine::general_purpose::STANDARD.decode(image.encoded_data.as_ref())
    {
        Ok(bytes) => bytes,
        Err(_) => {
            return DecodeResult {
                generation,
                key: None,
                original: None,
                outcome: DecodeOutcome::Failed {
                    reason: ImageFailure::InvalidBase64,
                },
            };
        }
    };

    // The content key is the SHA-256 of exactly these bytes (A2) — computed once, kept
    // exactly as received.
    let content_key = key(&bytes);

    // A format this build cannot decode is named by the MIME it arrived with, before the
    // bytes are inspected at all (A6).
    if image.mime_type != "image/png" {
        // The received bytes are kept saveable, whatever this build does with them (A5).
        return DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::UnsupportedFormat {
                    format: format_name(&image.mime_type),
                },
            },
        };
    }

    // The encoded payload is capped before any parsing or allocation (A2 limits).
    if bytes.len() > MAX_ENCODED_BYTES {
        return DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::SizeLimit,
            },
        };
    }

    // The dimensions are checked from the header, before any pixel is allocated (A2).
    let Some((width, height)) = png_header_dimensions(&bytes) else {
        return DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::CorruptPng,
            },
        };
    };
    if width == 0 || height == 0 {
        return DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::InvalidDimensions,
            },
        };
    }
    if width > MAX_DECODED_DIM || height > MAX_DECODED_DIM {
        return DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::SizeLimit,
            },
        };
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_PIXELS {
        return DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::SizeLimit,
            },
        };
    }
    if pixels * 4 > MAX_RGBA_BYTES as u64 {
        return DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::SizeLimit,
            },
        };
    }

    // A genuine PNG decodes; anything else is named as what it is.
    match image::load_from_memory_with_format(&bytes, image::ImageFormat::Png) {
        Ok(decoded) => DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Decoded {
                pixels: decoded.to_rgba8(),
            },
        },
        Err(_) => DecodeResult {
            generation,
            key: Some(content_key),
            original: Some(Arc::from(bytes)),
            outcome: DecodeOutcome::Failed {
                reason: ImageFailure::CorruptPng,
            },
        },
    }
}

/// The content keys the worker side has already decoded, whichever door they came in by
/// (task t_0aaee2f7, S19): the same file that arrives by Markdown link after its image
/// block — or the other way round within one era — is answered, not decoded again. The
/// worker loop records every answer's key here; [`run_source_job`] consults it before any
/// pixel work. The reverse-order double decode on the image-block door is the known bound
/// the previous cycle's S5 already recorded: no second entry, no second texture, one key.
#[derive(Default)]
pub struct KnownContent {
    /// The keys whose pixels this transcript's worker has already produced.
    keys: HashSet<ContentKey>,
}

impl KnownContent {
    /// Whether this content was already decoded.
    pub fn contains(&self, key: &ContentKey) -> bool {
        todo!("S19 (A3/A5): the decoded-content registry — the coder's source-read card fills this")
    }

    /// Records one decoded content key. Idempotent.
    pub fn record(&mut self, key: &ContentKey) {
        todo!("S19 (A3/A5): the decoded-content registry — the coder's source-read card fills this")
    }
}

/// One source read, handed to the worker side (task t_0aaee2f7): the Markdown door's half of
/// what [`DecodeJob`] is the image-block half of. `PartialEq` is derived — the frozen tests
/// assert the queue holds nothing, exactly as they do for `DecodeJob` (S13's rule).
#[derive(Clone, Debug, PartialEq)]
pub struct SourceJob {
    /// The Markdown image, exactly as parsed.
    pub image: MarkdownImage,
    /// The transcript era the request belongs to.
    pub generation: SessionGeneration,
}

/// Reads one Markdown image's source and answers with the same words an image block's answer
/// uses (task t_0aaee2f7, S17). Called on the worker side only — the UI thread never calls
/// this (ARCH D5): the frame does not wait for a file.
///
/// The order is the policy, and every check lands before the memory it guards: a `File` is
/// home-expanded ([`expand_home`]), size-checked by its metadata against
/// [`MAX_ENCODED_BYTES`], then read — a missing, unreadable or non-file source answers
/// [`ImageFailure::UnreadableFile`] with no bytes kept; the bytes are hashed with [`key`], a
/// key the registry already knows answers [`DecodeOutcome::Known`] with no second decode; the
/// MIME a file claims comes from its extension (`png`, `jpg`/`jpeg`, `webp`, `gif`; anything
/// else claims nothing and is tried as PNG), and a non-PNG claim answers
/// [`ImageFailure::UnsupportedFormat`] with the bytes kept saveable — then the same
/// dimension, pixel and byte limits [`run_decode_job`] enforces, and the same decode. A
/// `Data` source never touches a file: its base64 text is length-checked against the implied
/// [`MAX_ENCODED_BYTES`] before it is decoded at all, then it walks the identical path.
///
/// Placeholder: no reading, hashing or decoding exists here yet. The frozen tests in
/// `markdown_image_tests.rs` drive it by hand and turn green when the coder's source-read
/// card fills this.
pub fn run_source_job(job: SourceJob, home: Option<&Path>, known: &KnownContent) -> DecodeResult {
    todo!("S17 (A1/A2/A4/A5/A6): the source read — the coder's source-read card fills this")
}

/// Where a `~/…` path stands: the given home, when there is one (S15/S17). A path that does
/// not start with `~` is itself; `~` alone is the home; `~name/…` — another user's home — is
/// not this panel's to guess and answers `None`. Pure: the worker passes the home it holds,
/// and the frozen tests pass their own, so no test ever reads an environment variable.
pub fn expand_home(path: &Path, home: Option<&Path>) -> Option<PathBuf> {
    todo!("S17 (A1/A5): the home expansion — the coder's source-read card fills this")
}

/// The images of one session transcript: one cache per transcript, never a process-wide
/// singleton, dropped with the conversation it belongs to (ARCH D4). The UI thread calls every
/// method; the worker side pulls [`Self::next_job`] and its answers come back through
/// [`Self::apply_result`].
pub struct TranscriptImages {
    /// Entries by content key.
    entries: HashMap<ContentKey, ImageEntry>,
    /// Each line whose content resolved to a key: a repaint finds its entry without any work.
    /// MIME and source stay per line; only content is shared (ARCH, cache API).
    resolved: HashMap<ImageRef, ContentKey>,
    /// Lines that failed without any bytes to key by — invalid base64, nothing received —
    /// still have a standing to show.
    keyless: HashMap<ImageRef, ImageEntry>,
    /// Lines waiting on a decode, by the base64 text they were asked for. A line is filed here
    /// on its first appearance (A2: the same content asks once, ever) and unfiled by the answer
    /// that settles it.
    waiting: HashMap<Arc<str>, Vec<ImageRef>>,
    /// The content key a received base64 text stands under, once its answer landed: a line that
    /// arrives after this is recorded reads the shared entry without asking again.
    by_text: HashMap<Arc<str>, ContentKey>,
    /// Jobs waiting for the worker side.
    queued: VecDeque<DecodeJob>,
    /// The jobs in flight — one per answered job, in the same order, so an answer is filed
    /// against the lines that waited on it.
    in_flight: VecDeque<DecodeJob>,
    /// The pixels of ready entries: held only from the answer until the UI thread uploads the
    /// texture, then released (A2, uncompressed size).
    pixels: HashMap<ContentKey, image::RgbaImage>,
    /// The era of the transcript this cache belongs to.
    generation: SessionGeneration,
    /// How many decode jobs this transcript has ever asked for.
    attempts: usize,
    /// The background worker, present in [`Self::new`] and absent in [`Self::manual`].
    worker: Option<Worker>,
}

/// The background worker behind [`TranscriptImages::new`]: one thread per transcript, fed by a
/// channel, answering on another. The thread is detached: when the cache is dropped its send
/// half closes, the receive loop ends, and the thread exits — no join blocks the UI thread.
struct Worker {
    job_tx: std::sync::mpsc::Sender<DecodeJob>,
    answer_rx: std::sync::mpsc::Receiver<DecodeResult>,
}

impl Worker {
    fn spawn() -> Self {
        let (job_tx, job_rx) = std::sync::mpsc::channel::<DecodeJob>();
        let (answer_tx, answer_rx) = std::sync::mpsc::channel::<DecodeResult>();
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                if answer_tx.send(run_decode_job(job)).is_err() {
                    break;
                }
            }
        });
        Worker { job_tx, answer_rx }
    }
}

impl TranscriptImages {
    /// The cache the panel uses: its jobs run on one background worker per transcript, off the
    /// UI thread (A2). A dropped transcript drops the worker; an answer from another era is
    /// discarded rather than filed. The design is a design target (P8), not a measurement.
    pub fn new() -> Self {
        Self {
            worker: Some(Worker::spawn()),
            ..Self::manual()
        }
    }

    /// The cache a host drives itself: jobs stay queued until the host pulls them with
    /// [`Self::next_job`] and files the answers with [`Self::apply_result`]. Constructing one
    /// starts no thread, which is also why this is the `Default`.
    pub fn manual() -> Self {
        Self {
            entries: HashMap::new(),
            resolved: HashMap::new(),
            keyless: HashMap::new(),
            waiting: HashMap::new(),
            by_text: HashMap::new(),
            queued: VecDeque::new(),
            in_flight: VecDeque::new(),
            pixels: HashMap::new(),
            generation: SessionGeneration(0),
            attempts: 0,
            worker: None,
        }
    }

    /// Records a line's image and asks for its content to be decoded, at most once per
    /// content: a repaint re-reads the entry, it never asks again (A2).
    pub fn request_image(&mut self, image: &ImageRef, generation: SessionGeneration) {
        if generation != self.generation {
            return;
        }
        if self.resolved.contains_key(image) || self.keyless.contains_key(image) {
            return;
        }
        let text = image.encoded_data.clone();
        // The content is already decoded: read the shared entry without asking again.
        if let Some(&content_key) = self.by_text.get(text.as_ref()) {
            self.resolved.insert(image.clone(), content_key);
            return;
        }
        let lines = self.waiting.entry(text.clone()).or_default();
        if lines.contains(image) {
            return;
        }
        lines.push(image.clone());
        // Only the first line waiting on a content asks for a decode.
        if lines.len() > 1 {
            return;
        }
        self.attempts += 1;
        let job = DecodeJob {
            image: image.clone(),
            generation: self.generation,
        };
        if let Some(worker) = &self.worker {
            self.in_flight.push_back(job.clone());
            let _ = worker.job_tx.send(job);
        } else {
            self.queued.push_back(job);
        }
    }

    /// Whether this line's decode is still on its way.
    // The second half of S7's line-to-entry resolution. The panel's placeholder path reads the
    // absence of an entry (`entry_of`) instead, so nothing calls it yet; per item, not crate-wide.
    #[allow(dead_code)]
    pub fn is_pending(&self, image: &ImageRef) -> bool {
        if self.resolved.contains_key(image) || self.keyless.contains_key(image) {
            return false;
        }
        self.waiting.values().any(|lines| lines.contains(image))
    }

    /// This line's standing, without any decode of our own: `None` until it has one.
    pub fn entry_of(&self, image: &ImageRef) -> Option<&ImageEntry> {
        if let Some(content_key) = self.resolved.get(image) {
            return self.entries.get(content_key);
        }
        self.keyless.get(image)
    }

    /// The next job for the worker side to run: `None` when there is nothing to do.
    // S8's seam: the frozen tests drive the worker side of the queue by hand through it; a bin
    // build without its test target has no other caller.
    #[allow(dead_code)]
    pub fn next_job(&mut self) -> Option<DecodeJob> {
        let job = self.queued.pop_front()?;
        self.in_flight.push_back(job.clone());
        Some(job)
    }

    /// Files a worker's answer: a result from another era is discarded, and a key already held
    /// is checked against the bytes that arrived — a collision is surfaced, never shown as the
    /// other image (A2).
    pub fn apply_result(&mut self, result: DecodeResult) {
        if result.generation != self.generation {
            return;
        }
        // The job this answer belongs to is the one the cache is waiting on, oldest first.
        let Some(job) = self.in_flight.pop_front() else {
            return;
        };
        let text = job.image.encoded_data.clone();
        let lines = self.waiting.remove(text.as_ref()).unwrap_or_default();
        match result.key {
            Some(content_key) => {
                let entry = match result.outcome {
                    // (task t_0aaee2f7, S19) The image-block door never answers `Known` — its
                    // jobs run in `run_decode_job`, which cannot produce one — so a wire answer
                    // claiming it is not this door's to file: dropped, never guessed at. The
                    // source door files its `Known` answers in `apply_source_result`.
                    DecodeOutcome::Known => return,
                    DecodeOutcome::Decoded { pixels } => {
                        let dimensions = (pixels.width(), pixels.height());
                        self.pixels.insert(content_key, pixels);
                        ImageEntry::Ready {
                            original: result
                                .original
                                .clone()
                                .expect("a decoded answer keeps its original bytes"),
                            dimensions,
                            texture: None,
                        }
                    }
                    DecodeOutcome::Failed { reason } => ImageEntry::Failed {
                        reason,
                        original: result.original.clone(),
                    },
                };
                // A key already held by different bytes is surfaced, never shown as the
                // other image. Identical content keeps the existing entry untouched.
                let _ = self.insert(content_key, entry);
                self.by_text.insert(text, content_key);
                for line in lines {
                    self.resolved.insert(line, content_key);
                }
            }
            None => {
                let (reason, original) = match result.outcome {
                    DecodeOutcome::Failed { reason } => (reason, result.original.clone()),
                    DecodeOutcome::Decoded { .. } => {
                        // Nothing to key by, so nothing is decoded.
                        return;
                    }
                    // (task t_0aaee2f7, S19) The wire door never answers `Known`, and a
                    // keyless answer is never content: nothing to file either way.
                    DecodeOutcome::Known => return,
                };
                let entry = ImageEntry::Failed { reason, original };
                for line in lines {
                    self.keyless.insert(line, entry.clone());
                }
            }
        }
    }

    /// Takes the worker's answers that have landed and files them. Returns how many landed.
    pub fn pump(&mut self) -> usize {
        let mut answers = Vec::new();
        if let Some(worker) = &self.worker {
            while let Ok(result) = worker.answer_rx.try_recv() {
                answers.push(result);
            }
        }
        let landed = answers.len();
        for result in answers {
            self.apply_result(result);
        }
        landed
    }

    /// An entry by its content key.
    // Read by the frozen cache tests; the panel resolves a line through `entry_of` instead.
    #[allow(dead_code)]
    pub fn get(&self, key: &ContentKey) -> Option<&ImageEntry> {
        self.entries.get(key)
    }

    /// Puts an entry under its key, refusing a key held by different bytes (A2).
    pub fn insert(&mut self, key: ContentKey, entry: ImageEntry) -> Result<(), CacheError> {
        if let Some(existing) = self.entries.get(&key) {
            if *existing == entry {
                return Ok(());
            }
            return Err(CacheError::Collision);
        }
        self.entries.insert(key, entry);
        Ok(())
    }

    /// How many decode jobs this transcript has ever asked for.
    // S5's counter, asserted by the frozen cache tests; no bin-build caller.
    #[allow(dead_code)]
    pub fn decode_attempts(&self) -> usize {
        self.attempts
    }

    /// The transcript era this cache is in.
    pub fn generation(&self) -> SessionGeneration {
        self.generation
    }

    /// Drops every entry with the transcript it belonged to, and moves to a new era so a late
    /// worker answer is discarded rather than filed against a conversation that is gone (A2).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.resolved.clear();
        self.keyless.clear();
        self.waiting.clear();
        self.by_text.clear();
        self.queued.clear();
        self.in_flight.clear();
        self.pixels.clear();
        self.generation = SessionGeneration(self.generation.0 + 1);
    }

    /// The content key a line's image stands under, when it has one — the save flow reads it
    /// to prefill the target name.
    pub fn content_key_of(&self, image: &ImageRef) -> Option<ContentKey> {
        self.resolved.get(image).copied()
    }

    /// The pixels of this line's ready entry, while the texture has not been created.
    pub fn texture_pixels(&self, image: &ImageRef) -> Option<(ContentKey, &image::RgbaImage)> {
        let content_key = self.resolved.get(image)?;
        let pixels = self.pixels.get(content_key)?;
        Some((*content_key, pixels))
    }

    /// Files the texture [`egui::Context::load_texture`] returned for this key.
    pub fn set_texture(&mut self, key: ContentKey, handle: egui::TextureHandle) {
        if let Some(ImageEntry::Ready { texture, .. }) = self.entries.get_mut(&key) {
            *texture = Some(handle);
        }
    }

    /// Drops the pixels after the texture has been created (A2: no uncompressed bytes held
    /// once the texture exists).
    pub fn clear_pixels(&mut self, key: &ContentKey) {
        self.pixels.remove(key);
    }

    // --- The Markdown door (task t_0aaee2f7, S18) ---
    //
    // Mirrors of the image-block door's methods, one seam per step of the same corridor:
    // a Markdown image is identified by itself (the way an `ImageRef` identifies a block's
    // line), its source's own text is what a read is deduplicated by, and its content is
    // filed under the same [`ContentKey`] a block's content is — one entry per file, however
    // it arrived. The existing methods above are frozen-tested as they stand; these are the
    // coder's cache-seam card to fill.

    /// Records a Markdown image and asks for its source to be read and decoded, at most once
    /// per source text: a repaint re-reads the standing, it never reads the file again
    /// (A3, S18). A remote or refused source is never dispatched — its standing is filed
    /// here, on the UI thread, with no job in any queue, which is the whole of A4's proof:
    /// there is nothing a worker could fetch with.
    pub fn request_source(&mut self, image: &MarkdownImage, generation: SessionGeneration) {
        todo!(
            "S18 (A1/A3/A4): the Markdown door's request — the coder's cache-seam card fills this"
        )
    }

    /// This Markdown image's standing, without any work of its own: `None` until it has one
    /// (S18).
    pub fn entry_of_source(&self, image: &MarkdownImage) -> Option<&ImageEntry> {
        todo!("S18 (A5): the Markdown door's standing — the coder's cache-seam card fills this")
    }

    /// The next source job for the worker side to run: `None` when there is nothing to do.
    /// The manual-cache seam the frozen tests drive by hand, as they drive [`Self::next_job`]
    /// for the image-block door (S18).
    pub fn next_source_job(&mut self) -> Option<SourceJob> {
        todo!("S18 (A3): the Markdown door's queue — the coder's cache-seam card fills this")
    }

    /// Files a source job's answer (S18, S19): a result from another era is discarded; a
    /// `Known` answer resolves the line under the entry its key already holds without filing
    /// anything of its own; a failure without bytes keeps its standing per line, the way
    /// [`Self::apply_result`] keeps the image-block door's.
    pub fn apply_source_result(&mut self, result: DecodeResult) {
        todo!("S18 (A3/A5): the Markdown door's filing — the coder's cache-seam card fills this")
    }

    /// The content key a Markdown image stands under, when it has one — the save flow reads
    /// it to prefill the target name (A7, S21).
    pub fn content_key_of_source(&self, image: &MarkdownImage) -> Option<ContentKey> {
        todo!("S18 (A7): the Markdown door's key — the coder's cache-seam card fills this")
    }

    /// The pixels of this Markdown image's ready entry, while the texture has not been
    /// created (S18) — the upload path's other half.
    pub fn texture_pixels_source(
        &self,
        image: &MarkdownImage,
    ) -> Option<(ContentKey, &image::RgbaImage)> {
        todo!("S18 (A1): the Markdown door's pixels — the coder's cache-seam card fills this")
    }

    /// How many source jobs this transcript has ever dispatched: the S5 mirror for the
    /// Markdown door — what the frozen tests count to prove one read per source and no read
    /// at all for a URL (A3, A4).
    pub fn source_attempts(&self) -> usize {
        todo!(
            "S18 (A3/A4): the Markdown door's dispatch count — the coder's cache-seam card fills this"
        )
    }
}

impl Default for TranscriptImages {
    /// The no-side-effects construction: starting a worker is [`Self::new`]'s business.
    fn default() -> Self {
        Self::manual()
    }
}

/// Why a save could not write. Each is shown in the form; none is a panic (A4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The target exists: choosing a different name is the cure; an overwrite never is.
    TargetExists,
    /// The chosen directory is missing or not a directory.
    MissingDirectory,
    /// The directory refused the write.
    PermissionDenied,
    /// The no-replace publish failed; whatever the cleanup then failed to remove is named here.
    PublishFailed(String),
}

/// Where a save stands. `Editing` is the only phase Cancel is offered in (ARCH D7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveFlowState {
    /// The form is open: the directory and the name are on screen, and nothing is written yet.
    Editing,
    /// Cancelled before the commit point: closed, and nothing was written.
    Cancelled,
    /// The write has begun: Cancel is disabled, and the outcome is success or a surfaced error.
    Saving,
    /// The bytes are on disk under the chosen name.
    Done,
    /// The write did not happen: the reason is on screen, the source is still visible, and the
    /// form allows another try.
    Failed(SaveError),
}

/// The in-panel save form, as the state machine the form renders (ARCH D7): directory and file
/// name on screen before any write, cancellation before the commit point only, and a write that
/// never replaces what is already there.
#[derive(Clone, Debug)]
pub struct SaveFlow {
    /// The directory the person chose or accepted, editable.
    pub directory: PathBuf,
    /// The file name, prefilled with the suggestion and editable.
    pub filename: String,
    state: SaveFlowState,
}

impl SaveFlow {
    /// Opens the form for one image: `default_directory` is the current workspace root when
    /// there is one — with none, the form says so and requires an explicit directory (A3).
    pub fn open(
        image: &ImageRef,
        content_key: Option<&ContentKey>,
        default_directory: Option<&Path>,
    ) -> Self {
        Self {
            // A3/S13: with no workspace root there is no default directory — the empty path
            // stands for "none chosen"; the form says so and requires an explicit directory
            // before any write.
            directory: default_directory.unwrap_or(Path::new("")).to_path_buf(),
            filename: suggested_filename(image, content_key).unwrap_or_default(),
            state: SaveFlowState::Editing,
        }
    }

    /// Opens the same form for one Markdown image (task t_0aaee2f7, A7, S21): the same
    /// heading, the same buttons, the same write — one form for both doors, prefilled by
    /// [`suggested_filename_source`] and with the workspace root as the default directory,
    /// when there is one. With none, the empty path stands for "none chosen", exactly as the
    /// image-block door's form does (S13).
    pub fn open_source(
        image: &MarkdownImage,
        content_key: Option<&ContentKey>,
        default_directory: Option<&Path>,
    ) -> Self {
        todo!("S21 (A7): the Markdown door's save form — the coder's save-seam card fills this")
    }

    /// Where the save stands.
    pub fn state(&self) -> &SaveFlowState {
        &self.state
    }

    /// Cancels before the commit point: the form closes, and nothing is written — ever (A4).
    /// After a commit it changes nothing: that phase is not cancellable, and the form says so.
    pub fn cancel(&mut self) {
        if matches!(self.state, SaveFlowState::Editing) {
            self.state = SaveFlowState::Cancelled;
        }
    }

    /// Commits: `original` — exactly the bytes the agent delivered — is written to this
    /// directory under this name, without replacing anything already there. From here the flow
    /// stands at `Saving` until it is `Done` or `Failed` (A3, A4).
    pub fn commit(&mut self, original: Arc<[u8]>) {
        // Only a form that is still in the pre-commit phase commits; after a commit the
        // phase has passed and the flow stands as it did.
        if !matches!(
            self.state,
            SaveFlowState::Editing | SaveFlowState::Failed(_)
        ) {
            return;
        }
        self.state = SaveFlowState::Saving;
        match save_original(&self.directory, &self.filename, &original) {
            Ok(()) => self.state = SaveFlowState::Done,
            Err(error) => self.state = SaveFlowState::Failed(error),
        }
    }
}

/// Writes exactly `original` to `directory`/`filename`, without replacing anything that already
/// exists there: a uniquely created temporary file in the same directory, published without
/// replace, cleaned up when the publish fails (A3, A4).
pub fn save_original(directory: &Path, filename: &str, original: &[u8]) -> Result<(), SaveError> {
    if !directory.is_dir() {
        return Err(SaveError::MissingDirectory);
    }
    let Some(safe_name) = sanitize_filename(filename) else {
        return Err(SaveError::PublishFailed(
            "the file name is not usable as written".to_owned(),
        ));
    };
    let target = directory.join(&safe_name);
    // A uniquely named temporary file in the same directory, written in full, then published
    // without replace: a temporary file that is never published is removed on drop, so a
    // failed publish can never leave one behind (A3/A4).
    let mut tempfile =
        tempfile::NamedTempFile::new_in(directory).map_err(|_| SaveError::PermissionDenied)?;
    use std::io::Write as _;
    tempfile
        .write_all(original)
        .map_err(|_| SaveError::PermissionDenied)?;
    tempfile
        .persist_noclobber(&target)
        .map(|_| ())
        .map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                SaveError::TargetExists
            } else {
                SaveError::PublishFailed(error.error.to_string())
            }
        })
}

/// The safest name a person could be offered for one image (A3): path components and control
/// characters stripped, and `.`/`..`/empty refused — `None` means "no suggestion; the person
/// types one".
pub fn sanitize_filename(raw: &str) -> Option<String> {
    let stripped: String = raw.chars().filter(|c| !c.is_control()).collect();
    let leaf = stripped.rsplit(['/', '\\']).next().unwrap_or_default();
    if leaf.is_empty() || leaf == "." || leaf == ".." {
        None
    } else {
        Some(leaf.to_owned())
    }
}

/// The name the form is prefilled with (A3): the agent's explicit name if it gave one, else a
/// usable leaf of the source URI, else `image-<first 12 lowercase hex of the content
/// key>.<extension>`, the extension from the MIME map (`png`, `jpg`, `webp`, `gif`; `bin` when
/// the MIME is unknown). The unmodified source stays on screen next to it, whatever the
/// suggestion is.
pub fn suggested_filename(image: &ImageRef, content_key: Option<&ContentKey>) -> Option<String> {
    // The agent's own name: usable, the suggestion; not usable, it falls through (S10).
    if let Some(agent_name) = image.agent_filename.as_deref()
        && let Some(safe) = sanitize_filename(agent_name)
    {
        return Some(safe);
    }
    // A usable leaf of the source URI. `data:` is not a source — its content is already the
    // payload, not a file — and yields nothing to prefill with.
    if let Some(uri) = image.source_uri.as_deref()
        && !uri.starts_with("data:")
    {
        let leaf = uri.rsplit('/').next().unwrap_or_default();
        if let Some(safe) = sanitize_filename(leaf) {
            return Some(safe);
        }
    }
    // The content's own name: twelve hex of the key and the MIME's extension.
    let key = content_key?;
    let hex: String = key
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let extension = match image.mime_type.as_str() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "bin",
    };
    Some(format!("image-{hex}.{extension}"))
}

/// The name the form is prefilled with for one Markdown image (task t_0aaee2f7, A7, S21): the
/// sanitized alt first — the caption is the agent's own name for its picture — then a usable
/// leaf of a file source, then `image-<first 12 lowercase hex of the content key>.<ext>`,
/// the extension from the source's claimed MIME by the map S1 already fixed. A `data:`
/// source yields no leaf — its content is already the payload, not a file — and the alt,
/// unusable, falls through rather than being dropped wholesale (S10's rule, this door's
/// order). The unmodified source stays on screen next to whatever the suggestion is.
pub fn suggested_filename_source(
    image: &MarkdownImage,
    content_key: Option<&ContentKey>,
) -> Option<String> {
    todo!("S21 (A7): the Markdown door's suggestion — the coder's save-seam card fills this")
}
