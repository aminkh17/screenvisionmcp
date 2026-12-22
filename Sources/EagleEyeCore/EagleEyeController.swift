import Foundation
import CoreGraphics

@MainActor
public final class EagleEyeController: ObservableObject {
    @Published public private(set) var hasPermission: Bool = false
    @Published public private(set) var hasAccessibilityPermission: Bool = false
    @Published public var mouseControlEnabled: Bool {
        didSet {
            UserDefaults.standard.set(mouseControlEnabled, forKey: Self.mouseControlDefaultsKey)
        }
    }
    @Published public private(set) var selectedRegion: CaptureRegion?
    @Published public private(set) var selectedWindow: WindowInfo?
    @Published public private(set) var availableWindows: [WindowInfo] = []
    @Published public private(set) var isRecording: Bool = false
    @Published public private(set) var recordingFPS: Double = EagleEyeConfig.defaultRecordingFPS
    @Published public private(set) var bufferCount: Int = 0
    @Published public private(set) var bufferCapacity: Int = EagleEyeConfig.defaultBufferCapacity
    @Published public private(set) var lastCaptureMetadata: CaptureMetadata?
    @Published public private(set) var lastErrorMessage: String?
    @Published public private(set) var serverRunning: Bool = false
    @Published public private(set) var serverPort: UInt16

    public let captureService = ScreenCaptureService()
    public let ocrEngine = OCREngine()
    public let mouseService = MouseControlService()
    public let keyboardService = KeyboardControlService()
    public let buffer = FrameRingBuffer(capacity: EagleEyeConfig.defaultBufferCapacity)

    private var recordingTask: Task<Void, Never>?
    private var recordingStartedAt: String?
    private var recordingStartedDate: Date?
    private var framesCapturedInSession: Int = 0
    private var lastFingerprint: [UInt8]?
    private var sequenceCounter: Int = 0

    private static let regionDefaultsKey = "eagleeye.selectedRegion.v1"
    private static let windowDefaultsKey = "eagleeye.selectedWindow.v1"
    private static let mouseControlDefaultsKey = "eagleeye.mouseControlEnabled.v1"

    public init(port: UInt16 = EagleEyeConfig.resolvedPort()) {
        self.serverPort = port
        self.hasPermission = ScreenPermissionManager.hasScreenRecordingPermission()
        self.hasAccessibilityPermission = ScreenPermissionManager.hasAccessibilityPermission()
        if UserDefaults.standard.object(forKey: Self.mouseControlDefaultsKey) != nil {
            self.mouseControlEnabled = UserDefaults.standard.bool(forKey: Self.mouseControlDefaultsKey)
        } else {
            self.mouseControlEnabled = true
        }
        self.selectedWindow = Self.loadSavedWindow()
        self.selectedRegion = Self.loadSavedRegion()
    }

    public var captureMode: String {
        if selectedWindow != nil { return "window" }
        if selectedRegion != nil { return "region" }
        return "none"
    }

    public var hasTarget: Bool {
        selectedWindow != nil || selectedRegion != nil
    }

    public var httpEndpoint: String {
        "http://\(EagleEyeConfig.defaultHost):\(serverPort)/mcp"
    }

    public func setServerState(running: Bool, port: UInt16) {
        self.serverRunning = running
        self.serverPort = port
    }

    public func refreshPermission() -> Bool {
        let granted = ScreenPermissionManager.hasScreenRecordingPermission()
        hasPermission = granted
        hasAccessibilityPermission = ScreenPermissionManager.hasAccessibilityPermission()
        return granted
    }

    public func requestPermission() {
        let granted = ScreenPermissionManager.requestScreenRecordingPermission()
        hasPermission = granted
        if !granted {
            ScreenPermissionManager.openSystemSettingsScreenRecording()
        }
    }

    public func requestAccessibilityPermission() {
        let granted = ScreenPermissionManager.requestAccessibilityPermission(prompt: true)
        hasAccessibilityPermission = granted
        if !granted {
            ScreenPermissionManager.openSystemSettingsAccessibility()
        }
    }

    public func performMouseAction(_ request: MouseActionRequest) async throws -> MouseActionResult {
        guard mouseControlEnabled else {
            throw EagleEyeError.mouseControlDisabled
        }
        hasAccessibilityPermission = ScreenPermissionManager.hasAccessibilityPermission()

        // If in window capture mode, resolve relative coordinates against the window's live bounds.
        var activeRegion = selectedRegion
        if let selectedWindow, activeRegion == nil {
            let liveFrame = selectedWindow.bounds
            let displayID = CGMainDisplayID()
            let displayBounds = CGDisplayBounds(displayID)
            activeRegion = CaptureRegion(
                displayID: displayID,
                rect: ScreenRect(
                    x: liveFrame.x - Double(displayBounds.origin.x),
                    y: liveFrame.y - Double(displayBounds.origin.y),
                    width: liveFrame.width,
                    height: liveFrame.height
                ),
                scaleFactor: 2.0
            )
        }

        let result = try await mouseService.perform(request: request, region: activeRegion)
        lastErrorMessage = nil
        return result
    }

