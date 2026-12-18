use crate::capture::{crop_region, CaptureResult};
use crate::system::{enumerate_visible_windows, WindowRectInfo};
use crate::ui::rgba_to_texture;
use egui::{Color32, Context, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Vec2};
use image::RgbaImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayOutcome {
    None,
    Cancel,
    Edit(u32, u32, u32, u32),
    Copy(u32, u32, u32, u32),
    Save(u32, u32, u32, u32),
    StartRecord(u32, u32, u32, u32),
}

pub struct CaptureOverlayState {
    pub capture: CaptureResult,
    pub video_mode: bool,
    windows: Vec<WindowRectInfo>,
    texture: Option<TextureHandle>,
    drag_start: Option<Pos2>,
    drag_end: Option<Pos2>,
    dragging: bool,
}

impl CaptureOverlayState {
    pub fn new(capture: CaptureResult, video_mode: bool) -> Self {
        let windows = enumerate_visible_windows();
        Self {
            capture,
            video_mode,
            windows,
            texture: None,
            drag_start: None,
            drag_end: None,
            dragging: false,
        }
    }

    pub fn cropped(&self, x: u32, y: u32, w: u32, h: u32) -> RgbaImage {
        crop_region(&self.capture.image, x, y, w, h)
    }

    /// Render the Flameshot-style fullscreen frozen-screen region selector.
    pub fn show(&mut self, ctx: &Context) -> OverlayOutcome {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return OverlayOutcome::Cancel;
        }

        let tex = self
            .texture
            .get_or_insert_with(|| rgba_to_texture(ctx, "capture_overlay_bg", &self.capture.image))
            .clone();

        let img_w = self.capture.image.width().max(1) as f32;
        let img_h = self.capture.image.height().max(1) as f32;

        let mut outcome = OverlayOutcome::None;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let resp = ui.allocate_rect(rect, Sense::click_and_drag());

