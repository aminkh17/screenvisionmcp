use std::sync::Once;
use std::time::Instant;

use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

use crate::backend::RawCapturedImage;
use crate::error::{EagleEyeError, Result};
use crate::models::{NormalizedBox, OcrMetadata, OcrTextBlock, ScreenRect};

/// Keeps a process-wide WinRT/COM Multi-Threaded Apartment (MTA) alive for the lifetime
/// of the process so `windows-rs` global WinRT `FactoryCache` pointers never become dangling
/// when short-lived Tokio `spawn_blocking` threads exit.
fn ensure_process_mta() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let _ = std::thread::Builder::new()
            .name("eagleeye-mta-keepalive".to_string())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let _ = tx.send(());
                loop {
                    std::thread::park();
                }
            });
        let _ = rx.recv();
    });
}

/// Runs on-device Windows WinRT OCR (`Windows.Media.Ocr.OcrEngine`) on a captured RGBA8 image.
pub fn recognize_text(image: &RawCapturedImage, languages: &[String]) -> Result<OcrMetadata> {
    let start = Instant::now();
    ensure_process_mta();

    unsafe {
        // Ignore RPC_E_CHANGED_MODE if COM was already initialized on this thread.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    // Build a BGRA8 SoftwareBitmap from our RGBA8 pixel buffer.
    let mut bgra = image.rgba.clone();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }

    let writer = DataWriter::new().map_err(|e| EagleEyeError::OcrFailed(e.to_string()))?;
    writer
        .WriteBytes(&bgra)
        .map_err(|e| EagleEyeError::OcrFailed(e.to_string()))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| EagleEyeError::OcrFailed(e.to_string()))?;

    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        image.width as i32,
        image.height as i32,
    )
    .map_err(|e| EagleEyeError::OcrFailed(format!("SoftwareBitmap creation failed: {e}")))?;

    let engine = create_ocr_engine(languages)?;

    let ocr_result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| EagleEyeError::OcrFailed(format!("RecognizeAsync start failed: {e}")))?
        .get()
        .map_err(|e| EagleEyeError::OcrFailed(format!("RecognizeAsync wait failed: {e}")))?;

    let lines = ocr_result
        .Lines()
        .map_err(|e| EagleEyeError::OcrFailed(e.to_string()))?;

    let img_w = (image.width as f64).max(1.0);
    let img_h = (image.height as f64).max(1.0);

    let mut blocks: Vec<OcrTextBlock> = Vec::new();
    let line_count = lines.Size().unwrap_or(0);

    for i in 0..line_count {
        let Ok(line) = lines.GetAt(i) else { continue };
        let text = line
            .Text()
            .map(|h| h.to_string())
            .unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }

        // Compute the union bounding box across all words in the line.
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;

        if let Ok(words) = line.Words() {
            let wcount = words.Size().unwrap_or(0);
            for wi in 0..wcount {
                if let Ok(word) = words.GetAt(wi) {
                    if let Ok(r) = word.BoundingRect() {
                        min_x = min_x.min(r.X as f64);
                        min_y = min_y.min(r.Y as f64);
                        max_x = max_x.max((r.X + r.Width) as f64);
                        max_y = max_y.max((r.Y + r.Height) as f64);
                    }
                }
            }
        }

        let (px, py, pw, ph) = if min_x.is_finite() && max_x >= min_x && max_y >= min_y {
            (min_x, min_y, max_x - min_x, max_y - min_y)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };

        blocks.push(OcrTextBlock {
            text,
            // WinRT OcrEngine does not expose per-line numeric confidence; report 1.0 when recognized.
            confidence: 1.0,
            normalized_box: NormalizedBox {
                x: round4(px / img_w),
                y: round4(py / img_h),
                width: round4(pw / img_w),
                height: round4(ph / img_h),
            },
            pixel_box: ScreenRect {
                x: px.round(),
                y: py.round(),
                width: pw.round(),
                height: ph.round(),
            },
        });
    }

    // Sort top-to-bottom, then left-to-right for natural reading order.
    blocks.sort_by(|a, b| {
        if (a.normalized_box.y - b.normalized_box.y).abs() > 0.015 {
            a.normalized_box
                .y
                .partial_cmp(&b.normalized_box.y)
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.normalized_box
                .x
                .partial_cmp(&b.normalized_box.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        }
    });

    let ordered_text = blocks
        .iter()
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let avg_conf = if blocks.is_empty() { 0.0 } else { 1.0 };
    let duration_ms = ((start.elapsed().as_secs_f64() * 1000.0) * 100.0).round() / 100.0;

    let resolved_langs = if let Ok(lang) = engine.RecognizerLanguage() {
        lang.LanguageTag()
            .map(|t| vec![t.to_string()])
            .unwrap_or_else(|_| languages.to_vec())
    } else {
        languages.to_vec()
    };

    Ok(OcrMetadata {
        text: ordered_text,
        average_confidence: avg_conf,
        block_count: blocks.len(),
        languages: resolved_langs,
        duration_ms,
        blocks: Some(blocks),
    })
}

fn create_ocr_engine(languages: &[String]) -> Result<OcrEngine> {
    for tag in languages {
        let htag = HSTRING::from(tag.as_str());
        if let Ok(lang) = Language::CreateLanguage(&htag) {
            if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    return Ok(engine);
                }
            }
        }
    }

    OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| {
        EagleEyeError::OcrFailed(format!(
            "No Windows OCR language pack available. Install an OCR language pack in Windows Settings > Time & language > Language & region. ({e})"
        ))
    })
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}
