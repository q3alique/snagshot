pub mod effects;

use crate::document::{Annotation, AnnotationShape, Document, LineStyle, StampKind};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::{imageops, Rgba, RgbaImage};
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, StrokeDash,
    Transform,
};

static SYSTEM_FONT: OnceLock<Option<FontArc>> = OnceLock::new();

fn load_system_font() -> Option<&'static FontArc> {
    SYSTEM_FONT
        .get_or_init(|| {
            let candidates = [
                r"C:\Windows\Fonts\segoeui.ttf",
                r"C:\Windows\Fonts\arial.ttf",
                r"C:\Windows\Fonts\calibri.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ];
            for path in candidates {
                if let Ok(bytes) = std::fs::read(path) {
                    if let Ok(font) = FontArc::try_from_vec(bytes) {
                        return Some(font);
                    }
                }
            }
            None
        })
        .as_ref()
}

/// Render the full non-destructive document (base image + crop + color filters +
/// magic fill + blur/pixelate/spotlight + vector annotations + cutout + border + drop shadow)
/// into a crisp full-resolution `RgbaImage` ready for export or clipboard.
pub fn compose_document(doc: &Document) -> RgbaImage {
    compose_document_with_padding(doc, true).0
}

/// Same as `compose_document`, also returning `[pad_left, pad_top]` in base pixels
/// when auto-expanding canvas is enabled so the editor keeps coordinates aligned.
pub fn compose_document_with_padding(doc: &Document, auto_expand: bool) -> (RgbaImage, [f32; 2]) {
    let mut img = doc.base_image.clone();
    let fx = &doc.meta.effects;

    // 1. Color filters
    effects::apply_color_filters(&mut img, fx);

    // 2. Raster-modifying annotations (MagicFill, Blur, Pixelate, Spotlight) on base coords
    let mut spotlights = Vec::new();
    for ann in &doc.meta.annotations {
        match &ann.shape {
            AnnotationShape::MagicFill { min, max } => {
                effects::apply_magic_fill_region(
                    &mut img,
                    min[0].max(0.0) as u32,
                    min[1].max(0.0) as u32,
                    max[0].max(0.0) as u32,
                    max[1].max(0.0) as u32,
                );
            }
            AnnotationShape::Blur { min, max } => {
                effects::apply_blur_region(
                    &mut img,
                    min[0].max(0.0) as u32,
                    min[1].max(0.0) as u32,
                    max[0].max(0.0) as u32,
                    max[1].max(0.0) as u32,
                    ann.style.blur_radius,
                );
            }
            AnnotationShape::Pixelate { min, max } => {
                effects::apply_pixelate_region(
                    &mut img,
                    min[0].max(0.0) as u32,
                    min[1].max(0.0) as u32,
                    max[0].max(0.0) as u32,
                    max[1].max(0.0) as u32,
                    ann.style.pixel_block_size,
                );
            }
            AnnotationShape::Spotlight { min, max } => {
                spotlights.push([
                    min[0].min(max[0]).max(0.0) as u32,
                    min[1].min(max[1]).max(0.0) as u32,
                    min[0].max(max[0]).max(0.0) as u32,
                    min[1].max(max[1]).max(0.0) as u32,
                ]);
            }
            _ => {}
        }
    }
    if !spotlights.is_empty() {
        effects::apply_spotlights(&mut img, &spotlights);
    }

    // 2b. Auto-Expanding Canvas: expand canvas if any annotation extends beyond image bounds
    let mut pad_left = 0.0f32;
    let mut pad_top = 0.0f32;
    if auto_expand && fx.crop.is_none() {
        let mut min_x = 0.0f32;
        let mut min_y = 0.0f32;
        let mut max_x = img.width() as f32;
        let mut max_y = img.height() as f32;
        for ann in &doc.meta.annotations {
            if matches!(ann.shape, AnnotationShape::CutOut { .. }) {
                continue;
            }
            let [x0, y0, x1, y1] = ann.bounding_box();
            let half_sw = ann.style.stroke_width * 0.5 + 2.0;
            if x0 - half_sw < 0.0 {
                min_x = min_x.min(x0 - half_sw - 8.0);
            }
            if y0 - half_sw < 0.0 {
                min_y = min_y.min(y0 - half_sw - 8.0);
            }
            if x1 + half_sw > img.width() as f32 {
                max_x = max_x.max(x1 + half_sw + 8.0);
            }
            if y1 + half_sw > img.height() as f32 {
                max_y = max_y.max(y1 + half_sw + 8.0);
            }
        }
        let pl = (-min_x).max(0.0).ceil().min(600.0) as u32;
        let pt = (-min_y).max(0.0).ceil().min(600.0) as u32;
        let pr = (max_x - img.width() as f32).max(0.0).ceil().min(600.0) as u32;
        let pb = (max_y - img.height() as f32).max(0.0).ceil().min(600.0) as u32;
        if pl > 0 || pt > 0 || pr > 0 || pb > 0 {
            let mut expanded = RgbaImage::from_pixel(
                img.width() + pl + pr,
                img.height() + pt + pb,
                Rgba([255, 255, 255, 255]),
            );
            imageops::overlay(&mut expanded, &img, pl as i64, pt as i64);
            img = expanded;
            pad_left = pl as f32;
            pad_top = pt as f32;
        }
    }

    // 3. Vector annotations rendered via tiny-skia (shifted by auto-expand padding)
    let transform = Transform::from_translate(pad_left, pad_top);
    if let Some(mut pixmap) = Pixmap::new(img.width().max(1), img.height().max(1)) {
        for ann in &doc.meta.annotations {
            draw_vector_annotation(&mut pixmap, ann, transform);
        }
        blend_pixmap_onto_image(&mut img, &pixmap);
    }

    // 4. Text / Step number / Callout text rasterization via ab_glyph
    for ann in &doc.meta.annotations {
        draw_text_elements(&mut img, ann, pad_left, pad_top);
    }

    // 5. CutOut slices
    for ann in &doc.meta.annotations {
        if let AnnotationShape::CutOut { start, end, axis } = &ann.shape {
            let offset = match axis {
                crate::document::CutOutAxis::Horizontal => pad_top,
                crate::document::CutOutAxis::Vertical => pad_left,
            };
            img = effects::apply_cutout(&img, *start + offset, *end + offset, *axis);
        }
    }

    // 6. Non-destructive crop
    if let Some([cx, cy, cw, ch]) = fx.crop {
        let cx = cx.min(img.width().saturating_sub(1));
        let cy = cy.min(img.height().saturating_sub(1));
        let cw = cw.min(img.width() - cx).max(1);
        let ch = ch.min(img.height() - cy).max(1);
        img = imageops::crop_imm(&img, cx, cy, cw, ch).to_image();
    }

    // 7. Outer Border & Drop Shadow
    if fx.border_width > 0 {
        img = effects::apply_border(&img, fx.border_width, fx.border_color);
    }
    if fx.drop_shadow {
        img = effects::apply_drop_shadow(&img, fx.shadow_size);
    }

    (img, [pad_left, pad_top])
}

