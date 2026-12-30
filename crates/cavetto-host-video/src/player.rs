//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! One worker owns a bounded file, decoder, media clock and output device.
//! No UI thread waits for an audio callback or reads media bytes.
use crate::{
    audio::Audio,
    decoder::{Decoder, Packet, VideoProbe},
    TimedCaptions,
};
use std::{
    collections::VecDeque,
    fs::File,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

type Surface = Box<dyn Fn(u32, u32, Arc<[u8]>) -> bool + Send>;
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub paused: bool,
    pub double_speed: bool,
    pub finished: bool,
    pub error: Option<String>,
    pub audio_missing: bool,
    pub caption: Option<String>,
    pub duration_us: Option<i64>,
    position: Option<i64>,
    revision: u64,
    caption_revision: u64,
}
impl Status {
    fn publish(&mut self, sample: &Self) {
        // The decoder can still be presenting the previous track. Keep its
        // transport clock, but never attach that track's text to a new one.
        let requested = self.caption_revision;
        self.clone_from(sample);
        if sample.caption_revision != requested {
            self.caption_revision = requested;
            self.caption = None;
        }
    }

    /// Only a frame accepted by the bound display can establish a checkpoint.
    pub fn checkpoint_position(&self) -> Option<f64> {
        self.position.map(|us| us as f64 / 1_000_000.)
    }
}
enum Action {
    Wake,
    Pause(bool),
    DoubleSpeed(bool),
    Seek(i64),
    Captions(u64, Option<TimedCaptions>),
}

/// Commands are bounded. A seek hides the previous clock until its new frame
/// has been accepted. A retired worker cannot publish to a new session.
pub struct Player {
    cancel: Arc<AtomicBool>,
    send: Arc<SyncSender<(u64, Action)>>,
    revision: u64,
    status: Arc<Mutex<Status>>,
}

