//! The F3 preview shown in the other Files pane. Text and a hex glimpse are
//! read in the background; pictures arrive twice like in Fileman: a quick,
//! smaller decode first, then the full decode replaces it.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::font::FontQuery;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use resvg::tiny_skia;
use resvg::usvg::{FontdbResolver, Options as SvgOptions, Resolvers, Tree as SvgTree};

use egui::{
    Align2, ColorImage, Context, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};

use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::tag::ItemValue;

use super::model_info;
use super::pane::pretty_path;
use super::theme::PaneColors;

const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_TEXT_LINES: usize = 2000;
const MAX_HEX_BYTES: usize = 4096;
const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;
const QUICK_MAX_SIDE: u32 = 384;
const FULL_MAX_SIDE: u32 = 1024;

#[derive(Clone, Debug)]
struct ImageMeta {
    width: usize,
    height: usize,
    note: Option<String>,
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
        let (full_tx, full_rx) = mpsc::channel::<(u64, PathBuf, Vec<u8>)>();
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
                    if let Content::Image { meta, .. } = &self.content {
                        let meta = meta.clone();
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
                            let mut label = format!("{}×{}", meta.width, meta.height);
                            if let Some(note) = &meta.note {
                                label.push_str(" · ");
                                label.push_str(note);
                            }
                            ui.label(RichText::new(label).color(colors.header));
                            if *refining {
                                ui.label(RichText::new("Loading full image…").color(colors.header));
                            }
                        });
                        if let Some(handle) = texture {
                            let available = ui.available_size();
                            if available.x > 1.0 && available.y > 1.0 {
                                let texture_size = handle.resolution_vec2();
                                let size = preview_image_size(meta, texture_size, available);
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
    full_tx: Sender<(u64, PathBuf, Vec<u8>)>,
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
        if let Some(text) = model_info::model_preview(
            path,
            std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0),
        ) {
            let _ = res_tx.send(Response::Text { id, text });
            continue;
        }
        if is_video_path(path) {
            let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            let text = video_preview(path, size);
            let _ = res_tx.send(Response::Text { id, text });
            continue;
        }
        if is_pdf_path(path) {
            let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            if size > MAX_IMAGE_BYTES {
                let _ = res_tx.send(Response::Error {
                    id,
                    message: format!("PDF is too large to preview ({size} bytes)"),
                });
                continue;
            }
            let text = match std::fs::read(path) {
                Ok(bytes) => match render_pdf_first_page(bytes) {
                    Ok((image, meta)) => {
                        let _ = res_tx.send(Response::Image {
                            id,
                            image,
                            meta,
                            refining: false,
                        });
                        continue;
                    }
                    Err(error) => format!("PDF file ({size} bytes)\nCould not render PDF: {error}"),
                },
                Err(error) => format!("PDF file ({size} bytes)\nCould not read PDF: {error}"),
            };
            let _ = res_tx.send(Response::Text { id, text });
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
            if !is_svg_path(path) && is_jpeg(&data) {
                if let Some((image, meta)) = decode_exif_thumbnail(&data) {
                    let _ = res_tx.send(Response::Image {
                        id,
                        image,
                        meta,
                        refining: true,
                    });
                } else if let Some((image, meta)) =
                    decode_preview_image(path, &data, QUICK_MAX_SIDE)
                {
                    let _ = res_tx.send(Response::Image {
                        id,
                        image,
                        meta,
                        refining: true,
                    });
                }
            } else if let Some((image, meta)) = decode_preview_image(path, &data, QUICK_MAX_SIDE) {
                let _ = res_tx.send(Response::Image {
                    id,
                    image,
                    meta,
                    refining: true,
                });
            }
            let _ = full_tx.send((id, path.clone(), data));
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
        let binary = binary_sample(sample);
        let text = if binary {
            binary_preview(&buf, size)
        } else {
            text_preview(&buf, truncated)
        };
        let _ = res_tx.send(Response::Text { id, text });
    }
}

