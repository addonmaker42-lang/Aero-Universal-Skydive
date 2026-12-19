//! Frame gating for low-memory devices: throttling and screen-change detection.
//!
//! Operates on raw RGBA8 buffers handed over by the Android bridge. It keeps only
//! a tiny grayscale thumbnail between frames and never retains full frames.

use thiserror::Error;

#[derive(Debug, Clone, Copy)]
pub struct RawFrame<'a> {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major, no padding: `width * height * 4` bytes.
    pub rgba: &'a [u8],
    pub timestamp_ms: u64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VisionError {
    #[error("frame has zero width or height")]
    EmptyFrame,
    #[error("buffer length {got} does not match {width}x{height} RGBA ({expected})")]
    BadBuffer { got: usize, expected: usize, width: u32, height: u32 },
}

impl RawFrame<'_> {
    fn check(&self) -> Result<(), VisionError> {
        if self.width == 0 || self.height == 0 {
            return Err(VisionError::EmptyFrame);
        }
        let expected = self.width as usize * self.height as usize * 4;
        if self.rgba.len() != expected {
            return Err(VisionError::BadBuffer {
                got: self.rgba.len(),
                expected,
                width: self.width,
                height: self.height,
            });
        }
        Ok(())
    }
}

/// Size that fits within `max_edge` on the longer side, preserving aspect ratio.
/// Never upscales and never returns a zero dimension.
pub fn fit_within(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest == 0 || max_edge == 0 || longest <= max_edge {
        return (width, height);
    }
    let scale = max_edge as f64 / longest as f64;
    let w = ((width as f64 * scale).round() as u32).max(1);
    let h = ((height as f64 * scale).round() as u32).max(1);
    (w, h)
}

/// Average-luma thumbnail of `tw` x `th` cells, sampling with a stride so cost
/// stays low on large screens.
pub fn thumbnail_gray(f: &RawFrame<'_>, tw: u32, th: u32) -> Result<Vec<u8>, VisionError> {
    f.check()?;
    let (tw, th) = (tw.max(1), th.max(1));
    let (w, h) = (f.width as usize, f.height as usize);
    let mut out = Vec::with_capacity((tw * th) as usize);
    for ty in 0..th as usize {
        let y0 = ty * h / th as usize;
        let y1 = (((ty + 1) * h) / th as usize).max(y0 + 1).min(h);
        let ystep = ((y1 - y0) / 4).max(1);
        for tx in 0..tw as usize {
            let x0 = tx * w / tw as usize;
            let x1 = (((tx + 1) * w) / tw as usize).max(x0 + 1).min(w);
            let xstep = ((x1 - x0) / 4).max(1);
            let (mut sum, mut n) = (0u64, 0u64);
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let i = (y * w + x) * 4;
                    let (r, g, b) = (f.rgba[i] as u64, f.rgba[i + 1] as u64, f.rgba[i + 2] as u64);
                    sum += (299 * r + 587 * g + 114 * b) / 1000;
                    n += 1;
                    x += xstep;
                }
                y += ystep;
            }
            out.push((sum / n.max(1)) as u8);
        }
    }
    Ok(out)
}

/// Mean absolute difference between equal-length thumbnails, normalised to 0..=1.
pub fn difference(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    let total: u64 = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u64).sum();
    total as f32 / (a.len() as f32 * 255.0)
}

#[derive(Debug, Clone)]
pub struct GateConfig {
    /// Minimum time between forwarded frames (1000 / max fps).
    pub min_interval_ms: u64,
    pub thumb_w: u32,
    pub thumb_h: u32,
    /// Normalised difference below which a frame counts as unchanged.
    pub change_threshold: f32,
    /// Forward an unchanged frame anyway after this long (None = never).
    pub keepalive_ms: Option<u64>,
}

