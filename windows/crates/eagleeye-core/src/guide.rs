use crate::error::{EagleEyeError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageGuideTopic {
    All,
    Performance,
    Coordinates,
    Automation,
    Workflows,
}

impl UsageGuideTopic {
    pub const ALL: &'static [&'static str] = &[
        "all",
        "performance",
        "coordinates",
        "automation",
        "workflows",
    ];

    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" => Ok(Self::All),
            "performance" => Ok(Self::Performance),
            "coordinates" => Ok(Self::Coordinates),
            "automation" => Ok(Self::Automation),
            "workflows" => Ok(Self::Workflows),
            other => Err(EagleEyeError::InvalidArgument(format!(
                "Invalid topic '{other}'. Must be one of: {}.",
                Self::ALL.join(", ")
            ))),
        }
    }
}

pub fn render_usage_guide(topic: UsageGuideTopic) -> String {
    match topic {
        UsageGuideTopic::All => [
            HEADER,
            PERFORMANCE_SECTION,
            COORDINATES_SECTION,
            AUTOMATION_SECTION,
            WORKFLOWS_SECTION,
        ]
        .join("\n\n---\n\n"),
        UsageGuideTopic::Performance => format!("{HEADER}\n\n{PERFORMANCE_SECTION}"),
        UsageGuideTopic::Coordinates => format!("{HEADER}\n\n{COORDINATES_SECTION}"),
        UsageGuideTopic::Automation => format!("{HEADER}\n\n{AUTOMATION_SECTION}"),
        UsageGuideTopic::Workflows => format!("{HEADER}\n\n{WORKFLOWS_SECTION}"),
    }
}

const HEADER: &str = "\
# EagleEye Agent Skill & Efficiency Guide

To make GUI observation and control feel as close to real-time as possible, optimize along three axes: **cut pixels**, **cut tokens**, and **cut LLM round-trips**.";

const PERFORMANCE_SECTION: &str = "\
## 1. Optimize EagleEye Calls (Cut Pixels & Tokens)

- **Prefer OCR + bounding boxes over images:**
  Call `capture_region` with `include_image: false` and `include_ocr_blocks: true` whenever you are reading text, verifying state, or clicking labeled buttons. On-device OCR (Apple Vision on macOS, WinRT OCR on Windows) returns text + exact coordinates at a fraction of the latency and token cost of sending a screenshot.
- **When you genuinely need pixels (icons, canvas, layout, unlabeled buttons), use JPEG:**
  Pass `include_image: true, image_format: \"jpeg\"` instead of `\"png\"` to shrink base64 payloads dramatically.
- **Lock to a specific window (`list_windows` → `set_window`) or tight region (`set_region`):**
  Never capture an entire high-DPI display when only one app or VM window (e.g., Parallels, UTM, browser, IDE) matters. Window capture uses `SCContentFilter(desktopIndependentWindow:)` on macOS and `PrintWindow(PW_RENDERFULLCONTENT)` on Windows:
  - Smaller frame → faster capture & faster OCR.
  - Works **even when the target window is covered by other windows** (capture & OCR never steal focus).
  - Coordinates stay relative to that window (`coordinate_space: \"region\"` / `\"normalized\"`).
- **Use `start_recording` + `only_changed: true` for monitoring:**
  When watching builds, installers, downloads, or progress bars, start the rolling ring buffer (`start_recording` at `0.5–1.0` fps) and poll incrementally with:
  `get_recorded_frames(only_changed: true, include_images: false, since_capture_id: \"<last_id>\")`
  instead of firing repeated manual `capture_region` calls.
- **Lower VM / target resolution when possible:**
  Inside VMs (Parallels, VMware, Hyper-V) or headless test windows, running at a lower logical resolution (e.g. `1280×800` or `1x` scaling instead of 4K Retina) cuts capture bytes and OCR latency by 3–4× with no loss in text accuracy.";

const COORDINATES_SECTION: &str = "\
## 2. Exact Clicking Without Vision Screenshots

