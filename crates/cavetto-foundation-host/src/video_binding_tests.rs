//! Spec: docs/specs/scene-and-host.md (CTR-HOST-CONTRACT-0.1)
//! The visible media slot belongs to one active provider and one grant.

use super::*;
use std::time::Duration;

#[test]
fn only_the_visible_video_mount_may_display_an_authorized_stream() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(
        &mut runtime,
        permissions::dashboard_sources(),
        dir.path().join("video"),
    )?;
    app.open_app(VIDEO)?;
    // A hostile copy in the Shell must not steal this trusted display id.
    for role in [VIDEO, SHELL] {
        let mounted = &app.apps[&role];
        app.core.presentation().commit(
            &mounted.subject,
            mounted.mount,
            &[
                json!(["create", 90, "element", "media_surface", ""]),
                json!(["attr", 90, "id", "video-output"]),
                json!(["attr", 90, "surfaceId", "video-output"]),
                json!(["insert", 1, 90, null]),
            ],
        )?;
    }
    let bindings = app.active_bindings();
    let compose = |app: &mut Workspace, revision| {
        app.core
            .presentation()
            .compose_active(app.apps[&SHELL].mount, &bindings, revision)
    };
    app.scene = compose(&mut app, 402)?;
    let mut state = UiHostState::default();
    state.scene = app.scene.clone();
    let stream = UiMediaStream::new();
    app.bind_video_output(&mut state, Some(&stream));
    assert!(state.media_binding().is_none(), "no authority at startup");
    app.start_video(|_| Ok(stream.clone()))?;
    app.bind_video_output(&mut state, Some(&stream));
    let initial = state
        .media_binding()
        .expect("authorized attachment")
        .clone();
    assert_eq!(initial.node(), ((VIDEO as u64) << 32) | 90);
    app.bind_video(&mut state);
    assert!(
        state.media_binding().is_none(),
        "no decoder clears the binding"
    );
    state.scene = compose(&mut app, 402)?;
    app.bind_video_output(&mut state, Some(&stream));
    assert!(
        state.media_binding().is_none(),
        "same ids and revision, wrong snapshot"
    );
    app.scene = compose(&mut app, 403)?;
    state.scene = app.scene.clone();
    app.dashboard.section = workspace::Section::Settings;
    app.bind_video_output(&mut state, Some(&stream));
    assert!(state.media_binding().is_none(), "hidden surface");
    app.dashboard.section = workspace::Section::Home;
    app.bind_video_output(&mut state, Some(&stream));
    assert!(initial.same_display(state.media_binding().unwrap()));
    let subject = app.apps[&VIDEO].subject.clone();
    let publish = || stream.publish(1, 1, vec![0, 1, 2, 255].into());
    assert!(publish());
    app.core
        .gateway(&subject)?
        .revoke(subject.generation(), "storage.app")?;
    assert!(state.media_binding().is_none(), "revoked before next poll");
    assert!(!publish(), "late frame from withdrawn session");
    app.bind_video_output(&mut state, Some(&UiMediaStream::new()));
    assert!(
        state.media_binding().is_none(),
        "a new producer cannot inherit access"
    );
    assert!(app
        .start_video(|_| panic!("opening after revocation"))
        .is_err());
    app.close(&mut runtime);
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use cavetto_scene_mutation::ui_backend::{UiMediaFrame, UiMediaSink};
    use std::{
        os::unix::fs::MetadataExt,
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        },
        time::Instant,
    };

    #[derive(Default)]
    struct Display {
        frames: AtomicUsize,
        retired: AtomicBool,
    }

    impl UiMediaSink for Display {
        fn present(&self, frame: UiMediaFrame) {
            assert!(frame.width > 0 && frame.height > 0);
            assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
            self.frames.fetch_add(1, Ordering::Release);
        }

        fn retire(&self) {
            self.retired.store(true, Ordering::Release);
        }
    }

    // As in the other Foundation permission tests, two ordinary JS buttons
    // forward the operation through the worker's event and drain boundary.
    fn video_with_display() -> Bundle {
        let source = r#"
            cavettoEmit(JSON.stringify([
                ["create", 1, "fragment", "", ""],
                ["create", 2, "element", "button", ""],
                ["attr", 2, "id", "video"], ["event", 2, "click", true],
                ["insert", 1, 2, null],
                ["create", 3, "element", "media_surface", ""],
                ["attr", 3, "id", "video-output"],
                ["attr", 3, "surfaceId", "video-output"],
                ["insert", 1, 3, null]
            ]));
            let request = null;
            globalThis.__cavettoDispatchEvent = ([event]) => { request = event.value; };
            globalThis.__cavettoReceive = message => {
                if (message.type === "state") return "null";
                if (message.type !== "drain") throw Error("bad message");
                const pending = request;
                request = null;
                return JSON.stringify(pending);
            };
        "#;
        let manifest = json!({
            "artifact_id": "video:release",
            "artifact_digest": sha256_hex(source.as_bytes()),
        });
        Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap()
    }

    fn await_playback(
        app: &mut Workspace,
        runtime: &mut Runtime,
        playing: bool,
    ) -> Result<(), String> {
        let start = Instant::now();
        loop {
            app.poll(runtime)?;
            let video = &app.media.videos;
            let state = video.payload(&app.root);
            assert!(video.has_player(), "{}", video.status);
            if state["playing"] == playing && state["opening"] == false && state["pausing"] == false
            {
                return Ok(());
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{}",
                video.status
            );
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    #[test]
    #[ignore = "requires a local 8s MP4 in CAVETTO_TEST_VIDEO"]
    fn real_video_revoke_drops_a_decoded_pause_before_the_next_poll() -> Result<(), String> {
        let fixture = std::env::var_os("CAVETTO_TEST_VIDEO").expect("provide CAVETTO_TEST_VIDEO");
        let dir = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
        let mut sources = permissions::dashboard_sources();
        sources.bundles[VIDEO] = video_with_display();
        let mut app = Workspace::start(&mut runtime, sources, dir.path().join("video"))?;
        fs::copy(fixture, app.root.join("clip.mp4")).unwrap();
        for (button, action) in [
            ("shell", json!({"action":"video"})),
            ("video", json!({"action":"video_import","path":"clip.mp4"})),
            ("video", json!({"action":"video_play"})),
        ] {
            let click = permissions::gesture(&app, button, action);
            app.dispatch(&mut runtime, &[click])?;
        }
        let mut ui = UiHostState::default();
        ui.scene = app.scene.clone();
        app.bind_video(&mut ui);
        let display = Arc::new(Display::default());
        let binding = ui
            .media_binding()
            .expect("the real output is attached")
            .clone();
        binding.subscribe(&(display.clone() as Arc<dyn UiMediaSink>));
        await_playback(&mut app, &mut runtime, true)?;
        assert!(display.frames.load(Ordering::Acquire) > 0);
        let pause = permissions::gesture(&app, "video", json!({"action":"video_pause"}));
        app.dispatch(&mut runtime, &[pause])?;
        await_playback(&mut app, &mut runtime, false)?;
        ui.scene = app.scene.clone();
        app.bind_video(&mut ui);
        assert!(binding.same_display(ui.media_binding().unwrap()));
        assert!(!display.retired.load(Ordering::Acquire));
        let subject = app.apps[&VIDEO].subject.clone();
        let checkpoint = app.core.data_dir(&subject)?.join("videos.json");
        let held = fs::File::open(&checkpoint).unwrap();
        let bytes = fs::read(&checkpoint).unwrap();
        app.core
            .gateway(&subject)?
            .revoke(subject.generation(), "storage.app")?;
        assert!(
            display.retired.load(Ordering::Acquire),
            "paused frame leaked"
        );
        assert!(ui.media_binding().is_none());
        assert!(app.poll(&mut runtime)?);
        assert!(!app.media.videos.has_player() && app.video_access.is_none());
        assert_eq!(fs::read(&checkpoint).unwrap(), bytes);
        assert_eq!(
            fs::metadata(&checkpoint).unwrap().ino(),
            held.metadata().unwrap().ino(),
            "no replacement of the revoked provider's checkpoint"
        );
        let replay = permissions::gesture(&app, "video", json!({"action":"video_play"}));
        assert!(app.dispatch(&mut runtime, &[replay]).is_err());
        assert!(!app.media.videos.has_player());
        app.close(&mut runtime);
        Ok(())
    }
}

#[test]
fn revoked_idle_video_cannot_mutate_or_disclose_a_playlist_after_reopen() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("profile");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, permissions::dashboard_sources(), root.clone())?;
    for file in ["private.mp4", "other.mp4", "private.srt"] {
        fs::write(app.root.join(file), b"local data").unwrap();
    }
    let send = |app: &mut Workspace, runtime: &mut Runtime, request| {
        let click = permissions::gesture(app, "video", request);
        app.dispatch(runtime, &[click])
    };
    let redacted = |app: &mut Workspace| {
        let payload = app.provider_payload(VIDEO).unwrap().unwrap();
        assert_eq!(payload["playlist"], json!([]));
        assert_eq!(payload["available"], json!([]));
        assert_eq!(payload["subtitle_files"], json!([]));
        assert_eq!(payload["current"], Value::Null);
        assert!(!payload.to_string().contains("private"));
    };
    let show = permissions::gesture(&app, "shell", json!({"action":"video"}));
    app.dispatch(&mut runtime, &[show])?;
    send(
        &mut app,
        &mut runtime,
        json!({"action":"video_import","path":"private.mp4"}),
    )?;
    let visible = app.provider_payload(VIDEO)?.unwrap();
    let id = visible["current"].as_str().unwrap();
    assert_eq!(visible["playlist"][0]["name"], "private.mp4");
    assert!(!app.media.videos.has_player());
    let subject = app.apps[&VIDEO].subject.clone();
    let index = app.core.data_dir(&subject)?.join("videos.json");
    let original = fs::read(&index).unwrap();
    app.core
        .gateway(&subject)?
        .revoke(subject.generation(), "storage.app")?;
    for action in [
        json!({"action":"video_import","path":"other.mp4"}),
        json!({"action":"video_seek","position":3.5}),
        json!({"action":"video_subtitle","text":"00:00:00,000 --> 00:00:02,000\nPrivate"}),
        json!({"action":"video_remove","id":id}),
    ] {
        assert!(send(&mut app, &mut runtime, action).is_err());
        assert_eq!(fs::read(&index).unwrap(), original);
        redacted(&mut app);
    }
    app.close(&mut runtime);
    let mut reopened = Workspace::start(&mut runtime, permissions::dashboard_sources(), root)?;
    redacted(&mut reopened);
    let show = permissions::gesture(&reopened, "shell", json!({"action":"video"}));
    reopened.dispatch(&mut runtime, &[show])?;
    assert!(send(
        &mut reopened,
        &mut runtime,
        json!({"action":"video_remove","id":id})
    )
    .is_err());
    assert_eq!(fs::read(&index).unwrap(), original);
    reopened.close(&mut runtime);
    Ok(())
}

