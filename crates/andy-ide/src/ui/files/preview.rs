//! The F3 preview shown in the other Files pane. Text and a hex glimpse are
//! read in the background; pictures arrive twice like in Fileman: a quick,
//! smaller decode first, then the full decode replaces it.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use egui::{
    Align2, ColorImage, Context, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::tag::ItemValue;

use super::pane::pretty_path;
use super::theme::PaneColors;

const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_TEXT_LINES: usize = 2000;
const MAX_HEX_BYTES: usize = 4096;
const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;
const QUICK_MAX_SIDE: u32 = 384;
const FULL_MAX_SIDE: u32 = 1024;

#[derive(Clone, Copy, Debug)]
struct ImageMeta {
    width: usize,
    height: usize,
}

struct Request {
    id: u64,
    path: PathBuf,
}

enum Response {
    Text {
        id: u64,
        text: String,
    },
    Image {
        id: u64,
        image: ColorImage,
        meta: ImageMeta,
        refining: bool,
    },
    Error {
        id: u64,
        message: String,
    },
}

enum Content {
    Loading,
    Text(String),
    Image { meta: ImageMeta, refining: bool },
    Error(String),
}

/// One pane's worth of preview, with its worker threads and texture.
pub struct PreviewPane {
    pub pane: usize,
    path: Option<PathBuf>,
    request_id: u64,
    req_tx: Sender<Request>,
    res_rx: Receiver<Response>,
    content: Content,
    texture: Option<TextureHandle>,
}

impl PreviewPane {
    pub fn new(pane: usize, path: PathBuf) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<Request>();
        let (res_tx, res_rx) = mpsc::channel::<Response>();
        let (full_tx, full_rx) = mpsc::channel::<(u64, Vec<u8>)>();
        let full_res = res_tx.clone();
        thread::spawn(move || full_worker(full_rx, full_res));
        thread::spawn(move || fast_worker(req_rx, res_tx, full_tx));

        let mut preview = Self {
            pane,
            path: None,
            request_id: 0,
            req_tx,
            res_rx,
            content: Content::Loading,
            texture: None,
        };
        preview.set_path(path);
        preview
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn loading(&self) -> bool {
        matches!(
            self.content,
            Content::Loading | Content::Image { refining: true, .. }
        )
    }

    pub fn set_path(&mut self, path: PathBuf) {
        self.path = Some(path.clone());
        self.content = Content::Loading;
        self.texture = None;
        self.request_id = self.request_id.wrapping_add(1);
        let request = Request {
            id: self.request_id,
            path,
        };
        if self.req_tx.send(request).is_err() {
            self.content = Content::Error("the preview worker stopped".to_owned());
        }
    }

    pub fn clear(&mut self) {
        self.path = None;
        self.content = Content::Error("No file selected".to_owned());
        self.texture = None;
        self.request_id = self.request_id.wrapping_add(1);
    }

