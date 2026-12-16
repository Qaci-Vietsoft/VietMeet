//! Local recording (design.md §3.9): the composed meeting stage and the mixed audio, encoded as
//! VP8 and Opus into a WebM file on this computer.
//!
//! Encoders and muxer are pure Rust: `vp8-encoder` (MIT or Apache-2.0, with BSD-3-Clause parts
//! from libvpx), `unsafe-libopus` (BSD-3-Clause, libopus transpiled) and `webm-muxer` (MIT or
//! Apache-2.0). VP8 and Opus are royalty-free.
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, RecvTimeoutError},
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use livekit::webrtc::{native::yuv_helper, video_frame::I420Buffer};
use webm_muxer::{AudioTrack, Muxer, Options, TrackId, VideoCodec, VideoTrack};

use crate::media::audio_io::{FRAME, RATE};

pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
/// Frames taken from the stage per second (design.md: at most 15).
pub const FPS: u32 = 10;
/// 20 ms of audio, one Opus packet.
const PACKET: usize = FRAME * 2;
const VIDEO_BITRATE: u32 = 1_500_000;
/// The encoder's delay at 48 kHz, stored in the file so players skip it.
const PRE_SKIP: u16 = 312;
/// Audio waiting to be mixed is dropped beyond this, so a fast source cannot drift.
const MAX_QUEUED: usize = RATE as usize / 2;

/// Adds up audio that arrives from several places at their own pace.
#[derive(Default)]
pub struct Mixer {
    sources: HashMap<String, VecDeque<i16>>,
}

impl Mixer {
    pub fn push(&mut self, source: &str, samples: &[i16]) {
        let queue = self.sources.entry(source.to_owned()).or_default();
        queue.extend(samples);
        let extra = queue.len().saturating_sub(MAX_QUEUED);
        queue.drain(..extra);
    }

    /// The next `count` samples of everyone together; a source with nothing is silent.
    pub fn take(&mut self, count: usize) -> Vec<i16> {
        let mut mix = vec![0i32; count];
        for queue in self.sources.values_mut() {
            for (out, sample) in mix.iter_mut().zip(queue.drain(..count.min(queue.len()))) {
                *out += i32::from(sample);
            }
        }
        self.sources.retain(|_, queue| !queue.is_empty());
        mix.into_iter()
            .map(|s| s.clamp(i16::MIN.into(), i16::MAX.into()) as i16)
            .collect()
    }

    pub fn clear(&mut self) {
        self.sources.clear();
    }
}

/// Where the meeting's audio meets: the session and the microphone capture put it in, the
/// recorder takes it out.
pub struct AudioBus {
    pub mix: Arc<Mutex<Mixer>>,
    /// Something is listening; otherwise audio is not kept.
    pub recording: AtomicBool,
    /// The meeting microphone is on: a muted person is not recorded.
    pub mic_open: AtomicBool,
    /// The meeting captures the microphone itself (noise suppression off) and feeds [`mic`].
    ///
    /// [`mic`]: AudioBus::mic
    pub own_capture: AtomicBool,
    /// What the others say while it does: the echo canceller's reference.
    far_end: Mutex<Option<Mixer>>,
}

impl Default for AudioBus {
    fn default() -> Self {
        Self {
            mix: Default::default(),
            recording: AtomicBool::new(false),
            mic_open: AtomicBool::new(true),
            own_capture: AtomicBool::new(false),
            far_end: Mutex::new(None),
        }
    }
}

impl AudioBus {
    /// Audio of another participant.
    pub fn remote(&self, source: &str, samples: &[i16]) {
        if let Some(far_end) = self.far_end.lock().unwrap().as_mut() {
            far_end.push(source, samples);
        }
        self.record(source, samples);
    }

    /// My own microphone.
    pub fn mic(&self, samples: &[i16]) {
        if self.mic_open.load(Ordering::Relaxed) {
            self.record("mic", samples);
        }
    }

    fn record(&self, source: &str, samples: &[i16]) {
        if self.recording.load(Ordering::Relaxed) {
            self.mix.lock().unwrap().push(source, samples);
        }
    }

