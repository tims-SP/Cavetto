//! Opt-in Linux desktop diagnostics. Records the structural state used by
//! Shell::render, not a physical frame or permission to access an app.
//! The last snapshot can outlive the process. Check process_id and generation_id
//! before comparing revisions. Never deserialize this cache as application state.

use super::{Library, Shell, Skin, Subject, APPS, BOARD};
use serde::Serialize;
use std::sync::{mpsc, Arc, Mutex};

// An allowlist, deliberately independent of serializable application models,
// notices, grants, task records and the library's paths.
#[derive(Serialize, PartialEq)]
struct Application {
    app_id: &'static str,
    generation_id: String,
    view_id: Option<u64>,
    mount: Option<&'static str>,
    visible: bool,
}

#[derive(Serialize, PartialEq)]
struct Layout {
    skin: Skin,
    app_id: Option<&'static str>,
    generation_id: Option<String>,
}

impl Layout {
    fn new(skin: Skin, subject: Option<&Subject>) -> Self {
        let subject = subject.filter(|s| s.is_live());
        Self {
            skin,
            app_id: subject.and_then(|s| match s.app() {
                "sidebar" => Some("sidebar"),
                "tabs" => Some("tabs"),
                _ => None,
            }),
            generation_id: subject.map(|s| s.generation().to_owned()),
        }
    }
}

#[derive(Serialize, PartialEq)]
struct Structure {
    active_app: Option<&'static str>,
    committed: Layout,
    pending: Option<Layout>,
    applications: Vec<Application>,
}

impl Structure {
    fn capture(shell: &mut Shell) -> Self {
        let presentation = shell.core.presentation();
        let committed = Layout::new(presentation.skin(), presentation.shell());
        let pending = shell
            .pending_skin
            .as_ref()
            .map(|(subject, skin)| Layout::new(skin.clone(), Some(subject)));
        let mut active_app = None;
        let mut applications = Vec::new();
        for (app_id, _) in APPS.into_iter().chain([(super::HOME, "Home")]) {
            let Ok(subject) = shell.core.subject(app_id) else {
                continue;
            };
            if !subject.is_live() {
                continue;
            }
            let view_id = shell
                .views
                .get(app_id)
                .map(|view| view.entity_id().as_u64());
            let mount = if view_id.is_none() {
                None
            } else if shell.active == app_id {
                active_app = Some(app_id);
                Some("primary")
            } else if shell.split && app_id == BOARD {
                Some("pinned_board")
            } else {
                None
            };
            applications.push(Application {
                app_id,
                generation_id: subject.generation().to_owned(),
                view_id,
                mount,
                visible: mount.is_some(),
            });
        }
        Self {
            active_app,
            committed,
            pending,
            applications,
        }
    }
}

#[derive(Serialize)]
struct Snapshot {
    schema: &'static str,
    process_id: u32,
    revision: u64,
    #[serde(flatten)]
    structure: Structure,
}

// Keep the last structure for deduplication. At most one wakeup and one
// replacement can wait behind a write. No file I/O under the mutex.
type Latest = Arc<Mutex<Option<Arc<Snapshot>>>>;

struct Writer {
    latest: Latest,
    wake: mpsc::SyncSender<()>,
    revision: u64,
}

impl Writer {
    fn start(settings: Library) -> Option<Self> {
        let latest = Latest::default();
        let cache = latest.clone();
        let (wake, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("desktop-inspect".into())
            .spawn(move || {
                let mut written = 0;
                while rx.recv().is_ok() {
                    let Some(report) = cache.lock().unwrap().clone() else {
                        continue;
                    };
                    if report.revision == written {
                        continue;
                    }
                    if settings.store("inspect.json", report.as_ref()).is_ok() {
                        written = report.revision;
                    } else {
                        // Let the next render retry unless a newer report is queued.
                        let mut current = cache.lock().unwrap();
                        if current
                            .as_ref()
                            .is_some_and(|s| s.revision == report.revision)
                        {
                            *current = None;
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            latest,
            wake,
            revision: 0,
        })
    }

    fn publish(&mut self, structure: Structure) {
        let mut current = self.latest.lock().unwrap();
        if current.as_ref().is_some_and(|s| s.structure == structure) {
            return;
        }
        self.revision += 1;
        *current = Some(Arc::new(Snapshot {
            schema: "cavetto.desktop.inspect/1",
            process_id: std::process::id(),
            revision: self.revision,
            structure,
        }));
        drop(current);
        let _ = self.wake.try_send(());
    }
}

#[derive(Default)]
pub(super) struct Cache {
    writer: std::sync::OnceLock<Option<Writer>>,
}

pub(super) fn snapshot(shell: &mut Shell) {
    let writer = shell.inspection.writer.get_or_init(|| {
        if cfg!(target_os = "linux")
            && std::env::var_os("CAVETTO_DESKTOP_INSPECT").as_deref()
                == Some(std::ffi::OsStr::new("1"))
        {
            Writer::start(shell.settings.clone())
        } else {
            None
        }
    });
    if writer.is_none() {
        return;
    }
    let state = Structure::capture(shell);
    if let Some(Some(writer)) = shell.inspection.writer.get_mut() {
        writer.publish(state);
    }
}
