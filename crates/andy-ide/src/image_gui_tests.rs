//! The chat-image contract at the window, frozen by this cycle's spec-author (task
//! `t_c79217ee`): T16 and T17 of the coverage map, and the window halves of T11 and T14.
//! Same rules as `image_tests.rs`: no one edits this file; the implementation (cards C5 and
//! C6) turns it green.
//!
//! The window is driven the way `gui_tests.rs` drives it — the real `App`, the real panels,
//! queried as a tree of labelled widgets — with one difference that the contract requires:
//! the image cache is the manual one, so the decode runs only when this file pumps it, between
//! frames. No thread, no clock: a red test fails for the one reason that it is not
//! implemented (P8).

use std::sync::Arc;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use crate::agent::{ImageRef, Line};
use crate::app::App;
use crate::images::{HEIGHT_CAP, TranscriptImages, run_decode_job};

/// How many frames a window may take to settle (the panel wakes itself whenever the agent
/// speaks; `gui_tests.rs` settled on the same number).
const SETTLING_STEPS: u64 = 16;

/// A window on a project, with the image worker driven by hand.
struct Gui {
    harness: Harness<'static, App>,
    project: tempfile::TempDir,
    _config: tempfile::TempDir,
}

impl Gui {
    fn new() -> Self {
        let project = tempfile::tempdir().expect("a project");
        let config = tempfile::tempdir().expect("a configuration directory");
        let mut app = App::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        // Image assertions exercise the agent panel, not the editor that the default layout
        // leaves active. Make that panel visible before adding transcript lines so the draw path
        // requests and paints the image under test.
        let agent = app
            .dock
            .find_tab(&crate::ui::Tab::Agent)
            .expect("the agent tab is in the layout");
        app.dock
            .set_active_tab(agent)
            .expect("activate the agent tab");
        // The window's own cache would run its jobs on a background worker; the test is the
        // worker (ARCH, cache API: jobs out, answers back — the seam the UI thread owns).
        app.state.agent.images = TranscriptImages::manual();
        let mut harness = Harness::builder()
            .with_step_dt(1.0 / 60.0)
            .with_max_steps(SETTLING_STEPS)
            .build_ui_state(|ui, app: &mut App| app.draw(ui), app);
        harness.set_size(egui::vec2(1200.0, 800.0));
        harness.run();
        Self {
            harness,
            project,
            _config: config,
        }
    }

    /// Runs frames until the window settles.
    fn settle(&mut self) {
        self.harness.run();
    }

    fn app(&self) -> &App {
        self.harness.state()
    }

    fn app_mut(&mut self) -> &mut App {
        self.harness.state_mut()
    }

    /// Runs the image worker to completion, in this thread, between frames.
    fn pump_images(&mut self) {
        while let Some(job) = self.app_mut().state.agent.images.next_job() {
            let answer = run_decode_job(job);
            self.app_mut().state.agent.images.apply_result(answer);
        }
    }
}

/// A tiny deterministic PNG (the same fixture helper as `image_tests.rs`, kept here so each
/// frozen file stands on its own).
fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut image = image::RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            image.put_pixel(x, y, image::Rgba([200, 40, 90, 255]));
        }
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a tiny PNG encodes");
    bytes.into_inner()
}

/// The base64 text of some bytes, the way the wire would carry them.
fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// An image line whose source URI is shown wherever the source is shown.
fn image_line(encoded: &str, mime: &str, source: &str) -> Line {
    Line::Image(ImageRef {
        encoded_data: Arc::from(encoded),
        mime_type: mime.to_owned(),
        source_uri: Some(source.to_owned()),
        agent_filename: None,
    })
}

