//! Spec: docs/product/features/FTR-ECO-003-article-save.md (FTR-ECO-003)
//! The Reader owns article bytes and a small position checkpoint. The Board
//! stores ordered references only and never rewrites an unreadable collection.
use super::storage::{self, Article};
use super::{board_documents, Runtime, Target};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
#[cfg(test)]
use std::collections::BTreeSet;

fn progress_name(session: bool) -> &'static str {
    if session {
        "reader-session-progress.json"
    } else {
        "reader-progress.json"
    }
}
const PROGRESS_BYTES: u64 = 4096;
const PAGE_CHARS: usize = 320;
const BOARD: &str = "board.json";
const BOARD_BYTES: u64 = board_documents::LIMIT as u64;
const MAX_ENTRIES: usize = 4096;

fn save_checkpoint(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let before = storage::read_index(path, PROGRESS_BYTES)?;
    storage::write_private_checked(path, &serde_json::to_vec(value)?, || {
        if storage::read_index(path, PROGRESS_BYTES)? != before {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        Ok(())
    })
}

// A checkpoint or resource lease can only address one article.
pub(super) fn article_index(articles: &[Article], id: &str) -> Option<usize> {
    let mut hits = articles.iter().enumerate().filter(|(_, a)| a.id == id);
    let (index, _) = hits.next()?;
    hits.next().is_none().then_some(index)
}

impl super::Workspace {
    fn title_path(&self) -> Option<std::path::PathBuf> {
        let owner = &self.apps.get(&super::READER)?.subject;
        let dir = self.core.data_dir(owner).ok()?;
        Some(dir.join(if self.feed.session_only() {
            "reader-session-titles.json"
        } else {
            "reader-titles.json"
        }))
    }

    pub(super) fn title_anchor(&self) -> Option<String> {
        let id = self.feed.pending_title.clone().or_else(|| {
            let bytes = storage::read_index(&self.title_path()?, PROGRESS_BYTES).ok()??;
            serde_json::from_slice(&bytes).ok()
        })?;
        article_index(&self.articles, &id).map(|_| id)
    }

    // Coalesce visible-range changes in memory. Only checkpoint on orderly
    // shutdown or reload while the original Reader subject is still live.
    pub(super) fn save_title_anchor(&self) {
        let Some(id) = &self.feed.pending_title else {
            return;
        };
        if article_index(&self.articles, id).is_none() {
            return;
        }
        let Some(path) = self.title_path() else {
            return;
        };
        let _ = save_checkpoint(&path, id);
    }
}

pub(super) fn reader_article(article: &Article) -> Value {
    let chars: Vec<_> = article.body.chars().collect();
    let mut pages: Vec<String> = chars
        .chunks(PAGE_CHARS)
        .map(|s| s.iter().collect())
        .collect();
    if pages.is_empty() {
        pages.push(String::new());
    }
    json!({"id":article.id, "title":article.title, "pages":pages})
}

pub(super) fn reader_state(articles: &[Article], progress: Option<Position>) -> Value {
    let articles: Vec<_> = articles.iter().map(reader_article).collect();
    json!({"type":"state", "value":{"articles":articles, "trackProgress":true, "progress":progress}})
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Position {
    pub(super) id: String,
    pub(super) page: usize,
}

impl Position {
    pub(super) fn valid(&self, articles: &[Article]) -> bool {
        article_index(articles, &self.id).is_some_and(|i| {
            self.page < articles[i].body.chars().count().div_ceil(PAGE_CHARS).max(1)
        })
    }

    pub(super) fn load(dir: &Path, articles: &[Article], session: bool) -> Option<Self> {
        let data = storage::read_index(&dir.join(progress_name(session)), PROGRESS_BYTES).ok()??;
        let position: Self = serde_json::from_slice(&data).ok()?;
        position.valid(articles).then_some(position)
    }

    pub(super) fn save(&self, dir: &Path, session: bool) -> std::io::Result<()> {
        save_checkpoint(&dir.join(progress_name(session)), self)
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum BoardState {
    #[cfg(test)]
    Ready(Vec<String>),
    Snapshot {raw:Option<Vec<u8>>, ids:Vec<String>, entries:Vec<Value>},
    Unavailable,
}

impl BoardState {
    #[cfg(test)]
    fn valid(ids: &[String]) -> bool {
        let mut seen = BTreeSet::new();
        ids.len() <= MAX_ENTRIES
            && ids.iter().all(|id| {
                id.len() == 64
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                    && seen.insert(id)
            })
    }

    #[cfg(test)]
    pub(super) fn load(dir: &Path) -> Self {
        match storage::read_index(&dir.join(BOARD), BOARD_BYTES) {
            Ok(None) => Self::Ready(Vec::new()),
            Ok(Some(data)) => match serde_json::from_slice::<Vec<String>>(&data) {
                Ok(ids) if Self::valid(&ids) => Self::Ready(ids),
                _ => Self::Unavailable,
            },
            Err(_) => Self::Unavailable,
        }
    }

    // The returned JSON is already validated and migrated by the current
    // Board realm. Rust only holds its transport projection and original bytes.
    fn projection(raw: Option<Vec<u8>>, projected: &[u8]) -> Result<Self, String> {
        let value: Value = serde_json::from_slice(projected).map_err(|e| e.to_string())?;
        let entries = value["entries"].as_array().ok_or("missing Board projection")?.clone();
        let ids = entries.iter().map(|entry| {
            let id = entry["id"].as_str().ok_or("missing Board reference")?;
            Ok(if entry["kind"] == "article" {id.to_owned()} else {format!("excerpt:{id}")})
        }).collect::<Result<Vec<_>, String>>()?;
        Ok(Self::Snapshot {raw, ids, entries})
    }

    pub(super) fn load_with(runtime: &mut Runtime, target: Target, dir: &Path) -> Self {
        let result = storage::read_index(&dir.join(BOARD), BOARD_BYTES).map_err(|e| e.to_string())
            .and_then(|raw| board_documents::model(runtime, target, raw.as_deref(), None)
                .and_then(|projected| Self::projection(raw, &projected)));
        result.unwrap_or(Self::Unavailable)
    }

    pub(super) fn commit_model(&mut self, runtime: &mut Runtime, target: Target, dir: &Path, change: Value) -> Result<(), String> {
        let Self::Snapshot {raw, ..} = self else {return Err("collection unavailable".into())};
        let path = dir.join(BOARD);
        let next = board_documents::model(runtime, target, raw.as_deref(), Some(change))?;
        let projection = Self::projection(Some(next.clone()), &next)?;
        // Compare after the staged file is synced. Even a restore to [] is
        // distinct from a missing collection. Never publish an uncertain view.
        let committed = storage::write_private_checked(&path, &next, || {
            if storage::read_index(&path, BOARD_BYTES)? != *raw {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            Ok(())
        });
        if committed.is_err() {
            *self = Self::Unavailable;
            return Err("collection changed or unavailable".into());
        }
        *self = projection;
        Ok(())
    }

    pub(super) fn excerpt(&self, key: &str) -> Option<&Value> {
        let Self::Snapshot {ids, entries, ..} = self else {return None};
        let index = ids.iter().position(|id| id == key)?;
        entries.get(index)?.get("snapshot")
    }

    pub(super) fn unavailable(&self) -> bool {
        matches!(self, Self::Unavailable)
    }

    pub(super) fn as_slice(&self) -> &[String] {
        match self {
            #[cfg(test)]
            Self::Ready(ids) => ids,
            Self::Snapshot {ids, ..} => ids,
            Self::Unavailable => &[],
        }
    }

    pub(super) fn full_for(&self, id: &str) -> bool {
        self.as_slice().len() >= MAX_ENTRIES && !self.as_slice().iter().any(|entry| entry == id)
    }

    #[cfg(test)]
    pub(super) fn commit(&mut self, dir: &Path, next: Vec<String>) -> Result<(), String> {
        // Another generation or a restore may have changed the collection
        // since it was displayed. Require a fresh read before any mutation.
        if self.unavailable() || *self != Self::load(dir) {
            *self = Self::Unavailable;
            return Err("collection changed or unavailable".into());
        }
        if !Self::valid(&next) {
            return Err("invalid board entries".into());
        }
        let data = serde_json::to_vec(&next).map_err(|error| error.to_string())?;
        storage::write_private(&dir.join(BOARD), &data).map_err(|error| error.to_string())?;
        *self = Self::Ready(next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_checkpoint_cannot_overwrite_an_intervening_save() {
        struct Updated<'a>(&'a Path);
        impl Serialize for Updated<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                fs::write(self.0, b"new").unwrap();
                s.serialize_str("old")
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(progress_name(false));
        for _ in 0..2 {
            let err = save_checkpoint(&path, &Updated(&path)).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(&path).unwrap(), b"new");
            save_checkpoint(&path, &"retry").unwrap();
        }
    }

    #[test]
    fn malformed_oversized_and_linked_boards_are_not_writable() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(BOARD);
        let article = "a".repeat(64);
        for contents in [
            serde_json::to_vec(&json!(["not-an-id"])).unwrap(),
            serde_json::to_vec(&json!([article, article])).unwrap(),
            serde_json::to_vec(&json!([article.to_uppercase()])).unwrap(),
            serde_json::to_vec(
                &(0..=MAX_ENTRIES)
                    .map(|id| format!("{id:064x}"))
                    .collect::<Vec<_>>(),
            )
            .unwrap(),
            vec![b' '; BOARD_BYTES as usize + 1],
        ] {
            fs::write(&file, &contents).unwrap();
            let mut board = BoardState::load(dir.path());
            assert!(board.unavailable());
            assert!(board.commit(dir.path(), vec![article.clone()]).is_err());
            assert_eq!(fs::read(&file).unwrap(), contents);
        }
        #[cfg(unix)]
        {
            let other = dir.path().join("outside");
            fs::write(&other, b"[]").unwrap();
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(&other, &file).unwrap();
            let mut board = BoardState::load(dir.path());
            assert!(board.unavailable());
            assert!(board.commit(dir.path(), vec![article]).is_err());
            assert!(file.is_symlink());
            assert_eq!(fs::read(&other).unwrap(), b"[]");
        }
    }
}
