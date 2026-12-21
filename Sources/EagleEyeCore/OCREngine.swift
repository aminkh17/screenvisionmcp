import Foundation
import CoreGraphics
import Vision

public final class OCREngine: Sendable {
    public init() {}

    public func recognizeText(
        in cgImage: CGImage,
        languages: [String] = ["en-US"]
    ) throws -> OCRMetadata {
        let start = CFAbsoluteTimeGetCurrent()
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        if !languages.isEmpty {
            request.recognitionLanguages = languages
        }

        let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
        do {
            try handler.perform([request])
        } catch {
            throw EagleEyeError.ocrFailed(error.localizedDescription)
        }

        let observations = request.results ?? []
        let imageWidth = Double(cgImage.width)
        let imageHeight = Double(cgImage.height)

        var blocks: [OCRTextBlock] = []
        var lines: [String] = []
        var confidenceSum: Double = 0

        for observation in observations {
            guard let candidate = observation.topCandidates(1).first else { continue }
            let text = candidate.string
            guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { continue }

            let confidence = Double(candidate.confidence)
            confidenceSum += confidence
            lines.append(text)

            // Vision boundingBox uses normalized bottom-left origin; convert to top-left origin.
            let bb = observation.boundingBox
            let topLeftY = max(0, 1.0 - bb.origin.y - bb.size.height)
            let normBox = NormalizedBox(
                x: round4(Double(bb.origin.x)),
                y: round4(Double(topLeftY)),
                width: round4(Double(bb.size.width)),
                height: round4(Double(bb.size.height))
            )
            let pixelBox = ScreenRect(
                x: (Double(bb.origin.x) * imageWidth).rounded(),
                y: (Double(topLeftY) * imageHeight).rounded(),
                width: (Double(bb.size.width) * imageWidth).rounded(),
                height: (Double(bb.size.height) * imageHeight).rounded()
            )
            blocks.append(OCRTextBlock(
                text: text,
                confidence: round4(confidence),
                normalizedBox: normBox,
                pixelBox: pixelBox
            ))
        }

        // Sort top-to-bottom, then left-to-right for natural reading order.
        blocks.sort { a, b in
            if abs(a.normalizedBox.y - b.normalizedBox.y) > 0.015 {
                return a.normalizedBox.y < b.normalizedBox.y
            }
            return a.normalizedBox.x < b.normalizedBox.x
        }

        let orderedText = blocks.map(\.text).joined(separator: "\n")
        let avgConfidence = blocks.isEmpty ? 0.0 : round4(confidenceSum / Double(blocks.count))
        let durationMs = round2((CFAbsoluteTimeGetCurrent() - start) * 1000.0)

        return OCRMetadata(
            text: orderedText,
            averageConfidence: avgConfidence,
            blockCount: blocks.count,
            languages: languages,
            durationMs: durationMs,
            blocks: blocks
        )
    }

    private func round4(_ v: Double) -> Double {
        (v * 10_000).rounded() / 10_000
    }

    private func round2(_ v: Double) -> Double {
        (v * 100).rounded() / 100
    }
}
