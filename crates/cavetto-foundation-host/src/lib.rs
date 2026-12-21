//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/runtime-and-core.md, docs/product/features/FTR-ECO-003-article-save.md (CON-FOUNDATION-SLICE, CON-CORE-IDENTITY, CTR-APP-ECOSYSTEM-ARCH)
//! Unified Foundation Host orchestrating multi-app isolation, inter-app Exchange,
//! Replaceable Shell/Skin Presentation (multi-root surfaces), Package identity, and
//! Export Tasks directly through `cavetto_core::Core`.

use cavetto_core::{
    exchange::{Lease, Operation, ResourceRef, SaveRequest},
    package::{Dependency, Feature, Manifest, Phase, Requirement},
    presentation::{MountId, Skin},
    storage::{CleanupScope, StorageSpaces, UninstallLevel},
    tasks::{SaveError, Status, TaskId},
    Core, Subject,
};
mod providers;
mod storage;
use cavetto_scene_mutation::{contract::HostEvent, Scene};
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use providers::{BooksState, HomeState, ImagesState, VideosState};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use storage::{Article, Folder, Receipt};

const SHELL: usize = 0;
const READER: usize = 1;
const BOARD: usize = 2;
const FILES: usize = 3;
const HOME: usize = 4;
const IMAGES: usize = 5;
const BOOKS: usize = 6;
const VIDEO: usize = 7;
const APPS: [&str; 8] = [
    "shell",
    "feed-reader",
    "staging-board",
    "file-manager",
    "home",
    "images",
    "books",
    "video",
];
const SELECTED: [&str; 8] = [
    "", "reader", "board", "files", "home", "images", "books", "video",
];

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn reader_article(article: &Article) -> Value {
    let chars: Vec<_> = article.body.chars().collect();
    let pages: Vec<String> = chars.chunks(320).map(|s| s.iter().collect()).collect();
    json!({"id":article.id, "title":article.title, "pages":pages})
}

/// Supply the same bounded input to a browser preview. Only the coordinator
/// receives the bytes to save. The Reader sees the pages and opaque IDs.
pub fn web_feed(path: &Path) -> Result<Value, String> {
    let articles = storage::read_feed(path)?;
    let mut records = Vec::new();
    for article in articles {
        let reader = reader_article(&article);
        let text = String::from_utf8(article.bytes).map_err(|e| e.to_string())?;
        records.push(json!({"reader":reader,"text":text}));
    }
    Ok(Value::Array(records))
}

pub struct Sources {
    bundles: Vec<Bundle>,
    skins: BTreeMap<String, Bundle>,
    articles: Vec<Article>,
}

impl Sources {
    pub fn with_skin(mut self, role: impl Into<String>, bundle: Bundle) -> Self {
        self.skins.insert(role.into(), bundle);
        self
    }