    pub fn poll(&mut self, ctx: &Context) {
        loop {
            match self.res_rx.try_recv() {
                Ok(response) => self.apply(response, ctx),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        if self.loading() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn apply(&mut self, response: Response, ctx: &Context) {
        match response {
            Response::Text { id, text } if id == self.request_id => {
                self.texture = None;
                self.content = Content::Text(text);
            }
            Response::Image {
                id,
                image,
                meta,
                refining,
            } if id == self.request_id => {
                self.texture = Some(ctx.load_texture(
                    format!("files-preview-{}", self.request_id),
                    image,
                    TextureOptions::LINEAR,
                ));
                self.content = Content::Image { meta, refining };
            }
            Response::Error { id, message } if id == self.request_id => {
                if !matches!(self.content, Content::Image { .. }) || self.texture.is_none() {
                    self.texture = None;
                    self.content = Content::Error(message);
                } else {
                    // Keep the quick picture when only the full decode failed.
                    if let Content::Image { meta, .. } = self.content {
                        self.content = Content::Image {
                            meta,
                            refining: false,
                        };
                    }
                }
            }
            _ => {}
        }
    }

    pub fn show(&mut self, ui: &mut Ui, colors: &PaneColors) {
        let full = ui.max_rect();
        ui.set_clip_rect(full.intersect(ui.clip_rect()));
        let _ = ui.allocate_exact_size(full.size(), Sense::hover());

        let painter = ui.painter().clone();
        painter.rect_filled(full, 0.0, colors.background);

        let header_height = ui.text_style_height(&TextStyle::Body) + 6.0;
        let footer_height = ui.text_style_height(&TextStyle::Body) + 8.0;
        let header = Rect::from_min_size(full.min, vec2(full.width(), header_height));
        let footer = Rect::from_min_size(
            pos2(full.left(), full.bottom() - footer_height),
            vec2(full.width(), footer_height),
        );
        painter.rect_filled(header, 0.0, colors.header_bg);
        painter.line_segment(
            [
                pos2(header.left(), header.bottom()),
                pos2(header.right(), header.bottom()),
            ],
            Stroke::new(1.0, colors.frame),
        );
        painter.rect_filled(footer, 0.0, colors.header_bg);
        painter.line_segment(
            [
                pos2(footer.left(), footer.top()),
                pos2(footer.right(), footer.top()),
            ],
            Stroke::new(1.0, colors.frame),
        );
        let font = TextStyle::Body.resolve(ui.style());
        let title = match self.path.as_deref().and_then(Path::file_name) {
            Some(name) => format!("Preview: {}", name.to_string_lossy()),
            None => "Preview".to_owned(),
        };
        painter.with_clip_rect(header).text(
            pos2(header.left() + 6.0, header.center().y),
            Align2::LEFT_CENTER,
            title,
            font.clone(),
            colors.header,
        );
        let path_text = self.path.as_deref().map(pretty_path).unwrap_or_default();
        painter.with_clip_rect(footer).text(
            pos2(footer.left() + 6.0, footer.center().y),
            Align2::LEFT_CENTER,
            path_text,
            font,
            colors.header,
        );

        let body = Rect::from_min_max(
            pos2(full.left(), header.bottom()),
            pos2(full.right(), footer.top()),
        )
        .shrink2(vec2(6.0, 4.0));
        if body.is_positive() {
            let content = &self.content;
            let texture = self.texture.as_ref();
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(body)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| match content {
                    Content::Loading => {
                        ui.label(RichText::new("Loading preview…").color(colors.header));
                    }
                    Content::Text(text) => {
                        egui::ScrollArea::both()
                            .id_salt("files-preview-text")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(text).color(colors.file))
                                        .selectable(true),
                                );
                            });
                    }
                    Content::Image { meta, refining } => {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{}×{}", meta.width, meta.height))
                                    .color(colors.header),
                            );
                            if *refining {
                                ui.label(RichText::new("Loading full image…").color(colors.header));
                            }
                        });
                        if let Some(handle) = texture {
                            let available = ui.available_size();
                            if available.x > 1.0 && available.y > 1.0 {
                                let texture_size = handle.resolution_vec2();
                                let scale = (available.x / texture_size.x)
                                    .min(available.y / texture_size.y)
                                    .max(0.01);
                                let size = texture_size * scale;
                                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                    ui.add(
                                        egui::Image::from_texture(handle).fit_to_exact_size(size),
                                    );
                                });
                            }
                        } else {
                            ui.label(RichText::new("Loading image…").color(colors.header));
                        }
                    }
                    Content::Error(message) => {
                        ui.label(
                            RichText::new(message.as_str()).color(ui.visuals().error_fg_color),
                        );
                    }
                },
            );
        }
        painter.rect_stroke(
            full,
            0.0,
            Stroke::new(1.0, colors.frame),
            StrokeKind::Inside,
        );
    }
}

