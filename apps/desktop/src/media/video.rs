//! Camera capture, and the synthetic moving picture used for tests.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use livekit::webrtc::video_source::native::NativeVideoSource;
use nokhwa::{
    Camera,
    pixel_format::RgbAFormat,
    utils::{
        ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
        Resolution,
    },
};

use super::{Frame, FrameSlot, push_frame, session::Repaint};

#[derive(Debug, Clone, PartialEq)]
pub enum CameraChoice {
    /// Test option (`VIETMEET_SYNTHETIC_MEDIA=1`): a generated moving picture.
    Synthetic(u32),
    Device(CameraIndex),
}

pub fn list_cameras() -> Vec<(String, CameraIndex)> {
    match nokhwa::query(ApiBackend::Auto) {
        Ok(cameras) => cameras
            .iter()
            .map(|c| (c.human_name(), c.index().clone()))
            .collect(),
        Err(e) => {
            log::warn!("camera enumeration failed: {e}");
            Vec::new()
        }
    }
}

/// Held by the capture thread while the device is open, so that a restart waits
/// for the previous capture to release the camera without blocking the UI.
static DEVICE: Mutex<()> = Mutex::new(());

/// A running capture. Dropping it stops the thread and releases the device.
pub struct VideoCapture {
    pub slot: FrameSlot,
    sink: Arc<Mutex<Option<NativeVideoSource>>>,
    error: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
}

impl VideoCapture {
    pub fn start(choice: CameraChoice, repaint: Repaint) -> Self {
        let this = Self {
            slot: FrameSlot::default(),
            sink: Arc::default(),
            error: Arc::default(),
            stop: Arc::default(),
        };
        let (slot, sink, error, stop) = (
            this.slot.clone(),
            this.sink.clone(),
            this.error.clone(),
            this.stop.clone(),
        );
        std::thread::spawn(move || {
            let (on_frame, done) = (repaint.clone(), slot.clone());
            let deliver = move |frame: Frame| {
                if let Some(source) = sink.lock().unwrap().as_ref() {
                    let (w, h) = (frame.width as u32, frame.height as u32);
                    push_frame(source, &frame.rgba, w * 4, w, h, false, 1280);
                }
                slot.put(frame);
                on_frame();
            };
            match choice {
                CameraChoice::Synthetic(seed) => synthetic(seed, &stop, deliver),
                CameraChoice::Device(index) => {
                    let _device = DEVICE.lock().unwrap_or_else(|e| e.into_inner());
                    if let Err(e) = camera(index, &stop, deliver) {
                        log::warn!("camera failed: {e}");
                        *error.lock().unwrap() = Some(e);
                        repaint();
                    }
                    log::info!("camera released");
                }
            }
            done.clear();
        });
        this
    }

    /// Start (or stop) feeding a LiveKit source.
    pub fn publish_to(&self, source: Option<NativeVideoSource>) {
        *self.sink.lock().unwrap() = source;
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
}

impl Drop for VideoCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn camera(index: CameraIndex, stop: &AtomicBool, deliver: impl Fn(Frame)) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let preferred = CameraFormat::new(Resolution::new(1280, 720), FrameFormat::MJPEG, 30);
    let mut camera = Camera::new(
        index.clone(),
        RequestedFormat::new::<RgbAFormat>(RequestedFormatType::Closest(preferred)),
    )
    .or_else(|_| {
        // Cameras without MJPEG reject the request above; take whatever they offer.
        Camera::new(
            index,
            RequestedFormat::new::<RgbAFormat>(RequestedFormatType::AbsoluteHighestFrameRate),
        )
    })
    .map_err(|e| e.to_string())?;
    camera.open_stream().map_err(|e| e.to_string())?;
    let mut failures = 0;
    while !stop.load(Ordering::Relaxed) {
        match camera.frame().and_then(|f| f.decode_image::<RgbAFormat>()) {
            Ok(image) => {
                failures = 0;
                let (width, height) = (image.width() as usize, image.height() as usize);
                deliver(Frame {
                    width,
                    height,
                    rgba: image.into_raw(),
                });
            }
            Err(e) => {
                failures += 1;
                if failures > 30 {
                    return Err(e.to_string());
                }
                std::thread::sleep(Duration::from_millis(33));
            }
        }
    }
    let _ = camera.stop_stream();
    Ok(())
}

const SYNTH_W: usize = 640;
const SYNTH_H: usize = 360;

/// A coloured background with a sweeping bar and a bouncing square.
pub(crate) fn synthetic_frame(seed: u32, tick: u64) -> Frame {
    const COLORS: [[u8; 3]; 6] = [
        [0x1d, 0x6a, 0x96],
        [0x8e, 0x3f, 0x8c],
        [0x0f, 0x6e, 0x5c],
        [0xa8, 0x50, 0x1f],
        [0x4b, 0x55, 0xb8],
        [0x5d, 0x6b, 0x1c],
    ];
    let bg = COLORS[seed as usize % COLORS.len()];
    let mut rgba = [bg[0], bg[1], bg[2], 255].repeat(SYNTH_W * SYNTH_H);
    let mut fill = |x: usize, y: usize, w: usize, h: usize, c: [u8; 4]| {
        for row in y..(y + h).min(SYNTH_H) {
            for col in x..(x + w).min(SYNTH_W) {
                rgba[(row * SYNTH_W + col) * 4..][..4].copy_from_slice(&c);
            }
        }
    };
    let bounce = |step: u64, range: usize| {
        let p = (step % (2 * range as u64)) as usize;
        if p < range { p } else { 2 * range - p - 1 }
    };
    fill(
        (tick * 9 % SYNTH_W as u64) as usize,
        0,
        24,
        SYNTH_H,
        [255, 255, 255, 255],
    );
    let x = bounce(tick * 13 + seed as u64 * 97, SYNTH_W - 90);
    let y = bounce(tick * 7 + seed as u64 * 53, SYNTH_H - 90);
    fill(x, y, 90, 90, [0xfd, 0xe6, 0x8a, 255]);
    Frame {
        width: SYNTH_W,
        height: SYNTH_H,
        rgba,
    }
}

fn synthetic(seed: u32, stop: &AtomicBool, deliver: impl Fn(Frame)) {
    let start = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let tick = start.elapsed().as_millis() as u64 / 66;
        deliver(synthetic_frame(seed, tick));
        std::thread::sleep(Duration::from_millis(66));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_picture_moves_and_differs_by_seed() {
        assert_ne!(synthetic_frame(1, 0).rgba, synthetic_frame(1, 5).rgba);
        assert_ne!(synthetic_frame(1, 0).rgba, synthetic_frame(2, 0).rgba);
    }
}
