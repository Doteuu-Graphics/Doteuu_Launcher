//! Moving server icons and banners (Core MANIFEST_V1 §7.8, E-017): animated GIF and WebP.
//!
//! A worker thread decodes one frame at a time, scales it down to the size it is shown at and
//! hands it to the UI at the frame's own delay. Short animations are kept in memory after the
//! first loop; long ones are decoded again each loop so memory stays small. The thread sleeps
//! (parked, no polling) while paused, and ends when the screen stops listening.

use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::Thread,
    time::{Duration, Instant},
};

use bytes::Bytes;
use image::{AnimationDecoder, RgbaImage, codecs::gif::GifDecoder, codecs::webp::WebPDecoder, imageops};

/// Frames of one loop are kept in memory below this size (bytes of pixels)
const KEEP_IN_MEMORY: usize = 48 * 1024 * 1024;
/// Fastest frame rate shown (GIFs often ask for 0 or 10ms delays)
const MIN_DELAY: Duration = Duration::from_millis(33);

/// One decoded frame, RGBA, not premultiplied
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Bytes,
}

/// True for a GIF or WebP with more than one frame
pub fn is_animated(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"GIF8") {
        return GifDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.into_frames().take(2).count() > 1);
    }
    if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return WebPDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.has_animation());
    }
    false
}

/// Shared between the screen and the worker
struct Control {
    paused: AtomicBool,
    stop: AtomicBool,
}

/// A running animation. Dropping it stops the worker.
pub struct Player {
    control: Arc<Control>,
    thread: Thread,
}

impl Player {
    /// Starts decoding `bytes`; frames no larger than `max` (width, height) go to `send`, which
    /// returns false once nobody listens any more.
    pub fn start(bytes: Bytes, max: (u32, u32), send: impl Fn(Frame) -> bool + Send + 'static) -> Self {
        let control = Arc::new(Control { paused: AtomicBool::new(false), stop: AtomicBool::new(false) });
        let worker = control.clone();
        let handle = std::thread::Builder::new()
            .name("dot-anim".into())
            .spawn(move || run(&bytes, max, &worker, &send))
            .expect("animation thread starts");
        Self { control, thread: handle.thread().clone() }
    }

    /// Pauses or resumes (a paused worker is parked and uses no CPU)
    pub fn set_paused(&self, paused: bool) {
        self.control.paused.store(paused, Ordering::Relaxed);
        if !paused {
            self.thread.unpark();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
        self.thread.unpark();
    }
}

/// Frames of `bytes`, decoded lazily
fn frames(bytes: &[u8]) -> Option<image::Frames<'_>> {
    if bytes.starts_with(b"GIF8") {
        GifDecoder::new(Cursor::new(bytes)).ok().map(|d| d.into_frames())
    } else {
        WebPDecoder::new(Cursor::new(bytes)).ok().map(|d| d.into_frames())
    }
}

fn fit(image: RgbaImage, max: (u32, u32)) -> Frame {
    let (w, h) = image.dimensions();
    let scale = (max.0 as f32 / w as f32).min(max.1 as f32 / h as f32);
    let image = if scale < 1. {
        let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
        imageops::resize(&image, nw, nh, imageops::FilterType::Triangle)
    } else {
        image
    };
    let (width, height) = image.dimensions();
    Frame { width, height, pixels: Bytes::from(image.into_raw()) }
}

/// Waits until `at`, or while paused; false when told to stop
fn wait(control: &Control, at: Instant) -> bool {
    loop {
        if control.stop.load(Ordering::Relaxed) {
            return false;
        }
        if control.paused.load(Ordering::Relaxed) {
            std::thread::park();
            continue;
        }
        let now = Instant::now();
        if now >= at {
            return true;
        }
        std::thread::park_timeout(at - now);
    }
}

fn run(bytes: &[u8], max: (u32, u32), control: &Control, send: &dyn Fn(Frame) -> bool) {
    let mut kept: Vec<(Frame, Duration)> = Vec::new();
    let mut kept_size = 0usize;
    let mut keep = true;
    let mut next = Instant::now();
    // first loop: decode, show, and keep while small
    loop {
        let Some(decoded) = frames(bytes) else { return };
        let mut any = false;
        for frame in decoded {
            let Ok(frame) = frame else { break };
            any = true;
            let (num, den) = frame.delay().numer_denom_ms();
            let delay = Duration::from_millis(num.checked_div(den).map_or(100, u64::from)).max(MIN_DELAY);
            let shown = fit(frame.into_buffer(), max);
            if keep {
                kept_size += shown.pixels.len();
                if kept_size > KEEP_IN_MEMORY {
                    keep = false;
                    kept.clear();
                } else {
                    kept.push((shown.clone(), delay));
                }
            }
            if !wait(control, next) || !send(shown) {
                return;
            }
            next = Instant::now().max(next) + delay;
        }
        if !any {
            return;
        }
        if keep && !kept.is_empty() {
            break;
        }
    }
    // later loops of a short animation: from memory
    loop {
        for (frame, delay) in &kept {
            if !wait(control, next) || !send(frame.clone()) {
                return;
            }
            next = Instant::now().max(next) + *delay;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame as ImageFrame, codecs::gif::GifEncoder};

    fn gif(frames: usize) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut out);
            for i in 0..frames {
                let img = RgbaImage::from_pixel(8, 4, image::Rgba([i as u8 * 40, 0, 0, 255]));
                enc.encode_frame(ImageFrame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(40, 1))).unwrap();
            }
        }
        out
    }

    /// A real moving WebP (e.g. one the Publisher made from a video): `DLT_WEBP=<file>`
    #[test]
    #[ignore]
    fn plays_a_real_webp() {
        let path = std::env::var("DLT_WEBP").expect("DLT_WEBP");
        let bytes = std::fs::read(path).unwrap();
        assert!(is_animated(&bytes));
        let (tx, rx) = std::sync::mpsc::channel::<Frame>();
        let started = Instant::now();
        let _player = Player::start(Bytes::from(bytes), (1280, 720), move |f| tx.send(f).is_ok());
        let mut frames = 0;
        while let Ok(f) = rx.recv_timeout(Duration::from_secs(5)) {
            assert!(f.width <= 1280 && f.height <= 720);
            frames += 1;
            if frames == 30 {
                break;
            }
        }
        assert_eq!(frames, 30);
        eprintln!("30 frames in {:?}", started.elapsed());
    }

    #[test]
    fn tells_animated_from_still() {
        assert!(is_animated(&gif(3)));
        assert!(!is_animated(&gif(1)));
        assert!(!is_animated(b"\x89PNG\r\n\x1a\n...."));
    }

    #[test]
    fn plays_scaled_frames_and_stops_when_dropped() {
        let (tx, rx) = std::sync::mpsc::channel::<Frame>();
        let player = Player::start(Bytes::from(gif(3)), (4, 4), move |f| tx.send(f).is_ok());
        let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // 8×4 scaled into 4×4 keeps the shape: 4×2
        assert_eq!((first.width, first.height), (4, 2));
        assert_eq!(first.pixels.len(), 4 * 2 * 4);
        // it loops: more frames than the GIF has
        for _ in 0..5 {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        player.set_paused(true);
        std::thread::sleep(Duration::from_millis(150));
        while rx.try_recv().is_ok() {}
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "paused: no frames");
        player.set_paused(false);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(player);
        std::thread::sleep(Duration::from_millis(150));
        while rx.try_recv().is_ok() {}
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "stopped: no frames");
    }
}
