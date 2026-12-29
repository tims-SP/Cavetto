//! Host binding for the Board's editor. The file is a private copy keyed by
//! the complete Reader article identity and is not part of the Board index.
use super::*;
use serde::Serialize;
use std::{
    io,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

const TEXT_LIMIT: usize = 16 * 1024;
const RECORD_LIMIT: u64 = 6 * TEXT_LIMIT as u64 + 1024;
const MAX_REQUEST: u64 = (1 << 53) - 1;
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CopyRecord {
    revision: String,
    text: String,
}

struct Document {
    session: String,
    original: String,
    raw: Option<Vec<u8>>,
    copy: Option<CopyRecord>,
    last_request: u64,
    result: Option<(u64, &'static str)>,
}

pub(super) struct ArticleEdit {
    id: String,
    grant: String,
    board: Subject,
    target: Target,
    mount: MountId,
    feed_revision: u32,
    source: ResourceRef,
    lease: Lease,
    storage: AppStorageLease,
    document: Option<Document>,
}

fn token(owner: &Subject) -> String {
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    sha256_hex(format!("board-editor:{}:{next}", owner.generation()).as_bytes())
}

fn load_copy(path: &Path) -> Result<(Option<Vec<u8>>, Option<CopyRecord>), String> {
    let raw = storage::read_index(path, RECORD_LIMIT).map_err(|e| e.to_string())?;
    let copy: Option<CopyRecord> = raw.as_ref()
        .map(|bytes| serde_json::from_slice(bytes)).transpose().map_err(|e| e.to_string())?;
    if copy.as_ref().is_some_and(|copy| {
        copy.text.len() > TEXT_LIMIT || copy.revision.len() != 64
            || !copy.revision.bytes().all(|b| b.is_ascii_hexdigit())
    }) {
        return Err("invalid private article copy".into());
    }
    Ok((raw, copy))
}

impl Document {
    fn revision(&self) -> Option<&str> {
        self.copy.as_ref().map(|copy| copy.revision.as_str())
    }

    fn payload(&self) -> Value {
        let mut value = json!({"session":self.session,"revision":self.revision(),
            "text":self.copy.as_ref().map_or(self.original.as_str(), |copy| copy.text.as_str())});
        if let Some((request, status)) = self.result {
            value["result"] = json!({"request":request,"status":status});
        }
        value
    }
}

impl Workspace {
    fn selected_edit_index(&self) -> Option<usize> {
        let selected = self.board_view.as_ref()?.get("selected")?;
        if selected["kind"] != "article" || selected["canRead"] != true || self.board.unavailable() {
            return None;
        }
        let id = selected["id"].as_str()?;
        if !self.board.as_slice().iter().any(|entry| entry == id) {
            return None;
        }
        self.articles.iter().position(|article| article.id == id)
    }

    fn edit_valid(&mut self, edit: &ArticleEdit) -> bool {
        let Some(index) = self.selected_edit_index() else { return false };
        let Some(board) = self.apps.get(&BOARD) else { return false };
        edit.id == self.articles[index].id
            && edit.feed_revision == self.feed.revision()
            && self.resources.get(index) == Some(&edit.source)
            && board.subject == edit.board
            && board.target == edit.target
            && board.mount == edit.mount
            && self.core.presentation_state().scene(board.mount).is_ok_and(|scene| scene.root_id().is_some())
            && edit.storage.permits(&board.subject)
            && self.core.exchange().read(&edit.board, &edit.lease).is_ok()
    }

    pub(super) fn retire_article_edit(&mut self) {
        if let Some(edit) = self.article_edit.take() {
            self.core.exchange().release(&edit.lease);
        }
    }

    pub(super) fn reconcile_article_edit(&mut self) {
        if let Some(edit) = self.article_edit.take() {
            if self.edit_valid(&edit) {
                self.article_edit = Some(edit);
            } else {
                self.core.exchange().release(&edit.lease);
            }
        }
    }

    pub(super) fn article_edit_payload(&mut self) -> Option<Value> {
        self.reconcile_article_edit();
        if self.article_edit.is_none() {
            let index = self.selected_edit_index()?;
            if self.articles[index].body.len() > TEXT_LIMIT { return None; }
            let storage = self.provider_storage(BOARD, ()).ok()?;
            let board = self.apps.get(&BOARD)?;
            let reader = &self.apps.get(&READER)?.subject;
            let source = self.resources.get(index)?.clone();
            let lease = self.core.exchange().collect(reader, &board.subject, &source, Duration::from_secs(3600)).ok()?;
            self.article_edit = Some(ArticleEdit {
                id: self.articles[index].id.clone(),
                grant: token(&board.subject),
                board: board.subject.clone(),
                target: board.target,
                mount: board.mount,
                feed_revision: self.feed.revision(),
                source,
                lease,
                storage,
                document: None,
            });
        }
        let edit = self.article_edit.as_ref()?;
        let mut payload = json!({"id":edit.id,"grant":edit.grant});
        if let Some(document) = &edit.document {
            payload["document"] = document.payload();
        }
        Some(payload)
    }

    pub(super) fn open_article_edit(&mut self, id: &str, grant: &str) -> Result<(), String> {
        self.reconcile_article_edit();
        let index = self.selected_edit_index().ok_or(provider_storage::DENIED)?;
        let edit = self.article_edit.as_mut().filter(|edit| edit.id == id && edit.grant == grant)
            .ok_or(provider_storage::DENIED)?;
        // The grant still permits a retry, but the previous session ends
        // before any fallible read of the replacement snapshot.
        edit.document = None;
        let path = self.core.data_dir(&edit.board)?.join(format!("article-edit-{}.json", edit.id));
        let (raw, copy) = load_copy(&path)?;
        edit.document = Some(Document {
            session: token(&edit.board),
            original: self.articles[index].body.clone(),
            raw,
            copy,
            last_request: 0,
            result: None,
        });
        Ok(())
    }

    pub(super) fn save_article_edit(
        &mut self,
        id: &str,
        grant: &str,
        session: &str,
        revision: Option<&str>,
        request: u64,
        text: String,
    ) -> Result<(), String> {
        self.reconcile_article_edit();
        let mut edit = self.article_edit.take().ok_or(provider_storage::DENIED)?;
        let result = (|| {
            if edit.id != id || edit.grant != grant { return Err(provider_storage::DENIED.into()); }
            let mut document = edit.document.take().ok_or(provider_storage::DENIED)?;
            if document.session != session {
                edit.document = Some(document);
                return Err(provider_storage::DENIED.into());
            }
            if request != document.last_request + 1 || request > MAX_REQUEST {
                edit.document = Some(document);
                return Err(provider_storage::DENIED.into());
            }
            document.last_request = request;
            let status = if revision != document.revision() || document.result.is_some_and(|(_, status)| status == "conflict") {
                "conflict"
            } else if text.len() > TEXT_LIMIT {
                "failed"
            } else {
                self.commit_article_copy(&edit, &mut document, text)
            };
            document.result = Some((request, status));
            edit.document = Some(document);
            Ok(())
        })();
        self.article_edit = Some(edit);
        self.reconcile_article_edit();
        result
    }

    pub(super) fn fail_article_edit_request(&mut self, input: &Value) -> bool {
        self.reconcile_article_edit();
        let Some(edit) = self.article_edit.as_mut() else { return false };
        let Some(document) = edit.document.as_mut() else { return false };
        let Some(request) = input["request"].as_u64() else { return false };
        if input["id"] != edit.id || input["grant"] != edit.grant
            || input["session"] != document.session || request != document.last_request + 1
            || request > MAX_REQUEST
        {
            return false;
        }
        document.last_request = request;
        let status = if document.result.is_some_and(|(_, status)| status == "conflict") {
            "conflict"
        } else {
            "failed"
        };
        document.result = Some((request, status));
        true
    }

    fn commit_article_copy(&mut self, edit: &ArticleEdit, document: &mut Document, text: String) -> &'static str {
        let Ok(dir) = self.core.data_dir(&edit.board) else { return "failed" };
        let path = dir.join(format!("article-edit-{}.json", edit.id));
        let copy = CopyRecord { revision: token(&edit.board), text };
        let Ok(raw) = serde_json::to_vec(&copy) else { return "failed" };
        let committed = storage::write_private_checked(&path, &raw, || {
            // Check against the disk snapshot and the original leases after
            // staging the bytes, directly before replacing the private copy.
            if storage::read_index(&path, RECORD_LIMIT)? != document.raw {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            if !self.edit_valid(edit) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        });
        match committed {
            Ok(()) => {
                document.raw = Some(raw);
                document.copy = Some(copy);
                "saved"
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => "conflict",
            Err(_) => "failed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::{dashboard_sources, gesture};

    fn text<'a>(value: &'a Value, field: &str) -> &'a str {
        value[field].as_str().unwrap()
    }

    #[test]
    fn private_copy_conflict_and_regrant_do_not_replay_the_old_editor() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let mut sources = dashboard_sources();
        sources.articles = storage::parse_feed(r#"<rss><channel><title>Editor</title>
          <item><guid>a</guid><title>Same title</title><description>Source A</description></item>
          <item><guid>b</guid><title>Same title</title><description>Source B</description></item>
          </channel></rss>"#)?;
        let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(10))?;
        let mut app = Workspace::start(&mut runtime, sources, dir.path().join("home"))?;
        let a = app.articles.iter().find(|a| a.body == "Source A").unwrap().clone();
        let b = app.articles.iter().find(|a| a.body == "Source B").unwrap().clone();
        for article in [&a, &b] {
            app.apply(&mut runtime, READER, Action::Collect { id: article.id.clone() })?;
        }
        let select = |app: &mut Workspace, id: &str| {
            app.board_view = Some(json!({"selected":{"id":id,"kind":"article","canRead":true}}));
            app.article_edit_payload().unwrap()
        };
        let first = select(&mut app, &a.id);
        let grant = text(&first, "grant");
        app.open_article_edit(&a.id, grant)?;
        let doc = app.article_edit_payload().unwrap()["document"].clone();
        let session = text(&doc, "session");
        assert!(doc["revision"].is_null());
        assert_eq!(doc["text"], "Source A");
        let board = app.apps[&BOARD].subject.clone();
        let business = app.core.data_dir(&board)?;
        let path = business.join(format!("article-edit-{}.json", a.id));
        assert!(!path.exists());

        app.save_article_edit(&a.id, grant, session, None, 1, "First private copy".into())?;
        let saved = app.article_edit_payload().unwrap()["document"].clone();
        assert_eq!(saved["result"], json!({"request":1,"status":"saved"}));
        assert_eq!(saved["text"], "First private copy");
        let revision = text(&saved, "revision");
        let (_, landed) = load_copy(&path)?;
        let landed = landed.unwrap();
        assert_eq!(landed.revision, revision);
        assert_eq!(landed.text, saved["text"]);
        let bytes = fs::read(&path).unwrap();

        app.save_article_edit(&a.id, grant, session, Some(revision), 2, "X".repeat(TEXT_LIMIT + 1))?;
        let failed = app.article_edit_payload().unwrap()["document"].clone();
        assert_eq!(failed["result"], json!({"request":2,"status":"failed"}));
        assert_eq!(failed["text"], saved["text"]);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let other_revision = token(&board);
        let external = serde_json::to_vec(&CopyRecord { revision: other_revision.clone(), text: "Restored copy".into() }).unwrap();
        storage::write_private(&path, &external).unwrap();
        app.save_article_edit(&a.id, grant, session, Some(revision), 3, "Overwrite conflict".into())?;
        let conflict = app.article_edit_payload().unwrap()["document"].clone();
        assert_eq!(conflict["result"], json!({"request":3,"status":"conflict"}));
        assert_eq!(conflict["text"], saved["text"]);
        assert_eq!(fs::read(&path).unwrap(), external);
        app.open_article_edit(&a.id, grant)?;
        let reopened = app.article_edit_payload().unwrap()["document"].clone();
        assert_ne!(reopened["session"], session);
        assert_eq!(reopened["revision"], other_revision);
        assert_eq!(reopened["text"], "Restored copy");
        assert!(reopened.get("result").is_none());

        // A stale open cannot dismiss the current editor. A genuine reopen
        // retires its session even if the new private snapshot is unusable.
        assert!(app.open_article_edit(&b.id, grant).is_err());
        assert!(app.open_article_edit(&a.id, "stale").is_err());
        assert_eq!(app.article_edit_payload().unwrap()["document"], reopened);
        storage::write_private(&path, b"{").unwrap();
        assert!(app.open_article_edit(&a.id, grant).is_err());
        assert!(app.article_edit_payload().unwrap().get("document").is_none());
        storage::write_private(&path, &external).unwrap();
        assert!(app.save_article_edit(&a.id, grant, text(&reopened, "session"), Some(&other_revision), 1, "Late".into()).is_err());
        assert_eq!(fs::read(&path).unwrap(), external);
        app.open_article_edit(&a.id, grant)?;
        let restored = app.article_edit_payload().unwrap()["document"].clone();
        assert_ne!(restored["session"], reopened["session"]);
        assert_eq!(restored["text"], "Restored copy");

        let _ = select(&mut app, &b.id);
        let next = select(&mut app, &a.id);
        assert_ne!(next["grant"], grant);
        assert!(app.save_article_edit(&a.id, grant, text(&restored, "session"), Some(&other_revision), 1, "Old A".into()).is_err());
        let grant = text(&next, "grant");
        app.open_article_edit(&a.id, grant)?;
        let old = app.article_edit_payload().unwrap()["document"].clone();
        let reader = app.apps[&READER].subject.clone();
        app.core.exchange().revoke(&reader, &board, Operation::Collect, 1);
        app.core.exchange().grant(&reader, &board, Operation::Collect, 1)?;
        assert!(app.save_article_edit(&a.id, grant, text(&old, "session"), Some(&other_revision), 1, "Old permission".into()).is_err());
        assert_eq!(fs::read(&path).unwrap(), external);
        assert!(!business.join(format!("article-edit-{}.json", b.id)).exists());

        assert!(storage::files(&app.root).unwrap().is_empty());
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    #[ignore = "requires the matching production staging-board debug bundle"]
    fn mounted_board_article_editor_uses_the_exact_host_contract() -> Result<(), String> {
        let root = PathBuf::from(std::env::var("CAVETTO_TEST_EDITOR_BOARD_DIST").map_err(|e| e.to_string())?);
        let manifest = fs::read_to_string(root.join("staging-board.debug.js.manifest.json")).map_err(|e| e.to_string())?;
        let source = fs::read_to_string(root.join("staging-board.debug.js")).map_err(|e| e.to_string())?;
        let mut sources = dashboard_sources();
        sources.bundles[BOARD] = Bundle::from_trusted_manifest(&manifest, source)?;
        let dir = tempfile::tempdir().unwrap();
        let original = sources.articles[0].bytes.clone();
        let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(10))?;
        let mut app = Workspace::start(&mut runtime, sources, dir.path().join("home"))?;
        let article = app.articles[0].clone();
        app.apply(&mut runtime, READER, Action::Collect { id: article.id.clone() })?;
        app.publish(&mut runtime)?;
        let click = |app: &mut Workspace, vm: &mut Runtime, id: &str| {
            let event = gesture(app, id, Value::Null);
            app.dispatch(vm, &[event])
        };
        let mut anonymous = gesture(&app, "board-edit", Value::Null);
        anonymous.public_id = None;
        app.dispatch(&mut runtime, &[anonymous])?;
        assert!(app.article_edit_payload().unwrap().get("document").is_none());
        click(&mut app, &mut runtime, "board-edit")?;
        let opened = app.article_edit_payload().unwrap()["document"].clone();
        assert!(opened["revision"].is_null());
        assert_eq!(opened["text"], article.body);
        let input = |app: &mut Workspace, vm: &mut Runtime, draft: &str| {
            let mut event = serde_json::to_value(gesture(app, "board-edit-text", json!(draft))).unwrap();
            event["event_type"] = json!("input");
            app.dispatch(vm, &[serde_json::from_value(event).unwrap()])
        };
        let draft = "A private edit from the mounted Board";
        input(&mut app, &mut runtime, draft)?;
        click(&mut app, &mut runtime, "board-edit-save")?;
        let saved = app.article_edit_payload().unwrap()["document"].clone();
        assert_eq!(saved["result"], json!({"request":1,"status":"saved"}));
        assert_eq!(saved["text"], draft);
        let board = app.apps[&BOARD].subject.clone();
        let path = app.core.data_dir(&board)?.join(format!("article-edit-{}.json", article.id));
        let (_, copy) = load_copy(&path)?;
        let copy = copy.unwrap();
        assert_eq!(copy.revision, saved["revision"]);
        assert_eq!(copy.text, draft);
        click(&mut app, &mut runtime, "board-edit-close")?;
        click(&mut app, &mut runtime, "board-edit")?;
        let reopened = app.article_edit_payload().unwrap()["document"].clone();
        assert_ne!(opened["session"], reopened["session"]);
        assert_eq!(reopened["revision"], saved["revision"]);
        assert_eq!(reopened["text"], draft);
        assert!(reopened.get("result").is_none());
        assert!(saved["revision"].as_str().is_some_and(|revision| !revision.is_empty()));
        let backup = path.with_extension("test-preserved");
        let committed = fs::read(&path).unwrap();
        fs::rename(&path, &backup).unwrap();
        fs::create_dir(&path).unwrap();
        input(&mut app, &mut runtime, "Draft during write failure")?;
        click(&mut app, &mut runtime, "board-edit-save")?;
        let failed = app.article_edit_payload().unwrap()["document"].clone();
        assert_eq!(failed["result"], json!({"request":1,"status":"failed"}));
        assert_eq!(failed["revision"], reopened["revision"]);
        assert_eq!(failed["text"], reopened["text"]);
        assert_eq!(fs::read(&backup).unwrap(), committed);
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        fs::rename(&backup, &path).unwrap();

        let restored = CopyRecord { revision: token(&board), text: "Externally restored private copy".into() };
        let changed = serde_json::to_vec(&restored).unwrap();
        storage::write_private(&path, &changed).unwrap();
        click(&mut app, &mut runtime, "board-edit-save")?;
        let conflict = app.article_edit_payload().unwrap()["document"].clone();
        assert_eq!(conflict["result"], json!({"request":2,"status":"conflict"}));
        assert_eq!(conflict["revision"], reopened["revision"]);
        assert_eq!(conflict["text"], reopened["text"]);
        assert_eq!(fs::read(&path).unwrap(), changed);
        click(&mut app, &mut runtime, "board-edit-close")?;
        click(&mut app, &mut runtime, "board-edit")?;
        let latest = app.article_edit_payload().unwrap();
        let current = &latest["document"];
        assert_ne!(current["session"], reopened["session"]);
        assert_eq!(current["revision"], restored.revision);
        assert_eq!(current["text"], restored.text);
        assert!(current.get("result").is_none());

        let reader = app.apps[&READER].subject.clone();
        let source = app.resources[0].clone();
        let original_lease = app.core.exchange().collect(&reader, &board, &source, Duration::from_secs(30))?;
        assert_eq!(app.core.exchange().read(&board, &original_lease)?, original);
        input(&mut app, &mut runtime, "Do not save after revoke")?;
        let old_event = gesture(&app, "board-edit-save", Value::Null);
        app.core.exchange().revoke(&reader, &board, Operation::Collect, 1);
        app.core.exchange().grant(&reader, &board, Operation::Collect, 1)?;
        assert_eq!(app.dispatch(&mut runtime, &[old_event]), Err(provider_storage::DENIED.into()));
        let new_scope = app.article_edit_payload().unwrap();
        assert_ne!(new_scope["grant"], latest["grant"]);
        assert!(new_scope.get("document").is_none());
        assert_eq!(fs::read(&path).unwrap(), changed);
        let read_again = app.core.exchange().collect(&reader, &board, &source, Duration::from_secs(30))?;
        assert_eq!(app.core.exchange().read(&board, &read_again)?, original);
        assert!(storage::files(&app.root).unwrap().is_empty());
        app.close(&mut runtime);
        Ok(())
    }
}
