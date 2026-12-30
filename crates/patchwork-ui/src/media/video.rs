//! Cross-platform video decoding and playback controller.
//!
//! Uses `ffprobe` for metadata and `ffmpeg` subprocess pipes for video frames (converted to GPUI
//! [`RenderImage`]s) and PCM audio (played via `rodio` on desktop platforms). Zero native C/FFI
//! build dependencies are required, and if `ffmpeg` is unavailable at runtime the controller
//! transitions cleanly to [`VideoStatus::Unavailable`].

use std::collections::{HashMap, VecDeque};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext as _, Context, Entity, Global, ImageFrame, RenderImage, SharedString,
    WeakEntity,
};

/// Maximum cached video controllers kept alive across a session.
const MAX_ACTIVE_PLAYERS: usize = 12;
/// Maximum decoded dimension for inline/lightbox video frames (keeps CPU/GPU upload lightweight).
const MAX_DECODE_W: u32 = 1280;
const MAX_DECODE_H: u32 = 720;
/// Default skip amount for rewind and fast-forward controls, in seconds.
pub const SEEK_STEP_SECS: f64 = 5.0;

/// Probed properties of a video file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoMeta {
    /// Natural video width in pixels.
    pub width: u32,
    /// Natural video height in pixels.
    pub height: u32,
    /// Decoded frame width in pixels (even, capped to `MAX_DECODE_W x MAX_DECODE_H`).
    pub decode_width: u32,
    /// Decoded frame height in pixels (even, capped to `MAX_DECODE_W x MAX_DECODE_H`).
    pub decode_height: u32,
    /// Total duration in seconds (0.0 if unknown).
    pub duration: f64,
    /// Nominal frames per second.
    pub fps: f64,
    /// Whether the container carries an audio stream.
    pub has_audio: bool,
}

/// Lifecycle state of a [`VideoController`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoStatus {
    /// Probing metadata and extracting the initial poster frame.
    Loading,
    /// Ready for playback.
    Ready,
    /// Playback is unavailable (for example, `ffmpeg` is not installed or the file is unreadable).
    Unavailable(SharedString),
}

struct PlaybackHandle {
    stop: Arc<AtomicBool>,
    volume_bits: Arc<AtomicU32>,
    video_child: Arc<Mutex<Option<Child>>>,
    audio_child: Arc<Mutex<Option<Child>>>,
}

impl PlaybackHandle {
    fn set_volume(&self, volume: f32) {
        self.volume_bits
            .store(volume.clamp(0., 1.).to_bits(), Ordering::Relaxed);
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        kill_child(&self.video_child);
        kill_child(&self.audio_child);
    }
}

impl Drop for PlaybackHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn kill_child(slot: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = slot.lock()
        && let Some(mut child) = guard.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Shared playback state for one video file, shared seamlessly between inline tiles and the
/// expanded media lightbox.
pub struct VideoController {
    path: PathBuf,
    meta: Option<VideoMeta>,
    status: VideoStatus,
    playing: bool,
    position: f64,
    volume: f32,
    muted: bool,
    frame: Option<Arc<RenderImage>>,
    session_gen: Arc<AtomicU64>,
    playback: Option<PlaybackHandle>,
}

impl std::fmt::Debug for VideoController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoController")
            .field("path", &self.path)
            .field("meta", &self.meta)
            .field("status", &self.status)
            .field("playing", &self.playing)
            .field("position", &self.position)
            .field("volume", &self.volume)
            .field("muted", &self.muted)
            .finish_non_exhaustive()
    }
}

impl Drop for VideoController {
    fn drop(&mut self) {
        if let Some(handle) = self.playback.take() {
            handle.stop();
        }
    }
}

#[derive(Default)]
struct VideoRegistry {
    weak: HashMap<PathBuf, WeakEntity<VideoController>>,
    retained: VecDeque<(PathBuf, Entity<VideoController>)>,
}

impl Global for VideoRegistry {}