fn skia_color(rgba: [u8; 4], opacity: f32) -> Color {
    let a = ((rgba[3] as f32 / 255.0) * opacity).clamp(0.0, 1.0);
    Color::from_rgba(
        rgba[0] as f32 / 255.0,
        rgba[1] as f32 / 255.0,
        rgba[2] as f32 / 255.0,
        a,
    )
    .unwrap_or(Color::BLACK)
}

fn draw_vector_annotation(pixmap: &mut Pixmap, ann: &Annotation, transform: Transform) {
    let mut stroke_paint = Paint::default();
    stroke_paint.anti_alias = true;
    stroke_paint.set_color(skia_color(ann.style.stroke_color, ann.style.opacity));

    let sw = ann.style.stroke_width.max(1.0);
    let dash = match ann.style.line_style {
        LineStyle::Solid => None,
        LineStyle::Dashed => StrokeDash::new(vec![sw * 3.5, sw * 2.2], 0.0),
        LineStyle::Dotted => StrokeDash::new(vec![sw * 0.4, sw * 2.2], 0.0),
    };

    let mut stroke = Stroke {
        width: sw,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        dash,
        ..Default::default()
    };

    match &ann.shape {
        AnnotationShape::Line { start, end } => {
            let mut pb = PathBuilder::new();
            pb.move_to(start[0], start[1]);
            pb.line_to(end[0], end[1]);
            if let Some(path) = pb.finish() {
                pixmap.stroke_path(&path, &stroke_paint, &stroke, transform, None);
            }
        }
        AnnotationShape::Arrow { start, end } => {
            let mut pb = PathBuilder::new();
            pb.move_to(start[0], start[1]);
            pb.line_to(end[0], end[1]);
            if let Some(path) = pb.finish() {
                pixmap.stroke_path(&path, &stroke_paint, &stroke, transform, None);
            }
            draw_arrowhead(pixmap, *start, *end, sw, &stroke_paint, transform);
            if ann.style.double_headed {
                draw_arrowhead(pixmap, *end, *start, sw, &stroke_paint, transform);
            }
        }
        AnnotationShape::Rectangle { min, max } => {
            let x = min[0].min(max[0]);
            let y = min[1].min(max[1]);
            let w = (max[0] - min[0]).abs().max(1.0);
            let h = (max[1] - min[1]).abs().max(1.0);
            let r = ann.style.corner_radius.min(w * 0.5).min(h * 0.5).max(0.0);
            let path = if r > 0.5 {
                rounded_rect_path(x, y, w, h, r)
            } else {
                Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect)
            };
            if let Some(path) = path {
                if let Some(fill) = ann.style.fill_color {
                    let mut fp = Paint::default();
                    fp.anti_alias = true;
                    fp.set_color(skia_color(fill, ann.style.opacity));
                    pixmap.fill_path(&path, &fp, FillRule::Winding, transform, None);
                }
                pixmap.stroke_path(&path, &stroke_paint, &stroke, transform, None);
            }
        }
        AnnotationShape::Ellipse { min, max } => {
            let x = min[0].min(max[0]);
            let y = min[1].min(max[1]);
            let w = (max[0] - min[0]).abs().max(1.0);
            let h = (max[1] - min[1]).abs().max(1.0);
            if let Some(rect) = Rect::from_xywh(x, y, w, h) {
                if let Some(path) = PathBuilder::from_oval(rect) {
                    if let Some(fill) = ann.style.fill_color {
                        let mut fp = Paint::default();
                        fp.anti_alias = true;
                        fp.set_color(skia_color(fill, ann.style.opacity));
                        pixmap.fill_path(&path, &fp, FillRule::Winding, transform, None);
                    }
                    pixmap.stroke_path(&path, &stroke_paint, &stroke, transform, None);
                }
            }
        }
        AnnotationShape::Callout { min, max, tail, .. } => {
            let x = min[0].min(max[0]);
            let y = min[1].min(max[1]);
            let w = (max[0] - min[0]).abs().max(24.0);
            let h = (max[1] - min[1]).abs().max(24.0);
            let cx = x + w * 0.5;
            let cy = y + h * 0.5;

            let fill_rgba = ann.style.fill_color.unwrap_or([255, 255, 255, 240]);
            let mut fp = Paint::default();
            fp.anti_alias = true;
            fp.set_color(skia_color(fill_rgba, ann.style.opacity));

            // Tail triangle
            let mut tb = PathBuilder::new();
            tb.move_to(cx - 10.0, cy);
            tb.line_to(cx + 10.0, cy);
            tb.line_to(tail[0], tail[1]);
            tb.close();
            if let Some(tp) = tb.finish() {
                pixmap.fill_path(&tp, &fp, FillRule::Winding, transform, None);
                pixmap.stroke_path(&tp, &stroke_paint, &stroke, transform, None);
            }

            let r = ann.style.corner_radius.max(6.0).min(w * 0.4).min(h * 0.4);
            if let Some(path) = rounded_rect_path(x, y, w, h, r) {
                pixmap.fill_path(&path, &fp, FillRule::Winding, transform, None);
                pixmap.stroke_path(&path, &stroke_paint, &stroke, transform, None);
            }
        }
        AnnotationShape::Step { center, radius, .. } => {
            if let Some(path) = PathBuilder::from_circle(center[0], center[1], *radius) {
                pixmap.fill_path(&path, &stroke_paint, FillRule::Winding, transform, None);
                let mut border = Paint::default();
                border.anti_alias = true;
                border.set_color(Color::WHITE);
                let bs = Stroke {
                    width: 2.5,
                    ..Default::default()
                };
                pixmap.stroke_path(&path, &border, &bs, transform, None);
            }
        }
        AnnotationShape::Highlighter { points } => {
            if points.len() >= 2 {
                let mut pb = PathBuilder::new();
                pb.move_to(points[0][0], points[0][1]);
                for p in &points[1..] {
                    pb.line_to(p[0], p[1]);
                }
                if let Some(path) = pb.finish() {
                    let mut hp = Paint::default();
                    hp.anti_alias = true;
                    hp.set_color(skia_color(ann.style.stroke_color, 0.35));
                    stroke.dash = None;
                    stroke.width = (ann.style.stroke_width * 4.5).max(16.0);
                    pixmap.stroke_path(&path, &hp, &stroke, transform, None);
                }
            }
        }
        AnnotationShape::Freehand { points } => {
            if points.len() >= 2 {
                let mut pb = PathBuilder::new();
                pb.move_to(points[0][0], points[0][1]);
                for p in &points[1..] {
                    pb.line_to(p[0], p[1]);
                }
                if let Some(path) = pb.finish() {
                    pixmap.stroke_path(&path, &stroke_paint, &stroke, transform, None);
                }
            }
        }
        AnnotationShape::Stamp { center, size, kind } => {
            draw_stamp(pixmap, *center, *size, *kind, ann.style.opacity, transform);
        }
        _ => {}
    }
}

