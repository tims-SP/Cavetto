//! Project-relative call sites for CLI, MCP and Web Preview.
use super::ComponentOwnershipEntry;
use serde_json::{json, Value};

/// Select the nearest application call site, skipping framework internals.
/// This is display metadata from the map, never authority to open a file.
pub(super) fn nearest(owners: &[ComponentOwnershipEntry]) -> Option<Value> {
    owners.iter().enumerate().find_map(|(index, owner)| {
        let path = project_path(owner.source_file.as_deref()?)?;
        let line = owner.source_line?;
        (line > 0).then(|| json!({"path":path,"line":line,"ownerIndex":index}))
    })
}

const MAX_PROJECT_PATH_LEN: usize = 256;

fn project_path(raw: &str) -> Option<&str> {
    if raw.is_empty() || raw.len() > MAX_PROJECT_PATH_LEN {
        return None;
    }

    if raw.chars().any(|b| b.is_control() || b == '\\' || b == ':') {
        return None;
    }

    let rest = raw.strip_prefix("../").unwrap_or(raw);

    let mut parts = rest.split('/');
    if parts.next() != Some("src") {
        return None;
    }

    let mut file_segment = None;
    for part in parts {
        if part.is_empty() || part == "." || part == ".." || part == "node_modules" {
            return None;
        }
        file_segment = Some(part);
    }

    let file = file_segment?;
    let valid_extension = [".tsx", ".ts", ".js", ".jsx"]
        .iter()
        .any(|ext| file.len() > ext.len() && file.ends_with(ext));
    if !valid_extension {
        return None;
    }

    Some(rest)
}

#[cfg(test)]
mod tests {
    use super::{project_path, MAX_PROJECT_PATH_LEN};

    #[test]
    fn accepts_relative_source_files() {
        assert_eq!(project_path("src/main.tsx"), Some("src/main.tsx"));
        assert_eq!(
            project_path("../src/components/Button.ts"),
            Some("src/components/Button.ts")
        );
        assert_eq!(
            project_path("src/lib/helpers.js"),
            Some("src/lib/helpers.js")
        );
        assert_eq!(project_path("src/lib/view.jsx"), Some("src/lib/view.jsx"));
    }

    #[test]
    fn rejects_unsafe_segments_and_prefixes() {
        for bad in [
            "",
            "src",
            "src/",
            "src//a.ts",
            "src/./a.ts",
            "src/../a.ts",
            "src/a\\b.ts",
            "src/node_modules/pkg/a.js",
            "/src/a.ts",
            ".././src/a.ts",
            "../../src/a.ts",
            "lib/a.ts",
        ] {
            assert_eq!(project_path(bad), None, "should reject {bad:?}");
        }
    }

    #[test]
    fn rejects_urls_extensions_controls_and_long_paths() {
        assert_eq!(project_path("https://example.com/src/a.ts"), None);
        assert_eq!(project_path("src/a.txt"), None);
        assert_eq!(project_path("src/.ts"), None);
        assert_eq!(project_path("src/a.ts\n"), None);

        let long = format!("src/{}.ts", "a".repeat(MAX_PROJECT_PATH_LEN));
        assert_eq!(project_path(&long), None);
    }
}
