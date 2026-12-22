import Foundation
import CoreGraphics

public enum EagleEyeConfig {
    public static let defaultPort: UInt16 = 47821
    public static let defaultHost: String = "127.0.0.1"
    public static let defaultBufferCapacity: Int = 60
    public static let defaultRecordingFPS: Double = 1.0
    public static let mcpProtocolVersion: String = "2025-03-26"
    public static let supportedProtocolVersions: [String] = ["2025-03-26", "2024-11-05"]
    public static let serverName: String = "eagleeye"
    public static let serverVersion: String = "0.1.0"
    public static let appBundleIdentifier: String = "com.eagleeye.app"

    public static func resolvedPort() -> UInt16 {
        if let raw = ProcessInfo.processInfo.environment["EAGLEEYE_PORT"],
           let parsed = UInt16(raw), parsed > 0 {
            return parsed
        }
        return defaultPort
    }

    public static func resolvedBaseURL() -> String {
        if let raw = ProcessInfo.processInfo.environment["EAGLEEYE_URL"], !raw.isEmpty {
            return raw.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        }
        return "http://\(defaultHost):\(resolvedPort())"
    }
}

public struct ScreenRect: Codable, Equatable, Sendable {
    public var x: Double
    public var y: Double
    public var width: Double
    public var height: Double

    public init(x: Double, y: Double, width: Double, height: Double) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }

    public init(_ rect: CGRect) {
        self.x = Double(rect.origin.x)
        self.y = Double(rect.origin.y)
        self.width = Double(rect.size.width)
        self.height = Double(rect.size.height)
    }

    public var cgRect: CGRect {
        CGRect(x: x, y: y, width: width, height: height)
    }

    public var isValid: Bool {
        width >= 1 && height >= 1 && x.isFinite && y.isFinite && width.isFinite && height.isFinite
    }
}

public struct CaptureRegion: Codable, Equatable, Sendable {
    public var displayID: UInt32
    public var rect: ScreenRect
    public var scaleFactor: Double

    public init(displayID: UInt32, rect: ScreenRect, scaleFactor: Double = 2.0) {
        self.displayID = displayID
        self.rect = rect
        self.scaleFactor = scaleFactor
    }

    enum CodingKeys: String, CodingKey {
        case displayID = "display_id"
        case rect
        case scaleFactor = "scale_factor"
    }
}

public struct DisplayInfo: Codable, Equatable, Sendable {
    public var id: UInt32
    public var isPrimary: Bool
    public var bounds: ScreenRect
    public var pixelWidth: Int
    public var pixelHeight: Int
    public var scaleFactor: Double

    public init(id: UInt32, isPrimary: Bool, bounds: ScreenRect, pixelWidth: Int, pixelHeight: Int, scaleFactor: Double) {
        self.id = id
        self.isPrimary = isPrimary
        self.bounds = bounds
        self.pixelWidth = pixelWidth
        self.pixelHeight = pixelHeight
        self.scaleFactor = scaleFactor
    }

    enum CodingKeys: String, CodingKey {
        case id
        case isPrimary = "is_primary"
        case bounds
        case pixelWidth = "pixel_width"
        case pixelHeight = "pixel_height"
        case scaleFactor = "scale_factor"
    }
}

public struct WindowInfo: Codable, Equatable, Identifiable, Sendable {
    public var windowID: UInt32
    public var title: String
    public var appName: String
    public var bundleIdentifier: String?
    public var pid: Int32
    public var bounds: ScreenRect
    public var isOnScreen: Bool
    public var layer: Int

    public var id: UInt32 { windowID }

    public var displayName: String {
        if title.isEmpty {
            return appName
        }
        return "\(appName) — \(title)"
    }

    public init(
        windowID: UInt32,
        title: String,
        appName: String,
        bundleIdentifier: String? = nil,
        pid: Int32,
        bounds: ScreenRect,
        isOnScreen: Bool,
        layer: Int = 0
    ) {
        self.windowID = windowID
        self.title = title
        self.appName = appName
        self.bundleIdentifier = bundleIdentifier
        self.pid = pid
        self.bounds = bounds
        self.isOnScreen = isOnScreen
        self.layer = layer
    }

    enum CodingKeys: String, CodingKey {
        case windowID = "window_id"
        case title
        case appName = "app_name"
        case bundleIdentifier = "bundle_identifier"
        case pid
        case bounds
        case isOnScreen = "is_on_screen"
        case layer
    }
}

public struct NormalizedBox: Codable, Equatable, Sendable {
    public var x: Double
    public var y: Double
    public var width: Double
    public var height: Double

    public init(x: Double, y: Double, width: Double, height: Double) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }
}

public struct OCRTextBlock: Codable, Equatable, Sendable {
    public var text: String
    public var confidence: Double
    public var normalizedBox: NormalizedBox
    public var pixelBox: ScreenRect

