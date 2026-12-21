//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! Native PCM output for one playback worker. Device operations can wait for
//! the backend. Keep them off the UI thread and out of the render callback.
use std::{ffi::c_void, ptr::NonNull};

unsafe extern "C" {
    fn cv_audio_open() -> *mut c_void;
    fn cv_audio_set_double_speed(audio: *mut c_void, enabled: i32);
    fn cv_audio_play(audio: *mut c_void) -> i32;
    fn cv_audio_pause(audio: *mut c_void) -> i32;
    fn cv_audio_flush(audio: *mut c_void) -> i32;
    fn cv_audio_push(audio: *mut c_void, samples: *const f32, frames: u32) -> i32;
    fn cv_audio_queued(audio: *mut c_void) -> u32;
    fn cv_audio_close(audio: *mut c_void);
}

/// A thread-bound handle. The single writer counts submitted stereo frames.
/// The device callback consumes from the other end of the bounded ring.
pub(crate) struct Audio {
    raw: NonNull<c_void>,
    submitted: u64,
}

impl Audio {
    /// Open a real output, initially paused. A missing output is an error.
    pub(crate) fn open() -> Result<Self, String> {
        // SAFETY: the constructor accepts no arguments and transfers ownership.
        let raw = NonNull::new(unsafe { cv_audio_open() })
            .ok_or_else(|| "Audio output unavailable. Check the playback device.".to_owned())?;
        Ok(Self { raw, submitted: 0 })
    }

    pub(crate) fn set_double_speed(&mut self, enabled: bool) {
        // SAFETY: the same worker has flushed the device and owns this handle.
        unsafe { cv_audio_set_double_speed(self.raw.as_ptr(), enabled.into()) }
    }

    /// Resume reopens the output, which may have disappeared during pause.
    pub(crate) fn play(&mut self) -> Result<(), String> {
        // SAFETY: the handle is live and this worker owns the control path.
        result(unsafe { cv_audio_play(self.raw.as_ptr()) }, "start")
    }

    /// Stop pulling samples, retaining queued audio for resume.
    pub(crate) fn pause(&mut self) -> Result<(), String> {
        // SAFETY: the same worker that opened the device controls playback.
        result(unsafe { cv_audio_pause(self.raw.as_ptr()) }, "pause")
    }

    /// Discard the old stream and reset the clock. Prefill and call play()
    /// explicitly, including after a seek during playback.
    pub(crate) fn flush(&mut self) -> Result<(), String> {
        // SAFETY: the backend retires the callback before clearing the ring.
        let status = unsafe { cv_audio_flush(self.raw.as_ptr()) };
        self.submitted = 0;
        result(status, "reset")
    }

    /// Nonblocking. Returns an even number of accepted interleaved f32
    /// samples at 48 kHz. Retry the unconsumed suffix when space is available.
    pub(crate) fn push(&mut self, samples: &[f32]) -> Result<usize, String> {
        if !samples.len().is_multiple_of(2) {
            return Err("Audio input requires complete stereo frames.".into());
        }
        let frames = (samples.len() / 2).min(u32::MAX as usize) as u32;
        // SAFETY: the slice contains at least frames * 2 samples. The call
        // copies only the fitting prefix and never retains the borrowed pointer.
        let accepted = unsafe { cv_audio_push(self.raw.as_ptr(), samples.as_ptr(), frames) };
        if accepted < 0 || accepted as u32 > frames {
            return Err("Audio output stopped accepting samples.".into());
        }
        self.submitted = self.submitted.saturating_add(accepted as u64);
        Ok(accepted as usize * 2)
    }

    /// Frames still in the ring, excluding OS and hardware buffers.
    pub(crate) fn queued_frames(&self) -> usize {
        // SAFETY: the callback updates only its atomic cursor, and the worker
        // cannot destroy or reset the queue while this shared borrow exists.
        unsafe { cv_audio_queued(self.raw.as_ptr()) as usize }
    }

    /// Media frames handed to the device since the last flush. Underrun
    /// silence does not advance this clock. Device latency is not measured.
    pub(crate) fn played_frames(&self) -> u64 {
        self.submitted.saturating_sub(self.queued_frames() as u64)
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        // SAFETY: unique owner. Close waits for the callback before freeing
        // either the ring or the native handle and consumes the handle once.
        unsafe { cv_audio_close(self.raw.as_ptr()) }
    }
}

