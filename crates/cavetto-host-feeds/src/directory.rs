//! Bounded DTOs for local subscription previews and existing OPML export.
use crate::{public_url, BusinessState, Cache, CachedState, Import, MAX_SOURCES};
use serde::{Deserialize, Serialize};

/// A bounded public HTTPS entry proposed by the existing OPML parser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub url: String,
    pub title: String,
    pub folder: String,
}

fn valid_labels(title: &str, folder: &str) -> bool {
    title.chars().count() <= 120
        && folder.chars().count() <= 80
        && !title.chars().any(char::is_control)
        && !folder.chars().any(char::is_control)
}

/// The application-owned directory, separate from fetched channel contents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Directory {
    pub version: u32,
    pub entries: Vec<Subscription>,
}
impl Default for Directory {
    fn default() -> Self {
        Self {
            version: 1,
            entries: vec![],
        }
    }
}
impl Directory {
    /// Validate this DTO and reuse the existing L2 export representation.
    ///
    /// # Errors
    /// Rejects unsupported versions, duplicate URLs and entries outside provider bounds.
    pub fn cache(&self) -> Result<Cache, String> {
        if self.version != 1 || self.entries.len() > MAX_SOURCES {
            return Err("Invalid subscription directory".into());
        }
        let mut business = BusinessState::default();
        for entry in &self.entries {
            if public_url(&entry.url).as_ref() != Some(&entry.url)
                || !valid_labels(&entry.title, &entry.folder)
                || business.subscriptions.contains_key(&entry.url)
            {
                return Err("Invalid subscription entry".into());
            }
            business
                .subscriptions
                .insert(entry.url.clone(), entry.title.clone());
            if !entry.folder.is_empty() {
                business
                    .folders
                    .insert(entry.url.clone(), entry.folder.clone());
            }
        }
        Ok(Cache::from_parts(business, CachedState::default()))
    }
}

/// A parsed proposal; creating it neither subscribes nor fetches.
#[derive(Debug, Serialize)]
pub struct Preview {
    pub entries: Vec<Subscription>,
    pub skipped: usize,
}

/// Parse a local proposal for an empty directory.
///
/// # Errors
/// Rejects malformed XML, encodings and oversized local documents.
pub fn preview(bytes: &[u8]) -> Result<Preview, String> {
    if bytes.is_empty() || bytes.len() > 2 * 1024 * 1024 {
        return Err("Choose an OPML file up to 2 MiB".into());
    }
    preview_with(bytes, &Directory::default())
}

/// Preview against the existing directory before applying the source limit.
///
/// # Errors
/// Rejects invalid directories, malformed XML and oversized local documents.
pub fn preview_with(bytes: &[u8], current: &Directory) -> Result<Preview, String> {
    if bytes.is_empty() || bytes.len() > 2 * 1024 * 1024 {
        return Err("Choose an OPML file up to 2 MiB".into());
    }
    let imported = Import::inspect(bytes, &current.cache()?)?;
    // XML character references can preserve controls inside attribute values.
    // A preview must be usable by the same directory when the user confirms.
    if imported
        .entries
        .values()
        .any(|(title, folder)| !valid_labels(title, folder))
    {
        return Err("Invalid subscription entry".into());
    }
    Ok(Preview {
        entries: imported
            .entries
            .into_iter()
            .map(|(url, (title, folder))| Subscription { url, title, folder })
            .collect(),
        skipped: imported.skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_rejects_labels_that_cannot_be_saved() {
        for row in [
            r#"<outline title="Top&#10;story" xmlUrl="https://example.com/feed"/>"#,
            r#"<outline text="News&#x9;desk"><outline xmlUrl="https://example.com/feed"/></outline>"#,
        ] {
            let xml = format!("<opml><body>{row}</body></opml>");
            assert_eq!(
                preview(xml.as_bytes()).unwrap_err(),
                "Invalid subscription entry"
            );
        }
    }

    #[test]
    fn local_directory_preview_and_export_reopen_without_fetching() {
        let raw=br#"<opml><body><outline text="Birds"><outline text="News" xmlUrl="https://example.com/feed"/></outline><outline xmlUrl="http://localhost/private"/></body></opml>"#;
        let parsed = preview(raw).unwrap();
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.skipped, 1);
        let directory = Directory {
            version: 1,
            entries: parsed.entries,
        };
        let reopened: Directory =
            serde_json::from_slice(&serde_json::to_vec(&directory).unwrap()).unwrap();
        let (count, xml) = reopened
            .cache()
            .unwrap()
            .export_opml("subscriptions.opml")
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(preview(xml.as_bytes()).unwrap().entries, reopened.entries);
        assert!(preview(b"<opml><body/></opml>").unwrap().entries.is_empty());
        assert!(preview(
            b"<!DOCTYPE x [<!ENTITY y SYSTEM 'file:///etc/passwd'>]><opml><body/></opml>"
        )
        .is_err());
    }
}