    public init(text: String, confidence: Double, normalizedBox: NormalizedBox, pixelBox: ScreenRect) {
        self.text = text
        self.confidence = confidence
        self.normalizedBox = normalizedBox
        self.pixelBox = pixelBox
    }

    enum CodingKeys: String, CodingKey {
        case text
        case confidence
        case normalizedBox = "normalized_box"
        case pixelBox = "pixel_box"
    }
}

public struct OCRMetadata: Codable, Equatable, Sendable {
    public var text: String
    public var averageConfidence: Double
    public var blockCount: Int
    public var languages: [String]
    public var durationMs: Double
    public var blocks: [OCRTextBlock]?

    public init(
        text: String,
        averageConfidence: Double,
        blockCount: Int,
        languages: [String],
        durationMs: Double,
        blocks: [OCRTextBlock]? = nil
    ) {
        self.text = text
        self.averageConfidence = averageConfidence
        self.blockCount = blockCount
        self.languages = languages
        self.durationMs = durationMs
        self.blocks = blocks
    }

    public func withoutBlocks() -> OCRMetadata {
        OCRMetadata(
            text: text,
            averageConfidence: averageConfidence,
            blockCount: blockCount,
            languages: languages,
            durationMs: durationMs,
            blocks: nil
        )
    }

    enum CodingKeys: String, CodingKey {
        case text
        case averageConfidence = "average_confidence"
        case blockCount = "block_count"
        case languages
        case durationMs = "duration_ms"
        case blocks
    }
}

public struct ImageInfo: Codable, Equatable, Sendable {
    public var width: Int
    public var height: Int
    public var mimeType: String
    public var byteSize: Int
    public var included: Bool

    public init(width: Int, height: Int, mimeType: String, byteSize: Int, included: Bool) {
        self.width = width
        self.height = height
        self.mimeType = mimeType
        self.byteSize = byteSize
        self.included = included
    }

    enum CodingKeys: String, CodingKey {
        case width
        case height
        case mimeType = "mime_type"
        case byteSize = "byte_size"
        case included
    }
}

public struct RecordingState: Codable, Equatable, Sendable {
    public var isRecording: Bool
    public var fps: Double
    public var bufferCount: Int
    public var bufferCapacity: Int
    public var startedAt: String?
    public var framesCapturedInSession: Int

    public init(
        isRecording: Bool,
        fps: Double,
        bufferCount: Int,
        bufferCapacity: Int,
        startedAt: String? = nil,
        framesCapturedInSession: Int = 0
    ) {
        self.isRecording = isRecording
        self.fps = fps
        self.bufferCount = bufferCount
        self.bufferCapacity = bufferCapacity
        self.startedAt = startedAt
        self.framesCapturedInSession = framesCapturedInSession
    }

    enum CodingKeys: String, CodingKey {
        case isRecording = "is_recording"
        case fps
        case bufferCount = "buffer_count"
        case bufferCapacity = "buffer_capacity"
        case startedAt = "started_at"
        case framesCapturedInSession = "frames_captured_in_session"
    }
}

public struct CaptureMetadata: Codable, Equatable, Sendable {
    public var captureID: String
    public var timestamp: String
    public var source: String
    public var region: CaptureRegion
    public var windowInfo: WindowInfo?
    public var ocr: OCRMetadata?
    public var imageInfo: ImageInfo
    public var changeRatio: Double?
    public var recordingState: RecordingState?

    public init(
        captureID: String,
        timestamp: String,
        source: String,
        region: CaptureRegion,
        windowInfo: WindowInfo? = nil,
        ocr: OCRMetadata?,
        imageInfo: ImageInfo,
        changeRatio: Double? = nil,
        recordingState: RecordingState? = nil
    ) {
        self.captureID = captureID
        self.timestamp = timestamp
        self.source = source
        self.region = region
        self.windowInfo = windowInfo
        self.ocr = ocr
        self.imageInfo = imageInfo
        self.changeRatio = changeRatio
        self.recordingState = recordingState
    }

    public func with(includeImage: Bool, includeOCRBlocks: Bool, recordingState: RecordingState? = nil) -> CaptureMetadata {
        let adjustedOCR: OCRMetadata? = ocr.map { includeOCRBlocks ? $0 : $0.withoutBlocks() }
        var adjustedImageInfo = imageInfo
        adjustedImageInfo.included = includeImage
        return CaptureMetadata(
            captureID: captureID,
            timestamp: timestamp,
            source: source,
            region: region,
            windowInfo: windowInfo,
            ocr: adjustedOCR,
            imageInfo: adjustedImageInfo,
            changeRatio: changeRatio,
            recordingState: recordingState ?? self.recordingState
        )
    }

    enum CodingKeys: String, CodingKey {
        case captureID = "capture_id"
        case timestamp
        case source
        case region
        case windowInfo = "window_info"
        case ocr
        case imageInfo = "image_info"
        case changeRatio = "change_ratio"
        case recordingState = "recording_state"
    }
}