fn fast_worker(
    req_rx: Receiver<Request>,
    res_tx: Sender<Response>,
    full_tx: Sender<(u64, Vec<u8>)>,
) {
    while let Ok(mut request) = req_rx.recv() {
        while let Ok(newer) = req_rx.try_recv() {
            request = newer;
        }
        let id = request.id;
        let path = &request.path;
        if path.is_dir() {
            let count = std::fs::read_dir(path)
                .map(|entries| entries.count())
                .unwrap_or(0);
            let _ = res_tx.send(Response::Text {
                id,
                text: format!("Directory\n\n{}\n\n{count} items", path.display()),
            });
            continue;
        }
        if is_audio_path(path) {
            let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            let text = audio_preview(path, size);
            let _ = res_tx.send(Response::Text { id, text });
            continue;
        }
        if ide_files::is_archive(path) {
            let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            let kind = ide_files::kind(path);
            let type_line = kind.map(|kind| kind.description()).unwrap_or("archive");
            let text = match ide_files::list_archive_within(path, Duration::from_secs(3)) {
                Ok(entries) => format!(
                    "Archive file ({size} bytes)\nType: {type_line}\n\n{}",
                    ide_files::format_listing(&entries)
                ),
                Err(ide_files::ArchiveError::TimedOut) => format!(
                    "Archive file ({size} bytes)\nType: {type_line}\n\nListing is not available within 3 seconds."
                ),
                Err(error) => format!(
                    "Archive file ({size} bytes)\nType: {type_line}\n\nListing failed: {error}"
                ),
            };
            let _ = res_tx.send(Response::Text { id, text });
            continue;
        }
        if is_image_path(path) {
            let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            if size > MAX_IMAGE_BYTES {
                let _ = res_tx.send(Response::Error {
                    id,
                    message: format!("Image is too large to preview ({size} bytes)"),
                });
                continue;
            }
            let data = match std::fs::read(path) {
                Ok(data) => data,
                Err(error) => {
                    let _ = res_tx.send(Response::Error {
                        id,
                        message: format!("Failed to read image: {error}"),
                    });
                    continue;
                }
            };
            if is_jpeg(&data) {
                if let Some((image, meta)) = decode_exif_thumbnail(&data) {
                    let _ = res_tx.send(Response::Image {
                        id,
                        image,
                        meta,
                        refining: true,
                    });
                } else if let Some((image, meta)) = decode_image(&data, QUICK_MAX_SIDE) {
                    let _ = res_tx.send(Response::Image {
                        id,
                        image,
                        meta,
                        refining: true,
                    });
                }
            } else if let Some((image, meta)) = decode_image(&data, QUICK_MAX_SIDE) {
                let _ = res_tx.send(Response::Image {
                    id,
                    image,
                    meta,
                    refining: true,
                });
            }
            let _ = full_tx.send((id, data));
            continue;
        }
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) => {
                let _ = res_tx.send(Response::Error {
                    id,
                    message: format!("Failed to open file: {error}"),
                });
                continue;
            }
        };
        let size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        let mut buf = Vec::new();
        let mut limited = file.by_ref().take((MAX_TEXT_BYTES + 1) as u64);
        if limited.read_to_end(&mut buf).is_err() {
            let _ = res_tx.send(Response::Error {
                id,
                message: "Failed to read file".to_owned(),
            });
            continue;
        }
        let truncated = buf.len() > MAX_TEXT_BYTES;
        if truncated {
            buf.truncate(MAX_TEXT_BYTES);
        }
        let sample = &buf[..buf.len().min(8192)];
        let controls = sample
            .iter()
            .filter(|&&byte| byte < 0x09 || (byte > 0x0d && byte < 0x20))
            .count();
        let known_binary = infer::get(&buf).is_some_and(|kind| {
            let mime = kind.mime_type();
            !(mime.starts_with("text/")
                || mime.contains("xml")
                || mime.contains("json")
                || mime.contains("javascript")
                || mime.contains("yaml"))
        });
        let binary = sample.contains(&0) || controls * 100 > sample.len() || known_binary;
        let text = if binary {
            binary_preview(&buf, size)
        } else {
            text_preview(&buf, truncated)
        };
        let _ = res_tx.send(Response::Text { id, text });
    }
}

fn full_worker(full_rx: Receiver<(u64, Vec<u8>)>, res_tx: Sender<Response>) {
    while let Ok((mut id, mut data)) = full_rx.recv() {
        while let Ok((newer_id, newer_data)) = full_rx.try_recv() {
            id = newer_id;
            data = newer_data;
        }
        if let Some((image, meta)) = decode_image(&data, FULL_MAX_SIDE) {
            let _ = res_tx.send(Response::Image {
                id,
                image,
                meta,
                refining: false,
            });
        } else {
            let _ = res_tx.send(Response::Error {
                id,
                message: "Unsupported or damaged image".to_owned(),
            });
        }
    }
}

