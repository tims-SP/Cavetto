//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! A session owns one private mpv process for one selected item. The caller
//! checks the active provider before polling. No process survives a reload.
use super::{library_path, open_regular, validate_existing_path, VideosState, VIDEO_LIMIT};
use cavetto_host_video::{Player, CAPTION_LIMIT};
use serde_json::json;
use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
    time::{Duration, Instant},
};

const CAPTION_TRACK: &str = "Cavetto subtitles";
pub(super) const LOCAL_PLAYBACK: bool = cfg!(all(
    unix,
    not(any(target_os = "android", target_os = "ios"))
));

pub(super) struct Playback {
    player: Player,
    started: Instant,
    next_sample: Instant,
    next_position: Instant,
    last_checkpoint: Instant,
    captions_pending: bool,
    awaiting_frame: bool,
    pending_pause: Option<(bool, Instant)>,
}

impl VideosState {
    pub fn has_player(&self) -> bool {
        self.session.is_some()
    }

    pub(super) fn opening(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.awaiting_frame || matches!(s.pending_pause, Some((false, _))))
    }

    pub(super) fn pausing(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| matches!(s.pending_pause, Some((true, _))))
    }

    pub fn stop(&mut self) {
        if self.session.take().is_some() {
            self.status = "Paused".into();
        }
        self.playing = false;
    }

    /// Requires a still-authorized business directory. On revocation the
    /// owner calls stop instead, without writing to the retired sandbox.
    pub fn checkpoint_and_stop(&mut self, business: &Path) -> Result<(), String> {
        let Some(session) = &self.session else {
            return Ok(());
        };
        if let (Some(id), Some(position)) =
            (&self.current, session.player.status().checkpoint_position())
        {
            self.positions.insert(id.clone(), position);
        }
        self.stop();
        self.save(business)
    }

    fn checked_file(&self, root: &Path) -> Result<File, String> {
        let id = self.current.as_deref().ok_or("select a video first")?;
        let record = self.record(id)?;
        if record.id != super::short(record.path.as_bytes()) || record.name != record.path {
            return Err("invalid playlist reference".into());
        }
        let path =
            validate_existing_path(root, &record.path, &["mp4", "webm", "mkv"], VIDEO_LIMIT)?;
        let mut file = open_regular(&path, VIDEO_LIMIT)?;
        // Never give a text playlist or an arbitrary renamed file to the decoder.
        let mut header = [0; 8];
        file.read_exact(&mut header)
            .map_err(|_| "Incomplete video header")?;
        let ebml = header[..4] == [0x1a, 0x45, 0xdf, 0xa3];
        let iso = matches!(
            &header[4..],
            b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free"
        );
        if !ebml && !iso {
            return Err("Expected MP4, WebM or Matroska video".into());
        }
        file.rewind()
            .map_err(|_| "Cannot read the selected video")?;
        Ok(file)
    }

    pub fn play(&mut self, business: &Path, root: &Path) -> Result<(), String> {
        if !LOCAL_PLAYBACK {
            return Err("Playback unavailable on this host".into());
        }
        let file = self.checked_file(root)?;
        let id = self.current.as_deref().ok_or("select a video first")?;
        if let Some(session) = &mut self.session {
            session
                .player
                .send(json!(["set_property", "pause", false]))?;
            session.pending_pause = Some((false, Instant::now()));
        } else {
            let start = self.positions.get(id).copied().unwrap_or(0.0);
            let player = Player::launch_file(file, start)?;
            let now = Instant::now();
            self.session = Some(Playback {
                player,
                started: now,
                next_sample: now,
                next_position: now,
                last_checkpoint: now,
                captions_pending: self.active_subtitle().is_some(),
                awaiting_frame: true,
                pending_pause: None,
            });
        }
        self.status = "Opening video…".into();
        if let Err(error) = self.save(business) {
            self.stop();
            return Err(error);
        }
        Ok(())
    }

    pub fn pause(&mut self, business: &Path, root: &Path) -> Result<(), String> {
        if let Some(session) = &mut self.session {
            session
                .player
                .send(json!(["set_property", "pause", true]))?;
            // Keep the last acknowledged state until mpv supplies the actual
            // stopped timestamp. A speculative "Paused" revision here can
            // invalidate the very next click on a seek control.
            session.pending_pause = Some((true, Instant::now()));
            self.status = "Pausing…".into();
            return Ok(());
        }
        self.checked_current(root)?;
        self.playing = false;
        self.status = "Paused".into();
        self.save(business)
    }

    pub(super) fn send_seek(&self, position: f64) -> Result<(), String> {
        if let Some(session) = &self.session {
            session
                .player
                .send(json!(["seek", position, "absolute+exact"]))?;
        }
        Ok(())
    }

    pub fn subtitle_file(
        &mut self,
        business: &Path,
        root: &Path,
        path: &str,
    ) -> Result<(), String> {
        self.checked_current(root)?;
        let (_, bytes) = library_path(root, path, &["srt", "vtt"], CAPTION_LIMIT)?;
        self.subtitle(
            business,
            std::str::from_utf8(&bytes).map_err(|_| "Use UTF-8 subtitles")?,
        )
    }

    pub fn clear_subtitle(&mut self, business: &Path) -> Result<(), String> {
        let id = self.current.as_ref().ok_or("select a video first")?;
        let mut next = self.draft();
        next.subtitles.remove(id);
        next.status = "Subtitles cleared".into();
        self.commit(business, next)?;
        self.captions_changed();
        Ok(())
    }

    pub(super) fn captions_changed(&mut self) {
        if let Some(session) = &mut self.session {
            session.captions_pending = true;
        }
    }

    /// Sample the player's IPC state without waiting for a decoder response.
    /// Publish playback position at most once per second. Each publish
    /// changes the composed Surface revision, including for pending clicks.
    /// Pause and completion take effect on the next sample without waiting.
    pub fn poll(&mut self, business: &Path) -> Result<bool, String> {
        let Some(session) = &mut self.session else {
            return Ok(false);
        };
        let now = Instant::now();
        if now < session.next_sample {
            return Ok(false);
        }
        session.next_sample = now + Duration::from_millis(250);
        let state = session.player.status();
        let id = self.current.as_ref().ok_or("no active video")?;
        let position = state.checkpoint_position();
        let timeout = position.is_none() && session.started.elapsed() > Duration::from_secs(45);
        let unresponsive = session.pending_pause.is_some_and(|(target, sent)| {
            state.prop("pause").as_bool() != Some(target)
                && sent.elapsed() > Duration::from_secs(10)
        });
        if state.done.is_some() || timeout || unresponsive || state.error.is_some() {
            let status = match state.done.as_deref() {
                Some("eof") => {
                    self.positions.insert(id.clone(), 0.0);
                    "Video finished"
                }
                Some("quit" | "stop") => "Stopped",
                _ if timeout => "Video took too long to open",
                _ if unresponsive => "No response from the media player. Try playing again.",
                _ => "Playback failed. Check the file and the local media player.",
            };
            self.stop();
            self.status = status.into();
            self.save(business)?;
            return Ok(true);
        }
        if !state.loaded {
            return Ok(false);
        }
        if session.captions_pending {
            // Retire only copies loaded by this session. Embedded subtitles
            // and the source file in Home must survive replacement or clear.
            for track in state.prop("track-list").as_array().into_iter().flatten() {
                if track["type"] == "sub"
                    && track["external"] == true
                    && track["title"] == CAPTION_TRACK
                {
                    if let Some(track_id) = track["id"].as_i64() {
                        session.player.send(json!(["sub-remove", track_id]))?;
                    }
                }
            }
            if let Some(text) = self
                .subtitles
                .get(id)
                .filter(|_| !self.invalid_subtitles.contains(id))
            {
                session.player.send(json!([
                    "sub-add",
                    format!("memory://{text}"),
                    "select",
                    CAPTION_TRACK
                ]))?;
            } else {
                session.player.send(json!(["set_property", "sid", "no"]))?;
            }
            session.captions_pending = false;
        }
        // mpv can report pause=false while video output is still starting.
        // Wait for a real playback position before claiming it is running.
        let (Some(position), Some(paused)) = (position, state.prop("pause").as_bool()) else {
            return Ok(false);
        };
        if session
            .pending_pause
            .is_some_and(|(target, _)| target != paused)
        {
            return Ok(false);
        }
        let acknowledged = session.pending_pause.take().is_some();
        let first_frame = std::mem::take(&mut session.awaiting_frame);
        let was_playing = self.playing;
        self.playing = !paused;
        let mut changed = first_frame || acknowledged || self.playing != was_playing;
        if changed {
            self.status = if self.playing { "Playing" } else { "Paused" }.into();
        }
        if changed || paused || now >= session.next_position {
            session.next_position = now + Duration::from_secs(1);
            let current = self.positions.entry(id.clone()).or_default();
            if (*current - position).abs() >= 0.1 {
                *current = position;
                changed = true;
            }
        }
        if changed && (!self.playing || session.last_checkpoint.elapsed() >= Duration::from_secs(5))
        {
            session.last_checkpoint = now;
            self.save(business)?;
        }
        Ok(changed)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    fn wait_for(
        state: &mut VideosState,
        business: &Path,
        predicate: impl Fn(&VideosState, &cavetto_host_video::Status) -> bool,
    ) {
        let start = Instant::now();
        loop {
            state.poll(business).unwrap();
            assert!(state.has_player(), "{}", state.status);
            let decoder = state.session.as_ref().unwrap().player.status();
            assert!(decoder.error.is_none(), "{decoder:?}");
            if predicate(state, &decoder) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{decoder:?}");
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    #[test]
    #[ignore = "requires a Linux display, mpv and a local 8s MP4 in CAVETTO_TEST_VIDEO"]
    fn real_video_session_stops_and_restores_only_the_checkpoint() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let dir = temp.path().join("business");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&dir).unwrap();
        let fixture = std::env::var_os("CAVETTO_TEST_VIDEO").expect("provide CAVETTO_TEST_VIDEO");
        for name in ["one.mp4", "two.mp4"] {
            fs::copy(&fixture, home.join(name)).unwrap();
        }
        fs::write(
            home.join("captions.srt"),
            "1\n00:00:00,000 --> 00:00:07,900\nLocal text\n",
        )
        .unwrap();

        let mut video = VideosState::default();
        video.import(&dir, &home, "one.mp4").unwrap();
        video.import(&dir, &home, "two.mp4").unwrap();
        let chosen = video.current.clone().unwrap();
        video.subtitle_file(&dir, &home, "captions.srt").unwrap();
        video.play(&dir, &home).unwrap();
        assert!(!video.playing, "opening is not a decoder acknowledgement");
        wait_for(&mut video, &dir, |v, s| {
            v.playing && s.seconds() > 0.1 && s.prop("sub-text") == "Local text"
        });
        video.pause(&dir, &home).unwrap();
        assert!(video.pausing());
        assert!(video.playing, "queued pause is not an acknowledgement");
        wait_for(&mut video, &dir, |v, s| {
            !v.playing && s.prop("pause") == true
        });
        assert!(!video.pausing());
        video.clear_subtitle(&dir).unwrap();
        wait_for(&mut video, &dir, |_, s| {
            s.tracks("sub") == "Off" && s.prop("sub-text").as_str().unwrap_or_default().is_empty()
        });
        assert_eq!(
            VideosState::load(&dir).unwrap().payload(&home)["subtitle_loaded"],
            false
        );
        assert!(home.join("captions.srt").is_file());
        video.subtitle_file(&dir, &home, "captions.srt").unwrap();
        wait_for(&mut video, &dir, |_, s| s.prop("sub-text") == "Local text");
        video.seek(&dir, &home, 3.0).unwrap();
        wait_for(&mut video, &dir, |_, s| (s.seconds() - 3.0).abs() < 0.2);
        video.checkpoint_and_stop(&dir).unwrap();
        assert!(!video.has_player());
        let mut restored = VideosState::load(&dir).unwrap();
        assert!(!restored.playing && !restored.has_player());
        assert!((restored.positions[&chosen] - 3.0).abs() < 0.2);

        restored.play(&dir, &home).unwrap();
        wait_for(&mut restored, &dir, |v, s| v.playing && s.seconds() >= 3.0);
        restored.step(&dir, 1).unwrap();
        assert!(!restored.has_player() && !restored.playing);
        assert_ne!(restored.current.as_deref(), Some(chosen.as_str()));
        assert!(home.join("two.mp4").is_file());
    }
}
