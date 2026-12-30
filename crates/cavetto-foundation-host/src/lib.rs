//! Spec: docs/specs/runtime-and-core.md, docs/product/features/FTR-ECO-003-article-save.md (CON-FOUNDATION-SLICE, CON-CORE-IDENTITY, CTR-APP-ECOSYSTEM-ARCH)
//! Unified Foundation Host orchestrating multi-app isolation, inter-app Exchange,
//! Replaceable Shell/Skin Presentation (multi-root surfaces), Package identity, and
//! Export Tasks directly through `cavetto_core::Core`.

use cavetto_core::{
    exchange::{Lease, Operation, ResourceRef, SaveRequest},
    package::{Dependency, Feature, Manifest, Phase, Requirement},
    presentation::{MountId, Skin},
    storage::{AppStorageLease, CleanupScope, StorageSpaces, UninstallLevel},
    tasks::{Status, TaskId},
    Core, Subject,
};
#[cfg(target_os = "android")]
mod android_camera;
#[cfg(target_os = "android")]
mod android_document;
mod feed;
mod generation;
mod library;
#[cfg(target_os = "linux")]
mod files_preview;
#[cfg(target_os = "linux")]
pub use files_preview::HomeTextRequest;
mod provider_access;
mod provider_storage;
mod books_upgrade;
mod board_documents;
mod board_editor;
pub use books_upgrade::BooksUpdateRequest;
#[cfg(test)]
mod book_search_tests;
mod providers;
mod reading;
#[cfg(target_os = "linux")]
mod remote;
#[cfg(target_os = "linux")]
pub use remote::RemoteRequest;
mod save;
pub mod save_mounts;
mod storage;
mod workspace;
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiHostState, UiMediaStream},
    Scene,
};
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use generation::{close_targets, Applications, MediaState, Mounted, Restore, Staged};
pub use feed::{FeedRequest, ResourceEvent};
#[cfg(any(target_os = "ios", test))]
pub use feed::ReaderPoll;
pub use provider_access::ProviderAccessRequest;
use providers::{BooksState, HomeState, ImagesState, VideosState};
use reading::{reader_article, BoardState, Position};
use save::{queue_save_with_storage, receipt_from_status, reconcile_startup_receipt};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use storage::{Article, Folder, Receipt};
pub use workspace::{DesktopContext, DesktopRequest, InstalledAccess, InstalledSummary, RegisteredSave};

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

/// The raw byte limit applies before decoding either a native or a Web selection.
pub const WEB_FEED_LIMIT: usize = storage::LIMIT as usize;

/// Parse a document explicitly selected in Web Preview. Never include the
/// original document or its filename in diagnostics sent back to the page.
pub fn web_feed_bytes(xml: &[u8]) -> Result<Value, String> {
    web_records(storage::parse_selected_feed(xml)?)
}

/// Supply the same bounded input to a browser preview. Only the coordinator
/// receives the bytes to save. The Reader sees the pages and opaque IDs.
pub fn web_feed(path: &Path) -> Result<Value, String> {
    web_records(storage::read_feed(path)?)
}

fn web_records(articles: Vec<Article>) -> Result<Value, String> {
    let mut records = Vec::new();
    for article in articles {
        let reader = reader_article(&article);
        let text = String::from_utf8(article.bytes).map_err(|e| e.to_string())?;
        records.push(json!({"reader":reader,"text":text}));
    }
    Ok(Value::Array(records))
}

pub struct Sources {
    // Only a host boot using its default feed owns the saved reading list.
    // Explicit sources and signed previews are isolated.
    default_feed: bool,
    bundles: Vec<Bundle>,
    skins: BTreeMap<String, Bundle>,
    articles: Vec<Article>,
}

impl Sources {
    /// Capture the trusted launch selection before accepting any reloads.
    #[cfg(feature = "node-compat")]
    pub fn node_artifacts(&self) -> impl Iterator<Item = &str> {
        self.bundles.iter().chain(self.skins.values())
            .filter(|bundle| bundle.requires_node())
            .map(Bundle::artifact_id)
    }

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
            default_feed: false,
            bundles,
            skins: BTreeMap::new(),
            articles: storage::parse_feed(&text(feed)?)?,
        })
    }

    /// Open the saved reading list from the Android host's bundled welcome feed.
    #[cfg(any(target_os = "android", test))]
    pub fn from_android_default_feed(
        packages: [(&[u8], &[u8]); 8],
    ) -> Result<Self, String> {
        let mut sources = Self::from_embedded(
            packages,
            include_bytes!("../../../apps/foundation/welcome.xml"),
        )?;
        sources.default_feed = true;
        Ok(sources)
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
        Self::bundled_release(packages, extra_skins, Some(feed))
    }

    /// Assemble trusted release sources and optional skins without reopening
    /// mutable script files. With no user feed, use the bundled welcome feed.
    ///
    /// # Errors
    /// Rejects missing roles, invalid release manifests, or unreadable feeds.
    pub fn bundled_release(
        packages: Vec<(&str, String)>,
        extra_skins: Vec<(&str, &str, String)>,
        feed: Option<&Path>,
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
            default_feed: feed.is_none(),
            bundles,
            skins,
            articles: match feed {
                Some(path) => storage::read_feed(path)?,
                None => storage::parse_feed(include_str!("../../../apps/foundation/welcome.xml"))?,
            },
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
            default_feed: false,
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
    Workspace {
        section: workspace::Section,
    },
    Appearance {
        theme: workspace::Theme,
    },
    StoreViewPreferences { expected: Value, value: String },
    FollowActivityTask {
        id: String,
        revision: u64,
    },
    OpenWorkspaceApp {
        app: String,
    },
    ManageApps {},
    ReviewInstalledAccess {
        id: String,
        capability: String,
    },
    ProviderAccess {
        capability: provider_access::Link,
        change: provider_access::Change,
    },
    DismissProviderAccess {},
    #[cfg(target_os = "linux")]
    WebdavAccess { id: String },
    #[cfg(target_os = "linux")]
    RemoteConfirm { id: String },
    #[cfg(target_os = "linux")]
    RemoteDismiss { id: String },
    #[cfg(target_os = "linux")]
    SaveRemote { id: String },
    #[cfg(target_os = "linux")]
    CheckRemote { id: String },
    #[cfg(target_os = "linux")]
    PreviewHomeExport { id: String },
    #[cfg(target_os = "linux")]
    CloseHomePreview {},
    #[cfg(target_os = "linux")]
    ShareHomeExport { id: String },
    #[cfg(target_os = "linux")]
    SetFilesBoardSharing { generation: u64 },
    #[cfg(target_os = "linux")]
    OpenSharedText { id: String },
    #[cfg(target_os = "linux")]
    ReviewSharedTextRemoval { id: String, epoch: String },
    #[cfg(target_os = "linux")]
    ConfirmSharedTextRemoval { id: String, token: String },
    #[cfg(target_os = "linux")]
    CancelSharedTextRemoval { id: String, token: String },
    #[cfg(target_os = "linux")]
    HomeConfirm { id: String },
    #[cfg(target_os = "linux")]
    HomeDismiss { id: String },
    LaunchInstalled {
        id: String,
    },
    InstallBundled {
        app: String,
    },
    EnableBundled {
        app: String,
    },
    RetryBundled {
        app: String,
    },
    SwitchSkin {
        #[serde(default)]
        skin: Option<String>,
    },
    OpenFeed {},
    OpenOpml {},
    ConfirmOpml { token:String, catalog:Value },
    #[cfg(target_os = "linux")]
    RemoveOpml { token: String, index: usize },
    CancelOpml {},
    ExportOpml { name:String },
    ReviewSubscription {
        #[serde(rename = "sourceId")]
        source_id: String,
    },
    ReviewSubscriptionSite {
        #[serde(rename = "sourceId")]
        source_id: String,
        allow: bool,
    },
    ConfirmSubscription {
        #[serde(rename = "sourceId")]
        source_id: String,
        #[serde(rename = "reviewId")]
        review_id: String,
    },
    RefreshSubscription {
        #[serde(rename = "sourceId")]
        source_id: String,
    },
    CancelSubscriptionRefresh {
        #[serde(rename = "sourceId")]
        source_id: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    RevokeSubscription {
        #[serde(rename = "sourceId")]
        source_id: String,
    },
    ReviewFeedUpdate {},
    ConfirmFeedUpdate {},
    ReviewSubscriptionUpdate {},
    ConfirmSubscriptionUpdate {},
    CancelFeedUpdate {},
    ReadProgress {
        id: String,
        page: usize,
    },
    TitleAnchor {
        id: String,
    },
    ReadCollected {
        id: String,
    },
    RetryBoard,
    BoardWindow { intent: Value },
    BoardOpenEdit { id: String, grant: String },
    BoardSaveEdit {
        id: String,
        grant: String,
        session: String,
        revision: Option<String>,
        request: u64,
        text: String,
    },
    BoardReadExcerpt {id:String, offset:usize},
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
    ImportFiles {},
    OpenHomeFolder {},
    CancelImport {},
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
    #[cfg(target_os = "android")]
    ImagesCapture {},
    #[cfg(target_os = "android")]
    ReviewImagesCameraUpdate {},
    #[cfg(target_os = "android")]
    ConfirmImagesCameraUpdate {},
    #[cfg(target_os = "android")]
    CancelImagesCameraUpdate {},
    ImagesImport {
        path: String,
    },
    #[cfg(not(target_os = "linux"))]
    ImagesSelect {
        id: String,
    },
    #[cfg(target_os = "linux")]
    ImagesSelect {
        #[serde(deserialize_with = "Option::<String>::deserialize")]
        id: Option<String>,
        #[serde(rename = "selectionGeneration")]
        generation: Option<u64>,
    },
    #[cfg(target_os = "linux")]
    ImagesShareItem {
        #[serde(rename = "selectionId")]
        selection: String,
        #[serde(rename = "selectionGeneration")]
        generation: u64,
    },
    #[cfg(target_os = "linux")]
    ImagesConfirmShare {
        #[serde(rename = "selectionId")]
        selection: String,
        #[serde(rename = "selectionGeneration")]
        generation: u64,
        #[serde(rename = "requestId")]
        request: String,
    },
    #[cfg(target_os = "linux")]
    ImagesCancelShare {
        #[serde(rename = "selectionId")]
        selection: String,
        #[serde(rename = "selectionGeneration")]
        generation: u64,
        #[serde(rename = "requestId")]
        request: String,
    },
    #[cfg(target_os = "linux")]
    ImagesOpenShared { id: String },
    #[cfg(target_os = "linux")]
    BoardOpenSnapshot { kind: String, id: String },
    #[cfg(target_os = "linux")]
    BoardCloseSnapshot {},
    #[cfg(target_os = "linux")]
    ReviewBoardItemRemoval { kind: String, id: String, epoch: String },
    #[cfg(target_os = "linux")]
    ConfirmBoardItemRemoval { kind: String, id: String, token: String },
    #[cfg(target_os = "linux")]
    CancelBoardItemRemoval { kind: String, id: String, token: String },
    ImagesEdit {
        id: String,
        edit: String,
    },
    ImagesTag {
        id: String,
        tag: String,
    },
    ImagesAddTag {
        id: String,
        tag: String,
    },
    #[cfg(target_os = "linux")]
    ImagesCollection {
        id: String,
        collection: String,
        member: bool,
    },
    ImagesExport {
        id: String,
        #[cfg(target_os = "linux")]
        #[serde(default)]
        copy: bool,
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
    ReviewBooksUpdate {},
    ConfirmBooksUpdate {},
    CancelBooksUpdate {},
    BooksSearch { id: String, revision: String, token: u64, query: String },
    BooksCancelSearch,
    BooksLocate { id: String, revision: String, position: usize },
    BooksAnnotation { id: String, revision: String, position: usize, expected: Value, value: Value },
    BooksBookmark {
        id: String,
        position: usize,
        bookmarks: Vec<usize>,
    },
    BooksExcerpt {
        revision: String,
        position: usize,
        index: usize,
    },
    BooksCollect {index:usize, key:String},
    #[cfg(target_os = "linux")]
    BooksRemoveExcerpt { index: usize, key: String, epoch: String },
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
    VideoSubtitleFile {
        path: String,
    },
    VideoSubtitle {
        text: String,
    },
    VideoSubtitleClear,
    VideoRemove {
        id: String,
    },
}

impl Action {
    // Only an action owned by the mounted provider may change its feedback.
    // File paths, decoder diagnostics and private storage errors must stay
    // out of both the shell and the provider state sent to JS.
    fn user_error(&self, owner: usize, workspace: &mut Workspace) -> Option<&'static str> {
        use Action::*;
        match (owner, self) {
            (SHELL, RetryBundled { .. }) => {
                Some("Cannot open this app. Check its saved data and file access.")
            }
            (SHELL, InstallBundled { .. } | EnableBundled { .. }) => {
                Some("App unavailable. Check installation status and free space.")
            }
            // A stale or forged reference must not change the visible
            // revision. Only an admitted business operation gets feedback.
            (READER, Collect { id }) if reading::article_index(&workspace.articles, id).is_some() => {
                if workspace.provider_allowed(provider_access::Link::Collect) {
                    Some("Cannot update the board. Check file access and available space.")
                } else {
                    Some("Article sharing is off. Review access in Apps.")
                }
            }
            (BOARD, SaveAs { id })
                if workspace.board.as_slice().contains(id)
                    && (!workspace.provider_allowed(if id.starts_with("excerpt:") {provider_access::Link::BooksCollect} else {provider_access::Link::Collect})
                        || !workspace.provider_allowed(provider_access::Link::Save)) =>
            {
                Some("Save access is off. Review connections in Apps.")
            }
            (BOARD, SaveAs {id}) if workspace.board.excerpt(id).is_some() => {
                Some("Could not prepare this excerpt. Check Books and Files access. Saved data is unchanged.")
            }
            (BOARD, Remove { id }) if workspace.board.as_slice().contains(id) => {
                Some("Cannot update the board. Check file access and available space.")
            }
            (HOME, HomeAdd { .. } | HomeEdit { .. } | HomeReset) => {
                Some("Home could not save this layout. Check available space.")
            }
            #[cfg(target_os = "android")]
            (IMAGES, ImagesCapture {}) => Some("Camera unavailable. Check camera access for Images."),
            (IMAGES, ImagesImport { .. } | ImagesSelect { .. }) => {
                Some("Cannot open this image. Check its format and file access.")
            }
            (IMAGES, ImagesTag { .. } | ImagesAddTag { .. }) => {
                Some("Could not save tags. Your draft is kept. Retry when storage is available.")
            }
            #[cfg(target_os = "linux")]
            (IMAGES, ImagesCollection { .. }) => {
                Some("Could not save collections. Reload the workspace if the library changed, then retry.")
            }
            (IMAGES, ImagesEdit { .. } | ImagesRemove { .. }) => {
                Some("Cannot update this image. Check the selection and free space.")
            }
            (IMAGES, ImagesExport { .. }) | (BOOKS, BooksExport { .. }) => {
                Some("Export failed. Check file access and available space.")
            }
            #[cfg(target_os = "linux")]
            (BOOKS, BooksRemoveExcerpt { .. }) => Some("Could not confirm removal. Reopen Books and check the selected excerpt."),
            (BOOKS, BooksCollect { .. }) => Some("Cannot add this excerpt. Check Books to Board sharing and saved data."),
            (BOOKS, BooksImport { .. } | BooksSelect { .. }) => {
                Some("Cannot open this book. Check its format and file access.")
            }
            (BOOKS, StoreViewPreferences { .. }) => {
                Some("Could not confirm view settings. Check the current settings and retry.")
            }
            (
                BOOKS,
                BooksPage { .. } | BooksSearch { .. } | BooksCancelSearch | BooksLocate { .. }
                    | BooksAnnotation { .. } | BooksBookmark { .. } | BooksExcerpt { .. } | BooksRemove { .. },
            ) => {
                Some("Cannot update this book. Check the selection and free space.")
            }
            (VIDEO, VideoPlay) => {
                Some("Cannot play this video. Check the format and local media player.")
            }
            (VIDEO, VideoSubtitle { .. } | VideoSubtitleFile { .. }) => {
                Some("Cannot load captions. Select a UTF-8 SRT or WebVTT file.")
            }
            (
                VIDEO,
                VideoImport { .. }
                | VideoSelect { .. }
                | VideoPause
                | VideoSeek { .. }
                | VideoNext
                | VideoPrevious
                | VideoSubtitleClear
                | VideoRemove { .. },
            ) => Some("Cannot update this video. Check the selection and file access."),
            _ => None,
        }
    }
}

// Only carry a display label from the accepted Board selection. The Host
// retains the article identity and original title for the actual transfer.
fn board_article_label<'a>(view: &'a Value, id: &str, title: &str) -> Option<&'a str> {
    let selected = &view["selected"];
    if view["accepted"] != true
        || selected["kind"] != "article"
        || selected["id"] != id
        || selected["canRead"] != true
        || selected["canSave"] != true
    {
        return None;
    }
    let label = selected["title"].as_str()?;
    let marker = label.strip_suffix(title)?.strip_suffix(" · ")?;
    let prefix = match marker.split_once(" #") {
        Some((prefix, rank)) => {
            let number = rank.parse::<u8>().ok()?;
            if prefix.len() != 24 || !(1..=64).contains(&number) || number.to_string() != rank {
                return None;
            }
            prefix
        }
        None => marker,
    };
    ((16..=24).contains(&prefix.len()) && id.starts_with(prefix)).then_some(label)
}

