use std::fs;
use std::path::Path;

fn main() {
    #[cfg(windows)]
    {
        let assets_dir = Path::new("assets");
        let _ = fs::create_dir_all(assets_dir);
        let ico_path = assets_dir.join("snagshot.ico");

        // Generate a crisp 64x64 32-bit BGRA Windows .ico matching the SnagShot aperture icon
        let ico_bytes = build_snagshot_ico(64);
        fs::write(&ico_path, ico_bytes).expect("Failed to write assets/snagshot.ico");

        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap());
        res.set("ProductName", "SnagShot");
        res.set("FileDescription", "SnagShot");
        res.compile().expect("Failed to compile Windows icon resource");
    }
}

/// Build a valid 32-bit BGRA Windows `.ico` file (ICONDIR + ICONDIRENTRY + BITMAPINFOHEADER + XOR/AND masks).
#[cfg(windows)]
fn build_snagshot_ico(size: u32) -> Vec<u8> {
    let w = size;
    let h = size;
    let cx = w as f32 / 2.0;
    let cy = h as f32 / 2.0;
    let r_outer = w as f32 * 0.46;
    let r_ring = w as f32 * 0.28;
    let r_inner = w as f32 * 0.20;

    // 32-bit BGRA bottom-up pixel data (XOR mask)
    let mut xor_data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let bmp_y = h - 1 - y; // bottom-up
        for x in 0..w {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((bmp_y * w + x) * 4) as usize;

            if dist <= r_outer {
                // Smooth anti-aliased outer edge
                let edge_alpha = ((r_outer - dist).clamp(0.0, 1.0) * 255.0) as u8;
                let (r, g, b) = if dist <= r_inner {
                    (249u8, 115u8, 22u8) // Vibrant amber/coral core
                } else if dist <= r_ring {
                    (255u8, 255u8, 255u8) // Crisp white inner lens ring
                } else {
                    (37u8, 99u8, 235u8) // Deep indigo-blue outer aperture
                };
                xor_data[idx] = b;
                xor_data[idx + 1] = g;
                xor_data[idx + 2] = r;
                xor_data[idx + 3] = edge_alpha;
            }
        }
    }

    // 1-bit AND mask (row stride padded to 4 bytes)
    let and_row_bytes = (((w + 31) / 32) * 4) as usize;
    let and_data = vec![0u8; and_row_bytes * h as usize];

    // BITMAPINFOHEADER (40 bytes)
    let mut bmp_header = Vec::with_capacity(40);
    bmp_header.extend_from_slice(&40u32.to_le_bytes()); // biSize
    bmp_header.extend_from_slice(&(w as i32).to_le_bytes()); // biWidth
    bmp_header.extend_from_slice(&((h * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    bmp_header.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    bmp_header.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    bmp_header.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    bmp_header.extend_from_slice(&((xor_data.len() + and_data.len()) as u32).to_le_bytes());
    bmp_header.extend_from_slice(&0i32.to_le_bytes());
    bmp_header.extend_from_slice(&0i32.to_le_bytes());
    bmp_header.extend_from_slice(&0u32.to_le_bytes());
    bmp_header.extend_from_slice(&0u32.to_le_bytes());

    let image_size = (bmp_header.len() + xor_data.len() + and_data.len()) as u32;
    let image_offset = 6u32 + 16u32;

    let mut ico = Vec::with_capacity((image_offset + image_size) as usize);
    // ICONDIR (6 bytes)
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    ico.extend_from_slice(&1u16.to_le_bytes()); // count = 1

    // ICONDIRENTRY (16 bytes)
    ico.push(if w >= 256 { 0 } else { w as u8 });
    ico.push(if h >= 256 { 0 } else { h as u8 });
    ico.push(0); // color count
    ico.push(0); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
    ico.extend_from_slice(&image_size.to_le_bytes());
    ico.extend_from_slice(&image_offset.to_le_bytes());

    ico.extend_from_slice(&bmp_header);
    ico.extend_from_slice(&xor_data);
    ico.extend_from_slice(&and_data);
    ico
}
