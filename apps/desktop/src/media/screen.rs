//! Screen and window capture through libwebrtc's desktop capturer.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use livekit::webrtc::{
    desktop_capturer::{
        CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
    },
    video_source::native::NativeVideoSource,
};

use super::{Frame, FrameSlot, push_frame, session::Repaint};

#[derive(Debug, Clone)]
pub struct Source {
    pub id: u64,
    pub title: String,
    pub window: bool,
}

/// What the user picked. `System` leaves the choice to the OS picker.
#[derive(Debug, Clone)]
pub enum ShareTarget {
    Source(Source),
    System,
}

fn wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// macOS (ScreenCaptureKit) and Wayland (desktop portal) choose the source in
/// their own dialog; elsewhere the app lists screens and windows itself.
pub fn uses_system_picker() -> bool {
    cfg!(target_os = "macos") || wayland()
}

fn capturer(window: bool) -> Option<DesktopCapturer> {
    let mut kind = if window {
        DesktopCaptureSourceType::Window
    } else {
        DesktopCaptureSourceType::Screen
    };
    #[cfg(target_os = "linux")]
    if wayland() {
        kind = DesktopCaptureSourceType::Generic;
    }
    let mut options = DesktopCapturerOptions::new(kind);
    options.set_include_cursor(true);
    DesktopCapturer::new(options)
}

/// Some X11 programs store UTF-8 bytes in a Latin-1 window title, which libwebrtc
/// then encodes a second time. Undo that; other titles are returned unchanged.
fn repair_title(title: String) -> String {
    title
        .chars()
        .map(|c| u8::try_from(u32::from(c)).ok())
        .collect::<Option<Vec<u8>>>()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or(title)
}

/// Screens first, then windows. Blocking: call off the UI thread.
pub fn list_sources() -> Vec<Source> {
    let mut sources = Vec::new();
    for window in [false, true] {
        let Some(capturer) = capturer(window) else {
            continue;
        };
        for (index, source) in capturer.get_source_list().into_iter().enumerate() {
            // Platforms name screens "screen" or not at all.
            let mut title = if window {
                repair_title(source.title())
            } else {
                format!("Màn hình {}", index + 1)
            };
            if title.trim().is_empty() {
                title = format!("Cửa sổ {}", index + 1);
            }
            // Sharing our own window only produces a hall of mirrors.
            if window && title.starts_with("VietMeet") {
                continue;
            }
            sources.push(Source {
                id: source.id(),
                title,
                window,
            });
        }
    }
    sources
}

/// A running screen capture; dropping it stops the thread.
pub struct ScreenCapture {
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    pub preview: FrameSlot,
}

impl ScreenCapture {
    pub fn start(target: ShareTarget, sink: NativeVideoSource, repaint: Repaint) -> Self {
        let this = Self {
            stop: Arc::default(),
            ended: Arc::default(),
            preview: FrameSlot::default(),
        };
        let (stop, ended, preview) = (this.stop.clone(), this.ended.clone(), this.preview.clone());
        std::thread::spawn(move || {
            run(target, sink, &stop, &ended, preview, repaint);
            log::info!("screen capture stopped");
        });
        this
    }

    /// True once the shared window is gone or capture cannot start.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(
    target: ShareTarget,
    sink: NativeVideoSource,
    stop: &AtomicBool,
    ended: &Arc<AtomicBool>,
    preview: FrameSlot,
    repaint: Repaint,
) {
    let window = matches!(&target, ShareTarget::Source(s) if s.window);
    let Some(mut capturer) = capturer(window) else {
        ended.store(true, Ordering::Relaxed);
        return;
    };
    let source = match target {
        ShareTarget::System => None,
        ShareTarget::Source(wanted) => {
            let found = capturer
                .get_source_list()
                .into_iter()
                .find(|s| s.id() == wanted.id);
            if found.is_none() {
                ended.store(true, Ordering::Relaxed);
                return;
            }
            found
        }
    };
    let failed = ended.clone();
    capturer.start_capture(source, move |result| match result {
        Ok(frame) => {
            let (w, h) = (frame.width() as u32, frame.height() as u32);
            let stride = frame.stride();
            let data = frame.data();
            push_frame(&sink, data, stride, w, h, true, 1920);
            // The preview is only for this window: skip it while nothing paints it.
            if !preview.wants_frame() {
                return;
            }
            preview.put(Frame {
                width: w as usize,
                height: h as usize,
                rgba: data
                    .chunks(stride as usize)
                    .take(h as usize)
                    .flat_map(|row| row[..w as usize * 4].as_chunks::<4>().0)
                    .flat_map(|p| [p[2], p[1], p[0], 255])
                    .collect(),
            });
            repaint();
        }
        Err(CaptureError::Permanent) => failed.store(true, Ordering::Relaxed),
        Err(CaptureError::Temporary) => {}
    });
    while !stop.load(Ordering::Relaxed) && !ended.load(Ordering::Relaxed) {
        capturer.capture_frame();
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::repair_title;

    #[test]
    fn double_encoded_titles_are_repaired_and_others_kept() {
        let broken: String = "Cửa sổ".bytes().map(char::from).collect();
        assert_eq!(repair_title(broken), "Cửa sổ");
        for title in ["Cửa sổ", "Terminal", "Café", "Ünïcode"] {
            assert_eq!(repair_title(title.into()), title);
        }
    }
}
