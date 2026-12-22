import Foundation
import CoreGraphics

public enum MouseActionType: String, Codable, Sendable, CaseIterable {
    case move
    case click
    case doubleClick = "double_click"
    case rightClick = "right_click"
    case middleClick = "middle_click"
    case mouseDown = "mouse_down"
    case mouseUp = "mouse_up"
    case drag
    case scroll
}

public enum MouseButtonType: String, Codable, Sendable {
    case left
    case right
    case center

    var cgButton: CGMouseButton {
        switch self {
        case .left: return .left
        case .right: return .right
        case .center: return .center
        }
    }

    var downEventType: CGEventType {
        switch self {
        case .left: return .leftMouseDown
        case .right: return .rightMouseDown
        case .center: return .otherMouseDown
        }
    }

    var upEventType: CGEventType {
        switch self {
        case .left: return .leftMouseUp
        case .right: return .rightMouseUp
        case .center: return .otherMouseUp
        }
    }

    var dragEventType: CGEventType {
        switch self {
        case .left: return .leftMouseDragged
        case .right: return .rightMouseDragged
        case .center: return .otherMouseDragged
        }
    }
}

public enum MouseCoordinateSpace: String, Codable, Sendable {
    case region
    case normalized
    case pixel
    case screen
}

public enum MouseModifier: String, Codable, Sendable {
    case command
    case shift
    case option
    case control

    var flag: CGEventFlags {
        switch self {
        case .command: return .maskCommand
        case .shift: return .maskShift
        case .option: return .maskAlternate
        case .control: return .maskControl
        }
    }
}

public struct MouseActionRequest: Sendable {
    public var action: MouseActionType
    public var x: Double?
    public var y: Double?
    public var toX: Double?
    public var toY: Double?
    public var coordinateSpace: MouseCoordinateSpace
    public var button: MouseButtonType
    public var clicks: Int
    public var deltaX: Double
    public var deltaY: Double
    public var scrollUnit: String // "line" or "pixel"
    public var steps: Int
    public var durationMs: Int
    public var modifiers: [MouseModifier]
    public var restorePosition: Bool

    public init(
        action: MouseActionType,
        x: Double? = nil,
        y: Double? = nil,
        toX: Double? = nil,
        toY: Double? = nil,
        coordinateSpace: MouseCoordinateSpace = .region,
        button: MouseButtonType = .left,
        clicks: Int = 1,
        deltaX: Double = 0,
        deltaY: Double = 0,
        scrollUnit: String = "line",
        steps: Int = 10,
        durationMs: Int = 150,
        modifiers: [MouseModifier] = [],
        restorePosition: Bool = false
    ) {
        self.action = action
        self.x = x
        self.y = y
        self.toX = toX
        self.toY = toY
        self.coordinateSpace = coordinateSpace
        self.button = button
        self.clicks = clicks
        self.deltaX = deltaX
        self.deltaY = deltaY
        self.scrollUnit = scrollUnit
        self.steps = steps
        self.durationMs = durationMs
        self.modifiers = modifiers
        self.restorePosition = restorePosition
    }
}

public struct MouseActionResult: Codable, Equatable, Sendable {
    public var success: Bool
    public var action: String
    public var coordinateSpace: String
    public var globalPoint: ScreenPoint
    public var globalToPoint: ScreenPoint?
    public var button: String
    public var clicks: Int?
    public var deltaX: Double?
    public var deltaY: Double?
    public var modifiers: [String]
    public var timestamp: String

    enum CodingKeys: String, CodingKey {
        case success
        case action
        case coordinateSpace = "coordinate_space"
        case globalPoint = "global_point"
        case globalToPoint = "global_to_point"
        case button
        case clicks
        case deltaX = "delta_x"
        case deltaY = "delta_y"
        case modifiers
        case timestamp
    }
}

public struct ScreenPoint: Codable, Equatable, Sendable {
    public var x: Double
    public var y: Double

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }

    public init(_ point: CGPoint) {
        self.x = (Double(point.x) * 100).rounded() / 100
        self.y = (Double(point.y) * 100).rounded() / 100
    }
}

public final class MouseControlService: Sendable {
    public init() {}

