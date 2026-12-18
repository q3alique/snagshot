use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolKind {
    Select,
    Pan,
    Arrow,
    Line,
    Rectangle,
    Ellipse,
    Callout,
    Text,
    Step,
    Highlighter,
    Freehand,
    Blur,
    Pixelate,
    Spotlight,
    Stamp,
    CutOut,
    MagicFill,
    Crop,
}

impl ToolKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Select => "Select (V)",
            Self::Pan => "Hand / Pan (H or Space+Drag)",
            Self::Arrow => "Arrow (A)",
            Self::Line => "Line (L)",
            Self::Rectangle => "Rectangle (R)",
            Self::Ellipse => "Ellipse (E)",
            Self::Callout => "Callout (Q)",
            Self::Text => "Text (T)",
            Self::Step => "Step Badge (S)",
            Self::Highlighter => "Highlighter (M)",
            Self::Freehand => "Freehand Pen (P)",
            Self::Blur => "Blur (B)",
            Self::Pixelate => "Pixelate (X)",
            Self::Spotlight => "Spotlight (O)",
            Self::Stamp => "Stamp (K)",
            Self::CutOut => "Cut Out (U)",
            Self::MagicFill => "Magic Fill / Erase (F)",
            Self::Crop => "Crop (C)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl LineStyle {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Dashed => "Dashed",
            Self::Dotted => "Dotted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StampKind {
    Check,
    Cross,
    Warning,
    Info,
    Star,
    Cursor,
}

