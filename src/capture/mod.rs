pub mod hdr_dxgi;
pub mod stitch;

use anyhow::{anyhow, Context, Result};
use image::{imageops, RgbaImage};
use xcap::Monitor;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct CaptureResult {
    pub image: RgbaImage,
    pub source_app: String,
    pub origin_x: i32,
    pub origin_y: i32,
}

/// Capture the primary monitor as an RGBA image.
/// On Windows, uses DXGI Desktop Duplication with 16-bit HDR tone mapping first,
/// falling back seamlessly to `xcap` if unavailable.
pub fn capture_primary_monitor(source_app: String) -> Result<CaptureResult> {
    #[cfg(windows)]
    if let Ok((image, origin_x, origin_y)) = hdr_dxgi::capture_primary_hdr() {
        return Ok(CaptureResult {
            image,
            source_app,
            origin_x,
            origin_y,
        });
    }

    let monitors = Monitor::all().context("Failed to enumerate monitors")?;
    let primary = monitors
        .into_iter()
        .find(|m| m.is_primary().unwrap_or(false))
        .or_else(|| Monitor::all().ok().and_then(|v| v.into_iter().next()))
        .ok_or_else(|| anyhow!("No monitor found"))?;

    let ox = primary.x().unwrap_or(0);
    let oy = primary.y().unwrap_or(0);
    let image = primary
        .capture_image()
        .context("Failed to capture primary monitor")?;

    Ok(CaptureResult {
        image,
        source_app,
        origin_x: ox,
        origin_y: oy,
    })
}

/// Capture all monitors composited into a single virtual desktop image.
pub fn capture_all_monitors(source_app: String) -> Result<CaptureResult> {
    let monitors = Monitor::all().context("Failed to enumerate monitors")?;
    if monitors.is_empty() {
        return Err(anyhow!("No monitors available"));
    }

    if monitors.len() == 1 {
        let m = &monitors[0];
        let image = m.capture_image().context("Failed to capture monitor")?;
        return Ok(CaptureResult {
            image,
            source_app,
            origin_x: m.x().unwrap_or(0),
            origin_y: m.y().unwrap_or(0),
        });
    }

    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    let mut captured: Vec<(i32, i32, RgbaImage)> = Vec::with_capacity(monitors.len());
    for m in monitors {
        let mx = m.x().unwrap_or(0);
        let my = m.y().unwrap_or(0);
        if let Ok(img) = m.capture_image() {
            min_x = min_x.min(mx);
            min_y = min_y.min(my);
            max_x = max_x.max(mx + img.width() as i32);
            max_y = max_y.max(my + img.height() as i32);
            captured.push((mx, my, img));
        }
    }

    if captured.is_empty() {
        return Err(anyhow!("Failed to capture any monitor"));
    }

    let total_w = (max_x - min_x).max(1) as u32;
    let total_h = (max_y - min_y).max(1) as u32;
    let mut canvas = RgbaImage::new(total_w, total_h);

    for (mx, my, img) in captured {
        let dst_x = (mx - min_x) as i64;
        let dst_y = (my - min_y) as i64;
        imageops::overlay(&mut canvas, &img, dst_x, dst_y);
    }

    Ok(CaptureResult {
        image: canvas,
        source_app,
        origin_x: min_x,
        origin_y: min_y,
    })
}

/// Crop a rectangular region from a full-screen capture.
pub fn crop_region(img: &RgbaImage, x: u32, y: u32, w: u32, h: u32) -> RgbaImage {
    let x = x.min(img.width().saturating_sub(1));
    let y = y.min(img.height().saturating_sub(1));
    let w = w.min(img.width() - x).max(1);
    let h = h.min(img.height() - y).max(1);
    imageops::crop_imm(img, x, y, w, h).to_image()
}