fn draw_arrowhead(
    pixmap: &mut Pixmap,
    from: [f32; 2],
    tip: [f32; 2],
    sw: f32,
    paint: &Paint,
    transform: Transform,
) {
    let dx = tip[0] - from[0];
    let dy = tip[1] - from[1];
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (sw * 4.2).max(14.0);
    let head_w = head_len * 0.55;
    let base_x = tip[0] - ux * head_len;
    let base_y = tip[1] - uy * head_len;
    let left_x = base_x - uy * head_w;
    let left_y = base_y + ux * head_w;
    let right_x = base_x + uy * head_w;
    let right_y = base_y - ux * head_w;

    let mut hb = PathBuilder::new();
    hb.move_to(tip[0], tip[1]);
    hb.line_to(left_x, left_y);
    hb.line_to(right_x, right_y);
    hb.close();
    if let Some(head) = hb.finish() {
        pixmap.fill_path(&head, paint, FillRule::Winding, transform, None);
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn draw_stamp(
    pixmap: &mut Pixmap,
    center: [f32; 2],
    size: f32,
    kind: StampKind,
    opacity: f32,
    transform: Transform,
) {
    let r = size * 0.5;
    let mut bg = Paint::default();
    bg.anti_alias = true;
    let mut fg = Paint::default();
    fg.anti_alias = true;
    fg.set_color(Color::from_rgba(1.0, 1.0, 1.0, opacity).unwrap_or(Color::WHITE));

    let bg_rgba = match kind {
        StampKind::Check => [34, 197, 94, 255],
        StampKind::Cross => [239, 68, 68, 255],
        StampKind::Warning => [245, 158, 11, 255],
        StampKind::Info => [59, 130, 246, 255],
        StampKind::Star => [234, 179, 8, 255],
        StampKind::Cursor => [15, 23, 42, 255],
    };
    bg.set_color(skia_color(bg_rgba, opacity));

    if let Some(circle) = PathBuilder::from_circle(center[0], center[1], r) {
        pixmap.fill_path(&circle, &bg, FillRule::Winding, transform, None);
    }

    let stroke = Stroke {
        width: (size * 0.1).max(2.5),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };

    let mut pb = PathBuilder::new();
    match kind {
        StampKind::Check => {
            pb.move_to(center[0] - r * 0.45, center[1]);
            pb.line_to(center[0] - r * 0.1, center[1] + r * 0.35);
            pb.line_to(center[0] + r * 0.5, center[1] - r * 0.35);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &fg, &stroke, transform, None);
            }
        }
        StampKind::Cross => {
            pb.move_to(center[0] - r * 0.4, center[1] - r * 0.4);
            pb.line_to(center[0] + r * 0.4, center[1] + r * 0.4);
            pb.move_to(center[0] + r * 0.4, center[1] - r * 0.4);
            pb.line_to(center[0] - r * 0.4, center[1] + r * 0.4);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &fg, &stroke, transform, None);
            }
        }
        StampKind::Warning | StampKind::Info => {
            pb.move_to(center[0], center[1] - r * 0.45);
            pb.line_to(center[0], center[1] + r * 0.15);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &fg, &stroke, transform, None);
            }
            if let Some(dot) = PathBuilder::from_circle(center[0], center[1] + r * 0.42, r * 0.1) {
                pixmap.fill_path(&dot, &fg, FillRule::Winding, transform, None);
            }
        }
        StampKind::Star => {
            for i in 0..10 {
                let angle = (i as f32) * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
                let rad = if i % 2 == 0 { r * 0.65 } else { r * 0.3 };
                let x = center[0] + rad * angle.cos();
                let y = center[1] + rad * angle.sin();
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            pb.close();
            if let Some(p) = pb.finish() {
                pixmap.fill_path(&p, &fg, FillRule::Winding, transform, None);
            }
        }
        StampKind::Cursor => {
            pb.move_to(center[0] - r * 0.25, center[1] - r * 0.5);
            pb.line_to(center[0] - r * 0.25, center[1] + r * 0.45);
            pb.line_to(center[0] + r * 0.05, center[1] + r * 0.2);
            pb.line_to(center[0] + r * 0.45, center[1] + r * 0.2);
            pb.close();
            if let Some(p) = pb.finish() {
                pixmap.fill_path(&p, &fg, FillRule::Winding, transform, None);
            }
        }
    }
}

