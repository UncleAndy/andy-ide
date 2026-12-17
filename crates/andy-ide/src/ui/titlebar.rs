//! The top band of the window when the desktop does not draw a title bar.
//!
//! Outside macOS the window runs with `with_decorations(false)`, so the usual title bar is gone.
//! The menu row takes over its two jobs: empty space in the row drags the window (and a double
//! click maximizes or restores it), and the three caption buttons stand at the right. macOS keeps
//! its traffic lights over the same row, so there only the menus are inset and the native lights
//! stay where the system puts them.

use egui::{
    Color32, Id, PointerButton, Pos2, Rect, Role, Sense, Stroke, Ui, Vec2, ViewportCommand,
    WidgetInfo,
};

/// Width of one caption button in the menu row.
const CAPTION_WIDTH: f32 = 24.0;
/// Space left for the traffic lights on macOS; the native lights are drawn by the system over
/// the top-left of a full-size content view.
const MACOS_TRAFFIC_LIGHTS: f32 = 72.0;

/// Space before the first menu, so menus do not sit under the macOS traffic lights.
pub fn menu_inset() -> f32 {
    if cfg!(target_os = "macos") {
        MACOS_TRAFFIC_LIGHTS
    } else {
        0.0
    }
}

/// The invisible drag handle of the top band.
///
/// It is registered before the menus and caption buttons so they take their own clicks and this
/// only sees the empty part of the row. `with_decorations(false)` means the window manager no
/// longer moves the window for us; `StartDrag` hands the drag back to the backend.
pub fn drag_region(ui: &mut Ui) {
    let row = ui.max_rect();
    let height = ui.spacing().interact_size.y;
    let rect = Rect::from_min_size(row.min, Vec2::new(row.width(), height));
    let drag = ui.interact(
        rect,
        Id::unique("andy-ide-window-drag"),
        Sense::click_and_drag(),
    );
    drag.widget_info(|| WidgetInfo::labeled(Role::Pane, true, "Window title bar"));
    if drag.double_clicked() {
        let maximized = ui
            .ctx()
            .input(|input| input.viewport().maximized.unwrap_or(false));
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// The window buttons at the right of the menu row. The caller lays this out right-to-left, so
/// the first button added is the rightmost one on screen.
pub fn captions(ui: &mut Ui) {
    if cfg!(target_os = "macos") {
        return;
    }
    let height = ui.spacing().interact_size.y;
    let size = Vec2::new(CAPTION_WIDTH, height);
    if caption(ui, size, "Close window", Caption::Close) {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    let maximized = ui
        .ctx()
        .input(|input| input.viewport().maximized.unwrap_or(false));
    let maximize_label = if maximized {
        "Restore window"
    } else {
        "Maximize window"
    };
    if caption(ui, size, maximize_label, Caption::Maximize) {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if caption(ui, size, "Minimize window", Caption::Minimize) {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

#[derive(Clone, Copy)]
enum Caption {
    Minimize,
    Maximize,
    Close,
}

fn caption(ui: &mut Ui, size: Vec2, label: &str, kind: Caption) -> bool {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let response = response.on_hover_text(label);
    let painter = ui.painter();
    let close_hover = matches!(kind, Caption::Close) && response.hovered();
    if response.hovered() {
        let fill = if close_hover {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().widgets.hovered.bg_fill
        };
        painter.rect_filled(rect, 0.0, fill);
    }
    let colour = if close_hover {
        Color32::WHITE
    } else {
        ui.visuals().text_color()
    };
    let stroke = Stroke::new(1.2, colour);
    let centre = rect.center();
    match kind {
        Caption::Minimize => {
            painter.line_segment(
                [
                    Pos2::new(centre.x - 4.0, centre.y + 3.0),
                    Pos2::new(centre.x + 4.0, centre.y + 3.0),
                ],
                stroke,
            );
        }
        Caption::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(centre, Vec2::splat(8.0)),
                0.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Caption::Close => {
            let r = 4.0;
            painter.line_segment(
                [
                    Pos2::new(centre.x - r, centre.y - r),
                    Pos2::new(centre.x + r, centre.y + r),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(centre.x + r, centre.y - r),
                    Pos2::new(centre.x - r, centre.y + r),
                ],
                stroke,
            );
        }
    }
    response.clicked()
}
