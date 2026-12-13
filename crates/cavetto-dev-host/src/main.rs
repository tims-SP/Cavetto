//! `cavetto-dev-host`: Live Agent-Native GPUI Development Runtime Host (Desktop).

use clap::Parser;
use gpui::{prelude::*, px, size, App, WindowBounds, WindowOptions};
use cavetto_dev_host::{start_dev_host, BundleSource, RootHostView};
use std::path::PathBuf;

#[derive(Parser, Clone)]
#[command(name = "cavetto-dev-host", about = "Cavetto Dev Host (GPUI)")]
struct Args {
    /// JS source bundle with its .manifest.json, or .hbc for a Hermes build
    #[arg(long, default_value = "dist/settings-solid.debug.js")]
    bundle: PathBuf,
    /// Launch Shell, Reader, Board and Files with a local RSS or Atom feed.
    #[cfg(feature = "spidermonkey")]
    #[arg(long)]
    feed: Option<PathBuf>,
    /// Launch a verified installed release with its own persistent data directory.
    #[cfg(feature = "spidermonkey")]
    #[arg(long, requires_all = ["feed", "publisher_key"], conflicts_with = "data_dir")]
    installation: Option<PathBuf>,
    #[cfg(feature = "spidermonkey")]
    #[arg(long, requires = "installation")]
    publisher_key: Option<PathBuf>,
    /// Framework identifier ("solid")
    #[arg(long, default_value = "solid")]
    framework: String,
    /// Build profile ("debug", "dev", "release")
    #[arg(long, default_value = "debug")]
    profile: String,
    /// Bind address for /runtime/v1/rpc & /mcp
    #[arg(long, default_value = "127.0.0.1:8787")]
    listen: String,
    /// Enable RD3 loopback self-signed HTTPS TLS
    #[arg(long, default_value_t = false)]
    tls: bool,
    /// Directory for SQLite evidence database & content-addressed artifacts
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Bearer token for owner/controller/local dev access
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_TOKEN", default_value = "local-dev-token")]
    token: String,
    /// Window width in logical pixels
    #[arg(long, default_value_t = 960.0)]
    width: f32,
    /// Window height in logical pixels
    #[arg(long, default_value_t = 680.0)]
    height: f32,
    /// Optional explicit path for RuntimeReadyDescriptor JSON
    #[arg(long)]
    ready_file: Option<PathBuf>,
}

fn main() {
    let args = Args::parse();
    #[cfg(feature = "spidermonkey")]
    let installed = args.installation.as_deref().map(|root| {
        let key = args.publisher_key.as_deref().expect("publisher key required");
        match cavetto_install::foundation::Session::begin(root, key) {
            Ok(session) => std::sync::Arc::new(session),
            Err(error) => {
                eprintln!("Cannot launch installation: {error}");
                std::process::exit(1);
            }
        }
    });
    #[cfg(feature = "spidermonkey")]
    let args = if let Some(session) = &installed {
        Args { profile: "release".into(), data_dir: Some(session.data_dir()), ..args }
    } else { args };
    let data_dir = args.data_dir.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("cavetto-dev-host-{}", std::process::id()))
    });

    let source = BundleSource::FilePath {
        path: args.bundle.clone(),
        profile: args.profile.clone(),
    };
    #[cfg(feature = "spidermonkey")]
    let source = if let Some(session) = &installed {
        BundleSource::Installed { session: session.clone(), feed: args.feed.expect("feed required") }
    } else if let Some(feed) = args.feed {
        BundleSource::Foundation {
            dist: args.bundle.parent().unwrap_or_else(|| std::path::Path::new(".")).into(),
            profile: args.profile.clone(),
            feed,
        }
    } else { source };
    let init = start_dev_host(
        source,
        args.framework.clone(),
        args.profile.clone(),
        args.listen.clone(),
        args.tls,
        data_dir,
        args.token.clone(),
        args.ready_file.clone(),
    )
    .unwrap_or_else(|err| {
        eprintln!("Cannot start Dev Host: {err}");
        #[cfg(feature = "spidermonkey")]
        if installed.as_ref().is_some_and(|s|s.needs_confirmation()) {
            eprintln!("Trial not confirmed. Relaunch to recover the last active release, or stage a replacement.");
        }
        std::process::exit(1)
    });

    #[cfg(feature = "spidermonkey")]
    if let Some(session) = installed.filter(|s| s.needs_confirmation()) {
        let shared = init.shared.clone();
        std::thread::spawn(move || {
            let (lock, condition) = &*shared;
            let mut host = lock.lock();
            loop {
                if host.frame_seq > 0 && host.painted_generation == host.generation
                    && host.painted_scene_rev == host.scene.revision()
                    && host.painted_scene.as_ref().is_some_and(|scene| {
                        cavetto_dev_host::usable_reader(scene, &host.painted_bounds)
                    })
                {
                    drop(host);
                    if let Err(err) = session.confirm_first_frame() {
                        eprintln!("Release selection could not be persisted: {err}");
                    }
                    break;
                }
                condition.wait(&mut host);
            }
        });
    }
    let win_w = args.width;
    let win_h = args.height;
    #[cfg(target_os = "linux")]
    let app = if std::env::var_os("DISPLAY").is_some() {
        gpui_platform::linux(gpui::WindowingModes::X11)
    } else {
        gpui_platform::application()
    };
    #[cfg(not(target_os = "linux"))]
    let app = gpui_platform::application();
    let _lifetime = init.lifetime;
    app.run(move |cx: &mut App| {
        let displays = cx.displays();
        eprintln!("cavetto-dev-host: displays={}", displays.len());
        let bounds = gpui::Bounds {
            origin: gpui::point(px(0.0), px(0.0)),
            size: size(px(win_w), px(win_h)),
        };
        let shared_w = init.shared.clone();
        let js_tx_w = init.js_tx.clone();
        let wake_rx_w = init.wake_rx.clone();
        let wh = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    show: true,
                    focus: true,
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| RootHostView::new(shared_w, js_tx_w, wake_rx_w, window, cx)),
            )
            .expect("open GPUI window");
        // A focused window can still belong to a background application on macOS.
        #[cfg(target_os = "macos")]
        cx.activate(true);
        let _ = wh.update(cx, |_, window, _| {
            window.set_window_title("cavetto-dev-host");
            eprintln!("cavetto-dev-host: opened window bounds={:?}", window.bounds());
        });
    });
}