#[test]
fn video_regrant_reloads_changed_playlist_and_rejects_old_selection() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("profile");
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, permissions::dashboard_sources(), root.clone())?;
    // Playlist-reference fixtures only: no decoder is opened and no playback is claimed.
    for name in ["old.mp4", "new.mp4"] {
        fs::write(app.root.join(name), b"playlist reference only").unwrap();
    }
    let send = |app: &mut Workspace, runtime: &mut Runtime, request| {
        let click = permissions::gesture(app, "video", request);
        app.dispatch(runtime, &[click])
    };
    let show = permissions::gesture(&app, "shell", json!({"action":"video"}));
    app.dispatch(&mut runtime, &[show])?;
    send(&mut app, &mut runtime, json!({"action":"video_import","path":"old.mp4"}))?;
    let old = app.provider_payload(VIDEO)?.unwrap()["current"].as_str().unwrap().to_owned();
    let owner = app.apps[&VIDEO].subject.clone();
    let business = app.core.data_dir(&owner)?;
    let index = business.join("videos.json");
    app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
    assert!(app.poll(&mut runtime)?);
    let hidden = app.provider_payload(VIDEO)?.unwrap();
    assert_eq!(hidden["playlist"], json!([]));
    assert_eq!(hidden["current"], Value::Null);
    assert!(!app.media.videos.has_player());

    // A separate writer changes only this test's effective index while access is denied.
    let mut replacement = VideosState::default();
    replacement.import(&business, &root, "new.mp4")?;
    let effective = fs::read(&index).unwrap();
    let expected = replacement.payload(&root);
    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    assert!(app.poll(&mut runtime)?);
    let actual = app.provider_payload(VIDEO)?.unwrap();
    assert_eq!(actual["current"], expected["current"], "regrant must load the effective Video index");
    assert_eq!(actual["playlist"], expected["playlist"]);
    assert!(!app.media.videos.has_player());
    for action in [
        json!({"action":"video_select","id":old}),
        json!({"action":"video_remove","id":old}),
    ] {
        assert!(send(&mut app, &mut runtime, action).is_err());
        assert_eq!(fs::read(&index).unwrap(), effective);
    }
    let unchanged = app.provider_payload(VIDEO)?.unwrap();
    assert_eq!(unchanged["current"], expected["current"]);
    assert_eq!(unchanged["playlist"], expected["playlist"]);
    assert!(root.join("old.mp4").is_file() && root.join("new.mp4").is_file());
    app.close(&mut runtime);
    Ok(())
}