impl StampKind {
    pub fn all() -> &'static [StampKind] {
        &[
            Self::Check,
            Self::Cross,
            Self::Warning,
            Self::Info,
            Self::Star,
            Self::Cursor,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Check => "Check",
            Self::Cross => "Cross",
            Self::Warning => "Warning",
            Self::Info => "Info",
            Self::Star => "Star",
            Self::Cursor => "Cursor",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CutOutAxis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotationStyle {
    pub stroke_color: [u8; 4],
    pub fill_color: Option<[u8; 4]>,
    pub stroke_width: f32,
    pub font_size: f32,
    pub opacity: f32,
    pub blur_radius: f32,
    pub pixel_block_size: u32,
    pub stamp_kind: StampKind,
    pub cutout_axis: CutOutAxis,
    #[serde(default)]
    pub line_style: LineStyle,
    #[serde(default)]
    pub double_headed: bool,
    #[serde(default)]
    pub corner_radius: f32,
}

impl Default for AnnotationStyle {
    fn default() -> Self {
        Self {
            stroke_color: [239, 68, 68, 255], // Vibrant Snagit red
            fill_color: None,
            stroke_width: 4.0,
            font_size: 20.0,
            opacity: 1.0,
            blur_radius: 10.0,
            pixel_block_size: 12,
            stamp_kind: StampKind::Check,
            cutout_axis: CutOutAxis::Horizontal,
            line_style: LineStyle::Solid,
            double_headed: false,
            corner_radius: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AnnotationShape {
    Arrow { start: [f32; 2], end: [f32; 2] },
    Line { start: [f32; 2], end: [f32; 2] },
    Rectangle { min: [f32; 2], max: [f32; 2] },
    Ellipse { min: [f32; 2], max: [f32; 2] },
    Callout { min: [f32; 2], max: [f32; 2], tail: [f32; 2], text: String },
    Text { pos: [f32; 2], text: String },
    Step { center: [f32; 2], number: u32, radius: f32 },
    Highlighter { points: Vec<[f32; 2]> },
    Freehand { points: Vec<[f32; 2]> },
    Blur { min: [f32; 2], max: [f32; 2] },
    Pixelate { min: [f32; 2], max: [f32; 2] },
    Spotlight { min: [f32; 2], max: [f32; 2] },
    MagicFill { min: [f32; 2], max: [f32; 2] },
    Stamp { center: [f32; 2], size: f32, kind: StampKind },
    CutOut { start: f32, end: f32, axis: CutOutAxis },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    pub id: Uuid,
    pub shape: AnnotationShape,
    pub style: AnnotationStyle,
}

impl Annotation {
    pub fn new(shape: AnnotationShape, style: AnnotationStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            shape,
            style,
        }
    }

    /// Axis-aligned bounding box `[min_x, min_y, max_x, max_y]` in image pixel coordinates.
    pub fn bounding_box(&self) -> [f32; 4] {
        match &self.shape {
            AnnotationShape::Arrow { start, end } | AnnotationShape::Line { start, end } => [
                start[0].min(end[0]),
                start[1].min(end[1]),
                start[0].max(end[0]),
                start[1].max(end[1]),
            ],
            AnnotationShape::Rectangle { min, max }
            | AnnotationShape::Ellipse { min, max }
            | AnnotationShape::Blur { min, max }
            | AnnotationShape::Pixelate { min, max }
            | AnnotationShape::Spotlight { min, max }
            | AnnotationShape::MagicFill { min, max } => [
                min[0].min(max[0]),
                min[1].min(max[1]),
                min[0].max(max[0]),
                min[1].max(max[1]),
            ],
            AnnotationShape::Callout { min, max, .. } => [
                min[0].min(max[0]),
                min[1].min(max[1]),
                min[0].max(max[0]),
                min[1].max(max[1]),
            ],
            AnnotationShape::Text { pos, text } => {
                let w = (text.chars().count().max(4) as f32) * (self.style.font_size * 0.6) + 16.0;
                let h = (text.lines().count().max(1) as f32) * (self.style.font_size * 1.35) + 12.0;
                [pos[0], pos[1], pos[0] + w, pos[1] + h]
            }
            AnnotationShape::Step { center, radius, .. } => [
                center[0] - radius,
                center[1] - radius,
                center[0] + radius,
                center[1] + radius,
            ],
            AnnotationShape::Stamp { center, size, .. } => {
                let half = size * 0.5;
                [
                    center[0] - half,
                    center[1] - half,
                    center[0] + half,
                    center[1] + half,
                ]
            }
            AnnotationShape::Highlighter { points } | AnnotationShape::Freehand { points } => {
                if points.is_empty() {
                    return [0.0, 0.0, 0.0, 0.0];
                }
                let mut min_x = f32::MAX;
                let mut min_y = f32::MAX;
                let mut max_x = f32::MIN;
                let mut max_y = f32::MIN;
                for p in points {
                    min_x = min_x.min(p[0]);
                    min_y = min_y.min(p[1]);
                    max_x = max_x.max(p[0]);
                    max_y = max_y.max(p[1]);
                }
                [min_x, min_y, max_x, max_y]
            }
            AnnotationShape::CutOut { start, end, axis } => match axis {
                CutOutAxis::Horizontal => [0.0, start.min(*end), 10000.0, start.max(*end)],
                CutOutAxis::Vertical => [start.min(*end), 0.0, start.max(*end), 10000.0],
            },
        }
    }

    pub fn hit_test(&self, pt: [f32; 2], tolerance: f32) -> bool {
        let [x0, y0, x1, y1] = self.bounding_box();
        pt[0] >= x0 - tolerance
            && pt[0] <= x1 + tolerance
            && pt[1] >= y0 - tolerance
            && pt[1] <= y1 + tolerance
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        match &mut self.shape {
            AnnotationShape::Arrow { start, end } | AnnotationShape::Line { start, end } => {
                start[0] += dx;
                start[1] += dy;
                end[0] += dx;
                end[1] += dy;
            }
            AnnotationShape::Rectangle { min, max }
            | AnnotationShape::Ellipse { min, max }
            | AnnotationShape::Blur { min, max }
            | AnnotationShape::Pixelate { min, max }
            | AnnotationShape::Spotlight { min, max }
            | AnnotationShape::MagicFill { min, max } => {
                min[0] += dx;
                min[1] += dy;
                max[0] += dx;
                max[1] += dy;
            }
            AnnotationShape::Callout { min, max, tail, .. } => {
                min[0] += dx;
                min[1] += dy;
                max[0] += dx;
                max[1] += dy;
                tail[0] += dx;
                tail[1] += dy;
            }
            AnnotationShape::Text { pos, .. } => {
                pos[0] += dx;
                pos[1] += dy;
            }
            AnnotationShape::Step { center, .. } | AnnotationShape::Stamp { center, .. } => {
                center[0] += dx;
                center[1] += dy;
            }
            AnnotationShape::Highlighter { points } | AnnotationShape::Freehand { points } => {
                for p in points {
                    p[0] += dx;
                    p[1] += dy;
                }
            }
            AnnotationShape::CutOut { start, end, axis } => match axis {
                CutOutAxis::Horizontal => {
                    *start += dy;
                    *end += dy;
                }
                CutOutAxis::Vertical => {
                    *start += dx;
                    *end += dx;
                }
            },
        }
    }

    /// Resize the annotation using corner/endpoint handle `handle_idx` (0..4).
    pub fn move_handle(&mut self, handle_idx: usize, pos: [f32; 2]) {
        match &mut self.shape {
            AnnotationShape::Arrow { start, end } | AnnotationShape::Line { start, end } => {
                if handle_idx == 0 {
                    *start = pos;
                } else {
                    *end = pos;
                }
            }
            AnnotationShape::Rectangle { min, max }
            | AnnotationShape::Ellipse { min, max }
            | AnnotationShape::Blur { min, max }
            | AnnotationShape::Pixelate { min, max }
            | AnnotationShape::Spotlight { min, max }
            | AnnotationShape::MagicFill { min, max } => {
                apply_rect_handle(min, max, handle_idx, pos);
            }
            AnnotationShape::Callout { min, max, tail, .. } => {
                if handle_idx == 4 {
                    *tail = pos;
                } else {
                    apply_rect_handle(min, max, handle_idx, pos);
                }
            }
            AnnotationShape::Step { center, radius, .. } => {
                let dx = pos[0] - center[0];
                let dy = pos[1] - center[1];
                *radius = (dx * dx + dy * dy).sqrt().clamp(10.0, 120.0);
            }
            AnnotationShape::Stamp { center, size, .. } => {
                let dx = (pos[0] - center[0]).abs();
                let dy = (pos[1] - center[1]).abs();
                *size = (dx.max(dy) * 2.0).clamp(16.0, 256.0);
            }
            _ => {}
        }
    }
}

fn apply_rect_handle(min: &mut [f32; 2], max: &mut [f32; 2], handle_idx: usize, pos: [f32; 2]) {
    match handle_idx {
        0 => {
            min[0] = pos[0];
            min[1] = pos[1];
        }
        1 => {
            max[0] = pos[0];
            min[1] = pos[1];
        }
        2 => {
            max[0] = pos[0];
            max[1] = pos[1];
        }
        3 => {
            min[0] = pos[0];
            max[1] = pos[1];
        }
        _ => {}
    }
}