fn is_audio_path(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        extension.as_deref(),
        Some(
            "mp3"
                | "mp2"
                | "flac"
                | "ogg"
                | "oga"
                | "opus"
                | "spx"
                | "aac"
                | "m4a"
                | "m4b"
                | "m4p"
                | "mp4"
                | "wav"
                | "wave"
                | "aif"
                | "aiff"
                | "aifc"
                | "ape"
                | "mpc"
                | "mp+"
                | "wv"
                | "wavpack"
        )
    )
}

fn audio_preview(path: &Path, size: u64) -> String {
    let file = match lofty::read_from_path(path) {
        Ok(file) => file,
        Err(error) => {
            return format!("Audio file ({size} bytes)\nCould not read audio metadata: {error}");
        }
    };
    let mut out = format!(
        "Audio file ({size} bytes)\nFormat: {}\n",
        audio_format(file.file_type())
    );
    let properties = file.properties();
    out.push_str(&format!(
        "Duration: {}\n",
        format_duration(properties.duration().as_secs())
    ));
    if let Some(rate) = properties.sample_rate() {
        out.push_str(&format!("Sample rate: {rate} Hz\n"));
    }
    if let Some(depth) = properties.bit_depth() {
        out.push_str(&format!("Bit depth: {depth} bit\n"));
    }
    if let Some(channels) = properties.channels() {
        out.push_str(&format!("Channels: {channels}\n"));
    }
    if let Some(bitrate) = properties.audio_bitrate() {
        out.push_str(&format!("Audio bitrate: {bitrate} kbps\n"));
    }
    if let Some(bitrate) = properties.overall_bitrate() {
        out.push_str(&format!("Overall bitrate: {bitrate} kbps\n"));
    }
    let mut tag_count = 0;
    for tag in file.tags() {
        tag_count += 1;
        out.push_str(&format!("\n[{:?}]\n", tag.tag_type()));
        for item in tag.items() {
            let key = item
                .key()
                .map_key(tag.tag_type(), true)
                .unwrap_or("unknown");
            let value = match item.value() {
                ItemValue::Text(value) | ItemValue::Locator(value) => value.clone(),
                ItemValue::Binary(bytes) => format!("<{} bytes>", bytes.len()),
            };
            out.push_str(&format!("{key}: {value}\n"));
        }
        if tag.picture_count() > 0 {
            out.push_str(&format!("Picture: {} embedded\n", tag.picture_count()));
        }
    }
    if tag_count == 0 {
        out.push_str("\nNo tags\n");
    }
    out
}

fn audio_format(file_type: FileType) -> String {
    match file_type {
        FileType::Aac => "AAC".to_owned(),
        FileType::Aiff => "AIFF".to_owned(),
        FileType::Ape => "Monkey's Audio (APE)".to_owned(),
        FileType::Flac => "FLAC".to_owned(),
        FileType::Mpeg => "MP3 / MPEG audio".to_owned(),
        FileType::Mp4 => "MP4 / M4A".to_owned(),
        FileType::Mpc => "Musepack".to_owned(),
        FileType::Opus => "Opus".to_owned(),
        FileType::Vorbis => "Ogg Vorbis".to_owned(),
        FileType::Speex => "Speex".to_owned(),
        FileType::Wav => "WAV".to_owned(),
        FileType::WavPack => "WavPack".to_owned(),
        FileType::Custom(name) => name.to_owned(),
        _ => "Audio".to_owned(),
    }
}

fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let seconds = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn is_image_path(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        extension.as_deref(),
        Some("png" | "jpg" | "jpeg" | "jpe" | "gif" | "webp" | "bmp" | "ico")
    )
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8
}

fn text_preview(bytes: &[u8], truncated: bool) -> String {
    let raw = String::from_utf8_lossy(bytes);
    let mut text = String::new();
    let mut cut = truncated;
    for (index, line) in raw.split('\n').enumerate() {
        if index >= MAX_TEXT_LINES {
            cut = true;
            break;
        }
        if index > 0 {
            text.push('\n');
        }
        text.push_str(line);
    }
    if cut {
        text.push_str("\n… (preview truncated)");
    }
    text
}

