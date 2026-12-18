use anyhow::{anyhow, Result};
use image::RgbaImage;

/// Extract text from an RGBA image using native Windows WinRT OCR (`Windows.Media.Ocr`).
///
/// This requires no external binaries or bundled ML models on Windows 10/11.
#[cfg(windows)]
pub fn extract_text_from_image(img: &RgbaImage) -> Result<String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let width = img.width() as i32;
    let height = img.height() as i32;
    if width <= 0 || height <= 0 {
        return Ok(String::new());
    }

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| anyhow!("Windows OCR engine unavailable (check installed language packs): {e}"))?;

    let writer = DataWriter::new().map_err(|e| anyhow!("DataWriter::new failed: {e}"))?;
    writer
        .WriteBytes(img.as_raw())
        .map_err(|e| anyhow!("DataWriter::WriteBytes failed: {e}"))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| anyhow!("DataWriter::DetachBuffer failed: {e}"))?;

    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Rgba8,
        width,
        height,
    )
    .map_err(|e| anyhow!("SoftwareBitmap creation failed: {e}"))?;

    let async_op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| anyhow!("RecognizeAsync failed: {e}"))?;
    let ocr_result = async_op
        .get()
        .map_err(|e| anyhow!("OCR recognition failed: {e}"))?;

    let lines = ocr_result
        .Lines()
        .map_err(|e| anyhow!("Failed to read OCR lines: {e}"))?;

    let mut output = Vec::new();
    for line in lines {
        if let Ok(text) = line.Text() {
            output.push(text.to_string());
        }
    }

    Ok(output.join("\n"))
}

#[cfg(not(windows))]
pub fn extract_text_from_image(_img: &RgbaImage) -> Result<String> {
    Err(anyhow!("Native OCR is currently implemented for Windows only"))
}