impl Default for GateConfig {
    fn default() -> Self {
        Self {
            min_interval_ms: 500,
            thumb_w: 24,
            thumb_h: 48,
            change_threshold: 0.01,
            keepalive_ms: Some(5_000),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateDecision {
    Send,
    SkipThrottled,
    SkipUnchanged,
}

pub struct FrameGate {
    cfg: GateConfig,
    last_sent_ms: Option<u64>,
    last_thumb: Option<Vec<u8>>,
}

impl FrameGate {
    pub fn new(cfg: GateConfig) -> Self {
        Self { cfg, last_sent_ms: None, last_thumb: None }
    }

    /// Forget the previous frame (e.g. at session start) so the next one is sent.
    pub fn reset(&mut self) {
        self.last_sent_ms = None;
        self.last_thumb = None;
    }

    pub fn offer(&mut self, f: &RawFrame<'_>) -> Result<GateDecision, VisionError> {
        f.check()?;
        let age = self.last_sent_ms.map(|t| f.timestamp_ms.saturating_sub(t));
        // Cheap throttle check first: skip all pixel work when too soon.
        if matches!(age, Some(a) if a < self.cfg.min_interval_ms) {
            return Ok(GateDecision::SkipThrottled);
        }
        let thumb = thumbnail_gray(f, self.cfg.thumb_w, self.cfg.thumb_h)?;
        let stale = match (age, self.cfg.keepalive_ms) {
            (Some(a), Some(k)) => a >= k,
            _ => false,
        };
        let unchanged = self
            .last_thumb
            .as_deref()
            .map(|prev| difference(prev, &thumb) < self.cfg.change_threshold)
            .unwrap_or(false);
        if unchanged && !stale {
            return Ok(GateDecision::SkipUnchanged);
        }
        self.last_sent_ms = Some(f.timestamp_ms);
        self.last_thumb = Some(thumb);
        Ok(GateDecision::Send)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, v: u8) -> Vec<u8> {
        let mut b = vec![v; (w * h * 4) as usize];
        for px in b.chunks_mut(4) {
            px[3] = 255;
        }
        b
    }

    fn frame(buf: &[u8], w: u32, h: u32, t: u64) -> RawFrame<'_> {
        RawFrame { width: w, height: h, rgba: buf, timestamp_ms: t }
    }

    #[test]
    fn fit_within_keeps_aspect_and_never_upscales() {
        assert_eq!(fit_within(1080, 2400, 1200), (540, 1200));
        assert_eq!(fit_within(800, 600, 1200), (800, 600));
        assert_eq!(fit_within(10_000, 1, 100), (100, 1));
        assert_eq!(fit_within(0, 0, 100), (0, 0));
    }

    #[test]
    fn rejects_bad_buffers() {
        let b = vec![0u8; 10];
        assert_eq!(
            thumbnail_gray(&frame(&b, 4, 4, 0), 2, 2),
            Err(VisionError::BadBuffer { got: 10, expected: 64, width: 4, height: 4 })
        );
        assert_eq!(thumbnail_gray(&frame(&[], 0, 4, 0), 2, 2), Err(VisionError::EmptyFrame));
    }

    #[test]
    fn thumbnail_reflects_content() {
        // left half black, right half white
        let (w, h) = (8u32, 4u32);
        let mut b = solid(w, h, 0);
        for y in 0..h {
            for x in 4..w {
                let i = ((y * w + x) * 4) as usize;
                b[i..i + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let t = thumbnail_gray(&frame(&b, w, h, 0), 2, 1).unwrap();
        assert_eq!(t, vec![0, 255]);
    }

    #[test]
    fn first_frame_is_sent_and_duplicates_are_skipped() {
        let b = solid(100, 200, 40);
        let mut g = FrameGate::new(GateConfig::default());
        assert_eq!(g.offer(&frame(&b, 100, 200, 0)).unwrap(), GateDecision::Send);
        assert_eq!(g.offer(&frame(&b, 100, 200, 100)).unwrap(), GateDecision::SkipThrottled);
        assert_eq!(g.offer(&frame(&b, 100, 200, 600)).unwrap(), GateDecision::SkipUnchanged);
    }

    #[test]
    fn changed_screen_is_sent() {
        let a = solid(100, 200, 40);
        let b = solid(100, 200, 200);
        let mut g = FrameGate::new(GateConfig::default());
        g.offer(&frame(&a, 100, 200, 0)).unwrap();
        assert_eq!(g.offer(&frame(&b, 100, 200, 600)).unwrap(), GateDecision::Send);
        // ...and the new screen becomes the baseline.
        assert_eq!(g.offer(&frame(&b, 100, 200, 1200)).unwrap(), GateDecision::SkipUnchanged);
    }

    #[test]
    fn keepalive_resends_a_static_screen() {
        let a = solid(50, 50, 90);
        let mut g = FrameGate::new(GateConfig::default());
        g.offer(&frame(&a, 50, 50, 0)).unwrap();
        assert_eq!(g.offer(&frame(&a, 50, 50, 4_999)).unwrap(), GateDecision::SkipUnchanged);
        assert_eq!(g.offer(&frame(&a, 50, 50, 5_000)).unwrap(), GateDecision::Send);
    }

    #[test]
    fn keepalive_can_be_disabled_and_reset_forces_send() {
        let a = solid(50, 50, 90);
        let cfg = GateConfig { keepalive_ms: None, ..GateConfig::default() };
        let mut g = FrameGate::new(cfg);
        g.offer(&frame(&a, 50, 50, 0)).unwrap();
        assert_eq!(g.offer(&frame(&a, 50, 50, 60_000)).unwrap(), GateDecision::SkipUnchanged);
        g.reset();
        assert_eq!(g.offer(&frame(&a, 50, 50, 60_001)).unwrap(), GateDecision::Send);
    }

    #[test]
    fn small_noise_is_ignored() {
        let a = solid(100, 100, 100);
        let b = solid(100, 100, 101);
        let mut g = FrameGate::new(GateConfig::default());
        g.offer(&frame(&a, 100, 100, 0)).unwrap();
        assert_eq!(g.offer(&frame(&b, 100, 100, 600)).unwrap(), GateDecision::SkipUnchanged);
    }

    #[test]
    fn throttled_frames_skip_pixel_work() {
        // A malformed buffer is still rejected, but a valid throttled frame is cheap.
        let a = solid(10, 10, 1);
        let mut g = FrameGate::new(GateConfig::default());
        g.offer(&frame(&a, 10, 10, 0)).unwrap();
        assert!(g.offer(&frame(&a[..8], 10, 10, 10)).is_err());
    }
}
