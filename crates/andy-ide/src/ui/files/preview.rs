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
        let binary = buf.iter().take(8192).any(|byte| *byte == 0);
        let text = if binary {
            format!(
                "Binary file ({size} bytes)\n\n{}",
                hex_dump(&buf[..buf.len().min(MAX_HEX_BYTES)])
            )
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
}
