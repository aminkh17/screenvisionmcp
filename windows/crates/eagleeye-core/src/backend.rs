use std::io::Cursor;

use image::{ColorType, ImageEncoder};

use crate::error::{EagleEyeError, Result};
use crate::models::{
    CaptureRegion, DisplayInfo, KeyboardActionRequest, KeyboardActionResult, MouseActionRequest,
    MouseActionResult, OcrMetadata, WindowInfo,
};

/// Raw captured RGBA8 image buffer returned by a platform backend.
#[derive(Debug, Clone)]
pub struct RawCapturedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RawCapturedImage {
    pub fn encode_png(&self) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut buf);
        encoder
            .write_image(&self.rgba, self.width, self.height, ColorType::Rgba8.into())
            .map_err(|e| EagleEyeError::EncodingFailed(e.to_string()))?;
        Ok(buf)
    }

    pub fn encode_jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        // Convert RGBA -> RGB for JPEG encoding.
        let mut rgb = Vec::with_capacity((self.width as usize) * (self.height as usize) * 3);
        for chunk in self.rgba.chunks_exact(4) {
            rgb.push(chunk[0]);
            rgb.push(chunk[1]);
            rgb.push(chunk[2]);
        }
        let mut buf = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
        encoder
            .write_image(&rgb, self.width, self.height, ColorType::Rgb8.into())
            .map_err(|e| EagleEyeError::EncodingFailed(e.to_string()))?;
        Ok(buf)
    }
}

pub fn reencode_png_to_jpeg(png_bytes: &[u8], quality: u8) -> Result<Vec<u8>> {
    let reader = image::ImageReader::with_format(Cursor::new(png_bytes), image::ImageFormat::Png);
    let dyn_img = reader
        .decode()
        .map_err(|e| EagleEyeError::EncodingFailed(e.to_string()))?;
    let rgb = dyn_img.to_rgb8();
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    encoder
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8.into())
        .map_err(|e| EagleEyeError::EncodingFailed(e.to_string()))?;
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct WindowCaptureOutput {
    pub image: RawCapturedImage,
    pub window: WindowInfo,
    pub display_id: u32,
    pub scale_factor: f64,
}

/// Platform abstraction so `eagleeye-core` runs on native Windows Win32/WinRT and can be unit-tested on any OS.
pub trait PlatformBackend: Send + Sync + 'static {
    fn platform_name(&self) -> &'static str;

    fn has_capture_permission(&self) -> bool {
        true
    }

    fn has_input_permission(&self) -> bool {
        true
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>>;

    fn list_windows(
        &self,
        on_screen_only: bool,
        include_untitled: bool,
        app_filter: Option<&str>,
    ) -> Result<Vec<WindowInfo>>;

    fn capture_region(&self, region: &CaptureRegion) -> Result<RawCapturedImage>;

    fn capture_window(&self, window_id: u32) -> Result<WindowCaptureOutput>;

    fn recognize_text(&self, image: &RawCapturedImage, languages: &[String]) -> Result<OcrMetadata>;

    fn perform_mouse_action(
        &self,
        request: &MouseActionRequest,
        active_region: Option<&CaptureRegion>,
    ) -> Result<MouseActionResult>;

    fn perform_keyboard_action(
        &self,
        request: &KeyboardActionRequest,
    ) -> Result<KeyboardActionResult>;
}
