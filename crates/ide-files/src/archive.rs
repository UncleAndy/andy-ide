//! Archive browsing and extraction for the Files panel. Listing and reading
//! share one small `ArchiveKind` vocabulary so the pane, the preview and the
//! copy worker agree on what an archive is.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use sevenz_rust::{Password, SevenZReader};
use tar::Archive as TarArchive;
use zip::ZipArchive;

/// The archive formats understood by the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZstd,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    SevenZ,
    Rar,
    Ar,
}

impl ArchiveKind {
    pub fn description(self) -> &'static str {
        match self {
            ArchiveKind::Zip => "Zip archive data",
            ArchiveKind::Tar => "POSIX tar archive",
            ArchiveKind::TarGz => "gzip compressed tar archive",
            ArchiveKind::TarBz2 => "bzip2 compressed tar archive",
            ArchiveKind::TarXz => "XZ compressed tar archive",
            ArchiveKind::TarZstd => "Zstandard compressed tar archive",
            ArchiveKind::Gzip => "gzip compressed data",
            ArchiveKind::Bzip2 => "bzip2 compressed data",
            ArchiveKind::Xz => "XZ compressed data",
            ArchiveKind::Zstd => "Zstandard compressed data",
            ArchiveKind::SevenZ => "7-zip archive data",
            ArchiveKind::Rar => "RAR archive data",
            ArchiveKind::Ar => "Unix ar archive",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// Full path inside the archive, with `/` separators and no leading slash.
    pub inner: String,
    /// The last component, used by the pane listing.
    pub name: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveError {
    Unsupported(String),
    Corrupt(String),
    Io(String),
    TimedOut,
    NotFound(String),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArchiveError::Unsupported(message) => write!(f, "unsupported archive: {message}"),
            ArchiveError::Corrupt(message) => write!(f, "damaged archive: {message}"),
            ArchiveError::Io(message) => write!(f, "archive I/O error: {message}"),
            ArchiveError::TimedOut => write!(f, "archive listing took more than 3 seconds"),
            ArchiveError::NotFound(name) => write!(f, "no such entry in archive: {name}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

impl From<io::Error> for ArchiveError {
    fn from(error: io::Error) -> Self {
        ArchiveError::Io(error.to_string())
    }
}

/// Whether `path` names an archive or a compressed single file.
pub fn is_archive(path: &Path) -> bool {
    kind(path).is_some()
}

/// Recognizes an archive by a compound extension, an ordinary extension, or
/// magic bytes when the name says nothing.
pub fn kind(path: &Path) -> Option<ArchiveKind> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return Some(ArchiveKind::TarGz);
    }
    if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") || name.ends_with(".tbz") {
        return Some(ArchiveKind::TarBz2);
    }
    if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        return Some(ArchiveKind::TarXz);
    }
    if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
        return Some(ArchiveKind::TarZstd);
    }
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let by_extension = match extension.as_deref() {
        Some(
            "zip" | "jar" | "war" | "ear" | "apk" | "xpi" | "docx" | "xlsx" | "pptx" | "odt"
            | "ods" | "odp" | "epub" | "cbz",
        ) => Some(ArchiveKind::Zip),
        Some("tar") => Some(ArchiveKind::Tar),
        Some("7z") => Some(ArchiveKind::SevenZ),
        Some("rar") | Some("cbr") => Some(ArchiveKind::Rar),
        Some("gz") => Some(ArchiveKind::Gzip),
        Some("bz2") => Some(ArchiveKind::Bzip2),
        Some("xz") => Some(ArchiveKind::Xz),
        Some("zst") => Some(ArchiveKind::Zstd),
        Some("ar") | Some("a") | Some("deb") => Some(ArchiveKind::Ar),
        _ => None,
    };
    by_extension.or_else(|| kind_from_magic(path))
}

fn kind_from_magic(path: &Path) -> Option<ArchiveKind> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 512];
    let read = file.read(&mut head).ok()?;
    let bytes = &head[..read];
    if bytes.len() >= 4
        && (bytes.starts_with(b"PK\x03\x04")
            || bytes.starts_with(b"PK\x05\x06")
            || bytes.starts_with(b"PK\x07\x08"))
    {
        return Some(ArchiveKind::Zip);
    }
    if bytes.len() >= 6 && bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Some(ArchiveKind::SevenZ);
    }
    if bytes.len() >= 7 && bytes.starts_with(b"Rar!\x1a\x07") {
        return Some(ArchiveKind::Rar);
    }
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        return Some(ArchiveKind::Gzip);
    }
    if bytes.len() >= 3 && bytes.starts_with(b"BZh") {
        return Some(ArchiveKind::Bzip2);
    }
    if bytes.len() >= 6 && bytes.starts_with(b"\xfd7zXZ\0") {
        return Some(ArchiveKind::Xz);
    }
    if bytes.len() >= 4 && bytes.starts_with(b"\x28\xb5\x2f\xfd") {
        return Some(ArchiveKind::Zstd);
    }
    if bytes.len() >= 8 && bytes.starts_with(b"!<arch>\n") {
        return Some(ArchiveKind::Ar);
    }
    if bytes.len() >= 263 && &bytes[257..262] == b"ustar" {
        return Some(ArchiveKind::Tar);
    }
    None
}

