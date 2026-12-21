import AppKit
import CoreGraphics
import EagleEyeCore

@MainActor
public final class RegionOverlayCoordinator {
    private var windows: [RegionOverlayWindow] = []
    private var completion: ((CaptureRegion?) -> Void)?

    public init() {}

    public func beginSelection(completion: @escaping (CaptureRegion?) -> Void) {
        cancel()
        self.completion = completion

        for screen in NSScreen.screens {
            let window = RegionOverlayWindow(screen: screen) { [weak self] result in
                guard let self else { return }
                let cb = self.completion
                self.completion = nil
                self.closeAll()
                cb?(result)
            }
            windows.append(window)
            window.makeKeyAndOrderFront(nil)
        }

        NSApp.activate(ignoringOtherApps: true)
    }

    public func cancel() {
        closeAll()
        completion = nil
    }

    private func closeAll() {
        for window in windows {
            window.orderOut(nil)
            window.close()
        }
        windows.removeAll()
    }
}

final class RegionOverlayWindow: NSWindow {
    private let targetScreen: NSScreen
    private let onFinish: (CaptureRegion?) -> Void

    init(screen: NSScreen, onFinish: @escaping (CaptureRegion?) -> Void) {
        self.targetScreen = screen
        self.onFinish = onFinish

        super.init(
            contentRect: screen.frame,
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        self.setFrame(screen.frame, display: false)

        self.isOpaque = false
        self.backgroundColor = NSColor.clear
        self.level = .screenSaver
        self.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        self.ignoresMouseEvents = false
        self.acceptsMouseMovedEvents = true
        self.isReleasedWhenClosed = false

        let view = RegionSelectionView(frame: NSRect(origin: .zero, size: screen.frame.size))
        view.onSelected = { [weak self] localViewRect in
            guard let self else { return }
            let region = Self.convertToCaptureRegion(localViewRect: localViewRect, on: self.targetScreen)
            self.onFinish(region)
        }
        view.onCancel = { [weak self] in
            self?.onFinish(nil)
        }
        self.contentView = view
    }

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }

    /// Converts a bottom-left AppKit rect inside the screen window to top-left display-local points for ScreenCaptureKit.
    private static func convertToCaptureRegion(localViewRect: CGRect, on screen: NSScreen) -> CaptureRegion? {
        guard localViewRect.width >= 10, localViewRect.height >= 10 else {
            return nil
        }

        let displayID = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value
            ?? CGMainDisplayID()

        let screenHeight = screen.frame.height
        let topLeftX = localViewRect.origin.x
        let topLeftY = screenHeight - localViewRect.origin.y - localViewRect.height

        let clampedRect = ScreenRect(
            x: max(0, topLeftX.rounded()),
            y: max(0, topLeftY.rounded()),
            width: localViewRect.width.rounded(),
            height: localViewRect.height.rounded()
        )

        return CaptureRegion(
            displayID: displayID,
            rect: clampedRect,
            scaleFactor: Double(screen.backingScaleFactor)
        )
    }
}

final class RegionSelectionView: NSView {
    var onSelected: ((CGRect) -> Void)?
    var onCancel: (() -> Void)?

    private var startPoint: NSPoint?
    private var currentPoint: NSPoint?

    override var acceptsFirstResponder: Bool { true }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        window?.makeFirstResponder(self)
        NSCursor.crosshair.set()
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .crosshair)
    }

    override func mouseDown(with event: NSEvent) {
        startPoint = convert(event.locationInWindow, from: nil)
        currentPoint = startPoint
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        currentPoint = convert(event.locationInWindow, from: nil)
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        currentPoint = convert(event.locationInWindow, from: nil)
        guard let rect = selectionRect(), rect.width >= 10, rect.height >= 10 else {
            startPoint = nil
            currentPoint = nil
            needsDisplay = true
            return
        }
        NSCursor.arrow.set()
        onSelected?(rect)
    }

    override func keyDown(with event: NSEvent) {
        // Escape key cancels selection.
        if event.keyCode == 53 {
            NSCursor.arrow.set()
            onCancel?()
        }
    }

    private func selectionRect() -> CGRect? {
        guard let a = startPoint, let b = currentPoint else { return nil }
        return CGRect(
            x: min(a.x, b.x),
            y: min(a.y, b.y),
            width: abs(a.x - b.x),
            height: abs(a.y - b.y)
        )
    }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.black.withAlphaComponent(0.32).setFill()
        bounds.fill()

        if let rect = selectionRect(), rect.width > 1, rect.height > 1 {
            NSGraphicsContext.saveGraphicsState()
            NSColor.clear.setFill()
            rect.fill(using: .copy)
            NSGraphicsContext.restoreGraphicsState()

            let border = NSBezierPath(rect: rect)
            border.lineWidth = 2.0
            NSColor.systemCyan.setStroke()
            border.stroke()

            let label = "\(Int(rect.width)) × \(Int(rect.height))"
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.monospacedSystemFont(ofSize: 12, weight: .semibold),
                .foregroundColor: NSColor.white,
                .backgroundColor: NSColor.black.withAlphaComponent(0.75)
            ]
            let attrStr = NSAttributedString(string: " \(label) ", attributes: attrs)
            let labelPoint = NSPoint(x: rect.minX, y: max(8, rect.maxY + 6))
            attrStr.draw(at: labelPoint)
        } else {
            let hint = "Drag to select screen region for EagleEye  •  Esc to cancel"
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: 15, weight: .medium),
                .foregroundColor: NSColor.white
            ]
            let size = hint.size(withAttributes: attrs)
            let boxRect = CGRect(
                x: (bounds.width - size.width) / 2 - 18,
                y: bounds.height - 96,
                width: size.width + 36,
                height: size.height + 16
            )
            NSColor.black.withAlphaComponent(0.7).setFill()
            NSBezierPath(roundedRect: boxRect, xRadius: 10, yRadius: 10).fill()
            hint.draw(at: NSPoint(x: boxRect.minX + 18, y: boxRect.minY + 8), withAttributes: attrs)
        }
    }
}
