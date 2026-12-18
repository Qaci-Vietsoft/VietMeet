//! One LiveKit meeting: publishes local media, subscribes to the others and
//! mirrors the room into a [`View`] the UI reads every frame.
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc as std_mpsc,
};
use std::time::Duration;

use futures_util::StreamExt;
use livekit::{
    PlatformAudio, PlayoutDeviceId, RecordingDeviceId, Room, RoomEvent, RoomOptions,
    options::TrackPublishOptions,
    participant::Participant,
    track::{LocalAudioTrack, LocalTrack, LocalVideoTrack, RemoteTrack, TrackSource},
    webrtc::{
        audio_frame::AudioFrame,
        audio_source::{AudioSourceOptions, RtcAudioSource, native::NativeAudioSource},
        audio_stream::native::NativeAudioStream,
        native::apm::AudioProcessingModule,
        video_frame::VideoBuffer,
        video_source::{RtcVideoSource, VideoResolution, native::NativeVideoSource},
        video_stream::native::NativeVideoStream,
    },
};
use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle};

use crate::recording::AudioBus;

use super::{
    FrameSlot,
    audio_io::{Capture, RATE},
    i420_to_frame,
    screen::{ScreenCapture, ShareTarget},
    video::{CameraChoice, VideoCapture},
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Connecting,
    Connected,
    Reconnecting,
    /// Could not connect, or the connection was lost for good.
    Failed,
    Closed,
}

/// How my own connection is doing (LiveKit connection quality).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    #[default]
    Good,
    /// Video may pause to keep audio.
    Poor,
    /// Nothing gets through; LiveKit keeps trying.
    Lost,
}

#[derive(Clone, PartialEq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub mic_on: bool,
    pub cam_on: bool,
    pub speaking: bool,
    pub video: Option<FrameSlot>,
}

#[derive(Clone, PartialEq)]
pub struct Share {
    pub owner: String,
    pub mine: bool,
    pub video: FrameSlot,
}

#[derive(Clone, Default, PartialEq)]
pub struct View {
    pub status: Status,
    /// Remote participants, ordered by identity so tiles do not jump around.
    pub peers: Vec<Peer>,
    pub mic_on: bool,
    pub cam_on: bool,
    pub mic_available: bool,
    pub camera_available: bool,
    pub local_video: Option<FrameSlot>,
    pub share: Option<Share>,
    pub sharing: bool,
    /// The server took away the right to share the screen (role changed).
    pub share_denied: bool,
    pub quality: Quality,
    /// My microphone is cleaned of background noise.
    pub noise_suppression: bool,
    pub notice: Option<String>,
}

pub enum Audio {
    /// Test option: a tone is sent, received audio is only measured, no device is opened.
    Synthetic(u32),
    Platform {
        audio: PlatformAudio,
        microphone: Option<RecordingDeviceId>,
        /// The same microphone, as our own capture opens it.
        microphone_name: Option<String>,
        speaker: Option<PlayoutDeviceId>,
    },
    None,
}

pub struct Setup {
    pub url: String,
    pub token: String,
    pub mic_on: bool,
    pub cam_on: bool,
    pub camera: Option<CameraChoice>,
    pub audio: Audio,
    /// Off, the meeting captures the microphone itself to leave the noise in.
    pub noise_suppression: bool,
    /// Gets the meeting's audio while a recording runs.
    pub bus: Arc<AudioBus>,
}

pub enum Command {
    Mic(bool),
    Camera(bool),
    Share(ShareTarget),
    StopShare,
    /// Change devices without leaving the meeting.
    SelectMicrophone(RecordingDeviceId, Option<String>),
    SelectSpeaker(PlayoutDeviceId),
    SelectCamera(CameraChoice),
    NoiseSuppression(bool),
    Leave,
}

pub type Repaint = Arc<dyn Fn() + Send + Sync>;

pub struct Session {
    view: Arc<Mutex<View>>,
    commands: mpsc::UnboundedSender<Command>,
    done: std_mpsc::Receiver<()>,
}

