use crate::capture::{capture_primary_monitor, crop_region};
use crate::system::cursor_position_and_click;
use crate::video::clip::{encode_frame_jpeg, EncodedFrame, VideoClip};
use chrono::Utc;
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct RecordingStats {
    pub frame_count: usize,
    pub elapsed_ms: u64,
    pub paused: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct RecordOptions {
    pub fps: u32,
    pub cursor_highlight: bool,
    pub click_ripples: bool,
}

impl Default for RecordOptions {
    fn default() -> Self {
        Self {
            fps: 24,
            cursor_highlight: true,
            click_ripples: true,
        }
    }
}

struct ClickRipple {
    x: f32,
    y: f32,
    born_ms: u64,
}

/// Background pure-Rust screen / region video recorder with optional cursor highlight & click ripples.
pub struct ScreenRecorder {
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    frame_count: Arc<AtomicUsize>,
    elapsed_ms: Arc<AtomicU64>,
    pub region: Option<[u32; 4]>,
    handle: Option<JoinHandle<Option<VideoClip>>>,
}

impl ScreenRecorder {
    /// Start recording either the full primary monitor (`region = None`)
    /// or a cropped rectangular region `[x, y, w, h]` (`region = Some(...)`).
    pub fn start(region: Option<[u32; 4]>, opts: RecordOptions) -> Self {
        let fps = opts.fps.clamp(5, 60);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let pause_flag = Arc::new(AtomicBool::new(false));
        let frame_count = Arc::new(AtomicUsize::new(0));
        let elapsed_ms = Arc::new(AtomicU64::new(0));

        let stop_c = Arc::clone(&stop_flag);
        let pause_c = Arc::clone(&pause_flag);
        let count_c = Arc::clone(&frame_count);
        let elapsed_c = Arc::clone(&elapsed_ms);

        let handle = std::thread::spawn(move || {
            let frame_interval = Duration::from_nanos(1_000_000_000u64 / fps.max(1) as u64);
            let mut width = 0u32;
            let mut height = 0u32;
            let mut recorded_ms: u64 = 0;
            let mut has_first_frame = false;
            let mut last_tick = Instant::now();
            let mut prev_ldown = false;
            let mut ripples: Vec<ClickRipple> = Vec::new();

            // Dedicated JPEG encoder thread so capture never blocks on compression
            let (enc_tx, enc_rx) = mpsc::sync_channel::<(u64, RgbaImage)>(8);
            let count_enc = Arc::clone(&count_c);
            let encoder_handle = std::thread::spawn(move || {
                let mut frames: Vec<EncodedFrame> = Vec::new();
                while let Ok((ts_ms, img)) = enc_rx.recv() {
                    if let Ok(jpeg_bytes) = encode_frame_jpeg(&img, 78) {
                        frames.push(EncodedFrame {
                            timestamp_ms: ts_ms,
                            jpeg_bytes,
                        });
                        count_enc.store(frames.len(), Ordering::Relaxed);
                    }
                }
                frames
            });

            // Reuse a persistent DXGI HDR Desktop Duplication session, cropping BEFORE tone-mapping
            #[cfg(windows)]
            let mut dxgi = crate::capture::hdr_dxgi::DxgiCapturer::new_primary().ok();

            while !stop_c.load(Ordering::Relaxed) {
                let tick_start = Instant::now();
                let dt = tick_start.duration_since(last_tick);
                last_tick = tick_start;

                if pause_c.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(30));
                    continue;
                }

                #[cfg(windows)]
                let img_opt = if let Some(ref mut d) = dxgi {
                    match d.capture_region_frame(region, 12) {
                        Ok(img) => {
                            let (ox, oy) = if let Some([rx, ry, _, _]) = region {
                                (d.origin_x + rx as i32, d.origin_y + ry as i32)
                            } else {
                                (d.origin_x, d.origin_y)
                            };
                            Some((img, ox, oy))
                        }
                        Err(_) => None,
                    }
                } else {
                    capture_primary_monitor("Recording".to_string())
                        .ok()
                        .map(|c| {
                            if let Some([rx, ry, rw, rh]) = region {
                                (
                                    crop_region(&c.image, rx, ry, rw, rh),
                                    c.origin_x + rx as i32,
                                    c.origin_y + ry as i32,
                                )
                            } else {
                                (c.image, c.origin_x, c.origin_y)
                            }
                        })
                };

                #[cfg(not(windows))]
                let img_opt = capture_primary_monitor("Recording".to_string())
                    .ok()
                    .map(|c| {
                        if let Some([rx, ry, rw, rh]) = region {
                            (
                                crop_region(&c.image, rx, ry, rw, rh),
                                c.origin_x + rx as i32,
                                c.origin_y + ry as i32,
                            )
                        } else {
                            (c.image, c.origin_x, c.origin_y)
                        }
                    });

                if let Some((mut img, offset_x, offset_y)) = img_opt {
                    if width == 0 {
                        width = img.width();
                        height = img.height();
                    }

                    if has_first_frame {
                        recorded_ms += dt.as_millis() as u64;
                    } else {
                        has_first_frame = true;
                    }

                    // Overlay cursor highlight ring & click ripples if enabled
                    if opts.cursor_highlight || opts.click_ripples {
                        if let Some((cx, cy, ldown)) = cursor_position_and_click() {
                            let lx = (cx - offset_x) as f32;
                            let ly = (cy - offset_y) as f32;

                            if opts.click_ripples && ldown && !prev_ldown {
                                ripples.push(ClickRipple {
                                    x: lx,
                                    y: ly,
                                    born_ms: recorded_ms,
                                });
                            }
                            prev_ldown = ldown;

                            ripples.retain(|r| recorded_ms.saturating_sub(r.born_ms) < 450);
                            if opts.click_ripples {
                                for r in &ripples {
                                    let age = (recorded_ms.saturating_sub(r.born_ms) as f32) / 450.0;
                                    let rad = 10.0 + age * 28.0;
                                    let alpha = ((1.0 - age) * 210.0) as u8;
                                    draw_ring(&mut img, r.x, r.y, rad, 3.0, [239, 68, 68, alpha]);
                                }
                            }

                            if opts.cursor_highlight
                                && lx >= 0.0
                                && ly >= 0.0
                                && lx < img.width() as f32
                                && ly < img.height() as f32
                            {
                                draw_filled_circle(&mut img, lx, ly, 18.0, [250, 204, 21, 95]);
                                draw_ring(&mut img, lx, ly, 18.0, 1.5, [234, 179, 8, 175]);
                                draw_filled_circle(&mut img, lx, ly, 3.5, [15, 23, 42, 230]);
                            }
                        }
                    }

                    elapsed_c.store(recorded_ms, Ordering::Relaxed);
                    // Non-blocking send so capture stays locked to target FPS even under heavy load
                    let _ = enc_tx.try_send((recorded_ms, img));
                }

                let spent = tick_start.elapsed();
                if spent < frame_interval {
                    std::thread::sleep(frame_interval - spent);
                }
            }

            // Close encoder channel and wait for all queued frames to finish compressing
            drop(enc_tx);
            let frames = encoder_handle.join().unwrap_or_default();

            if frames.is_empty() {
                None
            } else {
                let title = format!("Recording {}", Utc::now().format("%Y-%m-%d %H-%M-%S"));
                Some(VideoClip::new(title, width, height, fps, frames))
            }
        });

        Self {
            stop_flag,
            pause_flag,
            frame_count,
            elapsed_ms,
            region,
            handle: Some(handle),
        }
    }

    pub fn stats(&self) -> RecordingStats {
        RecordingStats {
            frame_count: self.frame_count.load(Ordering::Relaxed),
            elapsed_ms: self.elapsed_ms.load(Ordering::Relaxed),
            paused: self.pause_flag.load(Ordering::Relaxed),
        }
    }

    pub fn toggle_pause(&self) {
        let cur = self.pause_flag.load(Ordering::Relaxed);
        self.pause_flag.store(!cur, Ordering::Relaxed);
    }

    pub fn stop(mut self) -> Option<VideoClip> {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.handle.take().and_then(|h| h.join().ok().flatten())
    }
}