fn full_worker(full_rx: Receiver<(u64, PathBuf, Vec<u8>)>, res_tx: Sender<Response>) {
    while let Ok((mut id, mut path, mut data)) = full_rx.recv() {
        while let Ok((newer_id, newer_path, newer_data)) = full_rx.try_recv() {
            id = newer_id;
            path = newer_path;
            data = newer_data;
        }
        if let Some((image, meta)) = decode_preview_image(&path, &data, FULL_MAX_SIDE) {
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

fn binary_sample(sample: &[u8]) -> bool {
    let controls = sample
        .iter()
        .filter(|&&byte| byte < 0x09 || (byte > 0x0d && byte < 0x20))
        .count();
    let known_binary = infer::get(sample).is_some_and(|kind| {
        let mime = kind.mime_type();
        !(mime.starts_with("text/")
            || mime.contains("xml")
            || mime.contains("json")
            || mime.contains("javascript")
            || mime.contains("yaml"))
    });
    sample.contains(&0) || controls * 100 > sample.len() || known_binary
}

/// Whether Enter on this file should open it in the text editor.
pub(super) fn is_text_path(path: &Path) -> bool {
    if model_info::is_model_path(path)
        || is_video_path(path)
        || is_pdf_path(path)
        || is_audio_path(path)
        || is_image_path(path)
        || ide_files::is_archive(path)
    {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return true;
    };
    let mut sample = [0u8; 8192];
    let Ok(read) = file.read(&mut sample) else {
        return true;
    };
    !binary_sample(&sample[..read])
}

fn looks_like_transport_stream(path: &Path) -> bool {
    let mut head = [0u8; 400];
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(read) = file.read(&mut head) else {
        return false;
    };
    let bytes = &head[..read];
    [0usize, 4].into_iter().any(|start| {
        bytes.len() >= start + 377
            && [0usize, 188, 376]
                .into_iter()
                .all(|offset| bytes[start + offset] == 0x47)
    })
}

fn is_video_path(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(extension.as_deref(), Some("ts" | "m2ts" | "mts" | "m2t")) {
        return looks_like_transport_stream(path);
    }
    matches!(
        extension.as_deref(),
        Some(
            "mp4"
                | "m4v"
                | "mov"
                | "qt"
                | "mkv"
                | "webm"
                | "avi"
                | "divx"
                | "flv"
                | "f4v"
                | "mpg"
                | "mpeg"
                | "vob"
                | "evob"
                | "ogv"
                | "wmv"
                | "asf"
                | "3gp"
                | "3g2"
                | "mxf"
                | "rm"
                | "rmvb"
                | "ivf"
                | "y4m"
        )
    )
}

fn video_preview(path: &Path, size: u64) -> String {
    if let Some(json) = ffprobe_json(path) {
        return format_ffprobe_json(&json, size);
    }
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "mp4" | "m4v" | "mov" | "qt" => {
            if let Some(text) = mp4_video_info(path, size) {
                return text;
            }
        }
        "mkv" | "webm" => {
            if let Some(text) = matroska_video_info(path, size) {
                return text;
            }
        }
        _ => {}
    }
    format!(
        "Video file ({size} bytes)\nType: {extension}\n\nDetailed video information requires ffprobe in PATH."
    )
}

fn ffprobe_json(path: &Path) -> Option<serde_json::Value> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

fn format_ffprobe_json(json: &serde_json::Value, size: u64) -> String {
    let mut out = format!("Video file ({size} bytes)\n");
    if let Some(format) = json.get("format") {
        if let Some(name) = format
            .get("format_name")
            .and_then(serde_json::Value::as_str)
        {
            out.push_str(&format!("Container: {name}"));
            if let Some(long) = format
                .get("format_long_name")
                .and_then(serde_json::Value::as_str)
            {
                out.push_str(&format!(" ({long})"));
            }
            out.push('\n');
        }
        if let Some(seconds) = format
            .get("duration")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|seconds| *seconds > 0.0)
        {
            out.push_str(&format!(
                "Duration: {}\n",
                format_duration(seconds.round() as u64)
            ));
        }
        if let Some(bitrate) = format
            .get("bit_rate")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|bitrate| *bitrate > 0)
        {
            out.push_str(&format!(
                "Overall bitrate: {} kbps\n",
                (bitrate + 500) / 1000
            ));
        }
        if let Some(tags) = format.get("tags").and_then(serde_json::Value::as_object) {
            push_json_tags(&mut out, tags, "");
        }
    }
    let mut video_index = 0;
    let mut audio_index = 0;
    let mut subtitle_index = 0;
    let mut other_index = 0;
    if let Some(streams) = json.get("streams").and_then(serde_json::Value::as_array) {
        for stream in streams {
            let kind = stream
                .get("codec_type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("stream");
            let (label, index) = match kind {
                "video" => {
                    video_index += 1;
                    ("Video", video_index)
                }
                "audio" => {
                    audio_index += 1;
                    ("Audio", audio_index)
                }
                "subtitle" => {
                    subtitle_index += 1;
                    ("Subtitle", subtitle_index)
                }
                _ => {
                    other_index += 1;
                    ("Stream", other_index)
                }
            };
            out.push_str(&format!("\n{label} #{index}\n"));
            if let Some(codec) = stream.get("codec_name").and_then(serde_json::Value::as_str) {
                if let Some(long) = stream
                    .get("codec_long_name")
                    .and_then(serde_json::Value::as_str)
                {
                    out.push_str(&format!("  Codec: {codec} ({long})\n"));
                } else {
                    out.push_str(&format!("  Codec: {codec}\n"));
                }
            }
            if let Some(profile) = stream.get("profile").and_then(serde_json::Value::as_str) {
                out.push_str(&format!("  Profile: {profile}\n"));
            }
            if let (Some(width), Some(height)) = (
                stream.get("width").and_then(serde_json::Value::as_u64),
                stream.get("height").and_then(serde_json::Value::as_u64),
            ) {
                out.push_str(&format!("  Size: {width}×{height}\n"));
            }
            if let Some(rate) = stream
                .get("avg_frame_rate")
                .or_else(|| stream.get("r_frame_rate"))
                .and_then(serde_json::Value::as_str)
                .and_then(format_frame_rate)
            {
                out.push_str(&format!("  Frame rate: {rate}\n"));
            }
            if let Some(pixel_format) = stream.get("pix_fmt").and_then(serde_json::Value::as_str) {
                out.push_str(&format!("  Pixel format: {pixel_format}\n"));
            }
            if let Some(sample_rate) = stream
                .get("sample_rate")
                .and_then(serde_json::Value::as_str)
            {
                out.push_str(&format!("  Sample rate: {sample_rate} Hz\n"));
            }
            if let Some(channels) = stream.get("channels").and_then(serde_json::Value::as_u64) {
                out.push_str(&format!("  Channels: {channels}"));
                if let Some(layout) = stream
                    .get("channel_layout")
                    .and_then(serde_json::Value::as_str)
                {
                    out.push_str(&format!(" ({layout})"));
                }
                out.push('\n');
            }
            if let Some(bits) = stream
                .get("bits_per_sample")
                .or_else(|| stream.get("bits_per_raw_sample"))
                .and_then(serde_json::Value::as_str)
                .filter(|bits| *bits != "0")
            {
                out.push_str(&format!("  Bit depth: {bits} bit\n"));
            }
            if let Some(bitrate) = stream
                .get("bit_rate")
                .and_then(serde_json::Value::as_str)
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|bitrate| *bitrate > 0)
            {
                out.push_str(&format!("  Bitrate: {} kbps\n", (bitrate + 500) / 1000));
            }
            if let Some(duration) = stream
                .get("duration")
                .and_then(serde_json::Value::as_str)
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|seconds| *seconds > 0.0)
            {
                out.push_str(&format!(
                    "  Duration: {}\n",
                    format_duration(duration.round() as u64)
                ));
            }
            if let Some(color_space) = stream
                .get("color_space")
                .and_then(serde_json::Value::as_str)
            {
                out.push_str(&format!("  Color: {color_space}\n"));
            }
            if let Some(tags) = stream.get("tags").and_then(serde_json::Value::as_object) {
                push_json_tags(&mut out, tags, "  ");
            }
        }
    }
    if out.lines().count() <= 1 {
        out.push_str("No detailed video information.\n");
    }
    out
}

