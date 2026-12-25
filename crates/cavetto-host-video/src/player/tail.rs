//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! A valid stream may have more audio than video, including after a seek.

use super::*;

#[test]
#[ignore = "requires ffmpeg and an audio device (e.g. private ALSA null)"]
fn real_video_audio_tail_without_a_picture_terminates_with_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("longer audio.mkv");
    assert!(crate::child_command("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=96x64:r=10:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=4",
            "-threads",
            "1",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    let decoder =
        Decoder::open(File::open(&file).unwrap(), Arc::new(AtomicBool::new(false))).unwrap();
    assert!(decoder.has_audio());
    assert!(decoder.duration().is_some_and(|us| us > 2_000_000));
    drop(decoder);

    // Playback can reach the audio tail, but reopening there would have
    // no picture. Its checkpoint must still land inside the final frame.
    let open =
        |start| Player::launch_file(File::open(&file).unwrap(), start, |_, _, _| true).unwrap();
    let playing = open(0.8);
    playing
        .set_captions(Some("1\n00:00:01,500 --> 00:00:03,900\nAudio tail\n"))
        .unwrap();
    let tail = tests::wait(&playing, |s| s.caption.as_deref() == Some("Audio tail"));
    let saved = tail.checkpoint_position().unwrap();
    assert!((0.9..1.1).contains(&saved), "{tail:?}");
    drop(playing);
    let restored = open(saved);
    restored.set_paused(true).unwrap();
    tests::wait(&restored, |s| s.paused && s.checkpoint_position().is_some());
    drop(restored);

    let player = Player::launch_file(File::open(file).unwrap(), 2., |_, _, _| {
        panic!("a seek into the audio tail cannot restart at the first picture")
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let state = player.status();
        assert_eq!(state.checkpoint_position(), None);
        assert!(
            !state.finished,
            "a missing picture is not a normal completion"
        );
        if let Some(error) = state.error {
            assert!(!state.audio_missing, "test needs a working audio output");
            assert_eq!(error, "No playable video frame at this position");
            return;
        }
        assert!(Instant::now() < deadline, "stalled on pre-roll: {state:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