    /// Start or stop keeping what the others say for the echo canceller.
    pub fn keep_far_end(&self, keep: bool) {
        *self.far_end.lock().unwrap() = keep.then(Mixer::default);
    }

    /// The next `count` samples the speakers play.
    pub fn far_end(&self, count: usize) -> Vec<i16> {
        match self.far_end.lock().unwrap().as_mut() {
            Some(far_end) => far_end.take(count),
            None => vec![0; count],
        }
    }
}

/// A picture of the stage, tightly packed RGBA.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The planes of a `WIDTH`×`HEIGHT` I420 image with the picture fitted in the middle of black.
fn letterbox(picture: &Picture) -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let (width, height) = (picture.width & !1, picture.height & !1);
    if width < 2 || height < 2 {
        return None;
    }
    if picture.rgba.len() < picture.width as usize * picture.height as usize * 4 {
        return None;
    }
    let mut source = I420Buffer::new(width, height);
    let (sy, su, sv) = source.strides();
    let (y, u, v) = source.data_mut();
    // libyuv names formats by word order: "ABGR" is R,G,B,A in memory.
    yuv_helper::abgr_to_i420(
        &picture.rgba,
        picture.width * 4,
        y,
        sy,
        u,
        su,
        v,
        sv,
        width as i32,
        height as i32,
    );
    let scale = f64::min(
        f64::from(WIDTH) / f64::from(width),
        f64::from(HEIGHT) / f64::from(height),
    );
    let fitted = |side: u32, max: u32| ((f64::from(side) * scale) as u32 & !1).clamp(2, max);
    let (w, h) = (fitted(width, WIDTH), fitted(height, HEIGHT));
    let scaled = source.scale(w as i32, h as i32);
    let (ssy, ssu, ssv) = scaled.strides();
    let (y, u, v) = scaled.data();

    let size = (WIDTH * HEIGHT) as usize;
    let (mut oy, mut ou, mut ov) = (
        vec![16u8; size],
        vec![128u8; size / 4],
        vec![128u8; size / 4],
    );
    let (left, top) = (((WIDTH - w) / 2) & !1, ((HEIGHT - h) / 2) & !1);
    let blit = |out: &mut [u8], stride: u32, data: &[u8], from: u32, shift: u32| {
        for row in 0..(h >> shift) {
            let at = (((top >> shift) + row) * stride + (left >> shift)) as usize;
            let start = (row * from) as usize;
            let len = (w >> shift) as usize;
            out[at..at + len].copy_from_slice(&data[start..start + len]);
        }
    };
    blit(&mut oy, WIDTH, y, ssy, 0);
    blit(&mut ou, WIDTH / 2, u, ssu, 1);
    blit(&mut ov, WIDTH / 2, v, ssv, 1);
    Some((oy, ou, ov))
}

struct Opus(*mut unsafe_libopus::OpusEncoder);

// SAFETY: the encoder state is owned by this value and only used through `&mut self`.
unsafe impl Send for Opus {}

impl Opus {
    fn new() -> io::Result<Self> {
        let mut error = 0;
        // SAFETY: valid rate, channel count and application; `error` is writable.
        let encoder = unsafe {
            unsafe_libopus::opus_encoder_create(
                RATE as i32,
                1,
                unsafe_libopus::OPUS_APPLICATION_AUDIO,
                &mut error,
            )
        };
        if encoder.is_null() || error != 0 {
            return Err(io::Error::other(format!("Opus encoder error {error}")));
        }
        Ok(Self(encoder))
    }