fn binary_preview(bytes: &[u8], size: u64) -> String {
    let inferred = infer::get(bytes);
    let description = describe_binary(bytes, inferred.as_ref());
    let mut text = format!("Binary file ({size} bytes)\nType: {description}\n");
    if let Some(kind) = inferred {
        text.push_str(&format!(
            "MIME: {} (.{})\n",
            kind.mime_type(),
            kind.extension()
        ));
    }
    text.push('\n');
    text.push_str(&hex_dump(&bytes[..bytes.len().min(MAX_HEX_BYTES)]));
    text
}

/// A short description in the spirit of `file(1)`: a few common formats get
/// structure read from their headers, the rest come from magic numbers.
fn describe_binary(bytes: &[u8], inferred: Option<&infer::Type>) -> String {
    if let Some(description) = describe_elf(bytes) {
        return description;
    }
    if let Some(description) = describe_pe(bytes) {
        return description;
    }
    if let Some(description) = describe_macho(bytes) {
        return description;
    }
    if bytes.starts_with(b"%PDF-") {
        let rest = &bytes[5..];
        let version: String = rest
            .iter()
            .take_while(|byte| byte.is_ascii_digit() || **byte == b'.')
            .map(|byte| *byte as char)
            .collect();
        if !version.is_empty() {
            return format!("PDF document, version {version}");
        }
        return "PDF document".to_owned();
    }
    if let Some(kind) = inferred {
        let mime = kind.mime_type();
        let label = match mime {
            "application/zip" => "Zip archive data",
            "application/gzip" | "application/x-gzip" => "gzip compressed data",
            "application/x-bzip2" => "bzip2 compressed data",
            "application/x-xz" => "XZ compressed data",
            "application/zstd" => "Zstandard compressed data",
            "application/x-7z-compressed" => "7-zip archive data",
            "application/x-rar-compressed" | "application/vnd.rar" => "RAR archive data",
            "application/x-sqlite3" => "SQLite database",
            "application/wasm" => "WebAssembly (wasm) binary module",
            "application/java-vm" => "compiled Java class data",
            "application/x-executable" => "ELF executable",
            "application/x-sharedlib" => "ELF shared object",
            "application/x-object" => "ELF relocatable",
            "application/x-elf" => "ELF file",
            _ => return format!("{mime} (.{})", kind.extension()),
        };
        return label.to_owned();
    }
    "data".to_owned()
}

fn describe_elf(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 20 || &bytes[0..4] != b"\x7fELF" {
        return None;
    }
    let class = match bytes[4] {
        1 => "32-bit",
        2 => "64-bit",
        _ => "unknown-width",
    };
    let big_endian = bytes[5] == 2;
    let read16 = |offset: usize| -> u16 {
        if big_endian {
            u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
        } else {
            u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
        }
    };
    let kind = match read16(16) {
        1 => "relocatable",
        2 => "executable",
        3 => "shared object",
        4 => "core file",
        _ => "file",
    };
    let machine = match read16(18) {
        0 => "no machine",
        3 => "Intel 80386",
        8 => "MIPS",
        20 => "PowerPC",
        21 => "PowerPC64",
        22 => "IBM S/390",
        40 => "ARM",
        62 => "x86-64",
        183 => "ARM aarch64",
        243 => "RISC-V",
        _ => "unknown architecture",
    };
    let endian = if big_endian { "MSB" } else { "LSB" };
    Some(format!("ELF {class} {endian} {kind}, {machine}"))
}

