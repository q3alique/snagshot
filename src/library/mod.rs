use crate::document::{Document, DocumentMetadata};
use crate::render::compose_document;
use crate::video::VideoClip;
use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Utc};
use directories::ProjectDirs;
use image::{imageops, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombineLayout {
    Horizontal,
    Vertical,
    Grid2x2,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub id: Uuid,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub source_app: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub ocr_text: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub is_video: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LibraryIndex {
    entries: Vec<LibraryEntry>,
}

pub struct LibraryManager {
    root_dir: PathBuf,
    entries: Vec<LibraryEntry>,
}

impl LibraryManager {
    pub fn open() -> Result<Self> {
        let root_dir = if let Some(proj) = ProjectDirs::from("com", "SnagShot", "SnagShot") {
            proj.data_local_dir().join("library")
        } else {
            PathBuf::from("snagshot_library")
        };
        fs::create_dir_all(&root_dir)
            .with_context(|| format!("Failed to create library dir {:?}", root_dir))?;

        let mut mgr = Self {
            root_dir,
            entries: Vec::new(),
        };
        mgr.load_index();
        Ok(mgr)
    }

    #[allow(dead_code)]
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn entries(&self) -> &[LibraryEntry] {
        &self.entries
    }

    pub fn all_tags(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        for e in &self.entries {
            for t in &e.tags {
                set.insert(t.clone());
            }
        }
        set.into_iter().collect()
    }

    pub fn filter_entries(
        &self,
        query: &str,
        only_favorites: bool,
        tag_filter: Option<&str>,
    ) -> Vec<&LibraryEntry> {
        let q = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| {
                if only_favorites && !e.favorite {
                    return false;
                }
                if let Some(tag) = tag_filter {
                    if !tag.is_empty() && !e.tags.iter().any(|t| t == tag) {
                        return false;
                    }
                }
                if q.is_empty() {
                    return true;
                }
                e.title.to_lowercase().contains(&q)
                    || e.source_app.to_lowercase().contains(&q)
                    || e.ocr_text.to_lowercase().contains(&q)
                    || e.tags.iter().any(|t| t.to_lowercase().contains(&q))
            })
            .collect()
    }

    /// Save (or update) a non-destructive document in the Library and refresh its thumbnail.
    pub fn save_document(&mut self, doc: &mut Document) -> Result<()> {
        let id = doc.meta.id;
        let base_path = self.base_image_path(id);
        let meta_path = self.meta_path(id);
        let thumb_path = self.thumb_path(id);

        // Save base image (write once or when missing/resized)
        doc.base_image
            .save(&base_path)
            .with_context(|| format!("Failed to save base image {:?}", base_path))?;

        // Save non-destructive metadata + annotation layers
        doc.meta.updated_at = Utc::now();
        let meta_json = serde_json::to_string_pretty(&doc.meta)?;
        fs::write(&meta_path, meta_json)?;

        // Render composited thumbnail
        let composed = compose_document(doc);
        let thumb = make_thumbnail(&composed, 320);
        let _ = thumb.save(&thumb_path);

        let entry = LibraryEntry {
            id,
            title: doc.meta.title.clone(),
            created_at: doc.meta.created_at,
            updated_at: doc.meta.updated_at,
            source_app: doc.meta.source_app.clone(),
            tags: doc.meta.tags.clone(),
            favorite: doc.meta.favorite,
            ocr_text: doc.meta.ocr_text.clone(),
            width: composed.width(),
            height: composed.height(),
            is_video: false,
        };

        if let Some(existing) = self.entries.iter_mut().find(|e| e.id == id) {
            *existing = entry;
        } else {
            self.entries.insert(0, entry);
        }
        self.entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        doc.dirty = false;
        self.persist_index()?;
        Ok(())
    }

    /// Load a non-destructive document from the Library for full re-editing.
    pub fn load_document(&self, id: Uuid) -> Result<Document> {
        let base_path = self.base_image_path(id);
        let meta_path = self.meta_path(id);

        let img = image::open(&base_path)
            .with_context(|| format!("Failed to open {:?}", base_path))?
            .to_rgba8();
        let meta_str = fs::read_to_string(&meta_path)
            .with_context(|| format!("Failed to read {:?}", meta_path))?;
        let meta: DocumentMetadata = serde_json::from_str(&meta_str)?;
        Ok(Document::from_parts(img, meta))
    }

    pub fn load_thumbnail(&self, id: Uuid) -> Option<RgbaImage> {
        let path = self.thumb_path(id);
        image::open(path).ok().map(|i| i.to_rgba8())
    }

    pub fn toggle_favorite(&mut self, id: Uuid) -> Result<()> {
        let new_fav = if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.favorite = !entry.favorite;
            Some(entry.favorite)
        } else {
            None
        };

        if let Some(fav) = new_fav {
            if let Ok(mut doc) = self.load_document(id) {
                doc.meta.favorite = fav;
                let meta_json = serde_json::to_string_pretty(&doc.meta)?;
                fs::write(self.meta_path(id), meta_json)?;
            }
            self.persist_index()?;
        }
        Ok(())
    }

    /// Save (or update) a non-destructive video clip in the Library.
    pub fn save_video(&mut self, clip: &VideoClip) -> Result<()> {
        let id = clip.id;
        let vid_path = self.video_path(id);
        let thumb_path = self.thumb_path(id);

        let f = File::create(&vid_path)?;
        clip.write_snagvid(BufWriter::new(f))?;

        if let Ok(first) = clip.decode_frame(0) {
            let thumb = make_thumbnail(&first, 320);
            let _ = thumb.save(&thumb_path);
        }

        let now = Utc::now();
        let entry = LibraryEntry {
            id,
            title: clip.title.clone(),
            created_at: self
                .entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.created_at)
                .unwrap_or(now),
            updated_at: now,
            source_app: format!("Video • {}f @ {}fps", clip.frames.len(), clip.fps),
            tags: self
                .entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.tags.clone())
                .unwrap_or_else(|| vec!["video".to_string()]),
            favorite: self
                .entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.favorite)
                .unwrap_or(false),
            ocr_text: String::new(),
            width: clip.width,
            height: clip.height,
            is_video: true,
        };

        if let Some(existing) = self.entries.iter_mut().find(|e| e.id == id) {
            *existing = entry;
        } else {
            self.entries.insert(0, entry);
        }
        self.entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        self.persist_index()?;
        Ok(())
    }

    /// Load a saved non-destructive video clip from the Library.
    pub fn load_video(&self, id: Uuid) -> Result<VideoClip> {
        let f = File::open(self.video_path(id))?;
        VideoClip::read_snagvid(id, BufReader::new(f))
    }

    /// Combine multiple selected image captures into a single template layout.
    pub fn combine_images(
        &self,
        ids: &[Uuid],
        layout: CombineLayout,
        padding: u32,
    ) -> Result<RgbaImage> {
        let mut images = Vec::new();
        for id in ids {
            if let Ok(doc) = self.load_document(*id) {
                images.push(compose_document(&doc));
            }
        }
        if images.len() < 2 {
            return Err(anyhow!("Select at least 2 images to combine"));
        }

        let bg = Rgba([248, 250, 252, 255]);
        let pad = padding.max(4);

        match layout {
            CombineLayout::Horizontal => {
                let total_w: u32 =
                    images.iter().map(|i| i.width()).sum::<u32>() + pad * (images.len() as u32 + 1);
                let max_h: u32 = images.iter().map(|i| i.height()).max().unwrap_or(1) + pad * 2;
                let mut out = RgbaImage::from_pixel(total_w, max_h, bg);
                let mut x = pad as i64;
                for img in &images {
                    let y = ((max_h - img.height()) / 2) as i64;
                    imageops::overlay(&mut out, img, x, y);
                    x += (img.width() + pad) as i64;
                }
                Ok(out)
            }
            CombineLayout::Vertical => {
                let max_w: u32 = images.iter().map(|i| i.width()).max().unwrap_or(1) + pad * 2;
                let total_h: u32 =
                    images.iter().map(|i| i.height()).sum::<u32>() + pad * (images.len() as u32 + 1);
                let mut out = RgbaImage::from_pixel(max_w, total_h, bg);
                let mut y = pad as i64;
                for img in &images {
                    let x = ((max_w - img.width()) / 2) as i64;
                    imageops::overlay(&mut out, img, x, y);
                    y += (img.height() + pad) as i64;
                }
                Ok(out)
            }
            CombineLayout::Grid2x2 => {
                let cell_w = images.iter().map(|i| i.width()).max().unwrap_or(1);
                let cell_h = images.iter().map(|i| i.height()).max().unwrap_or(1);
                let cols = 2u32;
                let rows = ((images.len() as u32) + 1) / 2;
                let out_w = cols * cell_w + pad * (cols + 1);
                let out_h = rows * cell_h + pad * (rows + 1);
                let mut out = RgbaImage::from_pixel(out_w, out_h, bg);
                for (idx, img) in images.iter().enumerate() {
                    let c = (idx as u32) % 2;
                    let r = (idx as u32) / 2;
                    let x = (pad + c * (cell_w + pad) + (cell_w - img.width()) / 2) as i64;
                    let y = (pad + r * (cell_h + pad) + (cell_h - img.height()) / 2) as i64;
                    imageops::overlay(&mut out, img, x, y);
                }
                Ok(out)
            }
        }
    }

    pub fn delete_entry(&mut self, id: Uuid) -> Result<()> {
        self.entries.retain(|e| e.id != id);
        let _ = fs::remove_file(self.base_image_path(id));
        let _ = fs::remove_file(self.meta_path(id));
        let _ = fs::remove_file(self.video_path(id));
        let _ = fs::remove_file(self.thumb_path(id));
        self.persist_index()?;
        Ok(())
    }

    /// Export all entries matching the given IDs as flattened PNGs into `target_dir`.
    pub fn batch_export_png(&self, ids: &[Uuid], target_dir: &Path) -> Result<usize> {
        fs::create_dir_all(target_dir)?;
        let mut count = 0;
        for id in ids {
            if let Ok(doc) = self.load_document(*id) {
                let composed = compose_document(&doc);
                let safe_name: String = doc
                    .meta
                    .title
                    .chars()
                    .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' })
                    .collect();
                let out_path = target_dir.join(format!("{}.png", safe_name.trim()));
                composed.save(&out_path)?;
                count += 1;
            }
        }
        Ok(count)
    }

    fn base_image_path(&self, id: Uuid) -> PathBuf {
        self.root_dir.join(format!("{id}.base.png"))
    }

    fn meta_path(&self, id: Uuid) -> PathBuf {
        self.root_dir.join(format!("{id}.meta.json"))
    }

    fn thumb_path(&self, id: Uuid) -> PathBuf {
        self.root_dir.join(format!("{id}.thumb.png"))
    }

    fn video_path(&self, id: Uuid) -> PathBuf {
        self.root_dir.join(format!("{id}.snagvid"))
    }

    fn index_path(&self) -> PathBuf {
        self.root_dir.join("index.json")
    }

    fn load_index(&mut self) {
        let path = self.index_path();
        if let Ok(text) = fs::read_to_string(path) {
            if let Ok(idx) = serde_json::from_str::<LibraryIndex>(&text) {
                self.entries = idx.entries;
                self.entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
            }
        }
    }

    fn persist_index(&self) -> Result<()> {
        let idx = LibraryIndex {
            entries: self.entries.clone(),
        };
        let json = serde_json::to_string_pretty(&idx)?;
        fs::write(self.index_path(), json)?;
        Ok(())
    }
}

fn make_thumbnail(img: &RgbaImage, max_width: u32) -> RgbaImage {
    if img.width() <= max_width {
        return img.clone();
    }
    let ratio = max_width as f32 / img.width() as f32;
    let new_h = ((img.height() as f32) * ratio).round().max(1.0) as u32;
    imageops::resize(img, max_width, new_h, imageops::FilterType::Triangle)
}