    pub fn from_embedded(packages: [(&[u8], &[u8]); 8], feed: &[u8]) -> Result<Self, String> {
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string());
        let mut bundles = Vec::new();
        for (name, (manifest, source)) in APPS.into_iter().zip(packages) {
            let bundle = Bundle::from_trusted_manifest(&text(manifest)?, text(source)?)?;
            if bundle.artifact_id() != format!("{name}:debug") {
                return Err(format!("wrong embedded package for {name}"));
            }
            bundles.push(bundle);
        }
        Ok(Self {
            bundles,
            skins: BTreeMap::new(),
            articles: storage::parse_feed(&text(feed)?)?,
        })
    }

    /// Load a verified in-memory release snapshot. Do not reopen a mutable
    /// directory between checking a signature and executing the sources.
    pub fn installed(packages: Vec<(&str, String)>, feed: &Path) -> Result<Self, String> {
        Self::installed_with_skins(packages, Vec::new(), feed)
    }

    pub fn installed_with_skins(
        packages: Vec<(&str, String)>,
        extra_skins: Vec<(&str, &str, String)>,
        feed: &Path,
    ) -> Result<Self, String> {
        if packages.len() != APPS.len() {
            return Err("incomplete installed application set".into());
        }
        let mut bundles = Vec::new();
        for (name, (source, manifest)) in APPS.into_iter().zip(packages) {
            let bundle = Bundle::from_trusted_manifest(&manifest, source.to_owned())?;
            if bundle.artifact_id() != format!("{name}:release") {
                return Err(format!("wrong installation role for {name}"));
            }
            bundles.push(bundle);
        }
        let mut skins = BTreeMap::new();
        for (role, source, manifest) in extra_skins {
            let bundle = Bundle::from_trusted_manifest(&manifest, source.to_owned())?;
            if bundle.artifact_id() != format!("{role}:release") {
                return Err(format!("wrong skin role for {role}"));
            }
            skins.insert(role.to_string(), bundle);
        }
        Ok(Self {
            bundles,
            skins,
            articles: storage::read_feed(feed)?,
        })
    }

    pub fn load(dist: &Path, profile: &str, feed: &Path) -> Result<Self, String> {
        let suffix = match profile {
            "release" => "",
            "debug" => ".debug",
            "dev" => ".dev",
            _ => return Err("invalid profile".into()),
        };
        let mut bundles = Vec::new();
        for name in APPS {
            let read = |extension: &str| {
                let path = dist.join(format!("{name}{suffix}.js{extension}"));
                fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
            };
            let bundle = Bundle::from_trusted_manifest(&read(".manifest.json")?, read("")?)?;
            if bundle.artifact_id() != format!("{name}:{profile}") {
                return Err("unexpected foundation application".into());
            }
            bundles.push(bundle);
        }
        let mut skins = BTreeMap::new();
        let deck_js = dist.join(format!("shell-deck{suffix}.js"));
        let deck_manifest = dist.join(format!("shell-deck{suffix}.js.manifest.json"));
        if deck_js.is_file() && deck_manifest.is_file() {
            let source = fs::read_to_string(&deck_js).map_err(|e| e.to_string())?;
            let manifest = fs::read_to_string(&deck_manifest).map_err(|e| e.to_string())?;
            let bundle = Bundle::from_trusted_manifest(&manifest, source)?;
            if bundle.artifact_id() == format!("shell-deck:{profile}") {
                skins.insert("shell-deck".to_string(), bundle);
            }
        }
        Ok(Self {
            bundles,
            skins,
            articles: storage::read_feed(feed)?,
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Reader,
    Board,
    Files,
    Home,
    Images,
    Books,
    Video,
    SwitchSkin {
        #[serde(default)]
        skin: Option<String>,
    },
    Collect {
        id: String,
    },
    Remove {
        id: String,
    },
    SaveAs {
        id: String,
    },
    Cancel,
    Stop {
        id: Value,
    },
    Documents,
    Archive,
    CleanupCaches,
    HomeAdd {
        provider: String,
    },
    HomeEdit {
        edit: String,
        #[serde(default)]
        id: Option<u32>,
    },
    HomeReset,
    ImagesImport {
        path: String,
    },
    ImagesSelect {
        id: String,
    },
    ImagesEdit {
        id: String,
        edit: String,
    },
    ImagesTag {
        id: String,
        tag: String,
    },
    ImagesExport {
        id: String,
    },
    ImagesRemove {
        id: String,
    },
    BooksImport {
        path: String,
    },
    BooksSelect {
        id: String,
    },
    BooksPage {
        delta: i32,
    },
    BooksBookmark,
    BooksExcerpt,
    BooksExport {
        index: usize,
    },
    BooksRemove {
        id: String,
    },
    VideoImport {
        path: String,
    },
    VideoSelect {
        id: String,
    },
    VideoPlay,
    VideoPause,
    VideoSeek {
        position: f64,
    },
    VideoNext,
    VideoPrevious,
    VideoSubtitle {
        text: String,
    },
    VideoRemove {
        id: String,
    },
}

// A picker is an outstanding offer to one Files generation. No article
// bytes cross to Files until the user confirms and Core rechecks the lease.
struct Picker {
    article: usize,
    lease: Lease,
    request: SaveRequest,
}

fn activate_core_app(
    core: &mut Core,
    app: &str,
    digest_marker: &str,
    provides: Vec<Feature>,
    dependencies: Vec<Dependency>,
    capabilities: Vec<String>,
) -> Result<Subject, String> {
    if let Ok(subject) = core.activate(app, |release| {
        if release.publisher != "cavetto" {
            return Err(format!("invalid publisher for {app}"));
        }
        Ok(())
    }) {
        return Ok(subject);
    }
    let mut manifest = Manifest::new(app, "cavetto", 1, 1);
    manifest.provides = provides;
    manifest.dependencies = dependencies;
    manifest.capabilities = capabilities;
    let payload = format!("{app}:{digest_marker}").into_bytes();
    let package = manifest.pack(&payload)?;
    core.import_package(&package, &sha256_hex(&package))?;
    core.activate(app, |release| {
        if release.publisher != "cavetto" {
            return Err(format!("invalid publisher for {app}"));
        }
        Ok(())
    })
}

fn task_phase_name(snap: &cavetto_core::tasks::Snapshot) -> &'static str {
    match &snap.status {
        Status::Accepted => "waiting",
        Status::Running => {
            if snap.completed == 0 {
                "waiting"
            } else {
                "committing"
            }
        }
        Status::CancellationRequested => "cancelling",
        Status::Succeeded(_) | Status::Failed(_) | Status::Cancelled => "finished",
    }
}

fn task_to_json(snap: &cavetto_core::tasks::Snapshot) -> Value {
    json!({
        "id": snap.id.as_str(),
        "revision": snap.revision,
        "phase": task_phase_name(snap),
        "preparedBytes": snap.completed,
        "totalBytes": snap.total,
    })
}

fn receipt_from_status(rel_file: &str, status: &Status) -> Option<Receipt> {
    let folder = rel_file.split('/').next().unwrap_or("Documents");
    match status {
        Status::Succeeded(saved) => Some(Receipt::Saved {
            file: format!("{folder}/{}", saved.name),
            sha256: saved.sha256.clone(),
            bytes: saved.bytes as usize,
        }),
        Status::Failed(SaveError::Conflict) => Some(Receipt::Conflict {
            file: rel_file.to_string(),
        }),
        Status::Failed(SaveError::UnknownOutcome) => Some(Receipt::Unknown),
        Status::Failed(SaveError::Io) => Some(Receipt::Failed {
            reason: "I/O failure".into(),
        }),
        Status::Cancelled => Some(Receipt::Cancelled),
        _ => None,
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct LastSave {
    file: String,
    sha256: String,
    result: Option<Receipt>,
}

fn write_last_save(state_dir: &Path, entry: &LastSave) -> Result<(), String> {
    let bytes = serde_json::to_vec(entry).map_err(|e| e.to_string())?;
    storage::write_private(&state_dir.join("last-save.json"), &bytes).map_err(|e| e.to_string())
}

fn remove_last_save(state_dir: &Path) -> Result<(), String> {
    match fs::remove_file(state_dir.join("last-save.json")) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

pub struct Workspace {
    core: Core,
    targets: [Target; 8],
    subjects: [Subject; 8],
    mounts: [MountId; 8],
    shell_bundles: BTreeMap<String, Bundle>,
    active_shell_app: String,
    resources: Vec<ResourceRef>,
    root: PathBuf,
    articles: Vec<Article>,
    board: Vec<String>,
    active: usize,
    picker: Option<Picker>,
    active_task: Option<(TaskId, String)>,
    snapshot: Option<Value>,
    last_task_rev: u64,
    receipt: Option<Receipt>,
    status: String,
    home: HomeState,
    images: ImagesState,
    books: BooksState,
    videos: VideosState,
    scene: Scene,
}

fn read_private<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn reconcile_startup_receipt(
    home_root: &Path,
    files_state_dir: &Path,
    core: &mut Core,
    files_sub: &Subject,
) -> Result<(Option<Receipt>, String), String> {
    let mut receipt = None;
    let mut status = "Ready".to_string();
    let last_save: Option<LastSave> = read_private(&files_state_dir.join("last-save.json"))?;
    if let Some(last) = last_save {
        if let Some(saved_receipt) = last.result {
            receipt = Some(saved_receipt);
        } else {
            let target = home_root.join(&last.file);
            let matched = fs::read(&target)
                .ok()
                .filter(|bytes| sha256_hex(bytes) == last.sha256);
            if let Some(bytes) = matched {
                receipt = Some(Receipt::Recovered {
                    file: last.file,
                    sha256: last.sha256,
                    bytes: bytes.len(),
                });
            } else {
                receipt = Some(Receipt::Unknown);
                status = "Save result unknown. Check Files.".into();
            }
        }
    } else if !core.recovery_issues().is_empty() {
        receipt = Some(Receipt::Unknown);
        status = "Save result unknown. Check Files.".into();
    } else if let Ok(history) = core.tasks().history(files_sub) {
        if let Some(last) = history.last() {
            if let Some(restored) = receipt_from_status("Documents/", &last.status) {
                if matches!(restored, Receipt::Unknown) {
                    status = "Save result unknown. Check Files.".into();
                }
                receipt = Some(restored);
            }
        }
    }
    Ok((receipt, status))
}

// Core installs and validates the application identities before any Node
// profile can bind its private storage. Reload still stages all workers first.
fn activate_subjects(core: &mut Core) -> Result<[Subject; 8], String> {
    let collect = Feature::new(Operation::Collect, 1);
    let save = Feature::new(Operation::Save, 1);
    let shell_sub = activate_core_app(
        core,
        "shell",
        "shell:foundation",
        Vec::new(),
        vec![
            Dependency::new(
                "staging-board",
                collect,
                Requirement::Optional,
                Phase::OnDemand,
            ),
            Dependency::new("file-manager", save, Requirement::Optional, Phase::OnDemand),
        ],
        Vec::new(),
    )?;
    let reader_sub = activate_core_app(
        core,
        "feed-reader",
        "feed-reader:foundation",
        Vec::new(),
        vec![Dependency::new(
            "staging-board",
            collect,
            Requirement::Optional,
            Phase::OnDemand,
        )],
        Vec::new(),
    )?;
    let board_sub = activate_core_app(
        core,
        "staging-board",
        "staging-board:foundation",
        vec![collect],
        vec![Dependency::new(
            "file-manager",
            save,
            Requirement::Optional,
            Phase::OnDemand,
        )],
        vec!["storage.app".into()],
    )?;
    let files_sub = activate_core_app(
        core,
        "file-manager",
        "file-manager:foundation",
        vec![save],
        Vec::new(),
        vec!["file.picker".into()],
    )?;
    let home_sub = activate_core_app(
        core,
        "home",
        "home:foundation",
        Vec::new(),
        Vec::new(),
        vec!["storage.app".into()],
    )?;
    let images_sub = activate_core_app(
        core,
        "images",
        "images:foundation",
        Vec::new(),
        vec![Dependency::new(
            "file-manager",
            save,
            Requirement::Optional,
            Phase::OnDemand,
        )],
        vec!["storage.app".into(), "file.picker".into()],
    )?;
    let books_sub = activate_core_app(
        core,
        "books",
        "books:foundation",
        Vec::new(),
        vec![Dependency::new(
            "file-manager",
            save,
            Requirement::Optional,
            Phase::OnDemand,
        )],
        vec!["storage.app".into(), "file.picker".into()],
    )?;
    let video_sub = activate_core_app(
        core,
        "video",
        "video:foundation",
        Vec::new(),
        Vec::new(),
        vec!["storage.app".into()],
    )?;
    Ok([
        shell_sub, reader_sub, board_sub, files_sub, home_sub, images_sub, books_sub, video_sub,
    ])
}

fn activate_bundle(
    core: &Core,
    runtime: &mut Runtime,
    app: &str,
    bundle: Bundle,
) -> Result<Target, String> {
    if bundle.requires_node() {
        return runtime.activate_in_sandbox(bundle, &[], Some(core.app_sandbox_dir(app)?));
    }
    runtime.activate(bundle, &[])
}

// A skin may be selected for the first time after workspace startup. Install
// its private storage before probing JS, without replacing the active shell.
fn probe_shell(
    core: &mut Core,
    runtime: &mut Runtime,
    app: &str,
    bundle: Bundle,
) -> Result<Target, String> {
    if bundle.requires_node() && core.app_sandbox_dir(app).is_err() {
        activate_core_app(
            core,
            app,
            &format!("{app}:foundation"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )?;
        core.close(app);
    }
    activate_bundle(core, runtime, app, bundle)
}

#[expect(
    clippy::type_complexity,
    reason = "type mirrors the persisted contract tuple; a new nominal type would change the stable API in a no-behavior-change batch"
)]
fn setup_core_generation(
    core: &mut Core,
    mut subjects: [Subject; 8],
    runtime: &mut Runtime,
    targets: &mut [Target; 8],
    shell_bundles: &BTreeMap<String, Bundle>,
    articles: &mut [Article],
) -> Result<([Subject; 8], [MountId; 8], Vec<ResourceRef>, String), String> {
    core.exchange()
        .register(&subjects[BOARD], Operation::Collect, 1)?;
    core.exchange()
        .register(&subjects[FILES], Operation::Save, 1)?;
    let board_provider = core.resolve_dependency(&subjects[READER], Operation::Collect, 1)?;
    let files_provider = core.resolve_dependency(&board_provider, Operation::Save, 1)?;
    core.exchange()
        .grant(&subjects[READER], &board_provider, Operation::Collect, 1)?;
    core.exchange()
        .grant(&board_provider, &files_provider, Operation::Save, 1)?;
    let resources = articles
        .iter_mut()
        .map(|a| {
            core.exchange()
                .publish(&subjects[READER], &a.id, std::mem::take(&mut a.bytes))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let desired_skin = core
        .presentation()
        .preferred()
        .map(|(_, s)| s.clone())
        .unwrap_or_else(Skin::columns);
    let mut active_shell_app = "shell".to_string();

    if desired_skin == Skin::deck() {
        if let Some(deck_bundle) = shell_bundles.get("shell-deck").cloned() {
            let probe = (|| -> Result<(), String> {
                let cand_target = probe_shell(core, runtime, "shell-deck", deck_bundle)?;
                let cand_scene = runtime.scene(cand_target)?.clone();
                if cand_scene.find_by_public_id("app-surface").is_none()
                    || cand_scene.find_by_public_id("aux-surface").is_none()
                {
                    let _ = runtime.close(cand_target);
                    return Err("shell-deck missing app-surface or aux-surface".into());
                }
                core.close("shell");
                let cand_sub = activate_core_app(
                    core,
                    "shell-deck",
                    "shell-deck:foundation",
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )?;
                core.presentation()
                    .switch_skin(&cand_sub, Skin::deck(), |_| Ok(()))?;
                let old_target = std::mem::replace(&mut targets[SHELL], cand_target);
                let _ = runtime.close(old_target);
                subjects[SHELL] = cand_sub;
                active_shell_app = "shell-deck".into();
                Ok(())
            })();
            if probe.is_err() {
                let _ = core.presentation().recover();
            }
        } else {
            let _ = core
                .presentation()
                .switch_skin(&subjects[SHELL], Skin::deck(), |_| Ok(()));
        }
    } else {
        let _ = core
            .presentation()
            .switch_skin(&subjects[SHELL], desired_skin, |_| Ok(()));
    }

    let home_mount = {
        let sc = runtime.scene(targets[SHELL])?.clone();
        core.presentation().mount_home(&subjects[SHELL], sc)?
    };
    let reader_mount = {
        let sc = runtime.scene(targets[READER])?.clone();
        core.presentation().mount(&subjects[READER], sc, true)?
    };
    let board_mount = {
        let sc = runtime.scene(targets[BOARD])?.clone();
        core.presentation().mount(&subjects[BOARD], sc, true)?
    };
    let files_mount = {
        let sc = runtime.scene(targets[FILES])?.clone();
        core.presentation().mount(&subjects[FILES], sc, true)?
    };
    let extra_mounts = [HOME, IMAGES, BOOKS, VIDEO]
        .into_iter()
        .map(|index| -> Result<MountId, String> {
            let sc = runtime.scene(targets[index])?.clone();
            core.presentation().mount(&subjects[index], sc, true)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mounts = [
        home_mount,
        reader_mount,
        board_mount,
        files_mount,
        extra_mounts[HOME - HOME],
        extra_mounts[IMAGES - HOME],
        extra_mounts[BOOKS - HOME],
        extra_mounts[VIDEO - HOME],
    ];
    Ok((subjects, mounts, resources, active_shell_app))
}

impl Workspace {
    pub fn start(runtime: &mut Runtime, sources: Sources, root: PathBuf) -> Result<Self, String> {
        Self::start_with_system(runtime, sources, root.clone(), root)
    }

    pub fn start_with_system(
        runtime: &mut Runtime,
        sources: Sources,
        root: PathBuf,
        system_root: PathBuf,
    ) -> Result<Self, String> {
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        fs::create_dir_all(&system_root).map_err(|e| e.to_string())?;
        let mut core = if root != system_root {
            let sandbox_root = system_root
                .parent()
                .unwrap_or(&system_root)
                .join("sandboxes");
            let spaces =
                StorageSpaces::from_roots(system_root.clone(), sandbox_root, root.clone())?;
            Core::open_spaces(spaces)?
        } else {
            Core::open(&system_root)?
        };

        let mut live = Vec::new();
        let mut shell_bundles = BTreeMap::new();
        let Sources {
            bundles,
            skins,
            mut articles,
        } = sources;
        if bundles.len() != APPS.len() {
            return Err("expected one bundle for each foundation app".into());
        }

        if let Some(shell_b) = bundles.first() {
            shell_bundles.insert("shell".to_string(), shell_b.clone());
        }
        for (name, bundle) in skins {
            shell_bundles.insert(name, bundle);
        }

        let start = (|| -> Result<Self, String> {
            let prepared = bundles
                .iter()
                .any(Bundle::requires_node)
                .then(|| activate_subjects(&mut core))
                .transpose()?;
            for (name, bundle) in APPS.into_iter().zip(bundles) {
                live.push(activate_bundle(&core, runtime, name, bundle)?);
            }
            let subjects = match prepared {
                Some(subjects) => subjects,
                None => activate_subjects(&mut core)?,
            };
            let mut targets: [Target; 8] = live
                .as_slice()
                .try_into()
                .map_err(|_| "missing foundation app")?;
            let (subjects, mounts, resources, active_shell_app) = setup_core_generation(
                &mut core,
                subjects,
                runtime,
                &mut targets,
                &shell_bundles,
                &mut articles,
            )?;
            let board: Vec<String> =
                read_private(&core.data_dir(&subjects[BOARD])?.join("board.json"))?;
            let files_state_dir = core.data_dir(&subjects[FILES])?;
            let files_provider = core.resolve_dependency(&subjects[BOARD], Operation::Save, 1)?;
            let (receipt, status) =
                reconcile_startup_receipt(&root, &files_state_dir, &mut core, &files_provider)?;
            let home = HomeState::load(&core.data_dir(&subjects[HOME])?)?;
            let images = ImagesState::load(&core.data_dir(&subjects[IMAGES])?)?;
            let books = BooksState::load(&core.data_dir(&subjects[BOOKS])?)?;
            let videos = VideosState::load(&core.data_dir(&subjects[VIDEO])?)?;

            let mut app = Self {
                core,
                targets,
                subjects,
                mounts,
                shell_bundles,
                active_shell_app,
                resources,
                root,
                articles,
                board,
                active: READER,
                picker: None,
                active_task: None,
                snapshot: None,
                last_task_rev: 0,
                receipt,
                status,
                home,
                images,
                books,
                videos,
                scene: Scene::default(),
            };
            let articles_view: Vec<_> = app.articles.iter().map(reader_article).collect();
            app.update(runtime, READER, json!({"articles":articles_view}))?;
            app.publish(runtime)?;
            Ok(app)
        })();
        if start.is_err() {
            for target in live {
                let _ = runtime.close(target);
            }
        }
        start
    }

    /// Stage candidate JS generations before invoking `on_staged`; once `on_staged`
    /// authorizes commit, swap targets cleanly within the existing owning `Core`.
    pub fn reload_with<T>(
        &mut self,
        runtime: &mut Runtime,
        sources: Sources,
        on_staged: impl FnOnce(&mut Runtime, Target) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.saving() {
            return Err("save in progress".into());
        }
        let mut live = Vec::new();
        let mut shell_bundles = BTreeMap::new();
        let Sources {
            bundles,
            skins,
            mut articles,
        } = sources;
        if bundles.len() != APPS.len() {
            return Err("expected one bundle for each foundation app".into());
        }

        if let Some(shell_b) = bundles.first() {
            shell_bundles.insert("shell".to_string(), shell_b.clone());
        }
        for (name, bundle) in skins {
            shell_bundles.insert(name, bundle);
        }

        let staged = (|| -> Result<([Target; 8], T), String> {
            for (name, bundle) in APPS.into_iter().zip(bundles) {
                live.push(activate_bundle(&self.core, runtime, name, bundle)?);
            }
            let cand_targets: [Target; 8] = live
                .as_slice()
                .try_into()
                .map_err(|_| "missing foundation app")?;
            let out = on_staged(runtime, cand_targets[SHELL])?;
            Ok((cand_targets, out))
        })();

        let (mut cand_targets, staged_out) = match staged {
            Ok(res) => res,
            Err(err) => {
                for target in live {
                    let _ = runtime.close(target);
                }
                return Err(err);
            }
        };

        if let Some(picker) = self.picker.take() {
            self.core.exchange().release(&picker.lease);
        }
        for old_target in self.targets {
            let _ = runtime.close(old_target);
        }
        let old_shell = self.active_shell_app.clone();
        self.core.close(&old_shell);
        for app in &APPS[1..] {
            self.core.close(app);
        }

        let subjects = activate_subjects(&mut self.core)?;
        let (subjects, mounts, resources, active_shell_app) = setup_core_generation(
            &mut self.core,
            subjects,
            runtime,
            &mut cand_targets,
            &shell_bundles,
            &mut articles,
        )?;
        let board: Vec<String> =
            read_private(&self.core.data_dir(&subjects[BOARD])?.join("board.json"))?;
        let files_state_dir = self.core.data_dir(&subjects[FILES])?;
        let files_provider = self
            .core
            .resolve_dependency(&subjects[BOARD], Operation::Save, 1)?;
        let (receipt, status) = reconcile_startup_receipt(
            &self.root,
            &files_state_dir,
            &mut self.core,
            &files_provider,
        )?;
        let home = HomeState::load(&self.core.data_dir(&subjects[HOME])?)?;
        let images = ImagesState::load(&self.core.data_dir(&subjects[IMAGES])?)?;
        let books = BooksState::load(&self.core.data_dir(&subjects[BOOKS])?)?;
        let videos = VideosState::load(&self.core.data_dir(&subjects[VIDEO])?)?;

        self.targets = cand_targets;
        self.subjects = subjects;
        self.mounts = mounts;
        self.shell_bundles = shell_bundles;
        self.active_shell_app = active_shell_app;
        self.resources = resources;
        self.articles = articles;
        self.board = board;
        self.active = READER;
        self.snapshot = None;
        self.last_task_rev = 0;
        self.receipt = receipt;
        self.status = status;
        self.home = home;
        self.images = images;
        self.books = books;
        self.videos = videos;

        let articles_view: Vec<_> = self.articles.iter().map(reader_article).collect();
        self.update(runtime, READER, json!({"articles":articles_view}))?;
        self.publish(runtime)?;
        Ok(staged_out)
    }

    pub fn shell(&self) -> Target {
        self.targets[SHELL]
    }
    pub fn core(&mut self) -> &mut Core {
        &mut self.core
    }
    pub fn skin(&self) -> Skin {
        self.core.presentation_state().skin()
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    pub fn saving(&self) -> bool {
        self.active_task.is_some()
    }
    pub fn close(mut self, runtime: &mut Runtime) {
        if let Some((ref task_id, _)) = self.active_task {
            if let Ok(files_provider) = self.save_provider() {
                let _ = self.core.tasks().cancel(&files_provider, task_id);
            }
        }
        for target in self.targets {
            let _ = runtime.close(target);
        }
    }

    /// Resets Presentation back to the trusted bundled default shell and clears
    /// any failing custom Skin preference.
    pub fn recover_shell(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        self.core.presentation().recover()?;
        if self.active_shell_app != "shell" {
            if let Some(default_bundle) = self.shell_bundles.get("shell").cloned() {
                let cand = activate_bundle(&self.core, runtime, "shell", default_bundle)?;
                self.core.close(&self.active_shell_app);
                let sub = activate_core_app(
                    &mut self.core,
                    "shell",
                    "shell:foundation",
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )?;
                let old = std::mem::replace(&mut self.targets[SHELL], cand);
                let _ = runtime.close(old);
                self.subjects[SHELL] = sub;
                self.active_shell_app = "shell".into();
            }
        }
        self.core
            .presentation()
            .switch_skin(&self.subjects[SHELL], Skin::columns(), |_| Ok(()))?;
        let sc = runtime.scene(self.targets[SHELL])?.clone();
        self.mounts[SHELL] = self
            .core
            .presentation()
            .mount_home(&self.subjects[SHELL], sc)?;
        self.status = "Recovered default layout".into();
        self.publish(runtime)
    }

    fn update(&self, runtime: &mut Runtime, app: usize, value: Value) -> Result<(), String> {
        runtime
            .message(self.targets[app], &json!({"type":"state","value":value}))
            .map(|_| ())
    }

    fn companion(&self) -> Option<usize> {
        if self.skin() != Skin::deck() {
            return None;
        }
        let aux = match self.active {
            READER => BOARD,
            BOARD => FILES,
            FILES => BOARD,
            HOME => IMAGES,
            IMAGES => HOME,
            BOOKS => FILES,
            VIDEO => HOME,
            _ => BOARD,
        };
        Some(aux)
    }

    fn active_bindings(&self) -> Vec<(&'static str, MountId, u16)> {
        let mut out = vec![("app-surface", self.mounts[self.active], self.active as u16)];
        if let Some(aux) = self.companion() {
            if aux != self.active {
                let shell_has_aux = self
                    .core
                    .presentation_state()
                    .scene(self.mounts[SHELL])
                    .is_ok_and(|s| s.find_by_public_id("aux-surface").is_some());
                if shell_has_aux {
                    out.push(("aux-surface", self.mounts[aux], aux as u16));
                }
            }
        }
        out
    }

    fn provider_payload(&self, index: usize) -> Result<Option<Value>, String> {
        match index {
            BOARD => {
                let items: Vec<_> = self
                    .board
                    .iter()
                    .map(|id| {
                        let title = self
                            .articles
                            .iter()
                            .find(|a| a.id == *id)
                            .map_or("Article unavailable", |a| a.title.as_str());
                        json!({"id":id,"title":title})
                    })
                    .collect();
                Ok(Some(json!({"items":items})))
            }
            FILES => {
                let files = storage::files(&self.root).map_err(|e| e.to_string())?;
                let storage_report = self.storage_usage().ok();
                Ok(Some(json!({
                    "files": files,
                    "picker": self.picker.as_ref().map(|p| &self.articles[p.article].title),
                    "receipt": self.receipt,
                    "task": self.snapshot,
                    "storage": storage_report,
                })))
            }
            HOME => Ok(Some(self.home.payload())),
            IMAGES => Ok(Some(self.images.payload(&self.root))),
            BOOKS => Ok(Some(
                self.books
                    .payload(&self.root, &self.core.data_dir(&self.subjects[BOOKS])?),
            )),
            VIDEO => Ok(Some(self.videos.payload(&self.root))),
            _ => Ok(None),
        }
    }

    pub fn storage_usage(&self) -> Result<Value, String> {
        let report = self.core.storage_usage()?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    }

    pub fn cleanup_storage(&mut self, scope: &str, app: Option<&str>) -> Result<Value, String> {
        let parsed = match scope {
            "system_caches" | "system" => CleanupScope::SystemCaches,
            "app_caches" | "apps" => CleanupScope::AppCaches {
                app: app.map(str::to_string),
            },
            "all_caches" | "caches" => CleanupScope::AllCaches,
            "retained_app_sandbox" | "retained" => CleanupScope::RetainedAppSandbox {
                app: app
                    .ok_or_else(|| "retained_app_sandbox cleanup requires --app <id>".to_string())?
                    .to_string(),
            },
            other => {
                return Err(format!(
                    "unknown cleanup scope '{other}' (expected system_caches | app_caches | all_caches | retained_app_sandbox)"
                ))
            }
        };
        let receipt = self.core.cleanup_storage(parsed)?;
        serde_json::to_value(receipt).map_err(|e| e.to_string())
    }

    pub fn export_home(&self, dest_dir: &str, paths: Option<&[String]>) -> Result<Value, String> {
        let receipt = self.core.export_home(paths, Path::new(dest_dir))?;
        serde_json::to_value(receipt).map_err(|e| e.to_string())
    }

    pub fn uninstall_app(&mut self, app: &str, level: &str) -> Result<Value, String> {
        let parsed = match level {
            "retain" | "retain_app_data" | "retain-app-data" => UninstallLevel::RetainAppData,
            "delete_app_data" | "delete-app-data" | "delete" => UninstallLevel::DeleteAppData,
            other => {
                return Err(format!(
                    "unknown uninstall level '{other}' (expected retain | delete-app-data)"
                ))
            }
        };
        let receipt = self.core.uninstall_tiered(app, parsed)?;
        serde_json::to_value(receipt).map_err(|e| e.to_string())
    }

    fn publish(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let current_skin = self.skin();
        let shell_state = json!({
            "selected": SELECTED[self.active],
            "rail": current_skin == Skin::rows(),
            "skin": current_skin.as_str(),
            "status": self.status,
        });

        let aux = self.companion();
        let mut sync_apps = vec![self.active];
        if let Some(aux_idx) = aux {
            if aux_idx != self.active {
                sync_apps.push(aux_idx);
            }
        }

        let mut msgs: Vec<(Target, Value)> = Vec::new();
        for &idx in &sync_apps {
            if let Some(payload) = self.provider_payload(idx)? {
                msgs.push((self.targets[idx], json!({"type":"state","value":payload})));
            }
        }
        if msgs.is_empty() {
            self.update(runtime, SHELL, shell_state)?;
        } else if msgs.len() == 1 {
            let (target, payload) = msgs.remove(0);
            let [content, chrome] = runtime.messages([
                (target, &payload),
                (self.shell(), &json!({"type":"state","value":shell_state})),
            ]);
            content?;
            chrome?;
        } else {
            let [(t1, p1), (t2, p2)] = msgs.try_into().unwrap();
            let [c1, c2, chrome] = runtime.messages([
                (t1, &p1),
                (t2, &p2),
                (self.shell(), &json!({"type":"state","value":shell_state})),
            ]);
            c1?;
            c2?;
            chrome?;
        }

        self.compose_scenes(runtime)
    }

    /// Synchronize async mutations without dispatching state messages back to JS.
    #[cfg(feature = "node-compat")]
    pub fn sync_node_scene(&mut self, runtime: &Runtime, target: Target) -> Result<(), String> {
        if !self.targets.contains(&target) {
            return Err("Node target outside workspace".into());
        }
        self.compose_scenes(runtime)
    }

    fn compose_scenes(&mut self, runtime: &Runtime) -> Result<(), String> {
        for idx in [SHELL, READER, BOARD, FILES, HOME, IMAGES, BOOKS, VIDEO] {
            let sc = runtime.scene(self.targets[idx])?.clone();
            self.core
                .presentation()
                .sync_scene(&self.subjects[idx], self.mounts[idx], sc)?;
        }

        let bindings = self.active_bindings();
        let next_rev = self
            .scene
            .revision()
            .checked_add(1)
            .ok_or("revision exhausted")?;
        self.scene = self
            .core
            .presentation()
            .compose(self.mounts[SHELL], &bindings, next_rev)?;
        Ok(())
    }

    fn collect_provider(&self) -> Result<Subject, String> {
        self.core
            .resolve_dependency(&self.subjects[READER], Operation::Collect, 1)
    }

    fn save_provider(&self) -> Result<Subject, String> {
        let board = self.collect_provider()?;
        self.core.resolve_dependency(&board, Operation::Save, 1)
    }

    pub fn dispatch(&mut self, runtime: &mut Runtime, events: &[HostEvent]) -> Result<(), String> {
        let Some(first) = events.first() else {
            return Ok(());
        };
        let bindings = self.active_bindings();
        let expected_rev = self.scene.revision();
        let (_, mount_id, _) = self.core.presentation().route_slot(
            self.mounts[SHELL],
            &bindings,
            first.target_node_id,
            first.scene_revision,
            expected_rev,
            &first.event_type,
        )?;
        let owner = self
            .mounts
            .iter()
            .position(|&m| m == mount_id)
            .ok_or("unmounted target")?;
        let target = self.targets[owner];
        let revision = runtime.scene(target)?.revision();
        let mut local = events.to_vec();
        for event in &mut local {
            if event.scene_revision != expected_rev
                || (event.target_node_id >> 32) as usize != owner
                || !self
                    .scene
                    .has_listener(event.target_node_id, &event.event_type)
            {
                return Err("stale or mixed surface input".into());
            }
            event.target_node_id &= u64::from(u32::MAX);
            event.scene_revision = revision;
        }
        runtime.dispatch(target, &local)?;
        let request = runtime.message(target, &json!({"type":"drain"}))?;
        if !request.is_null() {
            let action: Action = serde_json::from_value(request).map_err(|e| e.to_string())?;
            self.apply(runtime, owner, action)?;
        }
        self.publish(runtime)
    }

    fn change_board(&mut self, next: Vec<String>) -> Result<(), String> {
        let data = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        let state_dir = self.core.data_dir(&self.subjects[BOARD])?;
        storage::write_private(&state_dir.join("board.json"), &data).map_err(|e| e.to_string())?;
        self.board = next;
        Ok(())
    }

    fn switch_skin_with_probe(
        &mut self,
        runtime: &mut Runtime,
        next_skin: Skin,
    ) -> Result<(), String> {
        let current_skin = self.skin();
        if current_skin == next_skin {
            return Ok(());
        }
        let want_app = if next_skin == Skin::deck() && self.shell_bundles.contains_key("shell-deck")
        {
            "shell-deck"
        } else {
            "shell"
        };
        if want_app != self.active_shell_app {
            let bundle = self
                .shell_bundles
                .get(want_app)
                .cloned()
                .ok_or_else(|| format!("skin bundle '{want_app}' unavailable"))?;
            let cand_target = probe_shell(&mut self.core, runtime, want_app, bundle)?;
            let cand_probe = (|| -> Result<(Subject, MountId), String> {
                let payload = json!({
                    "type": "state",
                    "value": {
                        "selected": SELECTED[self.active],
                        "rail": next_skin == Skin::rows(),
                        "skin": next_skin.as_str(),
                        "status": self.status,
                    }
                });
                runtime.message(cand_target, &payload)?;
                let cand_scene = runtime.scene(cand_target)?.clone();
                if cand_scene.find_by_public_id("app-surface").is_none()
                    || (next_skin == Skin::deck()
                        && cand_scene.find_by_public_id("aux-surface").is_none())
                {
                    return Err(format!("skin '{want_app}' failed surface contract probe"));
                }
                self.core.close(&self.active_shell_app);
                let cand_sub = activate_core_app(
                    &mut self.core,
                    want_app,
                    &format!("{want_app}:foundation"),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )?;
                self.core
                    .presentation()
                    .switch_skin(&cand_sub, next_skin.clone(), |_| Ok(()))?;
                let home = self.core.presentation().mount_home(&cand_sub, cand_scene)?;
                Ok((cand_sub, home))
            })();
            match cand_probe {
                Ok((cand_sub, home_mount)) => {
                    let old_target = std::mem::replace(&mut self.targets[SHELL], cand_target);
                    let _ = runtime.close(old_target);
                    self.subjects[SHELL] = cand_sub;
                    self.mounts[SHELL] = home_mount;
                    self.active_shell_app = want_app.to_string();
                    self.status = format!("Skin · {}", next_skin.as_str());
                    Ok(())
                }
                Err(err) => {
                    let _ = runtime.close(cand_target);
                    Err(err)
                }
            }
        } else {
            let shell_sub = self.subjects[SHELL].clone();
            let home_mount = self.mounts[SHELL];
            let home_scene = runtime.scene(self.targets[SHELL])?.clone();
            self.core.presentation().switch_skin(
                &shell_sub,
                next_skin.clone(),
                |candidate_skin| {
                    if candidate_skin.as_str() == "bad" {
                        return Err("skin probe rejected".into());
                    }
                    if home_scene.find_by_public_id("app-surface").is_none() {
                        return Err("shell missing app-surface".into());
                    }
                    Ok(())
                },
            )?;
            let next_home = self
                .core
                .presentation()
                .mount_home(&shell_sub, home_scene)?;
            self.mounts[SHELL] = next_home;
            let _ = home_mount;
            self.status = format!("Skin · {}", next_skin.as_str());
            Ok(())
        }
    }

    fn apply(&mut self, runtime: &mut Runtime, owner: usize, action: Action) -> Result<(), String> {
        use Action::*;
        match (owner, action) {
            (SHELL, SwitchSkin { skin }) => {
                let target_skin = match skin {
                    Some(raw) => Skin::new(raw)?,
                    None => {
                        if self.skin() == Skin::rows() {
                            Skin::columns()
                        } else {
                            Skin::rows()
                        }
                    }
                };
                self.switch_skin_with_probe(runtime, target_skin)?;
            }
            (SHELL, nav @ (Reader | Board | Files | Home | Images | Books | Video)) => {
                if self.picker.is_some() {
                    self.cancel();
                }
                self.active = match nav {
                    Reader => READER,
                    Board => BOARD,
                    Files => FILES,
                    Home => HOME,
                    Images => IMAGES,
                    Books => BOOKS,
                    Video => VIDEO,
                    _ => READER,
                };
            }
            (READER, Collect { id }) => {
                let index = self
                    .articles
                    .iter()
                    .position(|a| a.id == id)
                    .ok_or("operation denied for this provider or task state")?;
                let board_provider = self.collect_provider()?;
                let lease = self.core.exchange().collect(
                    &self.subjects[READER],
                    &board_provider,
                    &self.resources[index],
                    std::time::Duration::from_secs(300),
                )?;
                self.core.exchange().release(&lease);
                let mut next = self.board.clone();
                next.retain(|k| k != &id);
                next.insert(0, id);
                self.change_board(next)?;
                self.status = "Added to board".into();
                if self.skin() != Skin::deck() {
                    self.active = BOARD;
                }
            }
            (BOARD, Remove { id }) if self.board.contains(&id) => {
                self.change_board(self.board.iter().filter(|k| **k != id).cloned().collect())?;
                self.status = "Removed from board".into();
            }
            (BOARD, SaveAs { id }) if self.board.contains(&id) && self.saving() => {
                self.active = FILES;
                self.status = "Save already in progress".into();
            }
            (BOARD, SaveAs { id }) if self.board.contains(&id) => {
                let Some(index) = self.articles.iter().position(|a| a.id == id) else {
                    self.status = "Source changed or missing. Reopen the article in Reader.".into();
                    return Ok(());
                };
                let board_provider = self.collect_provider()?;
                let files_provider = self.save_provider()?;
                let lease = self.core.exchange().collect(
                    &self.subjects[READER],
                    &board_provider,
                    &self.resources[index],
                    std::time::Duration::from_secs(300),
                )?;
                let req = self
                    .core
                    .exchange()
                    .delegate_save(&self.subjects[READER], &lease, &files_provider)
                    .and_then(|()| {
                        self.core
                            .exchange()
                            .request_save(&board_provider, &files_provider, &lease)
                    });
                match req {
                    Ok(request) => {
                        self.picker = Some(Picker {
                            article: index,
                            lease,
                            request,
                        });
                        self.receipt = None;
                        self.snapshot = None;
                        self.active = FILES;
                        self.status = "Choose a destination".into();
                    }
                    Err(err) => {
                        self.core.exchange().release(&lease);
                        return Err(err);
                    }
                }
            }
            (FILES, Cancel) if self.picker.is_some() => {
                self.cancel();
                self.active = BOARD;
            }
            (FILES, Stop { id }) => {
                let Some((ref active_id, _)) = self.active_task else {
                    return Err("no save task".into());
                };
                let requested = id.as_str().unwrap_or("");
                if requested != active_id.as_str() {
                    return Err("stale save task".into());
                }
                let files_sub = self.save_provider()?;
                if self.core.tasks().cancel(&files_sub, active_id)? {
                    self.status = "Cancelling…".into();
                }
                let snap = self.core.tasks().snapshot(&files_sub, active_id)?;
                self.last_task_rev = snap.revision;
                self.snapshot = Some(task_to_json(&snap));
            }
            (FILES, choice @ (Documents | Archive)) if !self.saving() => {
                let picker = self.picker.take().ok_or("no save request")?;
                let files_provider = self.save_provider()?;
                let result = self
                    .core
                    .exchange()
                    .accept_save(&files_provider, picker.request);
                self.core.exchange().release(&picker.lease);
                let data = match result {
                    Ok(bytes) => bytes,
                    Err(reason) => {
                        self.receipt = Some(Receipt::Failed { reason });
                        self.status = "Save access expired or revoked".into();
                        return Ok(());
                    }
                };
                let folder = if matches!(choice, Documents) {
                    Folder::Documents
                } else {
                    Folder::Archive
                };
                let dir = match folder.directory(&self.root) {
                    Ok(dir) => dir,
                    Err(error) => {
                        self.receipt = Some(Receipt::Failed {
                            reason: error.to_string(),
                        });
                        self.status = "Save failed".into();
                        return Ok(());
                    }
                };
                let file_name = format!("article-{}.txt", &sha256_hex(&data)[..16]);
                let expected_sha = sha256_hex(&data);
                let rel_file = format!("{}/{file_name}", folder.name());
                let board_sub = self.collect_provider()?;
                let files_sub = self.save_provider()?;
                let task_id = match self
                    .core
                    .tasks()
                    .save(&board_sub, &files_sub, &dir, &file_name, data)
                {
                    Ok(id) => id,
                    Err(reason) => {
                        self.receipt = Some(Receipt::Failed { reason });
                        self.status = "Save failed".into();
                        return Ok(());
                    }
                };
                let files_state_dir = self.core.data_dir(&self.subjects[FILES])?;
                write_last_save(
                    &files_state_dir,
                    &LastSave {
                        file: rel_file.clone(),
                        sha256: expected_sha,
                        result: None,
                    },
                )?;
                let snap = self.core.tasks().snapshot(&files_sub, &task_id)?;
                self.last_task_rev = snap.revision;
                self.snapshot = Some(task_to_json(&snap));
                self.active_task = Some((task_id, rel_file));
                self.status = "Saving…".into();
            }
            (HOME, HomeAdd { provider }) => {
                let dir = self.core.data_dir(&self.subjects[HOME])?;
                self.home.add(&dir, &provider)?;
                self.status = format!("Home · {}", self.home.status);
            }
            (HOME, HomeEdit { edit, id }) => {
                let dir = self.core.data_dir(&self.subjects[HOME])?;
                self.home.edit(&dir, &edit, id)?;
                self.status = format!("Home · {}", self.home.status);
            }
            (HOME, HomeReset) => {
                let dir = self.core.data_dir(&self.subjects[HOME])?;
                self.home.reset(&dir)?;
                self.status = format!("Home · {}", self.home.status);
            }
            (IMAGES, ImagesImport { path }) => {
                let business = self.core.data_dir(&self.subjects[IMAGES])?;
                let cache = self.core.app_cache_dir("images")?;
                let root = self.root.clone();
                self.images.import(&business, &cache, &root, &path)?;
                self.status = format!("Images · {}", self.images.status);
            }
            (IMAGES, ImagesSelect { id }) => {
                let business = self.core.data_dir(&self.subjects[IMAGES])?;
                self.images.select(&business, &id)?;
                self.status = format!("Images · {}", self.images.status);
            }
            (IMAGES, ImagesEdit { id, edit }) => {
                let business = self.core.data_dir(&self.subjects[IMAGES])?;
                let cache = self.core.app_cache_dir("images")?;
                self.images.edit(&business, &cache, &id, &edit)?;
                self.status = format!("Images · {}", self.images.status);
            }
            (IMAGES, ImagesTag { id, tag }) => {
                let business = self.core.data_dir(&self.subjects[IMAGES])?;
                self.images.tag(&business, &id, &tag)?;
                self.status = format!("Images · {}", self.images.status);
            }
            (IMAGES, ImagesExport { id }) => {
                let business = self.core.data_dir(&self.subjects[IMAGES])?;
                self.images.export(&self.core, &business, &id)?;
                self.status = format!("Images · {}", self.images.status);
            }
            (IMAGES, ImagesRemove { id }) => {
                let business = self.core.data_dir(&self.subjects[IMAGES])?;
                self.images.remove(&business, &id)?;
                self.status = format!("Images · {}", self.images.status);
            }
            (BOOKS, BooksImport { path }) => {
                let business = self.core.data_dir(&self.subjects[BOOKS])?;
                let root = self.root.clone();
                self.books.import(&business, &root, &path)?;
                self.status = format!("Books · {}", self.books.status);
            }
            (BOOKS, BooksSelect { id }) => {
                let business = self.core.data_dir(&self.subjects[BOOKS])?;
                self.books.select(&business, &id)?;
                self.status = format!("Books · {}", self.books.status);
            }
            (BOOKS, BooksPage { delta }) => {
                let business = self.core.data_dir(&self.subjects[BOOKS])?;
                self.books.page(&business, delta)?;
                self.status = format!("Books · {}", self.books.status);
            }
            (BOOKS, BooksBookmark) => {
                let business = self.core.data_dir(&self.subjects[BOOKS])?;
                self.books.bookmark(&business)?;
                self.status = format!("Books · {}", self.books.status);
            }
            (BOOKS, BooksExcerpt) => {
                let business = self.core.data_dir(&self.subjects[BOOKS])?;
                self.books.excerpt(&business)?;
                self.status = format!("Books · {}", self.books.status);
            }
            (BOOKS, BooksExport { index }) => {
                let business = self.core.data_dir(&self.subjects[BOOKS])?;
                self.books.export(&self.core, &business, index)?;
                self.status = format!("Books · {}", self.books.status);
            }
            (BOOKS, BooksRemove { id }) => {
                let business = self.core.data_dir(&self.subjects[BOOKS])?;
                self.books.remove(&business, &id)?;
                self.status = format!("Books · {}", self.books.status);
            }
            (VIDEO, VideoImport { path }) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                let root = self.root.clone();
                self.videos.import(&business, &root, &path)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoSelect { id }) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                self.videos.select(&business, &id)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoPlay) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                let root = self.root.clone();
                self.videos.play(&business, &root)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoPause) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                let root = self.root.clone();
                self.videos.pause(&business, &root)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoSeek { position }) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                let root = self.root.clone();
                self.videos.seek(&business, &root, position)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoNext) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                self.videos.step(&business, 1)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoPrevious) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                self.videos.step(&business, -1)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoSubtitle { text }) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                self.videos.subtitle(&business, &text)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (VIDEO, VideoRemove { id }) => {
                let business = self.core.data_dir(&self.subjects[VIDEO])?;
                self.videos.remove(&business, &id)?;
                self.status = format!("Video · {}", self.videos.status);
            }
            (FILES, CleanupCaches) if !self.saving() => {
                let receipt = self.core.cleanup_storage(CleanupScope::AllCaches)?;
                self.status = format!(
                    "Cleaned {} B caches · Home preserved",
                    receipt.reclaimed_bytes
                );
            }
            _ => return Err("operation denied for this provider or task state".into()),
        }
        Ok(())
    }

    fn cancel(&mut self) {
        if let Some(picker) = self.picker.take() {
            self.core.exchange().release(&picker.lease);
        }
        self.receipt = Some(Receipt::Cancelled);
        self.status = "Save cancelled".into();
    }

    pub fn poll(&mut self, runtime: &mut Runtime) -> Result<bool, String> {
        let Some((ref task_id, _)) = self.active_task else {
            return Ok(false);
        };
        let files_provider = self.save_provider()?;
        let snap = self.core.tasks().snapshot(&files_provider, task_id)?;
        if !snap.is_terminal() {
            if snap.revision == self.last_task_rev {
                return Ok(false);
            }
            self.last_task_rev = snap.revision;
            self.snapshot = Some(task_to_json(&snap));
            if self.active != FILES && self.companion() != Some(FILES) {
                return Ok(false);
            }
            self.publish(runtime)?;
            return Ok(true);
        }
        let (_, rel_file) = self.active_task.take().unwrap();
        self.last_task_rev = snap.revision;
        self.snapshot = Some(task_to_json(&snap));
        let receipt = receipt_from_status(&rel_file, &snap.status).unwrap_or(Receipt::Unknown);
        let files_state_dir = self.core.data_dir(&self.subjects[FILES])?;
        match &receipt {
            Receipt::Cancelled => remove_last_save(&files_state_dir)?,
            Receipt::Saved { file, sha256, .. } => {
                write_last_save(
                    &files_state_dir,
                    &LastSave {
                        file: file.clone(),
                        sha256: sha256.clone(),
                        result: Some(receipt.clone()),
                    },
                )?;
            }
            Receipt::Conflict { .. }
            | Receipt::Unknown
            | Receipt::Failed { .. }
            | Receipt::Recovered { .. } => {
                let state_file = files_state_dir.join("last-save.json");
                if let Some(mut existing) = read_private::<Option<LastSave>>(&state_file)? {
                    existing.result = Some(receipt.clone());
                    write_last_save(&files_state_dir, &existing)?;
                }
            }
        }
        self.status = match &receipt {
            Receipt::Saved { file, .. } => format!("Saved · {file}"),
            Receipt::Conflict { .. } => "Already exists. Existing file unchanged.".into(),
            Receipt::Failed { .. } => "Save failed".into(),
            Receipt::Cancelled => "Save cancelled".into(),
            _ => "Save result unknown. Check Files.".into(),
        };
        self.receipt = Some(receipt);
        self.publish(runtime)?;
        Ok(true)
    }
}

#[cfg(test)]
mod permissions;