/// Lists `path` without a time limit.
pub fn list_archive(path: &Path) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    list_archive_with_deadline(path, None)
}

/// Lists `path`, returning [`ArchiveError::TimedOut`] if the work does not
/// finish within `timeout`. Used by the preview so a slow archive never keeps
/// the panel waiting.
pub fn list_archive_within(
    path: &Path,
    timeout: Duration,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let (tx, rx) = mpsc::channel();
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(list_archive(&path));
    });
    match rx.recv_timeout(timeout) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(ArchiveError::TimedOut),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(ArchiveError::Io(
            "the archive listing worker stopped".to_owned(),
        )),
    }
}

fn list_archive_with_deadline(
    path: &Path,
    deadline: Option<Instant>,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let kind = kind(path).ok_or_else(|| ArchiveError::Unsupported("unknown archive".to_owned()))?;
    match kind {
        ArchiveKind::Zip => list_zip(path, deadline),
        ArchiveKind::Tar
        | ArchiveKind::TarGz
        | ArchiveKind::TarBz2
        | ArchiveKind::TarXz
        | ArchiveKind::TarZstd => list_tar(path, kind, deadline),
        ArchiveKind::SevenZ => list_sevenz(path, deadline),
        ArchiveKind::Rar => list_rar(path, deadline),
        ArchiveKind::Ar => list_ar(path, deadline),
        ArchiveKind::Gzip | ArchiveKind::Bzip2 | ArchiveKind::Xz | ArchiveKind::Zstd => {
            Ok(single_compressed_entry(path))
        }
    }
}

fn check_deadline(deadline: Option<Instant>) -> Result<(), ArchiveError> {
    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        Err(ArchiveError::TimedOut)
    } else {
        Ok(())
    }
}