fn blend_pixmap_onto_image(img: &mut RgbaImage, pixmap: &Pixmap) {
    let data = pixmap.data();
    let w = img.width() as usize;
    let h = img.height() as usize;
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let sa = data[idx + 3] as f32 / 255.0;
            if sa <= 0.0 {
                continue;
            }
            // tiny-skia stores premultiplied RGBA
            let sr = data[idx] as f32;
            let sg = data[idx + 1] as f32;
            let sb = data[idx + 2] as f32;
            let dst = img.get_pixel_mut(x as u32, y as u32);
            let inv = 1.0 - sa;
            dst[0] = (sr + dst[0] as f32 * inv).clamp(0.0, 255.0) as u8;
            dst[1] = (sg + dst[1] as f32 * inv).clamp(0.0, 255.0) as u8;
            dst[2] = (sb + dst[2] as f32 * inv).clamp(0.0, 255.0) as u8;
            dst[3] = ((sa + (dst[3] as f32 / 255.0) * inv) * 255.0).clamp(0.0, 255.0) as u8;
        }
    }
}

fn draw_text_elements(img: &mut RgbaImage, ann: &Annotation, pad_left: f32, pad_top: f32) {
    let Some(font) = load_system_font() else {
        return;
    };
    match &ann.shape {
        AnnotationShape::Text { pos, text } => {
            let mut c = ann.style.stroke_color;
            c[3] = ((c[3] as f32) * ann.style.opacity).clamp(0.0, 255.0) as u8;
            rasterize_text(
                img,
                font,
                text,
                pos[0] + pad_left,
                pos[1] + pad_top,
                ann.style.font_size,
                c,
            );
        }
        AnnotationShape::Callout { min, max, text, .. } => {
            let x = min[0].min(max[0]) + 10.0 + pad_left;
            let y = min[1].min(max[1]) + 10.0 + pad_top;
            let alpha = (255.0 * ann.style.opacity).clamp(0.0, 255.0) as u8;
            rasterize_text(
                img,
                font,
                text,
                x,
                y,
                ann.style.font_size,
                [15, 23, 42, alpha],
            );
        }
        AnnotationShape::Step { center, number, radius } => {
            let label = number.to_string();
            let scale = (*radius * 1.15).max(12.0);
            let approx_w = label.len() as f32 * scale * 0.52;
            rasterize_text(
                img,
                font,
                &label,
                center[0] + pad_left - approx_w * 0.5,
                center[1] + pad_top - scale * 0.55,
                scale,
                [255, 255, 255, 255],
            );
        }
        _ => {}
    }
}