// Reference-only fixtures exercise index authority, never decoder output.
fn reference_video_app() -> Result<(tempfile::TempDir, Runtime, Workspace), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut app = Workspace::start(&mut runtime, permissions::dashboard_sources(), dir.path().join("profile"))?;
    for name in ["old.mp4", "new.mp4"] {
        fs::write(app.root.join(name), b"playlist reference only").unwrap();
    }
    let show = permissions::gesture(&app, "shell", json!({"action":"video"}));
    app.dispatch(&mut runtime, &[show])?;
    app.apply(&mut runtime, VIDEO, Action::VideoImport { path: "old.mp4".into() })?;
    Ok((dir, runtime, app))
}

#[test]
fn video_invalid_regrant_and_denied_actions_preserve_index_bytes() -> Result<(), String> {
    let (_dir, mut runtime, mut app) = reference_video_app()?;
    let owner = app.apps[&VIDEO].subject.clone();
    let index = app.core.data_dir(&owner)?.join("videos.json");
    let old = app.provider_payload(VIDEO)?.unwrap()["current"].as_str().unwrap().to_owned();
    let original = fs::read(&index).unwrap();
    app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
    assert!(app.apply(&mut runtime, VIDEO, Action::VideoImport { path:"new.mp4".into() }).is_err());
    assert_eq!(fs::read(&index).unwrap(), original);
    let bad = b"{invalid video index";
    fs::write(&index, bad).unwrap();
    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    assert_eq!(app.provider_payload(VIDEO)?.unwrap()["playlist"], json!([]));
    for action in [Action::VideoImport {path:"new.mp4".into()},
        Action::VideoSelect {id:old.clone()}, Action::VideoRemove {id:old}]
    {
        assert!(app.apply(&mut runtime, VIDEO, action).is_err());
        assert_eq!(fs::read(&index).unwrap(), bad);
    }
    fs::write(&index, &original).unwrap();
    assert_eq!(app.provider_payload(VIDEO)?.unwrap()["playlist"].as_array().unwrap().len(), 1);
    assert!(!app.media.videos.has_player());
    app.close(&mut runtime);
    Ok(())
}

#[test]
fn video_direct_regrant_action_reloads_before_mutating() -> Result<(), String> {
    let (_dir, mut runtime, mut app) = reference_video_app()?;
    let owner = app.apps[&VIDEO].subject.clone();
    let business = app.core.data_dir(&owner)?;
    let index = business.join("videos.json");
    let old = app.provider_payload(VIDEO)?.unwrap()["current"].as_str().unwrap().to_owned();
    app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
    let mut replacement = VideosState::default();
    replacement.import(&business, &app.root, "new.mp4")?;
    let bytes = fs::read(&index).unwrap();
    app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
        serde_json::from_value(json!({"kind":"session"})).unwrap())?;
    // No poll or denied projection may hide a stale action admission path.
    assert!(app.apply(&mut runtime, VIDEO, Action::VideoRemove {id:old}).is_err());
    assert_eq!(fs::read(&index).unwrap(), bytes);
    assert_eq!(app.provider_payload(VIDEO)?.unwrap()["current"], replacement.payload(&app.root)["current"]);
    assert!(!app.media.videos.has_player());
    app.close(&mut runtime);
    Ok(())
}