impl Session {
    pub fn start(runtime: &Handle, setup: Setup, repaint: Repaint) -> Self {
        let view = Arc::new(Mutex::new(View {
            mic_on: setup.mic_on,
            cam_on: setup.cam_on,
            noise_suppression: setup.noise_suppression,
            ..Default::default()
        }));
        let (commands, receiver) = mpsc::unbounded_channel();
        let (done_tx, done) = std_mpsc::channel();
        let shared = view.clone();
        runtime.spawn(async move {
            run(setup, shared, receiver, repaint.clone()).await;
            let _ = done_tx.send(());
            repaint();
        });
        Self {
            view,
            commands,
            done,
        }
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap().clone()
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Leave and wait for the room to close (used when the window is closing).
    pub fn leave_and_wait(&self) {
        self.send(Command::Leave);
        let _ = self.done.recv_timeout(Duration::from_secs(3));
    }
}

/// A task that is aborted when its handle is dropped.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Local {
    setup_camera: Option<CameraChoice>,
    capture: Option<VideoCapture>,
    camera_source: Option<NativeVideoSource>,
    screen: Option<ScreenCapture>,
    mic_on: bool,
    cam_on: bool,
    mic_published: bool,
    audio: Audio,
    bus: Arc<AudioBus>,
    noise_suppression: bool,
    own_mic: Option<OwnMic>,
    _tone: Option<Task>,
}

/// The audio processing module is used by one capture thread only.
struct Processor(AudioProcessingModule);

// SAFETY: WebRTC's audio processing module may be moved to and used from another thread, and
// this value has a single owner.
unsafe impl Send for Processor {}

impl Processor {
    /// Echo cancellation and gain as usual, without noise suppression.
    fn without_noise_suppression() -> Self {
        Self(AudioProcessingModule::new(true, true, true, false))
    }

    fn process(&mut self, played: &mut [i16], captured: &mut [i16]) {
        let rate = RATE as i32;
        let result = self
            .0
            .process_reverse_stream(played, rate, 1)
            // Rough time from the speaker back into the microphone.
            .and_then(|()| self.0.set_stream_delay_ms(100))
            .and_then(|()| self.0.process_stream(captured, rate, 1));
        if let Err(e) = result {
            log::debug!("audio processing failed: {e}");
        }
    }
}

/// My own microphone capture, used while noise suppression is off.
struct OwnMic {
    _capture: Capture,
    _forward: Task,
    bus: Arc<AudioBus>,
}

impl Drop for OwnMic {
    fn drop(&mut self) {
        self.bus.own_capture.store(false, Ordering::Relaxed);
        self.bus.keep_far_end(false);
    }
}

fn open_own_mic(
    device: Option<String>,
    bus: Arc<AudioBus>,
) -> Result<(NativeAudioSource, OwnMic), String> {
    let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 100);
    let (frames, mut queue) = mpsc::channel::<Vec<i16>>(16);
    let mut processor = Processor::without_noise_suppression();
    let meeting = bus.clone();
    bus.keep_far_end(true);
    let capture = Capture::start(device, move |frame| {
        let mut captured = frame.to_vec();
        let mut played = meeting.far_end(captured.len());
        processor.process(&mut played, &mut captured);
        meeting.mic(&captured);
        // A stalled sender drops sound instead of delaying it.
        let _ = frames.try_send(captured);
    })
    .inspect_err(|_| bus.keep_far_end(false))?;
    bus.own_capture.store(true, Ordering::Relaxed);
    let target = source.clone();
    let forward = Task(tokio::spawn(async move {
        while let Some(data) = queue.recv().await {
            let samples = data.len() as u32;
            let frame = AudioFrame {
                data: data.into(),
                sample_rate: RATE,
                num_channels: 1,
                samples_per_channel: samples,
            };
            if target.capture_frame(&frame).await.is_err() {
                break;
            }
        }
    }));
    Ok((
        source,
        OwnMic {
            _capture: capture,
            _forward: forward,
            bus,
        },
    ))
}

fn options(source: TrackSource) -> TrackPublishOptions {
    TrackPublishOptions {
        source,
        // The camera goes out in three layers so each receiver (and a weak link) gets one that
        // fits; the screen has a single layer (see `start_share`).
        simulcast: true,
        ..Default::default()
    }
}