    public func performKeyboardAction(_ request: KeyboardActionRequest) async throws -> KeyboardActionResult {
        guard mouseControlEnabled else {
            throw EagleEyeError.mouseControlDisabled
        }
        hasAccessibilityPermission = ScreenPermissionManager.hasAccessibilityPermission()
        let result = try await keyboardService.perform(request: request)
        lastErrorMessage = nil
        return result
    }

    public func setRegion(_ region: CaptureRegion) throws {
        guard region.rect.isValid else {
            throw EagleEyeError.invalidRegion("width and height must be positive.")
        }
        selectedWindow = nil
        UserDefaults.standard.removeObject(forKey: Self.windowDefaultsKey)
        selectedRegion = region
        lastErrorMessage = nil
        Self.saveRegion(region)
    }

    public func setWindow(_ window: WindowInfo) {
        selectedRegion = nil
        UserDefaults.standard.removeObject(forKey: Self.regionDefaultsKey)
        selectedWindow = window
        lastErrorMessage = nil
        Self.saveWindow(window)
    }

    public func clearRegion() {
        selectedRegion = nil
        selectedWindow = nil
        UserDefaults.standard.removeObject(forKey: Self.regionDefaultsKey)
        UserDefaults.standard.removeObject(forKey: Self.windowDefaultsKey)
    }

    public func refreshWindows(onScreenOnly: Bool = false, includeUntitled: Bool = false, appFilter: String? = nil) async {
        _ = refreshPermission()
        do {
            availableWindows = try await captureService.listWindows(
                onScreenOnly: onScreenOnly,
                includeUntitled: includeUntitled,
                appFilter: appFilter
            )
            lastErrorMessage = nil
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func listWindows(
        onScreenOnly: Bool = true,
        includeUntitled: Bool = false,
        appFilter: String? = nil
    ) async throws -> [WindowInfo] {
        let windows = try await captureService.listWindows(
            onScreenOnly: onScreenOnly,
            includeUntitled: includeUntitled,
            appFilter: appFilter
        )
        availableWindows = windows
        return windows
    }

    public func currentRecordingState() async -> RecordingState {
        let count = await buffer.count
        let cap = await buffer.capacity
        bufferCount = count
        bufferCapacity = cap
        return RecordingState(
            isRecording: isRecording,
            fps: recordingFPS,
            bufferCount: count,
            bufferCapacity: cap,
            startedAt: recordingStartedAt,
            framesCapturedInSession: framesCapturedInSession
        )
    }

    public func getStatus() async -> ServiceStatus {
        let perm = refreshPermission()
        let recording = await currentRecordingState()
        let displays = (try? await captureService.listDisplays()) ?? []
        return ServiceStatus(
            serverName: EagleEyeConfig.serverName,
            serverVersion: EagleEyeConfig.serverVersion,
            mcpProtocolVersion: EagleEyeConfig.mcpProtocolVersion,
            httpEndpoint: httpEndpoint,
            screenRecordingPermission: perm,
            accessibilityPermission: hasAccessibilityPermission,
            mouseControlEnabled: mouseControlEnabled,
            captureMode: captureMode,
            selectedRegion: selectedRegion,
            selectedWindow: selectedWindow,
            recording: recording,
            displays: displays
        )
    }

    public func listDisplays() async throws -> [DisplayInfo] {
        try await captureService.listDisplays()
    }

    public func captureOnce(
        overrideRegion: CaptureRegion? = nil,
        overrideWindowID: UInt32? = nil,
        runOCR: Bool = true,
        languages: [String] = ["en-US"],
        storeInBuffer: Bool = true,
        source: String = "on_demand"
    ) async throws -> CapturedFrame {
        let cgImage: CGImage
        let effectiveRegion: CaptureRegion
        var capturedWindowInfo: WindowInfo? = nil

        if let windowID = overrideWindowID ?? (overrideRegion == nil ? selectedWindow?.windowID : nil) {
            let winResult = try await captureService.captureWindow(windowID: windowID)
            cgImage = winResult.image
            capturedWindowInfo = winResult.window
            let displayBounds = CGDisplayBounds(winResult.displayID)
            effectiveRegion = CaptureRegion(
                displayID: winResult.displayID,
                rect: ScreenRect(
                    x: winResult.window.bounds.x - Double(displayBounds.origin.x),
                    y: winResult.window.bounds.y - Double(displayBounds.origin.y),
                    width: winResult.window.bounds.width,
                    height: winResult.window.bounds.height
                ),
                scaleFactor: winResult.scale
            )
            // Keep selected window bounds fresh if it was moved/resized.
            if overrideWindowID == nil {
                selectedWindow = winResult.window
            }
        } else if let region = overrideRegion ?? selectedRegion {
            cgImage = try await captureService.capture(region: region)
            effectiveRegion = region
        } else {
            throw EagleEyeError.noRegionSelected
        }

        let pngData = try ScreenCaptureService.encodePNG(cgImage)
        let fingerprint = ScreenCaptureService.computeFingerprint(cgImage)
        let changeRatio = FrameRingBuffer.computeChangeRatio(previous: lastFingerprint, current: fingerprint)
        lastFingerprint = fingerprint

        var ocrMetadata: OCRMetadata? = nil
        if runOCR {
            ocrMetadata = try ocrEngine.recognizeText(in: cgImage, languages: languages)
        }

        sequenceCounter += 1
        let captureID = "cap_\(sequenceCounter)_\(UUID().uuidString.prefix(8).lowercased())"

        let imageInfo = ImageInfo(
            width: cgImage.width,
            height: cgImage.height,
            mimeType: ImageFormat.png.mimeType,
            byteSize: pngData.count,
            included: false
        )

        let recordingState = await currentRecordingState()
        let metadata = CaptureMetadata(
            captureID: captureID,
            timestamp: iso8601Now(),
            source: source,
            region: effectiveRegion,
            windowInfo: capturedWindowInfo,
            ocr: ocrMetadata,
            imageInfo: imageInfo,
            changeRatio: changeRatio,
            recordingState: recordingState
        )

        let frame = CapturedFrame(
            metadata: metadata,
            pngData: pngData,
            jpegData: nil,
            fingerprint: fingerprint
        )

        if storeInBuffer {
            await buffer.append(frame)
            bufferCount = await buffer.count
        }
        lastCaptureMetadata = metadata
        lastErrorMessage = nil
        return frame
    }

    public func startRecording(
        fps: Double = EagleEyeConfig.defaultRecordingFPS,
        maxFrames: Int = EagleEyeConfig.defaultBufferCapacity,
        runOCR: Bool = true,
        languages: [String] = ["en-US"]
    ) async throws -> RecordingState {
        guard refreshPermission() else {
            throw EagleEyeError.permissionDenied
        }
        guard hasTarget else {
            throw EagleEyeError.noRegionSelected
        }

        let clampedFPS = max(0.1, min(5.0, fps))
        let clampedMax = max(1, min(300, maxFrames))

        await buffer.setCapacity(clampedMax)
        recordingTask?.cancel()

        recordingFPS = clampedFPS
        recordingStartedAt = iso8601Now()
        recordingStartedDate = Date()
        framesCapturedInSession = 0
        isRecording = true
        lastErrorMessage = nil

        let intervalNanos = UInt64((1.0 / clampedFPS) * 1_000_000_000)

        recordingTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { break }
                let loopStart = ContinuousClock.now
                do {
                    _ = try await self.captureOnce(
                        runOCR: runOCR,
                        languages: languages,
                        storeInBuffer: true,
                        source: "recording"
                    )
                    self.framesCapturedInSession += 1
                } catch {
                    self.lastErrorMessage = error.localizedDescription
                }

                let elapsed = ContinuousClock.now - loopStart
                let elapsedNanos = UInt64(max(0, elapsed.components.seconds) * 1_000_000_000) +
                    UInt64(max(0, elapsed.components.attoseconds) / 1_000_000_000)
                let sleepNanos = intervalNanos > elapsedNanos ? (intervalNanos - elapsedNanos) : 50_000_000
                try? await Task.sleep(nanoseconds: sleepNanos)
            }
        }

        return await currentRecordingState()
    }

