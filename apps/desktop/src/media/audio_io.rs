//! Microphone capture and speaker playback outside WebRTC, as 48 kHz mono `i16`.
//!
//! WebRTC's device audio gives the application no microphone samples, so the recorder, the
//! pre-join level meter, the speaker test and "noise suppression off" open the device themselves.
//! Linux loads `libpulse-simple` at run time (no development headers needed to build);
//! Windows and macOS use `cpal`.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;

pub const RATE: u32 = 48_000;
/// 10 ms, the unit WebRTC's audio processing works on.
pub const FRAME: usize = 480;

/// A running capture; dropping it closes the device.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Open `device` (the default one when unknown or `None`) and call `sink` with 10 ms frames.
    /// The error says why the microphone could not be opened.
    pub fn start(
        device: Option<String>,
        sink: impl FnMut(&[i16]) + Send + 'static,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (ready_tx, ready) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("mic-capture".into())
            .spawn(move || backend::capture(device, &stopped, ready_tx, sink))
            .map_err(|e| e.to_string())?;
        match ready.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                thread: Some(thread),
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("capture thread ended".into()),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Play `samples` once on `device` without blocking the caller.
pub fn play(device: Option<String>, samples: Vec<i16>) {
    std::thread::spawn(move || {
        if let Err(e) = backend::play(device, &samples) {
            log::warn!("could not play on the speaker: {e}");
        }
    });
}

/// The "Thử loa" sound: two short soft notes.
pub fn chime() -> Vec<i16> {
    let note = |hz: f32| {
        let len = RATE as usize / 4;
        (0..len).map(move |i| {
            let fade = ((len - i) as f32 / len as f32).min(i as f32 / 480.0);
            ((i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * fade * 9000.0) as i16
        })
    };
    note(660.0).chain(note(880.0)).collect()
}

/// Loudness of a frame for the level meter, 0..=1.
pub fn level(frame: &[i16]) -> f32 {
    let peak = frame.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    // Speech peaks sit far below full scale; the square root keeps quiet voices visible.
    (f32::from(peak) / 16_000.0).min(1.0).sqrt()
}

/// Turns device audio (interleaved, any rate) into mono 48 kHz frames of 10 ms.
#[cfg(any(test, not(target_os = "linux")))]
struct Framer {
    channels: usize,
    /// Input samples per output sample.
    step: f64,
    position: f64,
    last: f32,
    frame: Vec<i16>,
}

#[cfg(any(test, not(target_os = "linux")))]
impl Framer {
    fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            step: f64::from(rate) / f64::from(RATE),
            position: 0.0,
            last: 0.0,
            frame: Vec::with_capacity(FRAME),
        }
    }

    fn push(&mut self, data: &[f32], sink: &mut impl FnMut(&[i16])) {
        for chunk in data.chunks_exact(self.channels) {
            let mono = chunk.iter().sum::<f32>() / self.channels as f32;
            // `position` is where the next output sample lies between `last` and `mono`.
            while self.position < 1.0 {
                let value = self.last + (mono - self.last) * self.position as f32;
                self.frame
                    .push((value.clamp(-1.0, 1.0) * 32767.0) as i16);
                if self.frame.len() == FRAME {
                    sink(&self.frame);
                    self.frame.clear();
                }
                self.position += self.step;
            }
            self.position -= 1.0;
            self.last = mono;
        }
    }
}

