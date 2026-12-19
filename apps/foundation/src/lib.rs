//! Spec: docs/product/features/FTR-ECO-003-article-save.md, docs/specs/runtime-and-core.md (CON-FOUNDATION-SLICE, CON-PROVIDER-TASK, CTR-APP-ECOSYSTEM-ARCH)
//! A trusted composition of three small Rust applications and two Shell apps.
//! Workspace is driven by user actions in the Host. It is not an app-callable
//! RPC service. Only File Manager sees the destination directory.
mod feed;

use cavetto_core::{
    exchange::{Lease, Operation, ResourceRef, SaveRequest},
    package::{Dependency, Feature, Manifest, Phase, Requirement},
    presentation::Presentation,
    tasks::{Snapshot, TaskId, Watch},
    Core, Subject,
};
pub use feed::Article;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const FEED: &str = "cavetto.feed";
pub const BOARD: &str = "cavetto.board";
pub const FILES: &str = "cavetto.files";
pub const COLUMNS: &str = "cavetto.columns";
pub const ROWS: &str = "cavetto.rows";

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// The binary is the trusted source for bundled manifests and implementations.
// This is not a loader for downloaded code.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Entry {
    Reader,
    CollectV1,
    SaveV1,
    Columns,
    Rows,
}

fn start(core: &mut Core, app: &str, entry: Entry) -> Result<(), String> {
    let mut manifest = Manifest::new(app, "cavetto", 1, 1);
    let collect = Feature::new(Operation::Collect, 1);
    let save = Feature::new(Operation::Save, 1);
    match entry {
        Entry::Reader => {
            manifest.capabilities.push("file.picker".into());
            manifest.dependencies.push(Dependency::new(
                BOARD,
                collect,
                Requirement::Optional,
                Phase::OnDemand,
            ));
        }
        Entry::CollectV1 => {
            manifest.provides.push(collect);
            manifest.capabilities.push("storage.app".into());
            manifest.dependencies.push(Dependency::new(
                FILES,
                save,
                Requirement::Optional,
                Phase::OnDemand,
            ));
        }
        Entry::SaveV1 => {
            manifest.provides.push(save);
            manifest.capabilities.push("file.picker".into());
        }
        Entry::Columns | Entry::Rows => {}
    }
    let payload = serde_json::to_vec(&(app, entry)).map_err(|e| e.to_string())?;
    let package = manifest.pack(&payload)?;
    // Both values originate in this trusted binary. Imported files require an
    // independently authenticated pin, never a hash supplied by the file.
    core.import_package(&package, &digest(&package))?;
    core.activate(app, |release| {
        if release.sha256 != digest(&payload) || release.publisher != "cavetto" {
            return Err("unsupported bundled release".into());
        }
        let (identity, implementation): (String, Entry) =
            serde_json::from_slice(&release.artifact).map_err(|e| e.to_string())?;
        if identity != app || implementation != entry {
            return Err("manifest identity mismatch".into());
        }
        Ok(())
    })?;
    Ok(())
}

/// Board persists an identity and revision. It never serializes a live lease.
#[derive(Serialize, Deserialize, PartialEq)]
struct ArticleRef {
    installation: String,
    source: String,
    id: String,
    revision: String,
}

struct Selection {
    index: usize,
    resource: ResourceRef,
    lease: Lease,
}

struct FileManager {
    directory: PathBuf,
    pending: Option<SaveRequest>,
    active: Option<TaskId>,
}

pub struct Workspace {
    core: Core,
    source: String,
    articles: Vec<Article>,
    board: Option<Selection>,
    files: FileManager,
}

impl Workspace {
    /// The caller selects the feed and the File Manager's export directory.
    /// Both are independent of the host's private, single-writer state.
    pub fn open(root: &Path, feed_path: &Path, destination: &Path) -> Result<Self, String> {
        let mut core = Core::open(root)?;
        let canonical = |p: &Path| p.canonicalize().map_err(|e| e.to_string());
        let root = canonical(root)?;
        let feed_path = canonical(feed_path)?;
        let directory = canonical(destination)?;
        if !directory.is_dir() || directory.starts_with(&root) || feed_path.starts_with(&root) {
            return Err("select an RSS file and destination outside private state".into());
        }
        for (app, entry) in [
            (FEED, Entry::Reader),
            (BOARD, Entry::CollectV1),
            (FILES, Entry::SaveV1),
        ] {
            start(&mut core, app, entry)?;
        }

        // An unavailable optional shell cannot prevent recovery or operation
        // of unrelated providers. The Host can still use its built-in layout.
        for (app, entry) in [(COLUMNS, Entry::Columns), (ROWS, Entry::Rows)] {
            if let Err(error) = start(&mut core, app, entry) {
                eprintln!("Skipping unavailable shell {app}: {error}");
                if core
                    .presentation()
                    .preferred()
                    .is_some_and(|(id, _)| id == app)
                {
                    core.presentation().recover()?;
                }
            }
        }
        // Only the Columns implementation verified in start() can supply
        // this workspace's default chrome. Never trust a saved app name.
        if let Ok(shell) = core.subject(COLUMNS) {
            core.register_recovery_shell(&shell)?;
        }

        let reader = core.subject(FEED)?;
        core.gateway(&reader)?
            .picked_file(reader.generation(), &feed_path)?;
        let path = feed_path.clone();
        let articles = core
            .dispatch(&reader, move |_| feed::read(&path))?
            .wait(Duration::from_secs(10))?;
        let mut workspace = Self {
            core,
            articles,
            source: digest(feed_path.as_os_str().as_encoded_bytes()),
            board: None,
            files: FileManager {
                directory,
                pending: None,
                active: None,
            },
        };
        workspace.restore()?;
        Ok(workspace)
    }