    fn encode(&mut self, samples: &[i16]) -> io::Result<Vec<u8>> {
        debug_assert_eq!(samples.len(), PACKET);
        let mut out = vec![0u8; 4000];
        // SAFETY: the pointers and lengths describe `samples` and `out`; mono.
        let length = unsafe {
            unsafe_libopus::opus_encode(
                self.0,
                samples.as_ptr(),
                PACKET as i32,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        let length = usize::try_from(length)
            .map_err(|_| io::Error::other(format!("Opus encoder error {length}")))?;
        out.truncate(length);
        Ok(out)
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        // SAFETY: created by `opus_encoder_create`, destroyed once.
        unsafe { unsafe_libopus::opus_encoder_destroy(self.0) };
    }
}

fn muxing(error: webm_muxer::Error) -> io::Error {
    match error {
        webm_muxer::Error::Io(e) => e,
        other => io::Error::other(other.to_string()),
    }
}

/// Encodes into any seekable output. Times are the audio clock, so tracks stay in order.
pub struct Writer<W: Write + Seek> {
    muxer: Muxer<W>,
    video: TrackId,
    audio: TrackId,
    vp8: vp8_encoder::Encoder,
    opus: Opus,
    packets: u64,
    last_video: Option<u64>,
}

impl<W: Write + Seek> Writer<W> {
    pub fn new(out: W) -> io::Result<Self> {
        let mut muxer = Muxer::new_seekable(out, Options::new()).map_err(muxing)?;
        let video = muxer
            .add_video_track(VideoTrack::new(VideoCodec::Vp8, WIDTH, HEIGHT))
            .map_err(muxing)?;
        let audio = muxer
            .add_audio_track(AudioTrack::opus(1, PRE_SKIP))
            .map_err(muxing)?;
        let config = vp8_encoder::EncoderConfig::new(WIDTH, HEIGHT, FPS, VIDEO_BITRATE)
            .with_keyframe_interval(Some(FPS * 5));
        let vp8 = vp8_encoder::Encoder::new(config).map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Self {
            muxer,
            video,
            audio,
            vp8,
            opus: Opus::new()?,
            packets: 0,
            last_video: None,
        })
    }

    /// Length of the audio written so far.
    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.packets * 20)
    }

    /// One 20 ms packet of audio.
    pub fn audio(&mut self, samples: &[i16]) -> io::Result<()> {
        let data = self.opus.encode(samples)?;
        let at = self.duration().as_nanos() as u64;
        self.muxer
            .write_frame(self.audio, &data, at, true)
            .map_err(muxing)?;
        self.packets += 1;
        Ok(())
    }

    /// The stage as it looks now. Frames stay on screen until the next one.
    pub fn picture(&mut self, picture: &Picture) -> io::Result<()> {
        let Some((y, u, v)) = letterbox(picture) else {
            return Ok(());
        };
        // Not before the audio already written, and after the last picture.
        let at = (self.duration().as_nanos() as u64)
            .saturating_sub(20_000_000)
            .max(self.last_video.map_or(0, |t| t + 1_000_000));
        let frame = vp8_decoder::Picture {
            width: WIDTH,
            height: HEIGHT,
            y: &y,
            u: &u,
            v: &v,
            y_stride: WIDTH as usize,
            uv_stride: WIDTH as usize / 2,
        };
        let encoded = self
            .vp8
            .encode(&frame, false)
            .map_err(|e| io::Error::other(e.to_string()))?;
        if let Some(encoded) = encoded {
            self.muxer
                .write_frame(self.video, &encoded.data, at, encoded.keyframe)
                .map_err(muxing)?;
            self.last_video = Some(at);
        }
        Ok(())
    }

    /// Push buffered bytes to disk, so what is written stays playable.
    pub fn flush(&mut self) -> io::Result<()> {
        self.muxer.flush().map_err(muxing)
    }

    /// Write the duration and seek index.
    pub fn finish(self) -> io::Result<()> {
        let mut out = self.muxer.finish().map_err(muxing)?;
        out.flush()
    }
}

/// Why a recording ended before the user stopped it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    DiskFull,
    Other(String),
}

impl Failure {
    fn of(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull
            | io::ErrorKind::QuotaExceeded
            | io::ErrorKind::FileTooLarge => Failure::DiskFull,
            _ => Failure::Other(error.to_string()),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Failure::DiskFull => {
                "Ổ đĩa đã đầy nên VietMeet dừng ghi hình. Phần đã ghi vẫn được giữ.".to_owned()
            }
            Failure::Other(_) => {
                "Không ghi tiếp được vào tệp nên VietMeet dừng ghi hình. Phần đã ghi vẫn được giữ."
                    .to_owned()
            }
        }
    }
}

enum Input {
    Picture(Picture),
    Stop,
}

/// Hands pictures to a running recording; dropped when the encoder is behind or gone.
pub struct Feed(mpsc::SyncSender<Input>);

