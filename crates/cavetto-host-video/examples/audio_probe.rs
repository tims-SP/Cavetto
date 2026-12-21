//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! Bounded offscreen Player exercise for tools/e2e/run-linux-audio.py --player.
//! The controller owns a private Linux ALSA configuration and generated media.

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("This output probe requires private Linux ALSA devices.");
    std::process::ExitCode::from(77)
}

#[cfg(target_os = "linux")]
fn main() {
    probe::run();
}

#[cfg(target_os = "linux")]
mod probe {
    use cavetto_host_video::{Player, Status};
    use std::{
        env,
        fs::File,
        io::{self, Read, Write},
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    };

    #[derive(Default)]
    struct Seen {
        received: usize,
        changed: usize,
        last: Option<Arc<[u8]>>,
    }

    fn wait(player: &Player, ready: impl Fn(&Status) -> bool) -> Status {
        let start = Instant::now();
        loop {
            let state = player.status();
            assert!(
                state.error.is_none()
                    && !state.finished
                    && start.elapsed() < Duration::from_secs(12),
                "{state:?}"
            );
            if ready(&state) {
                return state;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn barrier(command: u8) {
        io::stdout().flush().unwrap();
        let mut bytes = [0];
        io::stdin().read_exact(&mut bytes).unwrap();
        assert_eq!(bytes[0], command);
    }

    fn observe(tag: &str, player: &Player, seen: &Mutex<Seen>, double: bool, lost: bool) {
        let active = |s: &Status| !s.paused && s.double_speed == double && s.audio_missing == lost;
        let start = wait(player, |s| active(s) && s.checkpoint_position().is_some())
            .checkpoint_position()
            .unwrap();
        // Allow the old device to close and its last samples to drain before
        // the independent monitors take their baseline for the new rate.
        wait(player, |s| {
            active(s) && s.checkpoint_position().is_some_and(|t| t >= start + 0.5)
        });
        println!("ready {tag}");
        barrier(b'M');
        let start = player.status().checkpoint_position().unwrap();
        let start_wall = Instant::now();
        let before = seen.lock().unwrap().changed;
        let end = wait(player, |s| {
            active(s) && s.checkpoint_position().is_some_and(|t| t >= start + 1.6)
        });
        let elapsed = start_wall.elapsed().as_secs_f64();
        let observed = seen.lock().unwrap();
        let changes = observed.changed - before;
        assert!(changes >= 3, "No sustained picture changes at {tag}");
        println!(
            "{tag} {start:.6} {:.6} {} {changes} {double} {lost} {elapsed:.6}",
            end.checkpoint_position().unwrap(),
            observed.received
        );
    }

    pub fn run() {
        let config = env::current_dir().unwrap().join("private.conf");
        assert!(
            config.is_file()
                && env::var_os("ALSA_CONFIG_PATH").as_deref() == Some(config.as_os_str())
        );
        assert_eq!(env::var("CAVETTO_PRIVATE_ALSA_PROBE").unwrap(), "1");
        let seen = Arc::new(Mutex::new(Seen::default()));
        let output = seen.clone();
        let mut player = Player::launch_file(
            File::open("sequence.mp4").unwrap(),
            0.,
            move |w, h, rgba| {
                assert_eq!((w, h, rgba.len()), (96, 54, 96 * 54 * 4));
                let mut frames = output.lock().unwrap();
                frames.received += 1;
                if frames.last.as_deref() != Some(rgba.as_ref()) {
                    frames.changed += 1;
                }
                frames.last = Some(rgba);
                true
            },
        )
        .unwrap();

        observe("normal", &player, &seen, false, false);
        barrier(b'D');
        player.set_double_speed(true).unwrap();
        observe("double", &player, &seen, true, false);
        barrier(b'N');
        player.set_double_speed(false).unwrap();
        observe("restored", &player, &seen, false, false);
        barrier(b'P');
        player.set_paused(true).unwrap();
        let paused = wait(&player, |s| s.paused);
        assert!(!paused.audio_missing);
        let frozen = paused.checkpoint_position().unwrap();
        let count = seen.lock().unwrap().received;
        println!("paused {frozen:.6} {count}");
        barrier(b'R');
        assert_eq!(seen.lock().unwrap().received, count);
        assert_eq!(player.status().checkpoint_position(), Some(frozen));
        player.set_paused(false).unwrap();
        observe("lost", &player, &seen, false, true);
        player.set_paused(true).unwrap();
        let after = wait(&player, |s| s.paused);
        assert!(after.audio_missing && after.checkpoint_position().unwrap() > frozen);
        drop(player);
        let start = Instant::now();
        while Arc::strong_count(&seen) > 1 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "Player retained the video surface"
            );
            thread::sleep(Duration::from_millis(10));
        }
        println!(
            "complete {:.6} {}",
            after.checkpoint_position().unwrap(),
            seen.lock().unwrap().received
        );
    }
}
