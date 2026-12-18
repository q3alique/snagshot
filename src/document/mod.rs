pub mod annotation;
pub mod history;

pub use annotation::{
    Annotation, AnnotationShape, AnnotationStyle, CutOutAxis, LineStyle, StampKind, ToolKind,
};
pub use history::{DocumentSnapshot, UndoHistory};

use chrono::{DateTime, Utc};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasEffects {
    /// Non-destructive crop rectangle `[x, y, width, height]` in base image pixels.
    pub crop: Option<[u32; 4]>,
    pub border_width: u32,
    pub border_color: [u8; 4],
    pub drop_shadow: bool,
    pub shadow_size: u32,
    pub grayscale: bool,
    pub invert: bool,
    pub brightness: i32,
    pub contrast: f32,
}

impl Default for CanvasEffects {
    fn default() -> Self {
        Self {
            crop: None,
            border_width: 0,
            border_color: [30, 41, 59, 255],
            drop_shadow: false,
            shadow_size: 16,
            grayscale: false,
            invert: false,
            brightness: 0,
            contrast: 0.0,
        }
    }
}

/// Serializable sidecar containing all non-destructive layers and metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentMetadata {
    pub id: Uuid,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub source_app: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub ocr_text: String,
    pub annotations: Vec<Annotation>,
    pub effects: CanvasEffects,
    pub next_step_number: u32,
}

/// Live in-memory editable SnagShot document.
pub struct Document {
    pub meta: DocumentMetadata,
    pub base_image: RgbaImage,
    pub history: UndoHistory,
    pub dirty: bool,
}

impl Document {
    pub fn from_capture(image: RgbaImage, source_app: String) -> Self {
        let now = Utc::now();
        let title = format!("Capture {}", now.format("%Y-%m-%d %H-%M-%S"));
        Self {
            meta: DocumentMetadata {
                id: Uuid::new_v4(),
                title,
                created_at: now,
                updated_at: now,
                source_app,
                tags: Vec::new(),
                favorite: false,
                ocr_text: String::new(),
                annotations: Vec::new(),
                effects: CanvasEffects::default(),
                next_step_number: 1,
            },
            base_image: image,
            history: UndoHistory::new(100),
            dirty: true,
        }
    }

    pub fn from_parts(base_image: RgbaImage, meta: DocumentMetadata) -> Self {
        Self {
            meta,
            base_image,
            history: UndoHistory::new(100),
            dirty: false,
        }
    }

    pub fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            annotations: self.meta.annotations.clone(),
            effects: self.meta.effects.clone(),
            next_step_number: self.meta.next_step_number,
        }
    }

    pub fn push_undo_checkpoint(&mut self) {
        let snap = self.snapshot();
        self.history.push(snap);
        self.dirty = true;
        self.meta.updated_at = Utc::now();
    }

    pub fn undo(&mut self) -> bool {
        let current = self.snapshot();
        if let Some(prev) = self.history.undo(current) {
            self.meta.annotations = prev.annotations;
            self.meta.effects = prev.effects;
            self.meta.next_step_number = prev.next_step_number;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        let current = self.snapshot();
        if let Some(next) = self.history.redo(current) {
            self.meta.annotations = next.annotations;
            self.meta.effects = next.effects;
            self.meta.next_step_number = next.next_step_number;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Permanently resize the base image and scale all annotation coordinates accordingly.
    pub fn resize_canvas(&mut self, new_w: u32, new_h: u32) {
        let old_w = self.base_image.width().max(1) as f32;
        let old_h = self.base_image.height().max(1) as f32;
        let new_w = new_w.max(1);
        let new_h = new_h.max(1);
        let sx = new_w as f32 / old_w;
        let sy = new_h as f32 / old_h;

        self.push_undo_checkpoint();
        self.base_image = image::imageops::resize(
            &self.base_image,
            new_w,
            new_h,
            image::imageops::FilterType::Lanczos3,
        );
        self.meta.effects.crop = None;

        for ann in &mut self.meta.annotations {
            scale_annotation(ann, sx, sy);
        }
        self.dirty = true;
    }
}

fn scale_annotation(ann: &mut Annotation, sx: f32, sy: f32) {
    match &mut ann.shape {
        AnnotationShape::Arrow { start, end } | AnnotationShape::Line { start, end } => {
            start[0] *= sx;
            start[1] *= sy;
            end[0] *= sx;
            end[1] *= sy;
        }
        AnnotationShape::Rectangle { min, max }
        | AnnotationShape::Ellipse { min, max }
        | AnnotationShape::Blur { min, max }
        | AnnotationShape::Pixelate { min, max }
        | AnnotationShape::Spotlight { min, max }
        | AnnotationShape::MagicFill { min, max } => {
            min[0] *= sx;
            min[1] *= sy;
            max[0] *= sx;
            max[1] *= sy;
        }
        AnnotationShape::Callout { min, max, tail, .. } => {
            min[0] *= sx;
            min[1] *= sy;
            max[0] *= sx;
            max[1] *= sy;
            tail[0] *= sx;
            tail[1] *= sy;
        }
        AnnotationShape::Text { pos, .. } => {
            pos[0] *= sx;
            pos[1] *= sy;
        }
        AnnotationShape::Step { center, radius, .. } => {
            center[0] *= sx;
            center[1] *= sy;
            *radius *= (sx + sy) * 0.5;
        }
        AnnotationShape::Stamp { center, size, .. } => {
            center[0] *= sx;
            center[1] *= sy;
            *size *= (sx + sy) * 0.5;
        }
        AnnotationShape::Highlighter { points } | AnnotationShape::Freehand { points } => {
            for p in points {
                p[0] *= sx;
                p[1] *= sy;
            }
        }
        AnnotationShape::CutOut { start, end, axis } => match axis {
            CutOutAxis::Horizontal => {
                *start *= sy;
                *end *= sy;
            }
            CutOutAxis::Vertical => {
                *start *= sx;
                *end *= sx;
            }
        },
    }
}
