# EagleEye (Screen Vision MCP) [MACOS]

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: macOS 14+](https://img.shields.io/badge/Platform-macOS%2014%2B-lightgrey.svg)](#requirements)
[![Swift 6](https://img.shields.io/badge/Swift-6.0%2B-orange.svg)](#requirements)
[![MCP](https://img.shields.io/badge/MCP-2025--03--26%20%7C%202024--11--05-green.svg)](#mcp-reference)

**EagleEye** is a lightweight, privacy-first **macOS menu bar app** and local **Model Context Protocol (MCP)** server that lets you share a specific region of your screen with local AI agents.

Instead of blindly dumping full-screen screenshots into an agent's context window, EagleEye delivers captured data in **two clean sections**:

1. **Metadata** (`text` JSON content block): capture ID, timestamp, region coordinates, image dimensions/size, visual change ratio, recording state, and on-device **macOS Vision OCR** (`ocr.text`, average confidence, duration, and optional per-line bounding boxes).
2. **Image** (optional base64 `image` content block): attached **only** when the agent explicitly asks for it (`include_image: true` / `include_images: true`).

Everything runs **100% locally** on `127.0.0.1` with zero cloud dependencies and zero third-party packages.

---

## Features

- **Native macOS Menu Bar App** (`EagleEye.app`, built with SwiftUI, AppKit, `ScreenCaptureKit`, and `Vision`).
- **Explicit Region or Window Selection**:
  - **Drag-to-select region** overlay across multiple displays (`Esc` to cancel)
  - **Occluded-safe window capture** (`Select Window…` / `list_windows` / `set_window`): uses `SCContentFilter(desktopIndependentWindow:)` so captures keep working **even when the target window is covered by other windows**
- **Two Capture Modes**:
  - **On-demand snapshots** (`capture_region`)
  - **Continuous rolling ring-buffer recording** (`start_recording` / `stop_recording` / `get_recorded_frames`) with visual change detection (`change_ratio`).
- **On-Device OCR**: fast, private text extraction via Apple's `Vision` framework with configurable BCP-47 language hints.
- **Dual Local MCP Transports**:
  - **Streamable HTTP** on `http://127.0.0.1:47821/mcp` (health check: `GET /health`)
  - **Stdio Bridge** (`eagleeye-mcp`) bundled inside `EagleEye.app/Contents/MacOS/eagleeye-mcp`
- **Token-Efficient by Default**: returns metadata + OCR only unless the agent opts into receiving raw PNG/JPEG image bytes.
- **Zero External Dependencies**: pure Swift + Apple system frameworks.

---

## Architecture

```text
┌─────────────────────────┐      HTTP POST /mcp       ┌───────────────────────────────────┐
│   Local AI Agent        │ ────────────────────────► │  EagleEye.app (macOS Menu Bar)    │
│   (HTTP MCP client)     │   http://127.0.0.1:47821  │                                   │
└─────────────────────────┘                           │  • Screen Recording permission    │
                                                      │  • Drag-to-select region overlay  │
┌─────────────────────────┐   stdio   ┌────────────┐  │  • ScreenCaptureKit capture       │
│   Local AI Agent        │ ────────► │eagleeye-mcp│─►│  • Apple Vision on-device OCR     │
│   (stdio MCP client)    │ ◄──────── │  (bridge)  │  │  • Bounded frame ring buffer      │
└─────────────────────────┘           └────────────┘  └───────────────────────────────────┘
```

Keeping capture and permissions inside a single signed `.app` bundle means macOS Screen Recording permission belongs to **EagleEye** instead of every terminal, IDE, or agent runtime.

---

## Requirements

- **macOS 14.0 (Sonoma)** or newer (uses `ScreenCaptureKit` `SCScreenshotManager`, `Vision`, and SwiftUI `MenuBarExtra`)
- **Swift 6.0+** (Xcode or Xcode Command Line Tools)

---

## Quick Start

### 1. Build & Package

```bash
git clone https://github.com/aminkh17/screenvisionmcp.git
cd screenvisionmcp
chmod +x scripts/build-app.sh
./scripts/build-app.sh
```

This compiles both `EagleEyeApp` and `eagleeye-mcp` in release mode, packages them into `dist/EagleEye.app`, and ad-hoc signs the bundle.

### 2. Launch & Grant Permission

```bash
open dist/EagleEye.app
```

Click the **eye icon** in the macOS menu bar:

1. Click **Grant…** to allow **Screen Recording** permission in *System Settings → Privacy & Security → Screen Recording*.
2. *(Optional, for mouse & keyboard control)* Click **Grant…** next to **Accessibility** in *System Settings → Privacy & Security → Accessibility*. You can toggle **Allow Mouse & Keyboard Control** on/off anytime from the menu bar.
3. Click **Select Region…** and drag over the area of your screen you want AI agents to observe (`Esc` to cancel).
4. *(Optional)* Start the rolling ring buffer if you want continuous background capture of that region.

---

## Connecting Local AI Agents

### Option A: Local HTTP MCP

Works with any MCP client supporting Streamable HTTP:

```json
{
  "mcpServers": {
    "eagleeye": {
      "url": "http://127.0.0.1:47821/mcp"
    }
  }
}
```

### Option B: Stdio MCP Bridge (`eagleeye-mcp`)

Works with Claude Desktop, Cursor, and other stdio MCP clients. Replace `/path/to/eagleeye` with your clone location (or `/Applications` if you moved `EagleEye.app` there):

```json
{
  "mcpServers": {
    "eagleeye": {
      "command": "/path/to/eagleeye/dist/EagleEye.app/Contents/MacOS/eagleeye-mcp",
      "args": ["--launch"]
    }
  }
}
```

Passing `--launch` automatically opens `EagleEye.app` if it is not already running.

### Configuration via Environment Variables

| Variable | Default | Description |
| --- | --- | --- |
| `EAGLEEYE_PORT` | `47821` | Port for the local HTTP MCP server and stdio bridge |
| `EAGLEEYE_URL` | `http://127.0.0.1:<port>` | Full base URL override for the `eagleeye-mcp` stdio bridge |

---

## MCP Reference

Supported protocol versions: `2025-03-26`, `2024-11-05`.

### Tools

| Tool | Description |
| --- | --- |
| `get_status` | Permission state, selected region, recording state, displays, and MCP endpoint |
| `list_displays` | Connected displays with `display_id`, bounds, pixel dimensions, and scale factor |
| `list_windows` | Open application windows (`window_id`, `title`, `app_name`, `bounds`, `is_on_screen`) with optional `app_filter`, `on_screen_only`, `include_untitled` |
| `set_window` | Select a specific window by `window_id` for occluded-safe capture (works even when covered by other windows) |
| `set_region` | Programmatically set the capture region (`x`, `y`, `width`, `height`, optional `display_id`) |
| `capture_region` | On-demand capture of the active region or window (or one-off `window_id` / `region` override), returning metadata (OCR) + optional image |
| `start_recording` | Start rolling ring-buffer recording (`fps` 0.1–5.0, `max_frames` 1–300, `run_ocr`, `languages`) |
| `stop_recording` | Stop recording and return session summary (`duration_seconds`, `recording_state`) |
| `get_recorded_frames` | Query buffered frames (`limit`, `since_capture_id`, `only_changed`, `include_images`, `image_format`, `include_ocr_blocks`) |
| `clear_buffer` | Clear all frames stored in the rolling ring buffer |
| `mouse_action` | Send mouse actions (`move`, `click`, `double_click`, `right_click`, `middle_click`, `mouse_down`, `mouse_up`, `drag`, `scroll`) with `coordinate_space` (`region`, `normalized`, `pixel`, `screen`), optional `modifiers`, `clicks`, and `restore_position` |
| `keyboard_action` | Send keyboard actions (`type` Unicode text, `key`, `hotkey` like `cmd+shift+p`, `key_down`, `key_up`) with optional `modifiers`, `delay_ms`, and `repeat` |

### Resources

| URI | Description |
| --- | --- |
| `eagleeye://status` | Current permission, selected region, recording state, and display metadata (JSON) |
| `eagleeye://latest/metadata` | Metadata and OCR text from the most recent captured frame (JSON) |

### Two-Section Response Example (`capture_region`)

By default (`include_image: false`), EagleEye returns **1 content block** containing JSON metadata with OCR text. When `include_image: true`, it returns **2 content blocks**:

1. **`text` content block** (metadata section):

```json
{
  "image_attached": true,
  "metadata": {
    "capture_id": "cap_1_a1b2c3d4",
    "timestamp": "2026-12-22T00:25:00.123Z",
    "source": "on_demand",
    "region": {
      "display_id": 1,
      "rect": { "x": 120, "y": 80, "width": 640, "height": 400 },
      "scale_factor": 2.0
    },
    "ocr": {
      "text": "Build succeeded",
      "average_confidence": 0.98,
      "block_count": 1,
      "languages": ["en-US"],
      "duration_ms": 42.1
    },
    "image_info": {
      "width": 1280,
      "height": 800,
      "mime_type": "image/png",
      "byte_size": 104320,
      "included": true
    },
    "change_ratio": 0.1425,
    "recording_state": {
      "is_recording": false,
      "fps": 1.0,
      "buffer_count": 1,
      "buffer_capacity": 60,
      "frames_captured_in_session": 0
    }
  }
}
```

2. **`image` content block** (only when `include_image: true` / `include_images: true`):

```json
{
  "type": "image",
  "mimeType": "image/png",
  "data": "<base64-encoded image bytes>"
}
```

---

## Development & Testing

```bash
swift build
swift test
```

The test suite covers ring-buffer bounds/filtering, change-ratio computation, live Vision OCR on rendered text, MCP `initialize`/`tools/list`, and two-section metadata vs. metadata+image response formatting.

### Project Structure

```text
eagleeye/
├── Package.swift
├── Config/
│   └── Info.plist
├── scripts/
│   └── build-app.sh
├── Sources/
│   ├── EagleEyeCore/         # Capture, OCR, ring buffer, MCP protocol & local HTTP server
│   ├── EagleEyeApp/          # SwiftUI/AppKit menu bar app & region selection overlay
│   └── EagleEyeMCPBridge/    # Stdio MCP proxy CLI (`eagleeye-mcp`)
└── Tests/
    └── EagleEyeCoreTests/
```

---

## Privacy & Security

- **Localhost only**: the HTTP MCP server binds strictly to `127.0.0.1`.
- **On-device processing**: screen capture and Vision OCR run locally on macOS; no data leaves your machine through EagleEye.
- **Explicit scope**: only the user-selected region is captured.
- **In-memory ring buffer**: recorded frames are kept in a bounded in-memory buffer and are not written to disk.
- **Re-signing note**: rebuilding `dist/EagleEye.app` changes its ad-hoc signature, so macOS may ask you to re-confirm Screen Recording permission after a rebuild.

---

## Roadmap

- Cross-platform OS adapters (Windows / Linux) sharing the same two-section MCP schema
- Configurable redaction / pause hotkey from the menu bar
- Optional bearer-token auth for local HTTP MCP
- Signed & notarized DMG releases / Homebrew cask

---

## Contributing

Contributions are welcome! Feel free to open an issue or submit a pull request.

1. Fork the repository and create a branch.
2. Run `swift test` and `./scripts/build-app.sh` to verify your changes.
3. Open a pull request describing the motivation and test results.

---

## License

This project is licensed under the [MIT License](LICENSE).
