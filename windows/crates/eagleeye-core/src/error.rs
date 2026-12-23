use thiserror::Error;

#[derive(Debug, Error)]
pub enum EagleEyeError {
    #[error("Screen capture permission is not available: {0}")]
    PermissionDenied(String),

    #[error("Mouse & keyboard input control is currently disabled in the EagleEye tray menu. Enable 'Allow Mouse & Keyboard Control' first.")]
    InputControlDisabled,

    #[error("No screen region or window is selected yet. Use the EagleEye tray menu ('Select Region…' or 'Select Window…') or call set_region / set_window first.")]
    NoTargetSelected,

    #[error("Invalid region: {0}")]
    InvalidRegion(String),

    #[error("Display with ID {0} was not found.")]
    DisplayNotFound(u32),

    #[error("Window with ID {0} was not found or has been closed.")]
    WindowNotFound(u32),

    #[error("Window {0} is minimized and has no live surface to capture.")]
    WindowMinimized(u32),

    #[error("Screen capture failed: {0}")]
    CaptureFailed(String),

    #[error("Failed to encode image: {0}")]
    EncodingFailed(String),

    #[error("OCR failed: {0}")]
    OcrFailed(String),

    #[error("Invalid argument: {0}")]
    InvalidArgument(String),

    #[error("Input action failed: {0}")]
    InputActionFailed(String),
}

pub type Result<T> = std::result::Result<T, EagleEyeError>;