/// Returns the shared [`VideoController`] for `path`, creating and probing it lazily on first use.
pub fn video_controller(path: impl Into<PathBuf>, cx: &mut App) -> Entity<VideoController> {
    let path = path.into();
    let existing = cx
        .default_global::<VideoRegistry>()
        .weak
        .get(&path)
        .and_then(WeakEntity::upgrade);
    if let Some(entity) = existing {
        retain_controller(&path, &entity, cx);
        return entity;
    }
    let entity = cx.new(|cx| {
        let mut controller = VideoController {
            path: path.clone(),
            meta: None,
            status: VideoStatus::Loading,
            playing: false,
            position: 0.0,
            volume: 0.85,
            muted: false,
            frame: None,
            session_gen: Arc::new(AtomicU64::new(0)),
            playback: None,
        };
        controller.probe_and_poster(cx);
        controller
    });
    cx.global_mut::<VideoRegistry>()
        .weak
        .insert(path.clone(), entity.downgrade());
    retain_controller(&path, &entity, cx);
    entity
}

fn retain_controller(path: &Path, entity: &Entity<VideoController>, cx: &mut App) {
    let mut evicted_list = Vec::new();
    {
        let registry = cx.global_mut::<VideoRegistry>();
        if let Some(pos) = registry.retained.iter().position(|(p, _)| p == path) {
            if let Some(entry) = registry.retained.remove(pos) {
                registry.retained.push_back(entry);
            }
            return;
        }
        registry
            .retained
            .push_back((path.to_path_buf(), entity.clone()));
        while registry.retained.len() > MAX_ACTIVE_PLAYERS {
            if let Some(entry) = registry.retained.pop_front() {
                evicted_list.push(entry);
            }
        }
    }
    for (evicted_path, evicted) in evicted_list {
        // Pause any evicted background player so no orphan playback lingers.
        evicted.update(cx, |controller, cx| {
            controller.stop_playback(cx);
        });
        let registry = cx.global_mut::<VideoRegistry>();
        if registry
            .weak
            .get(&evicted_path)
            .is_some_and(|w| w.upgrade().is_none())
        {
            registry.weak.remove(&evicted_path);
        }
    }
}

impl VideoController {
    /// Filesystem path of the video.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Probed video metadata, once available.
    #[must_use]
    pub const fn meta(&self) -> Option<VideoMeta> {
        self.meta
    }

    /// Current readiness state.
    #[must_use]
    pub const fn status(&self) -> &VideoStatus {
        &self.status
    }

    /// Whether playback is currently active.
    #[must_use]
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    /// Current playback position in seconds.
    #[must_use]
    pub const fn position(&self) -> f64 {
        self.position
    }