/// `TrackSource::SCREEN_SHARE` of the LiveKit protocol (the enum is not re-exported).
const SCREEN_SHARE_SOURCE: i32 = 3;

/// Whether a LiveKit permission update still lets me publish the screen: an empty source list
/// means every source, otherwise `screen_share` must be in it.
fn screen_allowed(can_publish: bool, sources: &[i32]) -> bool {
    can_publish && (sources.is_empty() || sources.contains(&SCREEN_SHARE_SOURCE))
}

async fn publish_mic(room: &Room, local: &mut Local) -> Result<(), String> {
    let source = match &local.audio {
        Audio::None => return Ok(()),
        Audio::Platform {
            audio,
            microphone,
            microphone_name,
            speaker,
        } => {
            if let Some(id) = microphone
                && let Err(e) = audio.set_recording_device(id)
            {
                log::warn!("could not select the microphone: {e}");
            }
            if let Some(id) = speaker
                && let Err(e) = audio.set_playout_device(id)
            {
                log::warn!("could not select the speaker: {e}");
            }
            let own = (!local.noise_suppression)
                .then(|| open_own_mic(microphone_name.clone(), local.bus.clone()))
                .and_then(|own| {
                    own.map_err(|e| log::warn!("could not capture the microphone: {e}"))
                        .ok()
                });
            match own {
                Some((native, own)) => {
                    local.own_mic = Some(own);
                    RtcAudioSource::Native(native)
                }
                // Better with noise suppression than without a microphone.
                None => audio.rtc_source(),
            }
        }
        Audio::Synthetic(seed) => {
            let native = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 100);
            let bus = local.bus.clone();
            local._tone = Some(Task(tokio::spawn(tone(native.clone(), *seed, bus))));
            RtcAudioSource::Native(native)
        }
    };
    let track = LocalAudioTrack::create_audio_track("microphone", source);
    if !local.mic_on {
        track.mute();
    }
    room.local_participant()
        .publish_track(LocalTrack::Audio(track), options(TrackSource::Microphone))
        .await
        .map_err(|e| e.to_string())?;
    local.mic_published = true;
    Ok(())
}

async fn unpublish(room: &Room, source: TrackSource) {
    for publication in room.local_participant().track_publications().values() {
        if publication.source() == source
            && let Err(e) = room
                .local_participant()
                .unpublish_track(&publication.sid())
                .await
        {
            log::warn!("could not unpublish a track: {e}");
        }
    }
}

/// Publish the microphone again, for a changed device or processing.
async fn republish_mic(room: &Room, local: &mut Local) -> Result<(), String> {
    unpublish(room, TrackSource::Microphone).await;
    local.own_mic = None;
    local.mic_published = false;
    publish_mic(room, local).await
}

async fn publish_camera(room: &Room, local: &mut Local) -> Result<(), String> {
    if local.camera_source.is_some() || local.setup_camera.is_none() {
        return Ok(());
    }
    let source = NativeVideoSource::new(
        VideoResolution {
            width: 1280,
            height: 720,
        },
        false,
    );
    let track =
        LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source.clone()));
    if !local.cam_on {
        track.mute();
    }
    room.local_participant()
        .publish_track(LocalTrack::Video(track), options(TrackSource::Camera))
        .await
        .map_err(|e| e.to_string())?;
    if let Some(capture) = &local.capture {
        capture.publish_to(Some(source.clone()));
    }
    local.camera_source = Some(source);
    Ok(())
}

fn set_muted(room: &Room, source: TrackSource, muted: bool) {
    for publication in room.local_participant().track_publications().values() {
        if publication.source() == source {
            if muted {
                publication.mute();
            } else {
                publication.unmute();
            }
        }
    }
}

async fn stop_share(room: &Room, local: &mut Local) {
    if local.screen.take().is_none() {
        return;
    }
    unpublish(room, TrackSource::Screenshare).await;
}