impl Feed {
    pub fn picture(&self, picture: Picture) {
        let _ = self.0.try_send(Input::Picture(picture));
    }
}

/// Where the encoder thread writes.
pub trait Output: Write + Seek + Send {}
impl<T: Write + Seek + Send> Output for T {}

/// A recording running on its own thread.
pub struct Recorder {
    pub path: PathBuf,
    input: mpsc::SyncSender<Input>,
    failure: Arc<Mutex<Option<Failure>>>,
    thread: Option<JoinHandle<()>>,
    started: Instant,
}

/// `VietMeet-<code>-<yyyymmdd-hhmmss>.webm`, never an existing file.
pub fn file_path(folder: &Path, code: &str, now: chrono::DateTime<chrono::Local>) -> PathBuf {
    let code: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let stem = format!("VietMeet-{code}-{}", now.format("%Y%m%d-%H%M%S"));
    let mut path = folder.join(format!("{stem}.webm"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = folder.join(format!("{stem}-{n}.webm"));
    }
    path
}

impl Recorder {
    /// Create the file in `folder` and start encoding the audio of `mixer`.
    pub fn start(folder: &Path, code: &str, mixer: Arc<Mutex<Mixer>>) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let path = file_path(folder, code, chrono::Local::now());
        let file = File::options().write(true).create_new(true).open(&path)?;
        Self::with_output(path, BufWriter::new(file), mixer)
    }

    pub fn with_output(
        path: PathBuf,
        out: impl Output + 'static,
        mixer: Arc<Mutex<Mixer>>,
    ) -> io::Result<Self> {
        let writer = Writer::new(out)?;
        mixer.lock().unwrap().clear();
        // Two pictures may wait; a slow machine drops frames instead of queueing them.
        let (input, inputs) = mpsc::sync_channel(2);
        let failure = Arc::new(Mutex::new(None));
        let failed = failure.clone();
        let started = Instant::now();
        let thread = std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || {
                if let Err(e) = encode(writer, inputs, mixer, started) {
                    log::warn!("recording stopped: {e}");
                    *failed.lock().unwrap() = Some(Failure::of(&e));
                }
            })?;
        Ok(Self {
            path,
            input,
            failure,
            thread: Some(thread),
            started,
        })
    }

    /// Where the pictures of the stage go.
    pub fn feed(&self) -> Feed {
        Feed(self.input.clone())
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Set once the recording could not go on.
    pub fn failure(&self) -> Option<Failure> {
        self.failure.lock().unwrap().clone()
    }

    /// Finish the file and wait for it.
    pub fn stop(mut self) -> Option<Failure> {
        self.close();
        self.failure()
    }

    fn close(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = self.input.send(Input::Stop);
            let _ = thread.join();
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close();
    }
}

