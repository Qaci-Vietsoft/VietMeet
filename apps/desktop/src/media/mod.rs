//! Frames shared between capture/decoder threads and the UI, plus pixel conversion.
pub mod screen;
pub mod session;
pub mod video;

use std::sync::{Arc, Mutex};

use livekit::webrtc::{
    native::yuv_helper,
    video_frame::{I420Buffer, VideoBuffer, VideoFrame, VideoRotation},
    video_source::native::NativeVideoSource,
};

pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
struct Latest {
    seq: u64,
    frame: Option<Arc<Frame>>,
}

/// Latest-frame-only mailbox: slow consumers drop frames instead of queueing them.
#[derive(Clone, Default)]
pub struct FrameSlot(Arc<Mutex<Latest>>);

impl FrameSlot {
    pub fn put(&self, frame: Frame) {
        let mut latest = self.0.lock().unwrap();
        latest.seq += 1;
        latest.frame = Some(Arc::new(frame));
    }

    pub fn clear(&self) {
        let mut latest = self.0.lock().unwrap();
        latest.seq += 1;
        latest.frame = None;
    }

    /// Frames delivered so far (used to tell a live tile from a frozen one).
    pub fn seq(&self) -> u64 {
        self.0.lock().unwrap().seq
    }

    pub fn latest(&self) -> Option<(u64, Arc<Frame>)> {
        let latest = self.0.lock().unwrap();
        latest.frame.clone().map(|f| (latest.seq, f))
    }
}

/// Publish an RGBA (or, with `bgra`, BGRA) picture, scaled down to fit `max_width`.
pub(crate) fn push_frame(
    source: &NativeVideoSource,
    pixels: &[u8],
    stride: u32,
    width: u32,
    height: u32,
    bgra: bool,
    max_width: u32,
) {
    // I420 subsamples chroma 2x2; keep dimensions even.
    let (width, height) = (width & !1, height & !1);
    if width == 0 || height == 0 {
        return;
    }
    let mut buffer = I420Buffer::new(width, height);
    let (sy, su, sv) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    // libyuv names formats by word order: "ABGR" is R,G,B,A in memory, "ARGB" is B,G,R,A.
    let convert = if bgra {
        yuv_helper::argb_to_i420
    } else {
        yuv_helper::abgr_to_i420
    };
    convert(
        pixels,
        stride,
        y,
        sy,
        u,
        su,
        v,
        sv,
        width as i32,
        height as i32,
    );
    if width > max_width {
        let h = (height as u64 * max_width as u64 / width as u64) as i32 & !1;
        buffer = buffer.scale(max_width as i32, h);
    }
    source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
}

pub(crate) fn i420_to_frame(buffer: &I420Buffer) -> Frame {
    let (width, height) = (buffer.width(), buffer.height());
    let mut rgba = vec![0; width as usize * height as usize * 4];
    let (sy, su, sv) = buffer.strides();
    let (y, u, v) = buffer.data();
    yuv_helper::i420_to_abgr(
        y,
        sy,
        u,
        su,
        v,
        sv,
        &mut rgba,
        width * 4,
        width as i32,
        height as i32,
    );
    Frame {
        width: width as usize,
        height: height as usize,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_keeps_only_the_latest_frame() {
        let slot = FrameSlot::default();
        assert!(slot.latest().is_none());
        for width in [1, 2] {
            slot.put(Frame {
                width,
                height: 1,
                rgba: vec![0; width * 4],
            });
        }
        let (seq, frame) = slot.latest().unwrap();
        assert_eq!((seq, frame.width), (2, 2));
        slot.clear();
        assert!(slot.latest().is_none());
    }
}