#[cfg(target_os = "linux")]
mod backend {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    };

    use libloading::Library;

    use super::{FRAME, RATE};

    #[repr(C)]
    struct SampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct BufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    const S16LE: c_int = 3;
    const PLAYBACK: c_int = 1;
    const RECORD: c_int = 2;

    type New = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        c_int,
        *const c_char,
        *const c_char,
        *const SampleSpec,
        *const c_void,
        *const BufferAttr,
        *mut c_int,
    ) -> *mut c_void;
    type Transfer = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int;
    type Write = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int;
    type Drain = unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int;
    type Free = unsafe extern "C" fn(*mut c_void);

    struct Stream {
        library: Library,
        handle: *mut c_void,
    }

    impl Stream {
        fn open(direction: c_int, device: Option<&str>) -> Result<Self, String> {
            // SAFETY: the library is PulseAudio's simple API; its initialisers have no
            // preconditions, and the signatures above match `pulse/simple.h`.
            let library =
                unsafe { Library::new("libpulse-simple.so.0") }.map_err(|e| e.to_string())?;
            let new = unsafe { library.get::<New>(b"pa_simple_new\0") }.map_err(|e| e.to_string())?;
            let spec = SampleSpec {
                format: S16LE,
                rate: RATE,
                channels: 1,
            };
            // Small capture fragments, so the meter and the recording do not lag.
            let attr = BufferAttr {
                maxlength: u32::MAX,
                tlength: u32::MAX,
                prebuf: u32::MAX,
                minreq: u32::MAX,
                fragsize: (FRAME * 2) as u32,
            };
            let name = c"VietMeet";
            let device = device.and_then(|d| CString::new(d).ok());
            let open = |device: *const c_char| {
                let mut error = 0;
                // SAFETY: every pointer is valid for the call; NULL selects the defaults.
                let handle = unsafe {
                    new(
                        std::ptr::null(),
                        name.as_ptr(),
                        direction,
                        device,
                        name.as_ptr(),
                        &spec,
                        std::ptr::null(),
                        &attr,
                        &mut error,
                    )
                };
                if handle.is_null() {
                    Err(format!("PulseAudio error {error}"))
                } else {
                    Ok(handle)
                }
            };
            // WebRTC's device id is not always a PulseAudio name: fall back to the default.
            let handle = match &device {
                Some(device) => open(device.as_ptr()).or_else(|_| open(std::ptr::null())),
                None => open(std::ptr::null()),
            }?;
            drop(new);
            Ok(Self { library, handle })
        }
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            // SAFETY: `handle` came from `pa_simple_new` and is freed once.
            if let Ok(free) = unsafe { self.library.get::<Free>(b"pa_simple_free\0") } {
                unsafe { free(self.handle) };
            }
        }
    }

    pub fn capture(
        device: Option<String>,
        stop: &AtomicBool,
        ready: Sender<Result<(), String>>,
        mut sink: impl FnMut(&[i16]),
    ) {
        let stream = match Stream::open(RECORD, device.as_deref()) {
            Ok(stream) => stream,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        // SAFETY: signature of `pa_simple_read`.
        let read = match unsafe { stream.library.get::<Transfer>(b"pa_simple_read\0") } {
            Ok(read) => read,
            Err(e) => {
                let _ = ready.send(Err(e.to_string()));
                return;
            }
        };
        let _ = ready.send(Ok(()));
        let mut frame = [0i16; FRAME];
        while !stop.load(Ordering::Relaxed) {
            let mut error = 0;
            // SAFETY: the buffer holds exactly the number of bytes asked for.
            let status = unsafe {
                read(
                    stream.handle,
                    frame.as_mut_ptr().cast(),
                    FRAME * 2,
                    &mut error,
                )
            };
            if status < 0 {
                log::warn!("microphone read failed: PulseAudio error {error}");
                break;
            }
            sink(&frame);
        }
    }

    pub fn play(device: Option<String>, samples: &[i16]) -> Result<(), String> {
        let stream = Stream::open(PLAYBACK, device.as_deref())?;
        // SAFETY: signatures of `pa_simple_write` and `pa_simple_drain`.
        let write = unsafe { stream.library.get::<Write>(b"pa_simple_write\0") }
            .map_err(|e| e.to_string())?;
        let drain = unsafe { stream.library.get::<Drain>(b"pa_simple_drain\0") }
            .map_err(|e| e.to_string())?;
        let mut error = 0;
        // SAFETY: the pointer and byte length describe `samples`.
        unsafe {
            if write(
                stream.handle,
                samples.as_ptr().cast(),
                std::mem::size_of_val(samples),
                &mut error,
            ) < 0
                || drain(stream.handle, &mut error) < 0
            {
                return Err(format!("PulseAudio error {error}"));
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod backend {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    };
    use std::time::Duration;

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, Sample, SampleFormat, SizedSample};

    use super::{Framer, RATE};

    fn named(devices: impl Iterator<Item = cpal::Device>, wanted: &str) -> Option<cpal::Device> {
        devices.into_iter().find(|d| {
            d.description()
                .is_ok_and(|info| wanted.contains(info.name()) || info.name().contains(wanted))
        })
    }

    fn input<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        mut framer: Framer,
        mut sink: impl FnMut(&[i16]) + Send + 'static,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        device
            .build_input_stream(
                config,
                move |data: &[T], _: &cpal::InputCallbackInfo| {
                    let data: Vec<f32> = data.iter().map(|s| f32::from_sample(*s)).collect();
                    framer.push(&data, &mut sink);
                },
                |e| log::warn!("microphone stream: {e}"),
                None,
            )
            .map_err(|e| e.to_string())
    }

    fn open(
        device: Option<String>,
        sink: impl FnMut(&[i16]) + Send + 'static,
    ) -> Result<cpal::Stream, String> {
        let host = cpal::default_host();
        let device = device
            .and_then(|wanted| named(host.input_devices().ok()?, &wanted))
            .or_else(|| host.default_input_device())
            .ok_or("no microphone")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let config = supported.config();
        let framer = Framer::new(config.sample_rate, config.channels);
        let stream = match supported.sample_format() {
            SampleFormat::F32 => input::<f32>(&device, &config, framer, sink),
            SampleFormat::I16 => input::<i16>(&device, &config, framer, sink),
            SampleFormat::I32 => input::<i32>(&device, &config, framer, sink),
            SampleFormat::U16 => input::<u16>(&device, &config, framer, sink),
            other => Err(format!("unsupported sample format {other}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(stream)
    }

    pub fn capture(
        device: Option<String>,
        stop: &AtomicBool,
        ready: Sender<Result<(), String>>,
        sink: impl FnMut(&[i16]) + Send + 'static,
    ) {
        match open(device, sink) {
            Ok(_stream) => {
                let _ = ready.send(Ok(()));
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            Err(e) => {
                let _ = ready.send(Err(e));
            }
        }
    }

    fn output<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        samples: Vec<i16>,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample + FromSample<f32>,
    {
        let channels = usize::from(config.channels.max(1));
        let step = f64::from(RATE) / f64::from(config.sample_rate);
        let mut position = 0.0f64;
        device
            .build_output_stream(
                config,
                move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                    for frame in data.chunks_mut(channels) {
                        let value = samples
                            .get(position as usize)
                            .map_or(0.0, |s| f32::from(*s) / 32768.0);
                        position += step;
                        frame.fill(T::from_sample(value));
                    }
                },
                |e| log::warn!("speaker stream: {e}"),
                None,
            )
            .map_err(|e| e.to_string())
    }

    pub fn play(device: Option<String>, samples: &[i16]) -> Result<(), String> {
        let host = cpal::default_host();
        let device = device
            .and_then(|wanted| named(host.output_devices().ok()?, &wanted))
            .or_else(|| host.default_output_device())
            .ok_or("no speaker")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let config = supported.config();
        let length = Duration::from_secs_f32(samples.len() as f32 / RATE as f32);
        let samples = samples.to_vec();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => output::<f32>(&device, &config, samples),
            SampleFormat::I16 => output::<i16>(&device, &config, samples),
            SampleFormat::I32 => output::<i32>(&device, &config, samples),
            SampleFormat::U16 => output::<u16>(&device, &config, samples),
            other => Err(format!("unsupported sample format {other}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        std::thread::sleep(length + Duration::from_millis(100));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framer_downmixes_and_resamples_to_10ms_frames() {
        let mut framer = Framer::new(44_100, 2);
        let mut frames = Vec::new();
        // One second of stereo at 44.1 kHz.
        framer.push(&vec![0.5; 44_100 * 2], &mut |f: &[i16]| {
            assert_eq!(f.len(), FRAME);
            frames.push(f.to_vec());
        });
        assert!((99..=100).contains(&frames.len()), "{}", frames.len());
        assert_eq!(frames[50][10], (0.5f32 * 32767.0) as i16);
    }

    #[test]
    fn level_grows_with_loudness_and_chime_is_short() {
        assert_eq!(level(&[0; 480]), 0.0);
        assert!(level(&[1000; 480]) < level(&[8000; 480]));
        assert_eq!(level(&[i16::MIN; 480]), 1.0);
        assert_eq!(chime().len(), RATE as usize / 2);
    }
}
