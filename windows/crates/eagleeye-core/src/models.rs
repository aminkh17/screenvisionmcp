use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl ScreenRect {
    pub fn is_valid(&self) -> bool {
        self.width >= 1.0
            && self.height >= 1.0
            && self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

impl ScreenPoint {
    pub fn rounded(x: f64, y: f64) -> Self {
        Self {
            x: (x * 100.0).round() / 100.0,
            y: (y * 100.0).round() / 100.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureRegion {
    pub display_id: u32,
    pub rect: ScreenRect,
    #[serde(default = "default_scale")]
    pub scale_factor: f64,
}

fn default_scale() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub is_primary: bool,
    pub bounds: ScreenRect,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale_factor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub window_id: u32,
    pub title: String,
    pub app_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle_identifier: Option<String>,
    pub pid: u32,
    pub bounds: ScreenRect,
    pub is_on_screen: bool,
    pub layer: i32,
}

impl WindowInfo {
    pub fn display_name(&self) -> String {
        if self.title.is_empty() {
            self.app_name.clone()
        } else {
            format!("{} — {}", self.app_name, self.title)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NormalizedBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrTextBlock {
    pub text: String,
    pub confidence: f64,
    pub normalized_box: NormalizedBox,
    pub pixel_box: ScreenRect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrMetadata {
    pub text: String,
    pub average_confidence: f64,
    pub block_count: usize,
    pub languages: Vec<String>,
    pub duration_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Vec<OcrTextBlock>>,
}

impl OcrMetadata {
    pub fn without_blocks(&self) -> Self {
        Self {
            text: self.text.clone(),
            average_confidence: self.average_confidence,
            block_count: self.block_count,
            languages: self.languages.clone(),
            duration_ms: self.duration_ms,
            blocks: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageInfo {
    pub width: u32,
    pub height: u32,
    pub mime_type: String,
    pub byte_size: usize,
    pub included: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingState {
    pub is_recording: bool,
    pub fps: f64,
    pub buffer_count: usize,
    pub buffer_capacity: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    pub frames_captured_in_session: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureMetadata {
    pub capture_id: String,
    pub timestamp: String,
    pub source: String,
    pub region: CaptureRegion,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_info: Option<WindowInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ocr: Option<OcrMetadata>,
    pub image_info: ImageInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_state: Option<RecordingState>,
}

impl CaptureMetadata {
    pub fn with_options(
        &self,
        include_image: bool,
        include_ocr_blocks: bool,
        recording_state: Option<RecordingState>,
    ) -> Self {
        let ocr = self.ocr.as_ref().map(|o| {
            if include_ocr_blocks {
                o.clone()
            } else {
                o.without_blocks()
            }
        });
        let mut image_info = self.image_info.clone();
        image_info.included = include_image;
        Self {
            capture_id: self.capture_id.clone(),
            timestamp: self.timestamp.clone(),
            source: self.source.clone(),
            region: self.region.clone(),
            window_info: self.window_info.clone(),
            ocr,
            image_info,
            change_ratio: self.change_ratio,
            recording_state: recording_state.or_else(|| self.recording_state.clone()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s.map(|v| v.to_ascii_lowercase()).as_deref() {
            Some("jpeg") | Some("jpg") => Self::Jpeg,
            _ => Self::Png,
        }
    }

    pub fn mime_type(&self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub metadata: CaptureMetadata,
    pub png_data: Vec<u8>,
    pub jpeg_data: Option<Vec<u8>>,
    pub fingerprint: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub server_name: String,
    pub server_version: String,
    pub mcp_protocol_version: String,
    pub platform: String,
    pub http_endpoint: String,
    pub screen_recording_permission: bool,
    pub accessibility_permission: bool,
    pub mouse_control_enabled: bool,
    pub capture_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_region: Option<CaptureRegion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_window: Option<WindowInfo>,
    pub recording: RecordingState,
    pub displays: Vec<DisplayInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseActionType {
    Move,
    Click,
    DoubleClick,
    RightClick,
    MiddleClick,
    MouseDown,
    MouseUp,
    Drag,
    Scroll,
}

impl MouseActionType {
    pub const ALL: &'static [&'static str] = &[
        "move",
        "click",
        "double_click",
        "right_click",
        "middle_click",
        "mouse_down",
        "mouse_up",
        "drag",
        "scroll",
    ];

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "move" => Some(Self::Move),
            "click" => Some(Self::Click),
            "double_click" => Some(Self::DoubleClick),
            "right_click" => Some(Self::RightClick),
            "middle_click" => Some(Self::MiddleClick),
            "mouse_down" => Some(Self::MouseDown),
            "mouse_up" => Some(Self::MouseUp),
            "drag" => Some(Self::Drag),
            "scroll" => Some(Self::Scroll),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Click => "click",
            Self::DoubleClick => "double_click",
            Self::RightClick => "right_click",
            Self::MiddleClick => "middle_click",
            Self::MouseDown => "mouse_down",
            Self::MouseUp => "mouse_up",
            Self::Drag => "drag",
            Self::Scroll => "scroll",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButtonType {
    Left,
    Right,
    Center,
}

impl MouseButtonType {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "center" | "middle" => Some(Self::Center),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Center => "center",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseCoordinateSpace {
    Region,
    Normalized,
    Pixel,
    Screen,
}

impl MouseCoordinateSpace {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "region" => Some(Self::Region),
            "normalized" => Some(Self::Normalized),
            "pixel" => Some(Self::Pixel),
            "screen" => Some(Self::Screen),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Region => "region",
            Self::Normalized => "normalized",
            Self::Pixel => "pixel",
            Self::Screen => "screen",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyModifier {
    Command,
    Shift,
    Option,
    Control,
}

impl KeyModifier {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "command" | "cmd" | "win" | "windows" | "meta" | "super" => Some(Self::Command),
            "shift" => Some(Self::Shift),
            "option" | "opt" | "alt" => Some(Self::Option),
            "control" | "ctrl" => Some(Self::Control),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Shift => "shift",
            Self::Option => "option",
            Self::Control => "control",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MouseActionRequest {
    pub action: MouseActionType,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub to_x: Option<f64>,
    pub to_y: Option<f64>,
    pub coordinate_space: MouseCoordinateSpace,
    pub button: MouseButtonType,
    pub clicks: u32,
    pub delta_x: f64,
    pub delta_y: f64,
    pub scroll_unit: String,
    pub steps: u32,
    pub duration_ms: u64,
    pub modifiers: Vec<KeyModifier>,
    pub restore_position: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MouseActionResult {
    pub success: bool,
    pub action: String,
    pub coordinate_space: String,
    pub global_point: ScreenPoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_to_point: Option<ScreenPoint>,
    pub button: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clicks: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_y: Option<f64>,
    pub modifiers: Vec<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardActionType {
    Type,
    Key,
    Hotkey,
    KeyDown,
    KeyUp,
}

impl KeyboardActionType {
    pub const ALL: &'static [&'static str] = &["type", "key", "hotkey", "key_down", "key_up"];

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "type" => Some(Self::Type),
            "key" => Some(Self::Key),
            "hotkey" => Some(Self::Hotkey),
            "key_down" => Some(Self::KeyDown),
            "key_up" => Some(Self::KeyUp),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Type => "type",
            Self::Key => "key",
            Self::Hotkey => "hotkey",
            Self::KeyDown => "key_down",
            Self::KeyUp => "key_up",
        }
    }
}

#[derive(Debug, Clone)]
pub struct KeyboardActionRequest {
    pub action: KeyboardActionType,
    pub text: Option<String>,
    pub key: Option<String>,
    pub modifiers: Vec<KeyModifier>,
    pub delay_ms: u64,
    pub repeat_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyboardActionResult {
    pub success: bool,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_length: Option<usize>,
    pub modifiers: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_count: Option<u32>,
    pub timestamp: String,
}
