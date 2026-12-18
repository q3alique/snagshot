pub mod capture_overlay;
pub mod editor;
pub mod icons;
pub mod library_view;
pub mod video_editor;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::RgbaImage;

/// Upload an `image::RgbaImage` as an `egui::TextureHandle`.
pub fn rgba_to_texture(ctx: &Context, name: &str, img: &RgbaImage) -> TextureHandle {
    let size = [img.width() as usize, img.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    ctx.load_texture(name, color_image, TextureOptions::LINEAR)
}