    public func stopRecording() async -> (recording: RecordingState, durationSeconds: Double) {
        recordingTask?.cancel()
        recordingTask = nil
        let duration = recordingStartedDate.map { Date().timeIntervalSince($0) } ?? 0
        isRecording = false
        recordingStartedDate = nil
        let state = await currentRecordingState()
        return (state, (duration * 100).rounded() / 100)
    }

    public func getRecordedFrames(
        limit: Int = 10,
        sinceCaptureID: String? = nil,
        onlyChanged: Bool = false
    ) async -> [CapturedFrame] {
        await buffer.query(limit: limit, sinceCaptureID: sinceCaptureID, onlyChanged: onlyChanged)
    }

    public func clearBuffer() async {
        await buffer.clear()
        bufferCount = 0
        lastFingerprint = nil
    }

    private static func saveRegion(_ region: CaptureRegion) {
        if let data = try? JSONEncoder().encode(region) {
            UserDefaults.standard.set(data, forKey: regionDefaultsKey)
        }
    }

    private static func loadSavedRegion() -> CaptureRegion? {
        guard let data = UserDefaults.standard.data(forKey: regionDefaultsKey) else { return nil }
        return try? JSONDecoder().decode(CaptureRegion.self, from: data)
    }

    private static func saveWindow(_ window: WindowInfo) {
        if let data = try? JSONEncoder().encode(window) {
            UserDefaults.standard.set(data, forKey: windowDefaultsKey)
        }
    }

    private static func loadSavedWindow() -> WindowInfo? {
        guard let data = UserDefaults.standard.data(forKey: windowDefaultsKey) else { return nil }
        return try? JSONDecoder().decode(WindowInfo.self, from: data)
    }
}
