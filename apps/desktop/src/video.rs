//! Video library, persistent playlist, and controls for a native mpv playback
//! window. All externally supplied media must be selected by the user.
mod player;
mod remote;

use crate::{input::Input, library::*, Share};
use gpui::{div, prelude::*, px, rgb, Context, Entity, EventEmitter, Window};
use player::{Player, Status};
use remote::Reply;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;

const MEDIA: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "ogv", "mpeg", "mpg",
];
const SUBS: &[&str] = &["srt", "vtt"];
const STATE: &str = "playlist.json";

#[derive(Default, Serialize, Deserialize)]
struct Playlist {
    queue: Vec<String>,
    progress: BTreeMap<String, f64>,
    #[serde(default)]
    stamps: BTreeMap<String, Stamp>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Stamp {
    bytes: u64,
    modified: std::time::SystemTime,
}

impl Stamp {
    fn read(path: &std::path::Path) -> Option<Self> {
        let metadata = path.metadata().ok()?;
        Some(Self {
            bytes: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

impl Playlist {
    // A replacement under an old name must not seek to a stale position.
    fn resume(&mut self, name: &str, stamp: Option<Stamp>) -> f64 {
        if stamp.is_some() && self.stamps.get(name) == stamp.as_ref() {
            return self.progress.get(name).copied().unwrap_or_default();
        }
        self.clear(name);
        0.0
    }

    fn clear(&mut self, name: &str) {
        self.stamps.remove(name);
        self.progress.remove(name);
    }

    fn remember(&mut self, name: &str, stamp: Option<Stamp>, at: f64) {
        if let Some(stamp) = stamp {
            self.stamps.insert(name.into(), stamp);
            self.progress.insert(name.into(), at.max(0.));
        }
    }
}

struct Playback {
    engine: Player,
    title: String,
    from_queue: bool,
    stamp: Option<Stamp>,
    // Preserve remote media exactly until the decoder session ends.
    remote: Option<NamedTempFile>,
    status: Status,
    checkpoint: Instant,
}

pub struct Video {
    library: Library,
    playlist: Playlist,
    files: Vec<String>,
    subs: Vec<String>,
    current: Option<Playback>,
    message: String,
    address: Entity<Input>,
    pending: Option<Arc<AtomicBool>>,
    revision: u64,
    devices: Vec<(String, String)>,
    casting: Option<(String, String)>,
    page: usize,
}

impl EventEmitter<Share> for Video {}

impl Drop for Video {
    fn drop(&mut self) {
        self.cancel();
        self.stop();
    }
}

fn clock(seconds: f64) -> String {
    let n = seconds as u64;
    format!("{:02}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
}

impl Video {
    pub fn open(
        state: PathBuf,
        library: PathBuf,
        cx: &mut gpui::App,
    ) -> Result<Entity<Self>, String> {
        let library = Library::new(state, library)?;
        let mut this = Self {
            playlist: library.load(STATE)?,
            library,
            files: vec![],
            subs: vec![],
            current: None,
            message: "Select a library video to open its playback window.".into(),
            address: cx.new(|cx| Input::new("Direct HTTPS video or subtitle URL", cx)),
            pending: None,
            revision: 0,
            devices: vec![],
            casting: None,
            page: 0,
        };
        this.refresh()?;
        Ok(cx.new(|cx: &mut Context<Self>| {
            cx.spawn(async move |entity, cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if entity
                    .update(cx, |this, cx| {
                        if this.current.is_some() {
                            this.tick();
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            })
            .detach();
            this
        }))
    }

    pub fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        if let Ok(name) = self.library.relative(&path, SUBS) {
            self.add_sub(&name)?;
        } else {
            let name = self.library.relative(&path, MEDIA)?;
            self.start(&name, false)?;
        }
        cx.notify();
        Ok(())
    }

    pub fn session(&self) -> Option<u64> {
        self.current.as_ref().map(|_| self.revision)
    }

    pub fn receive_subtitles(
        &mut self,
        session: u64,
        data: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.session() != Some(session) {
            return Err("Playback changed. Select the subtitles again.".into());
        }
        self.subtitle(remote::captions(data)?)?;
        self.message = "Captions sent to player".into();
        cx.notify();
        Ok(())
    }

    fn refresh(&mut self) -> Result<(), String> {
        self.files = self.library.scan(MEDIA)?;
        self.subs = self.library.scan(SUBS)?;
        self.page = 0;
        Ok(())
    }

    fn persist(&mut self) {
        if let Err(e) = self.library.store(STATE, &self.playlist) {
            self.message = format!("Could not save playlist · {e}");
        }
    }

    fn stop(&mut self) {
        self.revision += 1;
        if let Some(session) = self.current.take() {
            let status = session.engine.status();
            if let (None, Some(position)) = (&session.remote, status.checkpoint_position()) {
                self.playlist
                    .remember(&session.title, session.stamp, position);
                self.persist();
            }
        }
    }

    fn start(&mut self, name: &str, queued: bool) -> Result<(), String> {
        let path = self.library.path(name)?;
        self.library.relative(&path, MEDIA)?;
        self.stop();
        let stamp = Stamp::read(&path);
        let resume = self.playlist.resume(name, stamp);
        let engine = Player::launch(&path, resume)?;
        self.current = Some(Playback {
            engine,
            title: name.into(),
            from_queue: queued,
            stamp,
            remote: None,
            status: Status::default(),
            checkpoint: Instant::now(),
        });
        self.message = "Opening video…".into();
        Ok(())
    }

    fn next(&mut self) {
        if let Some(name) = self.playlist.queue.first().cloned() {
            if let Err(e) = self.start(&name, true) {
                self.message = e;
            }
        }
    }

    fn tick(&mut self) {
        let Some(current) = &mut self.current else {
            return;
        };
        let previous = current.status.loaded;
        current.status = current.engine.status();
        let status = &current.status;
        if status.loaded && !previous {
            self.message = "Playing in the Cavetto Video window".into();
        }
        if let Some(error) = &status.error {
            self.message = error.clone();
        }
        if let Some(reason) = status.done.clone() {
            if reason == "eof" {
                let ended = self.current.take().unwrap();
                self.revision += 1;
                self.message = "Playback complete".into();
                if ended.remote.is_none() {
                    self.playlist.clear(&ended.title);
                }
                if ended.from_queue {
                    self.playlist.queue.retain(|name| *name != ended.title);
                }
                self.persist();
                if ended.from_queue {
                    self.next();
                }
            } else {
                self.message = match reason.as_str() {
                    "quit" | "stop" => "Playback stopped",
                    _ => "Playback failed. Check the media file and mpv output support.",
                }
                .into();
                self.stop();
            }
        } else if current.remote.is_none()
            && status.loaded
            && current.checkpoint.elapsed() >= Duration::from_secs(5)
        {
            let Some(position) = status.checkpoint_position() else {
                return;
            };
            current.checkpoint = Instant::now();
            if self.playlist.progress.get(&current.title) != Some(&position) {
                self.playlist
                    .remember(&current.title, current.stamp, position);
                self.persist();
            }
        }
    }

    fn command(&mut self, command: Value) {
        if let Some(session) = &self.current {
            if let Err(e) = session.engine.send(command) {
                self.message = e;
            }
        }
    }

    fn add_sub(&mut self, name: &str) -> Result<(), String> {
        let body = remote::captions(self.library.read(name, remote::CAPTION_LIMIT)?)?;
        self.subtitle(body)
    }

    fn subtitle(&self, body: String) -> Result<(), String> {
        let session = self
            .current
            .as_ref()
            .ok_or("Start a video before adding subtitles")?;
        session.engine.send(json!([
            "sub-add",
            format!("memory://{body}"),
            "select",
            "Captions"
        ]))
    }

    fn fetch(&mut self, caption: bool, cx: &mut Context<Self>) {
        if caption && self.current.is_none() {
            self.message = "Start a video first".into();
            return;
        }
        let url = self.address.read(cx).value();
        self.request(false, move |cancel| remote::fetch(url, caption, cancel), cx)
    }

    fn cast(&mut self, action: &'static str, device: String, cx: &mut Context<Self>) {
        let url = if action == "cast" {
            self.address.read(cx).value()
        } else {
            self.casting
                .as_ref()
                .map(|(_, u)| u.clone())
                .unwrap_or_default()
        };
        self.request(
            true,
            move |cancel| remote::cast(action, device, url, cancel),
            cx,
        );
    }

    fn cancel(&mut self) {
        if let Some(flag) = &self.pending {
            flag.store(true, Ordering::Release);
            self.message = "Cancelling…".into();
        }
    }

    fn request(
        &mut self,
        is_cast: bool,
        job: impl FnOnce(&AtomicBool) -> Result<Reply, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.pending.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending = Some(cancel.clone());
        self.message = if is_cast {
            "Contacting Cast service…"
        } else {
            "Downloading media…"
        }
        .into();
        let revision = self.revision;
        let worker = cancel.clone();
        let task = cx.background_spawn(async move { job(&worker) });
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.pending = None;
                cx.notify();
                if cancel.load(Ordering::Acquire) {
                    this.message = if is_cast {
                        "Control interrupted. Check the receiver."
                    } else {
                        "Download cancelled"
                    }
                    .into();
                    return;
                }
                if !is_cast && revision != this.revision {
                    return;
                }
                let message = result.and_then(|reply| match reply {
                    Reply::Video(file, host) => {
                        let engine = Player::launch(file.path(), 0.)?;
                        this.stop();
                        this.current = Some(Playback {
                            engine,
                            title: host,
                            from_queue: false,
                            stamp: None,
                            remote: Some(file),
                            status: Status::default(),
                            checkpoint: Instant::now(),
                        });
                        Ok("Opening video…".into())
                    }
                    Reply::Caption(body) => this
                        .subtitle(body)
                        .map(|_| "Captions sent to player".into()),
                    Reply::Devices(list) => {
                        let count = list.len();
                        this.devices = list;
                        Ok(format!("{count} Cast devices found"))
                    }
                    Reply::Receiver(info, receiver) => {
                        this.casting = receiver;
                        Ok(format!("Receiver · {info}"))
                    }
                });
                this.message = message.unwrap_or_else(|error| error);
            });
        })
        .detach();
    }

    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut view = div()
            .flex()
            .flex_col()
            .gap_3()
            .bg(rgb(PANEL))
            .rounded_lg()
            .p_4();
        let Some(session) = &self.current else {
            return view
                .child("Video player")
                .child(div().text_color(rgb(MUTED)).child(
                "Browse local files or open a remote video. Playback uses a separate mpv window.",
            ));
        };
        let status = &session.status;
        let duration = status.prop("duration").as_f64().unwrap_or_default();
        let progress = (status.seconds() / duration.max(0.001)).clamp(0., 1.) as f32;
        let label = if status.prop("pause") == true {
            "Resume"
        } else {
            "Pause"
        };
        let track = Rc::new(Cell::new((0.0_f32, 0.0_f32)));
        let bounds = track.clone();
        let revision = self.revision;
        view = view
            .child(
                row()
                    .child(div().text_color(rgb(MINT)).child(session.title.clone()))
                    .child(format!("{} / {}", clock(status.seconds()), clock(duration))),
            )
            .child(
                div()
                    .id("seek")
                    .relative()
                    .w_full()
                    .h(px(8.))
                    .cursor_pointer()
                    .bg(rgb(0x38423e))
                    .child(div().h_full().w(gpui::relative(progress)).bg(rgb(MINT)))
                    .child(
                        gpui::canvas(
                            |_, _, _| (),
                            move |area, _, _, _| {
                                bounds.set((f32::from(area.origin.x), f32::from(area.size.width)));
                            },
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    )
                    .on_click(cx.listener(move |v, event: &gpui::ClickEvent, _, _| {
                        let (left, width) = track.get();
                        if revision == v.revision && duration > 0. && width > 0. {
                            let percent = 100.0
                                * ((f32::from(event.position().x) - left) / width).clamp(0., 1.);
                            v.command(json!(["seek", percent, "absolute-percent+exact"]));
                        }
                    })),
            )
            .child(
                row()
                    .child(button("pause", label, cx, |v, _| {
                        v.command(json!(["cycle", "pause"]))
                    }))
                    .child(button("back", "−10s", cx, |v, _| {
                        v.command(json!(["seek", -10, "relative+exact"]))
                    }))
                    .child(button("skip", "+10s", cx, |v, _| {
                        v.command(json!(["seek", 10, "relative+exact"]))
                    }))
                    .child(button("start", "Restart", cx, |v, _| {
                        v.command(json!(["seek", 0, "absolute+exact"]))
                    }))
                    .child(button("full", "Fullscreen", cx, |v, _| {
                        v.command(json!(["cycle", "fullscreen"]))
                    }))
                    .child(button("stop", "Stop", cx, |v, _| {
                        v.stop();
                        v.message = "Stopped".into();
                    })),
            )
            .child(
                row()
                    .child(format!(
                        "Speed {}×",
                        status.prop("speed").as_f64().unwrap_or(1.)
                    ))
                    .children([0.5, 0.75, 1., 1.25, 1.5, 2.].into_iter().enumerate().map(
                        |(i, speed)| {
                            button(("speed", i), format!("{speed}×"), cx, move |v, _| {
                                v.command(json!(["set_property", "speed", speed]))
                            })
                        },
                    )),
            )
            .child(
                row()
                    .child(button(
                        "mute",
                        if status.prop("mute") == true {
                            "Unmute"
                        } else {
                            "Mute"
                        },
                        cx,
                        |v, _| v.command(json!(["cycle", "mute"])),
                    ))
                    .child(button("soft", "−", cx, |v, _| {
                        v.command(json!(["add", "volume", -5]))
                    }))
                    .child(format!(
                        "{}%",
                        status.prop("volume").as_f64().unwrap_or_default().round()
                    ))
                    .child(button("loud", "+", cx, |v, _| {
                        v.command(json!(["add", "volume", 5]))
                    }))
                    .child(button(
                        "tracks",
                        format!("Audio · {}", status.tracks("audio")),
                        cx,
                        |v, _| v.command(json!(["cycle", "aid"])),
                    ))
                    .child(button(
                        "sub",
                        format!("Subtitles · {}", status.tracks("sub")),
                        cx,
                        |v, _| v.command(json!(["cycle", "sid"])),
                    )),
            )
            .child(div().text_color(rgb(MUTED)).child(format!(
                "{} × {} · {} · Audio output {}",
                status.prop("width"),
                status.prop("height"),
                status.prop("video-format").as_str().unwrap_or("…"),
                status.prop("current-ao").as_str().unwrap_or("unavailable")
            )));
        let mut devices = row();
        if let Some(options) = status.prop("audio-device-list").as_array() {
            for (i, d) in options.iter().enumerate() {
                if let Some(name) = d["name"].as_str() {
                    let flag = if status.prop("audio-device") == name {
                        "✓ "
                    } else {
                        ""
                    };
                    let text = format!("{flag}{}", d["description"].as_str().unwrap_or(name));
                    let name = name.to_owned();
                    devices = devices.child(button(("audio-device", i), text, cx, move |v, _| {
                        v.command(json!(["set_property", "audio-device", name]))
                    }));
                }
            }
        }
        view.child(devices)
    }

    fn network(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut view = div()
            .flex()
            .flex_col()
            .gap_2()
            .bg(rgb(PANEL))
            .rounded_lg()
            .p_4()
            .child(div().flex().h(px(34.)).child(self.address.clone()))
            .child(
                row()
                    .child(button("url", "Open video", cx, |v, cx| v.fetch(false, cx)))
                    .child(button("subs", "Add subtitles", cx, |v, cx| {
                        v.fetch(true, cx)
                    }))
                    .child(button("scan-cast", "Find Cast devices", cx, |v, cx| {
                        v.cast("scan", String::new(), cx)
                    }))
                    .child("HTTPS · video up to 512 MiB · subtitles up to 512 KiB"),
            );
        if self.pending.is_some() {
            return view.child(button("cancel-download", "Cancel request", cx, |v, _| {
                v.cancel()
            }));
        }
        for (i, (device, name)) in self.devices.iter().cloned().enumerate() {
            view = view.child(button(
                ("cast", i),
                format!("Send public MP4 URL to {name}"),
                cx,
                move |v, cx| v.cast("cast", device.clone(), cx),
            ));
        }
        if let Some((device, _)) = &self.casting {
            let mut controls = row().child("Receiver");
            for (i, action) in ["play", "pause", "forward", "status", "stop"]
                .into_iter()
                .enumerate()
            {
                let target = device.clone();
                controls = controls.child(button(("remote", i), action, cx, move |v, cx| {
                    v.cast(action, target.clone(), cx)
                }));
            }
            view = view.child(controls);
        }
        view
    }
}

impl Render for Video {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut view = div()
            .id("video")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .text_color(rgb(0xf4f7f5))
            .child(
                div()
                    .mb_3()
                    .text_color(rgb(MINT))
                    .child(self.message.clone()),
            )
            .child(self.controls(cx))
            .child(div().mt_3().child(self.network(cx)));
        let mut queue = div().flex().flex_col().gap_2().mt_4().child(
            row()
                .child(format!("Playlist · {}", self.playlist.queue.len()))
                .child(button("play-list", "Play queue", cx, |v, _| v.next())),
        );
        for (i, name) in self.playlist.queue.iter().enumerate() {
            let key = name.clone();
            queue = queue.child(
                row()
                    .child(button(("remove", i), "Remove", cx, move |v, _| {
                        v.playlist.queue.retain(|item| item != &key);
                        v.persist();
                    }))
                    .child(button(("up", i), "Move up", cx, move |v, _| {
                        if i > 0 && i < v.playlist.queue.len() {
                            v.playlist.queue.swap(i - 1, i);
                            v.persist();
                        }
                    }))
                    .child(name.clone()),
            );
        }
        let mut clips = div().flex().flex_col().gap_2().mt_4().child(
            row()
                .child(format!("Library · {} videos", self.files.len()))
                .child(button("rescan", "Refresh", cx, |v, _| {
                    if let Err(e) = v.refresh() {
                        v.message = e;
                    }
                }))
                .child(button("prev-page", "Previous", cx, |v, _| {
                    v.page = v.page.saturating_sub(1)
                }))
                .child(button("next-page", "Next", cx, |v, _| {
                    if (v.page + 1) * 30 < v.files.len() {
                        v.page += 1;
                    }
                })),
        );
        for (i, name) in self.files.iter().enumerate().skip(self.page * 30).take(30) {
            let play = name.clone();
            let add = name.clone();
            let share = name.clone();
            let pos = self
                .playlist
                .progress
                .get(name)
                .copied()
                .unwrap_or_default();
            clips = clips.child(
                row()
                    .child(button(
                        ("play", i),
                        if pos > 0.0 {
                            format!("Resume {}", clock(pos))
                        } else {
                            "Play".into()
                        },
                        cx,
                        move |v, _| {
                            if let Err(e) = v.start(&play, false) {
                                v.message = e;
                            }
                        },
                    ))
                    .child(button(("queue", i), "Queue", cx, move |v, _| {
                        if v.playlist.queue.contains(&add) {
                            v.message = "Already queued".into();
                        } else if v.playlist.queue.len() >= 100 {
                            v.message = "Playlist holds up to 100 videos".into();
                        } else {
                            v.playlist.queue.push(add.clone());
                            v.message = "Added to playlist".into();
                            v.persist();
                        }
                    }))
                    .child(button(("share", i), "Stage", cx, move |v, cx| {
                        match v.library.path(&share) {
                            Ok(path) => cx.emit(Share::File(path)),
                            Err(e) => v.message = e,
                        }
                    }))
                    .child(name.clone()),
            );
        }
        view = view.child(clips).child(queue);
        if self.current.is_some() {
            for (i, name) in self.subs.iter().cloned().enumerate().take(100) {
                view = view.child(button(
                    ("caption", i),
                    format!("Load subtitle · {name}"),
                    cx,
                    move |v, _| {
                        if let Err(e) = v.add_sub(&name) {
                            v.message = e;
                        }
                    },
                ));
            }
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::{Playlist, Stamp, STATE};
    use crate::library::Library;

    #[test]
    fn playlist_restarts_but_a_replaced_file_starts_at_zero() {
        let tmp = tempfile::tempdir().unwrap();
        let library = Library::new(tmp.path().join("state"), tmp.path().into()).unwrap();
        let path = tmp.path().join("clip.mp4");
        std::fs::write(&path, b"first").unwrap();
        let mut list = Playlist::default();
        list.queue.push("clip.mp4".into());
        list.remember("clip.mp4", Stamp::read(&path), 42.);
        library.store(STATE, &list).unwrap();
        let mut restored: Playlist = library.load(STATE).unwrap();
        assert_eq!(restored.queue, ["clip.mp4"]);
        assert_eq!(restored.resume("clip.mp4", Stamp::read(&path)), 42.);
        std::fs::write(&path, b"replacement").unwrap();
        assert_eq!(restored.resume("clip.mp4", Stamp::read(&path)), 0.);
        assert!(restored.progress.is_empty());
    }
}
