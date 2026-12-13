//! The first trusted application set. This layer owns the app-specific
//! operations and data. Runtime owns the VMs and never interprets an article.
use cavetto_core::{
    exchange::{Exchange, Lease, Operation, ResourceRef, SaveRequest},
    Subject,
};
mod storage;
mod task;
use cavetto_scene_mutation::{contract::HostEvent, Scene};
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};
use storage::{Article, Folder, Receipt};
use task::{SaveTask, Snapshot};

const SHELL: usize = 0;
const READER: usize = 1;
const BOARD: usize = 2;
const FILES: usize = 3;
const APPS: [&str; 4] = ["shell", "feed-reader", "staging-board", "file-manager"];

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
    articles: Vec<Article>,
}

impl Sources {
    pub fn from_embedded(packages: [(&[u8], &[u8]); 4], feed: &[u8]) -> Result<Self, String> {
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
            articles: storage::parse_feed(&text(feed)?)?,
        })
    }

    /// Load a verified in-memory release snapshot. Do not reopen a mutable
    /// directory between checking a signature and executing the sources.
    pub fn installed(packages: Vec<(&str, String)>, feed: &Path) -> Result<Self, String> {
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
        Ok(Self {
            bundles,
            articles: storage::read_feed(feed)?,
        })
    }

    pub fn load(dist: &Path, profile: &str, feed: &Path) -> Result<Self, String> {
        let mut bundles = Vec::new();
        for name in APPS {
            let suffix = match profile {
                "release" => "",
                "debug" => ".debug",
                "dev" => ".dev",
                _ => return Err("invalid profile".into()),
            };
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
        Ok(Self {
            bundles,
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
    SwitchSkin,
    Collect { id: String },
    Remove { id: String },
    SaveAs { id: String },
    Cancel,
    Stop { id: u64 },
    Documents,
    Archive,
}

#[derive(Serialize, Deserialize, Default)]
struct Preferences {
    rail: bool,
}

// A picker is an outstanding offer to one Files generation. No article
// bytes cross to Files until the user confirms and Core rechecks the lease.
struct Picker {
    article: usize,
    lease: Lease,
    request: SaveRequest,
}

struct Collaboration {
    exchange: Exchange,
    reader: Subject,
    board: Subject,
    files: Subject,
    resources: Vec<ResourceRef>,
}

impl Collaboration {
    fn bind(
        runtime: &Runtime,
        targets: &[Target; 4],
        articles: &mut [Article],
    ) -> Result<Self, String> {
        let reader = runtime.subject(targets[READER])?.clone();
        let mut exchange = Exchange::default();
        exchange.register(runtime.subject(targets[BOARD])?, Operation::Collect, 1)?;
        exchange.register(runtime.subject(targets[FILES])?, Operation::Save, 1)?;
        let board = exchange.resolve(Operation::Collect, 1, None)?;
        let files = exchange.resolve(Operation::Save, 1, None)?;
        // Host policy for this trusted, verified set. Discovery alone grants nothing.
        exchange.grant(&reader, &board, Operation::Collect, 1)?;
        exchange.grant(&board, &files, Operation::Save, 1)?;
        let resources = articles
            .iter_mut()
            .map(|a| exchange.publish(&reader, &a.id, std::mem::take(&mut a.bytes)))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            exchange,
            reader,
            board,
            files,
            resources,
        })
    }

    fn collect(&mut self, article: usize) -> Result<Lease, String> {
        self.exchange.collect(
            &self.reader,
            &self.board,
            &self.resources[article],
            std::time::Duration::from_secs(300),
        )
    }

    fn offer(&mut self, article: usize) -> Result<Picker, String> {
        let lease = self.collect(article)?;
        let request = self
            .exchange
            .delegate_save(&self.reader, &lease, &self.files)
            .and_then(|()| self.exchange.request_save(&self.board, &self.files, &lease));
        match request {
            Ok(request) => Ok(Picker {
                article,
                lease,
                request,
            }),
            Err(err) => {
                self.exchange.release(&lease);
                Err(err)
            }
        }
    }
}

pub struct Workspace {
    collaboration: Collaboration,
    targets: [Target; 4],
    root: PathBuf,
    articles: Vec<Article>,
    board: Vec<String>,
    active: usize,
    preferences: Preferences,
    picker: Option<Picker>,
    task: Option<SaveTask>,
    snapshot: Option<Snapshot>,
    sequence: u64,
    receipt: Option<Receipt>,
    status: String,
    scene: Scene,
}

fn read_private<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.to_string()),
    }
}