    /// Total duration in seconds, or 0.0 while unknown.
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.meta.map_or(0.0, |m| m.duration)
    }

    /// Unmuted volume level in `0.0..=1.0`.
    #[must_use]
    pub const fn volume(&self) -> f32 {
        self.volume
    }

    /// Whether audio is muted.
    #[must_use]
    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    /// Effective volume accounting for mute state.
    #[must_use]
    pub const fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }

    /// Most recently decoded video frame.
    #[must_use]
    pub fn frame(&self) -> Option<Arc<RenderImage>> {
        self.frame.clone()
    }

    /// Natural width / height ratio, defaulting to 16:9 before probe completes.
    #[must_use]
    pub fn aspect_ratio(&self) -> f32 {
        self.meta
            .filter(|m| m.width > 0 && m.height > 0)
            .map_or(16.0 / 9.0, |m| m.width as f32 / m.height as f32)
    }

    /// Toggles between playing and paused.
    pub fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.playing {
            self.pause(cx);
        } else {
            self.play(cx);
        }
    }

    /// Starts or resumes playback from the current position (or from 0 if at the end).
    pub fn play(&mut self, cx: &mut Context<Self>) {
        let Some(meta) = self.meta else {
            return;
        };
        if self.status != VideoStatus::Ready {
            return;
        }
        if meta.duration > 0.0 && self.position >= (meta.duration - 0.15).max(0.0) {
            self.position = 0.0;
        }
        self.start_playback(meta, self.position, cx);
    }

    /// Pauses playback, stopping background decoders while keeping the current frame visible.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if !self.playing && self.playback.is_none() {
            return;
        }
        self.stop_playback(cx);
        cx.notify();
    }

    /// Seeks to `seconds`, clamped to `0.0..=duration`.
    pub fn seek(&mut self, seconds: f64, cx: &mut Context<Self>) {
        let Some(meta) = self.meta else {
            return;
        };
        let target = if meta.duration > 0.0 {
            seconds.clamp(0.0, meta.duration)
        } else {
            seconds.max(0.0)
        };
        self.position = target;
        if self.playing {
            self.start_playback(meta, target, cx);
        } else {
            self.stop_playback(cx);
            self.decode_single_frame(meta, target, cx);
            cx.notify();
        }
    }

    /// Seeks relative to the current playback position (negative to rewind, positive to skip).
    pub fn step(&mut self, delta_seconds: f64, cx: &mut Context<Self>) {
        self.seek(self.position + delta_seconds, cx);
    }

    /// Sets volume in `0.0..=1.0`, unmuting when raised above zero.
    pub fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.volume = volume.clamp(0.0, 1.0);
        if self.volume > 0.0 && self.muted {
            self.muted = false;
        }
        if let Some(handle) = &self.playback {
            handle.set_volume(self.effective_volume());
        }
        cx.notify();
    }

    /// Toggles audio mute state without discarding the saved volume level.
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        if let Some(handle) = &self.playback {
            handle.set_volume(self.effective_volume());
        }
        cx.notify();
    }

    fn set_frame(&mut self, next: Arc<RenderImage>, cx: &mut Context<Self>) {
        if let Some(previous) = self.frame.replace(next) {
            cx.drop_image(previous, None);
        }
    }

    fn stop_playback(&mut self, _cx: &mut Context<Self>) {
        self.playing = false;
        self.session_gen.fetch_add(1, Ordering::SeqCst);
        if let Some(handle) = self.playback.take() {
            handle.stop();
        }
    }

    fn probe_and_poster(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let meta = probe_video(&path)?;
                    let poster = decode_frame_at(&path, meta, 0.0).ok();
                    Ok::<_, String>((meta, poster))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok((meta, poster)) => {
                        this.meta = Some(meta);
                        this.status = VideoStatus::Ready;
                        if let Some(frame) = poster {
                            this.set_frame(frame, cx);
                        }
                    }
                    Err(message) => {
                        this.status = VideoStatus::Unavailable(message.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn decode_single_frame(&mut self, meta: VideoMeta, seconds: f64, cx: &mut Context<Self>) {
        let generation = self.session_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let gen_ref = Arc::clone(&self.session_gen);
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let frame = cx
                .background_executor()
                .spawn(async move { decode_frame_at(&path, meta, seconds).ok() })
                .await;
            if gen_ref.load(Ordering::SeqCst) != generation {
                return;
            }
            if let Some(frame) = frame {
                let _ = this.update(cx, |this, cx| {
                    this.set_frame(frame, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn start_playback(&mut self, meta: VideoMeta, start_secs: f64, cx: &mut Context<Self>) {
        self.stop_playback(cx);
        let generation = self.session_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let stop = Arc::new(AtomicBool::new(false));
        let volume_bits = Arc::new(AtomicU32::new(self.effective_volume().to_bits()));
        let video_child = Arc::new(Mutex::new(None));
        let audio_child = Arc::new(Mutex::new(None));

        self.playing = true;
        self.position = start_secs;
        self.playback = Some(PlaybackHandle {
            stop: Arc::clone(&stop),
            volume_bits: Arc::clone(&volume_bits),
            video_child: Arc::clone(&video_child),
            audio_child: Arc::clone(&audio_child),
        });
        cx.notify();

        let (tx, rx) = async_channel::bounded::<PlaybackUpdate>(2);
        let path = self.path.clone();
        let gen_ref = Arc::clone(&self.session_gen);

        #[cfg(not(target_os = "android"))]
        if meta.has_audio {
            spawn_audio_thread(
                path.clone(),
                start_secs,
                Arc::clone(&stop),
                Arc::clone(&volume_bits),
                Arc::clone(&audio_child),
            );
        }

        let _ = thread::Builder::new()
            .name("patchwork-video".into())
            .spawn(move || {
                run_video_loop(&path, meta, start_secs, &stop, &video_child, &tx);
            });

        cx.spawn(async move |this, cx| {
            while let Ok(update) = rx.recv().await {
                if gen_ref.load(Ordering::SeqCst) != generation {
                    break;
                }
                let updated = this.update(cx, |this, cx| {
                    match update {
                        PlaybackUpdate::Frame { image, position } => {
                            this.position = if meta.duration > 0.0 {
                                position.min(meta.duration)
                            } else {
                                position
                            };
                            this.set_frame(image, cx);
                        }
                        PlaybackUpdate::Finished => {
                            if meta.duration > 0.0 {
                                this.position = meta.duration;
                            }
                            this.stop_playback(cx);
                        }
                        PlaybackUpdate::Failed(msg) => {
                            this.stop_playback(cx);
                            this.status = VideoStatus::Unavailable(msg.into());
                        }
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

enum PlaybackUpdate {
    Frame {
        image: Arc<RenderImage>,
        position: f64,
    },
    Finished,
    Failed(String),
}

#[expect(
    clippy::disallowed_methods,
    reason = "patchwork-ui does not depend on patchwork-runtime; applies CREATE_NO_WINDOW on Windows"
)]
fn hidden_command(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = Command::new(program);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        Command::new(program)
    }
}

fn probe_video(path: &Path) -> Result<VideoMeta, String> {
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err("Video file is unavailable".to_string());
    }
    let output = hidden_command("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|_err| "Install ffmpeg to play videos inline".to_string())?;
    if !output.status.success() {
        return Err("Could not read video metadata".to_string());
    }
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|_err| "Could not parse video metadata".to_string())?;
    let streams = json
        .get("streams")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "No media streams found".to_string())?;

    let video_stream = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(serde_json::Value::as_str) == Some("video"))
        .ok_or_else(|| "No video stream found".to_string())?;
    let has_audio = streams
        .iter()
        .any(|s| s.get("codec_type").and_then(serde_json::Value::as_str) == Some("audio"));

    let raw_w = video_stream
        .get("width")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    let raw_h = video_stream
        .get("height")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    if raw_w == 0 || raw_h == 0 {
        return Err("Invalid video dimensions".to_string());
    }

    // Account for rotation metadata in portrait phone recordings.
    let rotated = video_stream
        .get("side_data_list")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| d.get("rotation").and_then(serde_json::Value::as_i64))
        .any(|deg| deg.abs() % 180 == 90);
    let (width, height) = if rotated {
        (raw_h, raw_w)
    } else {
        (raw_w, raw_h)
    };

    let scale = (MAX_DECODE_W as f32 / width as f32)
        .min(MAX_DECODE_H as f32 / height as f32)
        .min(1.0);
    let even = |n: u32| (n & !1).max(2);
    let decode_width = even((width as f32 * scale).round() as u32);
    let decode_height = even((height as f32 * scale).round() as u32);

    let duration = json
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(serde_json::Value::as_str)
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            video_stream
                .get("duration")
                .and_then(serde_json::Value::as_str)
                .and_then(|s| s.parse::<f64>().ok())
        })
        .filter(|d| d.is_finite() && *d >= 0.0)
        .unwrap_or(0.0);

    let fps = parse_fps(
        video_stream
            .get("avg_frame_rate")
            .and_then(serde_json::Value::as_str),
    )
    .or_else(|| {
        parse_fps(
            video_stream
                .get("r_frame_rate")
                .and_then(serde_json::Value::as_str),
        )
    })
    .unwrap_or(30.0)
    .clamp(1.0, 60.0);

    Ok(VideoMeta {
        width,
        height,
        decode_width,
        decode_height,
        duration,
        fps,
        has_audio,
    })
}

fn parse_fps(raw: Option<&str>) -> Option<f64> {
    let raw = raw?;
    if let Some((num, den)) = raw.split_once('/') {
        let n = num.parse::<f64>().ok()?;
        let d = den.parse::<f64>().ok()?;
        if d > 0.0 && n > 0.0 {
            let rate = n / d;
            return rate.is_finite().then_some(rate);
        }
        None
    } else {
        let rate = raw.parse::<f64>().ok()?;
        (rate.is_finite() && rate > 0.0).then_some(rate)
    }
}

fn decode_frame_at(path: &Path, meta: VideoMeta, seconds: f64) -> Result<Arc<RenderImage>, String> {
    let scale = format!(
        "scale={}:{}:flags=fast_bilinear",
        meta.decode_width, meta.decode_height
    );
    let output = hidden_command("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-ss",
            &format!("{seconds:.3}"),
            "-i",
        ])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &scale,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-an",
            "-sn",
            "-dn",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|_err| "Install ffmpeg to play videos inline".to_string())?;
    let expected = (meta.decode_width as usize)
        .saturating_mul(meta.decode_height as usize)
        .saturating_mul(4);
    if !output.status.success() || output.stdout.len() < expected {
        return Err("Could not decode video frame".to_string());
    }
    let mut pixels = output.stdout;
    pixels.truncate(expected);
    let frame = ImageFrame::from_bgra(
        meta.decode_width,
        meta.decode_height,
        pixels,
        Duration::ZERO,
    )
    .map_err(|e| e.to_string())?;
    Ok(Arc::new(RenderImage::from_frames([frame])))
}

fn run_video_loop(
    path: &Path,
    meta: VideoMeta,
    start_secs: f64,
    stop: &Arc<AtomicBool>,
    child_slot: &Arc<Mutex<Option<Child>>>,
    tx: &async_channel::Sender<PlaybackUpdate>,
) {
    let scale = format!(
        "scale={}:{}:flags=fast_bilinear,fps={:.3}",
        meta.decode_width, meta.decode_height, meta.fps
    );
    let Ok(mut child) = hidden_command("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-ss",
            &format!("{start_secs:.3}"),
            "-i",
        ])
        .arg(path)
        .args([
            "-vf", &scale, "-f", "rawvideo", "-pix_fmt", "bgra", "-an", "-sn", "-dn", "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        let _ = tx.send_blocking(PlaybackUpdate::Failed(
            "Install ffmpeg to play videos inline".to_string(),
        ));
        return;
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    if let Ok(mut guard) = child_slot.lock() {
        *guard = Some(child);
    }

    let frame_bytes = (meta.decode_width as usize)
        .saturating_mul(meta.decode_height as usize)
        .saturating_mul(4);
    let frame_period = Duration::from_secs_f64(1.0 / meta.fps);
    let origin = Instant::now();
    let mut frame_index: u64 = 0;

    while !stop.load(Ordering::Relaxed) {
        let mut buf = vec![0u8; frame_bytes];
        if stdout.read_exact(&mut buf).is_err() {
            break;
        }
        let elapsed_pts = frame_index as f64 / meta.fps;
        let target_time = origin + frame_period.mul_f64(frame_index as f64);
        frame_index += 1;

        let now = Instant::now();
        if target_time > now {
            let mut remaining = target_time - now;
            while remaining > Duration::from_millis(8) && !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(8));
                remaining = target_time.saturating_duration_since(Instant::now());
            }
            if !stop.load(Ordering::Relaxed) && !remaining.is_zero() {
                thread::sleep(remaining);
            }
        } else if now.saturating_duration_since(target_time) > frame_period * 2 {
            // Decoding fell behind wall clock; drop this frame to catch up smoothly.
            continue;
        }

        if stop.load(Ordering::Relaxed) {
            break;
        }
        if let Ok(frame) =
            ImageFrame::from_bgra(meta.decode_width, meta.decode_height, buf, Duration::ZERO)
        {
            let image = Arc::new(RenderImage::from_frames([frame]));
            let position = start_secs + elapsed_pts;
            // Drop stale queued frame if UI is busy rather than stalling the decode clock.
            let _ = tx.try_send(PlaybackUpdate::Frame { image, position });
        }
    }

    kill_child(child_slot);
    if !stop.load(Ordering::Relaxed) {
        let _ = tx.send_blocking(PlaybackUpdate::Finished);
    }
}

#[cfg(not(target_os = "android"))]
fn spawn_audio_thread(
    path: PathBuf,
    start_secs: f64,
    stop: Arc<AtomicBool>,
    volume_bits: Arc<AtomicU32>,
    child_slot: Arc<Mutex<Option<Child>>>,
) {
    const AUDIO_RATE: u32 = 48_000;
    const AUDIO_CHANNELS: u16 = 2;

    let _ = thread::Builder::new()
        .name("patchwork-video-audio".into())
        .spawn(move || {
            let mut output = match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(output) => output,
                Err(error) => {
                    log::debug!("video audio sink unavailable: {error:#}");
                    return;
                }
            };
            output.log_on_drop(false);
            let Ok(mut child) = hidden_command("ffmpeg")
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-ss",
                    &format!("{start_secs:.3}"),
                    "-i",
                ])
                .arg(&path)
                .args([
                    "-vn", "-sn", "-dn", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };
            let Some(stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                return;
            };
            if let Ok(mut guard) = child_slot.lock() {
                *guard = Some(child);
            }

            let source = PcmPipeSource::new(stdout, AUDIO_CHANNELS, AUDIO_RATE, Arc::clone(&stop));
            let player = rodio::Player::connect_new(output.mixer());
            player.set_volume(f32::from_bits(volume_bits.load(Ordering::Relaxed)));
            player.append(source);

            while !stop.load(Ordering::Relaxed) && !player.empty() {
                player.set_volume(f32::from_bits(volume_bits.load(Ordering::Relaxed)));
                thread::sleep(Duration::from_millis(25));
            }
            player.stop();
            kill_child(&child_slot);
        });
}