fn encode<W: Write + Seek>(
    mut writer: Writer<W>,
    inputs: mpsc::Receiver<Input>,
    mixer: Arc<Mutex<Mixer>>,
    started: Instant,
) -> io::Result<()> {
    let mut flushed = Duration::ZERO;
    loop {
        let input = inputs.recv_timeout(Duration::from_millis(20));
        // Audio follows the wall clock; where nobody speaks it is silence.
        while writer.duration() + Duration::from_millis(20) <= started.elapsed() {
            let samples = mixer.lock().unwrap().take(PACKET);
            writer.audio(&samples)?;
        }
        match input {
            Ok(Input::Picture(picture)) => writer.picture(&picture)?,
            Ok(Input::Stop) | Err(RecvTimeoutError::Disconnected) => return writer.finish(),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if writer.duration() - flushed >= Duration::from_secs(1) {
            flushed = writer.duration();
            writer.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, SeekFrom};

    use super::*;

    fn picture(shade: u8) -> Picture {
        let (width, height) = (800u32, 500u32);
        let rgba = (0..width * height)
            .flat_map(|i| [shade, (i % width / 4) as u8, (i / width / 4) as u8, 255])
            .collect();
        Picture {
            width,
            height,
            rgba,
        }
    }

    fn tone() -> Vec<i16> {
        (0..PACKET)
            .map(|i| {
                ((i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 8000.0) as i16
            })
            .collect()
    }

    fn write<W: Write + Seek>(writer: &mut Writer<W>, seconds: u64) -> io::Result<()> {
        for packet in 0..seconds * 50 {
            writer.audio(&tone())?;
            if packet % 5 == 0 {
                writer.picture(&picture((packet % 250) as u8))?;
            }
        }
        Ok(())
    }

    /// `ffprobe`'s view of a file, when it is installed (CI runners may not have it).
    fn probe(path: &Path) -> Option<String> {
        let out = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-count_frames",
                "-show_entries",
                "stream=codec_name,width,height,nb_read_frames:format=duration",
                "-of",
                "compact",
            ])
            .arg(path)
            .output()
            .ok()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    #[test]
    fn mixer_adds_sources_and_fills_silence() {
        let mut mixer = Mixer::default();
        mixer.push("a", &[100, 200, 30000]);
        mixer.push("b", &[1, 2, 30000, 4]);
        assert_eq!(mixer.take(5), [101, 202, i16::MAX, 4, 0]);
        assert_eq!(mixer.take(2), [0, 0]);
        mixer.push("a", &vec![1; MAX_QUEUED * 2]);
        assert_eq!(mixer.sources["a"].len(), MAX_QUEUED);
    }

    #[test]
    fn a_short_synthetic_recording_is_a_playable_webm() {
        let path = std::env::temp_dir().join(format!("vm-rec-{}.webm", std::process::id()));
        let mut writer = Writer::new(BufWriter::new(File::create(&path).unwrap())).unwrap();
        write(&mut writer, 3).unwrap();
        writer.finish().unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(&data[..4], &[0x1A, 0x45, 0xDF, 0xA3]);
        for codec in [&b"V_VP8"[..], b"A_OPUS"] {
            assert!(data.windows(codec.len()).any(|w| w == codec));
        }
        if let Some(info) = probe(&path) {
            assert!(
                info.contains("codec_name=vp8|width=1280|height=720"),
                "{info}"
            );
            assert!(info.contains("codec_name=opus"), "{info}");
            assert!(
                info.contains("duration=3.0") || info.contains("duration=2.9"),
                "{info}"
            );
        }
        std::fs::remove_file(path).unwrap();
    }

    /// Fails with "no space left" after `room` bytes, like a full disk.
    struct SmallDisk {
        data: Arc<Mutex<Cursor<Vec<u8>>>>,
        room: u64,
    }

    impl Write for SmallDisk {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut data = self.data.lock().unwrap();
            if data.position() + buf.len() as u64 > self.room {
                return Err(io::ErrorKind::StorageFull.into());
            }
            data.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Seek for SmallDisk {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.data.lock().unwrap().seek(pos)
        }
    }

    #[test]
    fn a_full_disk_stops_the_recording_and_keeps_what_was_written() {
        let data = Arc::new(Mutex::new(Cursor::new(Vec::new())));
        let disk = SmallDisk {
            data: data.clone(),
            room: 60_000,
        };
        let mixer = Arc::new(Mutex::new(Mixer::default()));
        let recorder = Recorder::with_output(PathBuf::from("small.webm"), disk, mixer).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while recorder.failure().is_none() {
            assert!(Instant::now() < deadline, "the disk never filled");
            recorder
                .feed()
                .picture(picture((recorder.elapsed().as_millis() % 200) as u8));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(recorder.stop(), Some(Failure::DiskFull));
        let written = data.lock().unwrap().get_ref().clone();
        assert!(written.len() > 10_000, "{}", written.len());
        let path = std::env::temp_dir().join(format!("vm-full-{}.webm", std::process::id()));
        std::fs::write(&path, written).unwrap();
        // A cut file has no duration, but its whole clusters still decode.
        if let Ok(out) = std::process::Command::new("ffprobe")
            .args(["-v", "quiet", "-show_entries", "stream=codec_name"])
            .arg(&path)
            .output()
        {
            assert!(String::from_utf8_lossy(&out.stdout).contains("vp8"));
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn file_names_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("vm-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = chrono::Local::now();
        let first = file_path(&dir, "abc-12/../x", now);
        assert_eq!(first.parent(), Some(dir.as_path()));
        std::fs::write(&first, b"x").unwrap();
        assert_ne!(file_path(&dir, "abc-12/../x", now), first);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