Every `ocr.blocks[]` item includes both `normalized_box` (`0.0..1.0`) and `pixel_box` (image pixels).

- **Click the center of an OCR text block directly:**
  Given `normalized_box = { x, y, width, height }`, compute:
  `cx = x + width / 2`, `cy = y + height / 2`
  and call:
  `mouse_action(action: \"click\", x: cx, y: cy, coordinate_space: \"normalized\")`
  This works identically across Retina/HiDPI scale factors (`1x`, `1.5x`, `2x`).
- **Coordinate spaces supported by `mouse_action`:**
  - `\"region\"` (default): points relative to the selected region/window top-left (clamped/validated inside target bounds).
  - `\"normalized\"`: `0.0..1.0` relative to the selected region/window (matches `ocr.blocks[].normalized_box`).
  - `\"pixel\"`: pixel offsets relative to the captured image (matches `ocr.blocks[].pixel_box`).
  - `\"screen\"`: raw global display coordinates (use only when intentionally clicking outside the target).
- **Occluded window caveat:**
  Capture & OCR work even if the selected window is covered, but synthetic `mouse_action` / `keyboard_action` events go to whichever window is visually on top / focused. Ensure the target window is uncovered and focused before sending clicks or keystrokes.";

const AUTOMATION_SECTION: &str = "\
## 3. Reduce LLM Round-Trips (Biggest Speedup)

- **Drive with keyboard shortcuts instead of mouse-hunting:**
  Use `keyboard_action` (`hotkey` / `key` / `type` with `delay_ms: 0`) for predictable navigation (`cmd+space` / `win+r`, `tab`, `return`, `cmd+l` / `ctrl+l`, `cmd+c`/`v`, arrows) and chain deterministic steps without re-capturing between every single keystroke.
- **Skip redundant verification captures:**
  Only call `capture_region` at true decision points (when branching on unknown UI state) — not after every obvious move/click/type.
- **Use a faster model or fast subagent for tight GUI loops:**
  For repetitive clicking/form-filling/navigation, delegate the mechanical UI loop to a lighter, lower-latency model and reserve heavy reasoning for planning or ambiguous states.
- **Use EagleEye as a bridge, not the whole workflow:**
  If the task touches files, installs packages, or changes system settings (especially inside a VM), use EagleEye only for GUI-only steps (or to enable SSH / WinRM / Remote Login once), then perform the heavy lifting over CLI/SSH at native speed.
- **For true sub-second reactions:**
  When you need real-time reaction to fast UI events (e.g., clicking the instant a button appears), run a tiny local script against EagleEye's localhost HTTP endpoint (`http://127.0.0.1:47821/mcp`) to poll the tight loop locally and only call back into the LLM for high-level decisions.";

const WORKFLOWS_SECTION: &str = "\
## 4. Recommended Recipes

### A. First-Turn Discovery
1. Call `get_status` to check permissions (`screen_recording_permission`, `accessibility_permission`, `mouse_control_enabled`), `capture_mode`, and current target.
2. If `capture_mode == \"none\"`, call `list_windows` (optionally with `app_filter`) and lock onto the target with `set_window(window_id: ...)`.

### B. Zero-Image Button Click
1. `capture_region(include_image: false, include_ocr: true, include_ocr_blocks: true)`
2. Find target label in `metadata.ocr.blocks[]` → compute center `(x + width/2, y + height/2)`.
3. `mouse_action(action: \"click\", x: cx, y: cy, coordinate_space: \"normalized\")`
4. Only fall back to `capture_region(include_image: true, image_format: \"jpeg\")` if OCR missed an unlabeled icon or graphic button (such as `>` / `≡` chevrons).

### C. Low-Overhead Progress / VM Monitoring
1. `set_window(window_id: <vm_or_app_window>)`
2. `start_recording(fps: 0.5, max_frames: 60, run_ocr: true)`
3. Poll `get_recorded_frames(only_changed: true, include_images: false, since_capture_id: \"<last_id>\")`.
4. Call `stop_recording` when done.";
