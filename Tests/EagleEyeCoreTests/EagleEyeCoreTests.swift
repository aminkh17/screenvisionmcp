import XCTest
import AppKit
import CoreGraphics
@testable import EagleEyeCore

final class EagleEyeCoreTests: XCTestCase {

    func testRingBufferBoundsAndQuery() async {
        let buffer = FrameRingBuffer(capacity: 3)

        for i in 1...5 {
            let meta = CaptureMetadata(
                captureID: "cap_\(i)",
                timestamp: iso8601Now(),
                source: "recording",
                region: CaptureRegion(displayID: 1, rect: ScreenRect(x: 0, y: 0, width: 100, height: 100)),
                ocr: nil,
                imageInfo: ImageInfo(width: 100, height: 100, mimeType: "image/png", byteSize: 4, included: false),
                changeRatio: i == 4 ? 0.001 : 0.25
            )
            await buffer.append(CapturedFrame(metadata: meta, pngData: Data([0, 1, 2, 3])))
        }

        let count = await buffer.count
        XCTAssertEqual(count, 3)

        let all = await buffer.query(limit: 10)
        XCTAssertEqual(all.map(\.metadata.captureID), ["cap_3", "cap_4", "cap_5"])

        let since3 = await buffer.query(limit: 10, sinceCaptureID: "cap_3")
        XCTAssertEqual(since3.map(\.metadata.captureID), ["cap_4", "cap_5"])

        let onlyChanged = await buffer.query(limit: 10, onlyChanged: true, changeThreshold: 0.01)
        XCTAssertEqual(onlyChanged.map(\.metadata.captureID), ["cap_3", "cap_5"])
    }

    func testChangeRatioCalculation() {
        XCTAssertNil(FrameRingBuffer.computeChangeRatio(previous: nil, current: [0, 0, 0, 0]))
        XCTAssertEqual(FrameRingBuffer.computeChangeRatio(previous: [10, 10], current: [10, 10]), 0.0)
        XCTAssertEqual(FrameRingBuffer.computeChangeRatio(previous: [0, 0], current: [255, 255]), 1.0)
    }

    func testOCREngineReadsRenderedText() throws {
        let width = 600
        let height = 160
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: nil,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else {
            return XCTFail("Failed to create CGContext")
        }

        ctx.setFillColor(NSColor.white.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))

        let graphicsContext = NSGraphicsContext(cgContext: ctx, flipped: false)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = graphicsContext
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.boldSystemFont(ofSize: 42),
            .foregroundColor: NSColor.black
        ]
        NSString(string: "EAGLEEYE 123").draw(at: NSPoint(x: 40, y: 55), withAttributes: attrs)
        NSGraphicsContext.restoreGraphicsState()

        guard let cgImage = ctx.makeImage() else {
            return XCTFail("Failed to create CGImage")
        }

        let engine = OCREngine()
        let result = try engine.recognizeText(in: cgImage)
        XCTAssertTrue(result.text.uppercased().contains("EAGLEEYE"), "Expected OCR text to contain EAGLEEYE, got: \(result.text)")
        XCTAssertGreaterThan(result.blockCount, 0)
        XCTAssertNotNil(result.blocks)
    }

    func testMCPInitializeAndToolsList() async throws {
        let controller = await MainActor.run { EagleEyeController(port: 47899) }
        let handler = MCPToolHandler(controller: controller)

        let initResp = await handler.handle(request: JSONRPCRequest(
            id: .integer(1),
            method: "initialize",
            params: ["protocolVersion": .string("2025-03-26")]
        ))
        XCTAssertEqual(initResp?.result?.objectValue?["protocolVersion"]?.stringValue, "2025-03-26")

        let listResp = await handler.handle(request: JSONRPCRequest(id: .integer(2), method: "tools/list"))
        let tools = listResp?.result?.objectValue?["tools"]?.arrayValue ?? []
        let names = Set(tools.compactMap { $0.objectValue?["name"]?.stringValue })
        XCTAssertTrue(names.contains("capture_region"))
        XCTAssertTrue(names.contains("get_recorded_frames"))
        XCTAssertTrue(names.contains("start_recording"))
        XCTAssertTrue(names.contains("stop_recording"))
        XCTAssertTrue(names.contains("set_region"))
    }

    func testMCPTwoSectionRecordedFramesPayload() async throws {
        let controller = await MainActor.run { EagleEyeController(port: 47898) }
        let handler = MCPToolHandler(controller: controller)

        let samplePNG = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
        let meta = CaptureMetadata(
            captureID: "cap_test_1",
            timestamp: iso8601Now(),
            source: "recording",
            region: CaptureRegion(displayID: 1, rect: ScreenRect(x: 10, y: 20, width: 300, height: 200)),
            ocr: OCRMetadata(
                text: "Hello Agent",
                averageConfidence: 0.99,
                blockCount: 1,
                languages: ["en-US"],
                durationMs: 12.5,
                blocks: [
                    OCRTextBlock(
                        text: "Hello Agent",
                        confidence: 0.99,
                        normalizedBox: NormalizedBox(x: 0.1, y: 0.2, width: 0.4, height: 0.1),
                        pixelBox: ScreenRect(x: 30, y: 40, width: 120, height: 20)
                    )
                ]
            ),
            imageInfo: ImageInfo(width: 300, height: 200, mimeType: "image/png", byteSize: samplePNG.count, included: false)
        )
        await controller.buffer.append(CapturedFrame(metadata: meta, pngData: samplePNG))

        // Without images: 1 text content block only.
        let metaOnlyResp = await handler.handle(request: JSONRPCRequest(
            id: .integer(10),
            method: "tools/call",
            params: [
                "name": .string("get_recorded_frames"),
                "arguments": .object(["include_images": .bool(false)])
            ]
        ))
        let metaOnlyContent = metaOnlyResp?.result?.objectValue?["content"]?.arrayValue ?? []
        XCTAssertEqual(metaOnlyContent.count, 1)
        XCTAssertEqual(metaOnlyContent.first?.objectValue?["type"]?.stringValue, "text")

        // With images: 1 text metadata block + 1 image block.
        let withImageResp = await handler.handle(request: JSONRPCRequest(
            id: .integer(11),
            method: "tools/call",
            params: [
                "name": .string("get_recorded_frames"),
                "arguments": .object(["include_images": .bool(true)])
            ]
        ))
        let withImageContent = withImageResp?.result?.objectValue?["content"]?.arrayValue ?? []
        XCTAssertEqual(withImageContent.count, 2)
        XCTAssertEqual(withImageContent[0].objectValue?["type"]?.stringValue, "text")
        XCTAssertEqual(withImageContent[1].objectValue?["type"]?.stringValue, "image")
        XCTAssertEqual(withImageContent[1].objectValue?["data"]?.stringValue, samplePNG.base64EncodedString())
    }
}
