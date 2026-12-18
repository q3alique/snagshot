use crate::document::{CanvasEffects, CutOutAxis};
use image::{imageops, Rgba, RgbaImage};

/// Apply non-destructive color filters (brightness, contrast, grayscale, invert).
pub fn apply_color_filters(img: &mut RgbaImage, fx: &CanvasEffects) {
    if fx.brightness != 0 {
        *img = imageops::brighten(img, fx.brightness);
    }
    if fx.contrast.abs() > 0.01 {
        *img = imageops::contrast(img, fx.contrast);
    }
    if fx.grayscale {
        let gray = imageops::grayscale(img);
        for (x, y, px) in img.enumerate_pixels_mut() {
            let l = gray.get_pixel(x, y)[0];
            px[0] = l;
            px[1] = l;
            px[2] = l;
        }
    }
    if fx.invert {
        for px in img.pixels_mut() {
            px[0] = 255 - px[0];
            px[1] = 255 - px[1];
            px[2] = 255 - px[2];
        }
    }
}

/// Apply Gaussian blur to a rectangular region in-place.
pub fn apply_blur_region(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, sigma: f32) {
    let w = img.width();
    let h = img.height();
    let rx0 = x0.min(x1).min(w.saturating_sub(1));
    let ry0 = y0.min(y1).min(h.saturating_sub(1));
    let rx1 = x0.max(x1).min(w);
    let ry1 = y0.max(y1).min(h);
    let rw = rx1.saturating_sub(rx0);
    let rh = ry1.saturating_sub(ry0);
    if rw < 2 || rh < 2 {
        return;
    }

    let sub = imageops::crop_imm(img, rx0, ry0, rw, rh).to_image();
    let blurred = imageops::blur(&sub, sigma.max(1.0));
    imageops::replace(img, &blurred, rx0 as i64, ry0 as i64);
}

/// Apply mosaic pixelation to a rectangular region in-place.
pub fn apply_pixelate_region(
    img: &mut RgbaImage,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    block_size: u32,
) {
    let w = img.width();
    let h = img.height();
    let rx0 = x0.min(x1).min(w.saturating_sub(1));
    let ry0 = y0.min(y1).min(h.saturating_sub(1));
    let rx1 = x0.max(x1).min(w);
    let ry1 = y0.max(y1).min(h);
    let bs = block_size.max(2);

    let mut by = ry0;
    while by < ry1 {
        let mut bx = rx0;
        while bx < rx1 {
            let ex = (bx + bs).min(rx1);
            let ey = (by + bs).min(ry1);
            let mut r = 0u64;
            let mut g = 0u64;
            let mut b = 0u64;
            let mut a = 0u64;
            let mut count = 0u64;

            for y in by..ey {
                for x in bx..ex {
                    let p = img.get_pixel(x, y);
                    r += p[0] as u64;
                    g += p[1] as u64;
                    b += p[2] as u64;
                    a += p[3] as u64;
                    count += 1;
                }
            }

            if count > 0 {
                let avg = Rgba([
                    (r / count) as u8,
                    (g / count) as u8,
                    (b / count) as u8,
                    (a / count) as u8,
                ]);
                for y in by..ey {
                    for x in bx..ex {
                        img.put_pixel(x, y, avg);
                    }
                }
            }
            bx += bs;
        }
        by += bs;
    }
}

/// Dim everything outside the spotlight regions (Snagit Spotlight effect).
pub fn apply_spotlights(img: &mut RgbaImage, rects: &[[u32; 4]]) {
    if rects.is_empty() {
        return;
    }
    for (x, y, px) in img.enumerate_pixels_mut() {
        let inside = rects
            .iter()
            .any(|[x0, y0, x1, y1]| x >= *x0 && x <= *x1 && y >= *y0 && y <= *y1);
        if !inside {
            px[0] = ((px[0] as u32) * 35 / 100) as u8;
            px[1] = ((px[1] as u32) * 35 / 100) as u8;
            px[2] = ((px[2] as u32) * 35 / 100) as u8;
        }
    }
}

/// Snagit-style Cut Out: remove a horizontal or vertical band and stitch the
/// two halves together with a subtle jagged tear seam.
pub fn apply_cutout(img: &RgbaImage, start: f32, end: f32, axis: CutOutAxis) -> RgbaImage {
    let w = img.width();
    let h = img.height();
    let s = start.min(end).max(0.0) as u32;
    let e = start.max(end).max(0.0) as u32;

    match axis {
        CutOutAxis::Horizontal => {
            let s = s.min(h.saturating_sub(2));
            let e = e.min(h);
            let removed = e.saturating_sub(s);
            if removed < 4 || removed >= h.saturating_sub(4) {
                return img.clone();
            }
            let new_h = h - removed;
            let mut out = RgbaImage::new(w, new_h);
            let top = imageops::crop_imm(img, 0, 0, w, s).to_image();
            let bottom = imageops::crop_imm(img, 0, e, w, h - e).to_image();
            imageops::overlay(&mut out, &top, 0, 0);
            imageops::overlay(&mut out, &bottom, 0, s as i64);

            // Subtle sawtooth tear seam line
            for x in 0..w {
                let jag = ((x / 6) % 2) as i32 * 2 - 1;
                let seam_y = (s as i32 + jag).clamp(0, new_h as i32 - 1) as u32;
                out.put_pixel(x, seam_y, Rgba([226, 232, 240, 255]));
            }
            out
        }
        CutOutAxis::Vertical => {
            let s = s.min(w.saturating_sub(2));
            let e = e.min(w);
            let removed = e.saturating_sub(s);
            if removed < 4 || removed >= w.saturating_sub(4) {
                return img.clone();
            }
            let new_w = w - removed;
            let mut out = RgbaImage::new(new_w, h);
            let left = imageops::crop_imm(img, 0, 0, s, h).to_image();
            let right = imageops::crop_imm(img, e, 0, w - e, h).to_image();
            imageops::overlay(&mut out, &left, 0, 0);
            imageops::overlay(&mut out, &right, s as i64, 0);

            for y in 0..h {
                let jag = ((y / 6) % 2) as i32 * 2 - 1;
                let seam_x = (s as i32 + jag).clamp(0, new_w as i32 - 1) as u32;
                out.put_pixel(seam_x, y, Rgba([226, 232, 240, 255]));
            }
            out
        }
    }
}