fn normalize_inner(name: &str) -> String {
    let mut parts = Vec::new();
    let replaced = name.replace('\\', "/");
    for part in replaced.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn entry_from_name(
    raw_name: &str,
    is_dir: bool,
    size: Option<u64>,
    modified: Option<SystemTime>,
) -> Option<ArchiveEntry> {
    let trimmed = raw_name.trim_end_matches('/');
    let inner = normalize_inner(trimmed);
    if inner.is_empty() {
        return None;
    }
    let name = inner.rsplit('/').next().unwrap_or(&inner).to_owned();
    Some(ArchiveEntry {
        inner,
        name,
        is_dir,
        size: if is_dir { None } else { size },
        modified,
    })
}

fn list_zip(path: &Path, deadline: Option<Instant>) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let file = File::open(path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        check_deadline(deadline)?;
        let entry = archive
            .by_index(index)
            .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
        if let Some(entry) = entry_from_name(entry.name(), entry.is_dir(), Some(entry.size()), None)
        {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn tar_reader(path: &Path, kind: ArchiveKind) -> Result<Box<dyn Read>, ArchiveError> {
    let file = File::open(path)?;
    let reader: Box<dyn Read> = match kind {
        ArchiveKind::Gzip | ArchiveKind::TarGz => Box::new(GzDecoder::new(file)),
        ArchiveKind::Bzip2 | ArchiveKind::TarBz2 => Box::new(bzip2::read::BzDecoder::new(file)),
        ArchiveKind::Xz | ArchiveKind::TarXz => Box::new(xz2::read::XzDecoder::new(file)),
        ArchiveKind::Zstd | ArchiveKind::TarZstd => Box::new(
            ruzstd::decoding::StreamingDecoder::new(file)
                .map_err(|error| ArchiveError::Corrupt(error.to_string()))?,
        ),
        _ => Box::new(file),
    };
    Ok(reader)
}

fn list_tar(
    path: &Path,
    kind: ArchiveKind,
    deadline: Option<Instant>,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let reader = tar_reader(path, kind)?;
    let mut archive = TarArchive::new(reader);
    let mut entries = Vec::new();
    for item in archive
        .entries()
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?
    {
        check_deadline(deadline)?;
        let item = item.map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
        let name = item
            .path()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let is_dir = item.header().entry_type().is_dir();
        let size = if is_dir { None } else { Some(item.size()) };
        let modified = item
            .header()
            .mtime()
            .ok()
            .and_then(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)));
        if let Some(entry) = entry_from_name(&name, is_dir, size, modified) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn list_sevenz(path: &Path, deadline: Option<Instant>) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let reader = SevenZReader::open(path, Password::empty())
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    let mut entries = Vec::new();
    for file in &reader.archive().files {
        check_deadline(deadline)?;
        if let Some(entry) = entry_from_name(
            &file.name,
            file.is_directory(),
            if file.is_directory() {
                None
            } else {
                Some(file.size())
            },
            None,
        ) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn list_rar(path: &Path, deadline: Option<Instant>) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let archive = unrar::Archive::new(path)
        .open_for_listing()
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    let mut entries = Vec::new();
    for header in archive {
        check_deadline(deadline)?;
        let header = header.map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
        let name = header.filename.to_string_lossy().into_owned();
        let is_dir = header.is_directory();
        let size = if is_dir {
            None
        } else {
            Some(header.unpacked_size)
        };
        if let Some(entry) = entry_from_name(&name, is_dir, size, None) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn list_ar(path: &Path, deadline: Option<Instant>) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let file = File::open(path)?;
    let mut archive = ar::Archive::new(file);
    let mut entries = Vec::new();
    while let Some(entry) = archive.next_entry() {
        check_deadline(deadline)?;
        let entry = entry.map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
        let name = String::from_utf8_lossy(entry.header().identifier()).into_owned();
        let size = Some(entry.header().size());
        if let Some(entry) = entry_from_name(&name, false, size, None) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn single_compressed_entry(path: &Path) -> Vec<ArchiveEntry> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "data".to_owned());
    let stem = name
        .rfind('.')
        .map(|index| name[..index].to_owned())
        .unwrap_or(name);
    vec![ArchiveEntry {
        inner: stem.clone(),
        name: stem,
        is_dir: false,
        size: None,
        modified: path
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok()),
    }]
}

/// Reads one archive entry into `writer` and returns the number of bytes
/// written. This is deliberately independent from the pane so tests and the
/// copy worker can both drive it.
pub fn read_entry<W: Write>(path: &Path, inner: &str, writer: &mut W) -> Result<u64, ArchiveError> {
    let kind = kind(path).ok_or_else(|| ArchiveError::Unsupported("unknown archive".to_owned()))?;
    let wanted = normalize_inner(inner);
    match kind {
        ArchiveKind::Zip => read_zip(path, &wanted, writer),
        ArchiveKind::Tar
        | ArchiveKind::TarGz
        | ArchiveKind::TarBz2
        | ArchiveKind::TarXz
        | ArchiveKind::TarZstd => read_tar(path, kind, &wanted, writer),
        ArchiveKind::SevenZ => read_sevenz(path, &wanted, writer),
        ArchiveKind::Rar => read_rar(path, &wanted, writer),
        ArchiveKind::Ar => read_ar(path, &wanted, writer),
        ArchiveKind::Gzip | ArchiveKind::Bzip2 | ArchiveKind::Xz | ArchiveKind::Zstd => {
            if wanted != normalize_inner(&single_compressed_entry(path)[0].inner) {
                return Err(ArchiveError::NotFound(wanted));
            }
            let mut reader = tar_reader(path, kind)?;
            Ok(io::copy(&mut reader, writer)?)
        }
    }
}

fn read_zip<W: Write>(path: &Path, wanted: &str, writer: &mut W) -> Result<u64, ArchiveError> {
    let file = File::open(path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    let mut found = None;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
        if normalize_inner(entry.name()) == wanted {
            found = Some(index);
            break;
        }
    }
    let Some(index) = found else {
        return Err(ArchiveError::NotFound(wanted.to_owned()));
    };
    let mut entry = archive
        .by_index(index)
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    Ok(io::copy(&mut entry, writer)?)
}

fn read_tar<W: Write>(
    path: &Path,
    kind: ArchiveKind,
    wanted: &str,
    writer: &mut W,
) -> Result<u64, ArchiveError> {
    let reader = tar_reader(path, kind)?;
    let mut archive = TarArchive::new(reader);
    for item in archive
        .entries()
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?
    {
        let mut item = item.map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
        let name = item
            .path()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        if normalize_inner(&name) == wanted {
            if item.header().entry_type().is_dir() {
                return Ok(0);
            }
            return Ok(io::copy(&mut item, writer)?);
        }
    }
    Err(ArchiveError::NotFound(wanted.to_owned()))
}

fn read_sevenz<W: Write>(path: &Path, wanted: &str, writer: &mut W) -> Result<u64, ArchiveError> {
    let mut reader = SevenZReader::open(path, Password::empty())
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    let mut written = 0u64;
    let mut found = false;
    reader
        .for_each_entries(|entry, source| {
            if normalize_inner(&entry.name) == wanted {
                if entry.is_directory() {
                    found = true;
                    return Ok(false);
                }
                let copied = io::copy(source, writer).map_err(sevenz_rust::Error::from)?;
                written = copied;
                found = true;
                return Ok(false);
            }
            Ok(true)
        })
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    if found {
        Ok(written)
    } else {
        Err(ArchiveError::NotFound(wanted.to_owned()))
    }
}

fn read_rar<W: Write>(path: &Path, wanted: &str, writer: &mut W) -> Result<u64, ArchiveError> {
    let mut archive = unrar::Archive::new(path)
        .open_for_processing()
        .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    loop {
        let Some(header) = archive
            .read_header()
            .map_err(|error| ArchiveError::Corrupt(error.to_string()))?
        else {
            return Err(ArchiveError::NotFound(wanted.to_owned()));
        };
        let name = normalize_inner(&header.entry().filename.to_string_lossy());
        if name == wanted {
            if header.entry().is_directory() {
                let _ = header
                    .skip()
                    .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
                return Ok(0);
            }
            let (bytes, _) = header
                .read()
                .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
            writer.write_all(&bytes)?;
            return Ok(bytes.len() as u64);
        }
        archive = header
            .skip()
            .map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
    }
}

fn read_ar<W: Write>(path: &Path, wanted: &str, writer: &mut W) -> Result<u64, ArchiveError> {
    let file = File::open(path)?;
    let mut archive = ar::Archive::new(file);
    while let Some(entry) = archive.next_entry() {
        let mut entry = entry.map_err(|error| ArchiveError::Corrupt(error.to_string()))?;
        let name = String::from_utf8_lossy(entry.header().identifier()).into_owned();
        if normalize_inner(&name) == wanted {
            return Ok(io::copy(&mut entry, writer)?);
        }
    }
    Err(ArchiveError::NotFound(wanted.to_owned()))
}

/// Formats an archive listing for the F3 preview.
pub fn format_listing(entries: &[ArchiveEntry]) -> String {
    const DISPLAY_LIMIT: usize = 5000;
    let mut out = format!("{} entries\n\n", entries.len());
    for entry in entries.iter().take(DISPLAY_LIMIT) {
        if entry.is_dir {
            out.push_str(&format!("{:>12}  {}/\n", "<DIR>", entry.inner));
        } else {
            let size = entry.size.unwrap_or(0);
            out.push_str(&format!(
                "{:>12}  {}\n",
                crate::listing::format_size(size),
                entry.inner
            ));
        }
    }
    if entries.len() > DISPLAY_LIMIT {
        out.push_str(&format!(
            "\n… and {} more entries",
            entries.len() - DISPLAY_LIMIT
        ));
    }
    out
}

/// Returns all entries under `dir`, one level down, for the pane view. Missing
/// explicit directory entries are synthesized from file paths.
pub fn entries_in_dir(entries: &[ArchiveEntry], dir: &str) -> Vec<ArchiveEntry> {
    let dir = normalize_inner(dir);
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let mut result: Vec<ArchiveEntry> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in entries {
        if !entry.inner.starts_with(&prefix) {
            continue;
        }
        let rest = &entry.inner[prefix.len()..];
        if rest.is_empty() {
            continue;
        }
        if let Some(slash) = rest.find('/') {
            let child_dir = &rest[..slash];
            let inner = format!("{prefix}{child_dir}");
            if seen.insert(inner.clone()) {
                result.push(ArchiveEntry {
                    inner,
                    name: child_dir.to_owned(),
                    is_dir: true,
                    size: None,
                    modified: None,
                });
            }
        } else if seen.insert(entry.inner.clone()) {
            result.push(ArchiveEntry {
                inner: entry.inner.clone(),
                name: rest.to_owned(),
                is_dir: entry.is_dir,
                size: entry.size,
                modified: entry.modified,
            });
        }
    }
    result.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.name.cmp(&right.name))
    });
    result
}