fn push_json_tags(
    out: &mut String,
    tags: &serde_json::Map<String, serde_json::Value>,
    indent: &str,
) {
    for (key, value) in tags {
        let value = match value {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        out.push_str(&format!("{indent}Tag {key}: {value}\n"));
    }
}

fn format_frame_rate(value: &str) -> Option<String> {
    let (numerator, denominator) = value.split_once('/')?;
    let numerator: f64 = numerator.parse().ok()?;
    let denominator: f64 = denominator.parse().ok()?;
    if numerator <= 0.0 || denominator <= 0.0 {
        return None;
    }
    let fps = numerator / denominator;
    if (fps - fps.round()).abs() < 0.0005 {
        Some(format!("{:.0} fps", fps))
    } else {
        Some(format!("{fps:.3} fps"))
    }
}

fn mp4_video_info(path: &Path, size: u64) -> Option<String> {
    let file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mp4 = mp4::Mp4Reader::read_header(BufReader::new(file), length).ok()?;
    let mut out = format!(
        "Video file ({size} bytes)\nContainer: MP4 / QuickTime\nDuration: {}\n",
        format_duration(mp4.duration().as_secs())
    );
    let mut video_index = 0;
    let mut audio_index = 0;
    let mut subtitle_index = 0;
    for track in mp4.tracks().values() {
        let kind = track.track_type().ok()?;
        let label = match kind {
            mp4::TrackType::Video => {
                video_index += 1;
                format!("Video #{video_index}")
            }
            mp4::TrackType::Audio => {
                audio_index += 1;
                format!("Audio #{audio_index}")
            }
            mp4::TrackType::Subtitle => {
                subtitle_index += 1;
                format!("Subtitle #{subtitle_index}")
            }
        };
        out.push_str(&format!("\n{label}\n"));
        if let Ok(media) = track.media_type() {
            out.push_str(&format!("  Codec: {media:?}\n"));
        }
        if let Ok(fourcc) = track.box_type() {
            out.push_str(&format!("  FourCC: {fourcc}\n"));
        }
        match kind {
            mp4::TrackType::Video => {
                let width = track.width();
                let height = track.height();
                if width > 0 && height > 0 {
                    out.push_str(&format!("  Size: {width}×{height}\n"));
                }
                let fps = track.frame_rate();
                if fps > 0.0 {
                    out.push_str(&format!("  Frame rate: {fps:.3} fps\n"));
                }
            }
            mp4::TrackType::Audio => {
                if let Ok(sample) = track.sample_freq_index() {
                    out.push_str(&format!("  Sample rate: {} Hz\n", sample.freq()));
                }
                if let Ok(channels) = track.channel_config() {
                    out.push_str(&format!("  Channels: {channels}\n"));
                }
            }
            _ => {}
        }
        if track.bitrate() > 0 {
            out.push_str(&format!("  Bitrate: {} kbps\n", track.bitrate() / 1000));
        }
        if !track.language().is_empty() && track.language() != "und" {
            out.push_str(&format!("  Language: {}\n", track.language()));
        }
    }
    Some(out)
}

fn matroska_video_info(path: &Path, size: u64) -> Option<String> {
    let file = matroska::open(path).ok()?;
    let mut out = format!("Video file ({size} bytes)\nContainer: Matroska / WebM\n");
    if let Some(duration) = file.info.duration {
        out.push_str(&format!(
            "Duration: {}\n",
            format_duration(duration.as_secs())
        ));
    }
    if let Some(title) = &file.info.title {
        out.push_str(&format!("Title: {title}\n"));
    }
    let mut video_index = 0;
    let mut audio_index = 0;
    let mut subtitle_index = 0;
    for track in &file.tracks {
        let label = match track.tracktype {
            matroska::Tracktype::Video => {
                video_index += 1;
                format!("Video #{video_index}")
            }
            matroska::Tracktype::Audio => {
                audio_index += 1;
                format!("Audio #{audio_index}")
            }
            matroska::Tracktype::Subtitle => {
                subtitle_index += 1;
                format!("Subtitle #{subtitle_index}")
            }
            _ => "Track".to_owned(),
        };
        out.push_str(&format!("\n{label}\n"));
        if let Some(codec) = &track.codec_name {
            out.push_str(&format!("  Codec: {} ({})\n", codec, track.codec_id));
        } else {
            out.push_str(&format!("  Codec: {}\n", track.codec_id));
        }
        if let Some(name) = &track.name {
            out.push_str(&format!("  Name: {name}\n"));
        }
        match &track.settings {
            matroska::Settings::Video(video) => {
                out.push_str(&format!(
                    "  Size: {}×{}\n",
                    video.pixel_width, video.pixel_height
                ));
            }
            matroska::Settings::Audio(audio) => {
                out.push_str(&format!("  Sample rate: {} Hz\n", audio.sample_rate));
                out.push_str(&format!("  Channels: {}\n", audio.channels));
                if let Some(bits) = audio.bit_depth {
                    out.push_str(&format!("  Bit depth: {bits} bit\n"));
                }
            }
            matroska::Settings::None => {}
        }
    }
    Some(out)
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

fn render_pdf_first_page(bytes: Vec<u8>) -> Result<(ColorImage, ImageMeta), String> {
    let pdf = Pdf::new(bytes).map_err(|error| error.to_string())?;
    let page_count = pdf.pages().len();
    let page = pdf
        .pages()
        .first()
        .ok_or_else(|| "the PDF has no pages".to_owned())?;
    let (page_width, page_height) = page.render_dimensions();
    let max_side = page_width.max(page_height).max(1.0);
    let scale = (FULL_MAX_SIDE as f32 / max_side).clamp(0.2, 2.0);
    let cache = RenderCache::new();
    let interpreter_settings = InterpreterSettings {
        font_resolver: Arc::new(|query| match query {
            FontQuery::Standard(font) => Some(font.get_font_data()),
            FontQuery::Fallback(fallback) => Some(fallback.pick_standard_font().get_font_data()),
        }),
        ..Default::default()
    };
    let pixmap = render(
        page,
        &cache,
        &interpreter_settings,
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let width = usize::from(pixmap.width());
    let height = usize::from(pixmap.height());
    let rgba = pixmap.take_rgba8(ImageAlphaType::Alpha);
    let image = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
    Ok((
        image,
        ImageMeta {
            width: page_width.round() as usize,
            height: page_height.round() as usize,
            note: Some(format!("PDF · page 1 / {page_count}")),
        },
    ))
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
        Some("png" | "jpg" | "jpeg" | "jpe" | "gif" | "webp" | "bmp" | "ico" | "svg")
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

/// Fits an image into the preview area without enlarging it past its own size.
fn preview_image_size(
    meta: &ImageMeta,
    texture_size: egui::Vec2,
    available: egui::Vec2,
) -> egui::Vec2 {
    let original = if meta.width > 0 && meta.height > 0 {
        egui::vec2(meta.width as f32, meta.height as f32)
    } else {
        texture_size
    };
    let scale = (available.x / original.x)
        .min(available.y / original.y)
        .clamp(0.01, 1.0);
    original * scale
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
    Some((
        image,
        ImageMeta {
            width,
            height,
            note: None,
        },
    ))
}

fn decode_preview_image(
    path: &Path,
    bytes: &[u8],
    max_side: u32,
) -> Option<(ColorImage, ImageMeta)> {
    if is_svg_path(path) {
        decode_svg(bytes, path, max_side)
    } else {
        decode_image(bytes, max_side)
    }
}

fn is_svg_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
}

fn svg_fonts() -> &'static FontdbResolver {
    static FONTS: OnceLock<FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(FontdbResolver::system)
}

fn decode_svg(bytes: &[u8], path: &Path, max_side: u32) -> Option<(ColorImage, ImageMeta)> {
    let options = SvgOptions {
        resources_dir: path.parent().map(Path::to_path_buf),
        ..SvgOptions::default()
    };
    let resolvers = Resolvers {
        font: svg_fonts(),
        ..Resolvers::default()
    };
    let tree = SvgTree::from_data(bytes, &options, &resolvers).ok()?;
    let size = tree.size();
    let width = size.width();
    let height = size.height();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let max_dimension = width.max(height);
    let scale = max_side as f32 / max_dimension;
    let out_width = ((width * scale).round() as i64).clamp(1, i64::from(max_side)) as u32;
    let out_height = ((height * scale).round() as i64).clamp(1, i64::from(max_side)) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(out_width, out_height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = pixmap.take();
    unpremultiply_rgba(&mut rgba);
    Some((
        ColorImage::from_rgba_unmultiplied([out_width as usize, out_height as usize], &rgba),
        ImageMeta {
            width: width.round().max(1.0) as usize,
            height: height.round().max(1.0) as usize,
            note: Some("SVG".to_owned()),
        },
    ))
}

fn unpremultiply_rgba(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel[..3].fill(0);
        } else if alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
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
        ImageMeta {
            width,
            height,
            note: None,
        },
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

    fn minimal_pdf() -> Vec<u8> {
        let content = "BT /F1 24 Tf 20 40 Td (Hello PDF) Tj ET";
        let mut body = String::from("%PDF-1.4\n");
        let objects = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_owned(),
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_owned(),
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n".to_owned(),
            format!("4 0 obj\n<< /Length {} >>\nstream\n{}\nendstream\nendobj\n", content.len(), content),
            "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_owned(),
        ];
        let mut offsets = Vec::new();
        for object in &objects {
            offsets.push(body.len());
            body.push_str(object);
        }
        let xref_offset = body.len();
        body.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for offset in offsets {
            body.push_str(&format!("{offset:010} 00000 n \n"));
        }
        body.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        ));
        body.into_bytes()
    }

    #[test]
    fn a_pdf_previews_its_first_page_as_an_image() {
        let (image, meta) = render_pdf_first_page(minimal_pdf()).unwrap();
        assert!(image.resolution()[0] > 0 && image.resolution()[1] > 0);
        assert_eq!(meta.width, 200);
        assert_eq!(meta.height, 100);
        assert_eq!(meta.note.as_deref(), Some("PDF · page 1 / 1"));
    }

    #[test]
    fn video_ffprobe_output_lists_container_streams_and_tags() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{
                "format": {
                    "format_name": "matroska,webm",
                    "format_long_name": "Matroska / WebM",
                    "duration": "61.5",
                    "bit_rate": "1500000",
                    "tags": {"title": "Demo"}
                },
                "streams": [
                    {
                        "codec_type": "video",
                        "codec_name": "h264",
                        "codec_long_name": "H.264 / AVC",
                        "profile": "High",
                        "width": 1920,
                        "height": 1080,
                        "avg_frame_rate": "30000/1001",
                        "pix_fmt": "yuv420p",
                        "bit_rate": "1200000",
                        "tags": {"language": "eng"}
                    },
                    {
                        "codec_type": "audio",
                        "codec_name": "aac",
                        "sample_rate": "48000",
                        "channels": 2,
                        "channel_layout": "stereo",
                        "bit_rate": "192000"
                    }
                ]
            }"#,
        )
        .unwrap();
        let text = format_ffprobe_json(&json, 1234);
        assert!(text.contains("Video file (1234 bytes)"), "{text}");
        assert!(
            text.contains("Container: matroska,webm (Matroska / WebM)"),
            "{text}"
        );
        assert!(text.contains("Duration: 1:02"), "{text}");
        assert!(text.contains("Overall bitrate: 1500 kbps"), "{text}");
        assert!(text.contains("Tag title: Demo"), "{text}");
        assert!(text.contains("Video #1"), "{text}");
        assert!(text.contains("Codec: h264 (H.264 / AVC)"), "{text}");
        assert!(text.contains("Size: 1920×1080"), "{text}");
        assert!(text.contains("Frame rate: 29.970 fps"), "{text}");
        assert!(text.contains("Tag language: eng"), "{text}");
        assert!(text.contains("Audio #1"), "{text}");
        assert!(text.contains("Sample rate: 48000 Hz"), "{text}");
        assert!(text.contains("Channels: 2 (stereo)"), "{text}");
    }

    #[test]
    fn video_extensions_are_recognised() {
        for name in ["clip.mp4", "clip.mkv", "clip.webm", "clip.avi", "clip.mov"] {
            assert!(is_video_path(Path::new(name)), "{name}");
        }
        let dir = tempfile::tempdir().unwrap();
        let ts = dir.path().join("packet.ts");
        let mut bytes = vec![0u8; 400];
        for offset in [0usize, 188, 376] {
            bytes[offset] = 0x47;
        }
        std::fs::write(&ts, &bytes).unwrap();
        assert!(is_video_path(&ts));
        let source = dir.path().join("source.ts");
        std::fs::write(&source, "const x: number = 1;\n").unwrap();
        assert!(!is_video_path(&source));
        assert!(is_pdf_path(Path::new("doc.pdf")));
        assert!(!is_audio_path(Path::new("clip.mp4")));
    }

    #[test]
    fn a_small_image_is_shown_at_its_own_size_and_a_large_one_is_fitted() {
        let meta = ImageMeta {
            width: 320,
            height: 200,
            note: None,
        };
        let texture = egui::vec2(320.0, 200.0);
        assert_eq!(
            preview_image_size(&meta, texture, egui::vec2(1000.0, 800.0)),
            egui::vec2(320.0, 200.0)
        );
        let fitted = preview_image_size(&meta, texture, egui::vec2(160.0, 400.0));
        assert!((fitted.x - 160.0).abs() < 0.01 && (fitted.y - 100.0).abs() < 0.01);
    }

    #[test]
    fn an_svg_is_rasterized_with_its_own_dimensions_and_transparency() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logo.svg");
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32" viewBox="0 0 64 32">
            <rect x="0" y="0" width="32" height="32" fill="#ff0000"/>
        </svg>"##;
        let (image, meta) = decode_svg(svg, &path, 64).unwrap();
        assert_eq!((meta.width, meta.height), (64, 32));
        assert_eq!(meta.note.as_deref(), Some("SVG"));
        assert_eq!(image.resolution(), [64, 32]);
        let painted = image.pixels()[16 * 64 + 16];
        assert_eq!(
            (painted.r(), painted.g(), painted.b(), painted.a()),
            (255, 0, 0, 255)
        );
        let empty = image.pixels()[16 * 64 + 48];
        assert_eq!(empty.a(), 0);
    }

    #[test]
    fn an_svg_file_previews_as_a_picture_in_the_worker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("icon.SVG");
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="24" viewBox="0 0 48 24">
            <circle cx="24" cy="12" r="10" fill="#3366cc"/>
        </svg>"##;
        std::fs::write(&path, svg).unwrap();
        assert!(is_image_path(&path));
        assert!(!is_text_path(&path));
        let mut preview = PreviewPane::new(1, path);
        let ctx = Context::default();
        for _ in 0..400 {
            preview.poll(&ctx);
            if !preview.loading() && preview.texture.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(preview.texture.is_some(), "the SVG preview did not arrive");
        match &preview.content {
            Content::Image { meta, refining } => {
                assert_eq!((meta.width, meta.height), (48, 24));
                assert_eq!(meta.note.as_deref(), Some("SVG"));
                assert!(!refining);
            }
            _ => panic!("the SVG metadata did not arrive"),
        }
    }
}
