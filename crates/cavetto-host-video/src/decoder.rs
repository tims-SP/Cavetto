//! Thread-bound native decoder, implementing the private ABI in native/decoder.h.
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const MIN_FILE_LEN: u64 = 8;
const MAX_FILE_LEN: u64 = 512 * 1024 * 1024;
const MAX_DIM: u32 = 8192;
const MAX_PIXELS: u64 = 3840 * 2160;

#[repr(C)]
struct CvHandle {
    _private: [u8; 0],
}

type CvReadCallback =
    unsafe extern "C" fn(opaque: *mut c_void, offset: i64, out: *mut u8, len: i32) -> i32;

unsafe extern "C" {
    fn cv_open_io(length: i64, callback: CvReadCallback, opaque: *mut c_void) -> *mut CvHandle;
    fn cv_open_video_probe_io(
        length: i64,
        callback: CvReadCallback,
        opaque: *mut c_void,
    ) -> *mut CvHandle;
    fn cv_close(handle: *mut CvHandle);
    fn cv_seek(handle: *mut CvHandle, us: i64) -> i32;
    fn cv_next(handle: *mut CvHandle) -> i32;
    fn cv_pts_us(handle: *mut CvHandle) -> i64;
    fn cv_video_end_us(handle: *mut CvHandle) -> i64;
    fn cv_video_track_end_us(handle: *mut CvHandle) -> i64;
    fn cv_duration_us(handle: *mut CvHandle) -> i64;
    fn cv_has_audio(handle: *mut CvHandle) -> i32;
    fn cv_width(handle: *mut CvHandle) -> u32;
    fn cv_height(handle: *mut CvHandle) -> u32;
    fn cv_len(handle: *mut CvHandle) -> u32;
    fn cv_data(handle: *mut CvHandle) -> *const u8;
}

struct IoState {
    file: File,
    cancelled: Arc<AtomicBool>,
    len: u64,
}

pub(crate) enum Packet {
    Video {
        pts: i64,
        end: i64,
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
    },
    Audio {
        pts: i64,
        samples: Vec<f32>,
    },
    Again,
    End,
}

pub(crate) struct Decoder {
    handle: *mut CvHandle,
    io: Arc<IoState>,
}

/// A second cursor on the same authorized input. It stops at the next
/// picture beyond the display or the drained end of the video track.
pub(crate) struct VideoProbe {
    decoder: Decoder,
    furthest_end: Option<i64>,
    drained: bool,
}

impl VideoProbe {
    pub(crate) fn at_end(&mut self, displayed_end: i64) -> Result<bool, String> {
        // Return to the player loop between batches so pause, seek and
        // cancellation can still be handled during a long run of audio packets.
        for _ in 0..16 {
            if self.furthest_end.is_some_and(|end| end > displayed_end) {
                return Ok(false);
            }
            if self.drained {
                return Ok(self.furthest_end.is_some());
            }
            // SAFETY: the probe owns a live handle on this worker. Its video
            // output carries timing instead of a borrowed pixel buffer.
            match unsafe { cv_next(self.decoder.handle) } {
                0 => self.drained = true,
                1 => {
                    let end = unsafe { cv_video_end_us(self.decoder.handle) };
                    self.furthest_end = Some(self.furthest_end.map_or(end, |latest| latest.max(end)));
                }
                3 => {}
                _ => return Err("Video track end could not be verified".into()),
            }
        }
        Ok(false)
    }
}

