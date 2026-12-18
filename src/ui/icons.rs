use crate::document::ToolKind;
use egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// Draw a crisp, DPI-independent vector icon for each SnagShot tool.
pub fn draw_tool_icon(painter: &Painter, rect: Rect, tool: ToolKind, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.34;
    let stroke = Stroke::new(1.8, color);
    let thin = Stroke::new(1.3, color);

    match tool {
        ToolKind::Select => {
            // Pointer cursor arrow
            let pts = vec![
                Pos2::new(c.x - s * 0.55, c.y - s * 0.85),
                Pos2::new(c.x - s * 0.55, c.y + s * 0.85),
                Pos2::new(c.x - s * 0.05, c.y + s * 0.35),
                Pos2::new(c.x + s * 0.45, c.y + s * 0.85),
                Pos2::new(c.x + s * 0.65, c.y + s * 0.65),
                Pos2::new(c.x + s * 0.2, c.y + s * 0.15),
                Pos2::new(c.x + s * 0.75, c.y + s * 0.15),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        ToolKind::Pan => {
            // Open palm / hand icon (4 fingers + thumb + palm)
            let palm = Rect::from_center_size(
                Pos2::new(c.x + s * 0.05, c.y + s * 0.35),
                Vec2::new(s * 1.15, s * 0.9),
            );
            painter.rect_filled(palm, s * 0.3, color);

            // 4 upright fingers
            let finger_x = [-0.42, -0.12, 0.18, 0.48];
            let finger_top = [-0.55, -0.82, -0.78, -0.45];
            for i in 0..4 {
                let fx = c.x + s * finger_x[i];
                let top = Pos2::new(fx, c.y + s * finger_top[i]);
                let bot = Pos2::new(fx, c.y + s * 0.15);
                painter.line_segment([top, bot], Stroke::new((s * 0.24).max(2.0), color));
            }
            // Thumb on left
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.8, c.y + s * 0.1),
                    Pos2::new(c.x - s * 0.45, c.y + s * 0.45),
                ],
                Stroke::new((s * 0.26).max(2.0), color),
            );
        }
        ToolKind::Arrow => {
            let p0 = Pos2::new(c.x - s * 0.85, c.y + s * 0.75);
            let p1 = Pos2::new(c.x + s * 0.8, c.y - s * 0.8);
            painter.line_segment([p0, p1], stroke);
            // Arrowhead
            let h1 = Pos2::new(p1.x - s * 0.7, p1.y + s * 0.1);
            let h2 = Pos2::new(p1.x - s * 0.1, p1.y + s * 0.7);
            painter.add(egui::Shape::convex_polygon(vec![p1, h1, h2], color, Stroke::NONE));
        }
        ToolKind::Line => {
            let p0 = Pos2::new(c.x - s * 0.85, c.y + s * 0.75);
            let p1 = Pos2::new(c.x + s * 0.85, c.y - s * 0.75);
            painter.line_segment([p0, p1], Stroke::new(2.2, color));
            painter.circle_filled(p0, 2.2, color);
            painter.circle_filled(p1, 2.2, color);
        }
        ToolKind::Rectangle => {
            let r = Rect::from_center_size(c, Vec2::new(s * 1.7, s * 1.3));
            painter.rect_stroke(r, 1.5, stroke, StrokeKind::Inside);
        }
        ToolKind::Ellipse => {
            painter.circle_stroke(c, s * 0.8, stroke);
        }
        ToolKind::Callout => {
            // Speech bubble rectangle + tail
            let r = Rect::from_center_size(
                Pos2::new(c.x, c.y - s * 0.15),
                Vec2::new(s * 1.7, s * 1.15),
            );
            painter.rect_stroke(r, 3.0, stroke, StrokeKind::Inside);
            let t0 = Pos2::new(c.x - s * 0.35, r.max.y);
            let t1 = Pos2::new(c.x - s * 0.65, c.y + s * 0.9);
            let t2 = Pos2::new(c.x + s * 0.05, r.max.y);
            painter.line_segment([t0, t1], stroke);
            painter.line_segment([t1, t2], stroke);
        }
        ToolKind::Text => {
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                "T",
                FontId::proportional(s * 2.1),
                color,
            );
        }
        ToolKind::Step => {
            painter.circle_filled(c, s * 0.88, color);
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                "1",
                FontId::proportional(s * 1.35),
                Color32::from_rgb(15, 23, 42),
            );
        }
        ToolKind::Highlighter => {
            // Thick diagonal marker bar + underline
            let p0 = Pos2::new(c.x - s * 0.7, c.y + s * 0.3);
            let p1 = Pos2::new(c.x + s * 0.6, c.y - s * 0.75);
            painter.line_segment([p0, p1], Stroke::new(4.5, color));
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.85, c.y + s * 0.75),
                    Pos2::new(c.x + s * 0.85, c.y + s * 0.75),
                ],
                Stroke::new(2.2, Color32::from_rgb(250, 204, 21)),
            );
        }
        ToolKind::Freehand => {
            // Smooth S-curve stroke
            let pts = vec![
                Pos2::new(c.x - s * 0.85, c.y + s * 0.55),
                Pos2::new(c.x - s * 0.3, c.y - s * 0.6),
                Pos2::new(c.x + s * 0.3, c.y + s * 0.5),
                Pos2::new(c.x + s * 0.85, c.y - s * 0.55),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        ToolKind::Blur => {
            // Soft concentric / droplet dots representing blur
            let soft = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110);
            let med = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 180);
            painter.circle_filled(c, s * 0.88, soft);
            painter.circle_filled(c, s * 0.55, med);
            painter.circle_filled(c, s * 0.25, color);
        }
        ToolKind::Pixelate => {
            // 3x3 mosaic checker grid
            let cell = s * 0.55;
            let start = Pos2::new(c.x - cell * 1.5, c.y - cell * 1.5);
            for gy in 0..3 {
                for gx in 0..3 {
                    let r = Rect::from_min_size(
                        Pos2::new(start.x + gx as f32 * cell, start.y + gy as f32 * cell),
                        Vec2::splat(cell - 1.0),
                    );
                    let alpha = if (gx + gy) % 2 == 0 { 235 } else { 85 };
                    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
                    painter.rect_filled(r, 0.5, fill);
                }
            }
        }
        ToolKind::Spotlight => {
            // Dimmed outer frame + bright center circle
            let outer = Rect::from_center_size(c, Vec2::splat(s * 1.75));
            let dim = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 70);
            painter.rect_filled(outer, 2.0, dim);
            painter.rect_stroke(outer, 2.0, thin, StrokeKind::Inside);
            painter.circle_filled(c, s * 0.45, color);
        }
        ToolKind::Stamp => {
            // 5-point star
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = (i as f32) * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
                let rad = if i % 2 == 0 { s * 0.9 } else { s * 0.4 };
                pts.push(Pos2::new(c.x + rad * angle.cos(), c.y + rad * angle.sin()));
            }
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        ToolKind::CutOut => {
            // Top & bottom blocks with a jagged cut line across the middle
            let top = Rect::from_min_max(
                Pos2::new(c.x - s * 0.8, c.y - s * 0.8),
                Pos2::new(c.x + s * 0.8, c.y - s * 0.2),
            );
            let bot = Rect::from_min_max(
                Pos2::new(c.x - s * 0.8, c.y + s * 0.2),
                Pos2::new(c.x + s * 0.8, c.y + s * 0.8),
            );
            painter.rect_stroke(top, 1.0, thin, StrokeKind::Inside);
            painter.rect_stroke(bot, 1.0, thin, StrokeKind::Inside);
            let zig = vec![
                Pos2::new(c.x - s * 0.95, c.y),
                Pos2::new(c.x - s * 0.45, c.y - s * 0.15),
                Pos2::new(c.x, c.y + s * 0.15),
                Pos2::new(c.x + s * 0.45, c.y - s * 0.15),
                Pos2::new(c.x + s * 0.95, c.y),
            ];
            painter.add(egui::Shape::line(zig, stroke));
        }
        ToolKind::MagicFill => {
            // Magic wand + sparkle rays
            painter.line_segment(
                [
                    Pos2::new(c.x - s * 0.8, c.y + s * 0.8),
                    Pos2::new(c.x + s * 0.35, c.y - s * 0.35),
                ],
                Stroke::new(2.2, color),
            );
            let sp = Pos2::new(c.x + s * 0.45, c.y - s * 0.45);
            for (dx, dy) in [
                (0.0, -0.45),
                (0.0, 0.45),
                (-0.45, 0.0),
                (0.45, 0.0),
            ] {
                painter.line_segment(
                    [sp, Pos2::new(sp.x + dx * s, sp.y + dy * s)],
                    Stroke::new(1.5, Color32::from_rgb(250, 204, 21)),
                );
            }
        }
        ToolKind::Crop => {
            // Interlocking crop corner brackets
            let p_lt = Pos2::new(c.x - s * 0.55, c.y - s * 0.55);
            let p_rb = Pos2::new(c.x + s * 0.55, c.y + s * 0.55);
            // Left vertical + bottom horizontal
            painter.line_segment(
                [Pos2::new(p_lt.x, c.y - s * 0.9), Pos2::new(p_lt.x, p_rb.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(p_lt.x, p_rb.y), Pos2::new(c.x + s * 0.9, p_rb.y)],
                stroke,
            );
            // Top horizontal + right vertical
            painter.line_segment(
                [Pos2::new(c.x - s * 0.9, p_lt.y), Pos2::new(p_rb.x, p_lt.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(p_rb.x, p_lt.y), Pos2::new(p_rb.x, c.y + s * 0.9)],
                stroke,
            );
        }
    }
}