fn rasterize_text(
    img: &mut RgbaImage,
    font: &FontArc,
    text: &str,
    x: f32,
    y: f32,
    px_size: f32,
    color: [u8; 4],
) {
    let scale = PxScale::from(px_size.max(8.0));
    let scaled = font.as_scaled(scale);
    let line_height = scaled.height() + scaled.line_gap();
    let ascent = scaled.ascent();

    for (line_idx, line) in text.lines().enumerate() {
        let mut cursor_x = x;
        let baseline_y = y + ascent + (line_idx as f32) * line_height;
        let mut prev_glyph = None;

        for ch in line.chars() {
            let glyph_id = font.glyph_id(ch);
            if let Some(prev) = prev_glyph {
                cursor_x += scaled.kern(prev, glyph_id);
            }
            let glyph = glyph_id.with_scale_and_position(scale, ab_glyph::point(cursor_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px >= 0 && py >= 0 && (px as u32) < img.width() && (py as u32) < img.height() {
                        let alpha = (cov * (color[3] as f32 / 255.0)).clamp(0.0, 1.0);
                        let dst = img.get_pixel_mut(px as u32, py as u32);
                        let inv = 1.0 - alpha;
                        dst[0] = (color[0] as f32 * alpha + dst[0] as f32 * inv) as u8;
                        dst[1] = (color[1] as f32 * alpha + dst[1] as f32 * inv) as u8;
                        dst[2] = (color[2] as f32 * alpha + dst[2] as f32 * inv) as u8;
                        dst[3] = 255;
                    }
                });
            }
            cursor_x += scaled.h_advance(glyph_id);
            prev_glyph = Some(glyph_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{AnnotationStyle, CutOutAxis, StampKind};
    use image::Rgba;

    #[test]
    fn compose_document_applies_annotations_and_effects() {
        let base = RgbaImage::from_pixel(200, 120, Rgba([240, 240, 240, 255]));
        let mut doc = Document::from_capture(base, "TestApp".into());

        doc.push_undo_checkpoint();
        doc.meta.annotations.push(Annotation::new(
            AnnotationShape::Arrow {
                start: [10.0, 10.0],
                end: [100.0, 60.0],
            },
            AnnotationStyle::default(),
        ));
        doc.meta.annotations.push(Annotation::new(
            AnnotationShape::Blur {
                min: [20.0, 20.0],
                max: [60.0, 50.0],
            },
            AnnotationStyle::default(),
        ));
        doc.meta.annotations.push(Annotation::new(
            AnnotationShape::Step {
                center: [140.0, 40.0],
                number: 1,
                radius: 16.0,
            },
            AnnotationStyle::default(),
        ));
        doc.meta.annotations.push(Annotation::new(
            AnnotationShape::Stamp {
                center: [170.0, 80.0],
                size: 28.0,
                kind: StampKind::Check,
            },
            AnnotationStyle::default(),
        ));
        doc.meta.annotations.push(Annotation::new(
            AnnotationShape::CutOut {
                start: 50.0,
                end: 70.0,
                axis: CutOutAxis::Horizontal,
            },
            AnnotationStyle::default(),
        ));

        doc.meta.effects.border_width = 4;
        doc.meta.effects.drop_shadow = true;
        doc.meta.effects.shadow_size = 8;

        let out = compose_document(&doc);
        // Original 200x120 -> cutout -20h = 200x100 -> border +8/+8 = 208x108 -> shadow +16/+16 = 224x124
        assert_eq!(out.width(), 224);
        assert_eq!(out.height(), 124);

        assert!(doc.undo());
        assert!(doc.meta.annotations.is_empty());
        assert!(doc.redo());
        assert_eq!(doc.meta.annotations.len(), 5);
    }
}
