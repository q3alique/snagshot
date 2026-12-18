use anyhow::{anyhow, Result};
use image::{codecs::jpeg::JpegEncoder, ColorType, RgbaImage};
use std::io::{Cursor, Read, Write};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct EncodedFrame {
    pub timestamp_ms: u64,
    pub jpeg_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct OutputFrameRef {
    pub source_index: usize,
    pub out_time_ms: u64,
    pub out_duration_ms: u64,
}

/// Non-destructive recorded video clip supporting trim, middle cut-outs, and playback speed.
#[derive(Debug, Clone)]
pub struct VideoClip {
    pub id: Uuid,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: Vec<EncodedFrame>,
    pub trim_start_ms: u64,
    pub trim_end_ms: u64,
    pub cuts: Vec<CutRange>,
    pub speed: f32,
}

impl VideoClip {
    pub fn new(title: String, width: u32, height: u32, fps: u32, frames: Vec<EncodedFrame>) -> Self {
        let total_ms = frames.last().map(|f| f.timestamp_ms).unwrap_or(0);
        Self {
            id: Uuid::new_v4(),
            title,
            width,
            height,
            fps: fps.max(1),
            frames,
            trim_start_ms: 0,
            trim_end_ms: total_ms,
            cuts: Vec::new(),
            speed: 1.0,
        }
    }

    /// Serialize the non-destructive video clip into a compact binary `.snagvid` stream.
    pub fn write_snagvid<W: Write>(&self, mut w: W) -> Result<()> {
        w.write_all(b"SGVD")?;
        w.write_all(&self.width.to_le_bytes())?;
        w.write_all(&self.height.to_le_bytes())?;
        w.write_all(&self.fps.to_le_bytes())?;
        w.write_all(&self.trim_start_ms.to_le_bytes())?;
        w.write_all(&self.trim_end_ms.to_le_bytes())?;
        w.write_all(&self.speed.to_le_bytes())?;

        let title_bytes = self.title.as_bytes();
        w.write_all(&(title_bytes.len() as u32).to_le_bytes())?;
        w.write_all(title_bytes)?;

        w.write_all(&(self.cuts.len() as u32).to_le_bytes())?;
        for c in &self.cuts {
            w.write_all(&c.start_ms.to_le_bytes())?;
            w.write_all(&c.end_ms.to_le_bytes())?;
        }

        w.write_all(&(self.frames.len() as u32).to_le_bytes())?;
        for f in &self.frames {
            w.write_all(&f.timestamp_ms.to_le_bytes())?;
            w.write_all(&(f.jpeg_bytes.len() as u32).to_le_bytes())?;
            w.write_all(&f.jpeg_bytes)?;
        }
        Ok(())
    }

    /// Deserialize a `.snagvid` binary stream back into an editable `VideoClip`.
    pub fn read_snagvid<R: Read>(id: Uuid, mut r: R) -> Result<Self> {
        let mut magic = [0u8; 4];
        r.read_exact(&mut magic)?;
        if &magic != b"SGVD" {
            return Err(anyhow!("Invalid .snagvid header"));
        }
        let width = read_u32(&mut r)?;
        let height = read_u32(&mut r)?;
        let fps = read_u32(&mut r)?;
        let trim_start_ms = read_u64(&mut r)?;
        let trim_end_ms = read_u64(&mut r)?;
        let speed = read_f32(&mut r)?;

        let title_len = read_u32(&mut r)? as usize;
        let mut title_buf = vec![0u8; title_len];
        r.read_exact(&mut title_buf)?;
        let title = String::from_utf8_lossy(&title_buf).into_owned();

        let cut_count = read_u32(&mut r)? as usize;
        let mut cuts = Vec::with_capacity(cut_count);
        for _ in 0..cut_count {
            cuts.push(CutRange {
                start_ms: read_u64(&mut r)?,
                end_ms: read_u64(&mut r)?,
            });
        }

        let frame_count = read_u32(&mut r)? as usize;
        let mut frames = Vec::with_capacity(frame_count);
        for _ in 0..frame_count {
            let timestamp_ms = read_u64(&mut r)?;
            let jpeg_len = read_u32(&mut r)? as usize;
            let mut jpeg_bytes = vec![0u8; jpeg_len];
            r.read_exact(&mut jpeg_bytes)?;
            frames.push(EncodedFrame {
                timestamp_ms,
                jpeg_bytes,
            });
        }

        Ok(Self {
            id,
            title,
            width,
            height,
            fps: fps.max(1),
            frames,
            trim_start_ms,
            trim_end_ms,
            cuts,
            speed,
        })
    }

    pub fn raw_duration_ms(&self) -> u64 {
        self.frames.last().map(|f| f.timestamp_ms).unwrap_or(0)
    }

    pub fn is_cut(&self, ts_ms: u64) -> bool {
        self.cuts
            .iter()
            .any(|c| ts_ms >= c.start_ms && ts_ms <= c.end_ms)
    }

    pub fn add_cut(&mut self, a: u64, b: u64) {
        let start_ms = a.min(b);
        let end_ms = a.max(b);
        if end_ms.saturating_sub(start_ms) < 50 {
            return;
        }
        self.cuts.push(CutRange { start_ms, end_ms });
        self.cuts.sort_by_key(|c| c.start_ms);
        // Merge overlapping cut ranges
        let mut merged: Vec<CutRange> = Vec::new();
        for c in self.cuts.drain(..) {
            if let Some(last) = merged.last_mut() {
                if c.start_ms <= last.end_ms {
                    last.end_ms = last.end_ms.max(c.end_ms);
                    continue;
                }
            }
            merged.push(c);
        }
        self.cuts = merged;
    }

    pub fn reset_edits(&mut self) {
        self.trim_start_ms = 0;
        self.trim_end_ms = self.raw_duration_ms();
        self.cuts.clear();
        self.speed = 1.0;
    }

    /// Compute the effective output timeline after applying trim, cuts, and speed multiplier.
    pub fn effective_timeline(&self) -> Vec<OutputFrameRef> {
        let speed = self.speed.clamp(0.25, 8.0) as f64;
        let default_dur = (1000.0 / self.fps.max(1) as f64).round() as u64;
        let mut out = Vec::new();
        let mut out_cursor_ms: f64 = 0.0;

        for (idx, frame) in self.frames.iter().enumerate() {
            let ts = frame.timestamp_ms;
            if ts < self.trim_start_ms || ts > self.trim_end_ms || self.is_cut(ts) {
                continue;
            }
            let raw_dur = self
                .frames
                .get(idx + 1)
                .map(|next| next.timestamp_ms.saturating_sub(ts))
                .unwrap_or(default_dur)
                .clamp(10, 250);
            let scaled_dur = ((raw_dur as f64) / speed).max(8.0);
            out.push(OutputFrameRef {
                source_index: idx,
                out_time_ms: out_cursor_ms.round() as u64,
                out_duration_ms: scaled_dur.round() as u64,
            });
            out_cursor_ms += scaled_dur;
        }
        out
    }

    pub fn edited_duration_ms(&self) -> u64 {
        let tl = self.effective_timeline();
        tl.last()
            .map(|f| f.out_time_ms + f.out_duration_ms)
            .unwrap_or(0)
    }

    /// Find the frame index closest to a raw timestamp `ts_ms`.
    pub fn frame_index_at_raw_ms(&self, ts_ms: u64) -> Option<usize> {
        if self.frames.is_empty() {
            return None;
        }
        match self.frames.binary_search_by_key(&ts_ms, |f| f.timestamp_ms) {
            Ok(i) => Some(i),
            Err(i) => Some(i.min(self.frames.len() - 1)),
        }
    }

    pub fn decode_frame(&self, index: usize) -> Result<RgbaImage> {
        let frame = self
            .frames
            .get(index)
            .ok_or_else(|| anyhow!("Frame index {index} out of bounds"))?;
        let img = image::load_from_memory_with_format(&frame.jpeg_bytes, image::ImageFormat::Jpeg)?;
        Ok(img.to_rgba8())
    }
}

/// Fast JPEG encode an `RgbaImage` into memory for compact frame storage.
pub fn encode_frame_jpeg(img: &RgbaImage, quality: u8) -> Result<Vec<u8>> {
    // Convert RGBA -> RGB for JPEG
    let w = img.width();
    let h = img.height();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in img.pixels() {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut out), quality);
    enc.encode(&rgb, w, h, ColorType::Rgb8.into())?;
    Ok(out)
}

fn read_u32<R: Read>(r: &mut R) -> Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64<R: Read>(r: &mut R) -> Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn read_f32<R: Read>(r: &mut R) -> Result<f32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(f32::from_le_bytes(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_trim_cut_and_speed_timeline() {
        let frames: Vec<EncodedFrame> = (0..20)
            .map(|i| EncodedFrame {
                timestamp_ms: i * 100,
                jpeg_bytes: Vec::new(),
            })
            .collect();
        let mut clip = VideoClip::new("Test".into(), 640, 360, 10, frames);
        clip.trim_start_ms = 200;
        clip.trim_end_ms = 1700;
        clip.add_cut(600, 900); // removes 600, 700, 800, 900 (4 frames)
        clip.speed = 2.0;

        let tl = clip.effective_timeline();
        // Kept frames in [200..=1700] is 16 frames minus 4 cut = 12 frames
        assert_eq!(tl.len(), 12);
        // Each 100ms frame at 2.0x speed is 50ms -> 12 * 50 = 600ms
        assert_eq!(clip.edited_duration_ms(), 600);
    }
}
