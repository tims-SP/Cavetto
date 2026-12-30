//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! Home publication and the provider's private index are separate commits.
//! Only the current view reports a later change to a previously saved file.
use super::*;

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

fn unverified(
    core: &Core,
    receipt: Option<&Value>,
    accepts: impl FnOnce(&str, &str, Option<&Value>) -> bool,
) -> bool {
    let Some(receipt) = receipt.filter(|r| r["status"] == "saved") else {
        return false;
    };
    let matches = || -> Option<bool> {
        let hash = receipt["sha256"].as_str()?;
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return None;
        }
        let file = receipt["file"].as_str()?;
        let size = receipt["bytes"].as_u64()?;
        if size == 0 || !accepts(file, hash, receipt.get("copyOf")) {
            return None;
        }
        let bytes = core.read_home_file(file).ok()?;
        Some(bytes.len() as u64 == size && digest(&bytes) == hash)
    };
    matches() != Some(true)
}

impl ImagesState {
    pub(crate) fn check_last_export(&mut self, core: &Core) {
        self.prior_export_unverified =
            unverified(core, self.receipt.as_ref(), |file, hash, source| {
                let name = |id: &str| format!("Documents/images/image-{id}.png");
                match source {
                    Some(id) => {
                        id.as_str().is_some_and(|id| self.find(id).is_ok())
                            && file == name(&hash[..16])
                    }
                    None => self.items.iter().any(|item| file == name(&item.id)),
                }
            });
    }
}

impl BooksState {
    pub(crate) fn check_last_export(&mut self, core: &Core) {
        self.prior_export_unverified =
            unverified(core, self.receipt.as_ref(), |file, hash, source| {
                source.is_none()
                    && !self.excerpts.is_empty()
                    && file == format!("Documents/books/excerpt-{}.md", &hash[..12])
            });
    }
}

pub(super) fn project(mut payload: Value, unverified: bool) -> Value {
    if unverified && payload["receipt"]["status"] == "saved" {
        payload["receipt"]["status"] = json!("unknown");
        payload["receipt"]["reason"] = json!("prior_export_unverified");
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
        books.export_formatted(&core, &business, bytes, check)?;
        let file = format!("Documents/books/excerpt-{}.md", &digest(bytes)[..12]);
        let receipt = books.receipt.clone().unwrap();
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["file"], file);
        let index = fs::read(business.join("books.json")).unwrap();
        let reopen = || -> Result<Value, String> {
            let mut state = BooksState::load(&business)?;
            state.check_last_export(&core);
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
        books.export_formatted(&core, &business, bytes, check)?;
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
        books.check_last_export(&core);
        assert!(books.prior_export_unverified);
        Ok(())
    }
}
