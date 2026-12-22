import Foundation
import CoreGraphics
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

public final class ScreenCaptureService: Sendable {
    public init() {}

    public func listDisplays() async throws -> [DisplayInfo] {
        let primaryID = CGMainDisplayID()
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        return content.displays.map { display in
            let cgBounds = CGDisplayBounds(display.displayID)
            let scale = cgBounds.width > 0 ? Double(display.width) / Double(cgBounds.width) : 1.0
            return DisplayInfo(
                id: display.displayID,
                isPrimary: display.displayID == primaryID,
                bounds: ScreenRect(cgBounds),
                pixelWidth: display.width,
                pixelHeight: display.height,
                scaleFactor: (scale * 100).rounded() / 100
            )
        }
        .sorted { a, b in
            if a.isPrimary != b.isPrimary { return a.isPrimary }
            return a.id < b.id
        }
    }

    public func listWindows(
        onScreenOnly: Bool = true,
        includeUntitled: Bool = false,
        appFilter: String? = nil
    ) async throws -> [WindowInfo] {
        guard ScreenPermissionManager.hasScreenRecordingPermission() else {
            throw EagleEyeError.permissionDenied
        }

        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: onScreenOnly)
        } catch {
            throw EagleEyeError.captureFailed("Could not enumerate windows: \(error.localizedDescription)")
        }

        let filterLower = appFilter?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()

        let excludedBundles: Set<String> = [
            EagleEyeConfig.appBundleIdentifier,
            "com.apple.controlcenter",
            "com.apple.notificationcenterui",
            "com.apple.WindowManager",
            "com.apple.dock"
        ]

        return content.windows.compactMap { window -> WindowInfo? in
            // Normal application windows sit at layer 0.
            guard window.windowLayer == 0 else { return nil }
            guard window.frame.width >= 50, window.frame.height >= 50 else { return nil }
            guard let app = window.owningApplication else { return nil }
            let bundleID = app.bundleIdentifier
            if excludedBundles.contains(bundleID) {
                return nil
            }
            let title = (window.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !includeUntitled && title.isEmpty {
                return nil
            }
            if let filterLower, !filterLower.isEmpty {
                let appMatch = app.applicationName.lowercased().contains(filterLower)
                let titleMatch = title.lowercased().contains(filterLower)
                let bundleMatch = bundleID.lowercased().contains(filterLower)
                if !appMatch && !titleMatch && !bundleMatch {
                    return nil
                }
            }

            return WindowInfo(
                windowID: window.windowID,
                title: title,
                appName: app.applicationName,
                bundleIdentifier: app.bundleIdentifier,
                pid: app.processID,
                bounds: ScreenRect(window.frame),
                isOnScreen: window.isOnScreen,
                layer: window.windowLayer
            )
        }
        .sorted { a, b in
            if a.appName != b.appName {
                return a.appName.localizedCaseInsensitiveCompare(b.appName) == .orderedAscending
            }
            return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
        }
    }

    /// Captures a specific window directly from WindowServer using ScreenCaptureKit.
    /// Works even when the window is completely covered by other windows.
    public func captureWindow(windowID: UInt32, scaleFactor: Double? = nil) async throws -> (image: CGImage, window: WindowInfo, displayID: UInt32, scale: Double) {
        guard ScreenPermissionManager.hasScreenRecordingPermission() else {
            throw EagleEyeError.permissionDenied
        }

        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: false)
        } catch {
            throw EagleEyeError.captureFailed("Could not enumerate windows: \(error.localizedDescription)")
        }

        guard let scWindow = content.windows.first(where: { $0.windowID == windowID }) else {
            throw EagleEyeError.windowNotFound(windowID)
        }

        let frame = scWindow.frame
        guard frame.width >= 1, frame.height >= 1 else {
            throw EagleEyeError.invalidRegion("Window \(windowID) has invalid dimensions.")
        }

        // Determine the display containing the window center to match its Retina scale factor.
        let center = CGPoint(x: frame.midX, y: frame.midY)
        let matchingDisplay = content.displays.first(where: { CGDisplayBounds($0.displayID).contains(center) })
            ?? content.displays.first(where: { $0.displayID == CGMainDisplayID() })
            ?? content.displays.first

        let displayID = matchingDisplay?.displayID ?? CGMainDisplayID()
        let detectedScale: Double
        if let scaleFactor, scaleFactor > 0 {
            detectedScale = scaleFactor
        } else if let matchingDisplay {
            let bounds = CGDisplayBounds(matchingDisplay.displayID)
            detectedScale = bounds.width > 0 ? Double(matchingDisplay.width) / Double(bounds.width) : 2.0
        } else {
            detectedScale = 2.0
        }

        let filter = SCContentFilter(desktopIndependentWindow: scWindow)
        let config = SCStreamConfiguration()
        config.width = max(1, Int((frame.width * detectedScale).rounded()))
        config.height = max(1, Int((frame.height * detectedScale).rounded()))
        config.showsCursor = false
        config.pixelFormat = kCVPixelFormatType_32BGRA

        let image: CGImage
        do {
            image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        } catch {
            throw EagleEyeError.captureFailed("Window capture failed: \(error.localizedDescription)")
        }

        let info = WindowInfo(
            windowID: scWindow.windowID,
            title: (scWindow.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines),
            appName: scWindow.owningApplication?.applicationName ?? "Unknown",
            bundleIdentifier: scWindow.owningApplication?.bundleIdentifier,
            pid: scWindow.owningApplication?.processID ?? 0,
            bounds: ScreenRect(frame),
            isOnScreen: scWindow.isOnScreen,
            layer: scWindow.windowLayer
        )

        return (image, info, displayID, detectedScale)
    }

    /// Captures a region expressed in global display-local coordinates relative to the specified display's origin.
    public func capture(region: CaptureRegion) async throws -> CGImage {
        guard ScreenPermissionManager.hasScreenRecordingPermission() else {
            throw EagleEyeError.permissionDenied
        }
        guard region.rect.isValid else {
            throw EagleEyeError.invalidRegion("width and height must be positive finite numbers.")
        }

        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        } catch {
            throw EagleEyeError.captureFailed("Could not enumerate displays: \(error.localizedDescription)")
        }

        guard let display = content.displays.first(where: { $0.displayID == region.displayID }) else {
            throw EagleEyeError.displayNotFound(region.displayID)
        }

        let displayBounds = CGDisplayBounds(display.displayID)
        let localRect = CGRect(
            x: max(0, region.rect.x),
            y: max(0, region.rect.y),
            width: min(region.rect.width, displayBounds.width - max(0, region.rect.x)),
            height: min(region.rect.height, displayBounds.height - max(0, region.rect.y))
        )

        guard localRect.width >= 1, localRect.height >= 1 else {
            throw EagleEyeError.invalidRegion("Region lies outside display \(region.displayID).")
        }

        let scale = region.scaleFactor > 0 ? region.scaleFactor : (displayBounds.width > 0 ? Double(display.width) / Double(displayBounds.width) : 2.0)

        let filter = SCContentFilter(display: display, excludingWindows: [])
        let config = SCStreamConfiguration()
        config.sourceRect = localRect
        config.width = max(1, Int((localRect.width * scale).rounded()))
        config.height = max(1, Int((localRect.height * scale).rounded()))
        config.showsCursor = false
        config.pixelFormat = kCVPixelFormatType_32BGRA

        do {
            return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        } catch {
            throw EagleEyeError.captureFailed(error.localizedDescription)
        }
    }

    public static func encodePNG(_ image: CGImage) throws -> Data {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil) else {
            throw EagleEyeError.encodingFailed
        }
        CGImageDestinationAddImage(dest, image, nil)
        guard CGImageDestinationFinalize(dest) else {
            throw EagleEyeError.encodingFailed
        }
        return data as Data
    }

    public static func encodeJPEG(_ image: CGImage, quality: Double = 0.82) throws -> Data {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else {
            throw EagleEyeError.encodingFailed
        }
        let options: [CFString: Any] = [
            kCGImageDestinationLossyCompressionQuality: max(0.1, min(1.0, quality))
        ]
        CGImageDestinationAddImage(dest, image, options as CFDictionary)
        guard CGImageDestinationFinalize(dest) else {
            throw EagleEyeError.encodingFailed
        }
        return data as Data
    }

    /// Downscales the image to a 16x16 grayscale byte array for fast change-ratio detection.
    public static func computeFingerprint(_ image: CGImage, size: Int = 16) -> [UInt8] {
        var pixels = [UInt8](repeating: 0, count: size * size)
        guard let colorSpace = CGColorSpace(name: CGColorSpace.linearGray),
              let ctx = CGContext(
                  data: &pixels,
                  width: size,
                  height: size,
                  bitsPerComponent: 8,
                  bytesPerRow: size,
                  space: colorSpace,
                  bitmapInfo: CGImageAlphaInfo.none.rawValue
              ) else {
            return []
        }
        ctx.interpolationQuality = .low
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: size, height: size))
        return pixels
    }
}
