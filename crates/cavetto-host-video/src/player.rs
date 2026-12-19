//! mpv's private, inherited socket is the only control channel. No public socket,
//! shell invocation, user scripts or automatic companion file lookup.
#[cfg(unix)]
use crate::err;
#[cfg(unix)]
use serde_json::json;
use serde_json::Value;
use std::fs::File;
#[cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::Child;
#[cfg(unix)]
use std::process::Stdio;
use std::sync::{mpsc, Arc, Mutex};

#[derive(Default, Debug, Clone)]
pub struct Status {
    pub loaded: bool,
    playback_started: bool,
    pub done: Option<String>,
    pub error: Option<String>,
    props: Value,
}

impl Status {
    pub fn seconds(&self) -> f64 {
        self.props["time-pos"].as_f64().unwrap_or_default()
    }

    /// file-loaded can precede the initial seek and the first time-pos.
    /// Never overwrite a saved position with the UI's loading placeholder.
    pub fn checkpoint_position(&self) -> Option<f64> {
        if !self.loaded || !self.playback_started {
            return None;
        }
        self.props["time-pos"]
            .as_f64()
            .filter(|p| p.is_finite() && *p >= 0.)
    }

    pub fn prop(&self, name: &str) -> &Value {
        &self.props[name]
    }

    pub fn tracks(&self, kind: &str) -> String {
        self.props["track-list"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["type"] == kind && t["selected"] == true)
            .and_then(|t| {
                ["lang", "title", "codec"]
                    .iter()
                    .find_map(|k| t[*k].as_str())
            })
            .unwrap_or("Off")
            .chars()
            .take(40)
            .collect()
    }

    #[cfg(unix)]
    fn update(&mut self, data: Value) {
        if let Some(error) = data["error"].as_str().filter(|e| *e != "success") {
            self.error = Some(format!("Player command failed · {error}"));
        }
        match data["event"].as_str() {
            Some("file-loaded") => self.loaded = true,
            Some("playback-restart") => self.playback_started = true,
            Some("end-file") => self.done = data["reason"].as_str().map(String::from),
            Some("property-change") if !data["data"].is_null() || data["name"] != "time-pos" => {
                if let Some(name) = data["name"].as_str() {
                    self.props[name] = data["data"].clone();
                }
            }
            _ => {}
        }
    }
}

pub struct Player {
    child: Child,
    commands: mpsc::SyncSender<Value>,
    status: Arc<Mutex<Status>>,
}

impl Player {
    #[cfg(not(unix))]
    pub fn launch(_: &Path, _: f64) -> Result<Self, String> {
        Err("Playback requires a host with Unix descriptor support and mpv.".into())
    }

    #[cfg(unix)]
    pub fn launch(path: &Path, start: f64) -> Result<Self, String> {
        Self::launch_file(File::open(path).map_err(err)?, start)
    }

    #[cfg(not(unix))]
    pub fn launch_file(_: File, _: f64) -> Result<Self, String> {
        Err("Playback requires a host with Unix descriptor support and mpv.".into())
    }