fn result(status: i32, action: &str) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("Could not {action} audio output ({status})."))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::Audio;
    use std::{
        env, fs,
        process::Command,
        thread,
        time::{Duration, Instant},
    };

    // This reaches the real ALSA library (libasound.so.2) and its null PCM.
    // Configure only a disposable child process. Never change the test
    // runner's environment or open the user's own playback device.
    const NULL: &str = "pcm.!default { type null }\npcm.null { type null }\n";
    const ABSENT: &str = "# No PCM devices\n";

    #[test]
    fn linux_alsa_output() {
        if let Some(config) = env::var_os("CAVETTO_TEST_PRIVATE_PCM") {
            assert_eq!(env::var("PULSE_SERVER").unwrap(), "unix:/dev/null");
            assert_eq!(env::var_os("ALSA_CONFIG_PATH"), Some(config.clone()));
            let descriptors = || fs::read_dir("/proc/self/fd").unwrap().count();
            let initial = descriptors();
            match fs::read_to_string(config).unwrap().as_str() {
                NULL => exercise(),
                ABSENT => assert!(Audio::open().is_err(), "unexpected silent fallback"),
                _ => panic!("unexpected private PCM configuration"),
            }
            assert_eq!(descriptors(), initial, "output leaked file descriptors");
            println!("private-pcm-finished");
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("alsa.conf");
        let client = dir.path().join("client.conf");
        fs::write(&client, "autospawn = no\n").unwrap();
        let test = concat!(module_path!(), "::linux_alsa_output")
            .split_once("::")
            .unwrap()
            .1;
        for data in [ABSENT, NULL] {
            fs::write(&config, data).unwrap();
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", test, "--nocapture"])
                .current_dir(dir.path())
                .env_clear()
                .env("HOME", dir.path())
                .env("XDG_RUNTIME_DIR", dir.path())
                .env("PULSE_SERVER", "unix:/dev/null")
                .env("PULSE_CLIENTCONFIG", &client)
                .env("ALSA_CONFIG_PATH", &config)
                .env("CAVETTO_TEST_PRIVATE_PCM", &config)
                .output()
                .unwrap();
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("private-pcm-finished"),
                "private PCM test failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    fn drained(audio: &Audio, frames: u64) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while audio.queued_frames() > 0 {
            assert!(
                Instant::now() < deadline,
                "output stalled at {} of {frames} frames",
                audio.played_frames()
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(audio.played_frames(), frames);
    }

    fn exercise() {
        const CAPACITY: usize = 12_000;
        let mut audio = Audio::open().expect("install the ALSA runtime with null PCM support");
        let input = vec![0.0; (CAPACITY + 480) * 2];
        assert!(audio.push(&input[..1]).is_err());
        assert_eq!(audio.push(&[]), Ok(0));
        let n = audio.push(&input).unwrap();
        assert_eq!(n, CAPACITY * 2);
        assert_eq!(audio.push(&input[n..]), Ok(0));
        assert_eq!(audio.queued_frames(), CAPACITY);
        assert_eq!(audio.played_frames(), 0);
        audio.play().unwrap();
        audio.play().unwrap();
        drained(&audio, CAPACITY as u64);
        // Stay empty for more than three full ring durations. Filling the
        // device with silence must neither advance the clock nor end playback.
        thread::sleep(Duration::from_millis(800));
        drained(&audio, CAPACITY as u64);
        assert_eq!(audio.push(&input[n..]), Ok(960));
        drained(&audio, CAPACITY as u64 + 480);
        audio.pause().unwrap();
        audio.pause().unwrap();
        // This write crosses the end of the ring.
        assert_eq!(audio.push(&input), Ok(n));
        assert_eq!(audio.queued_frames(), CAPACITY);
        audio.play().unwrap();
        drained(&audio, 2 * CAPACITY as u64 + 480);
        audio.pause().unwrap();
        assert_eq!(audio.push(&input[..4096]), Ok(4096));
        audio.flush().unwrap();
        drained(&audio, 0);
        assert_eq!(audio.push(&input[..960]), Ok(960));
        thread::sleep(Duration::from_millis(35));
        assert_eq!(audio.queued_frames(), 480);
        audio.play().unwrap();
        drained(&audio, 480);
        audio.flush().unwrap();
        drained(&audio, 0);
        audio.play().unwrap();
        drop(audio);
        let mut again = Audio::open().unwrap();
        drained(&again, 0);
        // An ALSA wakeup pending at stop must not interrupt a later start.
        // Use multiple callbacks per cycle to catch a stalled second period.
        for cycle in 1..=8 {
            assert_eq!(again.push(&input), Ok(n));
            again.play().unwrap();
            drained(&again, cycle * CAPACITY as u64);
            again.pause().unwrap();
        }
    }
}