async fn start_share(
    room: &Room,
    local: &mut Local,
    target: ShareTarget,
    repaint: Repaint,
) -> Result<(), String> {
    stop_share(room, local).await;
    let source = NativeVideoSource::new(
        VideoResolution {
            width: 1920,
            height: 1080,
        },
        true,
    );
    let track =
        LocalVideoTrack::create_video_track("screen", RtcVideoSource::Native(source.clone()));
    let mut publish = options(TrackSource::Screenshare);
    publish.simulcast = false;
    room.local_participant()
        .publish_track(LocalTrack::Video(track), publish)
        .await
        .map_err(|e| e.to_string())?;
    local.screen = Some(ScreenCapture::start(target, source, repaint));
    Ok(())
}

async fn tone(source: NativeAudioSource, seed: u32, bus: Arc<AudioBus>) {
    let step = std::f32::consts::TAU * (330.0 + 110.0 * (seed % 6) as f32) / 48_000.0;
    let mut phase = 0.0f32;
    let mut interval = tokio::time::interval(Duration::from_millis(10));
    loop {
        interval.tick().await;
        let samples: Vec<i16> = (0..480)
            .map(|_| {
                phase = (phase + step) % std::f32::consts::TAU;
                (phase.sin() * 3000.0) as i16
            })
            .collect();
        bus.mic(&samples);
        let frame = AudioFrame {
            data: samples.into(),
            sample_rate: 48_000,
            num_channels: 1,
            samples_per_channel: 480,
        };
        if source.capture_frame(&frame).await.is_err() {
            break;
        }
    }
}

fn video_reader(
    track: livekit::webrtc::video_track::RtcVideoTrack,
    slot: FrameSlot,
    from: String,
    repaint: Repaint,
) -> Task {
    Task(tokio::spawn(async move {
        let mut stream = NativeVideoStream::new(track);
        let mut frames = 0u64;
        while let Some(frame) = stream.next().await {
            frames += 1;
            if !slot.wants_frame() {
                continue;
            }
            let mut buffer = frame.buffer.to_i420();
            if buffer.width() > 1920 {
                let height = buffer.height() * 1920 / buffer.width();
                buffer = buffer.scale(1920, height as i32 & !1);
            }
            slot.put(i420_to_frame(&buffer));
            if frames == 1 || frames.is_multiple_of(150) {
                log::info!(
                    "video from {from}: {frames} frames, {}x{}",
                    buffer.width(),
                    buffer.height()
                );
            }
            repaint();
        }
    }))
}

/// Takes a remote participant's audio: for the recording, and (without a playout device, when
/// nothing else consumes it) to say in the log that sound actually arrives.
fn audio_reader(
    track: livekit::webrtc::audio_track::RtcAudioTrack,
    from: String,
    bus: Arc<AudioBus>,
    log_sound: bool,
) -> Task {
    Task(tokio::spawn(async move {
        let mut stream = NativeAudioStream::new(track, 48_000, 1);
        let mut heard = !log_sound;
        while let Some(frame) = stream.next().await {
            if !heard && frame.data.iter().any(|s| s.unsigned_abs() > 500) {
                log::info!("audio from {from}: receiving sound");
                heard = true;
            }
            bus.remote(&from, &frame.data);
        }
    }))
}

fn display_name(name: String, identity: &str) -> String {
    if name.trim().is_empty() {
        identity.to_owned()
    } else {
        name
    }
}

