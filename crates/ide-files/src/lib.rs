//! File-system listing and operations for the IDE's Files panel.
//!
//! This crate deliberately has no UI dependency: the window owns the panes,
//! the dialogs and the frame, while this crate owns what can be tested without
//! an egui context.

pub mod listing;
pub mod ops;

pub use listing::{
    Columns, Entry, SortMode, filter_matches, format_size, format_time, list_dir, mask_matches,
    sort_entries,
};
