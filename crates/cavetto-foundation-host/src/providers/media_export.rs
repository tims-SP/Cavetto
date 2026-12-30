//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! Home publication and the provider's private index are separate commits.
//! Only the current view reports a later change to a previously saved file.
use super::*;

pub(crate) mod recovery;
use recovery::Slot;

pub(super) fn unconfirmed() -> (String, Option<Value>) {
    (
        "Export unconfirmed. Check Files before retrying.".into(),
        Some(json!({"status":"unknown"})),
    )
}

// The Core gateway has already checked the staging bytes. Independently
// verify the exact public destination before reporting a successful save.
pub(super) fn published(
    core: &Core,
    bytes: &[u8],
    saved: String,
    entry: HomeEntry,
    sync: std::io::Result<()>,
) -> (String, Option<Value>) {
    let file = entry.relative_path.clone();
    if sync.is_ok()
        && core
            .read_home_file(&file)
            .is_ok_and(|current| current == bytes)
    {
        export_result(&file, saved, Ok(entry))
    } else {
        unconfirmed()
    }
}

// Keep the durable receipt intact. In particular, the caller must never
// copy a recovered view into its next ordinary library update.
#[derive(Clone, Default)]
pub(super) enum View {
    #[default]
    Current,
    Changed,
    Recovery {
        receipt: Value,
        previous_status: String,
    },
}

fn view(
    core: &Core,
    receipt: Option<&Value>,
    status: &str,
    slot: std::io::Result<Option<Slot<'_>>>,
    allowed: impl Fn() -> bool,
    accepts: impl Fn(&str, &str, Option<&Value>) -> bool,
) -> View {
    let matches = |result: &Value| -> Option<bool> {
        let hash = result["sha256"].as_str()?;
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return None;
        }
        let file = result["file"].as_str()?;
        let size = result["bytes"].as_u64()?;
        if size == 0 || !accepts(file, hash, result.get("copyOf")) || !allowed() {
            return None;
        }
        let bytes = core.read_home_file(file).ok()?;
        Some(bytes.len() as u64 == size && digest(&bytes) == hash && allowed())
    };
    let recovered = match slot {
        Ok(Some(slot)) => slot.inspect(&allowed, |proof| matches(proof) == Some(true)),
        Ok(None) => Ok(None),
        Err(error) => Err(error),
    };
    match recovered {
        // A recovered view is never durable authority, even if an old or
        // damaged index contains these otherwise valid presentation fields.
        Ok(None) if receipt.is_some_and(|r| r["status"] == "recovered") => View::Recovery {
            receipt: json!({"status":"unknown"}),
            previous_status: status.to_owned(),
        },
        Ok(None) => {
            if receipt.is_some_and(|r| r["status"] == "saved" && matches(r) != Some(true)) {
                View::Changed
            } else {
                View::Current
            }
        }
        result => View::Recovery {
            receipt: result
                .ok()
                .flatten()
                .unwrap_or_else(|| json!({"status":"unknown"})),
            previous_status: status.to_owned(),
        },
    }
}

impl ImagesState {
    pub(crate) fn check_last_export(
        &mut self,
        core: &Core,
        slot: std::io::Result<Option<Slot<'_>>>,
        allowed: impl Fn() -> bool,
    ) {
        self.export_view = view(
            core,
            self.receipt.as_ref(),
            &self.status,
            slot,
            allowed,
            |file, hash, source| {
                let name = |id: &str| format!("Documents/images/image-{id}.png");
                match source {
                    Some(id) => {
                        id.as_str().is_some_and(|id| self.find(id).is_ok())
                            && file == name(&hash[..16])
                    }
                    None => self.items.iter().any(|item| file == name(&item.id)),
                }
            },
        );
    }
}

impl BooksState {
    pub(crate) fn check_last_export(
        &mut self,
        core: &Core,
        slot: std::io::Result<Option<Slot<'_>>>,
        allowed: impl Fn() -> bool,
    ) {
        self.export_view = view(
            core,
            self.receipt.as_ref(),
            &self.status,
            slot,
            allowed,
            |file, hash, source| {
                source.is_none()
                    && !self.excerpts.is_empty()
                    && file == format!("Documents/books/excerpt-{}.md", &hash[..12])
            },
        );
    }
}

pub(super) fn project(mut payload: Value, view: &View) -> Value {
    match view {
        View::Changed if payload["receipt"]["status"] == "saved" => {
            payload["receipt"]["status"] = json!("unknown");
            payload["receipt"]["reason"] = json!("prior_export_unverified");
        }
        View::Recovery {
            receipt,
            previous_status,
        } => {
            payload["receipt"] = receipt.clone();
            if payload["status"].as_str() == Some(previous_status.as_str()) {
                payload["status"] = json!(if receipt["status"] == "recovered" {
                    "Content verified. Original export unconfirmed."
                } else {
                    "Export unconfirmed. Check Files before retrying."
                });
            }
        }
        _ => {}
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_checks_the_published_excerpt_without_rewriting_the_index() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let core = Core::open(&root.path().join("system"))?;
        let business = root.path().join("business");
        fs::create_dir(&business).unwrap();
        let excerpt = json!({"title":"Book", "chapter":"Path", "text":"Trail", "passage":1, "revision":"a".repeat(64)});
        let mut books = BooksState {
            excerpts: vec![excerpt.clone()],
            ..Default::default()
        };
        books.save(&business)?;
        let bytes = b"Trail\n";
        let check = |books: &BooksState| books.check_export_snapshot(&business, 0, &excerpt);
        books.export_formatted(&core, &business, "books-test", bytes, check)?;
        let file = format!("Documents/books/excerpt-{}.md", &digest(bytes)[..12]);
        let receipt = books.receipt.clone().unwrap();
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["file"], file);
        let index = fs::read(business.join("books.json")).unwrap();
        let reopen = || -> Result<Value, String> {
            let mut state = BooksState::load(&business)?;
            state.check_last_export(&core, Ok(None), || true);
            assert_eq!(state.receipt.as_ref(), Some(&receipt));
            assert_eq!(fs::read(business.join("books.json")).unwrap(), index);
            Ok(state.payload(core.home_root(), &business)["receipt"].clone())
        };
        assert_eq!(reopen()?, receipt);
        let path = core.home_root().join(&file);
        fs::write(&path, b"Train\n").unwrap();
        assert_eq!(reopen()?["reason"], "prior_export_unverified");
        assert_eq!(fs::read(&path).unwrap(), b"Train\n");
        fs::remove_file(&path).unwrap();
        assert_eq!(reopen()?["status"], "unknown");
        assert!(!path.exists());
        core.write_home_file(&file, bytes)?;
        assert_eq!(reopen()?, receipt);
        books.export_formatted(&core, &business, "books-test", bytes, check)?;
        assert_eq!(
            books.receipt,
            Some(json!({"status":"conflict","file":file}))
        );
        assert_eq!(core.read_home_file(&file)?, bytes);
        Ok(())
    }

    #[test]
    fn a_receipt_cannot_relabel_another_home_file_as_an_excerpt() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let core = Core::open(&root.path().join("system"))?;
        let file = core.write_home_file("Imports/story.md", b"Trail\n")?;
        let mut books = BooksState {
            excerpts: vec![json!({})],
            receipt: Some(
                json!({"status":"saved","file":file.relative_path,"bytes":file.bytes,"sha256":file.sha256}),
            ),
            ..Default::default()
        };
        books.check_last_export(&core, Ok(None), || true);
        assert!(matches!(books.export_view, View::Changed));
        Ok(())
    }
}