fn refresh(
    view: &Mutex<View>,
    room: &Room,
    local: &Local,
    slots: &HashMap<String, (FrameSlot, Task)>,
) {
    let mut peers = Vec::new();
    let mut share = None;
    for participant in room.remote_participants().into_values() {
        let id = participant.identity().as_str().to_owned();
        let name = display_name(participant.name(), &id);
        let mut peer = Peer {
            id,
            name: name.clone(),
            mic_on: false,
            cam_on: false,
            speaking: Participant::Remote(participant.clone()).is_speaking(),
            video: None,
        };
        for publication in participant.track_publications().into_values() {
            let slot = slots
                .get(publication.sid().as_str())
                .map(|(slot, _)| slot.clone());
            match publication.source() {
                TrackSource::Microphone => peer.mic_on = !publication.is_muted(),
                TrackSource::Camera => {
                    peer.cam_on = !publication.is_muted();
                    peer.video = slot.filter(|_| peer.cam_on);
                }
                TrackSource::Screenshare => {
                    if let Some(video) = slot {
                        share = Some(Share {
                            owner: name.clone(),
                            mine: false,
                            video,
                        });
                    }
                }
                _ => {}
            }
        }
        peers.push(peer);
    }
    peers.sort_by(|a, b| a.id.cmp(&b.id));

    let sharing = local.screen.is_some();
    if let Some(screen) = &local.screen {
        share = Some(Share {
            owner: "Bạn".into(),
            mine: true,
            video: screen.preview.clone(),
        });
    }
    let mut view = view.lock().unwrap();
    view.peers = peers;
    view.share = share;
    view.sharing = sharing;
    view.mic_on = local.mic_on && local.mic_published;
    view.cam_on = local.cam_on && local.capture.is_some();
    view.mic_available = local.mic_published;
    view.camera_available = local.setup_camera.is_some();
    view.local_video = local.capture.as_ref().map(|c| c.slot.clone());
}

fn set_status(view: &Mutex<View>, status: Status) {
    view.lock().unwrap().status = status;
}

fn notice(view: &Mutex<View>, text: impl Into<String>) {
    view.lock().unwrap().notice = Some(text.into());
}