impl Player {
    pub fn launch_file(
        file: File,
        start: f64,
        output: impl Fn(u32, u32, Arc<[u8]>) -> bool + Send + 'static,
    ) -> Result<Self, String> {
        let (send, rx) = mpsc::sync_channel(16);
        let cancel = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status::default()));
        let player = Self {
            cancel: cancel.clone(),
            send: Arc::new(send),
            revision: 0,
            status: status.clone(),
        };
        let pos = position_us(start)?;
        std::thread::Builder::new()
            .name("video playback".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let decoder = Decoder::open(file, cancel.clone())?;
                    Session::new(decoder, Box::new(output), pos)?.run(rx, &cancel, &status)
                }))
                .unwrap_or_else(|_| Err("Playback worker stopped unexpectedly".into()));
                let mut state = status.lock().unwrap_or_else(|e| e.into_inner());
                match result {
                    Ok(()) => state.finished = true,
                    Err(e) => state.error = Some(e),
                }
            })
            .map_err(|_| "Cannot start the decoder worker")?;
        Ok(player)
    }
    fn command(&self, rev: u64, action: Action) -> Result<(), String> {
        self.send
            .try_send((rev, action))
            .map_err(|_| "Playback busy or stopped".to_owned())
    }
    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.command(self.revision, Action::Pause(paused))
    }
    pub fn seek(&mut self, seconds: f64) -> Result<(), String> {
        let rev = self.revision + 1;
        self.command(rev, Action::Seek(position_us(seconds)?))?;
        self.revision = rev;
        Ok(())
    }
    /// Change transport speed and audio pitch together. Drop queued old-rate
    /// samples by seeking to the current clock on the worker.
    pub fn set_double_speed(&mut self, enabled: bool) -> Result<(), String> {
        let rev = self.revision + 1;
        self.command(rev, Action::DoubleSpeed(enabled))?;
        self.revision = rev;
        Ok(())
    }
    pub fn set_captions(&self, text: Option<&str>) -> Result<(), String> {
        if self.try_set_captions(text)? {
            Ok(())
        } else {
            Err("Playback busy or stopped".into())
        }
    }
    /// A full command queue leaves the current track intact. The host can
    /// retry on its next sample without interrupting playback.
    pub fn try_set_captions(&self, text: Option<&str>) -> Result<bool, String> {
        let captions = text.map(TimedCaptions::parse).transpose()?;
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        let revision = status.caption_revision.wrapping_add(1);
        match self
            .send
            .try_send((self.revision, Action::Captions(revision, captions)))
        {
            Ok(()) => {
                status.caption_revision = revision;
                status.caption = None;
                Ok(true)
            }
            Err(mpsc::TrySendError::Full(_)) => Ok(false),
            Err(mpsc::TrySendError::Disconnected(_)) => Err("Playback busy or stopped".into()),
        }
    }
    pub fn status(&self) -> Status {
        let mut snapshot = self
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if snapshot.revision != self.revision {
            snapshot.position = None;
            snapshot.caption = None;
        }
        snapshot
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
fn position_us(seconds: f64) -> Result<i64, String> {
    if !(0.0..=86400.).contains(&seconds) {
        return Err("Invalid media position".into());
    }
    Ok((seconds * 1_000_000.).round() as i64)
}

// Round down to stereo frames and clamp before converting to usize on
// 32-bit devices. A small scheduling delay is not a reason to drop audio.
fn late_samples(now: i64, start: i64, remaining: usize) -> usize {
    let lag = i128::from(now) - i128::from(start);
    if lag <= 100_000 {
        return 0;
    }
    (lag * 48_000 / 1_000_000).min((remaining / 2) as i128) as usize * 2
}

#[cfg(test)]
mod tail;
#[cfg(test)]
mod tests;

struct Frame {
    pts: i64,
    end: i64,
    w: u32,
    h: u32,
    pixels: Arc<[u8]>,
}
struct Sound {
    pts: i64,
    samples: Vec<f32>,
    offset: usize,
}
enum AudioTail {
    Unchecked,
    Checking(VideoProbe),
    Confirmed,
    Unavailable,
}

struct Session {
    decoder: Decoder,
    display: Surface,
    audio: Option<Audio>,
    captions: Option<TimedCaptions>,
    state: Status,
    frames: VecDeque<Frame>,
    sound: VecDeque<Sound>,
    // The time anchor freezes on pause. On resume, re-anchor at the
    // confirmed media time instead of charging for the pause interval.
    anchor: i64,
    started: Instant,
    displayed_end: i64,
    video_track_end: Option<i64>,
    audio_tail: AudioTail,
    audio_started: bool,
    ended: bool,
    last_end: i64,
}
impl Session {
    fn new(decoder: Decoder, display: Surface, position: i64) -> Result<Self, String> {
        let duration_us = decoder.duration();
        let video_track_end = decoder.video_track_end();
        let mut s = Self {
            decoder,
            display,
            audio: None,
            captions: None,
            state: Status {
                duration_us,
                ..Status::default()
            },
            frames: VecDeque::new(),
            sound: VecDeque::new(),
            anchor: 0,
            started: Instant::now(),
            displayed_end: 0,
            video_track_end,
            audio_tail: AudioTail::Unchecked,
            audio_started: false,
            ended: false,
            last_end: 0,
        };
        if position != 0 && !duration_us.is_some_and(|d| position >= d) {
            s.seek(0, position)?
        }
        if s.decoder.has_audio() {
            s.audio = Audio::open().ok();
            s.state.audio_missing = s.audio.is_none();
        }
        Ok(s)
    }
    fn clock(&self) -> i64 {
        if self.state.paused || self.state.position.is_none() {
            self.anchor
        } else {
            let rate = if self.state.double_speed { 2 } else { 1 };
            self.anchor + self.started.elapsed().as_micros() as i64 * rate
        }
    }
    fn seek(&mut self, revision: u64, position: i64) -> Result<(), String> {
        let target = self
            .state
            .duration_us
            .map_or(position, |d| position.min((d - 1).max(0)));
        if self.audio.as_mut().is_some_and(|a| a.flush().is_err()) {
            self.lose_audio();
        }
        self.audio_started = false;
        self.sound.clear();
        self.frames.clear();
        self.decoder.seek(target)?;
        self.anchor = target;
        self.last_end = target;
        self.ended = false;
        self.audio_tail = AudioTail::Unchecked;
        self.state.position = None;
        self.state.caption = None;
        self.state.revision = revision;
        Ok(())
    }
    fn apply(&mut self, (rev, action): (u64, Action)) -> Result<(), String> {
        match action {
            Action::Pause(paused) if paused != self.state.paused => {
                self.anchor = self.clock();
                if paused && self.audio_started {
                    if self.audio.as_mut().is_some_and(|a| a.pause().is_err()) {
                        self.lose_audio();
                    }
                    self.audio_started = false;
                }
                self.started = Instant::now();
                self.state.paused = paused;
            }
            Action::DoubleSpeed(enabled) => {
                self.seek(rev, self.clock())?;
                self.state.double_speed = enabled;
                if let Some(a) = &mut self.audio {
                    a.set_double_speed(enabled);
                }
            }
            Action::Wake => {}
            Action::Seek(pos) => self.seek(rev, pos)?,
            Action::Captions(revision, captions) => {
                self.captions = captions;
                self.state.caption_revision = revision;
                self.state.caption = None;
            }
            Action::Pause(_) => {}
        }
        Ok(())
    }
    fn display_due(&mut self) -> Result<(), String> {
        let now = self.clock();
        if let Some(first) = self.frames.front() {
            if self.state.position.is_none() || first.pts <= now {
                let mut frame = self.frames.pop_front().unwrap();
                while self.frames.front().is_some_and(|f| f.pts <= now) {
                    frame = self.frames.pop_front().unwrap();
                }
                if !(self.display)(frame.w, frame.h, frame.pixels) {
                    return Err("Video surface unavailable".into());
                }
                if self.state.position.is_none() {
                    self.anchor = frame.pts;
                    self.started = Instant::now();
                }
                self.state.position = Some(frame.pts);
                self.displayed_end = frame.end;
            }
        }
        if let Some(position) = self.state.position {
            let now = self.clock();
            // A still frame may span several subtitle cues. Save the clock
            // within that frame, never a point in an unconfirmed audio tail.
            let end = self
                .displayed_end
                .min(self.state.duration_us.unwrap_or(i64::MAX));
            let confirmed = position.max(now.min(end - 1));
            self.state.position = Some(confirmed);
            let track_end = self.video_track_end;
            let use_transport = self.frames.is_empty()
                && match track_end {
                    // Frame PTS plus duration can round a microsecond below the declared end.
                    Some(end) => self.displayed_end.saturating_add(1) >= end,
                    None => {
                        now > confirmed
                            && self.captions.is_some()
                            && self.confirm_unknown_audio_tail(confirmed)
                    }
                };
            let caption_time = if use_transport { now } else { confirmed };
            self.state.caption = self.captions.as_ref().and_then(|c| c.text_at(caption_time));
        }
        Ok(())
    }
    fn confirm_unknown_audio_tail(&mut self, confirmed: i64) -> bool {
        if !self.decoder.has_audio() {
            return false;
        }
        if self.ended || matches!(self.audio_tail, AudioTail::Confirmed) {
            return true;
        }
        // An empty queue can also mean the next picture has yet to be decoded.
        // Establish the end independently of the longer audio stream.
        if matches!(self.audio_tail, AudioTail::Unchecked) {
            self.audio_tail = self
                .decoder
                .probe_video(confirmed.max(0))
                .map_or(AudioTail::Unavailable, AudioTail::Checking);
        }
        let AudioTail::Checking(probe) = &mut self.audio_tail else {
            return false;
        };
        match probe.at_end(self.displayed_end) {
            Ok(false) => false,
            Ok(true) => {
                self.audio_tail = AudioTail::Confirmed;
                true
            }
            Err(_) => {
                self.audio_tail = AudioTail::Unavailable;
                false
            }
        }
    }

    fn lose_audio(&mut self) {
        self.audio = None;
        self.sound.clear();
        self.audio_started = false;
        self.state.audio_missing = true;
    }

    fn pump_audio(&mut self) -> Result<(), String> {
        if self.state.position.is_none() || self.state.paused {
            return Ok(());
        }
        let now = self.clock();
        let Some(audio) = &mut self.audio else {
            return Ok(());
        };
        if let Some(chunk) = self.sound.front_mut() {
            let start = chunk.pts + (chunk.offset as i64 / 2) * 1_000_000 / 48000;
            let queued = audio.queued_frames() as i64 * 1_000_000 / 48000;
            // A future packet must not prevent restarting an already-filled ring.
            if start <= now + queued + 20_000 {
                chunk.offset += late_samples(now, start, chunk.samples.len() - chunk.offset);
                if chunk.offset < chunk.samples.len() {
                    chunk.offset += audio.push(&chunk.samples[chunk.offset..])?;
                }
                if chunk.offset == chunk.samples.len() {
                    self.sound.pop_front();
                }
            }
        }
        if !self.audio_started && audio.queued_frames() > 0 {
            audio.play()?;
            self.audio_started = true;
        }
        Ok(())
    }
    fn run(
        mut self,
        rx: Receiver<(u64, Action)>,
        cancel: &AtomicBool,
        status: &Mutex<Status>,
    ) -> Result<(), String> {
        let mut last_audio = 0;
        let mut last_progress = Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) {
                return Ok(());
            }
            match rx.try_recv() {
                Ok(_) if cancel.load(Ordering::Acquire) => return Ok(()),
                Ok(cmd) => {
                    self.apply(cmd)?;
                    last_progress = Instant::now();
                }
                Err(TryRecvError::Disconnected) => return Ok(()),
                Err(TryRecvError::Empty) => {}
            }
            self.display_due()?;
            status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .publish(&self.state);
            if self.state.paused && self.state.position.is_some() {
                if cancel.load(Ordering::Acquire) {
                    return Ok(());
                }
                if let Ok(cmd) = rx.recv() {
                    if cancel.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    self.apply(cmd)?;
                    last_progress = Instant::now();
                    continue;
                }
                return Ok(());
            }
            if self.pump_audio().is_err() {
                self.lose_audio();
            }
            if let Some(device) = &self.audio {
                let played = device.played_frames();
                if played != last_audio || device.queued_frames() == 0 {
                    last_audio = played;
                    last_progress = Instant::now();
                }
                if device.queued_frames() > 0
                    && self.audio_started
                    && last_progress.elapsed() > Duration::from_secs(3)
                {
                    self.lose_audio();
                }
            }
            // A seek can land beyond the video track but inside the audio
            // tail. Audio waits for a picture, so never wait for it here.
            if self.ended && self.frames.is_empty() && self.state.position.is_none() {
                return Err("No playable video frame at this position".into());
            }
            if self.ended && self.frames.is_empty() && self.sound.is_empty() {
                let end = self
                    .state
                    .duration_us
                    .unwrap_or(self.last_end)
                    .min(self.last_end + 1_000_000);
                if self.clock() >= end && self.audio.as_ref().is_none_or(|a| a.queued_frames() == 0)
                {
                    return Ok(());
                }
            }
            // Keep interleaved input bounded, including re-ordered video.
            let full = self.frames.len() >= 6
                || self.frames.iter().map(|f| f.pixels.len()).sum::<usize>() >= 48 * 1024 * 1024;
            if self.ended || full || (!self.sound.is_empty() && self.state.position.is_some()) {
                if let Ok(cmd) = rx.recv_timeout(Duration::from_millis(4)) {
                    if cancel.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    self.apply(cmd)?;
                    last_progress = Instant::now();
                }
                continue;
            }
            match self.decoder.next()? {
                Packet::Video {
                    pts,
                    end,
                    width,
                    height,
                    rgba,
                } => {
                    self.last_end = self.last_end.max(end);
                    self.frames.push_back(Frame {
                        pts,
                        end,
                        w: width,
                        h: height,
                        pixels: rgba,
                    });
                }
                Packet::Audio { pts, samples } => {
                    self.last_end = self
                        .last_end
                        .max(pts + samples.len() as i64 * 1_000_000 / 96000);
                    if self.audio.is_some() {
                        // Reordered video may arrive after more than a hardware
                        // ring of audio. Bound preroll separately and trim at
                        // the confirmed first frame, never stall the demuxer.
                        if self.sound.len() >= 256
                            || self.sound.iter().map(|s| s.samples.len()).sum::<usize>()
                                >= 4 * 96000
                        {
                            self.sound.pop_front();
                        }
                        self.sound.push_back(Sound {
                            pts,
                            samples,
                            offset: 0,
                        });
                    }
                }
                Packet::Again => {}
                Packet::End => self.ended = true,
            }
        }
    }
}

