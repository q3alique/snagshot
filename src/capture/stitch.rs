use image::{imageops, RgbaImage};

/// Vertical scrolling / panoramic screenshot stitcher.
///
/// Accumulates frames captured while scrolling downward and stitches them
/// seamlessly by locating the best vertical overlap between consecutive frames
/// using downsampled row-strip SAD (Sum of Absolute Differences) matching.
pub struct ScrollingStitcher {
    frames: Vec<RgbaImage>,
}

impl ScrollingStitcher {
    pub fn new() -> Self {
        Self { frames: Vec::new() }
    }

    pub fn push_frame(&mut self, frame: RgbaImage) {
        self.frames.push(frame);
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Stitch all collected frames vertically into a single tall image.
    pub fn finish(&self) -> Option<RgbaImage> {
        let first = self.frames.first()?;
        let mut stitched = first.clone();

        for next in self.frames.iter().skip(1) {
            stitched = stitch_pair_vertical(&stitched, next);
        }

        Some(stitched)
    }
}

impl Default for ScrollingStitcher {
    fn default() -> Self {
        Self::new()
    }
}

/// Stitch `bottom` below `top` by detecting the overlapping region between
/// the bottom portion of `top` and the top portion of `bottom`.
pub fn stitch_pair_vertical(top: &RgbaImage, bottom: &RgbaImage) -> RgbaImage {
    let width = top.width().min(bottom.width());
    if width == 0 || top.height() == 0 || bottom.height() == 0 {
        return top.clone();
    }

    // Ignore 10% margins on left/right (scrollbars, window shadows) when matching
    let x_start = (width / 10).min(width.saturating_sub(1));
    let x_end = (width - x_start).max(x_start + 1);
    let step_x = ((x_end - x_start) / 64).max(1);

    let min_overlap = 24u32.min(top.height() / 4).min(bottom.height() / 4).max(4);
    let max_overlap = (bottom.height() * 3 / 4).min(top.height());

    let mut best_overlap = 0u32;
    let mut best_score = u64::MAX;

    // Coarse search (step 4 rows), then fine search around best
    let mut coarse_best = min_overlap;
    let mut overlap = min_overlap;
    while overlap <= max_overlap {
        let score = overlap_sad(top, bottom, overlap, x_start, x_end, step_x);
        if score < best_score {
            best_score = score;
            coarse_best = overlap;
        }
        overlap += 4;
    }

    best_score = u64::MAX;
    let fine_min = coarse_best.saturating_sub(6).max(min_overlap);
    let fine_max = (coarse_best + 6).min(max_overlap);
    for ov in fine_min..=fine_max {
        let score = overlap_sad(top, bottom, ov, x_start, x_end, step_x);
        if score < best_score {
            best_score = score;
            best_overlap = ov;
        }
    }

    // If match quality is very poor (average per-channel diff > 28), append directly
    if best_score > 28 {
        best_overlap = 0;
    }

    let append_h = bottom.height().saturating_sub(best_overlap);
    if append_h == 0 {
        return top.clone();
    }

    let new_h = top.height() + append_h;
    let mut out = RgbaImage::new(width, new_h);
    imageops::overlay(&mut out, top, 0, 0);

    let cropped_bottom = imageops::crop_imm(bottom, 0, best_overlap, width, append_h).to_image();
    imageops::overlay(&mut out, &cropped_bottom, 0, top.height() as i64);
    out
}

fn overlap_sad(
    top: &RgbaImage,
    bottom: &RgbaImage,
    overlap: u32,
    x_start: u32,
    x_end: u32,
    step_x: u32,
) -> u64 {
    let top_y0 = top.height() - overlap;
    let step_y = (overlap / 24).max(1);
    let mut total_diff = 0u64;
    let mut samples = 0u64;

    let mut dy = 0;
    while dy < overlap {
        let ty = top_y0 + dy;
        let by = dy;
        let mut x = x_start;
        while x < x_end {
            let p1 = top.get_pixel(x, ty);
            let p2 = bottom.get_pixel(x, by);
            total_diff += (p1[0] as i32 - p2[0] as i32).unsigned_abs() as u64;
            total_diff += (p1[1] as i32 - p2[1] as i32).unsigned_abs() as u64;
            total_diff += (p1[2] as i32 - p2[2] as i32).unsigned_abs() as u64;
            samples += 3;
            x += step_x;
        }
        dy += step_y;
    }

    if samples == 0 {
        u64::MAX
    } else {
        total_diff / samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn vertical_stitch_detects_overlap() {
        // Create a 100x160 synthetic striped image and split into two overlapping 100x100 frames (40px overlap)
        let mut full = RgbaImage::new(100, 160);
        for y in 0..160 {
            let v = ((y * 7) % 255) as u8;
            for x in 0..100 {
                full.put_pixel(x, y, Rgba([v, (v.wrapping_add(50)), (x as u8), 255]));
            }
        }
        let top = imageops::crop_imm(&full, 0, 0, 100, 100).to_image();
        let bottom = imageops::crop_imm(&full, 0, 60, 100, 100).to_image();

        let stitched = stitch_pair_vertical(&top, &bottom);
        assert_eq!(stitched.width(), 100);
        assert_eq!(stitched.height(), 160);
    }
}