unsafe extern "C" fn read_callback(
    opaque: *mut c_void,
    offset: i64,
    out: *mut u8,
    len: i32,
) -> i32 {
    if opaque.is_null() {
        return -1;
    }
    if out.is_null() || len < 0 || offset < 0 {
        return -1;
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `opaque` comes from the shared `Arc<IoState>` and outlives the
        // handle. The callback is invoked synchronously on the same thread, and `IoState` is not
        // mutated concurrently, so a shared reference is valid for the duration of the call.
        let state = unsafe { &*(opaque as *const IoState) };

        if state.cancelled.load(Ordering::Relaxed) {
            return -1;
        }

        let start = offset as u64;
        if start >= state.len {
            return 0;
        }

        let available = state.len - start;
        let want = (len as u64).min(available) as usize;
        if want == 0 {
            return 0;
        }

        // SAFETY: The C side passed a writable buffer of at least `len` bytes, and `want <= len`.
        // `The worker initializes the range before creating the slice and` writes only into that buffer.
        let buf = unsafe {
            std::ptr::write_bytes(out, 0, want);
            std::slice::from_raw_parts_mut(out, want)
        };
        let mut file = &state.file;
        if file.seek(SeekFrom::Start(start)).is_err() {
            return -1;
        }

        let mut filled = 0usize;
        while filled < want {
            if state.cancelled.load(Ordering::Acquire) {
                return -1;
            }
            let n = match file.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return -1,
            };
            filled += n;
        }

        i32::try_from(filled).unwrap_or(-1)
    }));

    match result {
        Ok(n) => n,
        Err(_) => -1,
    }
}

impl Decoder {
    pub(crate) fn open(file: File, cancelled: Arc<AtomicBool>) -> Result<Self, String> {
        let meta = file
            .metadata()
            .map_err(|e| format!("failed to inspect input file: {e}"))?;

        if !meta.is_file() {
            return Err("input is not a regular file".to_string());
        }

        let len = meta.len();
        if !(MIN_FILE_LEN..=MAX_FILE_LEN).contains(&len) {
            return Err(format!(
                "input file size {len} is outside the allowed range {MIN_FILE_LEN}..={MAX_FILE_LEN}"
            ));
        }

        Self::open_io(Arc::new(IoState { file, cancelled, len }), false)
    }

    fn open_io(io: Arc<IoState>, picture_only: bool) -> Result<Self, String> {
        let opaque = Arc::as_ptr(&io).cast_mut().cast::<c_void>();
        // SAFETY: IoState stays alive until after the handle closes. Both
        // cursors invoke the callback synchronously on this worker.
        let handle = unsafe {
            if picture_only {
                cv_open_video_probe_io(io.len as i64, read_callback, opaque)
            } else {
                cv_open_io(io.len as i64, read_callback, opaque)
            }
        };
        if handle.is_null() {
            return Err("failed to open decoder".into());
        }
        Ok(Self { handle, io })
    }

    pub(crate) fn probe_video(&self, position: i64) -> Result<VideoProbe, String> {
        let mut decoder = Self::open_io(self.io.clone(), true)?;
        if position > 0 && decoder.seek(position).is_err() {
            decoder = Self::open_io(self.io.clone(), true)?;
        }
        Ok(VideoProbe {
            decoder,
            furthest_end: None,
            drained: false,
        })
    }