    /// The caller validates the opened media. Pass that descriptor to the
    /// decoder so it cannot reopen a changed path or discover sidecar files.
    #[cfg(unix)]
    pub fn launch_file(file: File, start: f64) -> Result<Self, String> {
        use std::{os::fd::OwnedFd, os::unix::net::UnixStream};
        if !file.metadata().map_err(err)?.is_file() || !start.is_finite() || start < 0.0 {
            return Err("Expected a regular video file and a valid playback position".into());
        }
        let (ipc, peer) = UnixStream::pair().map_err(err)?;
        let mut output = ipc.try_clone().map_err(err)?;
        let mut command = crate::child_command("mpv");
        command.args([
            "--no-config",
            "--load-scripts=no",
            "--autoload-files=no",
            "--access-references=no",
            "--ytdl=no",
            "--terminal=no",
            "--input-terminal=no",
            "--input-ipc-client=fd://1",
            "--autofit=70%x70%",
            "--title=Cavetto Video",
        ]);
        #[cfg(target_os = "linux")]
        if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty())
            && !std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
        {
            // GPUI's X11 backend uses Vulkan. Prefer the same hardware and
            // fall back to X11 software scaling on remote or virtual displays.
            // Forcing software Vulkan can paint only the subtitle plane.
            // Probing unrelated DRM contexts can also consume our stdin FD.
            command.args(["--gpu-context=x11vk", "--vo=gpu,x11"]);
        }
        #[cfg(test)]
        command.args(["--ao=null", "--vo=null", "--pause"]);
        let child = command
            .arg(format!("--start={start:.3}"))
            .arg("--")
            .arg("fd://0")
            .stdin(Stdio::from(file))
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not start mpv · {e}"))?;
        let (commands, rx) = mpsc::sync_channel::<Value>(16);
        let status = Arc::new(Mutex::new(Status::default()));
        let target = status.clone();
        std::thread::spawn(move || {
            // Subscribe once; ignore high-frequency position changes between UI samples.
            let props = [
                "time-pos",
                "duration",
                "pause",
                "speed",
                "volume",
                "mute",
                "audio-device",
                "audio-device-list",
                "current-ao",
                "video-format",
                "audio-codec-name",
                "track-list",
                "width",
                "height",
                "sub-text",
            ];
            let watch = props
                .iter()
                .enumerate()
                .map(|(i, name)| json!(["observe_property", i, name]));
            for cmd in watch.chain(rx) {
                if writeln!(output, "{}", json!({"command":cmd})).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut input = BufReader::new(ipc);
            let mut line = Vec::new();
            loop {
                line.clear();
                if input
                    .by_ref()
                    .take(2_097_152)
                    .read_until(b'\n', &mut line)
                    .is_err()
                    || !line.ends_with(b"\n")
                {
                    break;
                }
                if let Ok(data) = serde_json::from_slice(&line) {
                    target.lock().unwrap().update(data);
                }
            }
            target
                .lock()
                .unwrap()
                .done
                .get_or_insert_with(|| "disconnected".into());
        });
        Ok(Self {
            child,
            commands,
            status,
        })
    }

    pub fn send(&self, cmd: Value) -> Result<(), String> {
        self.commands
            .try_send(cmd)
            .map_err(|_| "Player busy or disconnected".into())
    }

    pub fn status(&self) -> Status {
        let mut locked = self.status.lock().unwrap();
        let snapshot = locked.clone();
        locked.error = None;
        snapshot
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(all(unix, test))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait(player: &Player, predicate: impl Fn(&Status) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let s = player.status();
            assert!(s.error.is_none() && Instant::now() < deadline, "{s:?}");
            if predicate(&s) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn loading_cannot_replace_a_checkpoint_but_seeking_to_zero_can() {
        let mut status = Status::default();
        let position = |value| json!({"event":"property-change", "name":"time-pos", "data":value});
        status.update(position(Value::Null));
        status.update(json!({"event":"file-loaded"}));
        assert_eq!(status.checkpoint_position(), None);
        status.update(position(json!(0.0)));
        assert_eq!(status.checkpoint_position(), None);
        status.update(position(json!(4.0)));
        status.update(json!({"event":"playback-restart"}));
        assert_eq!(status.checkpoint_position(), Some(4.0));
        status.update(position(Value::Null));
        assert_eq!(status.checkpoint_position(), Some(4.0));
        status.update(position(json!(0.0)));
        assert_eq!(status.checkpoint_position(), Some(0.0));
    }

    #[test]
    #[ignore = "requires ffmpeg and mpv, see VIDEO.md"]
    fn real_av_seek_captions_speed_and_completion() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test video.mp4");
        assert!(crate::child_command("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x90:r=20",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440",
                "-t",
                "6",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac"
            ])
            .arg(&file)
            .status()
            .unwrap()
            .success());
        let player = Player::launch(&file, 1.).unwrap();
        wait(&player, |s| {
            s.loaded
                && s.prop("pause") == true
                && s.prop("video-format") == "mpeg4"
                && s.prop("audio-codec-name") == "aac"
                && s.seconds() >= 0.9
        });
        player
            .send(json!([
                "sub-add",
                "memory://1\n00:00:00,000 --> 00:00:05,900\nText\n",
                "select",
                "Captions"
            ]))
            .unwrap();
        player.send(json!(["seek", 3., "absolute+exact"])).unwrap();
        player.send(json!(["set_property", "speed", 2.0])).unwrap();
        player.send(json!(["cycle", "pause"])).unwrap();
        wait(&player, |s| {
            s.seconds() > 3.1
                && s.prop("speed") == 2.
                && s.prop("sub-text") == "Text"
                && s.prop("audio-device-list").is_array()
        });
        player.send(json!(["cycle", "pause"])).unwrap();
        wait(&player, |s| s.prop("pause") == true);
        player.send(json!(["cycle", "pause"])).unwrap();
        wait(&player, |s| s.done.as_deref() == Some("eof"));
    }
}