// A picker is an outstanding offer to one Files generation. No article
// bytes cross to Files until the user confirms and Core rechecks the lease.
struct Picker {
    reference: String,
    title: String,
    link: provider_access::Link,
    source_storage: Option<(Subject, AppStorageLease)>,
    offer: Option<(Subject, ResourceRef)>,
    lease: Lease,
    request: SaveRequest,
    storage: AppStorageLease,
}

// The trusted host fixes the application role and declarations. Neither a
// bundle nor its JS may select a sandbox path or grant itself capabilities.
fn bundled_manifest(app: &str) -> Result<Manifest, String> {
    let mut manifest = Manifest::new(app, "cavetto", 1, 1);
    let collect = Feature::new(Operation::Collect, 1);
    let save = Feature::new(Operation::Save, 1);
    let board = || {
        Dependency::new(
            "staging-board",
            collect,
            Requirement::Optional,
            Phase::OnDemand,
        )
    };
    let files = || Dependency::new("file-manager", save, Requirement::Optional, Phase::OnDemand);
    match app {
        "shell" => manifest.dependencies = vec![board(), files()],
        "shell-deck" => {}
        "feed-reader" => {
            manifest.dependencies = vec![board()];
            manifest.version = 2;
            manifest.capabilities = vec!["file.picker".into()];
        }
        "staging-board" => {
            manifest.provides = vec![collect];
            manifest.dependencies = vec![files()];
            manifest.capabilities = vec!["storage.app".into()];
        }
        "file-manager" => {
            manifest.provides = vec![save];
            manifest.capabilities = vec!["file.picker".into()];
        }
        "home" | "video" => manifest.capabilities = vec!["storage.app".into()],
        "images" | "books" => {
            manifest.dependencies = if app == "books" { vec![board(), files()] } else { vec![files()] };
            if app == "books" { manifest.version = 2; }
            manifest.capabilities = vec!["storage.app".into(), "file.picker".into()];
            #[cfg(target_os = "android")]
            if app == "images" {
                manifest.version = 2;
                manifest.capabilities.push("media.camera".into());
            }
        }
        _ => return Err("unknown bundled application".into()),
    }
    Ok(manifest)
}

fn install_bundled(core: &mut Core, app: &str) -> Result<(), String> {
    let manifest = bundled_manifest(app)?;
    let package = manifest.pack(format!("{app}:{app}:foundation").as_bytes())?;
    core.import_package(&package, &sha256_hex(&package))
        .map(|_| ())
}

fn start_vm(
    core: &mut Core,
    runtime: &mut Runtime,
    app: &str,
    bundle: Bundle,
) -> Result<Target, String> {
    launch_vm(runtime, bundle, bundled_sandbox(core, app)?)
}

fn bundled_sandbox(core: &mut Core, app: &str) -> Result<PathBuf, String> {
    // Import only on a genuine first launch. A tombstone or unreadable record
    // cannot authorize a fresh installation or reset an existing identity.
    match core
        .install_status(app)
        .map_err(|error| error.to_string())?
    {
        None => install_bundled(core, app)?,
        Some(status) if !status.enabled || status.publisher != "cavetto" => {
            return Err(format!("bundled application {app} unavailable"));
        }
        Some(_) => {}
    }
    core.app_sandbox_dir(app)
}

fn launch_vm(runtime: &mut Runtime, bundle: Bundle, sandbox: PathBuf) -> Result<Target, String> {
    let target = runtime.activate_in_sandbox(bundle, &[], sandbox)?;
    // A script can exit after publishing a valid final scene. Only live
    // providers may be mounted, including optional restores and skin probes.
    if let Err(error) = runtime.subject(target) {
        runtime.close(target)?;
        return Err(error);
    }
    Ok(target)
}

fn activate_core_app(core: &mut Core, app: &str) -> Result<Subject, String> {
    core.activate(app, |release| {
        if release.publisher != "cavetto" {
            return Err(format!("invalid publisher for {app}"));
        }
        Ok(())
    })
}

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AndroidImagesCameraIntent { Review, Confirm, Cancel }

/// Opaque one-shot request created from the current Images surface and consumed
/// only after the host has checked that the click came from native input.
#[cfg(any(target_os = "android", test))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AndroidImagesCameraUpdateRequest {
    intent: AndroidImagesCameraIntent,
    caller: Subject,
    revision: u64,
}

#[cfg(any(target_os = "android", test))]
impl AndroidImagesCameraUpdateRequest {
    fn matches(&self, revision: u64, subject: Option<&Subject>) -> bool {
        self.revision == revision && self.caller.is_live() && subject == Some(&self.caller)
    }
}

// Android's built-in Images v1 has exactly this payload and no camera declaration.
// Construct both profiles on any test host; neither profile grants permission.
#[cfg(any(target_os = "android", test))]
fn android_images_manifest(version: u64) -> Result<Manifest, String> {
    if !matches!(version, 1 | 2) {
        return Err("unsupported Images camera version".into());
    }
    let mut manifest = bundled_manifest("images")?;
    manifest.version = version;
    manifest.capabilities.retain(|id| id != "media.camera");
    if version == 2 {
        manifest.capabilities.push("media.camera".into());
    }
    Ok(manifest)
}

#[cfg(any(target_os = "android", test))]
fn android_images_installation(
    core: &Core,
    owner: &Subject,
) -> Option<cavetto_core::install::InstallReview> {
    let record = core.review_installation("images").ok()??;
    let status = record.status();
    let manifest = android_images_manifest(1).ok()?;
    (owner.app() == "images" && owner.version() == 1 && status.enabled
        && !status.needs_confirmation && status.version == Some(1) && status.highest <= 2
        && core.matches_active_package(owner, &manifest, b"images:images:foundation") == Ok(true))
        .then_some(record)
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
        Status::Succeeded(_) | Status::ExternalSucceeded(_) | Status::Failed(_) | Status::Cancelled => "finished",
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

enum Publication {
    Refresh,
    Find,
    LocalActiveInput,
}

struct BookScan {
    id: String,
    revision: String,
    token: u64,
    query: String,
    offset: usize,
    within: usize,
    target: Target,
    storage: AppStorageLease,
}

pub struct Workspace {
    feed: feed::Feed,
    core: Core,
    apps: Applications,
    signed_save: Option<save_mounts::MountedSaveInputs>,
    bundled_sources: BTreeMap<String, Bundle>,
    resources: Vec<ResourceRef>,
    root: PathBuf,
    articles: Vec<Article>,
    board: BoardState,
    board_excerpt: Option<(String, usize)>,
    board_protocol: Option<(Target, bool)>,
    board_view: Option<Value>,
    article_edit: Option<board_editor::ArticleEdit>,
    board_focus: Option<String>,
    active: usize,
    dashboard: workspace::Dashboard,
    access: provider_access::ProviderAccess,
    picker: Option<Picker>,
    #[cfg(target_os = "linux")]
    remote: remote::Remote,
    #[cfg(target_os = "linux")]
    home_files: files_preview::HomeFiles,
    library: library::Library,
    active_task: Option<(TaskId, String)>,
    active_admission: Option<save::admission::Positions>,
    registration_observer: Option<save::admission::RegistrationObserver>,
    reconnected_save: Option<save::admission::Reconnection>,
    // Only the original task may regain a lost confirmation. This ID is
    // a constraint on recovery, never evidence of authority or success.
    recovered_task: Option<TaskId>,
    active_source: Option<provider_access::Link>,
    snapshot: Option<Value>,
    last_task_rev: u64,
    receipt: Option<Receipt>,
    status: String,
    home: HomeState,
    media: MediaState,
    book_scan: Option<BookScan>,
    books_update_review: Option<cavetto_core::install::InstallReview>,
    books_update_status: Option<String>,
    #[cfg(target_os = "android")]
    camera: Option<android_camera::Session>,
    #[cfg(target_os = "android")]
    images_camera_review: Option<(cavetto_core::install::InstallReview, Subject)>,
    video_access: Option<AppStorageLease>,
    projections: provider_storage::Projections,
    storage_waker: Option<std::sync::Arc<dyn Fn(&str) + Send + Sync>>,
    scene: Scene,
    // Only the last composed companion, without retaining its private payload.
    companion_ack: Option<(Target, u64, [u8; 32])>,
}

struct ProviderState {
    board: BoardState,
    receipt: Option<Receipt>,
    status: String,
    home: HomeState,
}

impl ProviderState {
    fn load(runtime: &mut Runtime, core: &mut Core, root: &Path, apps: &Applications, board_target: Target) -> Result<Self, String> {
        Self::load_for_receiver(runtime, core, root, apps, board_target, true)
    }

    fn load_for_receiver(runtime: &mut Runtime, core: &mut Core, root: &Path, apps: &Applications, board_target: Target, load_files: bool) -> Result<Self, String> {
        let board = BoardState::load_with(runtime, board_target, &core.data_dir(&apps[&BOARD].subject)?);
        let (receipt, status) = if load_files {
            let provider = &apps[&FILES].subject;
            let state_dir = core.data_dir(provider)?;
            reconcile_startup_receipt(root, &state_dir, core, provider)?
        } else {
            (None, "Ready".into())
        };
        let home = HomeState::load(&core.data_dir(&apps[&HOME].subject)?)?;
        Ok(Self {
            board,
            receipt,
            status,
            home,
        })
    }
}

struct ProviderInput<'a> {
    owner: usize,
    target: Target,
    origin: &'a Scene,
    local: Vec<HostEvent>,
}

