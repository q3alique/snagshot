//! Pure-Rust Windows DXGI Desktop Duplication capturer with native 16-bit HDR
//! (`DXGI_FORMAT_R16G16B16A16_FLOAT`) support and SDR-preserving highlight tone mapping.
//!
//! When Windows HDR is enabled, GDI/`xcap` 8-bit capture clips scRGB values above 1.0
//! straight to 255 (burned-out whites). By duplicating the output in `R16G16B16A16_FLOAT`
//! via `IDXGIOutput5::DuplicateOutput1`, dividing by the monitor's Windows SDR white level,
//! and applying soft highlight roll-off + linear-to-sRGB gamma, both screenshots and video
//! recordings preserve natural colors and highlights.

#[cfg(windows)]
mod win_impl {
    use anyhow::{anyhow, Result};
    use image::RgbaImage;
    use std::mem::size_of;
    use std::sync::OnceLock;
    use windows::core::Interface;
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
        QDC_ONLY_ACTIVE_PATHS,
    };
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
        D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput5, IDXGIOutputDuplication,
        DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    };

    pub struct DxgiCapturer {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        duplication: IDXGIOutputDuplication,
        staging: Option<ID3D11Texture2D>,
        staging_w: u32,
        staging_h: u32,
        staging_fmt: DXGI_FORMAT,
        pub origin_x: i32,
        pub origin_y: i32,
        sdr_white_scale: f32,
        last_frame: Option<RgbaImage>,
    }

    impl DxgiCapturer {
        /// Create a DXGI Desktop Duplication capturer for the primary monitor.
        pub fn new_primary() -> Result<Self> {
            unsafe {
                let factory: IDXGIFactory1 = CreateDXGIFactory1()
                    .map_err(|e| anyhow!("CreateDXGIFactory1 failed: {e}"))?;

                // Find adapter & output containing (0, 0) (primary monitor)
                let mut chosen = None;
                let mut adapter_idx = 0u32;
                while let Ok(adapter) = factory.EnumAdapters1(adapter_idx) {
                    let mut out_idx = 0u32;
                    while let Ok(output) = adapter.EnumOutputs(out_idx) {
                        if let Ok(desc) = output.GetDesc() {
                            let r = desc.DesktopCoordinates;
                            if r.left <= 0 && r.right > 0 && r.top <= 0 && r.bottom > 0 {
                                chosen = Some((adapter.clone(), output, r.left, r.top));
                                break;
                            }
                            if chosen.is_none() {
                                chosen = Some((adapter.clone(), output, r.left, r.top));
                            }
                        }
                        out_idx += 1;
                    }
                    if chosen.is_some() {
                        break;
                    }
                    adapter_idx += 1;
                }

                let (adapter, output, origin_x, origin_y) =
                    chosen.ok_or_else(|| anyhow!("No DXGI output found"))?;

                let mut device: Option<ID3D11Device> = None;
                let mut context: Option<ID3D11DeviceContext> = None;
                D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
                .map_err(|e| anyhow!("D3D11CreateDevice failed: {e}"))?;

                let device = device.ok_or_else(|| anyhow!("No D3D11 device"))?;
                let context = context.ok_or_else(|| anyhow!("No D3D11 context"))?;

                // Prefer IDXGIOutput5::DuplicateOutput1 so we receive true 16-bit HDR scRGB when HDR is active
                let output5: IDXGIOutput5 = output
                    .cast()
                    .map_err(|e| anyhow!("IDXGIOutput5 cast failed: {e}"))?;
                let formats = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM];
                let duplication = output5
                    .DuplicateOutput1(&device, 0, &formats)
                    .map_err(|e| anyhow!("DuplicateOutput1 failed: {e}"))?;

                let sdr_white_scale = query_primary_sdr_white_scale().unwrap_or(2.5);

                Ok(Self {
                    device,
                    context,
                    duplication,
                    staging: None,
                    staging_w: 0,
                    staging_h: 0,
                    staging_fmt: DXGI_FORMAT(0),
                    origin_x,
                    origin_y,
                    sdr_white_scale,
                    last_frame: None,
                })
            }
        }

        /// Capture the latest desktop frame (or cropped region `[x, y, w, h]`),
        /// tone-mapping 16-bit HDR -> sRGB directly on only the requested pixels.
        pub fn capture_region_frame(
            &mut self,
            region: Option<[u32; 4]>,
            timeout_ms: u32,
        ) -> Result<RgbaImage> {
            unsafe {
                let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut resource = None;

                match self
                    .duplication
                    .AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource)
                {
                    Ok(()) => {}
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                        if let Some(ref cached) = self.last_frame {
                            return Ok(cached.clone());
                        }
                        return Err(anyhow!("DXGI wait timeout before first frame"));
                    }
                    Err(e) => return Err(anyhow!("AcquireNextFrame failed: {e}")),
                }

                let res = (|| -> Result<RgbaImage> {
                    // On the very first acquisition after DuplicateOutput1, Windows often returns
                    // an empty/black initial frame with LastPresentTime == 0.
                    if frame_info.LastPresentTime == 0 && frame_info.AccumulatedFrames == 0 {
                        if let Some(ref cached) = self.last_frame {
                            return Ok(cached.clone());
                        }
                        return Err(anyhow!("Initial empty DXGI frame (LastPresentTime == 0)"));
                    }

                    let desktop_res =
                        resource.ok_or_else(|| anyhow!("Acquired null desktop resource"))?;
                    let tex: ID3D11Texture2D = desktop_res
                        .cast()
                        .map_err(|e| anyhow!("Texture2D cast failed: {e}"))?;

                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    tex.GetDesc(&mut desc);

                    let w = desc.Width;
                    let h = desc.Height;
                    let fmt = desc.Format;

                    // Create or recreate staging texture if dimensions/format changed
                    if self.staging.is_none()
                        || self.staging_w != w
                        || self.staging_h != h
                        || self.staging_fmt != fmt
                    {
                        let mut st_desc = desc;
                        st_desc.Usage = D3D11_USAGE_STAGING;
                        st_desc.BindFlags = 0;
                        st_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                        st_desc.MiscFlags = 0;
                        st_desc.MipLevels = 1;
                        st_desc.ArraySize = 1;
                        let mut st_tex = None;
                        self.device
                            .CreateTexture2D(&st_desc, None, Some(&mut st_tex))
                            .map_err(|e| anyhow!("CreateTexture2D(staging) failed: {e}"))?;
                        self.staging = st_tex;
                        self.staging_w = w;
                        self.staging_h = h;
                        self.staging_fmt = fmt;
                    }

                    let staging = self.staging.as_ref().unwrap();
                    self.context.CopyResource(staging, &tex);

                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                    self.context
                        .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                        .map_err(|e| anyhow!("Map(staging) failed: {e}"))?;

                    // Clamp requested region directly before decoding pixels
                    let (rx, ry, rw, rh) = if let Some([x, y, rw, rh]) = region {
                        let cx = x.min(w.saturating_sub(1));
                        let cy = y.min(h.saturating_sub(1));
                        let cw = rw.min(w - cx).max(1);
                        let ch = rh.min(h - cy).max(1);
                        (cx, cy, cw, ch)
                    } else {
                        (0, 0, w, h)
                    };

                    let img = if fmt == DXGI_FORMAT_R16G16B16A16_FLOAT {
                        decode_hdr_f16_region_to_srgb(
                            mapped.pData as *const u8,
                            mapped.RowPitch as usize,
                            rx,
                            ry,
                            rw,
                            rh,
                            self.sdr_white_scale,
                        )
                    } else {
                        decode_bgra8_region_to_rgba(
                            mapped.pData as *const u8,
                            mapped.RowPitch as usize,
                            rx,
                            ry,
                            rw,
                            rh,
                        )
                    };

                    self.context.Unmap(staging, 0);
                    Ok(img)
                })();

                let _ = self.duplication.ReleaseFrame();

                if let Ok(ref img) = res {
                    self.last_frame = Some(img.clone());
                }
                res
            }
        }

        /// Capture the full desktop frame.
        pub fn capture_frame(&mut self, timeout_ms: u32) -> Result<RgbaImage> {
            self.capture_region_frame(None, timeout_ms)
        }
    }

    /// One-shot HDR-aware capture of the primary monitor.
    pub fn capture_primary_hdr() -> Result<(RgbaImage, i32, i32)> {
        let mut cap = DxgiCapturer::new_primary()?;
        // Skip the initial empty DXGI frame (LastPresentTime == 0) and wait briefly
        // for the first real presented desktop frame.
        for _ in 0..10 {
            match cap.capture_frame(80) {
                Ok(img) if !is_mostly_empty(&img) => {
                    return Ok((img, cap.origin_x, cap.origin_y));
                }
                _ => {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
        }
        Err(anyhow!("DXGI did not yield a non-empty frame"))
    }

    fn is_mostly_empty(img: &RgbaImage) -> bool {
        let w = img.width();
        let h = img.height();
        if w == 0 || h == 0 {
            return true;
        }
        let step_x = (w / 16).max(1);
        let step_y = (h / 16).max(1);
        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let p = img.get_pixel(x, y);
                if p[0] != 0 || p[1] != 0 || p[2] != 0 {
                    return false;
                }
                x += step_x;
            }
            y += step_y;
        }
        true
    }

    /// Query Windows' configured SDR white level multiplier (e.g. 240 nits / 80 nits = 3.0)
    /// for the primary display.
    fn query_primary_sdr_white_scale() -> Option<f32> {
        unsafe {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            if GetDisplayConfigBufferSizes(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                &mut mode_count,
            )
            .is_err()
                || path_count == 0
            {
                return None;
            }

            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            if QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
            .is_err()
            {
                return None;
            }

            for path in paths.iter().take(path_count as usize) {
                let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                    header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                        size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                        adapterId: path.targetInfo.adapterId,
                        id: path.targetInfo.id,
                    },
                    SDRWhiteLevel: 1000,
                };
                if DisplayConfigGetDeviceInfo(&mut white.header) == 0 && white.SDRWhiteLevel > 0 {
                    // SDRWhiteLevel is in 1/1000th of 80-nit units (1000 = 1.0x = 80 nits, 3000 = 3.0x = 240 nits)
                    let scale = (white.SDRWhiteLevel as f32) / 1000.0;
                    if (0.5..=12.0).contains(&scale) {
                        return Some(scale);
                    }
                }
            }
            None
        }
    }

    /// Convert a cropped region of `DXGI_FORMAT_B8G8R8A8_UNORM` to `RgbaImage`.
    unsafe fn decode_bgra8_region_to_rgba(
        data: *const u8,
        row_pitch: usize,
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
    ) -> RgbaImage {
        let mut out = vec![0u8; (rw * rh * 4) as usize];
        let rw_us = rw as usize;
        let rx_bytes = (rx as usize) * 4;
        for y in 0..rh as usize {
            let src =
                std::slice::from_raw_parts(data.add((ry as usize + y) * row_pitch + rx_bytes), rw_us * 4);
            let dst = &mut out[y * rw_us * 4..(y + 1) * rw_us * 4];
            for x in 0..rw_us {
                let i = x * 4;
                dst[i] = src[i + 2];     // R
                dst[i + 1] = src[i + 1]; // G
                dst[i + 2] = src[i];     // B
                dst[i + 3] = 255;        // A
            }
        }
        RgbaImage::from_raw(rw, rh, out).unwrap_or_else(|| RgbaImage::new(rw, rh))
    }

    /// 4096-entry linear-to-sRGB lookup table (~15x faster than per-pixel `powf()`).
    fn srgb_lut() -> &'static [u8; 4096] {
        static LUT: OnceLock<[u8; 4096]> = OnceLock::new();
        LUT.get_or_init(|| {
            let mut tbl = [0u8; 4096];
            for (i, slot) in tbl.iter_mut().enumerate() {
                let c = i as f32 / 4095.0;
                let s = if c <= 0.003_130_8 {
                    12.92 * c
                } else {
                    1.055 * c.powf(1.0 / 2.4) - 0.055
                };
                *slot = (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
            tbl
        })
    }

    /// Convert a cropped region of 16-bit half-float linear scRGB HDR (`R16G16B16A16_FLOAT`)
    /// into natural, non-burned 8-bit sRGB `RgbaImage` using the fast sRGB LUT.
    unsafe fn decode_hdr_f16_region_to_srgb(
        data: *const u8,
        row_pitch: usize,
        rx: u32,
        ry: u32,
        rw: u32,
        rh: u32,
        sdr_white_scale: f32,
    ) -> RgbaImage {
        let mut out = vec![0u8; (rw * rh * 4) as usize];
        let rw_us = rw as usize;
        let rx_bytes = (rx as usize) * 8; // 4 * u16 = 8 bytes per pixel
        let inv_scale = 1.0 / sdr_white_scale.max(0.5);
        let lut = srgb_lut();

        for y in 0..rh as usize {
            let src = std::slice::from_raw_parts(
                data.add((ry as usize + y) * row_pitch + rx_bytes) as *const u16,
                rw_us * 4,
            );
            let dst = &mut out[y * rw_us * 4..(y + 1) * rw_us * 4];
            for x in 0..rw_us {
                let si = x * 4;
                let r = (f16_to_f32(src[si]) * inv_scale).max(0.0);
                let g = (f16_to_f32(src[si + 1]) * inv_scale).max(0.0);
                let b = (f16_to_f32(src[si + 2]) * inv_scale).max(0.0);

                let (tr, tg, tb) = soft_hdr_tonemap(r, g, b);

                dst[si] = lut[(tr.clamp(0.0, 1.0) * 4095.0) as usize];
                dst[si + 1] = lut[(tg.clamp(0.0, 1.0) * 4095.0) as usize];
                dst[si + 2] = lut[(tb.clamp(0.0, 1.0) * 4095.0) as usize];
                dst[si + 3] = 255;
            }
        }
        RgbaImage::from_raw(rw, rh, out).unwrap_or_else(|| RgbaImage::new(rw, rh))
    }

    /// Hue-preserving soft shoulder tone map: linear below 0.85 (keeps SDR UI 100% accurate),
    /// smoothly rolling off HDR highlights above 0.85 toward 1.0 without clipping.
    #[inline]
    fn soft_hdr_tonemap(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
        let peak = r.max(g).max(b);
        if peak <= 0.85 {
            return (r, g, b);
        }
        let excess = peak - 0.85;
        let mapped_peak = 0.85 + 0.15 * (excess / (excess + 0.35));
        let scale = mapped_peak / peak;
        (r * scale, g * scale, b * scale)
    }

    /// IEEE 754 binary16 (half-float) to `f32` conversion (pure Rust, no dependencies).
    #[inline]
    fn f16_to_f32(bits: u16) -> f32 {
        let sign = ((bits >> 15) as u32) << 31;
        let exp = ((bits >> 10) & 0x1F) as u32;
        let mant = (bits & 0x03FF) as u32;

        if exp == 0 {
            if mant == 0 {
                return f32::from_bits(sign);
            }
            // Subnormal half-float
            let mut m = mant;
            let mut e = -14i32;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            let f_exp = ((e + 127) as u32) << 23;
            let f_mant = m << 13;
            return f32::from_bits(sign | f_exp | f_mant);
        } else if exp == 31 {
            // Inf / NaN -> clamp to 0 for safe imaging
            return 0.0;
        }

        let f_exp = (exp + 112) << 23;
        let f_mant = mant << 13;
        f32::from_bits(sign | f_exp | f_mant)
    }
}

#[cfg(windows)]
pub use win_impl::{capture_primary_hdr, DxgiCapturer};