fn draw_filled_circle(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let min_x = (cx - radius).floor().max(0.0) as u32;
    let max_x = (cx + radius).ceil().min(img.width().saturating_sub(1) as f32) as u32;
    let min_y = (cy - radius).floor().max(0.0) as u32;
    let max_y = (cy + radius).ceil().min(img.height().saturating_sub(1) as f32) as u32;
    let r2 = radius * radius;
    let a = color[3] as f32 / 255.0;
    let inv = 1.0 - a;

    for y in min_y..=max_y {
        let dy = y as f32 - cy;
        for x in min_x..=max_x {
            let dx = x as f32 - cx;
            if dx * dx + dy * dy <= r2 {
                let px = img.get_pixel_mut(x, y);
                px[0] = (color[0] as f32 * a + px[0] as f32 * inv) as u8;
                px[1] = (color[1] as f32 * a + px[1] as f32 * inv) as u8;
                px[2] = (color[2] as f32 * a + px[2] as f32 * inv) as u8;
            }
        }
    }
}

fn draw_ring(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, thickness: f32, color: [u8; 4]) {
    let outer = radius + thickness * 0.5;
    let inner = (radius - thickness * 0.5).max(0.0);
    let min_x = (cx - outer).floor().max(0.0) as u32;
    let max_x = (cx + outer).ceil().min(img.width().saturating_sub(1) as f32) as u32;
    let min_y = (cy - outer).floor().max(0.0) as u32;
    let max_y = (cy + outer).ceil().min(img.height().saturating_sub(1) as f32) as u32;
    let r_out2 = outer * outer;
    let r_in2 = inner * inner;
    let a = color[3] as f32 / 255.0;
    let inv = 1.0 - a;

    for y in min_y..=max_y {
        let dy = y as f32 - cy;
        for x in min_x..=max_x {
            let dx = x as f32 - cx;
            let d2 = dx * dx + dy * dy;
            if d2 <= r_out2 && d2 >= r_in2 {
                let px = img.get_pixel_mut(x, y);
                px[0] = (color[0] as f32 * a + px[0] as f32 * inv) as u8;
                px[1] = (color[1] as f32 * a + px[1] as f32 * inv) as u8;
                px[2] = (color[2] as f32 * a + px[2] as f32 * inv) as u8;
            }
        }
    }
}
