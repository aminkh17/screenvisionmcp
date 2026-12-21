import Foundation

/// Thread-safe bounded ring buffer for recently captured screen region frames.
public actor FrameRingBuffer {
    private var frames: [CapturedFrame] = []
    public private(set) var capacity: Int

    public init(capacity: Int = EagleEyeConfig.defaultBufferCapacity) {
        self.capacity = max(1, capacity)
    }

    public var count: Int {
        frames.count
    }

    public func setCapacity(_ newCapacity: Int) {
        let clamped = max(1, min(newCapacity, 300))
        capacity = clamped
        if frames.count > capacity {
            frames.removeFirst(frames.count - capacity)
        }
    }

    public func append(_ frame: CapturedFrame) {
        frames.append(frame)
        if frames.count > capacity {
            frames.removeFirst(frames.count - capacity)
        }
    }

    public var latest: CapturedFrame? {
        frames.last
    }

    public func clear() {
        frames.removeAll(keepingCapacity: true)
    }

    /// Returns frames ordered chronologically (oldest -> newest among the selected slice).
    public func query(
        limit: Int = 10,
        sinceCaptureID: String? = nil,
        onlyChanged: Bool = false,
        changeThreshold: Double = 0.01
    ) -> [CapturedFrame] {
        var slice = frames

        if let sinceID = sinceCaptureID,
           let index = slice.firstIndex(where: { $0.metadata.captureID == sinceID }) {
            slice = Array(slice[(index + 1)...])
        }

        if onlyChanged {
            slice = slice.filter { frame in
                guard let ratio = frame.metadata.changeRatio else { return true }
                return ratio >= changeThreshold
            }
        }

        let clampedLimit = max(1, min(limit, capacity))
        if slice.count > clampedLimit {
            slice = Array(slice.suffix(clampedLimit))
        }
        return slice
    }

    public static func computeChangeRatio(previous: [UInt8]?, current: [UInt8]) -> Double? {
        guard let previous, !previous.isEmpty, previous.count == current.count else {
            return nil
        }
        var diffSum: Double = 0
        for i in 0..<current.count {
            diffSum += abs(Double(current[i]) - Double(previous[i])) / 255.0
        }
        let ratio = diffSum / Double(current.count)
        return (ratio * 10_000).rounded() / 10_000
    }
}