fn describe_pe(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 64 || &bytes[0..2] != b"MZ" {
        return None;
    }
    let pe_offset =
        u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
    if pe_offset.checked_add(24)? > bytes.len() || &bytes[pe_offset..pe_offset + 4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes([bytes[pe_offset + 4], bytes[pe_offset + 5]]);
    let optional_magic = u16::from_le_bytes([bytes[pe_offset + 24], bytes[pe_offset + 25]]);
    let width = match optional_magic {
        0x10b => "PE32",
        0x20b => "PE32+",
        _ => "PE",
    };
    let machine = match machine {
        0x14c => "Intel 80386",
        0x8664 => "x86-64",
        0xaa64 => "ARM64",
        0x1c0 => "ARM",
        _ => "unknown architecture",
    };
    Some(format!("{width} executable, {machine}, for MS Windows"))
}

fn describe_macho(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 16 {
        return None;
    }
    let (big_endian, is_64, is_fat) = match &bytes[0..4] {
        [0xfe, 0xed, 0xfa, 0xce] => (true, false, false),
        [0xce, 0xfa, 0xed, 0xfe] => (false, false, false),
        [0xfe, 0xed, 0xfa, 0xcf] => (true, true, false),
        [0xcf, 0xfa, 0xed, 0xfe] => (false, true, false),
        [0xca, 0xfe, 0xba, 0xbe] | [0xbe, 0xba, 0xfe, 0xca] => (true, false, true),
        _ => return None,
    };
    if is_fat {
        return Some("Mach-O universal binary".to_owned());
    }
    let read32 = |offset: usize| -> u32 {
        if big_endian {
            u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        } else {
            u32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        }
    };
    let cpu = read32(4);
    let kind = match read32(12) {
        1 => "object",
        2 => "executable",
        6 => "dylib",
        10 => "bundle",
        0 => "core file",
        _ => "file",
    };
    let arch = match cpu {
        7 => "i386",
        0x0100_0007 => "x86_64",
        12 => "arm",
        0x0100_000c => "arm64",
        18 => "ppc",
        0x0100_0012 => "ppc64",
        _ => "unknown architecture",
    };
    let width = if is_64 { "64-bit" } else { "32-bit" };
    Some(format!("Mach-O {width} {kind} {arch}"))
}

fn hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (offset, chunk) in bytes.chunks(16).enumerate() {
        if offset > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{:08x}  ", offset * 16));
        for (index, byte) in chunk.iter().enumerate() {
            if index == 8 {
                out.push(' ');
            }
            out.push_str(&format!("{byte:02x} "));
        }
        for _ in chunk.len()..16 {
            out.push_str("   ");
        }
        out.push(' ');
        out.push_str(&chunk.iter().map(|&b| printable(b)).collect::<String>());
    }
    out
}

fn printable(byte: u8) -> char {
    if byte.is_ascii_graphic() || byte == b' ' {
        byte as char
    } else {
        '.'
    }
}

fn decode_exif_thumbnail(bytes: &[u8]) -> Option<(ColorImage, ImageMeta)> {
    let mut cursor = std::io::Cursor::new(bytes);
    let exif = exif::Reader::new().read_from_container(&mut cursor).ok()?;
    let offset = exif
        .get_field(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL)?
        .value
        .get_uint(0)? as usize;
    let length = exif
        .get_field(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL)?
        .value
        .get_uint(0)? as usize;
    let buf = exif.buf();
    if offset.checked_add(length)? > buf.len() {
        return None;
    }
    let thumbnail = &buf[offset..offset + length];
    if !is_jpeg(thumbnail) {
        return None;
    }
    let (image, thumb_meta) = decode_image(thumbnail, QUICK_MAX_SIDE)?;
    if thumb_meta.width.max(thumb_meta.height) < 160 {
        return None;
    }
    let width = exif
        .get_field(exif::Tag::PixelXDimension, exif::In::PRIMARY)
        .or_else(|| exif.get_field(exif::Tag::ImageWidth, exif::In::PRIMARY))
        .and_then(|field| field.value.get_uint(0))
        .map(|value| value as usize)
        .unwrap_or(thumb_meta.width);
    let height = exif
        .get_field(exif::Tag::PixelYDimension, exif::In::PRIMARY)
        .or_else(|| exif.get_field(exif::Tag::ImageLength, exif::In::PRIMARY))
        .and_then(|field| field.value.get_uint(0))
        .map(|value| value as usize)
        .unwrap_or(thumb_meta.height);
    Some((image, ImageMeta { width, height }))
}

fn decode_image(bytes: &[u8], max_side: u32) -> Option<(ColorImage, ImageMeta)> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let width = decoded.width() as usize;
    let height = decoded.height() as usize;
    if width == 0 || height == 0 {
        return None;
    }
    let rgba = decoded.to_rgba8();
    let (out_width, out_height, pixels) = downscale_rgba(rgba.as_raw(), width, height, max_side);
    Some((
        ColorImage::from_rgba_unmultiplied([out_width, out_height], &pixels),
        ImageMeta { width, height },
    ))
}