                // Draw frozen desktop screenshot
                let painter = ui.painter();
                painter.image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );

                // Handle region drag (ignore drags starting on the floating action bar)
                let over_popup = ctx.is_pointer_over_area() && !resp.hovered();
                if resp.drag_started() && !over_popup {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        self.drag_start = Some(pos);
                        self.drag_end = Some(pos);
                        self.dragging = true;
                    }
                }
                if resp.dragged() && self.dragging {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        self.drag_end = Some(pos);
                    }
                }
                if resp.drag_stopped() {
                    self.dragging = false;
                }

                // Dim outside the selection rectangle
                let dim = Color32::from_rgba_unmultiplied(10, 15, 28, 145);
                if let (Some(a), Some(b)) = (self.drag_start, self.drag_end) {
                    let sel = Rect::from_two_pos(a, b).intersect(rect);

                    // Top, Bottom, Left, Right dim bands
                    painter.rect_filled(
                        Rect::from_min_max(rect.min, Pos2::new(rect.max.x, sel.min.y)),
                        0.0,
                        dim,
                    );
                    painter.rect_filled(
                        Rect::from_min_max(Pos2::new(rect.min.x, sel.max.y), rect.max),
                        0.0,
                        dim,
                    );
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(rect.min.x, sel.min.y),
                            Pos2::new(sel.min.x, sel.max.y),
                        ),
                        0.0,
                        dim,
                    );
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(sel.max.x, sel.min.y),
                            Pos2::new(rect.max.x, sel.max.y),
                        ),
                        0.0,
                        dim,
                    );

                    // Selection border (Flameshot purple-blue accent)
                    painter.rect_stroke(
                        sel,
                        0.0,
                        Stroke::new(2.0, Color32::from_rgb(99, 102, 241)),
                        StrokeKind::Outside,
                    );

                    // Corner handles
                    for c in [sel.left_top(), sel.right_top(), sel.right_bottom(), sel.left_bottom()] {
                        painter.circle_filled(c, 4.5, Color32::WHITE);
                        painter.circle_stroke(c, 4.5, Stroke::new(1.5, Color32::from_rgb(99, 102, 241)));
                    }

                    // Convert screen rect to image pixel coordinates
                    let sx = img_w / rect.width().max(1.0);
                    let sy = img_h / rect.height().max(1.0);
                    let px = ((sel.min.x - rect.min.x) * sx).round().max(0.0) as u32;
                    let py = ((sel.min.y - rect.min.y) * sy).round().max(0.0) as u32;
                    let pw = (sel.width() * sx).round().max(1.0) as u32;
                    let ph = (sel.height() * sy).round().max(1.0) as u32;

                    // Live pixel dimensions HUD
                    let hud_pos = Pos2::new(sel.min.x, (sel.min.y - 26.0).max(rect.min.y + 4.0));
                    let hud_rect = Rect::from_min_size(hud_pos, Vec2::new(112.0, 22.0));
                    painter.rect_filled(hud_rect, 4.0, Color32::from_rgba_unmultiplied(15, 23, 42, 220));
                    painter.text(
                        hud_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{pw} x {ph} px"),
                        egui::FontId::monospace(12.0),
                        Color32::WHITE,
                    );

                    // Enter key confirms Edit or Start Recording immediately
                    if !self.dragging && pw > 4 && ph > 4 && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        outcome = if self.video_mode {
                            OverlayOutcome::StartRecord(px, py, pw, ph)
                        } else {
                            OverlayOutcome::Edit(px, py, pw, ph)
                        };
                    }

                    // Floating Flameshot-style action bar below selection once drag ends
                    if !self.dragging && pw > 4 && ph > 4 {
                        let bar_pos = Pos2::new(
                            sel.min.x.min(rect.max.x - 340.0).max(rect.min.x + 8.0),
                            (sel.max.y + 8.0).min(rect.max.y - 44.0),
                        );
                        egui::Area::new(egui::Id::new("capture_action_bar"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(bar_pos)
                            .show(ctx, |ui| {
                                egui::Frame::popup(ui.style())
                                    .fill(Color32::from_rgb(15, 23, 42))
                                    .stroke(Stroke::new(1.0, Color32::from_rgb(71, 85, 105)))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if self.video_mode {
                                                if ui
                                                    .button(
                                                        egui::RichText::new("Start Recording (Enter)")
                                                            .color(Color32::from_rgb(248, 113, 113))
                                                            .strong(),
                                                    )
                                                    .clicked()
                                                {
                                                    outcome = OverlayOutcome::StartRecord(px, py, pw, ph);
                                                }
                                            } else {
                                                if ui.button("Edit (Enter)").clicked() {
                                                    outcome = OverlayOutcome::Edit(px, py, pw, ph);
                                                }
                                                if ui.button("Copy").clicked() {
                                                    outcome = OverlayOutcome::Copy(px, py, pw, ph);
                                                }
                                                if ui.button("Save PNG").clicked() {
                                                    outcome = OverlayOutcome::Save(px, py, pw, ph);
                                                }
                                            }
                                            if ui.button("Cancel (Esc)").clicked() {
                                                outcome = OverlayOutcome::Cancel;
                                            }
                                        });
                                    });
                            });
                    }
                } else {
                    // Fullscreen dim + Window-Snap detection + crosshair + Magnifier Loupe
                    painter.rect_filled(rect, 0.0, dim);

                    let sx = img_w / rect.width().max(1.0);
                    let sy = img_h / rect.height().max(1.0);

                    if let Some(pointer) = ctx.pointer_hover_pos() {
                        // Window-Snap: find topmost visible window under cursor
                        let phys_x = self.capture.origin_x + ((pointer.x - rect.min.x) * sx) as i32;
                        let phys_y = self.capture.origin_y + ((pointer.y - rect.min.y) * sy) as i32;
                        if let Some(win) = self.windows.iter().find(|w| {
                            phys_x >= w.x
                                && phys_x <= w.x + w.width
                                && phys_y >= w.y
                                && phys_y <= w.y + w.height
                        }) {
                            let wx0 = rect.min.x + ((win.x - self.capture.origin_x) as f32 / sx);
                            let wy0 = rect.min.y + ((win.y - self.capture.origin_y) as f32 / sy);
                            let wx1 = rect.min.x
                                + ((win.x + win.width - self.capture.origin_x) as f32 / sx);
                            let wy1 = rect.min.y
                                + ((win.y + win.height - self.capture.origin_y) as f32 / sy);
                            let wrect =
                                Rect::from_min_max(Pos2::new(wx0, wy0), Pos2::new(wx1, wy1))
                                    .intersect(rect);
                            if wrect.width() > 20.0 && wrect.height() > 20.0 {
                                painter.rect_stroke(
                                    wrect,
                                    0.0,
                                    Stroke::new(2.5, Color32::from_rgb(56, 189, 248)),
                                    StrokeKind::Inside,
                                );
                                // Window title badge
                                let badge = Rect::from_min_size(
                                    Pos2::new(wrect.min.x + 4.0, wrect.min.y + 4.0),
                                    Vec2::new(260.0_f32.min(wrect.width() - 8.0).max(80.0), 22.0),
                                );
                                painter.rect_filled(
                                    badge,
                                    4.0,
                                    Color32::from_rgba_unmultiplied(15, 23, 42, 225),
                                );
                                let short = if win.title.len() > 34 {
                                    format!("{}...", &win.title[..34])
                                } else {
                                    win.title.clone()
                                };
                                painter.text(
                                    badge.left_center() + Vec2::new(6.0, 0.0),
                                    egui::Align2::LEFT_CENTER,
                                    short,
                                    egui::FontId::proportional(11.5),
                                    Color32::from_rgb(125, 211, 252),
                                );

                                // Single-click snaps selection to this window!
                                if resp.clicked() {
                                    self.drag_start = Some(wrect.min);
                                    self.drag_end = Some(wrect.max);
                                    self.dragging = false;
                                }
                            }
                        }

                        // Crosshair guides
                        let guide =
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 130));
                        painter.line_segment(
                            [Pos2::new(rect.min.x, pointer.y), Pos2::new(rect.max.x, pointer.y)],
                            guide,
                        );
                        painter.line_segment(
                            [Pos2::new(pointer.x, rect.min.y), Pos2::new(pointer.x, rect.max.y)],
                            guide,
                        );

                        // Magnifier Loupe (11x11 zoomed pixel grid + HEX color readout)
                        draw_magnifier_loupe(
                            painter,
                            &self.capture.image,
                            rect,
                            pointer,
                            sx,
                            sy,
                        );
                    }
                    let banner = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.min.y + 42.0),
                        Vec2::new(470.0, 34.0),
                    );
                    painter.rect_filled(
                        banner,
                        6.0,
                        Color32::from_rgba_unmultiplied(15, 23, 42, 225),
                    );
                    painter.text(
                        banner.center(),
                        egui::Align2::CENTER_CENTER,
                        "Drag to select region  •  Click a highlighted window to snap  •  Esc to cancel",
                        egui::FontId::proportional(13.0),
                        Color32::WHITE,
                    );
                }

                // Also show Magnifier Loupe while actively dragging a region
                if self.dragging {
                    if let Some(pointer) = ctx.pointer_hover_pos() {
                        let sx = img_w / rect.width().max(1.0);
                        let sy = img_h / rect.height().max(1.0);
                        draw_magnifier_loupe(
                            painter,
                            &self.capture.image,
                            rect,
                            pointer,
                            sx,
                            sy,
                        );
                    }
                }
            });

        outcome
    }
}