/// Add a solid outer border around the image.
pub fn apply_border(img: &RgbaImage, width: u32, color: [u8; 4]) -> RgbaImage {
    if width == 0 {
        return img.clone();
    }
    let nw = img.width() + width * 2;
    let nh = img.height() + width * 2;
    let mut out = RgbaImage::from_pixel(nw, nh, Rgba(color));
    imageops::overlay(&mut out, img, width as i64, width as i64);
    out
}

/// Content-aware Magic Fill / Eraser: smoothly replaces a rectangular region
/// by bilinearly interpolating its 4 surrounding border edges, seamlessly
/// erasing UI elements, labels, or artifacts on solid and gradient backgrounds.
pub fn apply_magic_fill_region(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) {
    let w = img.width();
    let h = img.height();
    if w < 3 || h < 3 {
        return;
    }
    let rx0 = x0.min(x1).min(w.saturating_sub(1));
    let ry0 = y0.min(y1).min(h.saturating_sub(1));
    let rx1 = x0.max(x1).min(w);
    let ry1 = y0.max(y1).min(h);
    let rw = rx1.saturating_sub(rx0);
    let rh = ry1.saturating_sub(ry0);
    if rw < 2 || rh < 2 {
        return;
    }

    let top_y = ry0.saturating_sub(1);
    let bot_y = ry1.min(h - 1);
    let left_x = rx0.saturating_sub(1);
    let right_x = rx1.min(w - 1);

    let top_row: Vec<Rgba<u8>> = (rx0..rx1).map(|x| *img.get_pixel(x, top_y)).collect();
    let bot_row: Vec<Rgba<u8>> = (rx0..rx1).map(|x| *img.get_pixel(x, bot_y)).collect();
    let left_col: Vec<Rgba<u8>> = (ry0..ry1).map(|y| *img.get_pixel(left_x, y)).collect();
    let right_col: Vec<Rgba<u8>> = (ry0..ry1).map(|y| *img.get_pixel(right_x, y)).collect();

    for dy in 0..rh {
        let v = (dy as f32 + 0.5) / rh as f32;
        let wy_t = 1.0 / (v + 0.05);
        let wy_b = 1.0 / ((1.0 - v) + 0.05);
        let l_px = left_col[dy as usize];
        let r_px = right_col[dy as usize];

        for dx in 0..rw {
            let u = (dx as f32 + 0.5) / rw as f32;
            let wx_l = 1.0 / (u + 0.05);
            let wx_r = 1.0 / ((1.0 - u) + 0.05);
            let t_px = top_row[dx as usize];
            let b_px = bot_row[dx as usize];

            let wsum = wx_l + wx_r + wy_t + wy_b;
            let mut out = [0u8; 4];
            for c in 0..3 {
                let val = (l_px[c] as f32 * wx_l
                    + r_px[c] as f32 * wx_r
                    + t_px[c] as f32 * wy_t
                    + b_px[c] as f32 * wy_b)
                    / wsum;
                out[c] = val.clamp(0.0, 255.0) as u8;
            }
            out[3] = 255;
            img.put_pixel(rx0 + dx, ry0 + dy, Rgba(out));
        }
    }
}

/// Add a soft drop shadow around the image (Snagit Drop Shadow effect).
pub fn apply_drop_shadow(img: &RgbaImage, shadow_size: u32) -> RgbaImage {
    let pad = shadow_size.max(4);
    let nw = img.width() + pad * 2;
    let nh = img.height() + pad * 2;

    let mut shadow_mask = RgbaImage::from_pixel(nw, nh, Rgba([0, 0, 0, 0]));
    let offset_x = pad + pad / 4;
    let offset_y = pad + pad / 3;

    for y in offset_y..(offset_y + img.height()).min(nh) {
        for x in offset_x..(offset_x + img.width()).min(nw) {
            shadow_mask.put_pixel(x, y, Rgba([15, 23, 42, 130]));
        }
    }

    let mut out = imageops::blur(&shadow_mask, (pad as f32) * 0.45);
    imageops::overlay(&mut out, img, pad as i64, pad as i64);
    out
}