impl Player {
    /// Give the owner of this playback permission a one-way cancellation
    /// handle. It can interrupt the worker even during audio-only intervals
    /// or a pause, without exposing the flag or retaining the decoder.
    #[must_use = "dropping the guard immediately requests cancellation"]
    pub fn cancel_on_drop(&self) -> impl Send + Sync + 'static {
        struct Stop {
            flag: std::sync::Weak<AtomicBool>,
            wake: std::sync::Weak<SyncSender<(u64, Action)>>,
        }
        impl Drop for Stop {
            fn drop(&mut self) {
                if let Some(cancel) = self.flag.upgrade() {
                    cancel.store(true, Ordering::Release);
                    // A paused worker blocks in recv. A full queue already
                    // guarantees a wakeup. Never keep the worker alive here.
                    if let Some(send) = self.wake.upgrade() {
                        let _ = send.try_send((0, Action::Wake));
                    }
                }
            }
        }
        Stop {
            flag: Arc::downgrade(&self.cancel),
            wake: Arc::downgrade(&self.send),
        }
    }
}

#[cfg(test)]
#[test]
fn permission_owner_can_cancel_without_a_frame_or_another_player_turn() {
    fn session() -> Player {
        Player {
            cancel: Arc::new(AtomicBool::new(false)),
            send: Arc::new(mpsc::sync_channel(1).0),
            revision: 0,
            status: Arc::new(Mutex::new(Status::default())),
        }
    }
    let active = session();
    let next = session();
    let permission = active.cancel_on_drop();
    assert!(!active.cancel.load(Ordering::Acquire));
    drop(permission);
    assert!(active.cancel.load(Ordering::Acquire));
    assert!(!next.cancel.load(Ordering::Acquire));
    let late_stop = active.cancel_on_drop();
    let obsolete = Arc::downgrade(&active.cancel);
    drop(active);
    assert!(obsolete.upgrade().is_none());
    drop(late_stop);
    assert!(!next.cancel.load(Ordering::Acquire));
}