public enum ImageFormat: String, Codable, Sendable {
    case png
    case jpeg

    public var mimeType: String {
        switch self {
        case .png: return "image/png"
        case .jpeg: return "image/jpeg"
        }
    }
}

public struct CapturedFrame: Sendable {
    public var metadata: CaptureMetadata
    public var pngData: Data
    public var jpegData: Data?
    public var fingerprint: [UInt8]

    public init(metadata: CaptureMetadata, pngData: Data, jpegData: Data? = nil, fingerprint: [UInt8] = []) {
        self.metadata = metadata
        self.pngData = pngData
        self.jpegData = jpegData
        self.fingerprint = fingerprint
    }

    public func imageData(for format: ImageFormat) -> (data: Data, mimeType: String) {
        switch format {
        case .png:
            return (pngData, ImageFormat.png.mimeType)
        case .jpeg:
            if let jpegData {
                return (jpegData, ImageFormat.jpeg.mimeType)
            }
            return (pngData, ImageFormat.png.mimeType)
        }
    }
}

public struct ServiceStatus: Codable, Sendable {
    public var serverName: String
    public var serverVersion: String
    public var mcpProtocolVersion: String
    public var httpEndpoint: String
    public var screenRecordingPermission: Bool
    public var accessibilityPermission: Bool
    public var mouseControlEnabled: Bool
    public var captureMode: String
    public var selectedRegion: CaptureRegion?
    public var selectedWindow: WindowInfo?
    public var recording: RecordingState
    public var displays: [DisplayInfo]

    public init(
        serverName: String,
        serverVersion: String,
        mcpProtocolVersion: String,
        httpEndpoint: String,
        screenRecordingPermission: Bool,
        accessibilityPermission: Bool = false,
        mouseControlEnabled: Bool = true,
        captureMode: String = "none",
        selectedRegion: CaptureRegion?,
        selectedWindow: WindowInfo? = nil,
        recording: RecordingState,
        displays: [DisplayInfo]
    ) {
        self.serverName = serverName
        self.serverVersion = serverVersion
        self.mcpProtocolVersion = mcpProtocolVersion
        self.httpEndpoint = httpEndpoint
        self.screenRecordingPermission = screenRecordingPermission
        self.accessibilityPermission = accessibilityPermission
        self.mouseControlEnabled = mouseControlEnabled
        self.captureMode = captureMode
        self.selectedRegion = selectedRegion
        self.selectedWindow = selectedWindow
        self.recording = recording
        self.displays = displays
    }

    enum CodingKeys: String, CodingKey {
        case serverName = "server_name"
        case serverVersion = "server_version"
        case mcpProtocolVersion = "mcp_protocol_version"
        case httpEndpoint = "http_endpoint"
        case screenRecordingPermission = "screen_recording_permission"
        case accessibilityPermission = "accessibility_permission"
        case mouseControlEnabled = "mouse_control_enabled"
        case captureMode = "capture_mode"
        case selectedRegion = "selected_region"
        case selectedWindow = "selected_window"
        case recording
        case displays
    }
}

public enum EagleEyeError: LocalizedError, Sendable {
    case permissionDenied
    case accessibilityPermissionDenied
    case mouseControlDisabled
    case noRegionSelected
    case invalidRegion(String)
    case displayNotFound(UInt32)
    case windowNotFound(UInt32)
    case captureFailed(String)
    case encodingFailed
    case ocrFailed(String)
    case invalidArgument(String)
    case mouseActionFailed(String)

    public var errorDescription: String? {
        switch self {
        case .permissionDenied:
            return "Screen Recording permission is not granted. Open EagleEye and grant access in System Settings > Privacy & Security > Screen Recording."
        case .accessibilityPermissionDenied:
            return "Accessibility permission is not granted. Open EagleEye and grant access in System Settings > Privacy & Security > Accessibility to allow mouse control."
        case .mouseControlDisabled:
            return "Mouse control is currently disabled in the EagleEye menu bar app. Enable 'Allow Mouse Control' to accept mouse actions."
        case .noRegionSelected:
            return "No screen region or window is selected yet. Use EagleEye's menu bar ('Select Region…' or 'Select Window…') or call set_region / set_window first."
        case .invalidRegion(let reason):
            return "Invalid region: \(reason)"
        case .displayNotFound(let id):
            return "Display with ID \(id) was not found."
        case .windowNotFound(let id):
            return "Window with ID \(id) was not found or has been closed."
        case .captureFailed(let reason):
            return "Screen capture failed: \(reason)"
        case .encodingFailed:
            return "Failed to encode captured image."
        case .ocrFailed(let reason):
            return "OCR failed: \(reason)"
        case .invalidArgument(let reason):
            return "Invalid argument: \(reason)"
        case .mouseActionFailed(let reason):
            return "Mouse action failed: \(reason)"
        }
    }
}

public func iso8601Now() -> String {
    let formatter = ISO8601DateFormatter()
    formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    return formatter.string(from: Date())
}