    /// Converts coordinates from the requested coordinate space into global Quartz screen points.
    /// For `region`, `normalized`, and `pixel` spaces, coordinates are validated to stay inside the selected region.
    public static func resolveGlobalPoint(
        x: Double,
        y: Double,
        space: MouseCoordinateSpace,
        region: CaptureRegion?,
        displayOrigin: CGPoint? = nil
    ) throws -> CGPoint {
        guard x.isFinite && y.isFinite else {
            throw EagleEyeError.invalidArgument("Mouse coordinates must be finite numbers.")
        }

        switch space {
        case .screen:
            return CGPoint(x: x, y: y)

        case .region:
            guard let region else {
                throw EagleEyeError.noRegionSelected
            }
            guard x >= 0, y >= 0, x <= region.rect.width, y <= region.rect.height else {
                throw EagleEyeError.invalidArgument(
                    "Coordinates (\(x), \(y)) are outside the selected region bounds (0..\(region.rect.width), 0..\(region.rect.height)). Use coordinate_space='screen' to target outside the region."
                )
            }
            let origin = displayOrigin ?? CGDisplayBounds(region.displayID).origin
            return CGPoint(x: origin.x + region.rect.x + x, y: origin.y + region.rect.y + y)

        case .normalized:
            guard let region else {
                throw EagleEyeError.noRegionSelected
            }
            guard x >= 0.0, y >= 0.0, x <= 1.0, y <= 1.0 else {
                throw EagleEyeError.invalidArgument(
                    "Normalized coordinates (\(x), \(y)) must be within 0.0...1.0."
                )
            }
            let origin = displayOrigin ?? CGDisplayBounds(region.displayID).origin
            return CGPoint(
                x: origin.x + region.rect.x + x * region.rect.width,
                y: origin.y + region.rect.y + y * region.rect.height
            )

        case .pixel:
            guard let region else {
                throw EagleEyeError.noRegionSelected
            }
            let scale = region.scaleFactor > 0 ? region.scaleFactor : 1.0
            let maxPixelW = region.rect.width * scale
            let maxPixelH = region.rect.height * scale
            guard x >= 0, y >= 0, x <= maxPixelW, y <= maxPixelH else {
                throw EagleEyeError.invalidArgument(
                    "Pixel coordinates (\(x), \(y)) are outside the selected region image bounds (0..\(maxPixelW), 0..\(maxPixelH))."
                )
            }
            let origin = displayOrigin ?? CGDisplayBounds(region.displayID).origin
            return CGPoint(
                x: origin.x + region.rect.x + (x / scale),
                y: origin.y + region.rect.y + (y / scale)
            )
        }
    }

    public func perform(request: MouseActionRequest, region: CaptureRegion?) async throws -> MouseActionResult {
        guard ScreenPermissionManager.hasAccessibilityPermission() else {
            throw EagleEyeError.accessibilityPermissionDenied
        }

        let originalCursor = CGEvent(source: nil)?.location
        let source = CGEventSource(stateID: .hidSystemState)
        let flags = request.modifiers.reduce(CGEventFlags()) { acc, mod in acc.union(mod.flag) }

        let targetPoint: CGPoint
        if let x = request.x, let y = request.y {
            targetPoint = try Self.resolveGlobalPoint(x: x, y: y, space: request.coordinateSpace, region: region)
        } else if request.action == .scroll, let current = originalCursor {
            targetPoint = current
        } else {
            throw EagleEyeError.invalidArgument("x and y coordinates are required for action '\(request.action.rawValue)'.")
        }

        var effectiveButton = request.button
        var effectiveClicks = max(1, min(3, request.clicks))
        var resolvedToPoint: CGPoint? = nil

        switch request.action {
        case .move:
            try postMouseEvent(type: .mouseMoved, at: targetPoint, button: .left, clickState: 0, flags: flags, source: source)

        case .click:
            try postClickSequence(at: targetPoint, button: effectiveButton, clicks: effectiveClicks, flags: flags, source: source)

        case .doubleClick:
            effectiveButton = .left
            effectiveClicks = 2
            try postClickSequence(at: targetPoint, button: .left, clicks: 2, flags: flags, source: source)

        case .rightClick:
            effectiveButton = .right
            effectiveClicks = 1
            try postClickSequence(at: targetPoint, button: .right, clicks: 1, flags: flags, source: source)

        case .middleClick:
            effectiveButton = .center
            effectiveClicks = 1
            try postClickSequence(at: targetPoint, button: .center, clicks: 1, flags: flags, source: source)

        case .mouseDown:
            try postMouseEvent(type: .mouseMoved, at: targetPoint, button: effectiveButton, clickState: 0, flags: flags, source: source)
            try postMouseEvent(type: effectiveButton.downEventType, at: targetPoint, button: effectiveButton, clickState: 1, flags: flags, source: source)

        case .mouseUp:
            try postMouseEvent(type: effectiveButton.upEventType, at: targetPoint, button: effectiveButton, clickState: 1, flags: flags, source: source)

        case .drag:
            guard let toX = request.toX, let toY = request.toY else {
                throw EagleEyeError.invalidArgument("to_x and to_y are required for drag action.")
            }
            let endPoint = try Self.resolveGlobalPoint(x: toX, y: toY, space: request.coordinateSpace, region: region)
            resolvedToPoint = endPoint
            try await postDrag(
                from: targetPoint,
                to: endPoint,
                button: effectiveButton,
                steps: max(1, min(60, request.steps)),
                durationMs: max(0, min(5000, request.durationMs)),
                flags: flags,
                source: source
            )

        case .scroll:
            if request.x != nil && request.y != nil {
                try postMouseEvent(type: .mouseMoved, at: targetPoint, button: .left, clickState: 0, flags: flags, source: source)
            }
            let unit: CGScrollEventUnit = request.scrollUnit.lowercased() == "pixel" ? .pixel : .line
            let wheelY = Int32(request.deltaY.rounded())
            let wheelX = Int32(request.deltaX.rounded())
            guard let scrollEvent = CGEvent(
                scrollWheelEvent2Source: source,
                units: unit,
                wheelCount: 2,
                wheel1: wheelY,
                wheel2: wheelX,
                wheel3: 0
            ) else {
                throw EagleEyeError.mouseActionFailed("Could not create CGEvent scroll event.")
            }
            scrollEvent.location = targetPoint
            if !flags.isEmpty {
                scrollEvent.flags = flags
            }
            scrollEvent.post(tap: .cghidEventTap)
        }

        if request.restorePosition, let originalCursor {
            try? await Task.sleep(nanoseconds: 20_000_000)
            try? postMouseEvent(type: .mouseMoved, at: originalCursor, button: .left, clickState: 0, flags: [], source: source)
        }

        let reportedClicks: Int? = switch request.action {
        case .click, .doubleClick, .rightClick, .middleClick: effectiveClicks
        default: nil
        }

        return MouseActionResult(
            success: true,
            action: request.action.rawValue,
            coordinateSpace: request.coordinateSpace.rawValue,
            globalPoint: ScreenPoint(targetPoint),
            globalToPoint: resolvedToPoint.map { ScreenPoint($0) },
            button: effectiveButton.rawValue,
            clicks: reportedClicks,
            deltaX: request.action == .scroll ? request.deltaX : nil,
            deltaY: request.action == .scroll ? request.deltaY : nil,
            modifiers: request.modifiers.map(\.rawValue),
            timestamp: iso8601Now()
        )
    }

