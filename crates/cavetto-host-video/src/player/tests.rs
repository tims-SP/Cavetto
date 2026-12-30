//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
use super::*;
use std::thread;

#[test]
fn late_audio_only_skips_complete_stereo_frames_within_the_current_packet() {
    assert_eq!(late_samples(i64::MIN, i64::MAX, 4000), 0);
    assert_eq!(late_samples(i64::MAX, i64::MIN, 4001), 4000);
    assert_eq!(late_samples(100_000, 0, 24_000), 0);
    assert_eq!(late_samples(100_001, 0, 24_000), 9600);
    assert_eq!(late_samples(100_021, 0, 24_000), 9602);
    assert_eq!(late_samples(86_400_000_000, 0, 4096), 4096);
    for us in (0..1_000_000).step_by(37) {
        let frames = if us <= 100_000 { 0 } else { us * 6 / 125 };
        assert_eq!(late_samples(us, 0, 50001), frames.min(25000) as usize * 2);
    }
}

#[test]
fn loading_cannot_replace_a_checkpoint_but_seeking_to_zero_can() {
    let (send, rx) = mpsc::sync_channel(1);
    let mut player = Player {
        send: Arc::new(send),
        revision: 0,
        status: Arc::new(Mutex::new(Status::default())),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    assert_eq!(player.status().checkpoint_position(), None);
    player.status.lock().unwrap().position = Some(4_000_000);
    for invalid in [-1., f64::NAN, f64::INFINITY, 86401.] {
        assert!(player.seek(invalid).is_err());
        assert_eq!(player.status().checkpoint_position(), Some(4.));
    }
    player.seek(0.).unwrap();
    assert!(player.seek(1.).is_err()); // Busy, must not lose the accepted revision.
    assert_eq!(player.status().checkpoint_position(), None);
    let (revision, Action::Seek(0)) = rx.recv().unwrap() else {
        panic!()
    };
    *player.status.lock().unwrap() = Status {
        revision,
        position: Some(0),
        ..Status::default()
    };
    assert_eq!(player.status().checkpoint_position(), Some(0.));
}

pub(super) fn wait(player: &Player, predicate: impl Fn(&Status) -> bool) -> Status {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let state = player.status();
        assert!(
            state.error.is_none() && Instant::now() < deadline,
            "{state:?}"
        );
        if predicate(&state) {
            return state;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn malformed_file_never_opens_a_surface_or_establishes_a_checkpoint() {
    use std::io::{Seek, Write};
    let mut bad = tempfile::tempfile().unwrap();
    bad.write_all(b"\x00\x00\x00\x08ftyptruncated").unwrap();
    bad.rewind().unwrap();
    let player = Player::launch_file(bad, 0., |_, _, _| panic!("unexpected frame")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let state = player.status();
        assert_eq!(state.checkpoint_position(), None);
        if let Some(error) = state.error {
            assert!(!error.contains("unexpectedly"));
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "requires ffmpeg to create an MPEG-4 + AAC fixture"]
fn real_av_seek_captions_speed_and_completion() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test video.mp4");
    assert!(crate::child_command("ffmpeg")
        .args([
            "-nostdin",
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
            "-threads",
            "1",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac"
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    let decoder =
        Decoder::open(File::open(&file).unwrap(), Arc::new(AtomicBool::new(false))).unwrap();
    assert!(decoder.has_audio());
    assert_eq!(decoder.duration(), Some(6_000_000));
    drop(decoder);

    let blocked = Arc::new(AtomicBool::new(false));
    let barrier = blocked.clone();
    let (arrive, pending) = mpsc::sync_channel(1);
    let (resume, confirm) = mpsc::sync_channel(1);
    let mut player = Player::launch_file(File::open(&file).unwrap(), 1., move |w, h, pixels| {
        assert_eq!((w, h, pixels.len()), (160, 90, 160 * 90 * 4));
        if barrier.swap(false, Ordering::AcqRel) {
            arrive.send(()).unwrap();
            confirm.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        true
    })
    .unwrap();
    player.set_paused(true).unwrap();
    wait(&player, |s| {
        s.paused && s.checkpoint_position().is_some_and(|p| p >= 1.)
    });
    player
        .set_captions(Some("1\n00:00:02,000 --> 00:00:05,900\nText\n"))
        .unwrap();
    player.seek(3.).unwrap();
    wait(&player, |s| {
        s.paused && s.checkpoint_position() == Some(3.) && s.caption.as_deref() == Some("Text")
    });
    player
        .set_captions(Some("1\n00:00:02,000 --> 00:00:05,900\n替换\n"))
        .unwrap();
    wait(&player, |s| s.caption.as_deref() == Some("替换"));
    assert!(player.set_captions(Some("broken")).is_err());
    assert_eq!(player.status().caption.as_deref(), Some("替换"));
    blocked.store(true, Ordering::Release);
    player.seek(0.).unwrap();
    pending.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(player.status().checkpoint_position(), None);
    assert!(player.status().caption.is_none());
    resume.send(()).unwrap();
    wait(&player, |s| s.paused && s.checkpoint_position() == Some(0.));
    player.seek(5.999999).unwrap();
    wait(&player, |s| {
        s.paused && s.checkpoint_position() == Some(5.999999)
    });
    player.seek(3.).unwrap();
    wait(&player, |s| s.checkpoint_position() == Some(3.));
    player.set_double_speed(true).unwrap();
    wait(&player, |s| {
        s.paused && s.double_speed && s.checkpoint_position() == Some(3.)
    });
    let timer = Instant::now();
    player.set_paused(false).unwrap();
    wait(&player, |s| {
        s.checkpoint_position().is_some_and(|p| p > 3.1) && s.caption.as_deref() == Some("替换")
    });
    player.set_paused(true).unwrap();
    wait(&player, |s| s.paused);
    player.set_paused(false).unwrap();
    let end = wait(&player, |s| s.finished);
    assert!((1.3..2.8).contains(&timer.elapsed().as_secs_f64()));
    if std::env::var_os("CAVETTO_REQUIRE_AUDIO").is_some() {
        assert!(!end.audio_missing);
    }

    // A live Player held by a host must not pin a paused decoder after revoke.
    let stopped = Player::launch_file(File::open(file).unwrap(), 0., |_, _, _| true).unwrap();
    stopped.set_paused(true).unwrap();
    wait(&stopped, |s| s.paused && s.checkpoint_position().is_some());
    drop(stopped.cancel_on_drop());
    wait(&stopped, |s| s.finished);
}

#[test]
#[ignore = "requires ffmpeg for a video with a declared track duration"]
fn lagging_picture_uses_its_confirmed_caption_before_the_last_frame() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("known.mp4");
    assert!(crate::child_command("ffmpeg")
        .args([
            "-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=red:s=96x64:r=10:d=10",
            "-threads", "1", "-c:v", "mpeg4",
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    let decoder =
        Decoder::open(File::open(file).unwrap(), Arc::new(AtomicBool::new(false))).unwrap();
    assert_eq!(decoder.video_track_end(), Some(10_000_000));
    let mut s = Session::new(decoder, Box::new(|_, _, _| true), 0).unwrap();
    s.captions = Some(TimedCaptions::parse(concat!(
        "1\n00:00:00,000 --> 00:00:01,500\nShort\n\n",
        "2\n00:00:01,500 --> 00:00:03,500\nLine 1\nLine 2\n\n",
        "3\n00:00:05,000 --> 00:00:06,500\nNext\n",
    )).unwrap());
    // Freeze the worker clock at the acknowledgement, independently of the last picture.
    s.state.paused = true;
    for (pos, now, expected) in [
        (1_233_333, 1_525_761, Some("Short")),
        (1_500_000, 3_700_000, Some("Line 1\nLine 2")),
        (2_100_000, 3_700_000, Some("Line 1\nLine 2")),
        (3_500_000, 5_100_000, None),
        (6_000_000, 8_700_000, Some("Next")),
        (6_500_000, 8_700_000, None),
    ] {
        s.state.position = Some(pos - 1);
        s.displayed_end = pos + 1;
        s.anchor = now;
        s.display_due().unwrap();
        assert_eq!(s.state.position, Some(pos));
        assert_eq!(s.state.caption.as_deref(), expected);
    }
}

#[test]
#[ignore = "requires ffmpeg and an audio device (e.g. private ALSA null)"]
fn declared_mp4_and_unknown_mkv_keep_early_audio_tail_captions() {
    let dir = tempfile::tempdir().unwrap();
    for (ext, video, end, start, saved) in [
        ("mp4", "testsrc2=s=96x64:r=10:d=1", Some(1_000_000), 0.8, 1.0),
        ("mkv", "testsrc2=s=96x64:r=10:d=1", None, 0.8, 1.0),
        ("mp4", "testsrc2=s=96x64:r=30:d=0.066", Some(66_667), 0., 0.066667),
    ] {
        let file = dir.path().join(format!("tail-{saved}.{ext}"));
        assert!(crate::child_command("ffmpeg")
            .args([
                "-nostdin", "-v", "error", "-f", "lavfi", "-i", video,
                "-f", "lavfi", "-i", "sine=frequency=440:duration=12",
                "-threads", "1", "-c:v", "mpeg4", "-c:a", "aac",
            ])
            .arg(&file)
            .status()
            .unwrap()
            .success());
        let decoder =
            Decoder::open(File::open(&file).unwrap(), Arc::new(AtomicBool::new(false))).unwrap();
        assert_eq!(decoder.video_track_end(), end);
        assert!(decoder.has_audio());
        drop(decoder);
        let mut p = Player::launch_file(File::open(file).unwrap(), start, |_, _, _| true).unwrap();
        p.set_captions(Some("1\n00:00:01,500 --> 00:00:03,900\nAudio tail\n")).unwrap();
        wait(&p, |s| s.caption.as_deref() == Some("Audio tail"));
        p.set_paused(true).unwrap();
        let paused = wait(&p, |s| s.paused);
        assert!(!paused.audio_missing);
        assert_eq!(paused.caption.as_deref(), Some("Audio tail"));
        let checkpoint = paused.checkpoint_position().unwrap();
        if end == Some(66_667) {
            assert!((0.066664..=0.066667).contains(&checkpoint));
        } else {
            assert!((checkpoint - saved).abs() < 0.1);
        }
        p.seek(0.).unwrap();
        let first = wait(&p, |s| s.paused && s.checkpoint_position().is_some_and(|p| p < 0.3));
        assert_eq!(first.caption, None);
    }
}

#[test]
#[ignore = "requires ffmpeg for a slideshow with ten seconds per frame"]
fn real_pause_and_reopen_inside_a_single_frame() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("slides.mp4");
    assert!(crate::child_command("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=160x90:r=1/10",
            "-frames:v",
            "3",
            "-threads",
            "1",
            "-g",
            "1",
            "-c:v",
            "mpeg4",
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    let open =
        |start| Player::launch_file(File::open(&file).unwrap(), start, |_, _, _| true).unwrap();
    let track = "1\n00:00:10,300 --> 00:00:19,900\nSecond cue\n";
    let player = open(10.);
    player.set_captions(Some(track)).unwrap();
    wait(&player, |s| s.caption.as_deref() == Some("Second cue"));
    player.set_paused(true).unwrap();
    let paused = wait(&player, |s| s.paused);
    let saved = paused.checkpoint_position().unwrap();
    assert!((10.3..19.9).contains(&saved), "{paused:?}");
    drop(player);

    let mut reopened = open(saved);
    reopened.set_paused(true).unwrap();
    reopened.set_captions(Some(track)).unwrap();
    let restored = wait(&reopened, |s| s.paused && s.caption.is_some());
    assert_eq!(restored.caption, paused.caption);
    assert!((restored.checkpoint_position().unwrap() - saved).abs() < 0.1);
    reopened.seek(saved).unwrap();
    wait(&reopened, |s| s.checkpoint_position() == Some(saved));
}

#[test]
#[ignore = "requires FFmpeg for a synthetic MKV unless a matching fixture is supplied"]
fn pending_mkv_uses_cue_two_when_the_sixteenth_picture_arrives_late() {
    use std::sync::atomic::AtomicUsize;

    let directory = tempfile::tempdir().unwrap();
    let path = if let Some(path) = std::env::var_os("CAVETTO_PENDING_MKV_FIXTURE") {
        std::path::PathBuf::from(path)
    } else {
        let path = directory.path().join("pending.mkv");
        assert!(crate::child_command("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=96x64:r=10:d=6",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=6",
                "-threads",
                "1",
                "-c:v",
                "mpeg4",
                "-c:a",
                "aac",
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        path
    };
    let decoder =
        Decoder::open(File::open(path).unwrap(), Arc::new(AtomicBool::new(false))).unwrap();
    assert_eq!(decoder.video_track_end(), None);
    assert_eq!(decoder.duration(), Some(6_023_000));
    assert!(decoder.has_audio());

    let draws = Arc::new(AtomicUsize::new(0));
    let counted = draws.clone();
    let display = Box::new(move |_, _, _| {
        if counted.fetch_add(1, Ordering::Relaxed) == 15 {
            std::thread::sleep(Duration::from_millis(2_200));
        }
        true
    });
    let mut session = Session::new(decoder, display, 0).unwrap();
    session.captions = Some(
        TimedCaptions::parse(concat!(
            "1
00:00:00,000 --> 00:00:01,500
Picture

",
            "2
00:00:01,500 --> 00:00:03,500
Cue2

",
            "3
00:00:05,000 --> 00:00:08,500
Cue3

",
            "4
00:00:08,500 --> 00:00:11,900
Cue4
",
        ))
        .unwrap(),
    );

    for picture in 1..=16 {
        let frame = (0..512)
            .find_map(|_| match session.decoder.next().unwrap() {
                Packet::Video {
                    pts,
                    end,
                    width,
                    height,
                    rgba,
                } => Some(Frame {
                    pts,
                    end,
                    w: width,
                    h: height,
                    pixels: rgba,
                }),
                Packet::End => panic!("fixture ended before picture {picture}"),
                _ => None,
            })
            .expect("fixture must provide the next picture");
        if picture == 16 {
            assert_eq!((frame.pts, frame.end), (1_500_000, 1_600_000));
        }
        // Start each display at its actual decoded PTS. The sixteenth call
        // alone blocks the playing clock. No seek or pause hides the result.
        session.anchor = frame.pts;
        session.started = Instant::now();
        session.frames.push_back(frame);
        session.display_due().unwrap();
    }

    assert_eq!(draws.load(Ordering::Relaxed), 16);
    assert_eq!(session.state.position, Some(1_599_999));
    assert!(!session.state.paused);
    println!(
        "Picture 16 [1.5,1.6), state 1.599999s/Playing, caption: {:?}",
        session.state.caption
    );
    assert_eq!(session.state.caption.as_deref(), Some("Cue2"));
    session.display_due().unwrap();
    assert_eq!(session.state.position, Some(1_599_999));
    assert_eq!(session.state.caption.as_deref(), Some("Cue2"));
}
