//! The top band of the window when the desktop does not draw a title bar.
//!
//! Outside macOS the window runs with `with_decorations(false)`, so the usual title bar is gone.
//! The menu row takes over its two jobs: empty space in the row drags the window (and a double
//! click maximizes or restores it), and the three caption buttons stand at the right. macOS keeps
//! its traffic lights over the same row, so there only the menus are inset and the native lights
//! stay where the system puts them.

use egui::{
    Color32, Context, CursorIcon, Id, Order, PointerButton, Pos2, Rect, ResizeDirection, Role,
    Sense, Stroke, Ui, Vec2, ViewportCommand, WidgetInfo, pos2,
};

/// Width of one caption button in the menu row. The three buttons stand edge to edge; only the
/// button before them (the project name) gets a gap.
const CAPTION_WIDTH: f32 = 22.0;
/// Thickness of the invisible resize border around an undecorated window.
const RESIZE_EDGE: f32 = 4.0;
/// Size of a resize corner, where two edges meet.
const RESIZE_CORNER: f32 = 8.0;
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

/// The invisible resize handles of an undecorated window: four edges and four corners.
///
/// `with_decorations(false)` takes away the desktop's own resize border as well as its title bar,
/// so the window keeps its size only if those strips are put back over the client area. They sit
/// on the top layer, outside the panels, and are switched off while the window is maximized
/// or full screen, where there is no edge to drag.
pub fn resize_handles(ctx: &Context) {
    if cfg!(target_os = "macos") {
        return;
    }
    let screen = ctx.input(|input| input.viewport_rect());
    let (maximized, fullscreen) = ctx.input(|input| {
        (
            input.viewport().maximized.unwrap_or(false),
            input.viewport().fullscreen.unwrap_or(false),
        )
    });
    if maximized || fullscreen {
        return;
    }
    for handle in resize_rects(screen) {
        // One small area per edge or corner, on the top layer: the window's edge belongs to the
        // window even when a tooltip, a menu or a dialog stands near it. The area's own drag
        // response is the handle, so the whole screen is never covered by an invisible widget.
        let response = egui::Area::new(Id::unique(("andy-ide-window-resize", handle.label)))
            .order(Order::Debug)
            .fixed_pos(handle.rect.min)
            .default_size(handle.rect.size())
            .movable(false)
            .interactable(true)
            .fade_in(false)
            .sense(Sense::drag())
            .show(ctx, |ui| {
                ui.set_min_size(handle.rect.size());
                ui.set_max_size(handle.rect.size());
            })
            .response;
        response.widget_info(|| WidgetInfo::labeled(Role::Pane, true, handle.label));
        // The edge is read from the raw press event and pointer position, not from egui's
        // interaction state. After an interactive Wayland resize the matching release can arrive
        // late; egui then believes another widget is still being dragged, `Response::hovered()`
        // is false for a while, and a trigger that asks it would ignore every attempt at the edge
        // until the stale drag clears.
        let over = ctx
            .input(|input| input.pointer.hover_pos())
            .is_some_and(|pos| handle.rect.contains(pos));
        if over {
            ctx.set_cursor_icon(handle.cursor);
        }
        let pressed = ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } if handle.rect.contains(*pos)
                )
            })
        });
        if pressed {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(handle.direction));
        }
    }
}

#[derive(Clone, Copy)]
struct ResizeHandle {
    rect: Rect,
    direction: ResizeDirection,
    cursor: CursorIcon,
    label: &'static str,
}

fn resize_rects(screen: Rect) -> Vec<ResizeHandle> {
    let (left, top, right, bottom) = (screen.left(), screen.top(), screen.right(), screen.bottom());
    let edge = RESIZE_EDGE
        .min(screen.width() / 2.0)
        .min(screen.height() / 2.0);
    let corner = RESIZE_CORNER
        .min(screen.width() / 2.0)
        .min(screen.height() / 2.0);
    if edge <= 0.0 || corner <= 0.0 {
        return Vec::new();
    }
    let mut handles = Vec::with_capacity(8);
    // Edges stop at the corners so a corner always wins the hit test unambiguously.
    if right - left > 2.0 * corner {
        handles.push(ResizeHandle {
            rect: Rect::from_min_max(pos2(left + corner, top), pos2(right - corner, top + edge)),
            direction: ResizeDirection::North,
            cursor: CursorIcon::ResizeVertical,
            label: "Resize window top edge",
        });
        handles.push(ResizeHandle {
            rect: Rect::from_min_max(
                pos2(left + corner, bottom - edge),
                pos2(right - corner, bottom),
            ),
            direction: ResizeDirection::South,
            cursor: CursorIcon::ResizeVertical,
            label: "Resize window bottom edge",
        });
    }
    if bottom - top > 2.0 * corner {
        handles.push(ResizeHandle {
            rect: Rect::from_min_max(pos2(left, top + corner), pos2(left + edge, bottom - corner)),
            direction: ResizeDirection::West,
            cursor: CursorIcon::ResizeHorizontal,
            label: "Resize window left edge",
        });
        handles.push(ResizeHandle {
            rect: Rect::from_min_max(
                pos2(right - edge, top + corner),
                pos2(right, bottom - corner),
            ),
            direction: ResizeDirection::East,
            cursor: CursorIcon::ResizeHorizontal,
            label: "Resize window right edge",
        });
    }
    handles.push(ResizeHandle {
        rect: Rect::from_min_max(pos2(left, top), pos2(left + corner, top + corner)),
        direction: ResizeDirection::NorthWest,
        cursor: CursorIcon::ResizeNwSe,
        label: "Resize window top-left corner",
    });
    handles.push(ResizeHandle {
        rect: Rect::from_min_max(pos2(right - corner, top), pos2(right, top + corner)),
        direction: ResizeDirection::NorthEast,
        cursor: CursorIcon::ResizeNeSw,
        label: "Resize window top-right corner",
    });
    handles.push(ResizeHandle {
        rect: Rect::from_min_max(pos2(left, bottom - corner), pos2(left + corner, bottom)),
        direction: ResizeDirection::SouthWest,
        cursor: CursorIcon::ResizeNeSw,
        label: "Resize window bottom-left corner",
    });
    handles.push(ResizeHandle {
        rect: Rect::from_min_max(pos2(right - corner, bottom - corner), pos2(right, bottom)),
        direction: ResizeDirection::SouthEast,
        cursor: CursorIcon::ResizeNwSe,
        label: "Resize window bottom-right corner",
    });
    handles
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
