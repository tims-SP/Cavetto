//! Spec: docs/specs/runtime-and-core.md, docs/specs/scene-and-host.md.
//! Packaged desktop entry point. It never attaches a control transport.

#[path = "cavetto/manager/mod.rs"]
mod manager;
#[path = "cavetto/trial.rs"]
mod trial;

use anyhow::{bail, Context, Result};
use cavetto_core::{
    app::{default_data_dir, InstalledApp},
    Core,
};
use cavetto_dev_host::{
    desktop::save_mounts::DesktopSaveMounts, start_host, start_mounted_host, start_signed_host,
    BundleSource, HostRuntimeInit, LaunchLimits,
};
use cavetto_install::Lease;
use cavetto_rune_host_renderer::RuneUiBackend;
use cavetto_scene_mutation::ui_backend::UiWindowSpec;
use clap::Parser;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

const DESKTOP_ID: &str = "io.github.tims_sp.Cavetto";

#[derive(Parser)]
#[command(name = "cavetto", version, about = "Cavetto desktop")]
struct Args {
    /// Read a local RSS or Atom file in Reader instead of the included welcome feed.
    #[arg(long, value_name = "XML")]
    feed: Option<PathBuf>,

    /// Use a trusted operator policy for installed, signed Board and Save roles.
    /// With --check, verify only the supplied releases and bundled resources.
    #[arg(long, value_name = "POLICY", conflicts_with_all = ["app", "apps", "install"])]
    trusted_save_mounts: Option<PathBuf>,

    /// Reopen once to check a registered save if the signed workspace crashes.
    #[cfg(unix)]
    #[arg(long, requires = "trusted_save_mounts", conflicts_with_all = ["check", "expect_save_digest"])]
    recover_after_crash: bool,

    #[cfg(unix)]
    #[arg(long, requires = "trusted_save_mounts", conflicts_with = "check", hide = true)]
    expect_save_digest: Option<String>,

    /// Open a signed app already installed for this user.
    #[arg(long, value_name = "ID", conflicts_with = "feed")]
    app: Option<String>,

    /// Inline JSON with turn_ms, gc_heap_bytes, total_workers and group_workers.
    /// Optional unfocused_turn_ms (1..=turn_ms) applies only while the window lacks focus.
    /// Only this Runtime counts main workers. The selected app forms its own group.
    #[arg(long, value_name = "JSON", requires = "app", conflicts_with = "check")]
    runtime_policy: Option<LaunchLimits>,

    /// Open the trusted application manager for this profile.
    #[arg(long, conflicts_with_all = ["app", "feed", "check", "install"])]
    apps: bool,

    /// Review a local signed app package. Installation requires a window confirmation.
    #[arg(long, value_name = "PACKAGE", conflicts_with_all = ["app", "feed", "check"])]
    install: Option<PathBuf>,

    /// Preselect an independently obtained public key for review.
    #[arg(long, value_name = "PUBLIC_KEY", requires = "install")]
    publisher_key: Option<PathBuf>,

    /// Pin the archive that was displayed when opening the app from a host window.
    #[arg(long, requires = "app", hide = true)]
    expect_digest: Option<String>,

    /// Keep this profile separate from the default Cavetto user data.
    #[arg(long, value_name = "DIRECTORY")]
    data_dir: Option<PathBuf>,

    /// Verify all bundled applications and the selected feed without opening a window.
    #[arg(long)]
    check: bool,
}

fn ensure_profile(root: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(root)
        .with_context(|| format!("Cannot create {}", root.display()))?;
    if !root.symlink_metadata()?.is_dir() {
        bail!("Cavetto requires a profile directory, not a symbolic link");
    }
    Ok(())
}

fn open_profile(root: &Path) -> Result<Lease> {
    ensure_profile(root)?;
    Lease::acquire(&root.join("desktop.lock")).context(
        "Cannot open this profile. Close other Cavetto windows using it and check write access",
    )
}