async fn run(
    setup: Setup,
    view: Arc<Mutex<View>>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    repaint: Repaint,
) {
    let mut options = RoomOptions::default();
    // Weak networks: receive only the layers that are shown, and stop sending layers nobody
    // watches (design.md §3.8, M10).
    options.adaptive_stream = true;
    options.dynacast = true;
    options.join_retries = 1;
    options.connect_timeout = Duration::from_secs(10);
    let cancelled = AtomicBool::new(false);
    let connect = Room::connect(&setup.url, &setup.token, options);
    tokio::pin!(connect);
    let connected = loop {
        tokio::select! {
            result = &mut connect => break result,
            command = commands.recv() => {
                if matches!(command, Some(Command::Leave) | None) {
                    // Let the attempt finish so the room can be closed cleanly.
                    cancelled.store(true, Ordering::Relaxed);
                    break connect.await;
                }
            }
        }
    };
    let (room, mut events) = match connected {
        Ok(pair) => pair,
        Err(e) => {
            log::warn!("media connection failed: {e}");
            set_status(&view, Status::Failed);
            return;
        }
    };
    if cancelled.load(Ordering::Relaxed) {
        let _ = room.close().await;
        set_status(&view, Status::Closed);
        return;
    }

    setup.bus.mic_open.store(setup.mic_on, Ordering::Relaxed);
    let mut local = Local {
        capture: setup
            .camera
            .clone()
            .filter(|_| setup.cam_on)
            .map(|choice| VideoCapture::start(choice, repaint.clone())),
        setup_camera: setup.camera,
        camera_source: None,
        screen: None,
        mic_on: setup.mic_on,
        cam_on: setup.cam_on,
        mic_published: false,
        audio: setup.audio,
        bus: setup.bus,
        noise_suppression: setup.noise_suppression,
        own_mic: None,
        _tone: None,
    };
    if let Err(e) = publish_mic(&room, &mut local).await {
        log::warn!("could not publish the microphone: {e}");
        notice(&view, "Không gửi được âm thanh từ mic.");
    }
    if let Err(e) = publish_camera(&room, &mut local).await {
        log::warn!("could not publish the camera: {e}");
        notice(&view, "Không gửi được hình từ camera.");
    }

    // Keyed by track sid; dropping an entry stops its reader.
    let mut slots: HashMap<String, (FrameSlot, Task)> = HashMap::new();
    let mut meters: HashMap<String, Task> = HashMap::new();
    refresh(&view, &room, &local, &slots);
    set_status(&view, Status::Connected);
    repaint();
    log::info!("joined room {}", room.name());

    let mut shown = view.lock().unwrap().clone();
    let mut tick = tokio::time::interval(Duration::from_millis(300));
    let mut lost = false;
    loop {
        tokio::select! {
            event = events.recv() => match event {
                None => { lost = true; break; }
                Some(RoomEvent::Disconnected { reason }) => {
                    log::warn!("disconnected: {reason:?}");
                    lost = true;
                    break;
                }
                Some(RoomEvent::Reconnecting) => set_status(&view, Status::Reconnecting),
                Some(RoomEvent::Reconnected) => {
                    let mut view = view.lock().unwrap();
                    view.status = Status::Connected;
                    view.quality = Quality::Good;
                }
                Some(RoomEvent::TrackSubscribed { track, participant, .. }) => {
                    let from = display_name(participant.name(), participant.identity().as_str());
                    match track {
                        RemoteTrack::Video(video) => {
                            let slot = FrameSlot::default();
                            let reader = video_reader(video.rtc_track(), slot.clone(), from, repaint.clone());
                            slots.insert(video.sid().as_str().to_owned(), (slot, reader));
                        }
                        RemoteTrack::Audio(audio) => {
                            let synthetic = matches!(local.audio, Audio::Synthetic(_));
                            meters.insert(
                                audio.sid().as_str().to_owned(),
                                audio_reader(audio.rtc_track(), from, local.bus.clone(), synthetic),
                            );
                        }
                    }
                }
                Some(RoomEvent::TrackUnsubscribed { track, participant, .. }) => {
                    let sid = track.sid();
                    log::info!("released a track of {}", participant.name());
                    slots.remove(sid.as_str());
                    meters.remove(sid.as_str());
                }
                Some(RoomEvent::ConnectionQualityChanged { quality, participant }) => {
                    if matches!(participant, Participant::Local(_)) {
                        use livekit::prelude::ConnectionQuality;
                        view.lock().unwrap().quality = match quality {
                            ConnectionQuality::Poor => Quality::Poor,
                            ConnectionQuality::Lost => Quality::Lost,
                            _ => Quality::Good,
                        };
                    }
                }
                Some(RoomEvent::ParticipantPermissionChanged { participant, permission }) => {
                    if matches!(participant, Participant::Local(_))
                        && let Some(permission) = permission
                    {
                        let allowed =
                            screen_allowed(permission.can_publish, &permission.can_publish_sources);
                        view.lock().unwrap().share_denied = !allowed;
                        if !allowed && local.screen.is_some() {
                            // A demoted presenter stops sharing at once.
                            stop_share(&room, &mut local).await;
                            notice(&view, "Bạn không còn quyền chia sẻ màn hình.");
                        }
                    }
                }
                Some(RoomEvent::ParticipantConnected(p)) => log::info!("{} joined", p.name()),
                Some(RoomEvent::ParticipantDisconnected(p)) => log::info!("{} left", p.name()),
                Some(_) => {}
            },
            command = commands.recv() => match command {
                None | Some(Command::Leave) => break,
                Some(Command::Mic(on)) => {
                    local.mic_on = on;
                    local.bus.mic_open.store(on, Ordering::Relaxed);
                    set_muted(&room, TrackSource::Microphone, !on);
                }
                Some(Command::Camera(on)) => {
                    local.cam_on = on;
                    if on {
                        if local.capture.is_none()
                            && let Some(choice) = local.setup_camera.clone()
                        {
                            let capture = VideoCapture::start(choice, repaint.clone());
                            capture.publish_to(local.camera_source.clone());
                            local.capture = Some(capture);
                        }
                        if let Err(e) = publish_camera(&room, &mut local).await {
                            log::warn!("could not publish the camera: {e}");
                            notice(&view, "Không gửi được hình từ camera.");
                        }
                        set_muted(&room, TrackSource::Camera, false);
                    } else {
                        set_muted(&room, TrackSource::Camera, true);
                        local.capture = None;
                    }
                }
                Some(Command::Share(target)) => {
                    if let Err(e) = start_share(&room, &mut local, target, repaint.clone()).await {
                        log::warn!("could not share: {e}");
                        notice(&view, "Không chia sẻ được màn hình.");
                    }
                }
                Some(Command::StopShare) => stop_share(&room, &mut local).await,
                Some(Command::SelectMicrophone(id, name)) => {
                    if let Audio::Platform { audio, microphone, microphone_name, .. } =
                        &mut local.audio
                    {
                        *microphone = Some(id.clone());
                        *microphone_name = name;
                        if local.own_mic.is_none() {
                            if let Err(e) = audio.switch_recording_device(&id) {
                                log::warn!("could not switch the microphone: {e}");
                                notice(&view, "Không đổi được mic.");
                            }
                        } else if let Err(e) = republish_mic(&room, &mut local).await {
                            log::warn!("could not switch the microphone: {e}");
                            notice(&view, "Không đổi được mic.");
                        }
                    }
                }
                Some(Command::SelectSpeaker(id)) => {
                    if let Audio::Platform { audio, speaker, .. } = &mut local.audio {
                        *speaker = Some(id.clone());
                        if let Err(e) = audio.switch_playout_device(&id) {
                            log::warn!("could not switch the speaker: {e}");
                            notice(&view, "Không đổi được loa.");
                        }
                    }
                }
                Some(Command::SelectCamera(choice)) => {
                    local.setup_camera = Some(choice.clone());
                    if local.cam_on {
                        // Release the old camera before the new one opens.
                        local.capture = None;
                        let capture = VideoCapture::start(choice, repaint.clone());
                        capture.publish_to(local.camera_source.clone());
                        local.capture = Some(capture);
                        if let Err(e) = publish_camera(&room, &mut local).await {
                            log::warn!("could not publish the camera: {e}");
                            notice(&view, "Không gửi được hình từ camera.");
                        }
                    }
                }
                Some(Command::NoiseSuppression(on)) => {
                    local.noise_suppression = on;
                    view.lock().unwrap().noise_suppression = on;
                    // Only the real microphone depends on it.
                    if matches!(local.audio, Audio::Platform { .. })
                        && let Err(e) = republish_mic(&room, &mut local).await
                    {
                        log::warn!("could not republish the microphone: {e}");
                        notice(&view, "Không gửi được âm thanh từ mic.");
                    }
                }
            },
            _ = tick.tick() => {
                if local.screen.as_ref().is_some_and(ScreenCapture::ended) {
                    stop_share(&room, &mut local).await;
                    notice(&view, "Đã dừng chia sẻ vì không còn ghi được cửa sổ đó.");
                }
                if local.capture.as_ref().and_then(VideoCapture::error).is_some() {
                    local.capture = None;
                    local.cam_on = false;
                    set_muted(&room, TrackSource::Camera, true);
                    notice(&view, "Camera ngừng hoạt động.");
                }
            }
        }
        refresh(&view, &room, &local, &slots);
        // Most ticks change nothing; do not paint for those.
        let now = view.lock().unwrap().clone();
        if now != shown {
            shown = now;
            repaint();
        }
    }

    // Release devices before the (slower) network teardown.
    drop(local);
    slots.clear();
    meters.clear();
    if let Err(e) = room.close().await {
        log::debug!("closing the room: {e}");
    }
    {
        let mut view = view.lock().unwrap();
        view.peers.clear();
        view.share = None;
        view.sharing = false;
        view.local_video = None;
        view.status = if lost { Status::Failed } else { Status::Closed };
    }
    log::info!("left the room; capture devices released");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processing_without_noise_suppression_takes_ten_millisecond_frames() {
        let mut processor = Processor::without_noise_suppression();
        let mut played = vec![0i16; 480];
        let mut captured: Vec<i16> = (0..480).map(|i| (i % 100) as i16 * 200).collect();
        for _ in 0..10 {
            processor.process(&mut played, &mut captured);
        }
        assert_eq!(captured.len(), 480);
    }

    #[test]
    fn the_echo_reference_holds_the_others_and_not_myself() {
        let bus = AudioBus::default();
        assert_eq!(bus.far_end(2), [0, 0]);
        bus.keep_far_end(true);
        bus.mic(&[7, 7]);
        bus.remote("a", &[1, 2]);
        bus.remote("b", &[10, 20]);
        assert_eq!(bus.far_end(2), [11, 22]);
        bus.keep_far_end(false);
    }
}