/// `file`-like description of an archive's format, for the preview header.
pub fn describe(path: &Path) -> Option<&'static str> {
    kind(path).map(ArchiveKind::description)
}

pub fn archive_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn parent_inner(inner: &str) -> Option<String> {
    let inner = normalize_inner(inner);
    if inner.is_empty() {
        return None;
    }
    let parent = inner
        .rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("");
    Some(parent.to_owned())
}

pub fn inner_file_name(inner: &str) -> String {
    inner.rsplit('/').next().unwrap_or(inner).to_owned()
}

pub fn join_inner(dir: &str, name: &str) -> String {
    let dir = normalize_inner(dir);
    if dir.is_empty() {
        normalize_inner(name)
    } else {
        normalize_inner(&format!("{dir}/{name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_zip_is_listed_and_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.zip");
        {
            let file = File::create(&path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("folder/hello.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"hello from zip").unwrap();
            zip.finish().unwrap();
        }
        let entries = list_archive(&path).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].inner, "folder/hello.txt");
        assert_eq!(entries[0].size, Some(14));
        let mut out = Vec::new();
        assert_eq!(read_entry(&path, "folder/hello.txt", &mut out).unwrap(), 14);
        assert_eq!(out, b"hello from zip");
    }

    #[test]
    fn a_tar_gz_is_listed_and_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.tar.gz");
        {
            let file = File::create(&path).unwrap();
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut tar = tar::Builder::new(encoder);
            let mut header = tar::Header::new_gnu();
            header.set_size(5);
            header.set_cksum();
            tar.append_data(&mut header, "one/two.txt", &b"hello"[..])
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let entries = list_archive(&path).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].inner, "one/two.txt");
        let mut out = Vec::new();
        read_entry(&path, "one/two.txt", &mut out).unwrap();
        assert_eq!(out, b"hello");
    }

    #[test]
    fn tar_bz2_and_tar_xz_are_listed_and_read() {
        for (name, kind) in [("sample.tar.bz2", "bz2"), ("sample.tar.xz", "xz")] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(name);
            {
                let file = File::create(&path).unwrap();
                let mut tar_bytes = Vec::new();
                {
                    let mut tar = tar::Builder::new(&mut tar_bytes);
                    let mut header = tar::Header::new_gnu();
                    header.set_size(3);
                    header.set_cksum();
                    tar.append_data(&mut header, "x.txt", &b"xyz"[..]).unwrap();
                    tar.finish().unwrap();
                }
                if kind == "bz2" {
                    let mut encoder =
                        bzip2::write::BzEncoder::new(file, bzip2::Compression::default());
                    encoder.write_all(&tar_bytes).unwrap();
                    encoder.finish().unwrap();
                } else {
                    let mut encoder = xz2::write::XzEncoder::new(file, 1);
                    encoder.write_all(&tar_bytes).unwrap();
                    encoder.finish().unwrap();
                }
            }
            let entries = list_archive(&path).unwrap();
            assert_eq!(entries.len(), 1, "{name}");
            assert_eq!(entries[0].inner, "x.txt");
            let mut out = Vec::new();
            read_entry(&path, "x.txt", &mut out).unwrap();
            assert_eq!(out, b"xyz");
        }
    }

    #[test]
    fn entries_in_dir_builds_one_level_and_synthesizes_directories() {
        let entries = vec![
            ArchiveEntry {
                inner: "src/main.rs".to_owned(),
                name: "main.rs".to_owned(),
                is_dir: false,
                size: Some(3),
                modified: None,
            },
            ArchiveEntry {
                inner: "README".to_owned(),
                name: "README".to_owned(),
                is_dir: false,
                size: Some(4),
                modified: None,
            },
        ];
        let root = entries_in_dir(&entries, "");
        assert_eq!(root.len(), 2);
        assert!(root[0].is_dir);
        assert_eq!(root[0].name, "src");
        let inside = entries_in_dir(&entries, "src");
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0].name, "main.rs");
    }

    #[test]
    fn a_single_gzip_lists_its_stem_and_decompresses() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt.gz");
        {
            let mut encoder = flate2::write::GzEncoder::new(
                File::create(&path).unwrap(),
                flate2::Compression::default(),
            );
            encoder.write_all(b"compressed text").unwrap();
            encoder.finish().unwrap();
        }
        let entries = list_archive(&path).unwrap();
        assert_eq!(entries[0].inner, "notes.txt");
        let mut out = Vec::new();
        read_entry(&path, "notes.txt", &mut out).unwrap();
        assert_eq!(out, b"compressed text");
    }
}
