pub mod capture;
pub mod input;
pub mod ocr;

use crate::backend::{PlatformBackend, RawCapturedImage, WindowCaptureOutput};
use crate::error::Result;
use crate::models::{
    CaptureRegion, DisplayInfo, KeyboardActionRequest, KeyboardActionResult, MouseActionRequest,
    MouseActionResult, OcrMetadata, WindowInfo,
};

#[derive(Debug, Default)]
pub struct WindowsBackend;

impl WindowsBackend {
    pub fn new() -> Self {
        Self
    }
}

impl PlatformBackend for WindowsBackend {
    fn platform_name(&self) -> &'static str {
        "windows"
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
        capture::list_displays()
    }

    fn list_windows(
        &self,
        on_screen_only: bool,
        include_untitled: bool,
        app_filter: Option<&str>,
    ) -> Result<Vec<WindowInfo>> {
        capture::list_windows(on_screen_only, include_untitled, app_filter)
    }

    fn capture_region(&self, region: &CaptureRegion) -> Result<RawCapturedImage> {
        capture::capture_region(region)
    }

    fn capture_window(&self, window_id: u32) -> Result<WindowCaptureOutput> {
        capture::capture_window(window_id)
    }

    fn recognize_text(&self, image: &RawCapturedImage, languages: &[String]) -> Result<OcrMetadata> {
        ocr::recognize_text(image, languages)
    }

    fn perform_mouse_action(
        &self,
        request: &MouseActionRequest,
        active_region: Option<&CaptureRegion>,
    ) -> Result<MouseActionResult> {
        input::perform_mouse_action(request, active_region)
    }

    fn perform_keyboard_action(
        &self,
        request: &KeyboardActionRequest,
    ) -> Result<KeyboardActionResult> {
        input::perform_keyboard_action(request)
    }
}