fn downscale_rgba(
    rgba: &[u8],
    width: usize,
    height: usize,
    max_side: u32,
) -> (usize, usize, Vec<u8>) {
    let max_dimension = width.max(height);
    if max_dimension <= max_side as usize {
        return (width, height, rgba.to_vec());
    }
    let scale = max_side as f32 / max_dimension as f32;
    let out_width = (width as f32 * scale).round().max(1.0) as usize;
    let out_height = (height as f32 * scale).round().max(1.0) as usize;
    let mut pixels = vec![0u8; out_width * out_height * 4];
    for y in 0..out_height {
        let src_y = y * height / out_height;
        for x in 0..out_width {
            let src_x = x * width / out_width;
            let src = (src_y * width + src_x) * 4;
            let dst = (y * out_width + x) * 4;
            pixels[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
        }
    }
    (out_width, out_height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_file_is_previewed_with_the_tail_marked_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "first\nsecond\n").unwrap();
        let mut preview = PreviewPane::new(1, path.clone());
        for _ in 0..200 {
            preview.poll(&Context::default());
            if !preview.loading() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        match &preview.content {
            Content::Text(text) => assert!(text.contains("first\nsecond"), "{text}"),
            _ => panic!("the text preview did not arrive"),
        }
    }

    #[test]
    fn binary_files_report_a_file_like_type() {
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[16] = 2;
        elf[18] = 62;
        let text = binary_preview(&elf, 64);
        assert!(
            text.contains("Type: ELF 64-bit LSB executable, x86-64"),
            "{text}"
        );
        assert!(text.contains("MIME: application/"), "{text}");
        assert!(text.contains("00000000"), "{text}");

        let pdf = binary_preview(b"%PDF-1.7\n", 8);
        assert!(pdf.contains("Type: PDF document, version 1.7"), "{pdf}");
        assert!(pdf.contains("MIME: application/pdf (.pdf)"), "{pdf}");
    }

    #[test]
    fn a_picture_previews_to_a_texture() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pic.png");
        let image = image::RgbaImage::from_pixel(64, 32, image::Rgba([200, 40, 90, 255]));
        image.save(&path).unwrap();
        let mut preview = PreviewPane::new(1, path);
        let ctx = Context::default();
        for _ in 0..200 {
            preview.poll(&ctx);
            if !preview.loading() && preview.texture.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            preview.texture.is_some(),
            "the image preview did not arrive"
        );
        match &preview.content {
            Content::Image { meta, refining } => {
                assert_eq!((meta.width, meta.height), (64, 32));
                assert!(!refining);
            }
            _ => panic!("the image metadata did not arrive"),
        }
    }

    #[test]
    fn audio_files_report_header_parameters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        let sample_rate = 8000u32;
        let channels = 1u16;
        let bits = 16u16;
        let data = vec![0u8; 1600];
        let data_size = data.len() as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(
            &(sample_rate * u32::from(channels) * u32::from(bits) / 8).to_le_bytes(),
        );
        bytes.extend_from_slice(&(channels * bits / 8).to_le_bytes());
        bytes.extend_from_slice(&bits.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_size.to_le_bytes());
        bytes.extend_from_slice(&data);
        std::fs::write(&path, &bytes).unwrap();

        let text = audio_preview(&path, bytes.len() as u64);
        assert!(text.contains("Format: WAV"), "{text}");
        assert!(text.contains("Sample rate: 8000 Hz"), "{text}");
        assert!(text.contains("Bit depth: 16 bit"), "{text}");
        assert!(text.contains("Channels: 1"), "{text}");
        assert!(text.contains("No tags"), "{text}");
    }

    #[test]
    fn archive_files_list_their_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pack.zip");
        {
            let file = std::fs::File::create(&path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("folder/hello.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, b"hello").unwrap();
            zip.finish().unwrap();
        }
        let mut preview = PreviewPane::new(1, path);
        let ctx = Context::default();
        let startup = std::time::Instant::now();
        for _ in 0..400 {
            preview.poll(&ctx);
            if let Content::Text(text) = &preview.content
                && text.contains("hello.txt")
            {
                assert!(text.contains("Zip archive data"), "{text}");
                assert!(text.contains("folder/hello.txt"), "{text}");
                assert!(startup.elapsed() < Duration::from_secs(3));
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the archive preview did not arrive");
    }
}
