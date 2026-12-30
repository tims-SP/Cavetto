//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! A copy is a new create-only PNG, authorized for the exact rendering
//! that conflicted. Neither a stored receipt nor a short file name proves it.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PngExport {
    Original,
    OfferCopy,
    Copy,
}

impl ImagesState {
    // This read is independent of the original write. Only the two exact
    // Images export naming schemes are eligible, even with a damaged index.
    pub(crate) fn check_last_export(&mut self, core: &Core) {
        let Some(receipt) = self.receipt.as_ref().filter(|r| r["status"] == "saved") else {
            return;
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
            let name = |id: &str| format!("Documents/images/image-{id}.png");
            let valid = match receipt.get("copyOf") {
                Some(id) => self.find(id.as_str()?).is_ok() && file == name(&hash[..16]),
                None => self.items.iter().any(|item| file == name(&item.id)),
            };
            if !valid {
                return None;
            }
            let size = receipt["bytes"].as_u64()?;
            let bytes = core.read_home_file(file).ok()?;
            Some(size > 0 && bytes.len() as u64 == size && digest(&bytes) == hash)
        };
        self.prior_export_unverified = matches() != Some(true);
    }

    pub(crate) fn retire_copy_offer(&mut self) {
        if let Some(Value::Object(receipt)) = &mut self.receipt {
            receipt.remove("copyFor");
            receipt.remove("copyDigest");
        }
    }

    pub(crate) fn copy_digest(&self, id: &str) -> Option<&str> {
        let receipt = self.receipt.as_ref()?;
        if self.selected.as_deref() != Some(id)
            || receipt["status"] != "conflict"
            || receipt["copyFor"] != id
        {
            return None;
        }
        receipt["copyDigest"].as_str()
    }

    pub(crate) fn export_png_file(
        &mut self,
        core: &Core,
        business: &Path,
        id: &str,
        mode: PngExport,
        allowed: impl Fn() -> bool,
    ) -> Result<(), String> {
        let copy = mode == PngExport::Copy;
        let expected = self.copy_digest(id).map(str::to_owned);
        self.retire_copy_offer();
        if !allowed() || (copy && expected.is_none()) {
            return Err(crate::provider_storage::DENIED.into());
        }
        let record = self.find(id)?.clone();
        let png = export_png(&record.read(business)?, &Self::entry(&record))?;
        let hash = digest(&png);
        let path = business.join("images.json");
        let snapshot = if copy {
            storage::PrivateSnapshot::read(&path, index_limit("images.json"))
                .map_err(err_msg)?
                .filter(|snapshot| {
                    serde_json::from_slice::<Self>(snapshot.bytes()).is_ok_and(|saved| {
                        saved.selected == self.selected && saved.items == self.items
                    })
                })
        } else {
            None
        };
        if copy && (expected.as_deref() != Some(hash.as_str()) || snapshot.is_none()) {
            self.status = "Image changed. Export PNG again before saving a copy.".into();
            self.receipt = None;
            return Ok(());
        }
        let name = |key: &str| format!("Documents/images/image-{key}.png");
        let original = name(id);
        let alternate = name(&hash[..16]);
        if copy && original == alternate {
            return Err("Image copy name conflicts with the original".into());
        }
        let file = if copy { &alternate } else { &original };
        let valid = || allowed() && snapshot.as_ref().is_none_or(|index| index.check().is_ok());
        let publication = core_storage::write_home_file_if(core.home_root(), file, &png, valid);
        if !allowed() {
            return Err(crate::provider_storage::DENIED.into());
        }
        let mut add_offer = false;
        let (status, receipt) = match publication {
            Ok((entry, sync)) => {
                if sync.is_ok() && core.read_home_file(file).is_ok_and(|bytes| bytes == png) {
                    let message = if copy {
                        "Copy exported.".into()
                    } else {
                        format!("Exported · {}", record.name)
                    };
                    export_result(file, message, Ok(entry))
                } else {
                    (
                        "Export unconfirmed. Check Files before retrying.".into(),
                        Some(json!({"status":"unknown"})),
                    )
                }
            }
            Err(error) if error.starts_with("conflict:") => {
                // Core checks existence before staging. A retry reads the
                // destination only and never replaces an existing file.
                let current = core.read_home_file(file);
                if copy && current.as_ref().is_ok_and(|bytes| bytes == &png) {
                    let entry = HomeEntry {
                        relative_path: file.clone(),
                        bytes: png.len() as u64,
                        sha256: hash.clone(),
                    };
                    export_result(file, "Copy already saved.".into(), Ok(entry))
                } else {
                    add_offer = !copy
                        && mode == PngExport::OfferCopy
                        && original != alternate
                        && self.selected.as_deref() == Some(id)
                        && current.is_ok_and(|bytes| bytes != png);
                    export_result(file, String::new(), Err(error))
                }
            }
            Err(error) => export_result(file, String::new(), Err(error)),
        };
        if !valid() {
            return Err(crate::provider_storage::DENIED.into());
        }
        self.prior_export_unverified = false;
        self.status = status;
        self.receipt = receipt;
        if copy {
            if let Some(result) = self.receipt.as_mut().filter(|r| r["status"] == "saved") {
                result["copyOf"] = json!(id);
            }
        }
        let saved = encode_state(business, "images.json", self).and_then(|bytes| {
            storage::write_private_checked(&path, &bytes, || {
                if valid() {
                    Ok(())
                } else {
                    Err(std::io::ErrorKind::PermissionDenied.into())
                }
            })
            .map_err(err_msg)
        });
        finish_export(saved, &mut self.status, self.receipt.as_mut())?;
        // Preserve the regular conflict receipt on disk. Only this foreground
        // session can turn it into an offer by observing the actual PNG.
        if add_offer {
            if let Some(receipt) = &mut self.receipt {
                receipt["copyFor"] = json!(id);
                receipt["copyDigest"] = json!(hash);
            }
        }
        Ok(())
    }
}
