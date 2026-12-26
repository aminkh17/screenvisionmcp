import Foundation
import CoreGraphics
import ImageIO

public final class MCPToolHandler: Sendable {
    private let controller: EagleEyeController

    public init(controller: EagleEyeController) {
        self.controller = controller
    }

    public func handleRawJSON(_ data: Data) async -> Data? {
        let decoder = JSONDecoder()
        guard let request = try? decoder.decode(JSONRPCRequest.self, from: data) else {
            let errResp = JSONRPCResponse(id: .null, error: .parseError)
            return try? JSONEncoder().encode(errResp)
        }
        guard let response = await handle(request: request) else {
            return nil
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return try? encoder.encode(response)
    }

    public func handle(request: JSONRPCRequest) async -> JSONRPCResponse? {
        if request.method == "notifications/initialized" || request.method == "notifications/cancelled" {
            return nil
        }
        if request.isNotification {
            return nil
        }

        let reqID = request.id ?? .null

        switch request.method {
        case "initialize":
            let requestedVersion = request.params?["protocolVersion"]?.stringValue
            let negotiated = (requestedVersion != nil && EagleEyeConfig.supportedProtocolVersions.contains(requestedVersion!))
                ? requestedVersion!
                : EagleEyeConfig.mcpProtocolVersion

            let result: JSONValue = .object([
                "protocolVersion": .string(negotiated),
                "capabilities": .object([
                    "tools": .object(["listChanged": .bool(false)]),
                    "resources": .object(["subscribe": .bool(false), "listChanged": .bool(false)])
                ]),
                "serverInfo": .object([
                    "name": .string(EagleEyeConfig.serverName),
                    "version": .string(EagleEyeConfig.serverVersion)
                ]),
                "instructions": .string(
                    "EagleEye observes a user-selected screen region or window on macOS and can send mouse/keyboard actions. Call `get_usage_guide` (or read resource `eagleeye://guide`) for best practices on low-latency, token-efficient usage (OCR-first with bounding boxes, JPEG fallback, window locking, ring-buffer diff monitoring, and keyboard-driven round-trip reduction). Responses are structured into two sections: 'metadata' (JSON with OCR text, optional bounding boxes, region/window info, timestamp, image_info, and recording state) and an optional image content block returned only when include_image/include_images is true."
                )
            ])
            return JSONRPCResponse(id: reqID, result: result)

        case "ping":
            return JSONRPCResponse(id: reqID, result: .object([:]))

        case "tools/list":
            return JSONRPCResponse(id: reqID, result: .object(["tools": .array(toolDefinitions())]))

        case "tools/call":
            guard let name = request.params?["name"]?.stringValue else {
                return JSONRPCResponse(id: reqID, error: .invalidParams)
            }
            let args = request.params?["arguments"]?.objectValue ?? [:]
            let toolResult = await callTool(name: name, arguments: args)
            return JSONRPCResponse(id: reqID, result: toolResult)

        case "resources/list":
            let resources: [JSONValue] = [
                .object([
                    "uri": .string("eagleeye://status"),
                    "name": .string("EagleEye Status"),
                    "description": .string("Current permission, selected region, recording state, and display metadata."),
                    "mimeType": .string("application/json")
                ]),
                .object([
                    "uri": .string("eagleeye://latest/metadata"),
                    "name": .string("Latest Capture Metadata"),
                    "description": .string("Metadata and OCR text from the most recent captured frame."),
                    "mimeType": .string("application/json")
                ]),
                .object([
                    "uri": .string("eagleeye://guide"),
                    "name": .string("EagleEye Agent Skill & Efficiency Guide"),
                    "description": .string("Best practices for fast, token-efficient EagleEye usage (OCR-first clicking, JPEG fallback, occluded window locking, ring-buffer diff monitoring, and keyboard-driven automation)."),
                    "mimeType": .string("text/markdown")
                ])
            ]
            return JSONRPCResponse(id: reqID, result: .object(["resources": .array(resources)]))

        case "resources/read":
            guard let uri = request.params?["uri"]?.stringValue else {
                return JSONRPCResponse(id: reqID, error: .invalidParams)
            }
            return await readResource(id: reqID, uri: uri)

        default:
            return JSONRPCResponse(id: reqID, error: .methodNotFound)
        }
    }

    private func readResource(id: JSONValue, uri: String) async -> JSONRPCResponse {
        switch uri {
        case "eagleeye://status":
            let status = await controller.getStatus()
            return JSONRPCResponse(id: id, result: .object([
                "contents": .array([
                    .object([
                        "uri": .string(uri),
                        "mimeType": .string("application/json"),
                        "text": .string(jsonString(status))
                    ])
                ])
            ]))

        case "eagleeye://latest/metadata":
            let latest = await controller.buffer.latest
            let payload: String
            if let latest {
                payload = jsonString(["metadata": latest.metadata])
            } else {
                payload = #"{"metadata": null, "note": "No frames captured yet."}"#
            }
            return JSONRPCResponse(id: id, result: .object([
                "contents": .array([
                    .object([
                        "uri": .string(uri),
                        "mimeType": .string("application/json"),
                        "text": .string(payload)
                    ])
                ])
            ]))

        case "eagleeye://guide":
            return JSONRPCResponse(id: id, result: .object([
                "contents": .array([
                    .object([
                        "uri": .string(uri),
                        "mimeType": .string("text/markdown"),
                        "text": .string(EagleEyeUsageGuide.render(topic: .all))
                    ])
                ])
            ]))

        default:
            return JSONRPCResponse(id: id, error: JSONRPCError(code: -32002, message: "Resource not found: \(uri)"))
        }
    }

    private func callTool(name: String, arguments: [String: JSONValue]) async -> JSONValue {
        do {
            switch name {
            case "get_status":
                let status = await controller.getStatus()
                return okText(jsonString(status))

            case "get_usage_guide":
                let topicStr = arguments["topic"]?.stringValue?.lowercased() ?? "all"
                guard let topic = UsageGuideTopic(rawValue: topicStr) else {
                    throw EagleEyeError.invalidArgument(
                        "topic must be one of: \(UsageGuideTopic.allCases.map(\.rawValue).joined(separator: ", "))."
                    )
                }
                return okText(EagleEyeUsageGuide.render(topic: topic))

            case "list_displays":
                let displays = try await controller.listDisplays()
                return okText(jsonString(["displays": displays]))

            case "list_windows":
                let onScreenOnly = arguments["on_screen_only"]?.boolValue ?? true
                let includeUntitled = arguments["include_untitled"]?.boolValue ?? false
                let appFilter = arguments["app_filter"]?.stringValue
                let windows = try await controller.listWindows(
                    onScreenOnly: onScreenOnly,
                    includeUntitled: includeUntitled,
                    appFilter: appFilter
                )
                return okText(jsonString(["windows": windows]))

            case "set_window":
                guard let winIDInt = arguments["window_id"]?.intValue, winIDInt > 0 else {
                    throw EagleEyeError.invalidArgument("window_id is required and must be a positive integer.")
                }
                let winID = UInt32(winIDInt)
                let windows = try await controller.listWindows(onScreenOnly: false, includeUntitled: true)
                guard let target = windows.first(where: { $0.windowID == winID }) else {
                    throw EagleEyeError.windowNotFound(winID)
                }
                await controller.setWindow(target)
                return okText(jsonString(["selected_window": target]))

            case "set_region":
                guard let x = arguments["x"]?.doubleValue,
                      let y = arguments["y"]?.doubleValue,
                      let width = arguments["width"]?.doubleValue,
                      let height = arguments["height"]?.doubleValue else {
                    throw EagleEyeError.invalidArgument("x, y, width, and height are required numbers.")
                }
                let displays = (try? await controller.listDisplays()) ?? []
                let requestedDisplayID = arguments["display_id"]?.intValue.map { UInt32($0) }
                let targetDisplayID = requestedDisplayID ?? displays.first(where: { $0.isPrimary })?.id ?? CGMainDisplayID()
                let scale = displays.first(where: { $0.id == targetDisplayID })?.scaleFactor ?? 2.0
                let region = CaptureRegion(
                    displayID: targetDisplayID,
                    rect: ScreenRect(x: x, y: y, width: width, height: height),
                    scaleFactor: scale
                )
                try await controller.setRegion(region)
                return okText(jsonString(["selected_region": region]))

            case "capture_region":
                let includeImage = arguments["include_image"]?.boolValue ?? false
                let includeOCR = arguments["include_ocr"]?.boolValue ?? true
                let includeOCRBlocks = arguments["include_ocr_blocks"]?.boolValue ?? false
                let formatStr = arguments["image_format"]?.stringValue?.lowercased() ?? "png"
                let format = ImageFormat(rawValue: formatStr) ?? .png
                let languages = arguments["languages"]?.arrayValue?.compactMap(\.stringValue) ?? ["en-US"]
                let storeInBuffer = arguments["store_in_buffer"]?.boolValue ?? true

                let overrideWindowID = arguments["window_id"]?.intValue.flatMap { $0 > 0 ? UInt32($0) : nil }

                var overrideRegion: CaptureRegion? = nil
                if let regObj = arguments["region"]?.objectValue,
                   let x = regObj["x"]?.doubleValue,
                   let y = regObj["y"]?.doubleValue,
                   let width = regObj["width"]?.doubleValue,
                   let height = regObj["height"]?.doubleValue {
                    let displays = (try? await controller.listDisplays()) ?? []
                    let targetDisplayID = regObj["display_id"]?.intValue.map { UInt32($0) }
                        ?? displays.first(where: { $0.isPrimary })?.id
                        ?? CGMainDisplayID()
                    let scale = displays.first(where: { $0.id == targetDisplayID })?.scaleFactor ?? 2.0
                    overrideRegion = CaptureRegion(
                        displayID: targetDisplayID,
                        rect: ScreenRect(x: x, y: y, width: width, height: height),
                        scaleFactor: scale
                    )
                }

                let frame = try await controller.captureOnce(
                    overrideRegion: overrideRegion,
                    overrideWindowID: overrideWindowID,
                    runOCR: includeOCR,
                    languages: languages,
                    storeInBuffer: storeInBuffer,
                    source: "on_demand"
                )

                return buildTwoSectionResponse(
                    frame: frame,
                    includeImage: includeImage,
                    includeOCRBlocks: includeOCRBlocks,
                    imageFormat: format
                )

            case "start_recording":
                let fps = arguments["fps"]?.doubleValue ?? EagleEyeConfig.defaultRecordingFPS
                let maxFrames = arguments["max_frames"]?.intValue ?? EagleEyeConfig.defaultBufferCapacity
                let runOCR = arguments["run_ocr"]?.boolValue ?? true
                let languages = arguments["languages"]?.arrayValue?.compactMap(\.stringValue) ?? ["en-US"]
                let state = try await controller.startRecording(
                    fps: fps,
                    maxFrames: maxFrames,
                    runOCR: runOCR,
                    languages: languages
                )
                return okText(jsonString(["recording_state": state]))

            case "stop_recording":
                let result = await controller.stopRecording()
                let payload: JSONValue = .object([
                    "recording_state": try JSONValue.fromEncodable(result.recording),
                    "duration_seconds": .number(result.durationSeconds)
                ])
                return okText(payload.toPrettyJSONString())

            case "get_recorded_frames":
                let limit = arguments["limit"]?.intValue ?? 10
                let sinceID = arguments["since_capture_id"]?.stringValue
                let onlyChanged = arguments["only_changed"]?.boolValue ?? false
                let includeImages = arguments["include_images"]?.boolValue ?? false
                let includeOCRBlocks = arguments["include_ocr_blocks"]?.boolValue ?? false
                let formatStr = arguments["image_format"]?.stringValue?.lowercased() ?? "png"
                let format = ImageFormat(rawValue: formatStr) ?? .png

                let frames = await controller.getRecordedFrames(
                    limit: limit,
                    sinceCaptureID: sinceID,
                    onlyChanged: onlyChanged
                )
                let recordingState = await controller.currentRecordingState()

                return buildBatchTwoSectionResponse(
                    frames: frames,
                    recordingState: recordingState,
                    includeImages: includeImages,
                    includeOCRBlocks: includeOCRBlocks,
                    imageFormat: format
                )

            case "clear_buffer":
                await controller.clearBuffer()
                let state = await controller.currentRecordingState()
                let payload: JSONValue = .object([
                    "cleared": .bool(true),
                    "recording_state": try JSONValue.fromEncodable(state)
                ])
                return okText(payload.toPrettyJSONString())

            case "mouse_action":
                guard let actionStr = arguments["action"]?.stringValue,
                      let action = MouseActionType(rawValue: actionStr.lowercased()) else {
                    throw EagleEyeError.invalidArgument(
                        "action is required and must be one of: \(MouseActionType.allCases.map(\.rawValue).joined(separator: ", "))."
                    )
                }
                let spaceStr = arguments["coordinate_space"]?.stringValue?.lowercased() ?? "region"
                guard let space = MouseCoordinateSpace(rawValue: spaceStr) else {
                    throw EagleEyeError.invalidArgument("coordinate_space must be one of: region, normalized, pixel, screen.")
                }
                let buttonStr = arguments["button"]?.stringValue?.lowercased() ?? "left"
                guard let button = MouseButtonType(rawValue: buttonStr) else {
                    throw EagleEyeError.invalidArgument("button must be one of: left, right, center.")
                }
                let modifiers: [MouseModifier] = (arguments["modifiers"]?.arrayValue ?? []).compactMap {
                    guard let s = $0.stringValue?.lowercased() else { return nil }
                    return MouseModifier(rawValue: s)
                }

                let req = MouseActionRequest(
                    action: action,
                    x: arguments["x"]?.doubleValue,
                    y: arguments["y"]?.doubleValue,
                    toX: arguments["to_x"]?.doubleValue,
                    toY: arguments["to_y"]?.doubleValue,
                    coordinateSpace: space,
                    button: button,
                    clicks: arguments["clicks"]?.intValue ?? 1,
                    deltaX: arguments["delta_x"]?.doubleValue ?? 0,
                    deltaY: arguments["delta_y"]?.doubleValue ?? 0,
                    scrollUnit: arguments["scroll_unit"]?.stringValue ?? "line",
                    steps: arguments["steps"]?.intValue ?? 10,
                    durationMs: arguments["duration_ms"]?.intValue ?? 150,
                    modifiers: modifiers,
                    restorePosition: arguments["restore_position"]?.boolValue ?? false
                )

                let result = try await controller.performMouseAction(req)
                return okText(jsonString(result))

            case "keyboard_action":
                guard let actionStr = arguments["action"]?.stringValue,
                      let action = KeyboardActionType(rawValue: actionStr.lowercased()) else {
                    throw EagleEyeError.invalidArgument(
                        "action is required and must be one of: \(KeyboardActionType.allCases.map(\.rawValue).joined(separator: ", "))."
                    )
                }
                let modifiers: [MouseModifier] = (arguments["modifiers"]?.arrayValue ?? []).compactMap {
                    guard let s = $0.stringValue else { return nil }
                    return KeyboardControlService.parseModifier(s)
                }
                let req = KeyboardActionRequest(
                    action: action,
                    text: arguments["text"]?.stringValue,
                    key: arguments["key"]?.stringValue,
                    modifiers: modifiers,
                    delayMs: arguments["delay_ms"]?.intValue ?? 0,
                    repeatCount: arguments["repeat"]?.intValue ?? 1
                )
                let result = try await controller.performKeyboardAction(req)
                return okText(jsonString(result))

            default:
                return errorResult("Unknown tool: \(name)")
            }
        } catch {
            return errorResult(error.localizedDescription)
        }
    }

    private func buildTwoSectionResponse(
        frame: CapturedFrame,
        includeImage: Bool,
        includeOCRBlocks: Bool,
        imageFormat: ImageFormat
    ) -> JSONValue {
        var meta = frame.metadata.with(includeImage: includeImage, includeOCRBlocks: includeOCRBlocks)
        var imageBlock: JSONValue? = nil

        if includeImage {
            let encoded = prepareImage(frame: frame, format: imageFormat)
            meta.imageInfo.mimeType = encoded.mimeType
            meta.imageInfo.byteSize = encoded.data.count
            meta.imageInfo.included = true
            imageBlock = MCPContentBlock.image(data: encoded.data, mimeType: encoded.mimeType)
        }

        struct SinglePayload: Encodable {
            let metadata: CaptureMetadata
            let imageAttached: Bool

            enum CodingKeys: String, CodingKey {
                case metadata
                case imageAttached = "image_attached"
            }
        }

        var content: [JSONValue] = [
            MCPContentBlock.text(jsonString(SinglePayload(metadata: meta, imageAttached: imageBlock != nil)))
        ]
        if let imageBlock {
            content.append(imageBlock)
        }

        return .object([
            "content": .array(content),
            "isError": .bool(false)
        ])
    }

    private func buildBatchTwoSectionResponse(
        frames: [CapturedFrame],
        recordingState: RecordingState,
        includeImages: Bool,
        includeOCRBlocks: Bool,
        imageFormat: ImageFormat
    ) -> JSONValue {
        var metadataList: [CaptureMetadata] = []
        var imageBlocks: [JSONValue] = []

        for frame in frames {
            var meta = frame.metadata.with(includeImage: includeImages, includeOCRBlocks: includeOCRBlocks, recordingState: nil)
            if includeImages {
                let encoded = prepareImage(frame: frame, format: imageFormat)
                meta.imageInfo.mimeType = encoded.mimeType
                meta.imageInfo.byteSize = encoded.data.count
                meta.imageInfo.included = true
                imageBlocks.append(MCPContentBlock.image(data: encoded.data, mimeType: encoded.mimeType))
            }
            metadataList.append(meta)
        }

        struct BatchPayload: Encodable {
            let metadata: BatchMetadataSection
            let imagesAttachedCount: Int

            enum CodingKeys: String, CodingKey {
                case metadata
                case imagesAttachedCount = "images_attached_count"
            }
        }

        struct BatchMetadataSection: Encodable {
            let count: Int
            let recordingState: RecordingState
            let frames: [CaptureMetadata]

            enum CodingKeys: String, CodingKey {
                case count
                case recordingState = "recording_state"
                case frames
            }
        }

        let payload = BatchPayload(
            metadata: BatchMetadataSection(
                count: metadataList.count,
                recordingState: recordingState,
                frames: metadataList
            ),
            imagesAttachedCount: imageBlocks.count
        )

        var content: [JSONValue] = [MCPContentBlock.text(jsonString(payload))]
        content.append(contentsOf: imageBlocks)

        return .object([
            "content": .array(content),
            "isError": .bool(false)
        ])
    }

    private func prepareImage(frame: CapturedFrame, format: ImageFormat) -> (data: Data, mimeType: String) {
        if format == .jpeg {
            if let existing = frame.jpegData {
                return (existing, ImageFormat.jpeg.mimeType)
            }
            if let cgSource = CGImageSourceCreateWithData(frame.pngData as CFData, nil),
               let cgImage = CGImageSourceCreateImageAtIndex(cgSource, 0, nil),
               let jpeg = try? ScreenCaptureService.encodeJPEG(cgImage) {
                return (jpeg, ImageFormat.jpeg.mimeType)
            }
        }
        return (frame.pngData, ImageFormat.png.mimeType)
    }

    private func okText(_ text: String) -> JSONValue {
        .object([
            "content": .array([MCPContentBlock.text(text)]),
            "isError": .bool(false)
        ])
    }

    private func errorResult(_ message: String) -> JSONValue {
        .object([
            "content": .array([MCPContentBlock.text(jsonString(["error": message]))]),
            "isError": .bool(true)
        ])
    }

    private func toolDefinitions() -> [JSONValue] {
        [
            .object([
                "name": .string("get_status"),
                "description": .string("Get EagleEye status including screen recording permission, selected region, recording state, MCP endpoint, and connected displays."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([:])
                ])
            ]),
            .object([
                "name": .string("get_usage_guide"),
                "description": .string("Return the EagleEye agent skill & efficiency guide: how to minimize latency, tokens, and LLM round-trips (OCR+bounding boxes before images, JPEG fallback, window locking, ring-buffer diff monitoring, exact OCR-to-click coordinate math, and keyboard/CLI-bridge patterns). Call this once before starting a GUI automation session."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([
                        "topic": .object([
                            "type": .string("string"),
                            "enum": .array(UsageGuideTopic.allCases.map { .string($0.rawValue) }),
                            "default": .string("all"),
                            "description": .string("Section to return: 'all', 'performance', 'coordinates', 'automation', or 'workflows'.")
                        ])
                    ])
                ])
            ]),
            .object([
                "name": .string("list_displays"),
                "description": .string("List connected macOS displays with ID, bounds, pixel dimensions, and scale factor."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([:])
                ])
            ]),
            .object([
                "name": .string("list_windows"),
                "description": .string("List open application windows (window_id, title, app_name, bounds, is_on_screen) so you can capture a specific window even when covered by other windows."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([
                        "on_screen_only": .object(["type": .string("boolean"), "default": .bool(true), "description": .string("Set false to include windows on other Spaces or hidden.")]),
                        "include_untitled": .object(["type": .string("boolean"), "default": .bool(false), "description": .string("Include windows with empty titles.")]),
                        "app_filter": .object(["type": .string("string"), "description": .string("Optional case-insensitive filter matching app name, bundle ID, or window title.")])
                    ])
                ])
            ]),
            .object([
                "name": .string("set_window"),
                "description": .string("Select a specific window for occluded-safe capture via ScreenCaptureKit. Works even when covered by other windows."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "required": .array([.string("window_id")]),
                    "properties": .object([
                        "window_id": .object(["type": .string("integer"), "description": .string("Window ID from list_windows.")])
                    ])
                ])
            ]),
            .object([
                "name": .string("set_region"),
                "description": .string("Set the screen region to observe (in display-local point coordinates). Users can also select a region visually from the EagleEye menu bar app."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "required": .array([.string("x"), .string("y"), .string("width"), .string("height")]),
                    "properties": .object([
                        "x": .object(["type": .string("number"), "description": .string("Left X offset relative to the display origin (points).")]),
                        "y": .object(["type": .string("number"), "description": .string("Top Y offset relative to the display origin (points).")]),
                        "width": .object(["type": .string("number"), "description": .string("Region width (points).")]),
                        "height": .object(["type": .string("number"), "description": .string("Region height (points).")]),
                        "display_id": .object(["type": .string("integer"), "description": .string("Optional CGDirectDisplayID. Defaults to primary display.")])
                    ])
                ])
            ]),
            .object([
                "name": .string("capture_region"),
                "description": .string("Capture the selected screen region on demand. Always returns Section 1 (metadata JSON with OCR text and capture details). Returns Section 2 (base64 image content block) only when include_image is true."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([
                        "include_image": .object(["type": .string("boolean"), "default": .bool(false), "description": .string("Attach the captured image as an MCP image content block.")]),
                        "image_format": .object(["type": .string("string"), "enum": .array([.string("png"), .string("jpeg")]), "default": .string("png")]),
                        "include_ocr": .object(["type": .string("boolean"), "default": .bool(true), "description": .string("Run on-device macOS Vision OCR on the captured region.")]),
                        "include_ocr_blocks": .object(["type": .string("boolean"), "default": .bool(false), "description": .string("Include per-line OCR bounding boxes and confidences in metadata.")]),
                        "languages": .object(["type": .string("array"), "items": .object(["type": .string("string")]), "description": .string("Optional BCP-47 OCR language hints (default: ['en-US']).")]),
                        "store_in_buffer": .object(["type": .string("boolean"), "default": .bool(true), "description": .string("Append this capture to the rolling ring buffer.")]),
                        "window_id": .object(["type": .string("integer"), "description": .string("Optional one-off window_id override (works even if covered by other windows).")]),
                        "region": .object([
                            "type": .string("object"),
                            "description": .string("Optional one-off region override."),
                            "properties": .object([
                                "x": .object(["type": .string("number")]),
                                "y": .object(["type": .string("number")]),
                                "width": .object(["type": .string("number")]),
                                "height": .object(["type": .string("number")]),
                                "display_id": .object(["type": .string("integer")])
                            ])
                        ])
                    ])
                ])
            ]),
            .object([
                "name": .string("start_recording"),
                "description": .string("Start continuous rolling ring-buffer recording of the selected screen region."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([
                        "fps": .object(["type": .string("number"), "default": .number(1.0), "description": .string("Capture rate in frames per second (0.1 to 5.0).")]),
                        "max_frames": .object(["type": .string("integer"), "default": .integer(60), "description": .string("Maximum frames retained in the rolling ring buffer (1 to 300).")]),
                        "run_ocr": .object(["type": .string("boolean"), "default": .bool(true), "description": .string("Run Vision OCR on each recorded frame.")]),
                        "languages": .object(["type": .string("array"), "items": .object(["type": .string("string")])])
                    ])
                ])
            ]),
            .object([
                "name": .string("stop_recording"),
                "description": .string("Stop rolling ring-buffer recording and return session summary."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([:])
                ])
            ]),
            .object([
                "name": .string("get_recorded_frames"),
                "description": .string("Fetch captured frames from the rolling ring buffer. Always returns Section 1 (metadata JSON with OCR text for each frame). Optionally attaches Section 2 (image content blocks in matching chronological order) when include_images is true."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([
                        "limit": .object(["type": .string("integer"), "default": .integer(10), "description": .string("Maximum number of most recent frames to return.")]),
                        "since_capture_id": .object(["type": .string("string"), "description": .string("Return only frames captured after this capture_id.")]),
                        "only_changed": .object(["type": .string("boolean"), "default": .bool(false), "description": .string("Skip frames with minimal visual change (change_ratio < 0.01).")]),
                        "include_images": .object(["type": .string("boolean"), "default": .bool(false), "description": .string("Attach image content blocks for each returned frame.")]),
                        "image_format": .object(["type": .string("string"), "enum": .array([.string("png"), .string("jpeg")]), "default": .string("png")]),
                        "include_ocr_blocks": .object(["type": .string("boolean"), "default": .bool(false)])
                    ])
                ])
            ]),
            .object([
                "name": .string("clear_buffer"),
                "description": .string("Clear all frames currently stored in the rolling ring buffer."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "properties": .object([:])
                ])
            ]),
            .object([
                "name": .string("mouse_action"),
                "description": .string("Send mouse actions (move, click, double_click, right_click, middle_click, mouse_down, mouse_up, drag, scroll). Requires macOS Accessibility permission and 'Allow Mouse Control' enabled in EagleEye. Defaults to coordinates relative to the selected region's top-left corner."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "required": .array([.string("action")]),
                    "properties": .object([
                        "action": .object([
                            "type": .string("string"),
                            "enum": .array(MouseActionType.allCases.map { .string($0.rawValue) }),
                            "description": .string("Mouse action to perform.")
                        ]),
                        "x": .object(["type": .string("number"), "description": .string("X coordinate (required except for scroll at current cursor).")]),
                        "y": .object(["type": .string("number"), "description": .string("Y coordinate (required except for scroll at current cursor).")]),
                        "to_x": .object(["type": .string("number"), "description": .string("Target X coordinate for drag.")]),
                        "to_y": .object(["type": .string("number"), "description": .string("Target Y coordinate for drag.")]),
                        "coordinate_space": .object([
                            "type": .string("string"),
                            "enum": .array([.string("region"), .string("normalized"), .string("pixel"), .string("screen")]),
                            "default": .string("region"),
                            "description": .string("Coordinate frame: region (points in selected region), normalized (0..1), pixel (image pixels), or screen (global Quartz points).")
                        ]),
                        "button": .object([
                            "type": .string("string"),
                            "enum": .array([.string("left"), .string("right"), .string("center")]),
                            "default": .string("left")
                        ]),
                        "clicks": .object(["type": .string("integer"), "default": .integer(1), "description": .string("Click count for click action (1-3).")]),
                        "delta_x": .object(["type": .string("number"), "default": .number(0), "description": .string("Horizontal scroll amount.")]),
                        "delta_y": .object(["type": .string("number"), "default": .number(0), "description": .string("Vertical scroll amount (negative scrolls down).")]),
                        "scroll_unit": .object([
                            "type": .string("string"),
                            "enum": .array([.string("line"), .string("pixel")]),
                            "default": .string("line")
                        ]),
                        "steps": .object(["type": .string("integer"), "default": .integer(10), "description": .string("Intermediate drag steps (1-60).")]),
                        "duration_ms": .object(["type": .string("integer"), "default": .integer(150), "description": .string("Drag duration in milliseconds (0-5000).")]),
                        "modifiers": .object([
                            "type": .string("array"),
                            "items": .object(["type": .string("string"), "enum": .array([.string("command"), .string("shift"), .string("option"), .string("control")])]),
                            "description": .string("Optional modifier keys held during the mouse action.")
                        ]),
                        "restore_position": .object(["type": .string("boolean"), "default": .bool(false), "description": .string("Restore cursor to its previous position after the action.")])
                    ])
                ])
            ]),
            .object([
                "name": .string("keyboard_action"),
                "description": .string("Send keyboard actions (type Unicode text, press named keys, hotkeys like 'cmd+shift+p', key_down, key_up). Requires macOS Accessibility permission and input control enabled in EagleEye."),
                "inputSchema": .object([
                    "type": .string("object"),
                    "required": .array([.string("action")]),
                    "properties": .object([
                        "action": .object([
                            "type": .string("string"),
                            "enum": .array(KeyboardActionType.allCases.map { .string($0.rawValue) }),
                            "description": .string("Keyboard action to perform.")
                        ]),
                        "text": .object(["type": .string("string"), "description": .string("Text to type for action 'type' (supports Unicode).")]),
                        "key": .object(["type": .string("string"), "description": .string("Key name (e.g. return, tab, escape, space, delete, left, up, f5, a) or combo (e.g. cmd+c, cmd+shift+p).")]),
                        "modifiers": .object([
                            "type": .string("array"),
                            "items": .object(["type": .string("string"), "enum": .array([.string("command"), .string("shift"), .string("option"), .string("control")])]),
                            "description": .string("Optional modifier keys held during key/hotkey actions.")
                        ]),
                        "delay_ms": .object(["type": .string("integer"), "default": .integer(0), "description": .string("Optional delay in milliseconds between characters/repeats (0-500).")]),
                        "repeat": .object(["type": .string("integer"), "default": .integer(1), "description": .string("Repeat count for key/hotkey actions (1-50).")])
                    ])
                ])
            ])
        ]
    }
}