#[cfg(not(target_os = "android"))]
struct PcmPipeSource {
    reader: std::io::BufReader<std::process::ChildStdout>,
    channels: std::num::NonZeroU16,
    rate: std::num::NonZeroU32,
    stop: Arc<AtomicBool>,
    buf: [u8; 4096],
    pos: usize,
    len: usize,
}

#[cfg(not(target_os = "android"))]
impl PcmPipeSource {
    fn new(
        stdout: std::process::ChildStdout,
        channels: u16,
        rate: u32,
        stop: Arc<AtomicBool>,
    ) -> Self {
        Self {
            reader: std::io::BufReader::with_capacity(16 * 1024, stdout),
            channels: std::num::NonZeroU16::new(channels).unwrap_or(std::num::NonZeroU16::MIN),
            rate: std::num::NonZeroU32::new(rate).unwrap_or(std::num::NonZeroU32::MIN),
            stop,
            buf: [0u8; 4096],
            pos: 0,
            len: 0,
        }
    }
}

#[cfg(not(target_os = "android"))]
impl Iterator for PcmPipeSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.stop.load(Ordering::Relaxed) {
            return None;
        }
        if self.pos + 4 > self.len {
            let leftover = self.len.saturating_sub(self.pos);
            if leftover > 0 {
                self.buf.copy_within(self.pos..self.len, 0);
            }
            self.pos = 0;
            self.len = leftover;
            while self.len < 4 {
                if self.stop.load(Ordering::Relaxed) {
                    return None;
                }
                match self.reader.read(&mut self.buf[self.len..]) {
                    Ok(0) | Err(_) => return None,
                    Ok(n) => self.len += n,
                }
            }
        }
        let sample = f32::from_le_bytes([
            self.buf[self.pos],
            self.buf[self.pos + 1],
            self.buf[self.pos + 2],
            self.buf[self.pos + 3],
        ]);
        self.pos += 4;
        Some(if sample.is_finite() { sample } else { 0.0 })
    }
}

#[cfg(not(target_os = "android"))]
impl rodio::Source for PcmPipeSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