impl Workspace {
    pub fn start(core: &mut Runtime, sources: Sources, root: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let board = read_private(&root.join("board.json"))?;
        let preferences = read_private(&root.join("skin.json")).unwrap_or_default();
        let receipt = storage::last_save(&root);
        let status = match receipt {
            Some(Receipt::Recovered { .. }) => "Recovered file. Check Files.",
            Some(Receipt::Unknown) => "Save result unknown. Check Files.",
            _ => "Ready",
        };
        let mut live = Vec::new();
        let start = (|| {
            for bundle in sources.bundles {
                live.push(core.activate(bundle, &[])?);
            }
            let targets = live
                .as_slice()
                .try_into()
                .map_err(|_| "missing foundation app")?;
            let mut articles = sources.articles;
            let collaboration = Collaboration::bind(core, &targets, &mut articles)?;
            let mut app = Self {
                targets,
                collaboration,
                root,
                articles,
                board,
                active: READER,
                preferences,
                picker: None,
                task: None,
                snapshot: None,
                sequence: 0,
                receipt,
                status: status.into(),
                scene: Scene::default(),
            };
            let articles: Vec<_> = app.articles.iter().map(reader_article).collect();
            app.update(core, READER, json!({"articles":articles}))?;
            app.publish(core)?;
            Ok(app)
        })();
        if start.is_err() {
            for target in live {
                let _ = core.close(target);
            }
        }
        start
    }

