import Foundation
import CoreGraphics

@MainActor
public final class EagleEyeController: ObservableObject {
    @Published public private(set) var hasPermission: Bool = false
    @Published public private(set) var selectedRegion: CaptureRegion?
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
    public let buffer = FrameRingBuffer(capacity: EagleEyeConfig.defaultBufferCapacity)

    private var recordingTask: Task<Void, Never>?
    private var recordingStartedAt: String?
    private var recordingStartedDate: Date?
    private var framesCapturedInSession: Int = 0
    private var lastFingerprint: [UInt8]?
    private var sequenceCounter: Int = 0

    private static let regionDefaultsKey = "eagleeye.selectedRegion.v1"

    public init(port: UInt16 = EagleEyeConfig.resolvedPort()) {
        self.serverPort = port
        self.hasPermission = ScreenPermissionManager.hasScreenRecordingPermission()
        self.selectedRegion = Self.loadSavedRegion()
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
        return granted
    }

    public func requestPermission() {
        let granted = ScreenPermissionManager.requestScreenRecordingPermission()
        hasPermission = granted
        if !granted {
            ScreenPermissionManager.openSystemSettingsScreenRecording()
        }
    }

    public func setRegion(_ region: CaptureRegion) throws {
        guard region.rect.isValid else {
            throw EagleEyeError.invalidRegion("width and height must be positive.")
        }
        selectedRegion = region
        lastErrorMessage = nil
        Self.saveRegion(region)
    }

    public func clearRegion() {
        selectedRegion = nil
        UserDefaults.standard.removeObject(forKey: Self.regionDefaultsKey)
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
            selectedRegion: selectedRegion,
            recording: recording,
            displays: displays
        )
    }

    public func listDisplays() async throws -> [DisplayInfo] {
        try await captureService.listDisplays()
    }

    public func captureOnce(
        overrideRegion: CaptureRegion? = nil,
        runOCR: Bool = true,
        languages: [String] = ["en-US"],
        storeInBuffer: Bool = true,
        source: String = "on_demand"
    ) async throws -> CapturedFrame {
        guard let region = overrideRegion ?? selectedRegion else {
            throw EagleEyeError.noRegionSelected
        }

        let cgImage = try await captureService.capture(region: region)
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
            region: region,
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
        guard selectedRegion != nil else {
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
}
