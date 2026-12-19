//! File-system listing and operations for the IDE's Files panel.
//!
//! This crate deliberately has no UI dependency: the window owns the panes,
//! the dialogs and the frame, while this crate owns what can be tested without
//! an egui context.

pub mod archive;
pub mod listing;
pub mod ops;

pub use archive::{
    ArchiveEntry, ArchiveError, ArchiveKind, archive_name, describe, entries_in_dir,
    format_listing, inner_file_name, is_archive, join_inner, kind, list_archive,
    list_archive_within, parent_inner, read_entry,
};
pub use listing::{
    Columns, Entry, SortMode, filter_matches, format_size, format_time, list_dir, mask_matches,
    sort_entries,
};
