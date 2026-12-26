<p align="center">
  <img src="Assets/eagleeye-icon-1024.png" width="112" height="112" alt="EagleEye App Icon" />
</p>

# EagleEye (Screen Vision MCP) [macOS & Windows]

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: macOS 14+ | Windows 10/11](https://img.shields.io/badge/Platform-macOS%2014%2B%20%7C%20Windows%2010%2F11-lightgrey.svg)](#requirements)
[![Swift 6 | Rust](https://img.shields.io/badge/Swift%206%20%7C%20Rust-orange.svg)](#requirements)
[![MCP](https://img.shields.io/badge/MCP-2025--03--26%20%7C%202024--11--05-green.svg)](#mcp-reference)

**EagleEye** is a lightweight, privacy-first **macOS menu bar / Windows system tray app** and local **Model Context Protocol (MCP)** server that lets you share a specific region or window of your screen with local AI agents.

Instead of blindly dumping full-screen screenshots into an agent's context window, EagleEye delivers captured data in **two clean sections**:

1. **Metadata** (`text` JSON content block): capture ID, timestamp, region/window coordinates, image dimensions/size, visual change ratio, recording state, and on-device OCR (**Apple Vision** on macOS, **Windows WinRT `Windows.Media.Ocr`** on Windows — `ocr.text`, average confidence, duration, and optional per-line bounding boxes).
2. **Image** (optional base64 `image` content block): attached **only** when the agent explicitly asks for it (`include_image: true` / `include_images: true`).

Everything runs **100% locally** on `127.0.0.1` with zero cloud dependencies.

---

## Features

- **Native Desktop Apps**:
  - **macOS** (Swift 6): `EagleEye.app` menu bar app (`SwiftUI`, `AppKit`, `ScreenCaptureKit`, `Vision`, `CGEvent`)
  - **Windows** (Rust, in [`windows/`](windows/)): `eagleeye.exe` Win32 system tray app (`PrintWindow`, `BitBlt`, `Windows.Media.Ocr.OcrEngine`, `SendInput`)
- **Explicit Region or Window Selection**:
  - **Drag-to-select region** overlay across multiple displays (`Esc` to cancel)
  - **Occluded-safe window capture** (`Select Window…` / `list_windows` / `set_window`): uses `SCContentFilter(desktopIndependentWindow:)` on macOS and `PrintWindow(PW_RENDERFULLCONTENT)` on Windows so captures keep working **even when the target window is covered by other windows**
- **Two Capture Modes**:
  - **On-demand snapshots** (`capture_region`)
  - **Continuous rolling ring-buffer recording** (`start_recording` / `stop_recording` / `get_recorded_frames`) with visual change detection (`change_ratio`).
- **On-Device OCR**: fast, private text extraction via Apple's `Vision` framework (macOS) or `Windows.Media.Ocr.OcrEngine` (Windows) with configurable BCP-47 language hints.
- **Dual Local MCP Transports**:
  - **Streamable HTTP** on `http://127.0.0.1:47821/mcp` (health check: `GET /health`)
  - **Stdio Bridge** (`eagleeye-mcp` inside `EagleEye.app/Contents/MacOS/eagleeye-mcp` on macOS, or `eagleeye-mcp.exe` on Windows)
- **Token-Efficient by Default**: returns metadata + OCR only unless the agent opts into receiving raw PNG/JPEG image bytes.
- **Lightweight & Native**: zero cloud services, zero Electron/WebView overhead — pure Swift on macOS and pure Rust + Win32/WinRT on Windows.

---

## Architecture

```text
┌─────────────────────────┐      HTTP POST /mcp       ┌───────────────────────────────────────────┐
│   Local AI Agent        │ ────────────────────────► │  EagleEye.app (macOS) / eagleeye.exe (Win)│
│   (HTTP MCP client)     │   http://127.0.0.1:47821  │                                           │
└─────────────────────────┘                           │  • Tray / menu bar UI & permissions       │
                                                      │  • Drag-to-select region & window picker  │
┌─────────────────────────┐   stdio   ┌────────────┐  │  • Occluded-safe window capture           │
│   Local AI Agent        │ ────────► │eagleeye-mcp│─►│  • On-device OCR (Vision / WinRT Ocr)     │
│   (stdio MCP client)    │ ◄──────── │  (bridge)  │  │  • Rolling ring buffer + mouse/keyboard   │
└─────────────────────────┘           └────────────┘  └───────────────────────────────────────────┘
```

Keeping capture and permissions inside a single native desktop app means OS permissions belong cleanly to **EagleEye** instead of every terminal, IDE, or agent runtime.

---

## Requirements

### macOS (Swift)
- **macOS 14.0 (Sonoma)** or newer (`ScreenCaptureKit`, `Vision`, `MenuBarExtra`)
- **Swift 6.0+** (Xcode or Xcode Command Line Tools)

### Build from Source — Windows (Rust)
- **Windows 10 / 11** (Per-Monitor V2 DPI aware, WinRT `Windows.Media.Ocr`, `PrintWindow`)
- **Rust 1.80+** (`cargo`) + Windows OCR language pack installed (default on English Windows)

---

## Quick Start

### Download Prebuilt Binaries

Grab the latest release from [GitHub Releases](https://github.com/aminkh17/screenvisionmcp/releases/latest):

- **macOS (Apple Silicon & Intel)**: `EagleEye-<version>-macos-universal.zip` — unzip, move `EagleEye.app` to `/Applications`, and launch.
- **Windows (x64 / ARM64)**: `EagleEye-<version>-windows-x64.zip` or `EagleEye-<version>-windows-arm64.zip` — unzip and run `eagleeye.exe`.

### Build from Source — macOS

```bash
git clone https://github.com/aminkh17/screenvisionmcp.git
cd screenvisionmcp
chmod +x scripts/build-app.sh
./scripts/build-app.sh
open dist/EagleEye.app
```

Click the **eye icon** in the macOS menu bar:

1. Click **Grant…** to allow **Screen Recording** permission in *System Settings → Privacy & Security → Screen Recording*.
2. *(Optional, for mouse & keyboard control)* Click **Grant…** next to **Accessibility** in *System Settings → Privacy & Security → Accessibility*. You can toggle **Allow Mouse & Keyboard Control** on/off anytime from the menu bar.
3. Click **Select Region…** (drag to pick a region) or **Select Window…** (occluded-safe window capture).
4. *(Optional)* Start the rolling ring buffer if you want continuous background capture.

### Build from Source — Windows (Rust)

```powershell
git clone https://github.com/aminkh17/screenvisionmcp.git
cd screenvisionmcp\windows
.\scripts\build-windows.ps1
.\dist\eagleeye.exe
```

Right-click (or left-click) the **EagleEye icon** in the Windows system tray to:

1. Click **Select Region…** (translucent multi-monitor drag overlay, `Esc` / right-click to cancel) or pick any open window under **Select Window** (captures even when covered by other windows).
2. Toggle **Allow Mouse & Keyboard Control** on/off anytime.
3. Click **Copy MCP HTTP Config** to copy the client JSON snippet.

For stdio MCP clients on Windows, point `command` to `windows\dist\eagleeye-mcp.exe` with `"args": ["--launch"]`.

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
| `get_usage_guide` | Built-in agent skill & efficiency guide (`topic`: `all`, `performance`, `coordinates`, `automation`, `workflows`) teaching OCR-first clicking, JPEG fallback, window locking, ring-buffer diff monitoring, and keyboard-driven workflows |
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
| `eagleeye://guide` | Agent skill & efficiency guide (Markdown) |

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

### macOS (Swift)
```bash
swift build
swift test
```

### Build from Source — Windows (Rust)
```powershell
cd windows
cargo test --workspace
.\scripts\build-windows.ps1
```

Cross-compiling Windows x64 binaries from macOS (with `mingw-w64` installed):
```bash
cd windows
rustup target add x86_64-pc-windows-gnu
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  cargo build --release --workspace --target x86_64-pc-windows-gnu
```

The test suites cover ring-buffer bounds/filtering, change-ratio computation, coordinate spaces, hotkey parsing, live Vision OCR (macOS), HTTP MCP round-trip, and two-section metadata vs. metadata+image response formatting.

### Publishing a Release (GitHub Actions)

Pushing a version tag (`git tag v0.1.0 && git push origin v0.1.0`) triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which automatically builds and attaches:
- `EagleEye-<tag>-macos-universal.zip` (Apple Silicon + Intel)
- `EagleEye-<tag>-windows-x64.zip` & `EagleEye-<tag>-windows-arm64.zip`
- `SHA256SUMS.txt`

To enable **Apple Developer ID signing & notarization** in CI, configure these repository secrets:
- `APPLE_CERT_BASE64`, `APPLE_CERT_PASSWORD`, `APPLE_SIGNING_IDENTITY` (for Developer ID signing)
- `APPLE_ID`, `APPLE_APP_PASSWORD`, `APPLE_TEAM_ID` (optional, for `notarytool` notarization & stapling)

If those secrets are omitted, the workflow falls back cleanly to ad-hoc signing.

### Project Structure

```text
eagleeye/
├── Package.swift                 # macOS Swift package
├── Config/
│   └── Info.plist
├── scripts/
│   └── build-app.sh              # macOS .app bundler
├── Sources/                      # macOS Swift implementation
│   ├── EagleEyeCore/
│   ├── EagleEyeApp/
│   └── EagleEyeMCPBridge/
├── Tests/
│   └── EagleEyeCoreTests/
└── windows/                      # Windows Rust workspace
    ├── Cargo.toml
    ├── scripts/
    │   └── build-windows.ps1     # Windows release bundler
    └── crates/
        ├── eagleeye-core/        # Core MCP server, ring buffer, Win32 capture/input, WinRT OCR
        ├── eagleeye-app/         # Native Win32 system tray app & region overlay (eagleeye.exe)
        └── eagleeye-mcp/         # Stdio MCP proxy bridge (eagleeye-mcp.exe)
```

---

## Privacy & Security

- **Localhost only**: the HTTP MCP server binds strictly to `127.0.0.1`.
- **On-device processing**: screen capture and OCR (Apple Vision / Windows WinRT OCR) run locally; no data leaves your machine through EagleEye.
- **Explicit scope**: only the user-selected region or window is captured.
- **In-memory ring buffer**: recorded frames are kept in a bounded in-memory buffer and are not written to disk.
- **macOS re-signing note**: rebuilding `dist/EagleEye.app` changes its ad-hoc signature, so macOS may ask you to re-confirm Screen Recording / Accessibility permissions after a rebuild.

---

## Roadmap

- Linux adapter (Wayland / X11) sharing the same two-section MCP schema
- Configurable redaction / pause hotkey from the menu bar / system tray
- Optional bearer-token auth for local HTTP MCP
- Signed & notarized macOS DMG / Windows installer releases & Homebrew/Winget packages

---

## Contributing

Contributions are welcome! Feel free to open an issue or submit a pull request.

1. Fork the repository and create a branch.
2. Run `swift test` (macOS) and/or `cargo test --workspace` (Windows) to verify your changes.
3. Open a pull request describing the motivation and test results.

---

## License

This project is licensed under the [MIT License](LICENSE).