    pub(crate) fn next(&mut self) -> Result<Packet, String> {
        // SAFETY: `self.handle` is a non-null handle obtained from `cv_open_io` and remains valid
        // until `Drop` closes it. No aliasing references to the C object exist in Rust.
        let code = unsafe { cv_next(self.handle) };

        match code {
            0 => Ok(Packet::End),
            3 => Ok(Packet::Again),
            1 => {
                // SAFETY: `self.handle` is valid as above. The getters read scalar metadata from
                // the C handle on the same thread, before any operation invalidates borrows.
                let pts = unsafe { cv_pts_us(self.handle) };
                // SAFETY: scalar metadata for this video output, before another decoder call.
                let end = unsafe { cv_video_end_us(self.handle) };
                // SAFETY: `self.handle` is valid; scalar getter.
                let width = unsafe { cv_width(self.handle) };
                // SAFETY: `self.handle` is valid; scalar getter.
                let height = unsafe { cv_height(self.handle) };
                // SAFETY: `self.handle` is valid; scalar getter.
                let len = unsafe { cv_len(self.handle) };

                if width == 0
                    || height == 0
                    || width > MAX_DIM
                    || height > MAX_DIM
                    || (width as u64) * (height as u64) > MAX_PIXELS
                {
                    return Err(format!(
                        "invalid video dimensions {width}x{height} reported by decoder"
                    ));
                }

                let expected = (width as u64)
                    .checked_mul(height as u64)
                    .and_then(|p| p.checked_mul(4))
                    .ok_or_else(|| "video frame size overflow".to_string())?;

                if len as u64 != expected {
                    return Err(format!(
                        "decoder reported {len} bytes but {width}x{height} RGBA8 needs {expected}"
                    ));
                }

                // SAFETY: `self.handle` is valid; the getter returns a pointer to a borrowed
                // buffer that remains valid until the next call to `cv_next`, `cv_seek`, or
                // `cv_close`. We copy it immediately below.
                let data_ptr = unsafe { cv_data(self.handle) };
                if data_ptr.is_null() {
                    return Err("decoder returned null video data".to_string());
                }

                // SAFETY: The decoder guarantees `cv_data` points to `cv_len` readable bytes
                // (validated above to match the frame size) valid until the next handle operation.
                // Copying into a new allocation before any such operation is thus sound.
                let bytes = unsafe { std::slice::from_raw_parts(data_ptr, len as usize) };
                let rgba: Arc<[u8]> = Arc::from(bytes);

                Ok(Packet::Video {
                    pts,
                    end,
                    width,
                    height,
                    rgba,
                })
            }
            2 => {
                // SAFETY: `self.handle` is valid; scalar getter on the same thread.
                let pts = unsafe { cv_pts_us(self.handle) };
                // SAFETY: `self.handle` is valid; scalar getter.
                let len = unsafe { cv_len(self.handle) };

                if len == 0 || len > 48000 * 4 * 8 || len % 8 != 0 {
                    return Err(format!(
                        "decoder reported {len} audio bytes, invalid stereo packet"
                    ));
                }

                // SAFETY: `self.handle` is valid; borrowed buffer valid until next handle
                // operation, and copied immediately.
                let data_ptr = unsafe { cv_data(self.handle) };
                if len != 0 && data_ptr.is_null() {
                    return Err("decoder returned null audio data".to_string());
                }

                let mut samples = Vec::with_capacity(len as usize / 4);
                if len != 0 {
                    // SAFETY: `cv_data` points to `len` readable bytes for the current audio
                    // packet. We reinterpret them as interleaved native-endian float32 samples by
                    // copying through explicit byte reads to avoid alignment assumptions.
                    let bytes = unsafe { std::slice::from_raw_parts(data_ptr, len as usize) };
                    for chunk in bytes.chunks_exact(4) {
                        samples.push(f32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                    }
                }

                Ok(Packet::Audio { pts, samples })
            }
            other if other < 0 => Err(format!("decoder next() failed with code {other}")),
            other => Err(format!("decoder next() returned unknown code {other}")),
        }
    }

    pub(crate) fn seek(&mut self, us: i64) -> Result<(), String> {
        if us < 0 {
            return Err(format!("seek target {us} is negative"));
        }

        // SAFETY: `self.handle` is valid and owned by `self`; `cv_seek` is called synchronously on
        // the same thread with no other references to the C object.
        let rc = unsafe { cv_seek(self.handle, us) };

        if rc == 0 {
            Ok(())
        } else {
            Err(format!("decoder seek({us}) failed with code {rc}"))
        }
    }

    pub(crate) fn duration(&self) -> Option<i64> {
        // SAFETY: `self.handle` is valid as long as `self` is alive and not yet dropped; the
        // getter is a scalar read on the same thread.
        let d = unsafe { cv_duration_us(self.handle) };
        if d < 0 {
            None
        } else {
            Some(d)
        }
    }

    pub(crate) fn video_track_end(&self) -> Option<i64> {
        // SAFETY: the private scalar getter uses this live, thread-bound handle.
        let end = unsafe { cv_video_track_end_us(self.handle) };
        (end > 0).then_some(end)
    }

    pub(crate) fn has_audio(&self) -> bool {
        // SAFETY: `self.handle` is valid as long as `self` is alive; scalar getter.
        unsafe { cv_has_audio(self.handle) != 0 }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` was obtained from `cv_open_io` and has not been closed yet.
            // It is closed exactly once here, and `self.io` is dropped afterwards, so the
            // callback's opaque pointer stays valid until the handle is gone.
            unsafe { cv_close(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}