/// Draw a zoomed 11x11 pixel magnifier loupe next to the cursor with live HEX/RGB readout.
fn draw_magnifier_loupe(
    painter: &egui::Painter,
    img: &RgbaImage,
    screen_rect: Rect,
    pointer: Pos2,
    sx: f32,
    sy: f32,
) {
    let grid = 11i32;
    let half = grid / 2;
    let cell = 10.0;
    let loupe_w = grid as f32 * cell;
    let loupe_h = grid as f32 * cell;
    let total_h = loupe_h + 26.0;

    // Position loupe offset from cursor, flipping near right/bottom screen edges
    let mut ox = pointer.x + 22.0;
    let mut oy = pointer.y + 22.0;
    if ox + loupe_w + 8.0 > screen_rect.max.x {
        ox = pointer.x - loupe_w - 22.0;
    }
    if oy + total_h + 8.0 > screen_rect.max.y {
        oy = pointer.y - total_h - 22.0;
    }

    let box_rect = Rect::from_min_size(Pos2::new(ox, oy), Vec2::new(loupe_w, total_h));
    painter.rect_filled(box_rect, 4.0, Color32::from_rgba_unmultiplied(15, 23, 42, 240));

    let cx = ((pointer.x - screen_rect.min.x) * sx).round() as i32;
    let cy = ((pointer.y - screen_rect.min.y) * sy).round() as i32;
    let iw = img.width() as i32;
    let ih = img.height() as i32;

    let mut center_rgba = [0u8, 0, 0, 255];

    for dy in -half..=half {
        for dx in -half..=half {
            let px = (cx + dx).clamp(0, iw - 1) as u32;
            let py = (cy + dy).clamp(0, ih - 1) as u32;
            let p = img.get_pixel(px, py);
            if dx == 0 && dy == 0 {
                center_rgba = p.0;
            }
            let r = Rect::from_min_size(
                Pos2::new(ox + (dx + half) as f32 * cell, oy + (dy + half) as f32 * cell),
                Vec2::splat(cell),
            );
            painter.rect_filled(r, 0.0, Color32::from_rgb(p[0], p[1], p[2]));
        }
    }

    // Center pixel crosshair highlight
    let center_cell = Rect::from_min_size(
        Pos2::new(ox + half as f32 * cell, oy + half as f32 * cell),
        Vec2::splat(cell),
    );
    painter.rect_stroke(center_cell, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
    painter.rect_stroke(
        box_rect,
        4.0,
        Stroke::new(1.5, Color32::from_rgb(148, 163, 184)),
        StrokeKind::Outside,
    );

    // HEX + coordinates footer
    let hex = format!(
        "#{:02X}{:02X}{:02X} ({},{})",
        center_rgba[0], center_rgba[1], center_rgba[2], cx, cy
    );
    painter.text(
        Pos2::new(ox + loupe_w * 0.5, oy + loupe_h + 13.0),
        egui::Align2::CENTER_CENTER,
        hex,
        egui::FontId::monospace(10.0),
        Color32::WHITE,
    );
}