#[cfg(feature = "devtools")]
impl ProviderInput<'_> {
    // Keep input and drain on one exclusive generation. Action authorization,
    // workspace mutation and publication remain on the workspace owner.
    fn dispatch_on(
        self,
        port: &mut cavetto_spidermonkey::MessagePort<'_>,
    ) -> Result<Value, String> {
        port.dispatch(self.origin, &self.local)?;
        port.message(&json!({"type":"drain"}))
    }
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
        if root == system_root {
            return Self::start_with_core(runtime, sources, root, Core::open(&system_root)?);
        }
        let spaces = Self::native_spaces(root, system_root)?;
        Self::start_with_spaces(runtime, sources, spaces)
    }

    /// Resolve the native host's existing user library and its private sibling
    /// storage spaces once for SpiderMonkey and Core.
    ///
    /// # Errors
    /// The three roots must be writable and disjoint.
    pub fn native_spaces(root: PathBuf, system_root: PathBuf) -> Result<StorageSpaces, String> {
        let sandbox_root = system_root
            .parent()
            .ok_or("missing system parent")?
            .join("sandboxes");
        StorageSpaces::from_roots(system_root, sandbox_root, root)
    }

    /// Open Foundation with the same storage layout used for the VM runtime.
    ///
    /// # Errors
    /// Returns an error if the installation cannot be opened or activated.
    pub fn start_with_spaces(
        runtime: &mut Runtime,
        sources: Sources,
        spaces: StorageSpaces,
    ) -> Result<Self, String> {
        let root = spaces.home_root.clone();
        Self::start_with_core(runtime, sources, root, Core::open_spaces(spaces)?)
    }

    fn start_with_core(
        runtime: &mut Runtime,
        sources: Sources,
        root: PathBuf,
        core: Core,
    ) -> Result<Self, String> {
        Self::start_core_with_save_mounts(runtime, sources, root, core, None)
    }

    /// Start the ordinary Native workspace using the existing signed mounts
    /// input in place of the bundled Board and Files. Installed releases are
    /// revalidated in the same Core; startup never approves a new receiver.
    pub fn start_with_save_mount_inputs(
        runtime: &mut Runtime,
        sources: Sources,
        spaces: StorageSpaces,
        save: save_mounts::SaveMountInputs<'_>,
    ) -> Result<Self, String> {
        let root = spaces.home_root.clone();
        let mut core = Core::open_spaces(spaces)?;
        let signed = save.activate(&mut core, runtime)?;
        Self::start_core_with_save_mounts(runtime, sources, root, core, Some(signed))
    }

    fn start_core_with_save_mounts(
        runtime: &mut Runtime,
        sources: Sources,
        root: PathBuf,
        mut core: Core,
        mut signed_save: Option<save_mounts::MountedSaveInputs>,
    ) -> Result<Self, String> {
        let mut staged = match Staged::prepare_with_save(&mut core, runtime, sources, signed_save.is_some()) {
            Ok(staged) => staged,
            Err(error) => {
                if let Some(mounts) = signed_save.take() { mounts.close(&mut core, runtime); }
                return Err(error);
            }
        };
        let signed_targets: Vec<_> = signed_save.as_ref().into_iter().flat_map(|mounts| mounts.targets()).collect();
        let start = (|| -> Result<Self, String> {
            let (mut apps, resources) = staged.mount_with_save(&mut core, runtime, signed_save.as_ref())?;
            let (access, state) = if let Some(mounts) = &signed_save {
                let access = provider_access::ProviderAccess::activate_with_mounts(
                    &mut core, runtime, &mut apps, Some(mounts),
                )?;
                let load_files = access.save_approved(&mut core, &apps);
                let state = ProviderState::load_for_receiver(
                    runtime, &mut core, &root, &apps, apps[&BOARD].target, load_files,
                )?;
                (access, state)
            } else {
                let state = ProviderState::load(runtime, &mut core, &root, &apps, apps[&BOARD].target)?;
                let access = provider_access::ProviderAccess::activate(&mut core, runtime, &apps, staged.fresh_links)?;
                (access, state)
            };
            let mut app = Self {
                access,
                signed_save,
                dashboard: workspace::Dashboard::load(&core),
                feed: std::mem::replace(&mut staged.feed, feed::Feed::new(false)),
                active: staged.initial,
                core,
                apps,
                bundled_sources: std::mem::take(&mut staged.bundles),
                resources,
                root,
                articles: std::mem::take(&mut staged.articles),
                board: state.board,
                board_excerpt: None,
                board_protocol: None,
                board_view: None,
                article_edit: None,
                board_focus: None,
                picker: None,
                #[cfg(target_os = "linux")]
                remote: Default::default(),
                #[cfg(target_os = "linux")]
                home_files: Default::default(),
                library: library::Library::default(),
                active_task: None,
                active_admission: None,
                registration_observer: None,
                reconnected_save: None,
                recovered_task: None,
                active_source: None,
                snapshot: None,
                last_task_rev: 0,
                receipt: state.receipt,
                status: state.status,
                home: state.home,
                media: std::mem::take(&mut staged.media),
                book_scan: None,
                books_update_review: None,
                books_update_status: None,
                #[cfg(target_os = "android")]
                camera: None,
                #[cfg(target_os = "android")]
                images_camera_review: None,
                video_access: None,
                projections: provider_storage::Projections::default(),
                storage_waker: None,
                scene: Scene::default(),
                companion_ack: None,
            };
            app.refresh_reader_appearance(runtime)?;
            app.publish(runtime)?;
            Ok(app)
        })();
        if start.is_err() {
            let _ = close_targets(runtime, staged.targets.into_values().chain(signed_targets));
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
        if self.signed_save.is_some() {
            return Err("restart with verified Save mounts to reload this workspace".into());
        }
        if self.saving() {
            return Err("save in progress".into());
        }
        // Read provider state and validate the new VMs while the existing
        // scene, picker, mounts and debugger are still intact.
        let mut staged = Staged::prepare(&mut self.core, runtime, sources)?;
        let state = match ProviderState::load(runtime, &mut self.core, &self.root, &self.apps, staged.targets[&BOARD]) {
            Ok(state) => state,
            Err(error) => {
                close_targets(runtime, staged.targets.into_values())?;
                return Err(error);
            }
        };
        let staged_out = match on_staged(runtime, staged.targets[&SHELL])
            .and_then(|out| staged.validate_live(runtime).map(|()| out))
        {
            Ok(output) => output,
            Err(error) => {
                close_targets(runtime, staged.targets.into_values())?;
                return Err(error);
            }
        };
        // A rejected candidate must leave the current video player running.
        // The new generation reads the checkpoint only after this succeeds.
        if let Err(error) = self.stop_playback() {
            close_targets(runtime, staged.targets.into_values())?;
            return Err(error);
        }
        #[cfg(target_os = "linux")]
        self.remote.cancel_io();
        self.library = library::Library::default();
        self.projections = provider_storage::Projections::default();
        self.save_title_anchor();
        if let Some(picker) = self.picker.take() {
            self.core.exchange().release(&picker.lease);
            if let Some((owner, resource)) = &picker.offer {let _ = self.core.exchange().unpublish(owner, resource);}
        }
        for app in self.apps.values() {
            self.core.close(app.subject.app());
        }
        let (apps, resources) = match staged.mount(&mut self.core, runtime) {
            Ok(mounted) => mounted,
            Err(error) => {
                close_targets(runtime, staged.targets.into_values())?;
                return Err(error);
            }
        };
        close_targets(runtime, self.apps.values().map(|app| app.target))?;
        self.apps = apps;
        self.access =
            provider_access::ProviderAccess::activate(&mut self.core, runtime, &self.apps, false)?;
        self.bundled_sources = staged.bundles;
        self.resources = resources;
        self.articles = staged.articles;
        self.feed = staged.feed;
        self.board = state.board;
        self.board_excerpt = None;
        self.board_protocol = None;
        self.board_view = None;
        self.retire_article_edit();
        self.board_focus = None;
        self.active = staged.initial;
        self.dashboard.reset_navigation();
        self.snapshot = None;
        self.last_task_rev = 0;
        self.receipt = state.receipt;
        self.reconnected_save = None;
        self.recovered_task = None;
        self.status = state.status;
        self.home = state.home;
        self.media = staged.media;
        self.refresh_reader_appearance(runtime)?;
        self.publish(runtime)?;
        Ok(staged_out)
    }

    pub fn shell(&self) -> Target {
        self.apps[&SHELL].target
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
    /// Bind only the visible, authorized provider in this exact publication.
    /// A signed Shell or another surface may reuse the same public control id.
    pub fn bind_video(&self, state: &mut UiHostState) {
        self.bind_video_output(state, self.media.videos.stream());
    }

    fn bind_video_output(&self, state: &mut UiHostState, stream: Option<&UiMediaStream>) {
        let stream = stream.filter(|_| {
            self.active == VIDEO
                && self.dashboard.section == workspace::Section::Home
                && state.scene.same_snapshot(&self.scene)
                && self.video_access_live()
                && self.apps.get(&VIDEO).is_some_and(|app| {
                    let expected = self.core.presentation_state().scene(app.mount).ok();
                    let visible = state.scene.mounted_motion().get(&(VIDEO as u16));
                    expected
                        .zip(visible)
                        .is_some_and(|(a, b)| a.same_snapshot(b))
                })
        });
        state.bind_media(VIDEO as u16, "video-output", stream);
    }

    fn video_access_live(&self) -> bool {
        self.apps.get(&VIDEO).is_some_and(|app| {
            self.video_access
                .as_ref()
                .is_some_and(|lease| lease.permits(&app.subject))
        })
    }

    fn release_video_access(&mut self) {
        self.video_access = None;
    }

    // Admit storage access before opening the decoder. The gateway owns only
    // weak worker and display guards, even for a pause between host polls.
    fn start_video(
        &mut self,
        open: impl FnOnce(&mut VideosState) -> Result<UiMediaStream, String>,
    ) -> Result<(), String> {
        self.release_video_access();
        let revoker = std::sync::Arc::new(std::sync::OnceLock::new());
        self.video_access = Some(self.provider_storage(VIDEO, revoker.clone())?);
        let result = open(&mut self.media.videos).and_then(|stream| {
            // This cell is written exactly once. Hand the final reference to
            // the gateway, including when it revoked while the decoder opened.
            revoker
                .set((self.media.videos.cancel_on_drop(), stream.revoke_on_drop()))
                .map_err(|_| "playback guard already assigned")?;
            drop(revoker);
            self.video_access_live()
                .then_some(())
                .ok_or_else(|| "video access revoked".into())
        });
        if result.is_err() {
            self.release_video_access();
            self.media.videos.stop();
        }
        result
    }

    pub fn saving(&self) -> bool {
        self.active_task.is_some()
    }
    /// Whether the host should keep observing provider work during idle turns.
    pub fn needs_poll(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.remote.checking() || self.image_approval_expired() || self.image_removal_expired() { return true; }
        #[cfg(target_os = "android")]
        if self.camera.is_some() {
            return true;
        }
        self.saving() || self.media.videos.has_player() || self.book_scan.is_some() || self.library.request.is_some()
            || self.feed.selecting()
            || self.storage_expired()
            || self.detached_optional().is_some()
    }

    fn stop_playback(&mut self) -> Result<(), String> {
        let result = if self.media.videos.has_player() && self.video_access_live() {
            match self.core.data_dir(&self.apps[&VIDEO].subject) {
                Ok(dir) => self.media.videos.checkpoint_and_stop(&dir),
                Err(_) => {
                    self.media.videos.stop();
                    Ok(())
                }
            }
        } else {
            // The previous subject no longer has permission to persist.
            self.media.videos.stop();
            Ok(())
        };
        self.release_video_access();
        result
    }

    pub fn close(mut self, runtime: &mut Runtime) {
        #[cfg(target_os = "linux")]
        self.remote.cancel_io();
        self.save_title_anchor();
        self.library.cancel();
        self.feed.dismiss();
        let _ = self.stop_playback();
        if self.active_task.is_some() {
            let _ = self.stop_active_save();
        }
        let signed = self.signed_save.is_some();
        for (role, app) in self.apps {
            if !signed || !matches!(role, BOARD | FILES) {
                let _ = runtime.close(app.target);
            }
        }
        if let Some(mounts) = self.signed_save {
            mounts.close(&mut self.core, runtime);
        }
    }

    /// Resets Presentation back to the trusted bundled default shell and clears
    /// any failing custom Skin preference.
    pub fn recover_shell(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        if self.skin() != Skin::columns() {
            self.switch_skin_with_probe(runtime, Skin::columns())?;
        }
        self.status = "Recovered default layout".into();
        self.publish(runtime)
    }

    fn update(&mut self, runtime: &mut Runtime, app: usize, value: Value) -> Result<(), String> {
        // Direct updates bypass the publication batch.
        self.companion_ack = None;
        runtime
            .message(
                self.apps[&app].target,
                &json!({"type":"state","value":value}),
            )
            .map(|_| ())
    }

    fn companion(&self) -> Option<usize> {
        if self.dashboard.section != workspace::Section::Home {
            return None;
        }
        if self.active == HOME
            && self
                .core
                .presentation_state()
                .scene(self.apps[&SHELL].mount)
                .is_ok_and(|scene| scene.find_by_public_id("nav-apps").is_some())
        {
            return Some(BOARD);
        }
        if self.skin() != Skin::deck() {
            return None;
        }
        let aux = match self.active {
            READER => BOARD,
            BOARD => FILES,
            FILES => BOARD,
            HOME if self.apps.contains_key(&IMAGES) => IMAGES,
            IMAGES => HOME,
            BOOKS => FILES,
            VIDEO => HOME,
            _ => BOARD,
        };
        Some(aux)
    }

    fn active_bindings(&self) -> Vec<(&'static str, MountId, u16)> {
        if self.dashboard.section != workspace::Section::Home {
            return Vec::new();
        }
        let mut out = vec![(
            "app-surface",
            self.apps[&self.active].mount,
            self.active as u16,
        )];
        if let Some(aux) = self.companion() {
            if aux != self.active {
                let shell_has_aux = self
                    .core
                    .presentation_state()
                    .scene(self.apps[&SHELL].mount)
                    .is_ok_and(|s| s.find_by_public_id("aux-surface").is_some());
                if shell_has_aux {
                    out.push(("aux-surface", self.apps[&aux].mount, aux as u16));
                }
            }
        }
        out
    }

    fn board_page(
        &mut self,
        runtime: &mut Runtime,
        intent: Value,
    ) -> Result<Option<Value>, String> {
        if !self.permits_projection(BOARD) {
            self.board_view = None;
            self.retire_article_edit();
            return Err(provider_storage::DENIED.into());
        }
        let sharing = self.provider_allowed(provider_access::Link::Collect);
        let can_save = self.provider_allowed(provider_access::Link::Save);
        let books_sharing = self.provider_allowed(provider_access::Link::BooksCollect)
            && self.permits_projection(BOOKS);
        let BoardState::Snapshot { raw, .. } = &self.board else {
            return Ok(None);
        };
        let target = self.apps[&BOARD].target;
        let references = board_documents::view(runtime, target, raw.as_deref(), None)?;
        let ids = references["articles"]
            .as_array()
            .ok_or("invalid Board references")?;
        // Older explicit sources retain their bounded legacy path. The current
        // local-feed contract supplies at most 64 actual Reader references.
        if ids.len() > 64 {
            return Ok(None);
        }
        let articles: Vec<_> = ids
            .iter()
            .filter_map(|id| {
                if !sharing { return None; }
                let article = &self.articles[reading::article_index(&self.articles, id.as_str()?)?];
                Some(json!({"id":article.id,"title":article.title}))
            })
            .collect();
        let books = if books_sharing {
            self.apps
                .get(&BOOKS)
                .and_then(|owner| self.core.data_dir(&owner.subject).ok())
                .and_then(|dir| BooksState::load(&dir).ok())
        } else {
            None
        };
        let excerpts: Vec<_> = self
            .board
            .as_slice()
            .iter()
            .filter_map(|id| {
                let key = id.strip_prefix("excerpt:")?;
                let snapshot = self.board.excerpt(id)?;
                books
                    .as_ref()
                    .is_some_and(|state| state.has_excerpt_snapshot(key, snapshot))
                    .then_some(key)
            })
            .collect();
        let request = json!({"context":{"articles":articles,
            "canSave":can_save,"readableExcerpts":excerpts},"intent":intent});
        let view = board_documents::view(runtime, target, raw.as_deref(), Some(request))?;
        self.board_view = Some(view.clone());
        self.reconcile_article_edit();
        Ok(Some(view))
    }

    fn board_provider_payload(&mut self, runtime: &mut Runtime) -> Result<Option<Value>, String> {
        if let Some(redacted) = self.denied_projection(BOARD) {
            self.board_view = None;
            self.retire_article_edit();
            return Ok(Some(redacted));
        }
        if self.board.unavailable() {
            self.board_view = None;
            self.retire_article_edit();
            return self.provider_payload(BOARD);
        }
        let target = self.apps[&BOARD].target;
        if self.board_protocol.as_ref().map(|(current, _)| *current) != Some(target) {
            self.board_view = None;
            self.retire_article_edit();
            let supported = runtime
                .message(target, &json!({"type":"board_list_protocol"}))
                .is_ok_and(|reply| reply["version"] == 1);
            self.board_protocol = Some((target, supported));
        }
        if self.board_protocol == Some((target, true)) {
            let intent = self.board_focus.as_ref().map_or_else(
                || json!({"kind":"refresh"}),
                |id| json!({"kind":"refresh","focus":id}),
            );
            match self.board_page(runtime, intent) {
                Ok(Some(view)) => {
                    self.board_focus = None;
                    let excerpt = self.board_excerpt.as_ref().and_then(|(id, offset)| {
                        let visible = view["selected"]["id"] == *id && view["selected"]["canRead"] == true;
                        if !visible { return None; }
                        let text = self.board.excerpt(id)?["text"].as_str()?;
                        let (part, next) = board_documents::fragment(text, *offset, 16 * 1024).ok()?;
                        Some(json!({"id":id,"offset":offset,"next":next,"total":text.len(),"text":part}))
                    });
                    let mut payload = json!({"items":view["items"],"view":view,"excerpt":excerpt});
                    if let Some(edit) = self.article_edit_payload() {
                        payload["articleEdit"] = edit;
                    }
                    return Ok(Some(payload));
                }
                Ok(None) => {}
                Err(_) => {
                    self.board_view = None;
                    self.retire_article_edit();
                    return Ok(Some(json!({"items":[],"unavailable":true,
                        "displayError":"Could not display this collection. Saved entries are unchanged. Check the current Board release."})));
                }
            }
        }
        self.board_view = None;
        self.retire_article_edit();
        self.provider_payload(BOARD)
    }

    fn provider_payload(&mut self, index: usize) -> Result<Option<Value>, String> {
        if let Some(redacted) = self.denied_projection(index) {
            return Ok(Some(redacted));
        }
        match index {
            BOARD => {
                // The Board owns its opaque references. A title is Reader
                // content, so restoring a reference does not restore access.
                let sharing = self.provider_allowed(provider_access::Link::Collect);
                let files_sharing = self.provider_allowed(provider_access::Link::Save);
                let save_blocked = !sharing || !files_sharing;
                let books_sharing = self.provider_allowed(provider_access::Link::BooksCollect) && self.permits_projection(BOOKS);
                let books_source = if books_sharing {self.apps.get(&BOOKS).and_then(|owner| self.core.data_dir(&owner.subject).ok())
                    .and_then(|dir| BooksState::load(&dir).ok())} else {None};
                let items: Vec<_> = self
                    .board
                    .as_slice()
                    .iter()
                    .map(|id| {
                        if let Some(snapshot) = self.board.excerpt(id) {
                            let key = id.strip_prefix("excerpt:").unwrap_or("");
                            let readable = books_source.as_ref().is_some_and(|books| books.has_excerpt_snapshot(key, snapshot));
                            let title = snapshot["title"].as_str().unwrap_or_default();
                            let chapter = snapshot["chapter"].as_str().unwrap_or_default();
                            let (short_title, title_end) = board_documents::fragment(title, 0, 512).unwrap_or_default();
                            let (short_chapter, chapter_end) = board_documents::fragment(chapter, 0, 512).unwrap_or_default();
                            return if readable {json!({"id":id,"kind":"excerpt","title":short_title,"canRead":true,"canSave":files_sharing,
                                "chapter":short_chapter,"passage":snapshot["passage"],"metadataTruncated":title_end < title.len() || chapter_end < chapter.len()})}
                                else {json!({"id":id,"kind":"excerpt","title":"Excerpt unavailable","canRead":false,"canSave":false})};
                        }
                        let article = reading::article_index(&self.articles, id)
                            .filter(|_| sharing).map(|i| &self.articles[i]);
                        let title = article.map_or("Article unavailable", |a| a.title.as_str());
                        json!({"id":id,"title":title,"canRead":article.is_some()})
                    })
                    .collect();
                let excerpt = self.board_excerpt.as_ref().and_then(|(id, offset)| {
                    if !items.iter().any(|item| item["id"] == *id && item["canRead"] == true) {return None;}
                    let snapshot = self.board.excerpt(id)?;
                    let text = snapshot["text"].as_str()?;
                    let (part, next) = board_documents::fragment(text, *offset, 16 * 1024).ok()?;
                    Some(json!({"id":id,"offset":offset,"next":next,"total":text.len(),"text":part}))
                });
                let payload = json!({"items":items,"excerpt":excerpt, "unavailable":self.board.unavailable(),"saveBlocked":save_blocked});
                if serde_json::to_vec(&payload).map_err(|e| e.to_string())?.len() > 120 * 1024 {
                    return Ok(Some(json!({"items":[],"unavailable":true,"saveBlocked":true,
                        "displayError":"This collection is too large to display at once. Saved data is unchanged."})));
                }
                Ok(Some(payload))
            }
            FILES => {
                let (files, list_error) = match storage::files(&self.root) {
                    Ok(files) => (files, None),
                    Err(_) => (
                        Vec::new(),
                        Some("Cannot list library files. Check folder access."),
                    ),
                };
                // Only the trusted Host can inspect complete paths, package IDs
                // and the contents of other applications' storage.
                let (storage_report, storage_error) = match self.core.storage_summary() {
                    Ok(usage) => (Some(usage), None),
                    Err(_) => (None, Some("Storage details unavailable.")),
                };
                let support = self
                    .core
                    .library_support(&self.apps[&FILES].subject)
                    .unwrap_or_default();
                let payload = json!({
                    "canImportFiles": support.select_file,
                    "canOpenHome": support.open_folder,
                    "importPending": self.library.request.is_some(),
                    "importStatus": self.library.status,
                    "files": files,
                    "listError": list_error,
                    "picker": self.picker.as_ref().map(|p| &p.title),
                    "receipt": self.receipt,
                    "task": self.snapshot,
                    "storage": storage_report,
                    "storageError": storage_error,
                });
                #[cfg(target_os = "linux")]
                let payload = {
                    let mut payload = payload;
                    self.remote_payload(&mut payload);
                    self.home_files_payload(&mut payload);
                    payload
                };
                Ok(Some(payload))
            }
            HOME => Ok(Some(self.home_state())),
            #[cfg(target_os = "android")]
            IMAGES => {
                let mut data = self.media.images.payload(&self.root);
                data["cameraUpdate"] = json!(if self.images_camera_installation().is_some() {
                    Some(if self.images_camera_review.is_some() { "confirm" } else { "available" })
                } else { None });
                data["cameraAvailable"] = json!(self.camera.is_none()
                    && android_camera::available(&self.core));
                Ok(Some(data))
            }
            #[cfg(not(target_os = "android"))]
            IMAGES => Ok(Some(self.media.images.payload(&self.root))),
            BOOKS => {
                let subject = &self.apps[&BOOKS].subject;
                let business = self.core.data_dir(subject)?;
                let mut payload = self.media.books.payload(&self.root, &business);
                #[cfg(target_os = "linux")]
                if payload["excerpts"].as_array().is_some_and(|rows| !rows.is_empty()) {
                    if let Some(epoch) = self.grant_revision(BOOKS).and_then(|grant| {
                        BooksState::excerpt_epoch(&business, subject.generation(), grant).ok()
                    }) {
                        payload["excerptRemoval"] = json!({"epoch":epoch,"boardRequiresSource":true});
                    }
                }
                if let Some(preferences) = self.view_preferences(index) {
                    payload["viewPreferences"] = preferences;
                }
                payload["sharingSetup"] = self.books_update_state();
                payload["canCollect"] = json!(payload["sharingSetup"]["sharing"] == "allowed" && self.permits_projection(BOARD));
                if payload["sharingSetup"]["interfaceReady"] == json!(false) {
                    let previous = payload["status"].as_str().unwrap_or_default();
                    payload["status"] = json!(format!("{previous} Sharing requires the current Books interface. Reopen the current Cavetto release."));
                }
                Ok(Some(payload))
            },
            VIDEO => Ok(Some(self.media.videos.payload(&self.root))),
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

    /// Remove an optional provider and release its VM and presentation before
    /// the next input turn. The reading and home workspace remains live.
    ///
    /// # Errors
    /// Rejects a required role, invalid level, or failed store operation.
    pub fn uninstall_app(
        &mut self,
        runtime: &mut Runtime,
        app: &str,
        level: &str,
    ) -> Result<Value, String> {
        let parsed = match level {
            "retain" | "retain_app_data" | "retain-app-data" => UninstallLevel::RetainAppData,
            "delete_app_data" | "delete-app-data" | "delete" => UninstallLevel::DeleteAppData,
            other => {
                return Err(format!(
                    "unknown uninstall level '{other}' (expected retain | delete-app-data)"
                ))
            }
        };
        let role = APPS.iter().position(|&name| name == app);
        if role.is_some_and(|idx| idx < IMAGES) || app == "shell-deck" {
            return Err(
                "required workspace applications cannot be uninstalled individually".into(),
            );
        }
        let mounted = role.filter(|idx| self.apps.contains_key(idx));
        if mounted == Some(VIDEO) {
            self.stop_playback()?;
        }
        let result = self.core.uninstall_tiered(app, parsed);
        // A failed store operation can also retire a generation. Never
        // synchronize a released mount or dispatch into the old sandbox.
        if let Some(idx) = mounted.filter(|idx| !self.apps[idx].subject.is_live()) {
            self.release_optional(runtime, idx)?;
        }
        if role.is_some_and(|idx| !self.apps.contains_key(&idx)) {
            self.status = if result.is_ok() {
                format!("Uninstalled {app}")
            } else {
                format!("Could not finish uninstalling {app}")
            };
            self.publish(runtime)?;
        }
        serde_json::to_value(result?).map_err(|e| e.to_string())
    }

    /// A typed window command for the Shell only. It is not routed through
    /// activation, and cannot advance a pending picker or permission decision.
    pub fn show_find(&mut self, runtime: &mut Runtime) -> Result<bool, String> {
        self.dashboard.clear_request();
        if self.picker.is_some() || self.library.request.is_some() || self.access.reviewing()
            || self.feed.busy()
        {
            return Ok(false);
        }
        let Some(id) = self.scene.root_id().and_then(|root| {
            self.scene.resolve_surface_target(root, None, Some("workspace-find"))
        }) else {
            return Ok(false);
        };
        if !self.scene.node(id).is_some_and(|node| {
            node.name == "button"
                && node.listeners.contains_key("click")
                && node.attrs.get("disabled") != Some(&Value::Bool(true))
        }) {
            return Ok(false);
        }
        self.publish_shell(runtime, Publication::Find)?;
        Ok(true)
    }

    fn publish(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        self.publish_shell(runtime, Publication::Refresh)
    }

    fn publish_shell(&mut self, runtime: &mut Runtime, reason: Publication) -> Result<(), String> {
        let previous = self.companion_ack.take();
        let mut companion = None;
        self.dashboard.clear_request();
        if self.feed.busy() && !self.reader_active() {
            self.feed.dismiss();
            self.refresh_reader_appearance(runtime)?;
        }
        while let Some(idx) = self.detached_optional() {
            self.release_optional(runtime, idx)?;
            self.status = format!("{} is no longer available", APPS[idx]);
        }
        if self.library.request.is_some()
            && !self
                .active_bindings()
                .iter()
                .any(|(_, _, ns)| usize::from(*ns) == FILES)
        {
            self.library.cancel();
        }
        let aux = self.companion();
        let mut sync_apps = Vec::new();
        if self.dashboard.section == workspace::Section::Home {
            sync_apps.push(self.active);
        }
        if let Some(aux_idx) = aux {
            if aux_idx != self.active {
                sync_apps.push(aux_idx);
            }
        }
        #[cfg(target_os = "linux")]
        if !sync_apps.contains(&FILES) {
            self.remote.leave_files();
        }
        self.reconcile_storage(runtime, &sync_apps)?;
        #[cfg(target_os = "linux")]
        if self.sync_opml_removal(runtime) && self.reader_active() {
            self.refresh_reader_appearance(runtime)?;
        }
        #[cfg(target_os = "linux")]
        self.refresh_home_actors(runtime, &sync_apps);
        let current_skin = self.skin();
        let mut unavailable = Vec::new();
        let mut disabled = Vec::new();
        let mut failed = Vec::new();
        for idx in [IMAGES, BOOKS, VIDEO] {
            if !self.apps.contains_key(&idx) {
                let role = APPS[idx];
                match self.core.install_status(role) {
                    Ok(Some(status)) if !status.installed => unavailable.push(role),
                    Ok(Some(status)) if !status.enabled => disabled.push(role),
                    _ => failed.push(role),
                }
            }
        }
        let mut workspace = self.workspace_state(runtime);
        if matches!(reason, Publication::Find) {
            // Only this publication asks to open Find. Do not persist it in
            // preferences or repeat it when a worker updates its status.
            workspace["findRequest"] = Value::Bool(true);
        }
        let shell_state = json!({
            "workspace": workspace,
            "unavailable": unavailable,
            "disabled": disabled,
            "failed": failed,
            "selected": SELECTED[self.active],
            "rail": current_skin == Skin::rows(),
            "skin": current_skin.as_str(),
            "status": self.status,
        });

        let mut msgs: Vec<(Target, Value)> = Vec::new();
        for &idx in &sync_apps {
            let payload = if idx == BOARD { self.board_provider_payload(runtime)? } else { self.provider_payload(idx)? };
            if let Some(mut payload) = payload {
                #[cfg(target_os = "linux")]
                if idx == BOARD {
                    self.home_board_payload(runtime, &mut payload);
                    self.board_images_payload(runtime, &mut payload);
                } else if idx == IMAGES {
                    self.image_sharing_payload(&mut payload);
                }
                if matches!(idx, IMAGES | BOOKS | VIDEO) {
                    self.library.suggest(&mut payload);
                }
                payload["theme"] = json!(self.dashboard.theme());
                if idx == HOME {
                    payload["unavailable"] = json!(unavailable);
                    payload["disabled"] = json!(disabled);
                    payload["failed"] = json!(failed);
                }
                let target = self.apps[&idx].target;
                if idx != self.active {
                    // Node retains a final scene after exit. It can still be
                    // composed, but cannot receive or acknowledge another state.
                    #[cfg(feature = "node-compat")]
                    if runtime.node_exit_code(target)?.is_some() {
                        continue;
                    }
                    // Recompute the authorized projection first. Never elide an
                    // input owner's reply, a changed projection or a new scene.
                    let mut hash = Sha256::new();
                    serde_json::to_writer(&mut hash, &payload).map_err(|e| e.to_string())?;
                    let digest: [u8; 32] = hash.finalize().into();
                    companion = Some((target, digest));
                    if matches!(reason, Publication::LocalActiveInput)
                        && previous == Some((target, runtime.scene(target)?.revision(), digest))
                    {
                        continue;
                    }
                }
                msgs.push((target, json!({"type":"state","value":payload})));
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

        let ack = match companion {
            Some((target, digest)) => Some((target, runtime.scene(target)?.revision(), digest)),
            None => None,
        };
        self.compose_scenes(runtime)?;
        self.companion_ack = ack;
        Ok(())
    }

    /// Publish asynchronous mutations only for a current workspace generation.
    #[cfg(feature = "node-compat")]
    pub fn sync_node_scene(&mut self, runtime: &Runtime, target: Target) -> Result<(), String> {
        if !self.apps.values().any(|app| app.target == target) {
            return Err("Node target outside workspace".into());
        }
        self.compose_scenes(runtime)
    }

    fn compose_scenes(&mut self, runtime: &Runtime) -> Result<(), String> {
        for app in self.apps.values() {
            let scene = runtime.scene(app.target)?.clone();
            self.core
                .presentation()
                .sync_scene(&app.subject, app.mount, scene)?;
        }

        self.compose_mounted()
    }

    fn compose_mounted(&mut self) -> Result<(), String> {
        let bindings = self.active_bindings();
        let next_rev = self
            .scene
            .revision()
            .checked_add(1)
            .ok_or("revision exhausted")?;
        self.scene =
            self.core
                .presentation()
                .compose_active(self.apps[&SHELL].mount, &bindings, next_rev)?;
        // An unmounted Home receives no state until the next visit. Only a
        // successful frame without its surface ends the current visit.
        if !bindings.iter().any(|(_, _, ns)| usize::from(*ns) == HOME) {
            self.dashboard.last_frame_without_home = next_rev;
        }
        Ok(())
    }

    fn collect_provider(&self) -> Result<Subject, String> {
        self.core
            .resolve_dependency(&self.apps[&READER].subject, Operation::Collect, 1)
    }

    fn save_provider(&self) -> Result<Subject, String> {
        let board = self.collect_provider()?;
        self.mounted_save_recipient(&board)
    }

    /// Read the explicit approval for the currently pending save, before
    /// delivering its bytes. The trusted caller must check the same two live
    /// signed subjects again and use those subjects for Core admission.
    /// This read does not consume the offer, grant access or start a task.
    pub fn read_pending_verified_save_approval(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        verify_live: impl FnOnce(&Subject, &Subject) -> std::io::Result<()>,
    ) -> Option<[u8; 32]> {
        let picker = self.picker.as_ref()?;
        if self.saving()
            || self.save_provider().ok()? != *provider
            || !picker.storage.permits(caller)
            || picker.source_storage.as_ref().is_some_and(|(owner, lease)| !lease.permits(owner))
        {
            return None;
        }
        self.core.exchange().request_save(caller, provider, &picker.lease).ok()?;
        self.read_live_save_approval(caller, provider, verify_live)
    }

    // Bind input to the provider snapshot used by composition. Looking up the
    // worker's latest revision here could retarget an already painted click.
    fn route_input(&self, events: &[HostEvent]) -> Result<ProviderInput<'_>, String> {
        let first = events.first().ok_or("empty surface input")?;
        let bindings = self.active_bindings();
        let expected_rev = self.scene.revision();
        let (_, mount_id, _) = self.core.presentation_state().route_slot(
            self.apps[&SHELL].mount,
            &bindings,
            first.target_node_id,
            first.scene_revision,
            expected_rev,
            &first.event_type,
        )?;
        let owner = self
            .apps
            .iter()
            .find_map(|(&idx, app)| (app.mount == mount_id).then_some(idx))
            .ok_or("unmounted target")?;
        if self.feed.selecting() && owner != SHELL {
            return Err("finish the current file selection first".into());
        }
        let target = self.apps[&owner].target;
        let origin = self.core.presentation_state().scene(mount_id)?;
        let revision = origin.revision();
        let mut local = events.to_vec();
        for event in &mut local {
            if (event.target_node_id >> 32) as usize != owner
                || !self.scene.accepts_host_event(event)
            {
                return Err("stale or mixed surface input".into());
            }
            event.target_node_id &= u64::from(u32::MAX);
            event.origin_node_id = event.origin_node_id.map(|id| id & u64::from(u32::MAX));
            event.scene_revision = revision;
        }
        Ok(ProviderInput {
            owner,
            target,
            origin,
            local,
        })
    }

    // A grant can change during a worker turn. Check both before dispatch
    // and before applying its reply against the original projection.
    fn check_input_storage(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        if self.storage_expired() {
            self.publish(runtime)?;
            return Err(provider_storage::DENIED.into());
        }
        Ok(())
    }

    pub fn dispatch(&mut self, runtime: &mut Runtime, events: &[HostEvent]) -> Result<(), String> {
        self.dashboard.clear_request();
        let Some(first) = events.first() else {
            return Ok(());
        };
        self.check_input_storage(runtime)?;
        let input = self.route_input(events)?;
        let owner = input.owner;
        #[cfg(feature = "devtools")]
        let request = {
            let [mut port] = runtime.message_ports([input.target])?;
            input.dispatch_on(&mut port)?
        };
        #[cfg(not(feature = "devtools"))]
        let request = {
            if !input.origin.same_snapshot(runtime.scene(input.target)?) {
                return Err("stale input snapshot".into());
            }
            runtime.dispatch(input.target, &input.local)?;
            runtime.message(input.target, &json!({"type":"drain"}))?
        };
        self.finish_input(runtime, owner, first, request)
    }

    fn finish_input(&mut self, runtime: &mut Runtime, owner: usize, first: &HostEvent, mut request: Value) -> Result<(), String> {
        self.check_input_storage(runtime)?;
        if !request.is_null() {
            let editing = matches!(request["action"].as_str(), Some("board_open_edit" | "board_save_edit"));
            if owner == BOARD && (editing || self.board_view.is_some() || request.get("boardCursor").is_some()) {
                let operation = match request["action"].as_str() {
                    Some("save_as") => Some("save"), Some("remove") => Some("remove"),
                    Some("read_collected" | "board_read_excerpt" | "board_open_edit" | "board_save_edit") => Some("read"),
                    _ => None,
                };
                if let Some(operation) = operation {
                    if self.board_view.is_none() {
                        if editing {
                            self.retire_article_edit();
                            self.publish(runtime)?;
                        }
                        return Err("Board view changed".into());
                    }
                    let intent = json!({"kind":"use","cursor":request["boardCursor"],
                        "sequence":request["boardSequence"],"id":request["id"],"action":operation});
                    let view = match self.board_page(runtime, intent) {
                        Ok(Some(view)) => view,
                        result => {
                            if editing {
                                self.board_view = None;
                                self.retire_article_edit();
                                self.publish(runtime)?;
                            }
                            return Err(result.err().unwrap_or_else(|| "Board paging unavailable".into()));
                        }
                    };
                    if view["accepted"] != true || (editing && view["selected"]["id"] != request["id"])
                        || (request["action"] == "board_save_edit" && request.get("revision").is_none())
                    {
                        if editing {
                            let acknowledged = request["action"] == "board_save_edit"
                                && self.fail_article_edit_request(&request);
                            self.publish(runtime)?;
                            if acknowledged { return Ok(()); }
                        }
                        return Err("Board view changed".into());
                    }
                    if let Some(object) = request.as_object_mut() {
                        object.remove("boardCursor"); object.remove("boardSequence");
                    }
                }
            }
            let action: Action = serde_json::from_value(request).map_err(|e| e.to_string())?;
            #[cfg(target_os = "linux")]
            if self.image_action_changed(owner, &action) {
                return self.publish(runtime);
            }
            self.check_library_gesture(owner, first, &action)?;
            if let Action::TitleAnchor { id } = action {
                if owner != READER || reading::article_index(&self.articles, &id).is_none() {
                    return Err("unknown title or invalid owner".into());
                }
                let app = &self.apps[&owner];
                let target = app.target;
                let revision = self.core.presentation_state().scene(app.mount)?.revision();
                self.feed.pending_title = Some(id);
                // Pure observations must not dismiss access review or issue a
                // new shell revision that drops the rest of a wheel burst.
                if first.event_type == "rangechange" && runtime.scene(target)?.revision() == revision {
                    return Ok(());
                }
                return self.publish(runtime);
            }
            if let Some(request) = self.desktop_request(owner, first, &action)? {
                // Advance the revision before delivery. A duplicate event must
                // not be able to mint another request on this same snapshot.
                self.publish(runtime)?;
                self.dashboard.pending = Some(request);
                return Ok(());
            }
            let feedback = action.user_error(owner, self);
            let applied = self.apply(runtime, owner, action);
            if owner == VIDEO && !self.media.videos.has_player() {
                // A failed command can also close the player.
                self.release_video_access();
            }
            if let Err(error) = applied {
                if error == provider_storage::DENIED {
                    self.status = error.clone();
                    self.publish(runtime)?;
                } else if let Some(message) = feedback {
                    match owner {
                        HOME => self.home.status = message.into(),
                        IMAGES => self.media.images.status = message.into(),
                        BOOKS => self.media.books.status = message.into(),
                        VIDEO => self.media.videos.status = message.into(),
                        _ => {}
                    }
                    self.status = message.into();
                    self.publish(runtime)?;
                }
                return Err(error);
            }
        } else if owner == self.active {
            return self.publish_shell(runtime, Publication::LocalActiveInput);
        }
        self.publish(runtime)
    }

    #[cfg(target_os = "android")]
    fn images_camera_installation(&self) -> Option<cavetto_core::install::InstallReview> {
        android_images_installation(&self.core, &self.apps.get(&IMAGES)?.subject)
    }

    #[cfg(target_os = "android")]
    fn accepts_images_camera_update(&self, intent: AndroidImagesCameraIntent) -> bool {
        self.active == IMAGES && self.dashboard.section == workspace::Section::Home
            && self.camera.is_none() && !self.saving() && self.picker.is_none()
            && self.library.request.is_none() && !self.feed.selecting() && !self.access.reviewing()
            && self.images_camera_installation().is_some()
            && (intent == AndroidImagesCameraIntent::Review) == self.images_camera_review.is_none()
    }

    #[cfg(target_os = "android")]
    fn images_camera_update_request(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<AndroidImagesCameraUpdateRequest>, String> {
        use cavetto_scene_mutation::contract::EventPhase;
        let (intent, id) = match action {
            Action::ReviewImagesCameraUpdate {} => (AndroidImagesCameraIntent::Review, "image-camera-update-review"),
            Action::ConfirmImagesCameraUpdate {} => (AndroidImagesCameraIntent::Confirm, "image-camera-update-confirm"),
            Action::CancelImagesCameraUpdate {} => (AndroidImagesCameraIntent::Cancel, "image-camera-update-cancel"),
            _ => return Ok(None),
        };
        let denied = "Images camera update expired or unavailable";
        let node = self.scene.node(event.target_node_id).ok_or(denied)?;
        if owner != IMAGES || !self.accepts_images_camera_update(intent)
            || event.event_type != "click" || event.phase != EventPhase::Target
            || event.origin_node_id.is_some()
            || !self.scene.matches_surface_control(event.target_node_id, id, event.scene_revision)
            || node.name != "button" || node.attrs.get("disabled").and_then(Value::as_bool) == Some(true)
        { return Err(denied.into()); }
        Ok(Some(AndroidImagesCameraUpdateRequest {
            intent,
            caller: self.apps[&IMAGES].subject.clone(),
            revision: self.scene.revision().checked_add(1).ok_or(denied)?,
        }))
    }

    /// Consume the host-verified native gesture once, after the dispatch publication.
    #[cfg(target_os = "android")]
    pub fn apply_android_images_camera_update(
        &mut self,
        runtime: &mut Runtime,
        request: AndroidImagesCameraUpdateRequest,
    ) -> Result<(), String> {
        let denied = "Images camera update expired or unavailable";
        if !request.matches(self.scene.revision(), self.apps.get(&IMAGES).map(|app| &app.subject))
            || !self.accepts_images_camera_update(request.intent)
        { return Err(denied.into()); }
        match request.intent {
            AndroidImagesCameraIntent::Review => {
                let record = self.images_camera_installation().ok_or(denied)?;
                self.images_camera_review = Some((record, request.caller));
                self.media.images.status = "Review Images camera declarations. Your library is unchanged.".into();
            }
            AndroidImagesCameraIntent::Cancel => {
                self.images_camera_review.take().ok_or(denied)?;
                self.media.images.status = "Images unchanged.".into();
            }
            AndroidImagesCameraIntent::Confirm => {
                // Identical reinstalls and generation changes invalidate a displayed review.
                let (record, subject) = self.images_camera_review.take().ok_or(denied)?;
                if subject != request.caller || self.images_camera_installation().as_ref() != Some(&record)
                { return Err(denied.into()); }
                let selected = install_bundled(&mut self.core, "images");
                if selected.is_err() && subject.is_live() {
                    self.media.images.status = "Update failed. Previous Images is still active.".into();
                    return self.publish(runtime);
                }
                let updated = selected.is_ok() && self.bind_android_images_camera(runtime, 2).is_ok();
                if !updated {
                    self.core.close("images");
                    if self.core.install_status("images").map_err(|_| denied)?
                        .is_some_and(|status| status.version == Some(2))
                    { self.core.rollback("images")?; }
                    self.bind_android_images_camera(runtime, 1)?;
                }
                // Rebind the new generation's projection before setting its
                // transient message. Reloading the index restores saved status.
                self.permits_projection(IMAGES);
                self.media.images.status = if updated {
                    "Images updated. Library unchanged. Take photo still requires camera confirmation."
                } else { "Update failed. Previous Images was restored." }.into();
            }
        }
        self.publish(runtime)
    }

    #[cfg(target_os = "android")]
    fn bind_android_images_camera(&mut self, runtime: &Runtime, version: u64) -> Result<(), String> {
        let target = self.apps[&IMAGES].target;
        let manifest = android_images_manifest(version)?;
        let subject = self.core.activate("images", |release| {
            if release.publisher != "cavetto" || release.version != version
                || release.artifact != b"images:images:foundation"
            { return Err("unexpected Images camera release".into()); }
            Ok(())
        })?;
        if !self.core.matches_active_package(&subject, &manifest, b"images:images:foundation")? {
            return Err("unexpected Images camera declarations".into());
        }
        let mount = self.core.presentation().mount(&subject, runtime.scene(target)?.clone(), true)?;
        self.apps.insert(IMAGES, Mounted { target, subject, mount });
        Ok(())
    }

    fn change_board(&mut self, runtime: &mut Runtime, change: Value) -> Result<(), String> {
        let state_dir = self.core.data_dir(&self.apps[&BOARD].subject)?;
        let focus = if change["type"] == "collect" {
            change["entry"]["id"].as_str().map(|id| {
                if change["entry"]["kind"] == "article" {
                    id.to_owned()
                } else {
                    format!("excerpt:{id}")
                }
            })
        } else {
            None
        };
        let result = self.board.commit_model(runtime, self.apps[&BOARD].target, &state_dir, change);
        // The split view can change the source while Files is still open.
        // Retire only the pending offer, never a job that has already started.
        if self
            .picker
            .as_ref()
            .is_some_and(|p| !self.board.as_slice().contains(&p.reference))
        {
            self.cancel();
        }
        self.board_focus = focus;
        self.board_excerpt = None;
        result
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
        let want_app =
            if next_skin == Skin::deck() && self.bundled_sources.contains_key("shell-deck") {
                "shell-deck"
            } else {
                "shell"
            };
        if want_app != self.apps[&SHELL].subject.app() {
            let bundle = self
                .bundled_sources
                .get(want_app)
                .cloned()
                .ok_or_else(|| format!("skin bundle '{want_app}' unavailable"))?;
            let cand_target = start_vm(&mut self.core, runtime, want_app, bundle)?;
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
                let current = runtime.scene(self.shell())?;
                if current.find_by_public_id("nav-apps").is_some()
                    && workspace::initial_app(runtime, cand_target, self.apps[&HOME].target)?
                        != HOME
                {
                    return Err("incompatible workspace skin".into());
                }
                if cand_scene.find_by_public_id("app-surface").is_none()
                    || (next_skin == Skin::deck()
                        && cand_scene.find_by_public_id("aux-surface").is_none())
                {
                    return Err(format!("skin '{want_app}' failed surface contract probe"));
                }
                // The probe itself may have been the worker's final turn.
                runtime.subject(cand_target)?;
                let cand_sub = activate_core_app(&mut self.core, want_app)?;
                self.core
                    .presentation()
                    .switch_skin(&cand_sub, next_skin.clone(), |_| Ok(()))?;
                let home = self.core.presentation().mount_home(&cand_sub, cand_scene)?;
                Ok((cand_sub, home))
            })();
            match cand_probe {
                Ok((cand_sub, home_mount)) => {
                    // Keep the old mount routable until the replacement has
                    // persisted its selection and successfully mounted.
                    let old = self
                        .apps
                        .insert(
                            SHELL,
                            Mounted {
                                target: cand_target,
                                subject: cand_sub,
                                mount: home_mount,
                            },
                        )
                        .ok_or("missing workspace shell")?;
                    self.core.close(old.subject.app());
                    self.status = format!("Skin · {}", next_skin.as_str());
                    runtime.close(old.target)
                }
                Err(err) => {
                    self.core.close(want_app);
                    runtime.close(cand_target)?;
                    Err(err)
                }
            }
        } else {
            let shell_sub = self.apps[&SHELL].subject.clone();
            let home_scene = runtime.scene(self.apps[&SHELL].target)?.clone();
            self.core.presentation().switch_skin(
                &shell_sub,
                next_skin.clone(),
                |candidate_skin| {
                    if candidate_skin.as_str() == "bad" {
                        return Err("skin probe rejected".into());
                    }
                    if home_scene.find_by_public_id("app-surface").is_none()
                        && !(self.dashboard.section != workspace::Section::Home
                            && home_scene.find_by_public_id("nav-apps").is_some())
                    {
                        return Err("shell missing app-surface".into());
                    }
                    Ok(())
                },
            )?;
            let next_home = self
                .core
                .presentation()
                .mount_home(&shell_sub, home_scene)?;
            self.apps
                .get_mut(&SHELL)
                .ok_or("missing workspace shell")?
                .mount = next_home;
            self.status = format!("Skin · {}", next_skin.as_str());
            Ok(())
        }
    }

    fn read_progress(&mut self, id: String, page: usize) -> Result<(), String> {
        const SAVE_ERROR: &str = "Could not save the reading position.";
        let progress = Position { id, page };
        if !progress.valid(&self.articles) {
            return Err("invalid reading position".into());
        }
        let dir = self.core.data_dir(&self.apps[&READER].subject)?;
        if progress.save(&dir, self.feed.session_only()).is_err() {
            self.status = SAVE_ERROR.into();
        } else if self.status == SAVE_ERROR {
            self.status = "Ready".into();
        }
        Ok(())
    }

    fn apply(&mut self, runtime: &mut Runtime, owner: usize, action: Action) -> Result<(), String> {
        use Action::*;
        self.access.dismiss();
        self.books_update_review = None;
        // A renewed grant can reload Books state before dispatch.
        let selected_excerpt = match (owner, &action) {
            (BOOKS, BooksExport { index }) => self.media.books.export_snapshot(*index),
            _ => None,
        };
        let operation = self.storage_for_action(owner, &action)?;
        let add_tag_only = matches!(&action, ImagesAddTag { .. });
        #[cfg(target_os = "linux")]
        if owner == IMAGES {
            // A change of selection, an edit or a new import invalidates
            // even an approval for an identical preview.
            self.retire_image_selection();
        }
        match (owner, action) {
            (SHELL, DismissProviderAccess {}) if self.apps_visible() => {
                self.status = "Access unchanged.".into();
            }
            (SHELL, Workspace { section }) => self.open_section(section)?,
            (SHELL, Appearance { theme }) => self.set_appearance(runtime, theme)?,
            (SHELL, FollowActivityTask { id, revision }) => self.select_activity_row(&id, revision),
            (HOME, OpenWorkspaceApp { app }) => {
                self.open_launcher(&app)?;
                #[cfg(target_os = "android")]
                if self.reader_active() {
                    self.refresh_reader_appearance(runtime)?;
                }
            }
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
            (SHELL, InstallBundled { app }) => {
                self.restore_optional(runtime, &app, Restore::Install)?
            }
            (SHELL, EnableBundled { app }) => {
                self.restore_optional(runtime, &app, Restore::Enable)?
            }
            (SHELL, RetryBundled { app }) => {
                self.restore_optional(runtime, &app, Restore::Retry)?
            }
            (SHELL, nav @ (Reader | Board | Files | Home | Images | Books | Video)) => {
                let next = match nav {
                    Reader => READER,
                    Board => BOARD,
                    Files => FILES,
                    Home => HOME,
                    Images => IMAGES,
                    Books => BOOKS,
                    Video => VIDEO,
                    _ => READER,
                };
                self.open_app(next)?;
                // Android attaches the system document picker after the initial
                // workspace publication. Recheck it when opening Reader.
                #[cfg(target_os = "android")]
                if next == READER && self.reader_active() {
                    self.refresh_reader_appearance(runtime)?;
                }
            }
            (READER, ReadProgress { id, page }) => {
                self.read_progress(id, page)?;
            }
            (BOARD, BoardOpenEdit { id, grant }) => self.open_article_edit(&id, &grant)?,
            (BOARD, BoardSaveEdit { id, grant, session, revision, request, text }) => {
                self.save_article_edit(&id, &grant, &session, revision.as_deref(), request, text)?;
            }
            (BOARD, BoardWindow { intent }) => {
                if self.board_view.is_none() { return Err("Board paging unavailable".into()); }
                let view = self.board_page(runtime, intent)?.ok_or("Board paging unavailable")?;
                if view["accepted"] != true { self.status = "Board view changed. Check the selected entry and retry.".into(); }
            }
            (BOARD, RetryBoard) if self.board.unavailable() => {
                let dir = self.core.data_dir(&self.apps[&BOARD].subject)?;
                self.board = BoardState::load_with(runtime, self.apps[&BOARD].target, &dir);
                self.status = if self.board.unavailable() {
                    "Board unavailable. Check the saved collection."
                } else {
                    "Board recovered"
                }
                .into();
            }
            (BOARD, BoardReadExcerpt {id, offset}) => {
                if !self.provider_allowed(provider_access::Link::BooksCollect) || !self.permits_projection(BOOKS) {
                    return Err("Books sharing unavailable".into());
                }
                let text = self.board.excerpt(&id).and_then(|snapshot| snapshot["text"].as_str()).ok_or("excerpt unavailable")?;
                board_documents::fragment(text, offset, 16 * 1024)?;
                self.board_excerpt = Some((id, offset));
            }
            (READER, Collect { .. }) | (BOARD, Remove { .. } | SaveAs { .. })
                if self.board.unavailable() =>
            {
                self.active = BOARD;
                self.status = "Board unavailable. Check the saved collection and retry.".into();
            }
            (READER, Collect { id }) => {
                let index = reading::article_index(&self.articles, &id)
                    .ok_or("operation denied for this provider or task state")?;
                let board_provider = self.collect_provider()?;
                let lease = self.core.exchange().collect(
                    &self.apps[&READER].subject,
                    &board_provider,
                    &self.resources[index],
                    std::time::Duration::from_secs(300),
                )?;
                self.core.exchange().release(&lease);
                if self.board.full_for(&id) {
                    self.status = "The board is full. Remove an article and try again.".into();
                    return Ok(());
                }
                self.change_board(runtime, json!({"type":"collect", "entry":{"kind":"article", "id":id}}))?;
                self.status = "Added to board".into();
                if self.skin() != Skin::deck() {
                    self.active = BOARD;
                }
            }
            (BOARD, ReadCollected { id })
                if !self.board.unavailable()
                    && self.board.as_slice().contains(&id)
                    && reading::article_index(&self.articles, &id).is_some()
                    && self.provider_allowed(provider_access::Link::Collect) =>
            {
                self.publish_reader(runtime, Some(&id))?;
                self.open_app(READER)?;
            }
            (BOARD, Remove { id }) if self.board.as_slice().contains(&id) => {
                let key = if id.starts_with("excerpt:") {id} else {format!("article:{id}")};
                self.change_board(runtime, json!({"type":"remove", "key":key}))?;
                self.status = "Removed from board".into();
            }
            (BOARD, SaveAs { id }) if self.board.as_slice().contains(&id) && self.saving() => {
                self.active = FILES;
                self.status = "Save already in progress".into();
            }
            (BOARD, SaveAs { id }) if self.board.excerpt(&id).is_some() => {
                if self.picker.is_some() {self.cancel();}
                let board_storage = operation.ok_or(provider_storage::DENIED)?;
                if !self.provider_allowed(provider_access::Link::BooksCollect) {return Err("Books sharing is off".into());}
                let source_storage = self.provider_storage(BOOKS, ())?;
                let owner = self.apps.get(&BOOKS).ok_or("Books unavailable")?.subject.clone();
                let key = id.strip_prefix("excerpt:").ok_or("excerpt unavailable")?;
                let snapshot = self.board.excerpt(&id).cloned().ok_or("excerpt unavailable")?;
                let fresh = BooksState::load(&self.core.data_dir(&owner)?)?;
                if !fresh.has_excerpt_snapshot(key, &snapshot) {return Err("excerpt source changed".into());}
                let target = self.apps[&BOOKS].target;
                let document = board_documents::source_model(runtime, target, None,
                    Some(json!({"type":"collect","entry":{"kind":"excerpt","id":key,"snapshot":snapshot}})), None)?;
                let data = board_documents::source_model(runtime, target, Some(&document), None, Some(&id))?;
                if data.is_empty() || data.len() > storage::ARTICLE_LIMIT {
                    self.status = "This excerpt exceeds the Files save limit. The complete snapshot is unchanged; use Export excerpt in Books.".into();
                    return Ok(());
                }
                let board = self.core.resolve_dependency(&owner, Operation::Collect, 1)?;
                if board != self.apps[&BOARD].subject || !board_storage.permits(&board) || !source_storage.permits(&owner) {return Err(provider_storage::DENIED.into());}
                let files = self.mounted_save_recipient(&board)?;
                let resource = self.core.exchange().publish(&owner, &format!("{key}:export"), data)?;
                let admitted = (|| {
                    let lease = self.core.exchange().collect(&owner, &board, &resource, std::time::Duration::from_secs(300))?;
                    let request = self.core.exchange().delegate_save(&owner, &lease, &files)
                        .and_then(|()| self.core.exchange().request_save(&board, &files, &lease));
                    match request {Ok(request) => Ok((lease, request)), Err(error) => {self.core.exchange().release(&lease); Err(error)}}
                })();
                let (lease, request) = match admitted {Ok(pair) => pair, Err(error) => {let _ = self.core.exchange().unpublish(&owner, &resource); return Err(error)}};
                self.library.cancel();
                let title = snapshot["title"].as_str().unwrap_or("Excerpt");
                let (mut caption, end) = board_documents::fragment(title, 0, 512)?;
                if end < title.len() {caption.push('…');}
                #[cfg(target_os = "linux")]
                self.remote.begin_picker();
                self.picker = Some(Picker {reference: id.clone(), title:caption, storage:board_storage, link:provider_access::Link::BooksCollect, source_storage:Some((owner.clone(), source_storage)),
                    offer:Some((owner,resource)), lease, request});
                self.reconnected_save = None;
                self.recovered_task = None;
                self.receipt = None;
                self.snapshot = None;
                self.active = FILES;
                self.status = "Choose a destination".into();
            }
            (BOARD, SaveAs { id }) if self.board.as_slice().contains(&id) => {
                if self.picker.is_some() {self.cancel();}
                let Some(index) = reading::article_index(&self.articles, &id) else {
                    self.status = "Source changed or missing. Reopen the article in Reader.".into();
                    return Ok(());
                };
                let storage = operation.ok_or(provider_storage::DENIED)?;
                let board_provider = self.collect_provider()?;
                let files_provider = self.save_provider()?;
                let lease = self.core.exchange().collect(
                    &self.apps[&READER].subject,
                    &board_provider,
                    &self.resources[index],
                    std::time::Duration::from_secs(300),
                )?;
                let req = self
                    .core
                    .exchange()
                    .delegate_save(&self.apps[&READER].subject, &lease, &files_provider)
                    .and_then(|()| {
                        self.core
                            .exchange()
                            .request_save(&board_provider, &files_provider, &lease)
                    });
                match req {
                    Ok(request) => {
                        self.library.cancel();
                        let original = self.articles[index].title.as_str();
                        let title = self
                            .board_view
                            .as_ref()
                            .and_then(|view| board_article_label(view, &id, original))
                            .unwrap_or(original)
                            .to_owned();
                        #[cfg(target_os = "linux")]
                        self.remote.begin_picker();
                        if let Some(previous) = self.picker.replace(Picker {
                            reference: id.clone(),
                            title,
                            link: provider_access::Link::Collect,
                            source_storage: None,
                            offer: None,
                            storage,
                            lease,
                            request,
                        }) {
                            self.core.exchange().release(&previous.lease);
                        }
                        self.reconnected_save = None;
                        self.recovered_task = None;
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
                let active_id = active_id.clone();
                if self.request_save_stop()? {
                    self.status = "Cancelling…".into();
                }
                let Some(snap) = self.save_snapshot(&files_sub, &active_id)? else {
                    return Ok(());
                };
                self.last_task_rev = snap.revision;
                self.snapshot = Some(task_to_json(&snap));
            }
            (FILES, choice @ (Documents | Archive)) if !self.saving() => {
                self.picker.as_ref().ok_or("no save request")?;
                let files_provider = self.save_provider()?;
                let board_sub = self.apps[&BOARD].subject.clone();
                let registered = match self.register_pending_save(runtime, &board_sub, &files_provider) {
                    Ok(request) => request,
                    Err(reason) => {
                        self.cancel();
                        self.receipt = Some(Receipt::Failed { reason: reason.into() });
                        self.status = reason.into();
                        return Ok(());
                    }
                };
                let Some(picker) = self.picker.take() else {
                    if let Some(request) = registered {
                        request.discard(&mut self.core, &board_sub)?;
                    }
                    return Err("no save request".into());
                };
                if !picker.storage.permits(&board_sub) || picker.source_storage.as_ref().is_some_and(|(owner,lease)| !lease.permits(owner)) {
                    self.core.exchange().release(&picker.lease);
                    if let Some((owner,resource)) = &picker.offer {let _ = self.core.exchange().unpublish(owner,resource);}
                    if let Some(request) = registered { request.discard(&mut self.core, &board_sub)?; }
                    return Err(provider_storage::DENIED.into());
                }
                let result = self
                    .core
                    .exchange()
                    .accept_save(&files_provider, picker.request);
                self.core.exchange().release(&picker.lease);
                if let Some((owner,resource)) = &picker.offer {let _ = self.core.exchange().unpublish(owner,resource);}
                let data = match result {
                    Ok(bytes) => bytes,
                    Err(reason) => {
                        if let Some(request) = registered { request.discard(&mut self.core, &board_sub)?; }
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
                let recovery_access = self.save_recovery_access();
                let queued = queue_save_with_storage(
                    &mut self.core,
                    &board_sub,
                    &files_provider,
                    picker.storage,
                    &self.root,
                    folder,
                    data,
                    picker.source_storage,
                    recovery_access,
                    registered.as_ref(),
                );
                let (task_id, rel_file) = match queued {
                    Ok(job) => job,
                    Err(reason) => {
                        if let Some(request) = registered {
                            // Acceptance consumes the reservation. Discard only
                            // a request that did not reach that boundary.
                            let _ = request.discard(&mut self.core, &board_sub);
                        }
                        self.receipt = Some(Receipt::Failed {
                            reason: reason.into(),
                        });
                        self.status = reason.into();
                        return Ok(());
                    }
                };
                self.active_admission = registered.map(save::admission::Pending::into_positions);
                if let (Some(_), Some(report)) = (&self.active_admission, &mut self.registration_observer) {
                    report(&board_sub, &files_provider);
                }
                self.active_source = Some(picker.link);
                self.active_task = Some((task_id.clone(), rel_file));
                let Some(snap) = self.save_snapshot(&files_provider, &task_id)? else {
                    return Ok(());
                };
                self.last_task_rev = snap.revision;
                self.snapshot = Some(task_to_json(&snap));
                self.status = "Saving…".into();
                self.refresh_reader_appearance(runtime)?;
            }
            (HOME, HomeAdd { provider }) => {
                let dir = self.core.data_dir(&self.apps[&HOME].subject)?;
                self.home.add(&dir, &provider)?;
                self.status = format!("Home · {}", self.home.status);
            }
            (HOME, HomeEdit { edit, id }) => {
                let dir = self.core.data_dir(&self.apps[&HOME].subject)?;
                self.home.edit(&dir, &edit, id)?;
                self.status = format!("Home · {}", self.home.status);
            }
            (HOME, HomeReset) => {
                let dir = self.core.data_dir(&self.apps[&HOME].subject)?;
                self.home.reset(&dir)?;
                self.status = format!("Home · {}", self.home.status);
            }
            #[cfg(target_os = "android")]
            (IMAGES, ImagesCapture {}) if self.active == IMAGES && self.camera.is_none() => {
                self.camera = Some(android_camera::capture(&self.core, &self.apps[&IMAGES].subject)?);
                self.media.images.status = "Waiting for camera".into();
            }
            (IMAGES, ImagesImport { path }) => {
                let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
                let cache = self.core.app_cache_dir("images")?;
                let root = self.root.clone();
                self.media.images.import(&business, &cache, &root, &path)?;
                self.status = format!("Images · {}", self.media.images.status);
            }
            #[cfg(target_os = "linux")]
            (IMAGES, ImagesSelect { id, generation }) => {
                self.select_image(id.as_deref(), generation)?;
                self.status = format!("Images · {}", self.media.images.status);
            }
            #[cfg(not(target_os = "linux"))]
            (IMAGES, ImagesSelect { id }) => {
                let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
                self.media.images.select(&business, &id)?;
                self.status = format!("Images · {}", self.media.images.status);
            }
            (IMAGES, ImagesEdit { id, edit }) => {
                let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
                let cache = self.core.app_cache_dir("images")?;
                self.media.images.edit(&business, &cache, &id, &edit)?;
                self.status = format!("Images · {}", self.media.images.status);
            }
            (IMAGES, ImagesTag { id, tag } | ImagesAddTag { id, tag }) => {
                let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
                let result = if add_tag_only {
                    self.media.images.add_tag(&business, &id, &tag)
                } else {
                    self.media.images.tag(&business, &id, &tag).map(|()| true)
                };
                match result {
                    Ok(true) => self.status = format!("Images · {}", self.media.images.status),
                    Ok(false) => {}
                    Err(error) => {
                        self.media.images.status = "Could not save tags. Your draft is kept. Retry when storage is available.".into();
                        self.status = format!("Images · {}", self.media.images.status);
                        if let Err(publication) = self.publish(runtime) {
                            return Err(format!("{error}; could not publish failure notice: {publication}"));
                        }
                        return Err(error);
                    }
                }
            }
            #[cfg(target_os = "linux")]
            (IMAGES, ImagesCollection { id, collection, member }) => {
                let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
                if self.media.images.set_collection(&business, &id, &collection, member)? {
                    self.status = format!("Images · {}", self.media.images.status);
                }
            }
            #[cfg(target_os = "linux")]
            (IMAGES, ImagesExport { id, copy: false }) => {
                self.export_image(runtime, &id, false, operation.ok_or(provider_storage::DENIED)?)?;
            }
            #[cfg(not(target_os = "linux"))]
            (IMAGES, ImagesExport { id }) => {
                let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
                self.media.images.export(&self.core, &business, &id)?;
                self.status = format!("Images · {}", self.media.images.status);
            }
            (IMAGES, ImagesRemove { id }) => {
                let business = self.core.data_dir(&self.apps[&IMAGES].subject)?;
                self.media.images.remove(&business, &id)?;
                self.status = format!("Images · {}", self.media.images.status);
            }
            (BOOKS, BooksImport { path }) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                let root = self.root.clone();
                self.media.books.import(&business, &root, &path)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (BOOKS, BooksSelect { id }) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                self.media.books.select(&business, &id)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (BOOKS, BooksSearch { id, revision, token, query }) => {
                if query.is_empty() || query.len() > 1024 || token == 0 || token > 9_007_199_254_740_991 {
                    return Err("invalid book search".into());
                }
                self.book_scan = Some(BookScan { id, revision, token, query, offset:0, within:0,
                    target:self.apps[&BOOKS].target, storage:operation.ok_or(provider_storage::DENIED)? });
            }
            (BOOKS, BooksCancelSearch) => { self.book_scan = None; }
            (BOOKS, StoreViewPreferences { expected, value }) => {
                let lease = operation.as_ref().ok_or(provider_storage::DENIED)?;
                self.store_view_preferences(owner, expected, value, lease)?;
                self.media.books.status = "View settings saved".into();
                self.status = self.media.books.status.clone();
            }
            (BOOKS, BooksLocate { id, revision, position }) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                self.media.books.locate(&business, &id, &revision, position)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (BOOKS, BooksAnnotation { id, revision, position, expected, value }) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                self.media.books.store_annotation(&business, &id, &revision, position, expected, value)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (BOOKS, BooksPage { delta }) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                self.media.books.page(&business, delta)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (
                BOOKS,
                BooksBookmark {
                    id,
                    position,
                    bookmarks,
                },
            ) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                self.media
                    .books
                    .store_bookmarks(&business, &id, position, bookmarks)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (
                BOOKS,
                BooksExcerpt {
                    revision,
                    position,
                    index,
                },
            ) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                self.media
                    .books
                    .append_excerpt(&business, &revision, position, index)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (BOOKS, BooksCollect {index, key}) => {
                if !self.provider_allowed(provider_access::Link::BooksCollect) { return Err("Books sharing is off".into()); }
                let source_storage = operation.ok_or(provider_storage::DENIED)?;
                let board_storage = self.provider_storage(BOARD, ())?;
                let owner = self.apps[&BOOKS].subject.clone();
                let board = self.core.resolve_dependency(&owner, Operation::Collect, 1)?;
                if board != self.apps[&BOARD].subject {return Err("Board provider changed".into());}
                let fresh = BooksState::load(&self.core.data_dir(&owner)?)?;
                let snapshot = fresh.excerpt_snapshot(index, &key)?;
                let resource = self.core.exchange().publish(&owner, &key, serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?)?;
                let collected = self.core.exchange().collect(&owner, &board, &resource, std::time::Duration::from_secs(300));
                let lease = match collected {
                    Ok(lease) => lease,
                    Err(error) => {let _ = self.core.exchange().unpublish(&owner, &resource); return Err(error);}
                };
                self.core.exchange().release(&lease);
                // The Board owns the accepted snapshot, not a permanent Core
                // resource. Retire this short-lived structured offer so a long
                // collection cannot exhaust Books' resource-count budget.
                self.core.exchange().unpublish(&owner, &resource)?;
                if !source_storage.permits(&owner) || !board_storage.permits(&board) {return Err(provider_storage::DENIED.into());}
                self.change_board(runtime, json!({"type":"collect", "entry":{"kind":"excerpt","id":key,"snapshot":snapshot}}))?;
                self.board_excerpt = Some((format!("excerpt:{key}"), 0));
                self.status = "Excerpt added to board".into();
                self.active = BOARD;
            }
            (BOOKS, BooksExport { index }) => {
                let excerpt = selected_excerpt.ok_or("excerpt unavailable")?;
                let lease = operation.ok_or(provider_storage::DENIED)?;
                let app = &self.apps[&BOOKS];
                let subject = &app.subject;
                let target = app.target;
                let generation = runtime.subject(target)?.clone();
                let business = self.core.data_dir(subject)?;
                let check = |runtime: &Runtime, books: &BooksState| -> Result<(), String> {
                    let authorized = || {
                        lease.permits(subject)
                            && runtime.subject(target).is_ok_and(|live| live == &generation)
                    };
                    if !authorized() {
                        return Err(provider_storage::DENIED.into());
                    }
                    books.check_export_snapshot(&business, index, &excerpt)?;
                    authorized().then_some(()).ok_or_else(|| provider_storage::DENIED.into())
                };

                check(runtime, &self.media.books)?;
                // Confirm the public operation with synthetic data before sending the selection.
                const PROBE_TEXT: &str = "Cavetto Books export probe";
                let probe = json!({"type":"book_export_excerpt","value":{
                    "title":"", "chapter":"", "passage":"1", "revision":"0".repeat(64),
                    "text":PROBE_TEXT,
                }});
                if !runtime.message(target, &probe).is_ok_and(|reply| {
                    reply.as_str().is_some_and(|text| {
                        text.strip_prefix(PROBE_TEXT).is_some_and(|rest| rest.starts_with('\n'))
                    })
                }) {
                    return Err("Open the current Books interface to export this excerpt.".into());
                }

                check(runtime, &self.media.books)?;
                let message = json!({"type":"book_export_excerpt","value":{
                    "title":excerpt["title"], "chapter":excerpt["chapter"],
                    "passage":excerpt["passage"].to_string(), "revision":excerpt["revision"],
                    "text":excerpt["text"],
                }});
                let reply = runtime.message(target, &message)?;
                check(runtime, &self.media.books)?;
                let text = reply.as_str().filter(|text| !text.is_empty())
                    .ok_or("Could not format the saved excerpt.")?;
                self.media.books.export_formatted(&self.core, &business, subject.installation(), text.as_bytes(), |books| {
                    check(runtime, books)
                })?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            #[cfg(target_os = "linux")]
            (BOOKS, BooksRemoveExcerpt { index, key, epoch }) => {
                let lease = operation.ok_or(provider_storage::DENIED)?;
                let grant = self.grant_revision(BOOKS).ok_or(provider_storage::DENIED)?;
                let app = &self.apps[&BOOKS];
                let subject = &app.subject;
                let generation = runtime.subject(app.target)?.clone();
                let business = self.core.data_dir(subject)?;
                self.media.books.remove_excerpt(
                    &business, index, &key, &epoch, (subject.generation(), grant),
                    || lease.permits(subject) && runtime.subject(app.target).is_ok_and(|live| live == &generation),
                )?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (BOOKS, BooksRemove { id }) => {
                let business = self.core.data_dir(&self.apps[&BOOKS].subject)?;
                self.media.books.remove(&business, &id)?;
                self.status = format!("Books · {}", self.media.books.status);
            }
            (VIDEO, VideoImport { path }) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                let root = self.root.clone();
                self.media.videos.import(&business, &root, &path)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoSelect { id }) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                self.media.videos.select(&business, &id)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoPlay) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                let root = self.root.clone();
                if self.media.videos.has_player() {
                    self.media.videos.play(&business, &root)?;
                } else {
                    self.start_video(|video| {
                        video.play(&business, &root)?;
                        video
                            .stream()
                            .cloned()
                            .ok_or_else(|| "missing video output".into())
                    })?;
                }
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoPause) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                let root = self.root.clone();
                self.media.videos.pause(&business, &root)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoSeek { position }) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                let root = self.root.clone();
                self.media.videos.seek(&business, &root, position)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoNext) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                self.media.videos.step(&business, 1)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoPrevious) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                self.media.videos.step(&business, -1)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoSubtitleFile { path }) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                self.media
                    .videos
                    .subtitle_file(&business, &self.root, &path)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoSubtitle { text }) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                self.media.videos.subtitle(&business, &text)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoSubtitleClear) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                self.media.videos.clear_subtitle(&business)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (VIDEO, VideoRemove { id }) => {
                let business = self.core.data_dir(&self.apps[&VIDEO].subject)?;
                self.media.videos.remove(&business, &id)?;
                self.status = format!("Video · {}", self.media.videos.status);
            }
            (FILES, ImportFiles {}) => self.begin_library(true)?,
            (FILES, OpenHomeFolder {}) => self.begin_library(false)?,
            (FILES, CancelImport {}) if self.library.request.is_some() => self.library.cancel(),
            (FILES, CleanupCaches) if !self.saving() => {
                let Ok(receipt) = self.core.cleanup_storage(CleanupScope::AllCaches) else {
                    // Earlier directories may already be empty. Refresh Files before
                    // returning the error because dispatch skips its normal publish.
                    let message = "Cache cleanup incomplete. Check folder access and retry. Home preserved.";
                    self.status = message.into();
                    self.publish(runtime)?;
                    return Err(message.into());
                };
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
        #[cfg(target_os = "linux")]
        self.remote.begin_picker();
        if let Some(picker) = self.picker.take() {
            self.core.exchange().release(&picker.lease);
            if let Some((owner, resource)) = &picker.offer {let _ = self.core.exchange().unpublish(owner, resource);}
        }
        self.receipt = Some(Receipt::Cancelled);
        self.status = "Save cancelled".into();
    }

    fn poll_book_scan(&mut self, runtime: &mut Runtime) -> Result<bool, String> {
        let Some(mut scan) = self.book_scan.take() else { return Ok(false) };
        let Some(owner) = self.apps.get(&BOOKS) else { return Ok(false) };
        if owner.target != scan.target { return Ok(false); }
        let result = if (self.active == BOOKS || self.companion() == Some(BOOKS))
            && self.dashboard.section == workspace::Section::Home && scan.storage.permits(&owner.subject) {
            self.core.data_dir(&owner.subject).and_then(|dir|
                self.media.books.read_passages(&dir, &scan.id, &scan.revision, scan.offset, scan.within))
        } else { Err("book read cancelled".into()) };
        let mut chunk = match result {
            Ok(chunk) => chunk,
            Err(_) => json!({"error":"book read unavailable"}),
        };
        chunk["id"] = json!(scan.id);
        chunk["revision"] = json!(scan.revision);
        chunk["token"] = json!(scan.token);
        chunk["query"] = json!(scan.query);
        if serde_json::to_vec(&chunk).map_err(|error| error.to_string())?.len() > 128 * 1024 {
            return Err("book read response exceeds transport limit".into());
        }
        let accepted = runtime.message(scan.target, &json!({"type":"book_passages", "value":chunk}))?;
        if accepted == json!(true) && chunk.get("error").is_none() {
            let count = chunk["passages"].as_array().map_or(0, Vec::len);
            scan.offset = chunk["next"].as_u64().unwrap_or(0) as usize;
            scan.within = chunk["nextWithin"].as_u64().unwrap_or(0) as usize;
            if count > 0 && scan.offset < chunk["total"].as_u64().unwrap_or(0) as usize {
                self.book_scan = Some(scan);
            }
        }
        Ok(true)
    }

    pub fn poll(&mut self, runtime: &mut Runtime) -> Result<bool, String> {
        #[cfg(target_os = "linux")]
        let remote_changed = self.poll_remote_check();
        // A decoder transition must never starve completion of a save.
        let changed = self.poll_video();
        #[cfg(target_os = "linux")]
        let changed = remote_changed || changed || self.image_approval_expired() || self.image_removal_expired();
        #[cfg(target_os = "android")]
        let changed = self.poll_camera() || changed;
        let library = self.poll_library();
        let feed = self.poll_feed(runtime)?;
        let book = self.poll_book_scan(runtime)?;
        if self.poll_save(runtime)?
            || changed
            || library
            || feed
            || book
            || self.storage_expired()
            || self.detached_optional().is_some()
        {
            self.publish(runtime)?;
            return Ok(true);
        }
        Ok(false)
    }

    #[cfg(target_os = "android")]
    fn poll_camera(&mut self) -> bool {
        let Some(session) = &self.camera else { return false };
        let foreground = self.active == IMAGES && self.dashboard.section == workspace::Section::Home;
        let mounted = self.apps.get(&IMAGES).map(|app| &app.subject);
        let std::task::Poll::Ready(status) = session.poll(&self.core, foreground, mounted) else {
            return false;
        };
        self.camera = None;
        if let Some(status) = status {
            self.media.images.status = status.into();
        }
        true
    }

    fn poll_video(&mut self) -> bool {
        if !self.media.videos.has_player() {
            self.release_video_access();
            return false;
        }
        if self.active != VIDEO
            || self.dashboard.section != workspace::Section::Home
            || !self.video_access_live()
        {
            self.media.videos.stop();
            self.release_video_access();
            self.media.videos.status = "Playback stopped. Check video access.".into();
            self.status = self.media.videos.status.clone();
            return true;
        }
        let result = self
            .apps
            .get(&VIDEO)
            .ok_or_else(|| "video unavailable".to_string())
            .and_then(|app| self.core.data_dir(&app.subject))
            .and_then(|dir| self.media.videos.poll(&dir));
        if result.is_err() || !self.media.videos.has_player() {
            self.release_video_access();
        }
        match result {
            Ok(false) => false,
            Ok(true) => {
                self.status = format!("Video · {}", self.media.videos.status);
                true
            }
            Err(_) => {
                self.media.videos.stop();
                self.media.videos.status =
                    "Playback stopped. Check file access and free space.".into();
                self.status = self.media.videos.status.clone();
                true
            }
        }
    }

    fn poll_save(&mut self, runtime: &mut Runtime) -> Result<bool, String> {
        let Some((ref task_id, _)) = self.active_task else {
            return Ok(false);
        };
        let files_provider = if self.signed_save.is_some() {
            // The receiver slot is fixed until this task is terminal.
            let provider = &self.apps[&FILES].subject;
            if !provider.is_live() {
                self.mark_save_unknown();
                return Ok(true);
            }
            provider.clone()
        } else {
            self.save_provider()?
        };
        let task_id = task_id.clone();
        let Some(snap) = self.save_snapshot(&files_provider, &task_id)? else {
            return Ok(true);
        };
        if !snap.is_terminal() {
            if snap.revision == self.last_task_rev {
                return Ok(false);
            }
            self.last_task_rev = snap.revision;
            self.snapshot = Some(task_to_json(&snap));
            return Ok(match self.dashboard.section {
                workspace::Section::Activity => true,
                workspace::Section::Home => {
                    self.primary_home() || self.active == FILES || self.companion() == Some(FILES)
                }
                _ => false,
            });
        }
        #[cfg(target_os = "linux")]
        if self.remote.waiting_for_writer(&task_id) {
            return Ok(false);
        }
        let (_, rel_file) = self.active_task.take().unwrap();
        self.active_admission = None;
        self.active_source = None;
        self.last_task_rev = snap.revision;
        self.snapshot = Some(task_to_json(&snap));
        #[cfg(target_os = "linux")]
        if self.finish_remote(&task_id, &snap.status) {
            self.refresh_reader_appearance(runtime)?;
            return Ok(true);
        }
        let receipt = receipt_from_status(&rel_file, &snap.status);
        if matches!(receipt, Receipt::Unknown) {
            self.recovered_task = Some(task_id);
        }
        self.status = match &receipt {
            Receipt::Saved { .. } => "Saved. Open Files for the receipt.".into(),
            Receipt::Conflict { .. } => "Already exists. Existing file unchanged.".into(),
            Receipt::Failed { .. } => "Save failed".into(),
            Receipt::Cancelled => "Save cancelled".into(),
            _ => "Save result unknown. Check Files.".into(),
        };
        self.receipt = Some(receipt);
        self.refresh_reader_appearance(runtime)?;
        Ok(true)
    }
}

#[cfg(test)]
mod permissions;

#[cfg(test)]
mod books_export_tests {
    use super::*;

    fn sources() -> Result<Sources, String> {
        let script = r#"
            cavettoEmit(JSON.stringify([
                ["create",1,"fragment","",""], ["create",2,"element","button",""],
                ["attr",2,"id","books"], ["insert",1,2,null]
            ]));
            let refuse = false;
            const messages = [];
            globalThis.__cavettoReceive = ({type,value}) => {
                if (type === "test_messages") return JSON.stringify(messages);
                if (type === "test_refuse") { refuse = true; return "null"; }
                if (type !== "book_export_excerpt") return "null";
                const {title, chapter, passage, revision, text} = value;
                messages.push({keys:Object.keys(value).sort(), text, passage});
                if (refuse) return "null";
                return JSON.stringify(text + "\n\n— " + title + " · " + chapter +
                    " · passage " + passage + " · SHA-256 " + revision + "\n");
            };
        "#;
        let manifest = json!({
            "artifact_id": "books:release",
            "artifact_digest": sha256_hex(script.as_bytes()),
        });
        let mut sources = permissions::dashboard_sources();
        sources.bundles[BOOKS] = Bundle::from_trusted_manifest(&manifest.to_string(), script.into())?;
        Ok(sources)
    }

    #[test]
    fn native_books_export_without_marker_keeps_legacy_bytes() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let spaces = Workspace::native_spaces(home.clone(), temp.path().join("system"))?;
        let mut runtime = Runtime::new_with_spaces(spaces.clone(), std::time::Duration::from_secs(30))?;
        let mut initial = Workspace::start_with_spaces(&mut runtime, sources()?, spaces.clone())?;
        fs::write(home.join("source.txt"), "Synthetic source").unwrap();
        initial.apply(&mut runtime, SHELL, Action::Books)?;
        initial.apply(&mut runtime, BOOKS, Action::BooksImport { path: "source.txt".into() })?;
        let state = initial.provider_payload(BOOKS)?.ok_or("missing Books projection")?;
        initial.apply(&mut runtime, BOOKS, Action::BooksAnnotation {
            id: state["current"]["id"].as_str().ok_or("missing book id")?.into(),
            revision: state["current"]["revision"].as_str().ok_or("missing book revision")?.into(),
            position: 0,
            expected: Value::Null,
            value: json!({"note":"private annotation fixture"}),
        })?;

        // Populate the historical index shape before the production host reloads it.
        let business = initial.core.data_dir(&initial.apps[&BOOKS].subject)?;
        let index = business.join("books.json");
        let mut legacy: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
        let unit = "第一行\r\n第二行 e\u{301} 🙂";
        let text = unit.repeat((512 * 1024) / unit.len() + 1);
        let revision = "a".repeat(64);
        legacy["excerpts"] = json!([{
            "title": "旧书 \"原题\" 🙂", "chapter": "旧章", "passage": 1,
            "revision": revision, "text": text,
        }]);
        fs::write(&index, serde_json::to_vec(&legacy).unwrap()).unwrap();
        initial.close(&mut runtime);

        let mut app = Workspace::start_with_spaces(&mut runtime, sources()?, spaces)?;
        app.apply(&mut runtime, SHELL, Action::Books)?;
        app.apply(&mut runtime, BOOKS, Action::BooksExport { index: 0 })?;

        let expected = format!(
            "{text}\n\n— 旧书 \"原题\" 🙂 · 旧章 · passage 1 · SHA-256 {revision}\n"
        );
        assert_eq!(expected.len(), 524_417);
        let digest = sha256_hex(expected.as_bytes());
        let relative = format!("Documents/books/excerpt-{}.md", &digest[..12]);
        let file = home.join(&relative);
        assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
        let checkpoint: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
        assert_eq!(checkpoint["receipt"], json!({
            "status": "saved", "file": relative, "bytes": expected.len(), "sha256": digest,
        }));
        assert_eq!(checkpoint["excerpts"], legacy["excerpts"]);
        assert_eq!(checkpoint["annotations"], legacy["annotations"]);

        let target = app.apps[&BOOKS].target;
        let captured = runtime.message(target, &json!({"type":"test_messages"}))?;
        let keys = ["chapter", "passage", "revision", "text", "title"];
        assert_eq!(captured, json!([
            {"keys": keys, "text": "Cavetto Books export probe", "passage": "1"},
            {"keys": keys, "text": text, "passage": "1"},
        ]));

        let owner = app.apps[&BOOKS].subject.clone();
        app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
        let mut replaced = checkpoint;
        replaced["excerpts"][0]["text"] = json!("replacement at the same index");
        let replaced = serde_json::to_vec(&replaced).unwrap();
        fs::write(&index, &replaced).unwrap();
        app.core.gateway(&owner)?.grant(owner.generation(), "storage.app",
            serde_json::from_value(json!({"kind":"session"})).unwrap())?;
        assert_eq!(
            app.apply(&mut runtime, BOOKS, Action::BooksExport { index: 0 }).unwrap_err(),
            "excerpt changed",
        );

        let target = app.apps[&BOOKS].target;
        runtime.message(target, &json!({"type":"test_refuse"}))?;
        assert_eq!(
            app.apply(&mut runtime, BOOKS, Action::BooksExport { index: 0 }).unwrap_err(),
            "Open the current Books interface to export this excerpt.",
        );
        let messages = runtime.message(target, &json!({"type":"test_messages"}))?;
        assert_eq!(messages.as_array().unwrap().len(), 3);
        assert_eq!(messages[2], captured[0]);

        app.core.gateway(&owner)?.revoke(owner.generation(), "storage.app")?;
        assert_eq!(
            app.apply(&mut runtime, BOOKS, Action::BooksExport { index: 0 }).unwrap_err(),
            provider_storage::DENIED,
        );
        assert_eq!(runtime.message(target, &json!({"type":"test_messages"}))?, messages);
        assert_eq!(fs::read(&index).unwrap(), replaced);
        assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
        assert_eq!(fs::read_dir(home.join("Documents/books")).unwrap().count(), 1);
        app.close(&mut runtime);
        Ok(())
    }
}

#[cfg(test)]
mod android_images_upgrade_tests;

#[cfg(test)]
mod video_binding_tests;

#[cfg(all(test, feature = "devtools"))]
mod input_tests;

#[cfg(feature = "devtools")]
mod paused;


#[cfg(test)]
mod board_pagination_tests {
    use super::*;

    fn click(app: &mut Workspace, runtime: &mut Runtime, id: &str) -> Result<(), String> {
        let scene = app.scene();
        let node = scene
            .find_by_public_id(id)
            .ok_or_else(|| format!("missing Native control {id}"))?;
        let event: HostEvent = serde_json::from_value(json!({
            "event_id":1,"event_type":"click","target_node_id":node,"public_id":id,
            "window_id":"board-native-contract","scene_revision":scene.revision(),"phase":"target",
            "value":null,"pointer_capture":false,"sequence":1,"timestamp_monotonic_ns":0
        }))
        .map_err(|error| error.to_string())?;
        app.dispatch(runtime, &[event])
            .map_err(|error| format!("{id}: {error}"))
    }

    #[test]
    #[ignore = "requires current Foundation debug bundles including shell-deck"]
    fn native_files_replaces_pending_offers_and_releases_every_old_lease() -> Result<(), String> {
        let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let feed = temp.path().join("namesakes.xml");
        fs::write(&feed, r#"<rss><channel><title>Board</title>
            <item><guid>b</guid><title>Project log</title><description>Body B</description></item>
            <item><guid>a</guid><title>Project log</title><description>Body A</description></item>
            </channel></rss>"#).map_err(|error| error.to_string())?;
        let sources = Sources::load(&root.join("dist"), "debug", &feed)?;
        let [b, a] = sources.articles.as_slice() else {
            return Err("expected two same-title articles".into());
        };
        assert_eq!(a.title, b.title);
        assert_ne!(a.bytes, b.bytes);
        let expected = b.bytes.clone();
        let final_id = b.id.clone();
        let first_id = a.id.clone();
        let home = temp.path().join("home");
        fs::create_dir(&home).map_err(|error| error.to_string())?;
        let mut runtime = Runtime::new(temp.path().join("runtime"), std::time::Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, sources, home.clone())?;
        for control in ["nav-reader", "skin-deck", "collect", "article-next", "collect", "save-as"] {
            click(&mut app, &mut runtime, control)?;
        }
        assert_eq!(app.picker.as_ref().ok_or("missing first offer")?.reference, first_id);
        let board = app.collect_provider()?;
        let files = app.save_provider()?;
        let mut retired = Vec::new();
        for wanted in [&final_id, &first_id, &final_id] {
            let lease = app.picker.as_ref().ok_or("missing pending offer")?.lease.clone();
            let request = app.core.exchange().request_save(&board, &files, &lease)?;
            click(&mut app, &mut runtime, "board-next")?;
            assert_eq!(app.board_view.as_ref().ok_or("missing Board page")?["selected"]["id"], *wanted);
            click(&mut app, &mut runtime, "save-as")?;
            let pending = app.picker.as_ref().ok_or("missing replacement offer")?;
            assert_eq!(&pending.reference, wanted);
            assert_ne!(pending.lease, lease);
            assert!(app.core.exchange().read(&board, &lease).is_err());
            assert!(app.core.exchange().accept_save(&files, request).is_err());
            retired.push(lease);
            assert!(!app.saving() && app.receipt.is_none());
            assert!(app.core.tasks().history(&board)?.is_empty());
            assert!(storage::files(&home).map_err(|error| error.to_string())?.is_empty());
        }
        let pending = app.picker.as_ref().ok_or("missing last offer")?;
        let request = app.core.exchange().request_save(&board, &files, &pending.lease)?;
        assert_eq!(app.core.exchange().accept_save(&files, request)?, expected);
        click(&mut app, &mut runtime, "save-documents")?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.saving() && std::time::Instant::now() < deadline {
            app.poll(&mut runtime)?;
            std::thread::yield_now();
        }
        let Some(Receipt::Saved { file, sha256, bytes }) = app.receipt.as_ref() else {
            return Err("missing verified receipt for the last offer".into());
        };
        assert!(!app.saving() && app.picker.is_none());
        assert_eq!(file, &format!("Documents/article-{}.txt", &final_id[..16]));
        assert_eq!(storage::files(&home).map_err(|error| error.to_string())?, vec![file.clone()]);
        let actual = fs::read(home.join(file)).map_err(|error| error.to_string())?;
        assert_eq!(actual, expected);
        assert_eq!(*bytes, actual.len());
        assert_eq!(sha256, &final_id);
        assert_eq!(sha256_hex(&actual), final_id);
        assert_eq!(app.core.tasks().history(&board)?.len(), 1);
        for lease in retired {
            assert!(app.core.exchange().read(&board, &lease).is_err());
            assert!(app.core.exchange().request_save(&board, &files, &lease).is_err());
        }
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    #[ignore = "requires current Foundation debug bundles including shell-deck"]
    fn native_files_keeps_pending_article_after_namesake_removal_and_layout_switch(
    ) -> Result<(), String> {
        let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let feed = temp.path().join("namesakes.xml");
        fs::write(
            &feed,
            r#"<rss version="2.0"><channel><title>Board</title>
            <item><guid>b</guid><title>Project log</title><description>Body B</description></item>
            <item><guid>a</guid><title>Project log</title><description>Body A</description></item>
            </channel></rss>"#,
        )
        .map_err(|error| error.to_string())?;
        let sources = Sources::load(&root.join("dist"), "debug", &feed)?;
        let [b, a] = sources.articles.as_slice() else {
            return Err("expected two same-title articles".into());
        };
        assert_eq!(a.title, b.title);
        assert_ne!(a.bytes, b.bytes);
        let expected = a.bytes.clone();
        let id = a.id.clone();
        let removed = b.id.clone();
        let home = temp.path().join("home");
        fs::create_dir(&home).map_err(|error| error.to_string())?;
        let mut runtime = Runtime::new(
            temp.path().join("runtime"),
            std::time::Duration::from_secs(30),
        )?;
        let mut app = Workspace::start(&mut runtime, sources, home.clone())?;
        for control in [
            "nav-reader",
            "skin-deck",
            "collect",
            "article-next",
            "collect",
            "save-as",
        ] {
            click(&mut app, &mut runtime, control)?;
        }
        assert_eq!(app.skin(), Skin::deck());
        let picker = app.picker.as_ref().ok_or("missing original confirmation")?;
        assert_eq!(picker.reference, id);
        let lease = picker.lease.clone();
        let label = picker.title.clone();
        assert!(label.starts_with(&id[..16]));

        // No second Save As. The same pending choice must survive both transitions.
        click(&mut app, &mut runtime, "board-next")?;
        assert_eq!(
            app.board_view.as_ref().ok_or("missing Board page")?["selected"]["id"],
            removed
        );
        click(&mut app, &mut runtime, "board-remove")?;
        assert_eq!(app.board.as_slice(), std::slice::from_ref(&id));
        click(&mut app, &mut runtime, "skin-switch")?;
        assert_eq!(app.skin(), Skin::columns());
        let pending = app
            .picker
            .as_ref()
            .ok_or("lost confirmation after switch")?;
        assert_eq!(pending.reference, id);
        assert_eq!(pending.lease, lease);
        let scene = app.scene();
        let heading = scene
            .find_by_public_id("picker-title")
            .ok_or("missing Files title")?;
        assert!(scene.text_content(heading).contains(label.as_str()));
        assert!(!app.saving());
        assert!(storage::files(&home)
            .map_err(|error| error.to_string())?
            .is_empty());

        click(&mut app, &mut runtime, "save-documents")?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.saving() && std::time::Instant::now() < deadline {
            app.poll(&mut runtime)?;
            std::thread::yield_now();
        }
        assert!(!app.saving() && app.picker.is_none());
        let Some(Receipt::Saved {
            file,
            sha256,
            bytes,
        }) = app.receipt.as_ref()
        else {
            return Err("missing verified receipt for the original offer".into());
        };
        assert_eq!(file, &format!("Documents/article-{}.txt", &id[..16]));
        assert_eq!(
            storage::files(&home).map_err(|error| error.to_string())?,
            vec![file.clone()]
        );
        let actual = fs::read(home.join(file)).map_err(|error| error.to_string())?;
        assert_eq!(actual, expected);
        assert_eq!(*bytes, actual.len());
        assert_eq!(sha256, &id);
        assert_eq!(sha256_hex(&actual), id);
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    fn native_files_uses_only_the_authorized_board_article_label() {
        let id = "a".repeat(64);
        let title = "Project · log";
        let label = format!("{} · {title}", &id[..17]);
        let mut view = json!({"accepted":true,"items":[], "selected":{
            "kind":"article","id":id,"title":label,"canRead":true,"canSave":true
        }});
        let caption = |view: &Value| board_article_label(view, &id, title).map(str::to_owned);
        assert_eq!(caption(&view).as_ref(), Some(&label));
        assert!(board_article_label(&view, &"b".repeat(64), title).is_none());
        assert!(board_article_label(&view, &id, "Other title").is_none());
        for permission in ["canRead", "canSave"] {
            view["selected"][permission] = json!(false);
            assert_eq!(caption(&view), None);
            view["selected"][permission] = json!(true);
        }
        view["accepted"] = json!(false);
        assert_eq!(caption(&view), None);
        view["accepted"] = json!(true);
        for marker in ["b".repeat(16), "a".repeat(15), format!("{} #0", &id[..24])] {
            view["selected"]["title"] = json!(format!("{marker} · {title}"));
            assert_eq!(caption(&view), None);
        }
        let ranked = format!("{} #2 · {title}", &id[..24]);
        view["selected"]["title"] = json!(ranked);
        assert_eq!(caption(&view), Some(ranked));
    }

    #[test]
    #[ignore = "requires current Foundation debug bundles; build --all --profile=debug first"]
    fn compiled_native_board_pages_large_feed_and_retires_revoked_titles() -> Result<(), String> {
        let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let feed = temp.path().join("feed.xml");
        let records = (0..64).map(|index| {
            // After collection in reverse display order, 35 and 3 are on different pages.
            let number = if index == 35 { 3 } else { index };
            let prefix = format!("Entry {number:02} ");
            let title = format!("{prefix}{}", "甲".repeat(1024 - prefix.chars().count()));
            format!("<item><guid>entry-{index}</guid><title>{title}</title><description>Body {index}</description></item>")
        }).collect::<String>();
        fs::write(
            &feed,
            format!(
                "<rss version=\"2.0\"><channel><title>Board pages</title>{records}</channel></rss>"
            ),
        )
        .map_err(|error| error.to_string())?;
        let home = temp.path().join("home");
        fs::create_dir(&home).map_err(|error| error.to_string())?;
        let mut runtime = Runtime::new(
            temp.path().join("runtime"),
            std::time::Duration::from_secs(30),
        )?;
        let sources = Sources::load(&root.join("dist"), "debug", &feed)?;
        let expected_export = sources.articles[3].bytes.clone();
        let mut app = Workspace::start(&mut runtime, sources, home.clone())?;
        app.set_desktop_context(
            &mut runtime,
            DesktopContext {
                platform: "linux".into(),
                provider_access_available: true,
                ..Default::default()
            },
        )?;
        let ids: Vec<_> = app
            .articles
            .iter()
            .take(40)
            .map(|article| article.id.clone())
            .collect();
        for id in &ids {
            app.apply(&mut runtime, READER, Action::Collect { id: id.clone() })
                .map_err(|error| format!("collect reference {id}: {error}"))?;
        }
        let board_file = app
            .core
            .data_dir(&app.apps[&BOARD].subject)?
            .join("board.json");
        let original = fs::read(&board_file).map_err(|error| error.to_string())?;
        let legacy = app
            .provider_payload(BOARD)?
            .ok_or("missing Board payload")?;
        assert!(
            legacy["displayError"].is_string(),
            "fixture did not reach the old 120KiB guard"
        );
        let first = app
            .board_provider_payload(&mut runtime)?
            .ok_or("missing Board page")?;
        assert_eq!(first["view"]["total"], 40);
        assert_eq!(first["items"].as_array().map(Vec::len), Some(4));
        assert!(
            serde_json::to_vec(&first)
                .map_err(|error| error.to_string())?
                .len()
                < 120 * 1024
        );
        assert_eq!(first["view"]["selected"]["id"], ids[39]);
        let cursor = first["view"]["cursor"].clone();
        let sequence = first["view"]["sequence"]
            .as_u64()
            .ok_or("missing sequence")?
            + 1;
        app.apply(
            &mut runtime,
            BOARD,
            Action::BoardWindow {
                intent: json!({
                    "kind":"page","cursor":cursor,"sequence":sequence,"delta":1
                }),
            },
        )?;
        let next = app
            .board_provider_payload(&mut runtime)?
            .ok_or("missing next page")?;
        assert_eq!(next["view"]["offset"], 4);
        assert_eq!(next["items"][0]["id"], ids[35]);
        let other_label = next["items"][0]["title"].as_str().ok_or("missing namesake")?;
        assert!(other_label.starts_with(&ids[35][..16]));
        assert_eq!(
            next["view"]["selected"]["id"], ids[39],
            "paging silently changed selection"
        );
        let rejected = app
            .board_page(
                &mut runtime,
                json!({"kind":"use","cursor":cursor,
            "sequence":sequence+1,"id":ids[39],"action":"remove"}),
            )?
            .ok_or("missing rejection")?;
        assert_eq!(rejected["accepted"], false);
        app.apply(&mut runtime, BOARD, Action::BoardWindow { intent: json!({
            "kind":"query","cursor":next["view"]["cursor"],"sequence":sequence+2,"query":"Entry 03 "
        }) })?;
        let filtered = app
            .board_provider_payload(&mut runtime)?
            .ok_or("missing filtered page")?;
        assert_eq!(filtered["view"]["matched"], 2);
        assert_eq!(filtered["items"][0]["id"], ids[35]);
        assert_eq!(filtered["items"][1]["id"], ids[3]);
        let label = filtered["items"][1]["title"].as_str().ok_or("missing article label")?;
        assert!(label.starts_with(&ids[3][..16]));
        assert_ne!(label, other_label);
        assert_eq!(filtered["view"]["selected"]["id"], ids[39]);
        assert_eq!(
            fs::read(&board_file).map_err(|error| error.to_string())?,
            original
        );
        app.publish(&mut runtime)?;
        click(&mut app, &mut runtime, "board-titles")?;
        click(&mut app, &mut runtime, &format!("board-pick-{}", ids[3]))?;
        assert_eq!(
            app.board_view.as_ref().ok_or("missing selected view")?["selected"]["id"],
            ids[3]
        );
        click(&mut app, &mut runtime, "save-as")?;
        assert_eq!(app.active, FILES);
        let files = app.provider_payload(FILES)?.ok_or("missing Files confirmation")?;
        assert_eq!(files["picker"], label);
        click(&mut app, &mut runtime, "save-documents")?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.saving() && std::time::Instant::now() < deadline {
            app.poll(&mut runtime)?;
            std::thread::yield_now();
        }
        assert!(!app.saving(), "selected article export did not complete");
        let Some(Receipt::Saved {
            file,
            sha256,
            bytes,
        }) = app.receipt.as_ref()
        else {
            return Err("missing selected article verified save receipt".into());
        };
        let exported_file = file.clone();
        let exported = fs::read(home.join(&exported_file)).map_err(|error| error.to_string())?;
        assert_eq!(exported, expected_export);
        assert_eq!(*bytes, exported.len());
        assert_eq!(*sha256, sha256_hex(&exported));
        assert_eq!(
            fs::read(&board_file).map_err(|error| error.to_string())?,
            original
        );
        app.apply(
            &mut runtime,
            SHELL,
            Action::Workspace {
                section: workspace::Section::Apps,
            },
        )?;
        app.publish(&mut runtime)
            .map_err(|error| format!("publish Apps before revoke: {error}"))?;
        click(&mut app, &mut runtime, "provider-collect-revoke")?;
        let Some(DesktopRequest::ProviderAccess(request)) = app.take_desktop_request() else {
            return Err("missing admitted revoke request".into());
        };
        app.apply_provider_access(&mut runtime, request)?;
        let hidden = app
            .board_provider_payload(&mut runtime)?
            .ok_or("missing revoked page")?;
        assert_eq!(hidden["view"]["selected"]["canRead"], false);
        assert_eq!(hidden["view"]["matched"], 0);
        assert_eq!(hidden["view"]["selected"]["title"], "Article unavailable");
        assert_eq!(hidden["view"]["selected"]["canSave"], false);
        assert!(board_article_label(&hidden["view"], &ids[3], &app.articles[3].title).is_none());
        assert!(app.provider_payload(FILES)?.ok_or("missing Files state")?["picker"].is_null());
        assert!(hidden["items"].as_array().is_some_and(Vec::is_empty));
        assert_eq!(
            fs::read(&board_file).map_err(|error| error.to_string())?,
            original
        );
        assert_eq!(
            storage::files(&home).map_err(|error| error.to_string())?,
            vec![exported_file.clone()]
        );
        assert_eq!(
            fs::read(home.join(exported_file)).map_err(|error| error.to_string())?,
            exported
        );
        app.close(&mut runtime);
        Ok(())
    }
}
