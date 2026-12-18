use crate::video::VideoClip;
use anyhow::{anyhow, Context, Result};
use image::imageops;
use std::fs::File;
use std::path::Path;

/// Export the edited `VideoClip` (with trim, cuts, and speed applied) to an Animated GIF.
pub fn export_gif(clip: &VideoClip, path: &Path, max_width: u32) -> Result<()> {
    let timeline = clip.effective_timeline();
    if timeline.is_empty() {
        return Err(anyhow!("No frames remaining after trim/cuts"));
    }

    let first = clip.decode_frame(timeline[0].source_index)?;
    let scale = if first.width() > max_width {
        max_width as f32 / first.width() as f32
    } else {
        1.0
    };
    let out_w = ((first.width() as f32 * scale).round() as u32).max(2) as u16;
    let out_h = ((first.height() as f32 * scale).round() as u32).max(2) as u16;

    let file = File::create(path).with_context(|| format!("Failed to create {:?}", path))?;
    let mut encoder = gif::Encoder::new(file, out_w, out_h, &[])?;
    encoder.set_repeat(gif::Repeat::Infinite)?;

    for fref in timeline {
        let mut rgba = clip.decode_frame(fref.source_index)?;
        if rgba.width() != out_w as u32 || rgba.height() != out_h as u32 {
            rgba = imageops::resize(
                &rgba,
                out_w as u32,
                out_h as u32,
                imageops::FilterType::Triangle,
            );
        }
        let mut raw = rgba.into_raw();
        let mut frame = gif::Frame::from_rgba_speed(out_w, out_h, &mut raw, 10);
        // GIF delay is in centiseconds (1/100s)
        frame.delay = ((fref.out_duration_ms + 5) / 10).clamp(2, 500) as u16;
        encoder.write_frame(&frame)?;
    }

    Ok(())
}

/// Export the edited `VideoClip` (with trim, cuts, and speed applied) to an H.264 MP4
/// using native Windows Media Foundation (`IMFSinkWriter`) — zero external binaries.
#[cfg(windows)]
pub fn export_mp4(clip: &VideoClip, path: &Path) -> Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::{
        MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
        MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_H264, MFVideoFormat_RGB32,
        MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
        MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO,
        MF_MT_SUBTYPE, MF_VERSION,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    let timeline = clip.effective_timeline();
    if timeline.is_empty() {
        return Err(anyhow!("No frames remaining after trim/cuts"));
    }

    // H.264 requires even width and height
    let out_w = (clip.width & !1).max(2);
    let out_h = (clip.height & !1).max(2);
    let fps = clip.fps.clamp(5, 60);

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)
            .map_err(|e| anyhow!("MFStartup failed: {e}"))?;

        let result = (|| -> Result<()> {
            let url = HSTRING::from(path.to_string_lossy().as_ref());
            let writer = MFCreateSinkWriterFromURL(&url, None, None)
                .map_err(|e| anyhow!("MFCreateSinkWriterFromURL failed: {e}"))?;

            // Configure H.264 output media type
            let out_type = MFCreateMediaType()
                .map_err(|e| anyhow!("MFCreateMediaType(out) failed: {e}"))?;
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            out_type.SetUINT32(&MF_MT_AVG_BITRATE, 4_500_000)?;
            out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(out_w, out_h))?;
            out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))?;
            out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;

            let stream_index = writer
                .AddStream(&out_type)
                .map_err(|e| anyhow!("AddStream(H264) failed: {e}"))?;

            // Configure uncompressed RGB32 (BGRA) input media type
            let in_type = MFCreateMediaType()
                .map_err(|e| anyhow!("MFCreateMediaType(in) failed: {e}"))?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(out_w, out_h))?;
            in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))?;
            in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;

            writer
                .SetInputMediaType(stream_index, &in_type, None)
                .map_err(|e| anyhow!("SetInputMediaType(RGB32) failed: {e}"))?;

            writer
                .BeginWriting()
                .map_err(|e| anyhow!("BeginWriting failed: {e}"))?;

            let stride = (out_w * 4) as usize;
            let buf_len = (out_w * out_h * 4) as u32;

            for fref in timeline {
                let mut rgba = clip.decode_frame(fref.source_index)?;
                if rgba.width() != out_w || rgba.height() != out_h {
                    rgba = imageops::crop_imm(
                        &rgba,
                        0,
                        0,
                        out_w.min(rgba.width()),
                        out_h.min(rgba.height()),
                    )
                    .to_image();
                    if rgba.width() != out_w || rgba.height() != out_h {
                        rgba = imageops::resize(
                            &rgba,
                            out_w,
                            out_h,
                            imageops::FilterType::Triangle,
                        );
                    }
                }

                let buffer = MFCreateMemoryBuffer(buf_len)?;
                let mut dst_ptr = std::ptr::null_mut();
                buffer.Lock(&mut dst_ptr, None, None)?;

                // Windows Media Foundation RGB32 expects bottom-up BGRA scanlines
                let dst_slice = std::slice::from_raw_parts_mut(dst_ptr, buf_len as usize);
                let src_raw = rgba.as_raw();
                for y in 0..out_h as usize {
                    let src_row = (out_h as usize - 1 - y) * stride;
                    let dst_row = y * stride;
                    for x in 0..out_w as usize {
                        let s = src_row + x * 4;
                        let d = dst_row + x * 4;
                        dst_slice[d] = src_raw[s + 2];     // B
                        dst_slice[d + 1] = src_raw[s + 1]; // G
                        dst_slice[d + 2] = src_raw[s];     // R
                        dst_slice[d + 3] = 255;            // A
                    }
                }

                buffer.Unlock()?;
                buffer.SetCurrentLength(buf_len)?;

                let sample = MFCreateSample()?;
                sample.AddBuffer(&buffer)?;
                // Media Foundation timestamps are in 100-nanosecond units (1 ms = 10,000 units)
                sample.SetSampleTime((fref.out_time_ms as i64) * 10_000)?;
                sample.SetSampleDuration((fref.out_duration_ms.max(1) as i64) * 10_000)?;

                writer.WriteSample(stream_index, &sample)?;
            }

            writer.Finalize()?;
            Ok(())
        })();

        let _ = MFShutdown();
        result
    }
}

#[cfg(not(windows))]
pub fn export_mp4(_clip: &VideoClip, _path: &Path) -> Result<()> {
    Err(anyhow!("Native MP4 export is currently implemented for Windows only"))
}

fn pack_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}