fn profile_dir(choice: Option<PathBuf>) -> Result<PathBuf> {
    Ok(match choice {
        Some(dir) => dir,
        None => default_data_dir()?,
    })
}

#[cfg(target_os = "linux")]
fn configured(name: &str) -> bool {
    env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn run(args: Args) -> Result<()> {
    #[cfg(target_os = "linux")]
    // A compositor may have connected the client already. In that case
    // libwayland consumes WAYLAND_SOCKET and neither display name is needed.
    if !args.check
        && !["WAYLAND_SOCKET", "WAYLAND_DISPLAY", "DISPLAY"]
            .into_iter()
            .any(configured)
    {
        bail!("A running Wayland or X11 session is required");
    }
    if args.apps || args.install.is_some() {
        return manager::show(
            profile_dir(args.data_dir)?,
            args.install.as_deref(),
            args.publisher_key.as_deref(),
        );
    }
    if let Some(id) = args.app {
        let root = profile_dir(args.data_dir)?;
        let mut core = Core::open_apps(&root)?;
        if let Some(digest) = args.expect_digest.as_deref() {
            // Check before marking a launch trial under this same lease.
            if core.trusted_app_info(&id)?.digest != digest {
                bail!("The installed app changed. Refresh the app list before opening it.");
            }
        }
        if args.check {
            let info = core.trusted_app_info(&id)?;
            println!("{} version {} verified", info.id, info.version);
            return Ok(());
        }
        let cache = core
            .app_cache_dir(&id)
            .map_err(anyhow::Error::msg)?
            .join("host");
        let app = Arc::new(core.begin_trusted_app(&id)?);
        let candidate = app.needs_confirmation.then_some(app.info.version);
        let result = open_installed(
            core,
            app,
            &cache,
            args.runtime_policy,
            args.expect_digest.is_some(),
        );
        return match candidate {
            Some(version) => result.with_context(|| trial::failure(&root, &id, version)),
            None => result,
        };
    }

    let mounts = args
        .trusted_save_mounts
        .as_deref()
        .map(DesktopSaveMounts::read)
        .transpose()
        .context("Invalid trusted Save policy")?;
    if args.check {
        BundleSource::Bundled { feed: args.feed }
            .load_bundle()
            .map_err(anyhow::Error::msg)
            .context("Invalid desktop resources")?;
        if mounts.is_some() {
            println!("Signed Save inputs verified. Installation and access have not been checked.");
        }
        println!(
            "Cavetto {} desktop resources verified",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let root = profile_dir(args.data_dir)?;
    #[cfg(unix)]
    let mounts = match (mounts, args.trusted_save_mounts.as_deref()) {
        (Some(policy), Some(path)) if args.recover_after_crash => {
            // The child owns the profile lease until the OS confirms its exit.
            let exit = policy.supervise(&root, path, args.feed.as_deref())?;
            if exit.status.success() {
                return Ok(());
            }
            let proof = exit.retired.context(
                "The signed workspace closed without a verified save registration. Reopen it to check Files.",
            )?;
            Some(policy.after_exit(path, proof)?)
        }
        (Some(policy), _) => Some(match args.expect_save_digest {
            Some(pin) => policy.managed(&pin).map_err(anyhow::Error::msg)?,
            None => policy,
        }),
        _ => None,
    };
    let _profile = open_profile(&root)?;
    let backend = Arc::new(RuneUiBackend::for_application(DESKTOP_ID));
    let init = match mounts {
        Some(mounts) => start_mounted_host(args.feed, mounts, &root, backend),
        None => start_host(
            BundleSource::Bundled { feed: args.feed },
            "foundation".into(),
            "release".into(),
            &root,
            backend,
        ),
    }
    .map_err(anyhow::Error::msg)
    .context("Could not open your Cavetto workspace")?;
    show(init, "Cavetto".into())
}

fn open_installed(
    core: Core,
    app: Arc<InstalledApp>,
    cache: &Path,
    limits: Option<LaunchLimits>,
    checked_archive_pin: bool,
) -> Result<()> {
    // A confirmed application now owns its own VM lease. Release the
    // profile transaction before starting any publisher-supplied code.
    let trial = app.needs_confirmation.then_some(core);
    let init = start_signed_host(
        app.clone(),
        limits,
        cache,
        Arc::new(RuneUiBackend::for_application(DESKTOP_ID)),
    )
    .map_err(anyhow::Error::msg)
    .context("Could not open the installed application")?;
    if checked_archive_pin {
        if let Some(launch) = init.lifetime.signed_launch() {
            cavetto_dev_host::desktop::managed::serve_signed_launch(launch, &app);
        }
    }
    let title = format!("{} — Cavetto", app.info.name);
    if let Some(core) = trial {
        return trial::launch(init, title, core, app);
    }
    let result = show(init, title);
    drop(app);
    result
}

fn show(init: HostRuntimeInit, title: String) -> Result<()> {
    // Xlib calls exit(1) on a broken connection, bypassing stack destructors.
    // On glibc the main thread's TLS destructors run before atexit shuts down
    // SpiderMonkey. Let the existing lifetime close the queue and join the VM.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    thread_local! {
        static WINDOW_LIFETIME: std::cell::Cell<Option<cavetto_dev_host::HostLifetime>> =
            const { std::cell::Cell::new(None) };
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    WINDOW_LIFETIME.set(Some(init.lifetime));
    let result = init
        .ui_backend
        .run_window(
            UiWindowSpec {
                title,
                width_px: 960.0,
                height_px: 680.0,
                status_bar_dark: true,
            },
            init.shared.clone(),
            Arc::new(init.js_tx),
            init.wake_rx,
        )
        .map_err(|error| window_error(error, init.shared.0.lock().frame_seq));
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    drop(WINDOW_LIFETIME.take());
    result
}

// A compositor may disconnect long after a successful launch. Only the
// renderer advances frame_seq, so opening a VM or publishing an unpainted
// scene alone never changes a startup error into a session interruption.
fn window_error(reason: String, drawn_frames: u64) -> anyhow::Error {
    anyhow::Error::msg(reason).context(if drawn_frames == 0 {
        "Could not open the application window. Check your graphical session and reopen Cavetto"
    } else {
        "The application window closed unexpectedly"
    })
}

#[cfg(target_os = "linux")]
fn dialog_text(error: &anyhow::Error) -> String {
    // Keep publisher-supplied trial diagnostics out of the trusted dialog.
    error
        .downcast_ref::<trial::Failure>()
        .map_or_else(|| format!("{error:#}"), ToString::to_string)
}

fn report_error(error: &anyhow::Error, interactive: bool) {
    eprintln!("Cavetto: {error:#}");
    #[cfg(target_os = "linux")]
    if interactive {
        use std::{io::IsTerminal, process::Command};
        // An inherited Wayland connection belongs to this process. A separate
        // dialog needs its own named display, even if the host had a socket.
        if std::io::stderr().is_terminal()
            || !(configured("DISPLAY") || configured("WAYLAND_DISPLAY"))
        {
            return;
        }
        let text: String = dialog_text(error)
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(1024)
            .collect();
        let mut dialog = if Path::new("/usr/bin/zenity").is_file() {
            let mut cmd = Command::new("/usr/bin/zenity");
            cmd.args(["--error", "--no-markup", "--title=Cavetto", "--text", &text]);
            cmd
        } else if configured("DISPLAY") && Path::new("/usr/bin/xmessage").is_file() {
            let mut cmd = Command::new("/usr/bin/xmessage");
            cmd.args(["-center", "-title", "Cavetto", "-buttons", "Close:0", &text]);
            cmd
        } else {
            return;
        };
        if let Err(error) = dialog.status() {
            eprintln!("Cavetto could not display the error dialog: {error}");
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = interactive;
}

fn main() -> ExitCode {
    let args = Args::parse();
    let interactive = !args.check;
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report_error(&error, interactive);
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn window_failure_reports_whether_a_frame_was_drawn_and_keeps_the_cause() {
        let startup = window_error("No display".into(), 0);
        assert_eq!(
            format!("{startup:#}"),
            "Could not open the application window. Check your graphical session and reopen Cavetto: No display"
        );
        for frames in [1, 1536] {
            let disconnected = window_error("Broken pipe".into(), frames);
            assert_eq!(
                format!("{disconnected:#}"),
                "The application window closed unexpectedly: Broken pipe"
            );
        }
    }

    #[test]
    fn trusted_save_mounts_are_only_for_the_bundled_workspace() {
        let cli = ["cavetto", "--trusted-save-mounts=pins.json"];
        for arg in ["--install=package", "--app=org.example.demo", "--apps"] {
            assert!(Args::try_parse_from(cli.into_iter().chain([arg])).is_err());
        }
        assert!(Args::try_parse_from(cli).is_ok());
        assert!(Args::try_parse_from(cli.into_iter().chain(["--check", "--feed=feed.xml"])).is_ok());
        let recover = "--recover-after-crash";
        let pin = "--expect-save-digest=changed";
        assert!(Args::try_parse_from(["cavetto", recover]).is_err());
        assert!(Args::try_parse_from(["cavetto", pin]).is_err());
        assert!(Args::try_parse_from(cli.into_iter().chain([recover, pin])).is_err());
        assert!(Args::try_parse_from(cli.into_iter().chain([recover, "--check"])).is_err());
        assert!(Args::try_parse_from(cli.into_iter().chain([recover])).is_ok());
    }

    #[test]
    fn runtime_policy_requires_an_installed_launch() {
        let policy = r#"{"turn_ms":500,"gc_heap_bytes":33554432,"total_workers":1,"group_workers":1}"#;
        let args = ["cavetto", "--runtime-policy", policy];
        let app = "--app=org.example.notes";
        assert!(Args::try_parse_from(args).is_err());
        assert!(Args::try_parse_from(args.into_iter().chain([app, "--check"])).is_err());
        assert!(Args::try_parse_from(args.into_iter().chain([app])).is_ok());
    }

    #[test]
    fn installed_code_cannot_be_combined_with_dev_inputs() {
        assert!(
            Args::try_parse_from(["cavetto", "--app=org.example.notes", "--feed=other.xml"])
                .is_err()
        );
    }

    #[test]
    fn production_flags_cannot_inject_a_bundle_or_start_control() {
        for argument in [
            "--bundle=a.js",
            "--listen=127.0.0.1:0",
            "--ready-file=a",
            "--profile=debug",
        ] {
            assert!(Args::try_parse_from(["cavetto", argument]).is_err());
        }
    }

    #[test]
    fn review_is_interactive_and_separate_from_activation() {
        for argv in [
            vec!["--publisher-key=key"],
            vec!["--install=package", "--check"],
            vec!["--install=package", "--app=org.example.notes"],
            vec!["--apps", "--feed=feed.xml"],
            vec!["--apps", "--check"],
            vec!["--expect-digest=unbound"],
        ] {
            assert!(Args::try_parse_from(std::iter::once("cavetto").chain(argv)).is_err());
        }
        let args = Args::try_parse_from([
            "cavetto",
            "--install",
            "my app.cavetto",
            "--publisher-key",
            "publisher.pub",
        ])
        .unwrap();
        assert!(!args.check);
        assert!(args.app.is_none());
    }

    #[test]
    fn only_one_desktop_can_write_a_profile() -> Result<()> {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let temp = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let data = temp.join("two words");
        let lease = open_profile(&data)?;
        assert_eq!(data.metadata()?.permissions().mode() & 0o077, 0);
        assert!(open_profile(&data).is_err());
        drop(lease);
        drop(open_profile(&data)?);
        symlink(&data, temp.join("link"))?;
        assert!(open_profile(&temp.join("link")).is_err());
        fs::remove_dir_all(temp)?;
        Ok(())
    }
}