    pub fn shell(&self) -> Target {
        self.targets[SHELL]
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    pub fn saving(&self) -> bool {
        self.task.is_some()
    }
    pub fn close(self, core: &mut Runtime) {
        if let Some(handle) = self.task {
            handle.progress.request_cancel(self.sequence);
            let _ = handle.join();
        }
        for target in self.targets {
            let _ = core.close(target);
        }
    }

    fn update(&self, core: &mut Runtime, app: usize, value: Value) -> Result<(), String> {
        core.message(self.targets[app], &json!({"type":"state","value":value}))
            .map(|_| ())
    }

    fn publish(&mut self, core: &mut Runtime) -> Result<(), String> {
        let provider = if self.active == BOARD {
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
            Some(json!({"items":items}))
        } else if self.active == FILES {
            let files = storage::files(&self.root).map_err(|e| e.to_string())?;
            Some(json!({
                "files":files, "picker":self.picker.as_ref().map(|p|&self.articles[p.article].title),
                "receipt":self.receipt, "task":self.snapshot
            }))
        } else {
            None
        };
        let shell = json!({
            "selected":(["","reader","board","files"][self.active]),
            "rail":self.preferences.rail,"status":self.status
        });
        if let Some(provider) = provider {
            let [content, chrome] = core.messages([
                (
                    self.targets[self.active],
                    &json!({"type":"state","value":provider}),
                ),
                (self.shell(), &json!({"type":"state","value":shell})),
            ]);
            content?;
            chrome?;
        } else {
            self.update(core, SHELL, shell)?;
        }
        self.scene = core.scene(self.shell())?.mount_surfaces(
            &[(
                "app-surface",
                core.scene(self.targets[self.active])?,
                self.active as u16,
            )],
            self.scene
                .revision()
                .checked_add(1)
                .ok_or("revision exhausted")?,
        )?;
        Ok(())
    }

    pub fn dispatch(&mut self, core: &mut Runtime, events: &[HostEvent]) -> Result<(), String> {
        let Some(first) = events.first() else {
            return Ok(());
        };
        let owner = (first.target_node_id >> 32) as usize;
        if owner != SHELL && owner != self.active {
            return Err("inactive surface".into());
        }
        let target = self.targets[owner];
        let revision = core.scene(target)?.revision();
        let mut local = events.to_vec();
        for event in &mut local {
            if event.scene_revision != self.scene.revision()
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
        core.dispatch(target, &local)?;
        let request = core.message(target, &json!({"type":"drain"}))?;
        if !request.is_null() {
            let action: Action = serde_json::from_value(request).map_err(|e| e.to_string())?;
            self.apply(owner, action)?;
        }
        self.publish(core)
    }

    fn change_board(&mut self, next: Vec<String>) -> Result<(), String> {
        let data = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        storage::write_private(&self.root.join("board.json"), &data).map_err(|e| e.to_string())?;
        self.board = next;
        Ok(())
    }

    fn apply(&mut self, owner: usize, action: Action) -> Result<(), String> {
        use Action::*;
        match (owner, action) {
            (SHELL, SwitchSkin) => {
                let next = Preferences {
                    rail: !self.preferences.rail,
                };
                storage::write_private(
                    &self.root.join("skin.json"),
                    &serde_json::to_vec(&next).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                self.preferences = next;
            }
            (SHELL, nav @ (Reader | Board | Files)) => {
                if self.picker.is_some() {
                    self.cancel();
                }
                self.active = match nav {
                    Reader => READER,
                    Board => BOARD,
                    _ => FILES,
                };
            }
            (READER, Collect { id }) => {
                let index = self
                    .articles
                    .iter()
                    .position(|a| a.id == id)
                    .ok_or("operation denied for this provider or task state")?;
                let lease = self.collaboration.collect(index)?;
                // Persist only the reference. Opening the picker requires fresh access.
                self.collaboration.exchange.release(&lease);
                let mut next = self.board.clone();
                next.retain(|k| k != &id);
                next.insert(0, id);
                self.change_board(next)?;
                self.status = "Added to board".into();
                self.active = BOARD;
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
                self.picker = Some(self.collaboration.offer(index)?);
                self.receipt = None;
                self.snapshot = None;
                self.active = FILES;
                self.status = "Choose a destination".into();
            }
            (FILES, Cancel) if self.picker.is_some() => {
                self.cancel();
                self.active = BOARD;
            }
            (FILES, Stop { id }) => {
                let task = self.task.as_ref().ok_or("no save task")?;
                if id != self.sequence {
                    return Err("stale save task".into());
                }
                if task.progress.request_cancel(id) {
                    self.status = "Cancelling…".into();
                }
                self.snapshot = Some(task.progress.snapshot());
            }
            (FILES, choice @ (Documents | Archive)) if !self.saving() => {
                let picker = self.picker.take().ok_or("no save request")?;
                let result = self
                    .collaboration
                    .exchange
                    .accept_save(&self.collaboration.files, picker.request);
                self.collaboration.exchange.release(&picker.lease);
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
                self.sequence = self
                    .sequence
                    .checked_add(1)
                    .ok_or("save sequence exhausted")?;
                let task = match SaveTask::start(self.sequence, self.root.clone(), folder, data) {
                    Ok(task) => task,
                    Err(error) => {
                        self.receipt = Some(Receipt::Failed {
                            reason: error.to_string(),
                        });
                        self.status = "Save failed".into();
                        return Ok(());
                    }
                };
                self.snapshot = Some(task.progress.snapshot());
                self.task = Some(task);
                self.status = "Saving…".into();
            }
            _ => return Err("operation denied for this provider or task state".into()),
        }
        Ok(())
    }

    fn cancel(&mut self) {
        if let Some(picker) = self.picker.take() {
            self.collaboration.exchange.release(&picker.lease);
        }
        self.receipt = Some(Receipt::Cancelled);
        self.status = "Save cancelled".into();
    }

    pub fn poll(&mut self, core: &mut Runtime) -> Result<bool, String> {
        let Some(task) = self.task.as_ref() else {
            return Ok(false);
        };
        if !task.is_finished() {
            let latest = task.progress.snapshot();
            if self
                .snapshot
                .is_some_and(|old| old.revision == latest.revision)
            {
                return Ok(false);
            }
            self.snapshot = Some(latest);
            if self.active != FILES {
                return Ok(false);
            }
            self.publish(core)?;
            return Ok(true);
        }
        let (snapshot, result) = self.task.take().unwrap().join();
        self.snapshot = Some(snapshot);
        self.status = match &result {
            Receipt::Saved { file, .. } => format!("Saved · {file}"),
            Receipt::Conflict { .. } => "Already exists. Existing file unchanged.".into(),
            Receipt::Failed { .. } => "Save failed".into(),
            Receipt::Cancelled => "Save cancelled".into(),
            _ => "Save result unknown. Check Files.".into(),
        };
        self.receipt = Some(result);
        self.publish(core)?;
        Ok(true)
    }
}

#[cfg(test)]
mod permissions;
