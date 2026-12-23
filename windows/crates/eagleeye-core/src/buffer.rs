use std::collections::VecDeque;

use crate::config::DEFAULT_BUFFER_CAPACITY;
use crate::models::CapturedFrame;

/// Bounded rolling ring buffer for recently captured screen/window frames.
#[derive(Debug)]
pub struct FrameRingBuffer {
    frames: VecDeque<CapturedFrame>,
    capacity: usize,
}

impl Default for FrameRingBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_BUFFER_CAPACITY)
    }
}

impl FrameRingBuffer {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.clamp(1, 300);
        Self {
            frames: VecDeque::with_capacity(cap),
            capacity: cap,
        }
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn set_capacity(&mut self, new_capacity: usize) {
        self.capacity = new_capacity.clamp(1, 300);
        while self.frames.len() > self.capacity {
            self.frames.pop_front();
        }
    }

    pub fn push(&mut self, frame: CapturedFrame) {
        self.frames.push_back(frame);
        while self.frames.len() > self.capacity {
            self.frames.pop_front();
        }
    }

    pub fn latest(&self) -> Option<CapturedFrame> {
        self.frames.back().cloned()
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Returns frames ordered chronologically (oldest -> newest among the selected slice).
    pub fn query(
        &self,
        limit: usize,
        since_capture_id: Option<&str>,
        only_changed: bool,
        change_threshold: f64,
    ) -> Vec<CapturedFrame> {
        let mut slice: Vec<CapturedFrame> = self.frames.iter().cloned().collect();

        if let Some(since_id) = since_capture_id {
            if let Some(idx) = slice
                .iter()
                .position(|f| f.metadata.capture_id == since_id)
            {
                slice = slice.split_off(idx + 1);
            }
        }

        if only_changed {
            slice.retain(|frame| match frame.metadata.change_ratio {
                Some(ratio) => ratio >= change_threshold,
                None => true,
            });
        }

        let clamped_limit = limit.clamp(1, self.capacity);
        if slice.len() > clamped_limit {
            slice = slice.split_off(slice.len() - clamped_limit);
        }
        slice
    }
}

/// Computes a fast 16x16 grayscale fingerprint from an RGBA8 pixel buffer.
pub fn compute_fingerprint_rgba(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    if width == 0 || height == 0 || rgba.len() < (width as usize * height as usize * 4) {
        return Vec::new();
    }
    const GRID: u32 = 16;
    let mut out = Vec::with_capacity((GRID * GRID) as usize);
    for gy in 0..GRID {
        let py = ((gy as u64 * height as u64) / GRID as u64).min(height as u64 - 1) as usize;
        for gx in 0..GRID {
            let px = ((gx as u64 * width as u64) / GRID as u64).min(width as u64 - 1) as usize;
            let idx = (py * width as usize + px) * 4;
            let r = rgba[idx] as u32;
            let g = rgba[idx + 1] as u32;
            let b = rgba[idx + 2] as u32;
            let luma = ((299 * r + 587 * g + 114 * b) / 1000) as u8;
            out.push(luma);
        }
    }
    out
}

pub fn compute_change_ratio(previous: Option<&[u8]>, current: &[u8]) -> Option<f64> {
    let prev = previous?;
    if prev.is_empty() || prev.len() != current.len() {
        return None;
    }
    let diff_sum: f64 = prev
        .iter()
        .zip(current.iter())
        .map(|(&a, &b)| (a as f64 - b as f64).abs() / 255.0)
        .sum();
    let ratio = diff_sum / current.len() as f64;
    Some((ratio * 10_000.0).round() / 10_000.0)
}