/// T16 (A1/A7, card C5): an image line renders a thumbnail frame of the fitted size. The
/// fixture is tall on purpose: the height cap binds before the panel's width can, so the
/// expected frame is the same whatever column the panel lays the conversation out in —
/// 80x640 stands at exactly [`HEIGHT_CAP`] and a twelfth of it wide.
#[test]
fn t16_an_image_line_renders_a_thumbnail_of_the_fitted_size() {
    let mut gui = Gui::new();
    gui.app_mut().state.agent.transcript.push(image_line(
        &base64_of(&png_bytes(80, 640)),
        "image/png",
        "https://example.test/pictures/tall.png",
    ));
    gui.settle();
    gui.pump_images();
    gui.settle();

    let rect = gui
        .harness
        .query_by_label_contains("tall.png")
        .expect("the thumbnail is on screen, labelled with its source")
        .rect();
    let (w, h) = (rect.width(), rect.height());
    assert!(
        w > 0.0 && h > 0.0,
        "the image line renders no frame: {w}x{h}"
    );
    assert!(
        (h - HEIGHT_CAP).abs() <= 1.5,
        "the thumbnail stands {h} tall, not capped at {HEIGHT_CAP}"
    );
    assert!(
        (w * 640.0 - h * 80.0).abs() <= 1.5 * 640.0,
        "the frame does not keep the image's aspect ratio: {w}x{h}"
    );

    // A wide neighbour is fitted to the column the words wrap in, and never beyond it: the
    // scroll area's own width — which the panel records for its checks — is the measure.
    gui.app_mut().state.agent.transcript.push(image_line(
        &base64_of(&png_bytes(640, 80)),
        "image/png",
        "https://example.test/pictures/wide.png",
    ));
    gui.settle();
    gui.pump_images();
    gui.settle();
    let wide = gui
        .harness
        .query_by_label_contains("wide.png")
        .expect("the wide thumbnail is on screen")
        .rect();
    let column = gui.app().state.agent.transcript_extent.1.x;
    assert!(
        wide.width() <= column + 1.0,
        "the wide thumbnail is {} wide in a {}-wide column",
        wide.width(),
        column
    );
    assert!(
        wide.height() <= HEIGHT_CAP + 1.0,
        "the wide thumbnail stands {} tall, above the cap",
        wide.height()
    );
}

/// T17 (A6/A5, card C5): a message whose format this build cannot decode renders a
/// placeholder that names the format and says the build cannot decode it, with the source
/// kept visible.
#[test]
fn t17_an_undecodable_format_is_named_on_screen() {
    // A JPEG by its magic numbers, which a PNG-only build must refuse to decode (P7).
    let jpeg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'];
    let mut gui = Gui::new();
    gui.app_mut().state.agent.transcript.push(image_line(
        &base64_of(jpeg),
        "image/jpeg",
        "https://example.test/photos/cat.jpg",
    ));
    gui.settle();
    gui.pump_images();
    gui.settle();

    gui.harness
        .query_by_label_contains("Cannot decode JPEG in this build")
        .expect("the placeholder does not say the build cannot decode this format");
    gui.harness
        .query_by_label_contains("cat.jpg")
        .expect("the placeholder does not keep the source visible");
}

/// T11, window half (A4, cards C5/C6): a save into an existing target says the error in the
/// form itself, and what was on disk stays as it was.
#[test]
fn t11_a_save_into_an_existing_target_is_an_error_on_screen() {
    let mut gui = Gui::new();
    // The project's own root already holds the file the save would write: the form's
    // directory is prefilled with the workspace root (A3), so nothing has to be typed.
    std::fs::write(
        gui.project.path().join("pic.png"),
        b"the person's own pic.png",
    )
    .expect("the existing target");
    gui.app_mut().state.agent.transcript.push(image_line(
        &base64_of(&png_bytes(80, 640)),
        "image/png",
        "https://example.test/photos/pic.png",
    ));
    gui.settle();
    gui.pump_images();
    gui.settle();

    // A click on the thumbnail opens the form: directory and name on screen before any write
    // (A3).
    gui.harness
        .query_by_label_contains("image pic.png")
        .expect("the thumbnail is on screen")
        .click();
    gui.settle();
    gui.harness
        .query_by_label_contains("Save image")
        .expect("clicking the thumbnail does not open the save form");

    // Save: the target exists, so the form says the error and keeps the file that was there.
    gui.harness
        .query_by_label("Save")
        .expect("the form's Save button")
        .click();
    gui.settle();
    gui.harness
        .query_by_label_contains("already exists")
        .expect("the form does not say the target already exists");
    let kept =
        std::fs::read(gui.project.path().join("pic.png")).expect("the existing target was deleted");
    assert_eq!(
        kept, b"the person's own pic.png",
        "an existing target was overwritten"
    );
}

/// T14, window half (A5, card C6): a line with nothing to show names the missing file, keeps
/// the source visible, and never offers a save.
#[test]
fn t14_nothing_received_is_a_missing_file_on_screen() {
    let mut gui = Gui::new();
    gui.app_mut().state.agent.transcript.push(image_line(
        "",
        "image/png",
        "https://example.test/gone/ref.png",
    ));
    gui.settle();
    gui.pump_images();
    gui.settle();

    gui.harness
        .query_by_label_contains("Missing file")
        .expect("a line with nothing received does not say the file is missing");
    gui.harness
        .query_by_label_contains("ref.png")
        .expect("the missing file's source is not shown");
    assert!(
        gui.harness.query_by_label_contains("Save image").is_none(),
        "a missing file is offered for saving"
    );
}
