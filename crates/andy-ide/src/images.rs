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

use crate::agent::ImageRef;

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
pub const DECODE_BUDGET_MS: u64 = 100;

/// The most image work one UI frame may carry, texture upload included: a design target (P8).
pub const FRAME_BUDGET_MS: u64 = 4;

/// Which era of the transcript a decode belongs to: moved on when the transcript is cleared or
/// dropped, so an answer from another era is discarded and never recreates an entry (A2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionGeneration(u64);

/// The content key of some original bytes: the SHA-256 of exactly those bytes (A2).
pub fn key(original: &[u8]) -> ContentKey {
    // Skeleton (card C4): no hashing yet.
    let _ = original;
    [0; 32]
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
    // Skeleton (card C3): no sizing math yet.
    let _ = (source_px, available_width, height_cap);
    Err(FitError::InvalidSource)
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
}

/// The human name for a supplied MIME type — `JPEG`, `WebP`, `GIF`, `PNG` — or the raw MIME
/// when it is not one of the formats the protocol delivers (A6: what arrived is named, never a
/// silent nothing).
pub fn format_name(mime: &str) -> String {
    // Skeleton (card C4).
    let _ = mime;
    String::new()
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
        // Skeleton (card C4).
        let _ = self;
        None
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
}

/// Runs one job to its answer. Called on the worker side only — the UI thread never calls this
/// (A2).
pub fn run_decode_job(job: DecodeJob) -> DecodeResult {
    // Skeleton (card C4): no decoding yet.
    DecodeResult {
        generation: job.generation,
        key: None,
        original: None,
        outcome: DecodeOutcome::Failed {
            reason: ImageFailure::CorruptPng,
        },
    }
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
    /// Decodes asked for and not answered, by the received base64 text.
    pending: HashSet<Arc<str>>,
    /// Jobs waiting for the worker side.
    queued: VecDeque<DecodeJob>,
    /// The era of the transcript this cache belongs to.
    generation: SessionGeneration,
    /// How many decode jobs have ever been asked for: the same content asks once.
    attempts: usize,
}

impl TranscriptImages {
    /// The cache the panel uses: its jobs run on one background worker per transcript, off the
    /// UI thread (A2).
    ///
    /// Skeleton (card C4): the placeholder body is [`Self::manual`]'s until the worker exists.
    pub fn new() -> Self {
        Self::manual()
    }

    /// The cache a host drives itself: jobs stay queued until the host pulls them with
    /// [`Self::next_job`] and files the answers with [`Self::apply_result`]. Constructing one
    /// starts no thread, which is also why this is the `Default`.
    pub fn manual() -> Self {
        Self {
            entries: HashMap::new(),
            resolved: HashMap::new(),
            keyless: HashMap::new(),
            pending: HashSet::new(),
            queued: VecDeque::new(),
            generation: SessionGeneration(0),
            attempts: 0,
        }
    }

    /// Records a line's image and asks for its content to be decoded, at most once per
    /// content: a repaint re-reads the entry, it never asks again (A2).
    pub fn request_image(&mut self, image: &ImageRef, generation: SessionGeneration) {
        // Skeleton (card C4).
        let _ = (image, generation);
    }

    /// Whether this line's decode is still on its way.
    pub fn is_pending(&self, image: &ImageRef) -> bool {
        // Skeleton (card C4).
        let _ = image;
        false
    }

    /// This line's standing, without any decode of our own: `None` until it has one.
    pub fn entry_of(&self, image: &ImageRef) -> Option<&ImageEntry> {
        // Skeleton (card C4).
        let _ = image;
        None
    }

    /// The next job for the worker side to run: `None` when there is nothing to do.
    pub fn next_job(&mut self) -> Option<DecodeJob> {
        // Skeleton (card C4).
        None
    }

    /// Files a worker's answer: a result from another era is discarded, and a key already held
    /// is checked against the bytes that arrived — a collision is surfaced, never shown as the
    /// other image (A2).
    pub fn apply_result(&mut self, result: DecodeResult) {
        // Skeleton (card C4).
        let _ = result;
    }

    /// Takes the worker's answers that have landed and files them. Returns how many landed.
    pub fn pump(&mut self) -> usize {
        // Skeleton (card C4).
        0
    }

    /// An entry by its content key.
    pub fn get(&self, key: &ContentKey) -> Option<&ImageEntry> {
        // Skeleton (card C4).
        let _ = key;
        None
    }

    /// Puts an entry under its key, refusing a key held by different bytes (A2).
    pub fn insert(&mut self, key: ContentKey, entry: ImageEntry) -> Result<(), CacheError> {
        // Skeleton (card C4).
        let _ = (key, entry);
        Ok(())
    }

    /// How many decode jobs this transcript has ever asked for.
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
        // Skeleton (card C4).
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
        // Skeleton (card C6): the prefill derivation is not written yet.
        let _ = (image, content_key);
        Self {
            // A3/S13: with no workspace root there is no default directory — the empty path
            // stands for "none chosen"; the form (card C6) says so and requires an explicit
            // directory before any write. The placeholder names that state instead of
            // inventing a directory.
            directory: default_directory.unwrap_or(Path::new("")).to_path_buf(),
            filename: String::new(),
            state: SaveFlowState::Editing,
        }
    }

    /// Where the save stands.
    pub fn state(&self) -> &SaveFlowState {
        &self.state
    }

    /// Cancels before the commit point: the form closes, and nothing is written — ever (A4).
    /// After a commit it changes nothing: that phase is not cancellable, and the form says so.
    pub fn cancel(&mut self) {
        // Skeleton (card C6).
    }

    /// Commits: `original` — exactly the bytes the agent delivered — is written to this
    /// directory under this name, without replacing anything already there. From here the flow
    /// stands at `Saving` until it is `Done` or `Failed` (A3, A4).
    pub fn commit(&mut self, original: Arc<[u8]>) {
        // Skeleton (card C6).
        let _ = original;
    }
}

/// Writes exactly `original` to `directory`/`filename`, without replacing anything that already
/// exists there: a uniquely created temporary file in the same directory, published without
/// replace, cleaned up when the publish fails (A3, A4).
pub fn save_original(
    directory: &Path,
    filename: &str,
    original: &[u8],
) -> Result<(), SaveError> {
    // Skeleton (card C6).
    let _ = (directory, filename, original);
    Err(SaveError::MissingDirectory)
}

/// The safest name a person could be offered for one image (A3): path components and control
/// characters stripped, and `.`/`..`/empty refused — `None` means "no suggestion; the person
/// types one".
pub fn sanitize_filename(raw: &str) -> Option<String> {
    // Skeleton (card C6).
    let _ = raw;
    None
}

/// The name the form is prefilled with (A3): the agent's explicit name if it gave one, else a
/// usable leaf of the source URI, else `image-<first 12 lowercase hex of the content
/// key>.<extension>`, the extension from the MIME map (`png`, `jpg`, `webp`, `gif`; `bin` when
/// the MIME is unknown). The unmodified source stays on screen next to it, whatever the
/// suggestion is.
pub fn suggested_filename(image: &ImageRef, content_key: Option<&ContentKey>) -> Option<String> {
    // Skeleton (card C6).
    let _ = (image, content_key);
    None
}