    pub fn subject(&self, app: &str) -> Result<Subject, String> {
        self.core.subject(app)
    }

    pub fn presentation(&mut self) -> &mut Presentation {
        self.core.presentation()
    }

    pub fn articles(&self) -> &[Article] {
        &self.articles
    }

    pub fn collected(&self) -> Option<&Article> {
        self.board.as_ref().map(|s| &self.articles[s.index])
    }

    fn reference(&self, article: &Article) -> Result<ArticleRef, String> {
        Ok(ArticleRef {
            installation: self.subject(FEED)?.installation().to_owned(),
            source: self.source.clone(),
            id: article.id.clone(),
            revision: digest(article.text.as_bytes()),
        })
    }

    // Only the exact stored reference in this user-selected file can be
    // reopened. A reused GUID with changed bytes requires a new collection.
    fn restore(&mut self) -> Result<(), String> {
        let board = self.subject(BOARD)?;
        let saved = self
            .core
            .dispatch(&board, |ctx| {
                ctx.invoke("storage.app", "get", &json!({"key":"article"}))
            })?
            .wait(Duration::from_secs(5))?;
        let Some(reference): Option<ArticleRef> =
            serde_json::from_value(saved["value"].clone()).map_err(|e| e.to_string())?
        else {
            return Ok(());
        };
        if let Some(i) = self.articles.iter().position(|a| a.id == reference.id) {
            if self.reference(&self.articles[i])? == reference {
                self.select(i, false)?;
            }
        }
        Ok(())
    }

    /// The Collect button authorizes access to just this revision.
    pub fn collect(&mut self, index: usize) -> Result<(), String> {
        self.select(index, true)
    }

    fn select(&mut self, index: usize, persist: bool) -> Result<(), String> {
        let article = self.articles.get(index).ok_or("article unavailable")?;
        let feed = self.subject(FEED)?;
        let board = self.core.resolve_dependency(&feed, Operation::Collect, 1)?;
        let reference = self.reference(article)?;
        let exchange = self.core.exchange();
        exchange.grant(&feed, &board, Operation::Collect, 1)?;
        let resource = exchange.publish(&feed, &article.id, article.text.as_bytes().to_vec())?;
        let lease = exchange.collect(&feed, &board, &resource, Duration::from_secs(3600))?;
        if persist {
            if let Err(e) = self
                .core
                .dispatch(&board, move |ctx| {
                    ctx.invoke(
                        "storage.app",
                        "set",
                        &json!({"key":"article","value":reference}),
                    )
                })
                .and_then(|pending| pending.wait(Duration::from_secs(5)))
            {
                self.core.exchange().release(&lease);
                if self
                    .board
                    .as_ref()
                    .is_none_or(|old| old.resource != resource)
                {
                    self.core.exchange().unpublish(&feed, &resource)?;
                }
                return Err(e);
            }
        }
        self.files.pending = None;
        let old = self.board.replace(Selection {
            index,
            resource: resource.clone(),
            lease,
        });
        if let Some(old) = old {
            self.core.exchange().release(&old.lease);
            if old.resource != resource {
                self.core.exchange().unpublish(&feed, &old.resource)?;
            }
        }
        Ok(())
    }

    /// Bind one invocation to the selected content before opening the picker.
    pub fn begin_save(&mut self) -> Result<(), String> {
        let feed = self.subject(FEED)?;
        let board = self.subject(BOARD)?;
        let files = self.core.resolve_dependency(&board, Operation::Save, 1)?;
        if let Some(active) = &self.files.active {
            if !self.core.tasks().snapshot(&files, active)?.is_terminal() {
                return Err("save already in progress".into());
            }
        }
        self.files.active = None;
        let selection = self.board.as_ref().ok_or("collect an article first")?;
        let exchange = self.core.exchange();
        exchange.grant(&board, &files, Operation::Save, 1)?;
        exchange.delegate_save(&feed, &selection.lease, &files)?;
        self.files.pending = Some(exchange.request_save(&board, &files, &selection.lease)?);
        Ok(())
    }

    /// Only a confirmed File Manager choice can consume a pending invocation.
    pub fn save(&mut self, name: &str) -> Result<Watch, String> {
        let request = self
            .files
            .pending
            .take()
            .ok_or("no pending destination selection")?;
        let board = self.subject(BOARD)?;
        let files = self.subject(FILES)?;
        let dir = &self.files.directory;
        if !cavetto_core::tasks::valid_name(name) {
            return Err("choose a single, visible file name".into());
        }
        if dir.canonicalize().map_err(|e| e.to_string())? != *dir {
            return Err("destination changed".into());
        }
        self.core
            .gateway(&files)?
            .picked_file(files.generation(), &dir.join(name))?;
        let bytes = self.core.exchange().accept_save(&files, request)?;
        let id = self.core.tasks().save(&board, &files, dir, name, bytes)?;
        let watch = self.core.tasks().watch(&board, &id)?;
        self.files.active = Some(id);
        Ok(watch)
    }

    pub fn cancel(&mut self) -> Result<bool, String> {
        if self.files.pending.take().is_some() {
            return Ok(true);
        }
        match &self.files.active {
            Some(id) => {
                let board = self.subject(BOARD)?;
                self.core.tasks().cancel(&board, id)
            }
            None => Ok(false),
        }
    }

    pub fn history(&mut self) -> Result<Vec<Snapshot>, String> {
        let files = self.subject(FILES)?;
        self.core.tasks().history(&files)
    }
}
