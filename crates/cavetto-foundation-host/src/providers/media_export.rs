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