    private func postClickSequence(
        at point: CGPoint,
        button: MouseButtonType,
        clicks: Int,
        flags: CGEventFlags,
        source: CGEventSource?
    ) throws {
        try postMouseEvent(type: .mouseMoved, at: point, button: button, clickState: 0, flags: flags, source: source)
        for clickIndex in 1...clicks {
            try postMouseEvent(type: button.downEventType, at: point, button: button, clickState: Int64(clickIndex), flags: flags, source: source)
            try postMouseEvent(type: button.upEventType, at: point, button: button, clickState: Int64(clickIndex), flags: flags, source: source)
        }
    }

    private func postDrag(
        from start: CGPoint,
        to end: CGPoint,
        button: MouseButtonType,
        steps: Int,
        durationMs: Int,
        flags: CGEventFlags,
        source: CGEventSource?
    ) async throws {
        try postMouseEvent(type: .mouseMoved, at: start, button: button, clickState: 0, flags: flags, source: source)
        try postMouseEvent(type: button.downEventType, at: start, button: button, clickState: 1, flags: flags, source: source)

        let stepDelayNanos: UInt64 = steps > 0 ? UInt64((Double(durationMs) / Double(steps)) * 1_000_000) : 0
        for i in 1...steps {
            let t = CGFloat(i) / CGFloat(steps)
            let intermediate = CGPoint(
                x: start.x + (end.x - start.x) * t,
                y: start.y + (end.y - start.y) * t
            )
            try postMouseEvent(type: button.dragEventType, at: intermediate, button: button, clickState: 1, flags: flags, source: source)
            if stepDelayNanos > 0 {
                try? await Task.sleep(nanoseconds: stepDelayNanos)
            }
        }

        try postMouseEvent(type: button.upEventType, at: end, button: button, clickState: 1, flags: flags, source: source)
    }

    private func postMouseEvent(
        type: CGEventType,
        at point: CGPoint,
        button: MouseButtonType,
        clickState: Int64,
        flags: CGEventFlags,
        source: CGEventSource?
    ) throws {
        guard let event = CGEvent(
            mouseEventSource: source,
            mouseType: type,
            mouseCursorPosition: point,
            mouseButton: button.cgButton
        ) else {
            throw EagleEyeError.mouseActionFailed("Could not create CGEvent for \(type.rawValue).")
        }
        event.setIntegerValueField(.mouseEventClickState, value: clickState)
        if !flags.isEmpty {
            event.flags = flags
        }
        event.post(tap: .cghidEventTap)
    }
}
