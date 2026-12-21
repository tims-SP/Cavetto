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
